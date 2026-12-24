use crate::path_safety::is_reparse_point;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rusqlite::{params, Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use thiserror::Error;

const LEGACY_APP_DATA_DIRECTORY: &str = "ai-image-studio-desktop";
const SETTINGS_KEY: &str = "app_settings";
const MAX_PATH_LENGTH: usize = 1024;
const MAX_EXTRA_MODEL_DIRS: usize = 24;

#[derive(Debug, Error)]
pub enum SettingsStoreError {
    #[error("The existing Kirea database does not exist: {0}")]
    DatabaseMissing(PathBuf),
    #[error("The configured Kirea database path is not a regular file: {0}")]
    DatabaseNotFile(PathBuf),
    #[error("The configured Kirea database path is a symbolic link or reparse point: {0}")]
    DatabaseReparsePoint(PathBuf),
    #[error("Could not access the Kirea database: {0}")]
    Io(#[from] std::io::Error),
    #[error("SQLite operation failed: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("Settings JSON is invalid: {0}")]
    Json(#[from] serde_json::Error),
    #[error("The existing database has no settings table; refusing to initialize it.")]
    SettingsTableMissing,
    #[error("SQLite integrity check failed: {0}")]
    IntegrityCheck(String),
    #[error("Stored application settings must be a JSON object.")]
    StoredSettingsNotObject,
    #[error("Invalid settings: {0}")]
    InvalidSettings(String),
    #[error("The settings database lock is poisoned.")]
    PoisonedLock,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub runtime_mode: String,
    pub external_comfy_path: String,
    pub comfy_host: String,
    pub comfy_port: u32,
    pub pixel_backend_host: String,
    pub pixel_backend_port: u32,
    pub pixel_backend_workflow_root: String,
    pub managed_comfy_path: String,
    pub auto_start_runtime: bool,
    pub output_directory: String,
    pub extra_model_dirs: Vec<String>,
    pub download_directory: String,
    pub cache_directory: String,
    pub temp_directory: String,
    pub performance_profile: String,
    pub max_active_jobs: u32,
    pub default_batch_size: u32,
    pub enable_memory_warnings: bool,
    pub theme: String,
    pub gallery_layout: String,
    pub startup_page: String,
    pub default_sampler: String,
    pub default_scheduler: String,
    pub default_steps: u32,
    pub default_cfg: f64,
    pub default_output_format: String,
    pub check_updates_automatically: bool,
    pub nsfw_filter: bool,
    #[serde(default)]
    pub civitai_api_key_set: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub huggingface_token_set: Option<bool>,
    #[serde(flatten, default)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingsPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runtime_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_comfy_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comfy_host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comfy_port: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pixel_backend_host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pixel_backend_port: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pixel_backend_workflow_root: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub managed_comfy_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_start_runtime: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_directory: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra_model_dirs: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_directory: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_directory: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temp_directory: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub performance_profile: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource_profile: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource_config: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_active_jobs: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_batch_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enable_memory_warnings: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gallery_layout: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub startup_page: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_sampler: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_scheduler: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_steps: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_cfg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_output_format: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check_updates_automatically: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nsfw_filter: Option<bool>,
}

pub fn default_settings(user_data_dir: &Path, pictures_dir: &Path) -> AppSettings {
    AppSettings {
        runtime_mode: "external".into(),
        external_comfy_path: String::new(),
        comfy_host: "127.0.0.1".into(),
        comfy_port: 8188,
        pixel_backend_host: "127.0.0.1".into(),
        pixel_backend_port: 8189,
        pixel_backend_workflow_root: String::new(),
        managed_comfy_path: user_data_dir
            .join("runtime")
            .join("comfyui-managed")
            .to_string_lossy()
            .into_owned(),
        auto_start_runtime: false,
        output_directory: pictures_dir
            .join("Kirea Studio")
            .to_string_lossy()
            .into_owned(),
        extra_model_dirs: Vec::new(),
        download_directory: user_data_dir
            .join("downloads")
            .to_string_lossy()
            .into_owned(),
        cache_directory: user_data_dir.join("cache").to_string_lossy().into_owned(),
        temp_directory: user_data_dir.join("temp").to_string_lossy().into_owned(),
        performance_profile: "balanced".into(),
        max_active_jobs: 1,
        default_batch_size: 1,
        enable_memory_warnings: true,
        theme: "dark".into(),
        gallery_layout: "comfortable".into(),
        startup_page: "home".into(),
        default_sampler: "dpmpp_2m".into(),
        default_scheduler: "karras".into(),
        default_steps: 24,
        default_cfg: 6.5,
        default_output_format: "png".into(),
        check_updates_automatically: true,
        nsfw_filter: true,
        civitai_api_key_set: false,
        huggingface_token_set: Some(false),
        extra: Map::new(),
    }
}

impl SettingsPatch {
    pub fn parse_json(raw: Value) -> Result<Self, SettingsStoreError> {
        let Some(fields) = raw.as_object() else {
            return Err(SettingsStoreError::InvalidSettings(
                "settings patch must be an object".into(),
            ));
        };
        if fields.values().any(Value::is_null) {
            return Err(SettingsStoreError::InvalidSettings(
                "settings patch fields cannot be null".into(),
            ));
        }

        let patch: Self = serde_json::from_value(raw)?;
        validate_patch(&patch)?;
        Ok(patch)
    }
}

#[derive(Clone)]
pub struct SettingsStore {
    connection: Arc<Mutex<Connection>>,
}

impl SettingsStore {
    pub fn open(database_path: PathBuf) -> Result<Self, SettingsStoreError> {
        let connection = open_existing_database(&database_path)?;
        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
        })
    }

    pub fn legacy_database_path(app_data_directory: &Path) -> PathBuf {
        app_data_directory
            .join(LEGACY_APP_DATA_DIRECTORY)
            .join("kirea-studio.db")
    }

    pub fn load(&self, defaults: &AppSettings) -> Result<AppSettings, SettingsStoreError> {
        let connection = self.lock()?;
        load_from_connection(&connection, defaults)
    }

    pub fn save(
        &self,
        defaults: &AppSettings,
        patch: &SettingsPatch,
    ) -> Result<AppSettings, SettingsStoreError> {
        validate_patch(patch)?;
        let mut connection = self.lock()?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = load_from_connection(&transaction, defaults)?;
        let mut merged = serde_json::to_value(current)?;
        let patch = serde_json::to_value(patch)?;
        merge_objects(&mut merged, patch)?;
        let updated: AppSettings = serde_json::from_value(merged)?;
        validate_settings(&updated)?;
        let serialized = serde_json::to_string(&updated)?;

        transaction.execute(
            "INSERT INTO settings (key, value_json, updated_at)
             VALUES (?1, ?2, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
             ON CONFLICT(key) DO UPDATE SET
               value_json = excluded.value_json,
               updated_at = excluded.updated_at",
            params![SETTINGS_KEY, serialized],
        )?;
        transaction.commit()?;
        Ok(updated)
    }

    fn lock(&self) -> Result<MutexGuard<'_, Connection>, SettingsStoreError> {
        self.connection
            .lock()
            .map_err(|_| SettingsStoreError::PoisonedLock)
    }
}

fn open_existing_database(path: &Path) -> Result<Connection, SettingsStoreError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if is_reparse_point(&metadata) => {
            return Err(SettingsStoreError::DatabaseReparsePoint(path.to_path_buf()));
        }
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Err(SettingsStoreError::DatabaseNotFile(path.to_path_buf())),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Err(SettingsStoreError::DatabaseMissing(path.to_path_buf()));
        }
        Err(error) => return Err(SettingsStoreError::Io(error)),
    }

    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_FULL_MUTEX,
    )?;
    connection.busy_timeout(Duration::from_secs(5))?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    connection.pragma_update(None, "synchronous", "NORMAL")?;
    connection.pragma_update(None, "foreign_keys", "ON")?;

    let integrity: String = connection.pragma_query_value(None, "quick_check", |row| row.get(0))?;
    if integrity != "ok" {
        return Err(SettingsStoreError::IntegrityCheck(integrity));
    }

    let has_settings_table: bool = connection.query_row(
        "SELECT EXISTS(
             SELECT 1 FROM sqlite_master
             WHERE type = 'table' AND name = 'settings'
         )",
        [],
        |row| row.get(0),
    )?;
    if !has_settings_table {
        return Err(SettingsStoreError::SettingsTableMissing);
    }
    Ok(connection)
}

