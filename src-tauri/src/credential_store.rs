use crate::path_safety::is_reparse_point;
use base64::Engine;
use serde::Deserialize;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use zeroize::Zeroizing;

const MAX_DPAPI_PAYLOAD_SIZE: usize = 16 * 1024;
const MAX_ENVELOPE_SIZE: usize = 32 * 1024;
const MAX_LOCAL_STATE_SIZE: usize = 1024 * 1024;
const OSCRYPT_V10_PREFIX: &[u8; 3] = b"v10";
const OSCRYPT_V10_NONCE_LEN: usize = 12;
const OSCRYPT_V10_TAG_LEN: usize = 16;
const OSCRYPT_AES_KEY_LEN: usize = 32;
static NEXT_TEMP_FILE_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, thiserror::Error)]
pub enum CredentialStoreError {
    #[error("The encrypted credential payload is invalid.")]
    InvalidPayload,
    #[error("The Electron credential envelope is invalid or unsupported.")]
    InvalidEnvelope,
    #[error("The credential must contain 1 to 16384 non-whitespace bytes.")]
    InvalidPlaintext,
    #[error("Windows credential decryption failed.")]
    DecryptionFailed,
    #[error("Windows credential encryption failed.")]
    EncryptionFailed,
    #[error("The decrypted credential is not valid UTF-8.")]
    InvalidUtf8,
    #[error("This platform does not support Electron safeStorage credential decryption.")]
    UnsupportedPlatform,
    #[error("Credential file access failed: {0}")]
    Io(#[from] io::Error),
    #[error("Credential path is missing or is not a directory: {0}")]
    InvalidDirectory(PathBuf),
    #[error("Credential path is a symbolic link or reparse point: {0}")]
    ReparsePoint(PathBuf),
    #[error("Credential file is not a regular file: {0}")]
    InvalidFile(PathBuf),
}

pub struct SecretValue(Zeroizing<String>);

#[derive(Clone, Copy)]
pub enum CredentialKind {
    Civitai,
    HuggingFace,
}

impl CredentialKind {
    fn file_name(self) -> &'static str {
        match self {
            Self::Civitai => "civitai.json",
            Self::HuggingFace => "huggingface.json",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CredentialStatus {
    Missing,
    Ok,
    NeedsReauth(String),
}

pub struct CredentialStore {
    user_data_dir: PathBuf,
}

impl CredentialStore {
    pub fn new(user_data_dir: PathBuf) -> Self {
        Self { user_data_dir }
    }

    pub fn get(&self, kind: CredentialKind) -> Result<Option<SecretValue>, CredentialStoreError> {
        let Some(serialized) = self.read_envelope(kind)? else {
            return Ok(None);
        };
        let ciphertext = decode_electron_safe_storage_payload(&serialized)?;
        if ciphertext.starts_with(OSCRYPT_V10_PREFIX) {
            let aes_key = self
                .read_oscrypt_master_key()?
                .ok_or(CredentialStoreError::DecryptionFailed)?;
            return decrypt_oscrypt_v10_payload(&ciphertext, aes_key.as_slice()).map(Some);
        }
        decrypt_safe_storage_payload(&ciphertext).map(Some)
    }

    pub fn has_secret(&self, kind: CredentialKind) -> Result<bool, CredentialStoreError> {
        let Some(serialized) = self.read_envelope(kind)? else {
            return Ok(false);
        };
        decode_electron_safe_storage_payload(&serialized).map(|_| true)
    }

    /// Checks whether the stored secret exists and can be decrypted without mutating or exposing it.
    pub fn status(&self, kind: CredentialKind) -> CredentialStatus {
        match self.get(kind) {
            Ok(Some(_)) => CredentialStatus::Ok,
            Ok(None) => CredentialStatus::Missing,
            Err(error) => CredentialStatus::NeedsReauth(error.to_string()),
        }
    }

    pub fn set(&self, kind: CredentialKind, plaintext: &str) -> Result<bool, CredentialStoreError> {
        if plaintext.trim().is_empty() {
            self.clear(kind)?;
            return Ok(false);
        }
        let envelope = match self.read_oscrypt_master_key() {
            Ok(Some(aes_key)) => encrypt_oscrypt_v10_envelope(plaintext, aes_key.as_slice())?,
            _ => encrypt_electron_safe_storage_envelope(plaintext)?,
        };
        self.write_envelope(kind, &envelope)?;
        Ok(true)
    }

    fn read_oscrypt_master_key(&self) -> Result<Option<Zeroizing<Vec<u8>>>, CredentialStoreError> {
        let Some(profile_root) = existing_profile_root(&self.user_data_dir)? else {
            return Ok(None);
        };
        let local_state_path = self.user_data_dir.join("Local State");
        let Some(metadata) = metadata_if_exists(&local_state_path)? else {
            return Ok(None);
        };
        validate_file_metadata(&local_state_path, &metadata)?;
        validate_contained_path(&profile_root, &local_state_path)?;

        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.custom_flags(0x0020_0000);
        }
        let file = options.open(&local_state_path)?;
        let metadata = file.metadata()?;
        validate_file_metadata(&local_state_path, &metadata)?;
        validate_contained_path(&profile_root, &local_state_path)?;

        let mut contents = Vec::new();
        file.take((MAX_LOCAL_STATE_SIZE + 1) as u64)
            .read_to_end(&mut contents)?;
        if contents.is_empty() || contents.len() > MAX_LOCAL_STATE_SIZE {
            return Err(CredentialStoreError::InvalidEnvelope);
        }

        #[derive(Deserialize)]
        struct LocalState {
            os_crypt: Option<OsCryptSection>,
        }
        #[derive(Deserialize)]
        struct OsCryptSection {
            encrypted_key: Option<String>,
        }

        let local_state: LocalState =
            serde_json::from_slice(&contents).map_err(|_| CredentialStoreError::InvalidEnvelope)?;
        let Some(encoded_key) = local_state.os_crypt.and_then(|s| s.encrypted_key) else {
            return Ok(None);
        };
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(encoded_key)
            .map_err(|_| CredentialStoreError::InvalidEnvelope)?;
        let Some(dpapi_blob) = decoded.strip_prefix(b"DPAPI") else {
            return Err(CredentialStoreError::InvalidEnvelope);
        };
        decrypt_dpapi_raw_bytes(dpapi_blob).map(Some)
    }

    pub fn clear(&self, kind: CredentialKind) -> Result<(), CredentialStoreError> {
        let Some((profile_root, secret_dir)) = self.existing_secret_dir()? else {
            return Ok(());
        };
        let path = secret_dir.join(kind.file_name());
        let Some(metadata) = metadata_if_exists(&path)? else {
            return Ok(());
        };
        validate_file_metadata(&path, &metadata)?;
        validate_contained_path(&profile_root, &path)?;
        fs::remove_file(path)?;
        Ok(())
    }

    fn read_envelope(&self, kind: CredentialKind) -> Result<Option<Vec<u8>>, CredentialStoreError> {
        let Some((profile_root, secret_dir)) = self.existing_secret_dir()? else {
            return Ok(None);
        };
        let path = secret_dir.join(kind.file_name());
        let Some(metadata) = metadata_if_exists(&path)? else {
            return Ok(None);
        };
        validate_file_metadata(&path, &metadata)?;
        validate_contained_path(&profile_root, &path)?;

        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.custom_flags(0x0020_0000);
        }
        let file = options.open(&path)?;
        let metadata = file.metadata()?;
        validate_file_metadata(&path, &metadata)?;
        validate_contained_path(&profile_root, &path)?;

        let mut contents = Vec::new();
        file.take((MAX_ENVELOPE_SIZE + 1) as u64)
            .read_to_end(&mut contents)?;
        if contents.is_empty() || contents.len() > MAX_ENVELOPE_SIZE {
            return Err(CredentialStoreError::InvalidEnvelope);
        }
        Ok(Some(contents))
    }

