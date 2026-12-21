// Mirror of src/main/workflows/workflow-archive.ts — hand-parsed ZIP central
// directory inspection for workflow imports, with the Electron archive limits
// and byte-identical user-visible error strings. The Electron file stays the
// fallback for the untouched bundling features.
#![allow(dead_code)]

use std::io::Read;

const EOCD_SIGNATURE: u32 = 0x0605_4b50;
const CENTRAL_SIGNATURE: u32 = 0x0201_4b50;
const LOCAL_SIGNATURE: u32 = 0x0403_4b50;

pub(crate) struct ArchiveLimits {
    pub max_entries: u64,
    pub max_entry_uncompressed_bytes: u64,
    pub max_total_uncompressed_bytes: u64,
    pub max_path_depth: usize,
    pub max_compression_ratio: f64,
    pub ratio_check_threshold: u64,
}

pub(crate) const ARCHIVE_LIMITS: ArchiveLimits = ArchiveLimits {
    max_entries: 200,
    max_entry_uncompressed_bytes: 8 * 1024 * 1024,
    max_total_uncompressed_bytes: 64 * 1024 * 1024,
    max_path_depth: 8,
    max_compression_ratio: 200.0,
    ratio_check_threshold: 2 * 1024 * 1024,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WorkflowArchiveEntry {
    pub path: String,
    pub file_name: String,
    pub kind: &'static str,
    pub method: u16,
    pub compressed_size: u32,
    pub uncompressed_size: u32,
    pub crc32: u32,
    pub local_header_offset: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct WorkflowArchiveInspection {
    pub entries: Vec<WorkflowArchiveEntry>,
    pub json_entries: Vec<WorkflowArchiveEntry>,
    pub warnings: Vec<String>,
}

fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    for (index, slot) in table.iter_mut().enumerate() {
        let mut value = index as u32;
        for _ in 0..8 {
            value = if value & 1 != 0 {
                0xedb8_8320 ^ (value >> 1)
            } else {
                value >> 1
            };
        }
        *slot = value;
    }
    table
}

pub(crate) fn crc32(buffer: &[u8]) -> u32 {
    let table = crc_table();
    let mut crc = 0xffff_ffffu32;
    for &byte in buffer {
        crc = table[((crc ^ byte as u32) & 0xff) as usize] ^ (crc >> 8);
    }
    crc ^ 0xffff_ffff
}

fn u16_at(buffer: &[u8], offset: usize) -> Option<u16> {
    let slice = buffer.get(offset..offset + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn u32_at(buffer: &[u8], offset: usize) -> Option<u32> {
    let slice = buffer.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

pub(crate) fn assert_safe_archive_path(raw: &str) -> Result<String, String> {
    let name = raw.replace('\\', "/");
    if name.trim().is_empty() {
        return Err("Archive contains an entry with an empty path.".into());
    }
    if name.contains('\u{0000}') {
        return Err("Archive contains a path with a null byte.".into());
    }
    if name.starts_with('/') || name.starts_with("//") || regex_lite_drive_root(&name) {
        return Err(format!("Archive contains an absolute path: '{raw}'."));
    }
    let parts: Vec<&str> = name.split('/').filter(|part| !part.is_empty()).collect();
    if parts.is_empty() {
        return Err(format!("Archive contains an invalid path: '{raw}'."));
    }
    if parts.len() > ARCHIVE_LIMITS.max_path_depth {
        return Err(format!("Archive path is nested too deeply: '{raw}'."));
    }
    for part in &parts {
        if *part == "." || *part == ".." {
            return Err(format!("Archive contains a path traversal entry: '{raw}'."));
        }
        if part
            .chars()
            .any(|ch| matches!(ch, '<' | '>' | ':' | '"' | '|' | '?' | '*') || (ch as u32) < 0x20)
        {
            return Err(format!("Archive contains an unsafe path segment: '{raw}'."));
        }
    }
    Ok(parts.join("/"))
}

// JS /^[A-Za-z]:/ — a Windows drive prefix.
fn regex_lite_drive_root(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn has_extension(file_name: &str, extensions: &[&str]) -> bool {
    let lower = file_name.to_lowercase();
    extensions
        .iter()
        .any(|ext| lower.ends_with(&format!(".{ext}")))
}

fn classify_entry(file_name: &str) -> &'static str {
    if has_extension(file_name, &["json"]) {
        return "json";
    }
    if has_extension(
        file_name,
        &["png", "jpg", "jpeg", "webp", "gif", "bmp", "avif"],
    ) {
        return "image";
    }
    if has_extension(
        file_name,
        &["zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "xz"],
    ) {
        return "nested-archive";
    }
    if has_extension(
        file_name,
        &[
            "exe", "dll", "com", "bat", "cmd", "ps1", "sh", "bash", "py", "pyc", "js", "mjs",
            "cjs", "vbs", "scr", "msi", "jar",
        ],
    ) {
        return "executable";
    }
    "other"
}

fn find_end_of_central_directory(buffer: &[u8]) -> Result<usize, String> {
    const MISSING: &str =
        "The archive is not a valid ZIP file (missing end-of-central-directory record).";
    if buffer.len() < 22 {
        return Err(MISSING.into());
    }
    let minimum = buffer.len().saturating_sub(0xffff + 22);
    let mut offset = buffer.len() - 22;
    while offset >= minimum {
        if u32_at(buffer, offset) == Some(EOCD_SIGNATURE) {
            return Ok(offset);
        }
        if offset == 0 {
            break;
        }
        offset -= 1;
    }
    Err(MISSING.into())
}

pub(crate) fn inspect_workflow_archive(buffer: &[u8]) -> Result<WorkflowArchiveInspection, String> {
    let eocd = find_end_of_central_directory(buffer)?;
    let read = |offset: usize, width: usize| -> Option<u32> {
        if width == 2 {
            u16_at(buffer, offset).map(u32::from)
        } else {
            u32_at(buffer, offset)
        }
    };
    let disk_number = read(eocd + 4, 2).ok_or_else(corrupt_eof)?;
    let central_disk = read(eocd + 6, 2).ok_or_else(corrupt_eof)?;
    let entries_on_disk = read(eocd + 8, 2).ok_or_else(corrupt_eof)?;
    let total_entries = read(eocd + 10, 2).ok_or_else(corrupt_eof)?;
    let central_size = read(eocd + 12, 4).ok_or_else(corrupt_eof)?;
    let central_offset = read(eocd + 16, 4).ok_or_else(corrupt_eof)?;
    let comment_length = read(eocd + 20, 2).ok_or_else(corrupt_eof)?;

    if disk_number != 0 || central_disk != 0 || entries_on_disk != total_entries {
        return Err("Multi-disk ZIP archives are not supported.".into());
    }
    if total_entries == 0xffff
        || entries_on_disk == 0xffff
        || central_size == 0xffff_ffff
        || central_offset == 0xffff_ffff
    {
        return Err("ZIP64 archives are not supported for workflow import.".into());
    }
    if total_entries > ARCHIVE_LIMITS.max_entries as u32 {
        return Err(format!(
            "The archive contains {total_entries} entries; the workflow import limit is {}.",
            ARCHIVE_LIMITS.max_entries
        ));
    }
    if eocd as u64 + 22 + comment_length as u64 > buffer.len() as u64 {
        return Err("The archive is corrupt (invalid end-of-central-directory comment).".into());
    }
    let central_end = central_offset as u64 + central_size as u64;
    if central_end > buffer.len() as u64 {
        return Err("The archive is corrupt (central directory is out of bounds).".into());
    }

    let total = total_entries as usize;
    let mut entries: Vec<WorkflowArchiveEntry> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut total_uncompressed: u64 = 0;
    let mut offset = central_offset as usize;

    for _index in 0..total {
        if offset + 46 > buffer.len() {
            return Err("The archive is corrupt (truncated central directory).".into());
        }
        if u32_at(buffer, offset) != Some(CENTRAL_SIGNATURE) {
            return Err("The archive is corrupt (invalid central directory signature).".into());
        }
        let flags = u16_at(buffer, offset + 8).ok_or_else(corrupt_eof)?;
        let method = u16_at(buffer, offset + 10).ok_or_else(corrupt_eof)?;
        let crc = u32_at(buffer, offset + 16).ok_or_else(corrupt_eof)?;
        let compressed_size = u32_at(buffer, offset + 20).ok_or_else(corrupt_eof)?;
        let uncompressed_size = u32_at(buffer, offset + 24).ok_or_else(corrupt_eof)?;
        let name_length = u16_at(buffer, offset + 28).ok_or_else(corrupt_eof)? as usize;
        let extra_length = u16_at(buffer, offset + 30).ok_or_else(corrupt_eof)? as usize;
        let entry_comment_length = u16_at(buffer, offset + 32).ok_or_else(corrupt_eof)? as usize;
        let disk_start = u16_at(buffer, offset + 34).ok_or_else(corrupt_eof)?;
        let external_attributes = u32_at(buffer, offset + 38).ok_or_else(corrupt_eof)?;
        let local_header_offset = u32_at(buffer, offset + 42).ok_or_else(corrupt_eof)?;
        let entry_end = offset + 46 + name_length + extra_length + entry_comment_length;
        if entry_end > buffer.len() {
            return Err(
                "The archive is corrupt (entry name or extra data is out of bounds).".into(),
            );
        }
        let raw_name =
            String::from_utf8_lossy(&buffer[offset + 46..offset + 46 + name_length]).into_owned();
        offset = entry_end;

        if disk_start != 0 {
            return Err("Multi-disk ZIP archives are not supported.".into());
        }
        if flags & 0x0001 != 0 || flags & 0x0040 != 0 {
            return Err(format!(
                "Archive entry '{raw_name}' is encrypted; encrypted archives are not supported."
            ));
        }
        let is_directory = raw_name.ends_with('/')
            || raw_name.ends_with('\\')
            || (external_attributes & 0x10) != 0;
        let safe_path = assert_safe_archive_path(&raw_name)?;
        if is_directory {
            continue;
        }

        let mode = (external_attributes >> 16) & 0xffff;
        if mode & 0o170000 == 0o120000 {
            return Err(format!(
                "Archive entry '{raw_name}' is a symbolic link; symbolic links are not allowed."
            ));
        }
        if compressed_size == 0 && uncompressed_size > 0 {
            return Err(format!(
                "Archive entry '{raw_name}' has an invalid compressed size."
            ));
        }
        if uncompressed_size as u64 > ARCHIVE_LIMITS.max_entry_uncompressed_bytes {
            return Err(format!(
                "Archive entry '{raw_name}' expands to {uncompressed_size} bytes, above the per-file limit."
            ));
        }
        if uncompressed_size as u64 > ARCHIVE_LIMITS.ratio_check_threshold
            && compressed_size > 0
            && uncompressed_size as f64 / compressed_size as f64
                > ARCHIVE_LIMITS.max_compression_ratio
        {
            return Err(format!(
                "Archive entry '{raw_name}' has an unsafe compression ratio."
            ));
        }
        total_uncompressed += uncompressed_size as u64;
        if total_uncompressed > ARCHIVE_LIMITS.max_total_uncompressed_bytes {
            return Err("The archive expands beyond the total uncompressed size limit.".into());
        }

        let file_name = safe_path
            .rsplit('/')
            .next()
            .unwrap_or(&safe_path)
            .to_string();
        let kind = classify_entry(&file_name);
        if kind == "nested-archive" {
            warnings.push(format!(
                "Nested archive '{safe_path}' was ignored; Kirea does not extract nested archives."
            ));
        } else if kind == "executable" {
            warnings.push(format!(
                "Executable '{safe_path}' was ignored; Kirea never extracts or runs archive programs."
            ));
        }

        entries.push(WorkflowArchiveEntry {
            path: safe_path,
            file_name,
            kind,
            method,
            compressed_size,
            uncompressed_size,
            crc32: crc,
            local_header_offset,
        });
    }

    let json_entries = entries
        .iter()
        .filter(|entry| entry.kind == "json")
        .cloned()
        .collect();
    Ok(WorkflowArchiveInspection {
        entries,
        json_entries,
        warnings,
    })
}

fn corrupt_eof() -> String {
    "The archive is corrupt (truncated central directory).".into()
}

pub(crate) fn read_workflow_archive_json(
    buffer: &[u8],
    entry: &WorkflowArchiveEntry,
) -> Result<String, String> {
    if entry.kind != "json" {
        return Err("Only JSON workflow entries can be read from an archive.".into());
    }
    if entry.method != 0 && entry.method != 8 {
        return Err(format!(
            "Archive entry '{}' uses an unsupported compression method ({}).",
            entry.path, entry.method
        ));
    }
    let local = entry.local_header_offset as usize;
    if local + 30 > buffer.len() {
        return Err("The archive is corrupt (local file header is out of bounds).".into());
    }
    if u32_at(buffer, local) != Some(LOCAL_SIGNATURE) {
        return Err("The archive is corrupt (invalid local file header).".into());
    }
    let name_length = u16_at(buffer, local + 26).ok_or_else(corrupt_local)? as usize;
    let extra_length = u16_at(buffer, local + 28).ok_or_else(corrupt_local)? as usize;
    let data_start = local + 30 + name_length + extra_length;
    let data_end = data_start + entry.compressed_size as usize;
    if data_end > buffer.len() {
        return Err("The archive is corrupt (compressed data is out of bounds).".into());
    }
    let compressed = &buffer[data_start..data_end];

    let output: Vec<u8> = if entry.method == 0 {
        compressed.to_vec()
    } else {
        let mut decoded = Vec::new();
        let limit = ARCHIVE_LIMITS.max_entry_uncompressed_bytes as usize + 1;
        let reader = flate2::read::DeflateDecoder::new(compressed).take(limit as u64);
        let mut reader = reader;
        reader
            .read_to_end(&mut decoded)
            .map_err(|_| decompress_error(&entry.path))?;
        if decoded.len() > ARCHIVE_LIMITS.max_entry_uncompressed_bytes as usize {
            return Err(decompress_error(&entry.path));
        }
        decoded
    };
    if output.len() as u64 != entry.uncompressed_size as u64 {
        return Err(format!(
            "Archive entry '{}' has an unexpected uncompressed size.",
            entry.path
        ));
    }
    if crc32(&output) != entry.crc32 {
        return Err(format!(
            "Archive entry '{}' failed its CRC check; the archive is corrupt.",
            entry.path
        ));
    }
    Ok(String::from_utf8_lossy(&output).into_owned())
}

fn corrupt_local() -> String {
    "The archive is corrupt (local file header is out of bounds).".into()
}

fn decompress_error(path: &str) -> String {
    format!("Archive entry '{path}' could not be decompressed; the archive may be corrupt.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::DeflateEncoder;
    use flate2::Compression;
    use std::io::Write;

    struct RawEntry {
        name: String,
        data: Vec<u8>,
        method: u16,
        flags: u16,
        external_attributes: u32,
        force_compressed_size: Option<u32>,
        force_uncompressed_size: Option<u32>,
        symlink_mode: bool,
    }

    impl RawEntry {
        fn stored(name: &str, data: &[u8]) -> Self {
            Self {
                name: name.to_string(),
                data: data.to_vec(),
                method: 0,
                flags: 0,
                external_attributes: 0,
                force_compressed_size: None,
                force_uncompressed_size: None,
                symlink_mode: false,
            }
        }
    }

    fn deflate(data: &[u8]) -> Vec<u8> {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    fn build_zip(entries: &[RawEntry]) -> Vec<u8> {
        let mut local_headers: Vec<(u32, Vec<u8>, u32, u32)> = Vec::new(); // offset, name, comp, uncomp
        let mut buffer: Vec<u8> = Vec::new();
        for entry in entries {
            let payload = if entry.method == 8 {
                deflate(&entry.data)
            } else {
                entry.data.clone()
            };
            let compressed_size = entry.force_compressed_size.unwrap_or(payload.len() as u32);
            let uncompressed_size = entry
                .force_uncompressed_size
                .unwrap_or(entry.data.len() as u32);
            let offset = buffer.len() as u32;
            let name = entry.name.as_bytes();
            buffer.extend_from_slice(&LOCAL_SIGNATURE.to_le_bytes());
            buffer.extend_from_slice(&[20, 0]); // version needed
            buffer.extend_from_slice(&entry.flags.to_le_bytes());
            buffer.extend_from_slice(&entry.method.to_le_bytes());
            buffer.extend_from_slice(&[0, 0, 0, 0]); // time/date
            buffer.extend_from_slice(&crc32(&entry.data).to_le_bytes());
            buffer.extend_from_slice(&compressed_size.to_le_bytes());
            buffer.extend_from_slice(&uncompressed_size.to_le_bytes());
            buffer.extend_from_slice(&(name.len() as u16).to_le_bytes());
            buffer.extend_from_slice(&0u16.to_le_bytes()); // extra
            buffer.extend_from_slice(name);
            buffer.extend_from_slice(&payload);
            local_headers.push((
                offset,
                name.to_vec(),
                if entry.method == 8 {
                    entry.force_compressed_size.unwrap_or(payload.len() as u32)
                } else {
                    compressed_size
                },
                uncompressed_size,
            ));
        }
        let central_offset = buffer.len() as u32;
        for ((offset, name, compressed_size, uncompressed_size), entry) in
            local_headers.iter().zip(entries.iter())
        {
            buffer.extend_from_slice(&CENTRAL_SIGNATURE.to_le_bytes());
            buffer.extend_from_slice(&[20, 0]); // version made
            buffer.extend_from_slice(&[20, 0]); // version needed
            buffer.extend_from_slice(&entry.flags.to_le_bytes());
            buffer.extend_from_slice(&entry.method.to_le_bytes());
            buffer.extend_from_slice(&[0, 0, 0, 0]);
            buffer.extend_from_slice(&crc32(&entry.data).to_le_bytes());
            buffer.extend_from_slice(&compressed_size.to_le_bytes());
            buffer.extend_from_slice(&uncompressed_size.to_le_bytes());
            buffer.extend_from_slice(&(name.len() as u16).to_le_bytes());
            buffer.extend_from_slice(&0u16.to_le_bytes()); // extra
            buffer.extend_from_slice(&0u16.to_le_bytes()); // comment
            buffer.extend_from_slice(&0u16.to_le_bytes()); // disk start
            buffer.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
            let external = if entry.symlink_mode {
                entry.external_attributes | (0o120000u32 << 16)
            } else {
                entry.external_attributes
            };
            buffer.extend_from_slice(&external.to_le_bytes());
            buffer.extend_from_slice(&offset.to_le_bytes());
            buffer.extend_from_slice(name);
        }
        let central_size = buffer.len() as u32 - central_offset;
        buffer.extend_from_slice(&EOCD_SIGNATURE.to_le_bytes());
        buffer.extend_from_slice(&[0, 0, 0, 0]); // disks
        buffer.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        buffer.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        buffer.extend_from_slice(&central_size.to_le_bytes());
        buffer.extend_from_slice(&central_offset.to_le_bytes());
        buffer.extend_from_slice(&0u16.to_le_bytes()); // comment length
        buffer
    }

    #[test]
    fn inspects_stored_and_deflated_json_entries() {
        let json = b"{\"nodes\":[]}";
        let zip = build_zip(&[
            {
                let mut stored = RawEntry::stored("workflow.json", json);
                stored.external_attributes = 0;
                stored
            },
            RawEntry {
                name: "nested/deflated.json".into(),
                data: json.to_vec(),
                method: 8,
                flags: 0,
                external_attributes: 0,
                force_compressed_size: None,
                force_uncompressed_size: None,
                symlink_mode: false,
            },
            RawEntry::stored("run.exe", b"MZ"),
            RawEntry::stored("inner.zip", b"PK"),
            RawEntry::stored("assets/", b""),
        ]);
        let inspection = inspect_workflow_archive(&zip).expect("inspect");
        assert_eq!(inspection.entries.len(), 4);
        let paths: Vec<&str> = inspection
            .entries
            .iter()
            .map(|entry| entry.path.as_str())
            .collect();
        assert_eq!(
            paths,
            vec![
                "workflow.json",
                "nested/deflated.json",
                "run.exe",
                "inner.zip"
            ]
        );
        assert_eq!(inspection.json_entries.len(), 2);
        assert_eq!(
            inspection.warnings,
            vec![
                "Executable 'run.exe' was ignored; Kirea never extracts or runs archive programs.",
                "Nested archive 'inner.zip' was ignored; Kirea does not extract nested archives.",
            ]
        );
        let deflated = inspection
            .json_entries
            .iter()
            .find(|entry| entry.method == 8)
            .expect("deflated entry");
        assert_eq!(
            read_workflow_archive_json(&zip, deflated).unwrap(),
            "{\"nodes\":[]}"
        );
    }

    #[test]
    fn rejects_traversal_absolute_and_symlink_entries() {
        let mut slip = RawEntry::stored("../evil.json", b"{}");
        slip.external_attributes = 0;
        let zip = build_zip(&[slip]);
        assert_eq!(
            inspect_workflow_archive(&zip).unwrap_err(),
            "Archive contains a path traversal entry: '../evil.json'."
        );

        let absolute = RawEntry {
            name: "/etc/passwd.json".into(),
            ..RawEntry::stored("/etc/passwd.json", b"{}")
        };
        let zip = build_zip(&[absolute]);
        assert_eq!(
            inspect_workflow_archive(&zip).unwrap_err(),
            "Archive contains an absolute path: '/etc/passwd.json'."
        );

        let link = RawEntry {
            name: "link.json".into(),
            symlink_mode: true,
            ..RawEntry::stored("link.json", b"{}")
        };
        let zip = build_zip(&[link]);
        assert_eq!(
            inspect_workflow_archive(&zip).unwrap_err(),
            "Archive entry 'link.json' is a symbolic link; symbolic links are not allowed."
        );
    }

    #[test]
    fn rejects_encrypted_zip64_and_ratio_bombs() {
        let encrypted = RawEntry {
            name: "secret.json".into(),
            flags: 0x0001,
            ..RawEntry::stored("secret.json", b"{}")
        };
        let zip = build_zip(&[encrypted]);
        assert_eq!(
            inspect_workflow_archive(&zip).unwrap_err(),
            "Archive entry 'secret.json' is encrypted; encrypted archives are not supported."
        );

        let zip64 = RawEntry {
            name: "big.json".into(),
            force_compressed_size: Some(0xffff_ffff),
            force_uncompressed_size: Some(0xffff_ffff),
            ..RawEntry::stored("big.json", b"{}")
        };
        let zip = build_zip(&[zip64]);
        // central sizes are sentinels only per-entry; EOCD stays small — instead
        // exercise the dedicated EOCD sentinel path:
        let mut eocd_like = Vec::new();
        eocd_like.extend_from_slice(&EOCD_SIGNATURE.to_le_bytes());
        eocd_like.extend_from_slice(&[0, 0, 0, 0]);
        eocd_like.extend_from_slice(&[0, 0]);
        eocd_like.extend_from_slice(&[0, 0]);
        eocd_like.extend_from_slice(&0xffff_ffffu32.to_le_bytes());
        eocd_like.extend_from_slice(&[0, 0, 0, 0]);
        eocd_like.extend_from_slice(&0u16.to_le_bytes());
        let _ = zip;
        assert_eq!(
            inspect_workflow_archive(&eocd_like).unwrap_err(),
            "ZIP64 archives are not supported for workflow import."
        );

        let ratio = RawEntry {
            name: "bomb.json".into(),
            data: vec![b'x'; 4 * 1024 * 1024],
            force_compressed_size: Some(1024),
            ..RawEntry::stored("bomb.json", &vec![b'x'; 4 * 1024 * 1024])
        };
        let zip = build_zip(&[ratio]);
        assert_eq!(
            inspect_workflow_archive(&zip).unwrap_err(),
            "Archive entry 'bomb.json' has an unsafe compression ratio."
        );
    }

    #[test]
    fn json_read_validates_method_size_and_crc() {
        let zip = build_zip(&[RawEntry::stored("good.json", b"{\"a\":1}")]);
        let inspection = inspect_workflow_archive(&zip).unwrap();
        let entry = &inspection.json_entries[0];
        assert_eq!(
            read_workflow_archive_json(&zip, entry).unwrap(),
            "{\"a\":1}"
        );

        let mut bad_crc_entry = entry.clone();
        bad_crc_entry.crc32 ^= 0xff;
        assert_eq!(
            read_workflow_archive_json(&zip, &bad_crc_entry).unwrap_err(),
            "Archive entry 'good.json' failed its CRC check; the archive is corrupt."
        );

        let mut bad_size_entry = entry.clone();
        bad_size_entry.uncompressed_size += 1;
        assert_eq!(
            read_workflow_archive_json(&zip, &bad_size_entry).unwrap_err(),
            "Archive entry 'good.json' has an unexpected uncompressed size."
        );

        let mut bad_method = entry.clone();
        bad_method.method = 9;
        assert_eq!(
            read_workflow_archive_json(&zip, &bad_method).unwrap_err(),
            "Archive entry 'good.json' uses an unsupported compression method (9)."
        );

        let not_json = WorkflowArchiveEntry {
            kind: "image",
            ..entry.clone()
        };
        assert_eq!(
            read_workflow_archive_json(&zip, &not_json).unwrap_err(),
            "Only JSON workflow entries can be read from an archive."
        );
    }

    #[test]
    fn path_guard_matches_electron_messages() {
        assert_eq!(
            assert_safe_archive_path("  "),
            Err("Archive contains an entry with an empty path.".into())
        );
        assert_eq!(
            assert_safe_archive_path("C:\\evil.json"),
            Err("Archive contains an absolute path: 'C:\\evil.json'.".into())
        );
        assert_eq!(
            assert_safe_archive_path("a/b/c/d/e/f/g/h/i.json"),
            Err("Archive path is nested too deeply: 'a/b/c/d/e/f/g/h/i.json'.".into())
        );
        assert_eq!(
            assert_safe_archive_path("bad\u{0}name.json"),
            Err("Archive contains a path with a null byte.".into())
        );
        assert_eq!(
            assert_safe_archive_path("dir|pipe.json"),
            Err("Archive contains an unsafe path segment: 'dir|pipe.json'.".into())
        );
        assert_eq!(
            assert_safe_archive_path("./ok.json"),
            Err("Archive contains a path traversal entry: './ok.json'.".into())
        );
        assert_eq!(assert_safe_archive_path("ok.json").unwrap(), "ok.json");
    }
}