fn load_from_connection(
    connection: &Connection,
    defaults: &AppSettings,
) -> Result<AppSettings, SettingsStoreError> {
    let stored: Option<String> = connection
        .query_row(
            "SELECT value_json FROM settings WHERE key = ?1",
            [SETTINGS_KEY],
            |row| row.get(0),
        )
        .optional()?;

    let mut settings = serde_json::to_value(defaults)?;
    if let Some(stored) = stored {
        let stored: Value = serde_json::from_str(&stored)?;
        merge_objects(&mut settings, stored)?;
    }
    let settings: AppSettings = serde_json::from_value(settings)?;
    validate_settings(&settings)?;
    Ok(settings)
}

fn merge_objects(target: &mut Value, source: Value) -> Result<(), SettingsStoreError> {
    let target = target
        .as_object_mut()
        .ok_or(SettingsStoreError::StoredSettingsNotObject)?;
    let source = source
        .as_object()
        .ok_or(SettingsStoreError::StoredSettingsNotObject)?;
    target.extend(
        source
            .iter()
            .map(|(key, value)| (key.clone(), value.clone())),
    );
    Ok(())
}

fn validate_patch(patch: &SettingsPatch) -> Result<(), SettingsStoreError> {
    if let Some(value) = &patch.runtime_mode {
        require_one_of("runtimeMode", value, &["external", "managed"])?;
    }
    if let Some(value) = &patch.performance_profile {
        require_one_of(
            "performanceProfile",
            value,
            &["balanced", "quality", "memory_saver"],
        )?;
    }
    if let Some(value) = &patch.resource_profile {
        require_one_of(
            "resourceProfile",
            value,
            &["eco", "adaptive", "performance", "custom"],
        )?;
    }
    if let Some(cfg) = &patch.resource_config {
        if !cfg.is_object() {
            return Err(SettingsStoreError::InvalidSettings(
                "resourceConfig must be an object".into(),
            ));
        }
    }
    if let Some(value) = &patch.theme {
        require_one_of("theme", value, &["dark", "light", "system"])?;
    }
    if let Some(value) = &patch.gallery_layout {
        require_one_of("galleryLayout", value, &["comfortable", "compact"])?;
    }
    if let Some(value) = &patch.startup_page {
        require_one_of(
            "startupPage",
            value,
            &[
                "home",
                "explore",
                "create",
                "video",
                "library",
                "characters",
                "stories",
                "pixel",
                "models",
                "workflows",
                "queue",
                "settings",
            ],
        )?;
    }
    if let Some(value) = &patch.default_output_format {
        require_one_of("defaultOutputFormat", value, &["png", "jpeg", "webp"])?;
    }
    for (name, value) in [
        ("externalComfyPath", patch.external_comfy_path.as_ref()),
        (
            "pixelBackendWorkflowRoot",
            patch.pixel_backend_workflow_root.as_ref(),
        ),
        ("managedComfyPath", patch.managed_comfy_path.as_ref()),
        ("outputDirectory", patch.output_directory.as_ref()),
        ("downloadDirectory", patch.download_directory.as_ref()),
        ("cacheDirectory", patch.cache_directory.as_ref()),
        ("tempDirectory", patch.temp_directory.as_ref()),
    ] {
        if let Some(value) = value {
            validate_path_length(name, value)?;
            if matches!(
                name,
                "outputDirectory" | "downloadDirectory" | "cacheDirectory" | "tempDirectory"
            ) && value.is_empty()
            {
                return Err(SettingsStoreError::InvalidSettings(format!(
                    "{name} cannot be empty"
                )));
            }
        }
    }
    for (name, value) in [
        ("comfyHost", patch.comfy_host.as_ref()),
        ("pixelBackendHost", patch.pixel_backend_host.as_ref()),
    ] {
        if let Some(value) = value {
            if !matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "127.0.0.1" | "localhost" | "::1"
            ) {
                return Err(SettingsStoreError::InvalidSettings(format!(
                    "{name} must be a loopback host"
                )));
            }
        }
    }
    for (name, port) in [
        ("comfyPort", patch.comfy_port),
        ("pixelBackendPort", patch.pixel_backend_port),
    ] {
        if let Some(port) = port {
            if !(1024..=65535).contains(&port) {
                return Err(SettingsStoreError::InvalidSettings(format!(
                    "{name} must be between 1024 and 65535"
                )));
            }
        }
    }
    if let Some(paths) = &patch.extra_model_dirs {
        if paths.len() > MAX_EXTRA_MODEL_DIRS {
            return Err(SettingsStoreError::InvalidSettings(
                "extraModelDirs has too many entries".into(),
            ));
        }
        for path in paths {
            validate_path_length("extraModelDirs entry", path)?;
        }
    }
    if let Some(value) = patch.max_active_jobs {
        if !(1..=2).contains(&value) {
            return Err(SettingsStoreError::InvalidSettings(
                "maxActiveJobs must be between 1 and 2".into(),
            ));
        }
    }
    if let Some(value) = patch.default_batch_size {
        if !(1..=4).contains(&value) {
            return Err(SettingsStoreError::InvalidSettings(
                "defaultBatchSize must be between 1 and 4".into(),
            ));
        }
    }
    if let Some(value) = patch.default_steps {
        if !(1..=150).contains(&value) {
            return Err(SettingsStoreError::InvalidSettings(
                "defaultSteps must be between 1 and 150".into(),
            ));
        }
    }
    if let Some(value) = patch.default_cfg {
        if !value.is_finite() || !(0.5..=30.0).contains(&value) {
            return Err(SettingsStoreError::InvalidSettings(
                "defaultCfg must be between 0.5 and 30".into(),
            ));
        }
    }
    for (name, value) in [
        ("defaultSampler", patch.default_sampler.as_ref()),
        ("defaultScheduler", patch.default_scheduler.as_ref()),
    ] {
        if let Some(value) = value {
            if value.is_empty() || value.encode_utf16().count() > 100 {
                return Err(SettingsStoreError::InvalidSettings(format!(
                    "{name} must contain 1 to 100 characters"
                )));
            }
        }
    }
    Ok(())
}