    fn write_envelope(
        &self,
        kind: CredentialKind,
        envelope: &[u8],
    ) -> Result<(), CredentialStoreError> {
        let profile_root = existing_profile_root(&self.user_data_dir)?
            .ok_or_else(|| CredentialStoreError::InvalidDirectory(self.user_data_dir.clone()))?;
        let secret_dir = self.user_data_dir.join("secrets");
        match metadata_if_exists(&secret_dir)? {
            Some(metadata) => validate_directory_metadata(&secret_dir, &metadata)?,
            None => match fs::create_dir(&secret_dir) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            },
        }
        validate_directory_metadata(&secret_dir, &fs::symlink_metadata(&secret_dir)?)?;
        validate_contained_path(&profile_root, &secret_dir)?;

        let target = secret_dir.join(kind.file_name());
        if let Some(metadata) = metadata_if_exists(&target)? {
            validate_file_metadata(&target, &metadata)?;
            validate_contained_path(&profile_root, &target)?;
        }

        let temp_path = secret_dir.join(format!(
            ".{}.{}.{}.tmp",
            kind.file_name(),
            std::process::id(),
            NEXT_TEMP_FILE_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let mut temp = TemporaryFile::create(temp_path)?;
        let file = temp
            .file
            .as_mut()
            .expect("temporary file is open before persistence");
        file.write_all(envelope)?;
        file.sync_all()?;
        temp.file.take();
        validate_directory_metadata(&secret_dir, &fs::symlink_metadata(&secret_dir)?)?;
        validate_contained_path(&profile_root, &secret_dir)?;
        fs::rename(&temp.path, &target)?;
        temp.persisted = true;
        Ok(())
    }

    fn existing_secret_dir(&self) -> Result<Option<(PathBuf, PathBuf)>, CredentialStoreError> {
        let Some(profile_root) = existing_profile_root(&self.user_data_dir)? else {
            return Ok(None);
        };
        let secret_dir = self.user_data_dir.join("secrets");
        let Some(metadata) = metadata_if_exists(&secret_dir)? else {
            return Ok(None);
        };
        validate_directory_metadata(&secret_dir, &metadata)?;
        validate_contained_path(&profile_root, &secret_dir)?;
        Ok(Some((profile_root, secret_dir)))
    }
}

impl SecretValue {
    pub fn expose_secret(&self) -> &str {
        &self.0
    }
}

struct TemporaryFile {
    path: PathBuf,
    file: Option<File>,
    persisted: bool,
}

impl TemporaryFile {
    fn create(path: PathBuf) -> Result<Self, CredentialStoreError> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.custom_flags(0x0020_0000);
        }
        let file = options.open(&path)?;
        Ok(Self {
            path,
            file: Some(file),
            persisted: false,
        })
    }
}