fn validate_settings(settings: &AppSettings) -> Result<(), SettingsStoreError> {
    let patch = SettingsPatch {
        runtime_mode: Some(settings.runtime_mode.clone()),
        external_comfy_path: Some(settings.external_comfy_path.clone()),
        comfy_host: Some(settings.comfy_host.clone()),
        comfy_port: Some(settings.comfy_port),
        pixel_backend_host: Some(settings.pixel_backend_host.clone()),
        pixel_backend_port: Some(settings.pixel_backend_port),
        pixel_backend_workflow_root: Some(settings.pixel_backend_workflow_root.clone()),
        managed_comfy_path: Some(settings.managed_comfy_path.clone()),
        auto_start_runtime: Some(settings.auto_start_runtime),
        output_directory: Some(settings.output_directory.clone()),
        extra_model_dirs: Some(settings.extra_model_dirs.clone()),
        download_directory: Some(settings.download_directory.clone()),
        cache_directory: Some(settings.cache_directory.clone()),
        temp_directory: Some(settings.temp_directory.clone()),
        performance_profile: Some(settings.performance_profile.clone()),
        resource_profile: None,
        resource_config: None,
        max_active_jobs: Some(settings.max_active_jobs),
        default_batch_size: Some(settings.default_batch_size),
        enable_memory_warnings: Some(settings.enable_memory_warnings),
        theme: Some(settings.theme.clone()),
        gallery_layout: Some(settings.gallery_layout.clone()),
        startup_page: Some(settings.startup_page.clone()),
        default_sampler: Some(settings.default_sampler.clone()),
        default_scheduler: Some(settings.default_scheduler.clone()),
        default_steps: Some(settings.default_steps),
        default_cfg: Some(settings.default_cfg),
        default_output_format: Some(settings.default_output_format.clone()),
        check_updates_automatically: Some(settings.check_updates_automatically),
        nsfw_filter: Some(settings.nsfw_filter),
    };
    validate_patch(&patch)
}