impl Drop for TemporaryFile {
    fn drop(&mut self) {
        self.file.take();
        if !self.persisted {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn existing_profile_root(path: &Path) -> Result<Option<PathBuf>, CredentialStoreError> {
    let Some(metadata) = metadata_if_exists(path)? else {
        return Ok(None);
    };
    validate_directory_metadata(path, &metadata)?;
    let canonical = fs::canonicalize(path)?;
    Ok(Some(canonical))
}

fn metadata_if_exists(path: &Path) -> Result<Option<fs::Metadata>, CredentialStoreError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn validate_directory_metadata(
    path: &Path,
    metadata: &fs::Metadata,
) -> Result<(), CredentialStoreError> {
    if is_reparse_point(metadata) {
        return Err(CredentialStoreError::ReparsePoint(path.to_path_buf()));
    }
    if !metadata.is_dir() {
        return Err(CredentialStoreError::InvalidDirectory(path.to_path_buf()));
    }
    Ok(())
}

fn validate_file_metadata(
    path: &Path,
    metadata: &fs::Metadata,
) -> Result<(), CredentialStoreError> {
    if is_reparse_point(metadata) {
        return Err(CredentialStoreError::ReparsePoint(path.to_path_buf()));
    }
    if !metadata.is_file() {
        return Err(CredentialStoreError::InvalidFile(path.to_path_buf()));
    }
    Ok(())
}

fn validate_contained_path(
    canonical_profile_root: &Path,
    candidate: &Path,
) -> Result<(), CredentialStoreError> {
    let canonical_candidate = fs::canonicalize(candidate)?;
    if !canonical_candidate.starts_with(canonical_profile_root) {
        return Err(CredentialStoreError::ReparsePoint(candidate.to_path_buf()));
    }
    Ok(())
}

pub fn decrypt_oscrypt_v10_payload(
    encrypted_payload: &[u8],
    aes_key: &[u8],
) -> Result<SecretValue, CredentialStoreError> {
    use aes_gcm::{
        aead::{Aead, KeyInit},
        Aes256Gcm, Nonce,
    };

    let min_len = OSCRYPT_V10_PREFIX.len() + OSCRYPT_V10_NONCE_LEN + OSCRYPT_V10_TAG_LEN;
    if !encrypted_payload.starts_with(OSCRYPT_V10_PREFIX)
        || encrypted_payload.len() < min_len
        || encrypted_payload.len() > MAX_DPAPI_PAYLOAD_SIZE
        || aes_key.len() != OSCRYPT_AES_KEY_LEN
    {
        return Err(CredentialStoreError::DecryptionFailed);
    }

    let nonce_start = OSCRYPT_V10_PREFIX.len();
    let ciphertext_start = nonce_start + OSCRYPT_V10_NONCE_LEN;
    let cipher =
        Aes256Gcm::new_from_slice(aes_key).map_err(|_| CredentialStoreError::DecryptionFailed)?;
    let nonce = Nonce::from_slice(&encrypted_payload[nonce_start..ciphertext_start]);
    let plaintext = Zeroizing::new(
        cipher
            .decrypt(nonce, &encrypted_payload[ciphertext_start..])
            .map_err(|_| CredentialStoreError::DecryptionFailed)?,
    );
    let text =
        std::str::from_utf8(plaintext.as_slice()).map_err(|_| CredentialStoreError::InvalidUtf8)?;
    Ok(SecretValue(Zeroizing::new(text.to_owned())))
}

pub fn encrypt_oscrypt_v10_envelope(
    plaintext: &str,
    aes_key: &[u8],
) -> Result<Vec<u8>, CredentialStoreError> {
    use aes_gcm::{
        aead::{Aead, AeadCore, KeyInit, OsRng},
        Aes256Gcm,
    };

    let plaintext = plaintext.trim();
    if plaintext.is_empty() || plaintext.len() > MAX_DPAPI_PAYLOAD_SIZE {
        return Err(CredentialStoreError::InvalidPlaintext);
    }
    if aes_key.len() != OSCRYPT_AES_KEY_LEN {
        return Err(CredentialStoreError::EncryptionFailed);
    }

    let cipher =
        Aes256Gcm::new_from_slice(aes_key).map_err(|_| CredentialStoreError::EncryptionFailed)?;
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let ciphertext = cipher
        .encrypt(&nonce, plaintext.as_bytes())
        .map_err(|_| CredentialStoreError::EncryptionFailed)?;

    let mut payload = Vec::with_capacity(OSCRYPT_V10_PREFIX.len() + nonce.len() + ciphertext.len());
    payload.extend_from_slice(OSCRYPT_V10_PREFIX);
    payload.extend_from_slice(&nonce);
    payload.extend_from_slice(&ciphertext);

    let envelope = serde_json::json!({
        "version": 1,
        "encrypted": true,
        "value": base64::engine::general_purpose::STANDARD.encode(payload)
    });
    serde_json::to_vec(&envelope).map_err(|_| CredentialStoreError::InvalidEnvelope)
}

fn decrypt_dpapi_raw_bytes(
    encrypted_payload: &[u8],
) -> Result<Zeroizing<Vec<u8>>, CredentialStoreError> {
    if encrypted_payload.is_empty() || encrypted_payload.len() > MAX_DPAPI_PAYLOAD_SIZE {
        return Err(CredentialStoreError::InvalidPayload);
    }
    #[cfg(windows)]
    {
        decrypt_raw_with_current_user_dpapi(encrypted_payload)
    }
    #[cfg(not(windows))]
    {
        let _ = encrypted_payload;
        Err(CredentialStoreError::UnsupportedPlatform)
    }
}

pub fn decrypt_safe_storage_payload(
    encrypted_payload: &[u8],
) -> Result<SecretValue, CredentialStoreError> {
    if encrypted_payload.is_empty() || encrypted_payload.len() > MAX_DPAPI_PAYLOAD_SIZE {
        return Err(CredentialStoreError::InvalidPayload);
    }

    #[cfg(windows)]
    {
        decrypt_with_current_user_dpapi(encrypted_payload)
    }

    #[cfg(not(windows))]
    {
        let _ = encrypted_payload;
        Err(CredentialStoreError::UnsupportedPlatform)
    }
}

pub fn decrypt_electron_safe_storage_envelope(
    serialized_envelope: &[u8],
) -> Result<SecretValue, CredentialStoreError> {
    let ciphertext = decode_electron_safe_storage_payload(serialized_envelope)?;
    decrypt_safe_storage_payload(&ciphertext)
}

fn decode_electron_safe_storage_payload(
    serialized_envelope: &[u8],
) -> Result<Vec<u8>, CredentialStoreError> {
    if serialized_envelope.is_empty() || serialized_envelope.len() > MAX_ENVELOPE_SIZE {
        return Err(CredentialStoreError::InvalidEnvelope);
    }

    #[derive(Deserialize)]
    struct ElectronSecretEnvelope {
        version: Option<u32>,
        encrypted: bool,
        value: String,
    }

    let envelope: ElectronSecretEnvelope = serde_json::from_slice(serialized_envelope)
        .map_err(|_| CredentialStoreError::InvalidEnvelope)?;
    if !matches!(envelope.version, None | Some(1)) || !envelope.encrypted {
        return Err(CredentialStoreError::InvalidEnvelope);
    }

    let ciphertext = base64::engine::general_purpose::STANDARD
        .decode(envelope.value)
        .map_err(|_| CredentialStoreError::InvalidEnvelope)?;
    if ciphertext.is_empty() || ciphertext.len() > MAX_DPAPI_PAYLOAD_SIZE {
        return Err(CredentialStoreError::InvalidPayload);
    }
    Ok(ciphertext)
}

pub fn encrypt_electron_safe_storage_envelope(
    plaintext: &str,
) -> Result<Vec<u8>, CredentialStoreError> {
    let plaintext = plaintext.trim();
    if plaintext.is_empty() || plaintext.len() > MAX_DPAPI_PAYLOAD_SIZE {
        return Err(CredentialStoreError::InvalidPlaintext);
    }

    #[cfg(windows)]
    {
        let ciphertext = protect_with_current_user_dpapi(plaintext.as_bytes())?;
        let envelope = serde_json::json!({
            "version": 1,
            "encrypted": true,
            "value": base64::engine::general_purpose::STANDARD.encode(ciphertext)
        });
        serde_json::to_vec(&envelope).map_err(|_| CredentialStoreError::InvalidEnvelope)
    }

    #[cfg(not(windows))]
    {
        let _ = plaintext;
        Err(CredentialStoreError::UnsupportedPlatform)
    }
}

#[cfg(windows)]
struct DpapiOutput(windows_sys::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB);

#[cfg(windows)]
impl Drop for DpapiOutput {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::LocalFree;

        if self.0.pbData.is_null() {
            return;
        }
        unsafe {
            std::ptr::write_bytes(self.0.pbData, 0, self.0.cbData as usize);
            let _ = LocalFree(self.0.pbData.cast());
        }
    }
}

#[cfg(windows)]
fn protect_with_current_user_dpapi(plaintext: &[u8]) -> Result<Vec<u8>, CredentialStoreError> {
    use std::ptr;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(plaintext.len())
            .map_err(|_| CredentialStoreError::InvalidPlaintext)?,
        pbData: plaintext.as_ptr().cast_mut(),
    };
    let mut output = DpapiOutput(CRYPT_INTEGER_BLOB::default());
    let succeeded = unsafe {
        CryptProtectData(
            &input,
            ptr::null(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output.0,
        )
    };
    if succeeded == 0 || output.0.pbData.is_null() || output.0.cbData == 0 {
        return Err(CredentialStoreError::EncryptionFailed);
    }

    let ciphertext =
        unsafe { std::slice::from_raw_parts(output.0.pbData, output.0.cbData as usize).to_vec() };
    Ok(ciphertext)
}

#[cfg(windows)]
fn decrypt_raw_with_current_user_dpapi(
    encrypted_payload: &[u8],
) -> Result<Zeroizing<Vec<u8>>, CredentialStoreError> {
    use std::{ptr, slice};
    use windows_sys::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(encrypted_payload.len())
            .map_err(|_| CredentialStoreError::InvalidPayload)?,
        pbData: encrypted_payload.as_ptr().cast_mut(),
    };
    let mut output = DpapiOutput(CRYPT_INTEGER_BLOB::default());
    let succeeded = unsafe {
        CryptUnprotectData(
            &input,
            ptr::null_mut(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output.0,
        )
    };
    if succeeded == 0 || output.0.pbData.is_null() || output.0.cbData == 0 {
        return Err(CredentialStoreError::DecryptionFailed);
    }

    Ok(unsafe {
        Zeroizing::new(slice::from_raw_parts(output.0.pbData, output.0.cbData as usize).to_vec())
    })
}

#[cfg(windows)]
fn decrypt_with_current_user_dpapi(
    encrypted_payload: &[u8],
) -> Result<SecretValue, CredentialStoreError> {
    let plaintext = decrypt_raw_with_current_user_dpapi(encrypted_payload)?;
    let text =
        std::str::from_utf8(plaintext.as_slice()).map_err(|_| CredentialStoreError::InvalidUtf8)?;
    Ok(SecretValue(Zeroizing::new(text.to_owned())))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

    struct TestProfile(PathBuf);

    impl TestProfile {
        fn create() -> Self {
            let path = std::env::temp_dir().join(format!(
                "kirea-credentials-test-{}-{}",
                std::process::id(),
                NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).expect("create isolated credential profile");
            Self(path)
        }
    }

    impl Drop for TestProfile {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn encrypt_with_current_user_dpapi(plaintext: &[u8]) -> Vec<u8> {
        protect_with_current_user_dpapi(plaintext).expect("encrypt DPAPI test fixture")
    }

    #[test]
    fn decrypts_current_user_dpapi_payload() {
        let expected = "synthetic-kirea-credential";
        let encrypted = encrypt_with_current_user_dpapi(expected.as_bytes());

        let secret = decrypt_safe_storage_payload(&encrypted).expect("decrypt fixture");

        assert_eq!(secret.expose_secret(), expected);
    }

    #[test]
    fn stores_credentials_in_the_existing_electron_file_layout() {
        let profile = TestProfile::create();
        let store = CredentialStore::new(profile.0.clone());

        assert!(store
            .set(CredentialKind::Civitai, "  synthetic-civitai-token  ")
            .expect("store credential"));
        assert!(store
            .set(CredentialKind::Civitai, "replacement-civitai-token")
            .expect("replace credential"));
        let secret = store
            .get(CredentialKind::Civitai)
            .expect("read stored credential")
            .expect("credential exists");

        assert_eq!(secret.expose_secret(), "replacement-civitai-token");
        let secret_file = profile.0.join("secrets").join("civitai.json");
        assert!(secret_file.is_file());
        let persisted = fs::read_to_string(secret_file).expect("read encrypted fixture");
        assert!(persisted.contains("\"encrypted\":true"));
        assert!(!persisted.contains("replacement-civitai-token"));
        assert_eq!(
            fs::read_dir(profile.0.join("secrets"))
                .expect("list secret directory")
                .count(),
            1,
            "atomic save leaves no temporary files"
        );
    }

    #[test]
    fn missing_credentials_do_not_create_profile_files_and_empty_set_clears() {
        let profile = TestProfile::create();
        let store = CredentialStore::new(profile.0.clone());

        assert!(store
            .get(CredentialKind::HuggingFace)
            .expect("read missing credential")
            .is_none());
        assert!(!profile.0.join("secrets").exists());
        assert!(store
            .set(CredentialKind::HuggingFace, "synthetic-hf-token")
            .expect("store credential"));
        assert!(!store
            .set(CredentialKind::HuggingFace, "   ")
            .expect("clear empty credential"));
        assert!(!store
            .has_secret(CredentialKind::HuggingFace)
            .expect("check cleared credential"));
    }

    #[test]
    fn credential_presence_does_not_require_dpapi_decryption() {
        let profile = TestProfile::create();
        let secret_dir = profile.0.join("secrets");
        fs::create_dir(&secret_dir).expect("create isolated secrets directory");
        let envelope = serde_json::json!({
            "version": 1,
            "encrypted": true,
            "value": base64::engine::general_purpose::STANDARD.encode([1, 2, 3])
        });
        fs::write(
            secret_dir.join("civitai.json"),
            serde_json::to_vec(&envelope).expect("serialize encrypted fixture"),
        )
        .expect("write encrypted fixture");
        let store = CredentialStore::new(profile.0.clone());

        assert!(store
            .has_secret(CredentialKind::Civitai)
            .expect("check encrypted credential presence"));
        assert!(matches!(
            store.get(CredentialKind::Civitai),
            Err(CredentialStoreError::DecryptionFailed)
        ));
    }

    #[test]
    fn refuses_plaintext_secret_files() {
        let profile = TestProfile::create();
        let secret_dir = profile.0.join("secrets");
        fs::create_dir(&secret_dir).expect("create isolated secrets directory");
        fs::write(
            secret_dir.join("civitai.json"),
            br#"{"version":1,"encrypted":false,"value":"plaintext"}"#,
        )
        .expect("write plaintext fixture");
        let store = CredentialStore::new(profile.0.clone());

        assert!(matches!(
            store.get(CredentialKind::Civitai),
            Err(CredentialStoreError::InvalidEnvelope)
        ));
    }

    #[test]
    fn refuses_secret_directory_junctions() {
        let profile = TestProfile::create();
        let outside = TestProfile::create();
        let junction = profile.0.join("secrets");
        let outside_secrets = outside.0.join("secrets");
        fs::create_dir(&outside_secrets).expect("create external fixture directory");
        fs::write(
            outside_secrets.join("civitai.json"),
            encrypt_electron_safe_storage_envelope("synthetic-external-token")
                .expect("encrypt fixture"),
        )
        .expect("write encrypted fixture");
        let quote_path = |path: &Path| format!("'{}'", path.to_string_lossy().replace('\'', "''"));
        let script = format!(
            "$ErrorActionPreference = 'Stop'; New-Item -ItemType Junction -Path {} -Target {} | Out-Null",
            quote_path(&junction),
            quote_path(&outside_secrets)
        );
        let result = Command::new("powershell.exe")
            .arg("-NoProfile")
            .arg("-NonInteractive")
            .arg("-Command")
            .arg(script)
            .output()
            .expect("run PowerShell to create an isolated directory junction");
        assert!(
            result.status.success(),
            "failed to create isolated directory junction: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let store = CredentialStore::new(profile.0.clone());

        assert!(matches!(
            store.get(CredentialKind::Civitai),
            Err(CredentialStoreError::ReparsePoint(_))
        ));
        fs::remove_dir(&junction).expect("remove isolated directory junction");
    }

    #[test]
    fn decrypts_electron_safe_storage_envelope() {
        let expected = "synthetic-kirea-credential";
        let ciphertext = encrypt_with_current_user_dpapi(expected.as_bytes());
        let envelope = serde_json::json!({
            "version": 1,
            "encrypted": true,
            "value": base64::engine::general_purpose::STANDARD.encode(ciphertext)
        });

        let secret = decrypt_electron_safe_storage_envelope(
            &serde_json::to_vec(&envelope).expect("serialize Electron envelope"),
        )
        .expect("decrypt Electron envelope");

        assert_eq!(secret.expose_secret(), expected);
    }

    #[test]
    fn writes_a_decryptable_electron_safe_storage_envelope() {
        let serialized = encrypt_electron_safe_storage_envelope("  synthetic-kirea-credential  ")
            .expect("encrypt credential");
        let envelope: serde_json::Value =
            serde_json::from_slice(&serialized).expect("parse output envelope");

        assert_eq!(envelope["version"], 1);
        assert_eq!(envelope["encrypted"], true);
        assert!(envelope["value"]
            .as_str()
            .is_some_and(|value| !value.is_empty()));
        assert_eq!(
            decrypt_electron_safe_storage_envelope(&serialized)
                .expect("decrypt output envelope")
                .expose_secret(),
            "synthetic-kirea-credential"
        );
    }

    #[test]
    fn refuses_plaintext_and_unsupported_electron_envelopes() {
        for envelope in [
            serde_json::json!({"version": 1, "encrypted": false, "value": "plaintext"}),
            serde_json::json!({"version": 2, "encrypted": true, "value": "AA=="}),
            serde_json::json!({"version": 1, "encrypted": true, "value": "not base64!"}),
        ] {
            assert!(matches!(
                decrypt_electron_safe_storage_envelope(
                    &serde_json::to_vec(&envelope).expect("serialize invalid envelope")
                ),
                Err(CredentialStoreError::InvalidEnvelope)
            ));
        }
    }

    #[test]
    fn rejects_payloads_that_are_not_current_user_dpapi_ciphertext() {
        assert!(matches!(
            decrypt_safe_storage_payload(b"not DPAPI ciphertext"),
            Err(CredentialStoreError::DecryptionFailed)
        ));
    }

    #[test]
    fn rejects_decrypted_payloads_that_are_not_utf8() {
        let encrypted = encrypt_with_current_user_dpapi(&[0xff]);

        assert!(matches!(
            decrypt_safe_storage_payload(&encrypted),
            Err(CredentialStoreError::InvalidUtf8)
        ));
    }

    #[test]
    fn rejects_empty_and_oversized_ciphertext_without_calling_dpapi() {
        assert!(matches!(
            decrypt_safe_storage_payload(&[]),
            Err(CredentialStoreError::InvalidPayload)
        ));
        assert!(matches!(
            decrypt_safe_storage_payload(&vec![0; 16 * 1024 + 1]),
            Err(CredentialStoreError::InvalidPayload)
        ));
    }

    #[test]
    fn round_trips_electron_v10_oscrypt_envelope_with_local_state_key() {
        let profile = TestProfile::create();
        let raw_aes_key = [0x42_u8; 32];
        let dpapi_wrapped_key = encrypt_with_current_user_dpapi(&raw_aes_key);
        let mut encrypted_key = b"DPAPI".to_vec();
        encrypted_key.extend_from_slice(&dpapi_wrapped_key);
        let local_state = serde_json::json!({
            "os_crypt": {
                "encrypted_key": base64::engine::general_purpose::STANDARD.encode(encrypted_key)
            }
        });
        fs::write(
            profile.0.join("Local State"),
            serde_json::to_vec(&local_state).expect("serialize Local State"),
        )
        .expect("write Local State");

        let store = CredentialStore::new(profile.0.clone());
        assert_eq!(
            store.status(CredentialKind::Civitai),
            CredentialStatus::Missing
        );

        assert!(store
            .set(CredentialKind::Civitai, "synthetic-electron-v10-key")
            .expect("encrypt and save v10 key"));
        assert_eq!(store.status(CredentialKind::Civitai), CredentialStatus::Ok);

        let raw_envelope: serde_json::Value = serde_json::from_slice(
            &fs::read(profile.0.join("secrets").join("civitai.json")).expect("read secret file"),
        )
        .expect("parse secret envelope");
        let payload = base64::engine::general_purpose::STANDARD
            .decode(raw_envelope["value"].as_str().expect("base64 value"))
            .expect("decode base64 value");
        assert!(payload.starts_with(b"v10"));

        let decrypted = store
            .get(CredentialKind::Civitai)
            .expect("decrypt v10 key")
            .expect("secret exists");
        assert_eq!(decrypted.expose_secret(), "synthetic-electron-v10-key");
    }

    #[test]
    fn reports_needs_reauth_without_deleting_unreadable_secret() {
        let profile = TestProfile::create();
        let secret_dir = profile.0.join("secrets");
        fs::create_dir(&secret_dir).expect("create secrets dir");
        let secret_path = secret_dir.join("civitai.json");
        let original = serde_json::to_vec(&serde_json::json!({
            "version": 1,
            "encrypted": true,
            "value": base64::engine::general_purpose::STANDARD.encode(b"v10invalid-ciphertext-payload-1234567890")
        }))
        .expect("serialize fixture");
        fs::write(&secret_path, &original).expect("write fixture");

        let store = CredentialStore::new(profile.0.clone());
        assert!(matches!(
            store.status(CredentialKind::Civitai),
            CredentialStatus::NeedsReauth(_)
        ));
        assert_eq!(
            fs::read(&secret_path).expect("secret file must remain intact"),
            original
        );
    }
}