fn validate_path_length(name: &str, value: &str) -> Result<(), SettingsStoreError> {
    if value.encode_utf16().count() > MAX_PATH_LENGTH {
        return Err(SettingsStoreError::InvalidSettings(format!(
            "{name} exceeds {MAX_PATH_LENGTH} characters"
        )));
    }
    Ok(())
}

fn require_one_of(name: &str, value: &str, allowed: &[&str]) -> Result<(), SettingsStoreError> {
    if allowed.contains(&value) {
        return Ok(());
    }
    Err(SettingsStoreError::InvalidSettings(format!(
        "{name} has an unsupported value"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, File};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

    struct TestDatabase {
        directory: PathBuf,
        path: PathBuf,
    }

    impl TestDatabase {
        fn create() -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock precedes UNIX epoch")
                .as_nanos();
            let directory = std::env::temp_dir().join(format!(
                "kirea-settings-test-{}-{unique}-{}",
                std::process::id(),
                NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&directory).expect("create isolated test directory");
            let path = directory.join("kirea-studio.db");
            File::create(&path).expect("create isolated SQLite fixture");

            let connection = Connection::open(&path).expect("open fixture");
            connection
                .pragma_update(None, "journal_mode", "WAL")
                .expect("enable WAL for fixture");
            connection
                .execute_batch(
                    "CREATE TABLE settings (
                        key TEXT PRIMARY KEY,
                        value_json TEXT NOT NULL,
                        updated_at TEXT NOT NULL
                    );",
                )
                .expect("create the existing settings table");
            drop(connection);
            Self { directory, path }
        }
    }

    impl Drop for TestDatabase {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.directory);
        }
    }

    fn test_defaults() -> AppSettings {
        AppSettings {
            runtime_mode: "external".into(),
            external_comfy_path: String::new(),
            comfy_host: "127.0.0.1".into(),
            comfy_port: 8188,
            pixel_backend_host: "127.0.0.1".into(),
            pixel_backend_port: 8189,
            pixel_backend_workflow_root: String::new(),
            managed_comfy_path: String::new(),
            auto_start_runtime: false,
            output_directory: "C:\\temp\\out".into(),
            extra_model_dirs: Vec::new(),
            download_directory: "C:\\temp\\downloads".into(),
            cache_directory: "C:\\temp\\cache".into(),
            temp_directory: "C:\\temp\\temp".into(),
            performance_profile: "balanced".into(),
            max_active_jobs: 1,
            default_batch_size: 1,
            enable_memory_warnings: true,
            theme: "dark".into(),
            gallery_layout: "comfortable".into(),
            startup_page: "home".into(),
            default_sampler: "dpmpp_2m".into(),
            default_scheduler: "karras".into(),
            default_steps: 24,
            default_cfg: 6.5,
            default_output_format: "png".into(),
            check_updates_automatically: true,
            nsfw_filter: true,
            civitai_api_key_set: false,
            huggingface_token_set: Some(false),
            extra: Map::new(),
        }
    }

    #[test]
    fn default_settings_keep_the_legacy_directory_layout() {
        let user_data_dir = Path::new("profile");
        let pictures_dir = Path::new("pictures");

        let defaults = default_settings(user_data_dir, pictures_dir);

        assert_eq!(
            defaults.managed_comfy_path,
            user_data_dir
                .join("runtime")
                .join("comfyui-managed")
                .to_string_lossy()
        );
        assert_eq!(
            defaults.output_directory,
            pictures_dir.join("Kirea Studio").to_string_lossy()
        );
        assert_eq!(
            defaults.download_directory,
            user_data_dir.join("downloads").to_string_lossy()
        );
        assert_eq!(
            defaults.cache_directory,
            user_data_dir.join("cache").to_string_lossy()
        );
        assert_eq!(
            defaults.temp_directory,
            user_data_dir.join("temp").to_string_lossy()
        );
        assert_eq!(defaults.comfy_host, "127.0.0.1");
        assert_eq!(defaults.comfy_port, 8188);
    }

    #[test]
    fn settings_round_trip_merges_defaults_and_preserves_unknown_fields() {
        let database = TestDatabase::create();
        let store = SettingsStore::open(database.path.clone()).expect("open fixture");
        let defaults = test_defaults();

        let original = serde_json::json!({
            "theme": "light",
            "futureSetting": {"retained": true}
        });
        let connection = open_existing_database(&database.path).expect("open fixture database");
        connection
            .execute(
                "INSERT INTO settings (key, value_json, updated_at) VALUES (?1, ?2, ?3)",
                params![
                    SETTINGS_KEY,
                    serde_json::to_string(&original).expect("serialize stored settings"),
                    "2026-01-01T00:00:00.000Z"
                ],
            )
            .expect("insert existing settings");
        drop(connection);

        let loaded = store.load(&defaults).expect("load settings");
        assert_eq!(loaded.theme, "light");
        assert_eq!(loaded.extra["futureSetting"]["retained"], true);

        let patch = SettingsPatch::parse_json(serde_json::json!({
            "theme": "dark",
            "defaultSteps": 30
        }))
        .expect("parse valid patch");
        let updated = store.save(&defaults, &patch).expect("save settings");
        assert_eq!(updated.theme, "dark");
        assert_eq!(updated.default_steps, 30);
        assert_eq!(updated.extra["futureSetting"]["retained"], true);

        let reloaded = store.load(&defaults).expect("reload settings");
        assert_eq!(reloaded, updated);
    }

    #[test]
    fn refuses_to_create_a_missing_database() {
        let database = TestDatabase::create();
        fs::remove_file(&database.path).expect("remove fixture database");
        assert!(matches!(
            SettingsStore::open(database.path.clone()),
            Err(SettingsStoreError::DatabaseMissing(_))
        ));
        assert!(!database.path.exists());
    }

    #[test]
    fn refuses_to_initialize_an_existing_database_without_the_settings_table() {
        let database = TestDatabase::create();
        let connection = Connection::open(&database.path).expect("open fixture");
        connection
            .execute("DROP TABLE settings", [])
            .expect("remove fixture settings table");
        drop(connection);

        assert!(matches!(
            SettingsStore::open(database.path.clone()),
            Err(SettingsStoreError::SettingsTableMissing)
        ));

        let connection = Connection::open(&database.path).expect("reopen fixture");
        let table_count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'settings'",
                [],
                |row| row.get(0),
            )
            .expect("check schema remains untouched");
        assert_eq!(table_count, 0);
    }

    #[test]
    fn rejects_invalid_and_unknown_settings_without_writing() {
        let database = TestDatabase::create();
        let store = SettingsStore::open(database.path.clone()).expect("open fixture");
        let defaults = test_defaults();

        let invalid = SettingsPatch {
            comfy_host: Some("192.168.1.25".into()),
            ..SettingsPatch::default()
        };
        assert!(matches!(
            store.save(&defaults, &invalid),
            Err(SettingsStoreError::InvalidSettings(_))
        ));
        assert!(SettingsPatch::parse_json(serde_json::json!({
            "comfyHost": "192.168.1.25"
        }))
        .is_err());

        assert!(SettingsPatch::parse_json(serde_json::json!({
            "theme": "dark",
            "unexpected": true
        }))
        .is_err());
        assert!(SettingsPatch::parse_json(serde_json::json!({
            "theme": null
        }))
        .is_err());
        assert!(SettingsPatch::parse_json(serde_json::json!({
            "cacheDirectory": ""
        }))
        .is_err());

        let connection = open_existing_database(&database.path).expect("open fixture database");
        let count: i64 = connection
            .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
            .expect("count settings rows");
        assert_eq!(count, 0);
    }

    #[test]
    fn reports_corrupt_settings_json_instead_of_silently_using_defaults() {
        let database = TestDatabase::create();
        let connection = open_existing_database(&database.path).expect("open fixture database");
        connection
            .execute(
                "INSERT INTO settings (key, value_json, updated_at) VALUES (?1, ?2, ?3)",
                params![SETTINGS_KEY, "{not-json", "2026-01-01T00:00:00.000Z"],
            )
            .expect("insert corrupt JSON fixture");
        drop(connection);
        let store = SettingsStore::open(database.path.clone()).expect("open fixture");

        assert!(matches!(
            store.load(&test_defaults()),
            Err(SettingsStoreError::Json(_))
        ));
    }

    #[test]
    fn legacy_path_matches_the_electron_user_data_contract() {
        let app_data = Path::new("C:\\Users\\Kirea\\AppData\\Roaming");
        assert_eq!(
            SettingsStore::legacy_database_path(app_data),
            Path::new(
                "C:\\Users\\Kirea\\AppData\\Roaming\\ai-image-studio-desktop\\kirea-studio.db"
            )
        );
    }
}
