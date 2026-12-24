//! Native port of the Electron updater (`src/main/updater/update-service.ts`,
//! `update-preference-store.ts` and the pure helpers in
//! `src/shared/update-utils.ts`). The state machine, preference file, phase
//! names and every user-visible error text mirror the untouched TypeScript
//! source of truth. Transport is the same GitHub Releases feed the shipping
//! Electron app uses (electron-builder's latest.yml on kaelharris/kirea-studio);
//! `Transport::Scripted` drives the differential gate
//! (`scripts/verify-update-node.mjs`) against a fake adapter on the TS side.

use base64::Engine as _;
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha512};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use tauri::{Emitter, Manager};

const OWNER: &str = "kaelharris";
const REPO: &str = "kirea-studio";
const GITHUB_API: &str = "https://api.github.com";
const UA: &str = "KireaStudio/1.1.1";
const STARTUP_DELAY_MS: u64 = 20_000;
const INTERVAL_MS: u64 = 4 * 60 * 60 * 1000;

// ---------------------------------------------------------------------------
// Pure helpers mirroring src/shared/update-utils.ts
// ---------------------------------------------------------------------------

/// parseInt(part, 10): leading-digit prefix parse; NaN becomes 0 downstream.
fn parse_int_prefix(part: &str) -> Option<i64> {
    let trimmed = part.trim_start();
    let negative = trimmed.starts_with('-');
    let digits = trimmed.trim_start_matches(['-', '+']);
    let numeric: String = digits.chars().take_while(|c| c.is_ascii_digit()).collect();
    if numeric.is_empty() {
        return None;
    }
    let value: i64 = numeric.parse().ok()?;
    Some(if negative { -value } else { value })
}

/// Port of `compareVersions` — dotted cores, first-dash prerelease tag with
/// JS `split("-", 2)` segment-discarding semantics, numeric-or-lexicographic
/// prerelease comparison.
pub(crate) fn compare_versions(a: &str, b: &str) -> i32 {
    fn parse(value: &str) -> (Vec<i64>, Vec<String>) {
        let cleaned = value.trim();
        let cleaned = cleaned
            .strip_prefix('v')
            .or_else(|| cleaned.strip_prefix('V'))
            .unwrap_or(cleaned);
        let cleaned = cleaned.split('+').next().unwrap_or("");
        let (core_part, pre_part) = match cleaned.find('-') {
            // JS split("-", 2): everything after the second dash is dropped.
            Some(index) => {
                let tail = &cleaned[index + 1..];
                (
                    &cleaned[..index],
                    Some(tail.split('-').next().unwrap_or("").to_string()),
                )
            }
            None => (cleaned, None),
        };
        let core = core_part
            .split('.')
            .map(|part| parse_int_prefix(part).unwrap_or(0))
            .collect();
        let pre = pre_part
            .map(|p| p.split('.').map(str::to_string).collect())
            .unwrap_or_default();
        (core, pre)
    }

    let (left_core, left_pre) = parse(a);
    let (right_core, right_pre) = parse(b);
    let length = left_core.len().max(right_core.len());
    for i in 0..length {
        let diff = left_core.get(i).copied().unwrap_or(0) - right_core.get(i).copied().unwrap_or(0);
        if diff != 0 {
            return if diff > 0 { 1 } else { -1 };
        }
    }
    if left_pre.is_empty() && right_pre.is_empty() {
        return 0;
    }
    if left_pre.is_empty() {
        return 1;
    }
    if right_pre.is_empty() {
        return -1;
    }
    let pre_length = left_pre.len().max(right_pre.len());
    for i in 0..pre_length {
        let Some(l) = left_pre.get(i) else { return -1 };
        let Some(r) = right_pre.get(i) else { return 1 };
        match (parse_int_prefix(l), parse_int_prefix(r)) {
            (Some(ln), Some(rn)) => {
                if ln != rn {
                    return if ln > rn { 1 } else { -1 };
                }
            }
            _ => {
                if l != r {
                    return if l > r { 1 } else { -1 };
                }
            }
        }
    }
    0
}

pub(crate) fn is_newer_version(candidate: &str, current: &str) -> bool {
    compare_versions(candidate, current) > 0
}

/// JS `String(value)` for JSON scalars.
fn js_string(value: &Value) -> String {
    // Faithful-enough JS String()/join() for the payload shapes the updater
    // actually sees: arrays stringify like [].join(","), objects like
    // "[object Object]" (a plain object is never an Error instance).
    match value {
        Value::String(s) => s.clone(),
        Value::Null => "null".into(),
        Value::Array(items) => items
            .iter()
            .map(|item| match item {
                Value::Null => String::new(),
                other => js_string(other),
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".into(),
        other => other.to_string(),
    }
}

fn note_text_from(value: &Value) -> String {
    // String((entry as {note?: unknown}).note ?? "")
    match value.get("note") {
        None | Some(Value::Null) => String::new(),
        Some(note) => js_string(note),
    }
}

/// Port of `normalizeReleaseNotes(raw, maxLength)`: string | array of
/// string|{note} | {note} → HTML-lite to plain text, capped with an ellipsis
/// counted in UTF-16 code units like JS `slice`.
pub(crate) fn normalize_release_notes(raw: &Value, max_length: usize) -> Option<String> {
    let text = match raw {
        Value::String(s) => s.clone(),
        Value::Array(entries) => entries
            .iter()
            .map(|entry| match entry {
                Value::String(s) => s.clone(),
                Value::Object(obj) if obj.contains_key("note") => note_text_from(entry),
                _ => String::new(),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Object(obj) if obj.contains_key("note") => note_text_from(raw),
        _ => String::new(),
    };
    if text.trim().is_empty() {
        return None;
    }
    static RE_BR: OnceLock<regex::Regex> = OnceLock::new();
    static RE_LI: OnceLock<regex::Regex> = OnceLock::new();
    static RE_CLOSE: OnceLock<regex::Regex> = OnceLock::new();
    static RE_TAGS: OnceLock<regex::Regex> = OnceLock::new();
    static RE_ENTITIES: OnceLock<regex::Regex> = OnceLock::new();
    static RE_TRAILING_WS: OnceLock<regex::Regex> = OnceLock::new();
    static RE_BLANK_RUNS: OnceLock<regex::Regex> = OnceLock::new();
    let re_br = RE_BR.get_or_init(|| regex::Regex::new(r"(?i)<\s*br\s*/?>").expect("valid regex"));
    let re_li = RE_LI.get_or_init(|| regex::Regex::new(r"(?i)<\s*li[^>]*>").expect("valid regex"));
    let re_close = RE_CLOSE.get_or_init(|| {
        regex::Regex::new(r"(?i)<\s*/\s*(p|div|h[1-6]|ul|ol)\s*>").expect("valid regex")
    });
    let re_tags = RE_TAGS.get_or_init(|| regex::Regex::new(r"<[^>]+>").expect("valid regex"));
    let re_entities = RE_ENTITIES
        .get_or_init(|| regex::Regex::new(r"&(amp|lt|gt|quot|#39|nbsp);").expect("valid regex"));
    let re_trailing_ws =
        RE_TRAILING_WS.get_or_init(|| regex::Regex::new(r"[ \t]+\n").expect("valid regex"));
    let re_blank_runs =
        RE_BLANK_RUNS.get_or_init(|| regex::Regex::new(r"\n{3,}").expect("valid regex"));
    let plain = re_br.replace_all(&text, "\n");
    let plain = re_li.replace_all(&plain, "\n• ");
    let plain = re_close.replace_all(&plain, "\n");
    let plain = re_tags.replace_all(&plain, "");
    let plain = re_entities.replace_all(&plain, |caps: &regex::Captures| match &caps[1] {
        "amp" => "&".to_string(),
        "lt" => "<".to_string(),
        "gt" => ">".to_string(),
        "quot" => "\"".to_string(),
        "#39" => "'".to_string(),
        "nbsp" => " ".to_string(),
        _ => caps[0].to_string(),
    });
    let plain = plain.replace("\r\n", "\n");
    let plain = re_trailing_ws.replace_all(&plain, "\n");
    let plain = re_blank_runs.replace_all(&plain, "\n\n");
    let plain = plain.trim();
    if plain.is_empty() {
        return None;
    }
    let units: Vec<u16> = plain.encode_utf16().collect();
    if units.len() > max_length {
        let head: String = String::from_utf16_lossy(&units[..max_length]);
        Some(format!("{}…", head.trim_end()))
    } else {
        Some(plain.to_string())
    }
}

/// JS Number(value) floored to finite positives (number/string/bool/null
/// coercion paths; arrays/objects → 0).
fn num_positive(value: &Value) -> f64 {
    // Mirrors `Number(value)` from toUpdateProgress(): single-element arrays
    // coerce through their element, empty is 0, unsigned hex literals parse
    // radix-16; everything non-numeric falls through to 0.
    let n = match value {
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::Bool(b) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        Value::Null => 0.0,
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                0.0
            } else if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
                i64::from_str_radix(hex, 16)
                    .map(|v| v as f64)
                    .unwrap_or(f64::NAN)
            } else {
                t.parse::<f64>().unwrap_or(f64::NAN)
            }
        }
        Value::Array(items) => match items.len() {
            0 => 0.0,
            1 => num_positive(&items[0]),
            _ => f64::NAN,
        },
        Value::Object(_) => f64::NAN,
    };
    if n.is_finite() && n > 0.0 {
        n
    } else {
        0.0
    }
}

pub(crate) fn clamp_percent(value: f64) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    ((value * 10.0).round() / 10.0).clamp(0.0, 100.0)
}

/// Port of `toUpdateProgress(raw)` — percent derived from transferred/total
/// only when the `percent` key is absent.
pub(crate) fn to_update_progress(raw: &Value) -> UpdateProgress {
    let total_bytes = num_positive(raw.get("total").unwrap_or(&Value::Null));
    let transferred_bytes = num_positive(raw.get("transferred").unwrap_or(&Value::Null));
    // TS checks `raw.percent === undefined` (key presence); an explicit null
    // goes through num() and becomes 0 rather than the derived ratio.
    let percent = match raw.get("percent") {
        None => {
            if total_bytes > 0.0 {
                transferred_bytes / total_bytes * 100.0
            } else {
                0.0
            }
        }
        Some(value) => num_positive(value),
    };
    UpdateProgress {
        percent: clamp_percent(percent),
        transferred_bytes,
        total_bytes,
        bytes_per_second: num_positive(raw.get("bytesPerSecond").unwrap_or(&Value::Null)),
    }
}

/// Port of `describeError`: the four canned buckets plus trim/fallback.
pub(crate) fn describe_error(raw: &str) -> String {
    static RE_NETWORK: OnceLock<regex::Regex> = OnceLock::new();
    static RE_MISSING: OnceLock<regex::Regex> = OnceLock::new();
    static RE_NO_FEED: OnceLock<regex::Regex> = OnceLock::new();
    static RE_INTEGRITY: OnceLock<regex::Regex> = OnceLock::new();
    let re_network = RE_NETWORK.get_or_init(|| {
        regex::Regex::new(
            r"(?i)net::|ENOTFOUND|ECONNREFUSED|ECONNRESET|ETIMEDOUT|socket hang up|network",
        )
        .expect("valid regex")
    });
    let re_missing = RE_MISSING.get_or_init(|| {
        regex::Regex::new(r"(?i)404|cannot find latest|latest\.yml|no published builds")
            .expect("valid regex")
    });
    let re_no_feed = RE_NO_FEED
        .get_or_init(|| regex::Regex::new(r"(?i)app-update\.yml|ENOENT").expect("valid regex"));
    let re_integrity = RE_INTEGRITY
        .get_or_init(|| regex::Regex::new(r"(?i)sha512|checksum|integrity").expect("valid regex"));
    if re_network.is_match(raw) {
        return "Could not reach the update server. Check your connection and try again.".into();
    }
    if re_missing.is_match(raw) {
        return "No update feed is available for this version yet.".into();
    }
    if re_no_feed.is_match(raw) {
        return "This build has no update feed configured. Install a newer release from GitHub."
            .into();
    }
    if re_integrity.is_match(raw) {
        return "The downloaded update failed its integrity check and was discarded.".into();
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        "The update operation failed.".into()
    } else {
        trimmed.to_string()
    }
}

fn iso_now() -> String {
    crate::workflow_import::iso_millisecond_string(std::time::SystemTime::now())
}

// ---------------------------------------------------------------------------
// Shared types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    pub percent: f64,
    pub transferred_bytes: f64,
    pub total_bytes: f64,
    pub bytes_per_second: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    Stable,
    Prerelease,
}

impl UpdateChannel {
    fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Prerelease => "prerelease",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateState {
    pub phase: &'static str,
    pub current_version: String,
    pub available_version: Option<String>,
    pub release_notes: Option<String>,
    pub release_date: Option<String>,
    pub progress: Option<UpdateProgress>,
    pub error: Option<String>,
    pub last_checked_at: Option<String>,
    pub channel: UpdateChannel,
    pub can_check: bool,
    pub dismissed: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInstallResult {
    pub started: bool,
    pub active_jobs: u64,
    pub reason: Option<&'static str>,
}

// ---------------------------------------------------------------------------
// Preference store (mirrors update-preference-store.ts; same on-disk file and
// sanitize rules as the Electron app)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(crate) struct UpdatePreferences {
    pub channel: UpdateChannel,
    pub dismissed_version: Option<String>,
    pub last_checked_at: Option<String>,
}

fn sanitize_prefs(raw: &Value) -> UpdatePreferences {
    if !raw.is_object() {
        return UpdatePreferences {
            channel: UpdateChannel::Stable,
            dismissed_version: None,
            last_checked_at: None,
        };
    }
    UpdatePreferences {
        channel: if raw.get("channel").and_then(Value::as_str) == Some("prerelease") {
            UpdateChannel::Prerelease
        } else {
            UpdateChannel::Stable
        },
        dismissed_version: raw
            .get("dismissedVersion")
            .and_then(Value::as_str)
            .map(str::to_string),
        last_checked_at: raw
            .get("lastCheckedAt")
            .and_then(Value::as_str)
            .map(str::to_string),
    }
}

pub(crate) struct PreferenceStore {
    file_path: PathBuf,
    cached: Mutex<Option<UpdatePreferences>>,
}

impl PreferenceStore {
    fn defaults() -> UpdatePreferences {
        UpdatePreferences {
            channel: UpdateChannel::Stable,
            dismissed_version: None,
            last_checked_at: None,
        }
    }

    pub(crate) fn new(user_data_dir: impl AsRef<Path>) -> Self {
        Self {
            file_path: user_data_dir.as_ref().join("update-preferences.json"),
            cached: Mutex::new(None),
        }
    }

    pub(crate) fn read(&self) -> UpdatePreferences {
        let mut cached = self.cached.lock().unwrap();
        if let Some(prefs) = cached.as_ref() {
            return prefs.clone();
        }
        let prefs = std::fs::read_to_string(&self.file_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .map(|value| sanitize_prefs(&value))
            .unwrap_or_else(Self::defaults);
        *cached = Some(prefs.clone());
        prefs
    }

    fn serialize(next: &UpdatePreferences) -> String {
        // JSON.stringify(prefs, null, 2) with the three struct keys in order
        // (serde_json maps would sort keys alphabetically).
        format!(
            "{{\n  \"channel\": {},\n  \"dismissedVersion\": {},\n  \"lastCheckedAt\": {}\n}}",
            json!(next.channel.as_str()),
            next.dismissed_version
                .as_deref()
                .map_or("null".to_string(), |v| json!(v).to_string()),
            next.last_checked_at
                .as_deref()
                .map_or("null".to_string(), |v| json!(v).to_string()),
        )
    }

    pub(crate) fn patch(
        &self,
        channel: Option<UpdateChannel>,
        dismissed: Option<&str>,
        last_checked: Option<&str>,
    ) {
        let current = self.read();
        let merged = json!({
            "channel": channel.unwrap_or(current.channel).as_str(),
            "dismissedVersion": match dismissed {
                Some(value) => Value::String(value.to_string()),
                None => match &current.dismissed_version {
                    Some(value) => Value::String(value.clone()),
                    None => Value::Null,
                },
            },
            "lastCheckedAt": match last_checked {
                Some(value) => Value::String(value.to_string()),
                None => match &current.last_checked_at {
                    Some(value) => Value::String(value.clone()),
                    None => Value::Null,
                },
            },
        });
        let next = sanitize_prefs(&merged);
        let serialized = Self::serialize(&next);
        let tmp = format!("{}.tmp", self.file_path.display());
        let result = (|| -> std::io::Result<()> {
            if let Some(parent) = self.file_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&tmp, &serialized)?;
            std::fs::rename(&tmp, &self.file_path)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        *self.cached.lock().unwrap() = Some(next);
    }
}

// ---------------------------------------------------------------------------
// Transport: real GitHub Releases feed or scripted fake (differential gate)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(crate) struct FeedRelease {
    pub version: String,
    pub notes_raw: Value,
    pub release_date_raw: Option<String>,
    pub download_url: String,
    pub file_name: String,
    pub sha512_b64: Option<String>,
}

/// Scripted-transport vocabulary, exercised only by the differential gate.
#[allow(dead_code)]
pub(crate) enum ScriptStep {
    Event(AdapterEvent),
    /// Mid-script service call (cancel during download), matching the TS gate
    /// where the fake adapter invokes the service between event emissions.
    Cancel,
}

/// Raw fixture wire format, produced only by the differential-gate dump.
#[allow(dead_code)]
pub(crate) enum RawStep {
    Event((String, Value)),
    Cancel,
}

pub(crate) struct Script {
    pub events: Vec<RawStep>,
    pub settle_ok: bool,
    pub settle_message: String,
}

enum Transport {
    Real,
    #[allow(dead_code)] // constructed only by the differential-gate constructor
    Scripted(Mutex<VecDeque<Script>>),
}

pub(crate) enum AdapterEvent {
    CheckingForUpdate,
    UpdateAvailable(Value),
    UpdateNotAvailable,
    DownloadProgress(Value),
    UpdateDownloaded(Value),
    /// (describeError raw text, err?.message probe for the /cancel/i test).
    Error(String, String),
}

struct SvcInner {
    state: UpdateState,
    dismissed_version: Option<String>,
    check_in_flight: bool,
    cancel_requested: bool,
    installing: bool,
    feed: Option<FeedRelease>,
    download_abort: Option<tokio::task::AbortHandle>,
}

pub(crate) struct UpdateService {
    app: Option<tauri::AppHandle>,
    enabled: bool,
    version: String,
    store: PreferenceStore,
    updates_dir: PathBuf,
    transport: Transport,
    inner: Mutex<SvcInner>,
    now: Box<dyn Fn() -> String + Send + Sync>,
    /// Differential-gate recorder: every setState snapshot, in order.
    recorder: Mutex<Option<Vec<UpdateState>>>,
    /// Scripted stand-in for jobOrchestrator.activeJobCount.
    active_jobs: u64,
    /// Scripted stand-in for settings.check_updates_automatically.
    automatic_override: Option<bool>,
}

fn read_version(payload: &Value) -> Option<String> {
    payload
        .get("version")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn read_release_date(payload: &Value) -> Option<String> {
    // TS: new Date(raw).toISOString(). GitHub published_at and electron-builder
    // releaseDate are RFC3339; date-only strings mean UTC midnight in JS.
    // JS Date accepts further formats this port does not (documented divergence).
    let raw = payload.get("releaseDate").and_then(Value::as_str)?;
    if raw.trim().is_empty() {
        return None;
    }
    use time::format_description::well_known::Rfc3339;
    use time::OffsetDateTime;
    let parsed = OffsetDateTime::parse(raw.trim(), &Rfc3339)
        .ok()
        .or_else(|| {
            let fmt = time::format_description::parse_borrowed::<1>("[year]-[month]-[day]").ok()?;
            time::Date::parse(raw.trim(), &fmt[..])
                .ok()
                .map(|date| date.with_time(time::Time::MIDNIGHT).assume_utc())
        })?;
    let secs = parsed.unix_timestamp();
    if secs < 0 {
        return None;
    }
    let system = std::time::SystemTime::UNIX_EPOCH
        + std::time::Duration::new(secs as u64, parsed.nanosecond());
    Some(crate::workflow_import::iso_millisecond_string(system))
}

impl UpdateService {
    pub(crate) fn new(app: tauri::AppHandle, user_data_dir: PathBuf) -> Self {
        let enabled = !cfg!(debug_assertions)
            && std::env::var("VITE_DEV_SERVER_URL").is_err()
            && std::env::var("KIREA_DISABLE_UPDATES").as_deref() != Ok("1");
        let store = PreferenceStore::new(&user_data_dir);
        let prefs = store.read();
        let version = env!("CARGO_PKG_VERSION").to_string();
        let state = UpdateState {
            phase: if enabled { "idle" } else { "disabled" },
            current_version: version.clone(),
            available_version: None,
            release_notes: None,
            release_date: None,
            progress: None,
            error: None,
            last_checked_at: prefs.last_checked_at.clone(),
            channel: prefs.channel,
            can_check: enabled,
            dismissed: false,
        };
        Self {
            app: Some(app),
            enabled,
            version,
            store,
            updates_dir: user_data_dir.join("updates"),
            transport: Transport::Real,
            inner: Mutex::new(SvcInner {
                state,
                dismissed_version: prefs.dismissed_version.clone(),
                check_in_flight: false,
                cancel_requested: false,
                installing: false,
                feed: None,
                download_abort: None,
            }),
            now: Box::new(iso_now),
            recorder: Mutex::new(None),
            active_jobs: 0,
            automatic_override: None,
        }
    }

    /// Differential-gate constructor: scripted adapter traffic, fixed clock,
    /// snapshot recorder, no AppHandle (events stay in-process).
    #[allow(dead_code)]
    pub(crate) fn scripted(
        user_data_dir: PathBuf,
        scripts: Vec<Script>,
        current_version: &str,
        active_jobs: u64,
    ) -> Self {
        let mut service = Self::fake_inner(user_data_dir, current_version);
        service.transport = Transport::Scripted(Mutex::new(scripts.into()));
        service.active_jobs = active_jobs;
        service
    }

    #[allow(dead_code)] // shared by scripted constructors (gate-only)
    fn fake_inner(user_data_dir: PathBuf, current_version: &str) -> Self {
        let store = PreferenceStore::new(&user_data_dir);
        let prefs = store.read();
        Self {
            app: None,
            enabled: true,
            version: current_version.to_string(),
            store,
            updates_dir: user_data_dir.join("updates"),
            transport: Transport::Real,
            inner: Mutex::new(SvcInner {
                state: UpdateState {
                    phase: "idle",
                    current_version: current_version.to_string(),
                    available_version: None,
                    release_notes: None,
                    release_date: None,
                    progress: None,
                    error: None,
                    last_checked_at: prefs.last_checked_at.clone(),
                    channel: prefs.channel,
                    can_check: true,
                    dismissed: false,
                },
                dismissed_version: prefs.dismissed_version.clone(),
                check_in_flight: false,
                cancel_requested: false,
                installing: false,
                feed: None,
                download_abort: None,
            }),
            now: Box::new(|| "1970-01-01T00:00:00.000Z".to_string()),
            recorder: Mutex::new(Some(Vec::new())),
            active_jobs: 0,
            automatic_override: None,
        }
    }

    #[allow(dead_code)] // consumed by the differential-gate dump
    pub(crate) fn recorded(&self) -> Vec<UpdateState> {
        self.recorder.lock().unwrap().clone().unwrap_or_default()
    }

    #[allow(dead_code)] // gate inspection helpers
    pub(crate) fn enabled(&self) -> bool {
        self.enabled
    }

    #[allow(dead_code)]
    pub(crate) fn is_installing(&self) -> bool {
        self.inner.lock().unwrap().installing
    }

    fn get_state(&self) -> UpdateState {
        let inner = self.inner.lock().unwrap();
        let mut state = inner.state.clone();
        state.current_version = self.version.clone();
        state
    }

    fn set_state(&self, patch: StatePatch) {
        let snapshot = {
            let mut inner = self.inner.lock().unwrap();
            patch.apply(&mut inner.state);
            let mut snapshot = inner.state.clone();
            snapshot.current_version = self.version.clone();
            snapshot
        };
        if let Some(recorded) = self.recorder.lock().unwrap().as_mut() {
            recorded.push(snapshot.clone());
        }
        if let Some(app) = &self.app {
            let _ = app.emit("update-changed", &snapshot);
        }
    }

    fn next_script(&self) -> (Vec<ScriptStep>, bool, String) {
        match &self.transport {
            Transport::Scripted(queue) => {
                let Some(script) = queue.lock().unwrap().pop_front() else {
                    return (Vec::new(), true, String::new());
                };
                let steps = script
                    .events
                    .into_iter()
                    .filter_map(|step| match step {
                        RawStep::Event((name, payload)) => {
                            Some(ScriptStep::Event(match name.as_str() {
                                "checking-for-update" => AdapterEvent::CheckingForUpdate,
                                "update-available" => AdapterEvent::UpdateAvailable(payload),
                                "update-not-available" => AdapterEvent::UpdateNotAvailable,
                                "download-progress" => AdapterEvent::DownloadProgress(payload),
                                "update-downloaded" => AdapterEvent::UpdateDownloaded(payload),
                                "error" => {
                                    // TS: the /cancel/i probe reads err?.message
                                    // only — a string payload never matches.
                                    // describeError gets String(err ?? "").
                                    let probe = match &payload {
                                        Value::Object(obj) => match obj.get("message") {
                                            None | Some(Value::Null) => String::new(),
                                            Some(message) => js_string(message),
                                        },
                                        _ => String::new(),
                                    };
                                    let raw = match &payload {
                                        Value::String(s) => s.clone(),
                                        Value::Null => String::new(),
                                        other => js_string(other),
                                    };
                                    AdapterEvent::Error(raw, probe)
                                }
                                _ => return None,
                            }))
                        }
                        RawStep::Cancel => Some(ScriptStep::Cancel),
                    })
                    .collect();
                (steps, script.settle_ok, script.settle_message)
            }
            Transport::Real => (Vec::new(), true, String::new()),
        }
    }

    fn apply_steps(&self, steps: Vec<ScriptStep>) {
        for step in steps {
            match step {
                ScriptStep::Event(event) => self.apply_adapter_event(event),
                ScriptStep::Cancel => {
                    self.cancel_download();
                }
            }
        }
    }

    fn apply_adapter_event(&self, event: AdapterEvent) {
        // Mirrors wireAdapter(): each handler's exact guard order and payloads.
        match event {
            AdapterEvent::CheckingForUpdate => {
                let phase = self.inner.lock().unwrap().state.phase;
                if phase != "downloading" && phase != "downloaded" {
                    // TS adapter event: setState({ phase: "checking", error: null }) — progress untouched.
                    self.set_state(StatePatch::EventChecking);
                }
            }
            AdapterEvent::UpdateAvailable(info) => {
                let version = read_version(&info);
                let current = self.inner.lock().unwrap().state.current_version.clone();
                let usable = version.filter(|version| is_newer_version(version, &current));
                let Some(version) = usable else {
                    // TS update-available handler does NOT patch the store on this path.
                    self.clear_feed();
                    self.set_state(StatePatch::UpToDateReset {
                        last_checked_at: (self.now)(),
                    });
                    return;
                };
                let notes = normalize_release_notes(
                    &info.get("releaseNotes").cloned().unwrap_or(Value::Null),
                    4000,
                );
                let dismissed = {
                    let inner = self.inner.lock().unwrap();
                    inner.dismissed_version.as_deref() == Some(version.as_str())
                };
                self.store.patch(None, None, Some(&(self.now)()));
                self.set_state(StatePatch::Available {
                    version,
                    notes,
                    release_date: read_release_date(&info),
                    dismissed,
                    last_checked_at: (self.now)(),
                });
            }
            AdapterEvent::UpdateNotAvailable => {
                self.store.patch(None, None, Some(&(self.now)()));
                self.clear_feed();
                self.set_state(StatePatch::UpToDateReset {
                    last_checked_at: (self.now)(),
                });
            }
            AdapterEvent::DownloadProgress(payload) => {
                let phase = self.inner.lock().unwrap().state.phase;
                if phase != "downloading" {
                    return;
                }
                let progress = to_update_progress(&payload);
                self.set_state(StatePatch::Progress(progress));
            }
            AdapterEvent::UpdateDownloaded(info) => {
                let (version, notes) = {
                    let inner = self.inner.lock().unwrap();
                    (
                        read_version(&info).or_else(|| inner.state.available_version.clone()),
                        normalize_release_notes(
                            &info.get("releaseNotes").cloned().unwrap_or(Value::Null),
                            4000,
                        )
                        .or_else(|| inner.state.release_notes.clone()),
                    )
                };
                self.set_state(StatePatch::Downloaded { version, notes });
            }
            AdapterEvent::Error(message, probe) => {
                let (phase, cancel_requested) = {
                    let inner = self.inner.lock().unwrap();
                    (inner.state.phase, inner.cancel_requested)
                };
                if cancel_requested && phase != "downloading" {
                    return;
                }
                // TS /cancel/i.test((err as Error | undefined)?.message ?? "") —
                // a raw string payload has no .message and never matches here.
                if phase == "downloading" && probe.to_lowercase().contains("cancel") {
                    self.set_state(StatePatch::CancelToAvailable);
                    return;
                }
                let described = describe_error(&message);
                self.set_state(StatePatch::ErrorKeepProgress {
                    error: described,
                    clear_progress: phase == "downloading",
                });
            }
        }
    }

    fn clear_feed(&self) {
        self.inner.lock().unwrap().feed = None;
    }

    pub(crate) async fn check_for_updates(&self, manual: bool) -> UpdateState {
        if !self.enabled {
            return self.get_state();
        }
        if !manual && !self.automatic_checks_enabled() {
            return self.get_state();
        }
        let busy = {
            let inner = self.inner.lock().unwrap();
            inner.check_in_flight
                || matches!(
                    inner.state.phase,
                    "downloading" | "downloaded" | "installing"
                )
        };
        if busy {
            return self.get_state();
        }
        self.inner.lock().unwrap().check_in_flight = true;
        self.set_state(StatePatch::Checking);
        let (steps, settle_ok, settle_message) = match &self.transport {
            Transport::Real => {
                let (events, ok, msg) = self.real_check_step().await;
                (events.into_iter().map(ScriptStep::Event).collect(), ok, msg)
            }
            Transport::Scripted(_) => self.next_script(),
        };
        self.apply_steps(steps);
        if !settle_ok {
            self.set_state(StatePatch::CheckError {
                error: describe_error(&settle_message),
                last_checked_at: (self.now)(),
            });
        }
        {
            self.inner.lock().unwrap().check_in_flight = false;
        }
        if self.inner.lock().unwrap().state.phase == "checking" {
            self.store.patch(None, None, Some(&(self.now)()));
            self.set_state(StatePatch::UpToDateReset {
                last_checked_at: (self.now)(),
            });
        }
        self.get_state()
    }

    fn automatic_checks_enabled(&self) -> bool {
        if let Some(value) = self.automatic_override {
            return value;
        }
        let Some(app) = &self.app else {
            return true;
        };
        match crate::settings_context(app) {
            Ok((store, defaults, _)) => store
                .load(&defaults)
                .map(|settings| settings.check_updates_automatically)
                .unwrap_or(true),
            Err(_) => true,
        }
    }

    pub(crate) async fn download_update(&self) -> UpdateState {
        if !self.enabled {
            return self.get_state();
        }
        let busy = {
            let inner = self.inner.lock().unwrap();
            matches!(inner.state.phase, "downloading" | "installing")
                || inner.state.available_version.is_none()
        };
        if busy {
            return self.get_state();
        }
        self.inner.lock().unwrap().cancel_requested = false;
        self.set_state(StatePatch::Downloading);
        let (steps, settle_ok, settle_message) = match &self.transport {
            Transport::Real => {
                let (events, ok, msg) = self.real_download_step().await;
                (events.into_iter().map(ScriptStep::Event).collect(), ok, msg)
            }
            Transport::Scripted(_) => self.next_script(),
        };
        self.apply_steps(steps);
        if settle_ok {
            let still_downloading = self.inner.lock().unwrap().state.phase == "downloading";
            if still_downloading {
                self.set_state(StatePatch::DownloadedSelfProgress);
            }
        } else {
            let (cancel_requested, phase) = {
                let inner = self.inner.lock().unwrap();
                (inner.cancel_requested, inner.state.phase)
            };
            if cancel_requested {
                if phase != "downloaded" {
                    self.set_state(StatePatch::CancelToAvailable);
                }
            } else {
                self.set_state(StatePatch::ErrorClearProgress {
                    error: describe_error(&settle_message),
                });
            }
        }
        {
            let mut inner = self.inner.lock().unwrap();
            inner.download_abort = None;
            inner.cancel_requested = false;
        }
        self.get_state()
    }

    pub(crate) fn cancel_download(&self) -> UpdateState {
        let cancelling = {
            let mut inner = self.inner.lock().unwrap();
            if inner.state.phase != "downloading" {
                false
            } else {
                inner.cancel_requested = true;
                if let Some(abort) = inner.download_abort.take() {
                    abort.abort();
                }
                true
            }
        };
        if !cancelling {
            return self.get_state();
        }
        self.set_state(StatePatch::CancelToAvailable);
        self.get_state()
    }

    pub(crate) fn dismiss_update(&self) -> UpdateState {
        let available = self.inner.lock().unwrap().state.available_version.clone();
        let Some(version) = available else {
            return self.get_state();
        };
        {
            self.inner.lock().unwrap().dismissed_version = Some(version.clone());
        }
        self.store.patch(None, Some(&version), None);
        self.set_state(StatePatch::Dismissed);
        self.get_state()
    }

    pub(crate) fn set_channel(&self, channel: UpdateChannel) -> UpdateState {
        let unchanged = {
            let inner = self.inner.lock().unwrap();
            inner.state.channel == channel
        };
        if unchanged {
            return self.get_state();
        }
        self.store.patch(Some(channel), None, None);
        self.clear_feed();
        self.set_state(StatePatch::ChannelReset {
            channel,
            enabled: self.enabled,
        });
        self.get_state()
    }

    pub(crate) async fn install_update(&self, force: bool) -> UpdateInstallResult {
        let active_jobs = self.current_active_jobs().await;
        if !self.enabled {
            return UpdateInstallResult {
                started: false,
                active_jobs,
                reason: Some("disabled"),
            };
        }
        let ready = {
            let inner = self.inner.lock().unwrap();
            inner.state.phase == "downloaded" && !inner.installing
        };
        if !ready {
            return UpdateInstallResult {
                started: false,
                active_jobs,
                reason: Some("not-ready"),
            };
        }
        if active_jobs > 0 && !force {
            return UpdateInstallResult {
                started: false,
                active_jobs,
                reason: Some("active-jobs"),
            };
        }
        let scripted = matches!(self.transport, Transport::Scripted(_));
        let installer = match &self.inner.lock().unwrap().feed {
            Some(feed) => self.updates_dir.join(&feed.file_name),
            None if scripted => PathBuf::from("scripted-installer"),
            None => {
                return UpdateInstallResult {
                    started: false,
                    active_jobs,
                    reason: Some("disabled"),
                }
            }
        };
        self.set_state(StatePatch::Installing);
        if scripted {
            self.inner.lock().unwrap().installing = true;
            return UpdateInstallResult {
                started: true,
                active_jobs,
                reason: None,
            };
        }
        if let Err(_error) = self.before_install().await {
            // TS beforeInstall catch: setState({ phase: "error", error }) only —
            // progress is left untouched (still 100% from the downloaded phase).
            self.set_state(StatePatch::ErrorKeepProgress {
                error: "Could not prepare the app for installation. Close Kirea Studio and run the installer manually.".into(),
                clear_progress: false,
            });
            return UpdateInstallResult {
                started: false,
                active_jobs,
                reason: Some("not-ready"),
            };
        }
        {
            self.inner.lock().unwrap().installing = true;
        }
        if let Some(app) = self.app.clone() {
            tauri::async_runtime::spawn(async move {
                // setImmediate-equivalent: brief yield so the invoke reply flushes.
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                match spawn_installer(&installer) {
                    Ok(()) => app.exit(0),
                    Err(_error) => {
                        if let Some(service) = SERVICE.get() {
                            service.inner.lock().unwrap().installing = false;
                            service.set_state(StatePatch::ErrorKeepProgress {
                                error: "The installer could not start. Restart Kirea Studio and try again.".into(),
                                clear_progress: false,
                            });
                        }
                    }
                }
            });
        }
        UpdateInstallResult {
            started: true,
            active_jobs,
            reason: None,
        }
    }

    async fn current_active_jobs(&self) -> u64 {
        if self.active_jobs > 0 || matches!(self.transport, Transport::Scripted(_)) {
            return self.active_jobs;
        }
        const ACTIVE: [&str; 8] = [
            "IDLE",
            "VALIDATING",
            "LOCAL_QUEUED",
            "PREPARING",
            "SUBMITTING",
            "QUEUED",
            "RUNNING",
            "PROCESSING_OUTPUT",
        ];
        crate::native_generation::list_jobs()
            .map(|jobs| {
                jobs.iter()
                    .filter(|job| {
                        job.get("status")
                            .and_then(Value::as_str)
                            .is_some_and(|status| ACTIVE.contains(&status))
                    })
                    .count() as u64
            })
            .unwrap_or(0)
    }

    async fn before_install(&self) -> Result<(), String> {
        // cleanupFn mirror (index.ts:689) minus the studio logger line:
        // download managers quiesce, training disposes, owned runtime stops.
        if let Some(downloads) = self
            .app
            .as_ref()
            .and_then(|app| app.try_state::<crate::download_manager::DownloadManager>())
        {
            downloads.prepare_shutdown();
        }
        if let Some(civitai) = self
            .app
            .as_ref()
            .and_then(|app| app.try_state::<crate::civitai_downloads::CivitaiDownloadManager>())
        {
            civitai.prepare_shutdown();
        }
        if let Some(app) = &self.app {
            crate::training_manager::dispose_training(app);
            if let Some(process) = app.try_state::<crate::native_runtime::RuntimeProcess>() {
                crate::native_runtime::stop_owned_runtime(process.inner());
            }
        }
        Ok(())
    }

    // -- real GitHub transport ------------------------------------------------

    fn github_client() -> Result<reqwest::Client, String> {
        reqwest::Client::builder()
            .user_agent(UA)
            .timeout(std::time::Duration::from_secs(12))
            .build()
            .map_err(|e| format!("network client unavailable: {e}"))
    }

    async fn fetch_feed(&self) -> Result<FeedRelease, String> {
        let client = Self::github_client()?;
        let base = feed_api_base();
        let allow_prerelease =
            self.inner.lock().unwrap().state.channel == UpdateChannel::Prerelease;
        let releases_url = if allow_prerelease {
            format!("{base}/repos/{OWNER}/{REPO}/releases?per_page=15")
        } else {
            format!("{base}/repos/{OWNER}/{REPO}/releases/latest")
        };
        let response = client
            .get(&releases_url)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            .map_err(|e| format!("network request to GitHub releases failed: {e}"))?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(
                "404 cannot find latest.yml: no published builds with an update feed".into(),
            );
        }
        if !response.status().is_success() {
            return Err(format!(
                "GitHub Releases check failed ({})",
                response.status().as_u16()
            ));
        }
        let body: Value = response
            .json()
            .await
            .map_err(|e| format!("network response could not be parsed: {e}"))?;
        let candidates: Vec<Value> = match body {
            Value::Array(items) => items,
            object @ Value::Object(_) => vec![object],
            _ => vec![],
        };
        for release in candidates {
            let yml_url = release
                .get("assets")
                .and_then(Value::as_array)
                .and_then(|assets| {
                    assets.iter().find_map(|asset| {
                        (asset.get("name").and_then(Value::as_str) == Some("latest.yml"))
                            .then(|| {
                                asset
                                    .get("browser_download_url")
                                    .and_then(Value::as_str)
                                    .map(str::to_string)
                            })
                            .flatten()
                    })
                });
            let Some(yml_url) = yml_url else { continue };
            let yml = client
                .get(&yml_url)
                .send()
                .await
                .map_err(|e| format!("network request to latest.yml failed: {e}"))?;
            if !yml.status().is_success() {
                return Err(format!(
                    "404 cannot find latest.yml of release {} ({})",
                    release
                        .get("tag_name")
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                    yml.status().as_u16()
                ));
            }
            let yml_text = yml
                .text()
                .await
                .map_err(|e| format!("network response could not be read: {e}"))?;
            let Some(mut feed) = parse_latest_yml(&yml_text) else {
                return Err("latest.yml did not include an installable file entry".into());
            };
            feed.notes_raw = release.get("body").cloned().unwrap_or(Value::Null);
            feed.release_date_raw = release
                .get("published_at")
                .and_then(Value::as_str)
                .map(str::to_string);
            return Ok(feed);
        }
        Err("404 cannot find latest.yml asset: no published builds with an update feed".into())
    }

    async fn real_check_step(&self) -> (Vec<AdapterEvent>, bool, String) {
        let mut events = vec![AdapterEvent::CheckingForUpdate];
        match self.fetch_feed().await {
            Err(error) => (events, false, error),
            Ok(feed) => {
                let info = json!({
                    "version": feed.version,
                    "releaseNotes": feed.notes_raw,
                    "releaseDate": feed.release_date_raw,
                });
                let current = self.inner.lock().unwrap().state.current_version.clone();
                if is_newer_version(&feed.version, &current) {
                    self.inner.lock().unwrap().feed = Some(feed);
                    events.push(AdapterEvent::UpdateAvailable(info));
                } else {
                    events.push(AdapterEvent::UpdateNotAvailable);
                }
                (events, true, String::new())
            }
        }
    }

    async fn real_download_step(&self) -> (Vec<AdapterEvent>, bool, String) {
        let Some(feed) = self.inner.lock().unwrap().feed.clone() else {
            return (
                Vec::new(),
                false,
                "network error: update feed metadata lost, run the update check again".into(),
            );
        };
        let _ = std::fs::create_dir_all(&self.updates_dir);
        // Absolute feed urls (harness/localhost seams) keep a path in
        // file_name; only the trailing component is a legal file name.
        let dest_name = std::path::Path::new(&feed.file_name)
            .file_name()
            .map(|name| name.to_os_string())
            .unwrap_or_else(|| "kirea-update-installer.exe".into());
        let dest = self.updates_dir.join(dest_name);
        let client = match Self::github_client() {
            Ok(client) => client,
            Err(error) => return (Vec::new(), false, error),
        };
        let expected = feed
            .sha512_b64
            .as_deref()
            .and_then(|b64| base64::engine::general_purpose::STANDARD.decode(b64).ok());
        let (progress_tx, mut progress_rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
        let mut task = tokio::spawn(async move {
            let response = client
                .get(feed.download_url.clone())
                .send()
                .await
                .map_err(|e| format!("network request failed: {e}"))?;
            if !response.status().is_success() {
                return Err(format!(
                    "network request failed: HTTP {}",
                    response.status().as_u16()
                ));
            }
            let total = response.content_length().unwrap_or(0);
            let mut file = std::fs::File::create(&dest)
                .map_err(|e| format!("disk write failed: could not create {dest:?}: {e}"))?;
            let mut hasher = Sha512::new();
            let mut downloaded: u64 = 0;
            let mut last_emit = std::time::Instant::now();
            use futures_util::StreamExt;
            let mut stream = response.bytes_stream();
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.map_err(|e| format!("network stream failed: {e}"))?;
                std::io::Write::write_all(&mut file, &chunk)
                    .map_err(|e| format!("disk write failed: {e}"))?;
                hasher.update(&chunk);
                downloaded += chunk.len() as u64;
                if last_emit.elapsed() >= std::time::Duration::from_millis(500) {
                    last_emit = std::time::Instant::now();
                    let _ = progress_tx.send(json!({
                        "percent": if total > 0 { downloaded as f64 / total as f64 * 100.0 } else { 0.0 },
                        "transferred": downloaded,
                        "total": total,
                        "bytesPerSecond": 0,
                    }));
                }
            }
            std::io::Write::flush(&mut file).ok();
            drop(progress_tx);
            if let Some(expected) = expected {
                if hasher.finalize()[..] != expected[..] {
                    let _ = std::fs::remove_file(&dest);
                    return Err(
                        "sha512 checksum mismatch: the downloaded update failed integrity".into(),
                    );
                }
            }
            Ok::<(), String>(())
        });
        {
            self.inner.lock().unwrap().download_abort = Some(task.abort_handle());
        }
        let mut events = Vec::new();
        let result = loop {
            tokio::select! {
                progress = progress_rx.recv() => {
                    if let Some(payload) = progress {
                        events.push(AdapterEvent::DownloadProgress(payload));
                    }
                }
                result = &mut task => break result,
            }
        };
        match result {
            Ok(Ok(())) => {
                events.push(AdapterEvent::UpdateDownloaded(
                    json!({ "version": feed.version }),
                ));
                (events, true, String::new())
            }
            Ok(Err(error)) => {
                // Production errors are Error instances: message feeds both
                // the /cancel/i probe and describeError.
                events.push(AdapterEvent::Error(error.clone(), error.clone()));
                (events, false, error)
            }
            Err(join_error) if join_error.is_cancelled() => {
                events.push(AdapterEvent::Error(
                    "canceled by user".into(),
                    "canceled by user".into(),
                ));
                (events, false, "canceled by user".into())
            }
            Err(_) => {
                events.push(AdapterEvent::Error(
                    "network stream failed".into(),
                    "network stream failed".into(),
                ));
                (events, false, "network stream failed".into())
            }
        }
    }
}

/// Minimal parser for electron-builder's latest.yml (flat keys + the
/// three-field `files:` list). Returns version/url/sha512/file name.
fn feed_api_base() -> String {
    std::env::var("KIREA_UPDATE_FEED_BASE_URL")
        .ok()
        .and_then(|raw| sanitize_feed_base_override(&raw))
        .unwrap_or_else(|| GITHUB_API.to_string())
}

/// A KIREA_UPDATE_FEED_BASE_URL override is honored only when it is a bare
/// http(s) loopback origin (no path, no userinfo): a stray or hostile
/// environment value can never redirect real updates away from GitHub.
fn sanitize_feed_base_override(raw: &str) -> Option<String> {
    let url = reqwest::Url::parse(raw).ok()?;
    let host = url.host_str()?;
    if !matches!(url.scheme(), "http" | "https")
        || !matches!(host, "127.0.0.1" | "localhost")
        || !matches!(url.path(), "" | "/")
        || !url.username().is_empty()
    {
        return None;
    }
    Some(match url.port() {
        Some(port) => format!("{}://{}:{}", url.scheme(), host, port),
        None => format!("{}://{}", url.scheme(), host),
    })
}

fn parse_latest_yml(text: &str) -> Option<FeedRelease> {
    let mut version = None;
    let mut path_value = None;
    let mut top_sha512 = None;
    let mut first_url = None;
    let mut first_sha512 = None;
    for line in text.lines() {
        let indented = line.starts_with(' ');
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("- url:") {
            let value = unquote(rest);
            if first_url.is_none() {
                first_url = Some(value);
            }
        } else if let Some(rest) = trimmed.strip_prefix("url:") {
            if first_url.is_none() {
                first_url = Some(unquote(rest));
            }
        } else if let Some(rest) = trimmed.strip_prefix("sha512:") {
            let value = unquote(rest);
            if indented && first_sha512.is_none() {
                first_sha512 = Some(value.clone());
            }
            if !indented {
                top_sha512 = Some(value);
            }
        } else if let Some(rest) = trimmed.strip_prefix("version:") {
            version = Some(unquote(rest));
        } else if let Some(rest) = trimmed.strip_prefix("path:") {
            path_value = Some(unquote(rest));
        }
    }
    let version = version.filter(|v| !v.is_empty())?;
    let file_name = path_value
        .filter(|p| !p.is_empty())
        .or(first_url.filter(|u| !u.is_empty()))?;
    let download_url = if file_name.starts_with("https://") || file_name.starts_with("http://") {
        file_name.clone()
    } else {
        // Electron artifact names are URL-safe, but Tauri's default setup
        // names contain spaces; encode the characters that would break the URL.
        let encoded = file_name
            .replace('%', "%25")
            .replace(' ', "%20")
            .replace('#', "%23")
            .replace('?', "%3F");
        format!("https://github.com/{OWNER}/{REPO}/releases/download/{encoded}")
    };
    Some(FeedRelease {
        version,
        notes_raw: Value::Null,
        release_date_raw: None,
        download_url,
        file_name,
        sha512_b64: top_sha512.or(first_sha512),
    })
}

fn unquote(value: &str) -> String {
    let value = value.trim();
    value
        .strip_prefix('\'')
        .and_then(|v| v.strip_suffix('\''))
        .or_else(|| value.strip_prefix('"').and_then(|v| v.strip_suffix('"')))
        .unwrap_or(value)
        .to_string()
}

fn spawn_installer(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut command = std::process::Command::new(path);
        // /UPDATE is parsed by both the electron-builder template and the
        // embedded Tauri 2.13 NSIS template; /S is the NSIS engine's own
        // silent switch ("/SILENT" is understood by neither).
        command.args(["/UPDATE", "/S"]);
        command
            .creation_flags(0x0000_0010) // DETACHED_PROCESS
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("could not launch the installer: {e}"))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("automatic update install is only supported on Windows builds".into())
    }
}

// ---------------------------------------------------------------------------
// State patches
// ---------------------------------------------------------------------------

enum StatePatch {
    Checking,
    EventChecking,
    Available {
        version: String,
        notes: Option<String>,
        release_date: Option<String>,
        dismissed: bool,
        last_checked_at: String,
    },
    UpToDateReset {
        last_checked_at: String,
    },
    Progress(UpdateProgress),
    Downloaded {
        version: Option<String>,
        notes: Option<String>,
    },
    DownloadedSelfProgress,
    CancelToAvailable,
    Dismissed,
    ChannelReset {
        channel: UpdateChannel,
        enabled: bool,
    },
    ErrorClearProgress {
        error: String,
    },
    ErrorKeepProgress {
        error: String,
        clear_progress: bool,
    },
    CheckError {
        error: String,
        last_checked_at: String,
    },
    Installing,
    Downloading,
}

impl StatePatch {
    fn apply(self, state: &mut UpdateState) {
        match self {
            Self::Checking => {
                state.phase = "checking";
                state.error = None;
                state.progress = None;
            }
            Self::EventChecking => {
                state.phase = "checking";
                state.error = None;
            }
            Self::Available {
                version,
                notes,
                release_date,
                dismissed,
                last_checked_at,
            } => {
                state.phase = "available";
                state.available_version = Some(version);
                state.release_notes = notes;
                state.release_date = release_date;
                state.progress = None;
                state.error = None;
                state.dismissed = dismissed;
                state.last_checked_at = Some(last_checked_at);
            }
            Self::UpToDateReset { last_checked_at } => {
                state.phase = "up-to-date";
                state.available_version = None;
                state.release_notes = None;
                state.release_date = None;
                state.progress = None;
                state.error = None;
                state.dismissed = false;
                state.last_checked_at = Some(last_checked_at);
            }
            Self::Progress(progress) => state.progress = Some(progress),
            Self::Downloaded { version, notes } => {
                state.phase = "downloaded";
                state.available_version = version;
                state.release_notes = notes;
                state.progress = Some(match &state.progress {
                    Some(progress) => UpdateProgress {
                        percent: 100.0,
                        ..progress.clone()
                    },
                    None => UpdateProgress {
                        percent: 100.0,
                        transferred_bytes: 0.0,
                        total_bytes: 0.0,
                        bytes_per_second: 0.0,
                    },
                });
            }
            Self::DownloadedSelfProgress => {
                state.phase = "downloaded";
                state.progress = Some(match &state.progress {
                    Some(progress) => UpdateProgress {
                        percent: 100.0,
                        ..progress.clone()
                    },
                    None => UpdateProgress {
                        percent: 100.0,
                        transferred_bytes: 0.0,
                        total_bytes: 0.0,
                        bytes_per_second: 0.0,
                    },
                });
            }
            Self::CancelToAvailable => {
                state.phase = "available";
                state.progress = None;
                state.error = None;
            }
            Self::Dismissed => state.dismissed = true,
            Self::ChannelReset { channel, enabled } => {
                state.channel = channel;
                state.phase = if enabled { "idle" } else { "disabled" };
                state.available_version = None;
                state.release_notes = None;
                state.release_date = None;
                state.progress = None;
                state.error = None;
                state.dismissed = false;
            }
            Self::ErrorClearProgress { error } => {
                state.phase = "error";
                state.error = Some(error);
                state.progress = None;
            }
            Self::ErrorKeepProgress {
                error,
                clear_progress,
            } => {
                state.phase = "error";
                state.error = Some(error);
                if clear_progress {
                    state.progress = None;
                }
            }
            Self::CheckError {
                error,
                last_checked_at,
            } => {
                state.phase = "error";
                state.error = Some(error);
                state.progress = None;
                state.last_checked_at = Some(last_checked_at);
            }
            Self::Installing => {
                state.phase = "installing";
                state.error = None;
            }
            Self::Downloading => {
                state.phase = "downloading";
                state.error = None;
                state.progress = Some(UpdateProgress {
                    percent: 0.0,
                    transferred_bytes: 0.0,
                    total_bytes: 0.0,
                    bytes_per_second: 0.0,
                });
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Managed service + commands
// ---------------------------------------------------------------------------

pub(crate) static SERVICE: OnceLock<std::sync::Arc<UpdateService>> = OnceLock::new();

pub(crate) fn init(app: tauri::AppHandle) {
    let user_data = crate::resolve_legacy_user_data_dir().unwrap_or_else(|_| {
        app.path()
            .app_data_dir()
            .unwrap_or_else(|_| std::env::temp_dir())
    });
    SERVICE.get_or_init(|| std::sync::Arc::new(UpdateService::new(app.clone(), user_data)));
    let Some(service) = SERVICE.get().cloned() else {
        return;
    };
    if service.enabled && service.automatic_checks_enabled() {
        tauri::async_runtime::spawn(async move {
            // Harness seam mirroring the TS injectable startupDelayMs option;
            // scripts/verify-update-native.mjs needs both the long-delay and
            // short-delay paths without waiting on the real 20s schedule.
            let startup_delay_ms = std::env::var("KIREA_UPDATE_STARTUP_DELAY_MS")
                .ok()
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(STARTUP_DELAY_MS);
            tokio::time::sleep(std::time::Duration::from_millis(startup_delay_ms)).await;
            loop {
                let _ = service.check_for_updates(false).await;
                tokio::time::sleep(std::time::Duration::from_millis(INTERVAL_MS)).await;
            }
        });
    }
}

fn service() -> Result<std::sync::Arc<UpdateService>, String> {
    SERVICE
        .get()
        .cloned()
        .ok_or_else(|| "The updater could not start in this build.".to_string())
}

fn parse_channel(value: Value) -> Result<UpdateChannel, String> {
    match value.as_str() {
        Some("stable") => Ok(UpdateChannel::Stable),
        Some("prerelease") => Ok(UpdateChannel::Prerelease),
        _ => Err("Invalid update input: channel must be one of \"stable\", \"prerelease\".".into()),
    }
}

#[tauri::command]
pub async fn get_update_state() -> Result<UpdateState, String> {
    Ok(service()?.get_state())
}

#[tauri::command]
pub async fn check_for_updates() -> Result<UpdateState, String> {
    Ok(service()?.check_for_updates(true).await)
}

#[tauri::command]
pub async fn download_update() -> Result<UpdateState, String> {
    Ok(service()?.download_update().await)
}

#[tauri::command]
pub async fn cancel_update_download() -> Result<UpdateState, String> {
    Ok(service()?.cancel_download())
}

#[tauri::command]
pub async fn dismiss_update() -> Result<UpdateState, String> {
    Ok(service()?.dismiss_update())
}

#[tauri::command]
pub async fn set_update_channel(channel: Value) -> Result<UpdateState, String> {
    let channel = parse_channel(channel)?;
    Ok(service()?.set_channel(channel))
}

#[tauri::command]
pub async fn install_update(force_raw: Value) -> Result<UpdateInstallResult, String> {
    let force = match &force_raw {
        Value::Null => false,
        Value::Bool(value) => *value,
        _ => return Err("Invalid update input: force must be a boolean.".into()),
    };
    Ok(service()?.install_update(force).await)
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison_semantics() {
        assert!(is_newer_version("1.2.0", "1.1.9"));
        assert!(is_newer_version("2.0", "1.99.99"));
        assert!(!is_newer_version("1.2.0", "1.2.0"));
        assert!(!is_newer_version("1.2.0-rc.1", "1.2.0"));
        assert!(is_newer_version("1.2.0", "1.2.0-rc.1"));
        assert!(is_newer_version("1.2.0-rc.2", "1.2.0-rc.1"));
        assert!(is_newer_version("v1.5.0", "1.4.9"));
        assert!(is_newer_version("1.5.0+build9", "1.4.0"));
        assert_eq!(compare_versions("1.2.3-a-b", "1.2.3-a"), 0);
        assert_eq!(compare_versions("", ""), 0);
        assert_eq!(compare_versions("x.y", "0.0"), 0);
        // Numeric core segments: 10 > 4 (never lexicographic).
        assert!(is_newer_version("1.2.10", "1.2.4"));
        assert!(is_newer_version("1.2.10", "1.2.4x"));
    }

    #[test]
    fn normalize_notes_flattens_html_and_caps() {
        let html = json!("<h2>Title</h2><ul><li>one</li><li>two &amp; more</li></ul>");
        let notes = normalize_release_notes(&html, 4000).unwrap();
        // </h2> and </ul> each collapse to a newline, then the li rule adds
        // another — JS produces the double break identically.
        assert_eq!(notes, "Title\n\n• one\n• two & more");
        let array = json!(["first", {"note": "second"}, 3]);
        let notes = normalize_release_notes(&array, 4000).unwrap();
        assert_eq!(notes, "first\nsecond");
        assert!(normalize_release_notes(&json!("   "), 4000).is_none());
        assert!(normalize_release_notes(&Value::Null, 4000).is_none());
        let long = "x".repeat(50);
        assert_eq!(
            normalize_release_notes(&json!(long), 10).unwrap(),
            "xxxxxxxxxx…"
        );
        // UTF-16 counting: one astral char = 2 units.
        assert_eq!(
            normalize_release_notes(&json!("😀😀😀"), 4).unwrap(),
            "😀😀…"
        );
    }

    #[test]
    fn progress_conversion_clamps_and_derives() {
        let derived = to_update_progress(&json!({"transferred": 50, "total": 200}));
        assert_eq!(derived.percent, 25.0);
        let clamped =
            to_update_progress(&json!({"percent": 140, "total": -5, "transferred": "3.5"}));
        assert_eq!(clamped.percent, 100.0);
        assert_eq!(clamped.transferred_bytes, 3.5);
        assert_eq!(clamped.total_bytes, 0.0);
        let nan = to_update_progress(&json!({"percent": "banana", "bytesPerSecond": true}));
        assert_eq!(nan.percent, 0.0);
        assert_eq!(nan.bytes_per_second, 1.0);
        assert_eq!(clamp_percent(99.949), 99.9);
        assert_eq!(clamp_percent(f64::NAN), 0.0);
    }

    #[test]
    fn describe_error_buckets() {
        assert_eq!(
            describe_error("connect ECONNREFUSED 1.2.3.4"),
            "Could not reach the update server. Check your connection and try again."
        );
        assert_eq!(
            describe_error("404 Not Found: latest.yml"),
            "No update feed is available for this version yet."
        );
        assert_eq!(
            describe_error("ENOENT app-update.yml"),
            "This build has no update feed configured. Install a newer release from GitHub."
        );
        assert_eq!(
            describe_error("sha512 mismatch"),
            "The downloaded update failed its integrity check and was discarded."
        );
        assert_eq!(describe_error("   Weird failure  "), "Weird failure");
        assert_eq!(describe_error("  "), "The update operation failed.");
    }

    #[test]
    fn prefs_store_sanitizes_and_persists_like_electron() {
        let dir = std::env::temp_dir().join(format!("kirea-update-prefs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = PreferenceStore::new(&dir);
        assert_eq!(store.read().channel.as_str(), "stable");
        store.patch(Some(UpdateChannel::Prerelease), Some("9.9.9"), None);
        let on_disk = std::fs::read_to_string(dir.join("update-preferences.json")).unwrap();
        assert!(on_disk.starts_with("{\n  \"channel\": \"prerelease\","));
        assert!(on_disk.contains("\"dismissedVersion\": \"9.9.9\""));
        assert!(!on_disk.ends_with('\n'));
        let reopened = PreferenceStore::new(&dir);
        let prefs = reopened.read();
        assert_eq!(prefs.channel.as_str(), "prerelease");
        assert_eq!(prefs.dismissed_version.as_deref(), Some("9.9.9"));
        std::fs::write(dir.join("update-preferences.json"), "not json").unwrap();
        let third = PreferenceStore::new(&dir);
        assert_eq!(third.read().channel.as_str(), "stable");
        assert!(third.read().dismissed_version.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn latest_yml_parser_reads_electron_builder_layout() {
        let yml = "version: 1.2.3\nfiles:\n  - url: Kirea-Studio-Setup-1.2.3-win-x64.exe\n    sha512: abc123==\n    size: 456\npath: Kirea-Studio-Setup-1.2.3-win-x64.exe\nsha512: abc123==\nreleaseDate: '2026-11-27T16:41:58.123Z'\n";
        let feed = parse_latest_yml(yml).unwrap();
        assert_eq!(feed.version, "1.2.3");
        assert_eq!(feed.file_name, "Kirea-Studio-Setup-1.2.3-win-x64.exe");
        assert_eq!(feed.sha512_b64.as_deref(), Some("abc123=="));
        assert_eq!(
            feed.download_url,
            "https://github.com/kaelharris/kirea-studio/releases/download/Kirea-Studio-Setup-1.2.3-win-x64.exe"
        );
        assert!(parse_latest_yml("version: 1.0\n").is_none());
        let spaced =
            parse_latest_yml("version: 1.2\npath: Kirea Studio Preview_1.2_x64-setup.exe\n")
                .unwrap();
        assert_eq!(
            spaced.download_url,
            "https://github.com/kaelharris/kirea-studio/releases/download/Kirea%20Studio%20Preview_1.2_x64-setup.exe"
        );
    }

    #[test]
    fn sync_guard_paths_release_the_lock_before_reentry() {
        // These early-returns once called get_state() while still holding the
        // inner mutex — a same-thread std::Mutex re-lock deadlocks on Windows.
        let dir = std::env::temp_dir().join(format!("kirea-update-guard-{}", std::process::id()));
        let service = UpdateService::scripted(dir, Vec::new(), "1.0.0", 0);
        assert_eq!(service.cancel_download().phase, "idle");
        assert_eq!(service.set_channel(UpdateChannel::Stable).phase, "idle");
        assert_eq!(service.dismiss_update().phase, "idle");
    }

    #[tokio::test]
    async fn async_guard_paths_return_without_deadlock() {
        let dir = std::env::temp_dir().join(format!("kirea-update-guard-a-{}", std::process::id()));
        let service = UpdateService::scripted(dir, Vec::new(), "1.0.0", 0);
        // No available version → download guard early-return.
        assert_eq!(service.download_update().await.phase, "idle");
        // Empty script → still-downloading? no: phase stays checking, the
        // finally-path resets to up-to-date exactly like the TS adapter.
        assert_eq!(service.check_for_updates(true).await.phase, "up-to-date");
        assert_eq!(service.check_for_updates(true).await.phase, "up-to-date");
    }

    #[test]
    fn feed_base_override_rejects_everything_but_loopback_origins() {
        assert_eq!(
            sanitize_feed_base_override("http://127.0.0.1:59811").as_deref(),
            Some("http://127.0.0.1:59811")
        );
        assert_eq!(
            sanitize_feed_base_override("http://localhost:8080/").as_deref(),
            Some("http://localhost:8080")
        );
        assert!(sanitize_feed_base_override("https://api.github.com").is_none());
        assert!(sanitize_feed_base_override("https://api.github.com.evil.test").is_none());
        assert!(sanitize_feed_base_override("http://127.0.0.1:80/proxy").is_none());
        assert!(sanitize_feed_base_override("http://user:pw@127.0.0.1").is_none());
        assert!(sanitize_feed_base_override("file:///C:/x").is_none());
        assert!(sanitize_feed_base_override("not a url").is_none());
    }

    #[test]
    fn latest_yml_parser_keeps_absolute_asset_urls() {
        // The harness feed (scripts/verify-update-native.mjs pass D) serves an
        // absolute loopback path; relative names keep joining GitHub instead.
        let yml = "version: 1.1.2\nfiles:\n  - url: http://127.0.0.1:59813/Kirea-Studio-Preview_1.1.2_x64-setup.exe\n    sha512: aaa\n    size: 1\npath: http://127.0.0.1:59813/Kirea-Studio-Preview_1.1.2_x64-setup.exe\nsha512: b64value\n";
        let feed = parse_latest_yml(yml).unwrap();
        assert_eq!(
            feed.download_url,
            "http://127.0.0.1:59813/Kirea-Studio-Preview_1.1.2_x64-setup.exe"
        );
        assert_eq!(
            std::path::Path::new(&feed.file_name)
                .file_name()
                .and_then(|n| n.to_str()),
            Some("Kirea-Studio-Preview_1.1.2_x64-setup.exe")
        );
        assert_eq!(feed.sha512_b64.as_deref(), Some("b64value"));
    }
}

// ---------------------------------------------------------------------------
// Differential-gate dump (scripts/verify-update-node.mjs)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod differential_dump {
    use super::*;

    fn parse_step(item: &Value) -> RawStep {
        if item.get("call").and_then(Value::as_str) == Some("cancelDownload") {
            return RawStep::Cancel;
        }
        RawStep::Event((
            item.get("event")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            item.get("payload").cloned().unwrap_or(Value::Null),
        ))
    }

    fn parse_script(value: &Value) -> Script {
        Script {
            events: value
                .get("events")
                .and_then(Value::as_array)
                .map(|items| items.iter().map(parse_step).collect())
                .unwrap_or_default(),
            settle_ok: value
                .get("settleOk")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            settle_message: value
                .get("settleMessage")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        }
    }

    #[test]
    #[ignore]
    fn dump_update_differential_cases() {
        let fixture_path = std::env::var("KIREA_UPDATE_FIXTURES").expect("KIREA_UPDATE_FIXTURES");
        let dump_path = std::env::var("KIREA_UPDATE_DUMP").expect("KIREA_UPDATE_DUMP");
        let cases: Vec<Value> =
            serde_json::from_str(&std::fs::read_to_string(&fixture_path).unwrap()).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut out = String::new();
        for case in cases {
            let id = case.get("id").and_then(Value::as_str).unwrap().to_string();
            if let Some(utils) = case.get("utils") {
                let mut utils_out = serde_json::Map::new();
                if let Some(pairs) = utils.get("comparePairs").and_then(Value::as_array) {
                    let results: Vec<Value> = pairs
                        .iter()
                        .map(|p| {
                            json!(compare_versions(
                                p.get(0).and_then(Value::as_str).unwrap_or(""),
                                p.get(1).and_then(Value::as_str).unwrap_or("")
                            ))
                        })
                        .collect();
                    utils_out.insert("comparePairs".into(), Value::Array(results));
                }
                if let Some(pairs) = utils.get("newerPairs").and_then(Value::as_array) {
                    let results: Vec<Value> = pairs
                        .iter()
                        .map(|p| {
                            json!(is_newer_version(
                                p.get(0).and_then(Value::as_str).unwrap_or(""),
                                p.get(1).and_then(Value::as_str).unwrap_or("")
                            ))
                        })
                        .collect();
                    utils_out.insert("newerPairs".into(), Value::Array(results));
                }
                if let Some(items) = utils.get("notes").and_then(Value::as_array) {
                    let results: Vec<Value> = items
                        .iter()
                        .map(|item| {
                            let max =
                                item.get("max").and_then(Value::as_u64).unwrap_or(4000) as usize;
                            match normalize_release_notes(
                                &item.get("raw").cloned().unwrap_or(Value::Null),
                                max,
                            ) {
                                Some(text) => json!(text),
                                None => Value::Null,
                            }
                        })
                        .collect();
                    utils_out.insert("notes".into(), Value::Array(results));
                }
                if let Some(items) = utils.get("progress").and_then(Value::as_array) {
                    let results: Vec<Value> = items
                        .iter()
                        .map(|item| serde_json::to_value(to_update_progress(item)).unwrap())
                        .collect();
                    utils_out.insert("progress".into(), Value::Array(results));
                }
                if let Some(items) = utils.get("percents").and_then(Value::as_array) {
                    let results: Vec<Value> = items
                        .iter()
                        .map(|item| json!(clamp_percent(item.as_f64().unwrap_or(0.0))))
                        .collect();
                    utils_out.insert("percents".into(), Value::Array(results));
                }
                if let Some(items) = utils.get("errors").and_then(Value::as_array) {
                    let results: Vec<Value> = items
                        .iter()
                        .map(|item| json!(describe_error(item.as_str().unwrap_or(""))))
                        .collect();
                    utils_out.insert("errors".into(), Value::Array(results));
                }
                out.push_str(
                    &serde_json::to_string(&json!({ "id": id, "utilsOut": utils_out })).unwrap(),
                );
                out.push('\n');
                continue;
            }
            let version = case
                .get("version")
                .and_then(Value::as_str)
                .unwrap_or("1.0.0")
                .to_string();
            let active_jobs = case.get("activeJobs").and_then(Value::as_u64).unwrap_or(0);
            let dir = std::env::temp_dir().join(format!(
                "kirea-update-diff-{}-{}",
                std::process::id(),
                id
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            if let Some(prefs) = case.get("initialPrefs") {
                std::fs::write(
                    dir.join("update-preferences.json"),
                    serde_json::to_string(prefs).unwrap(),
                )
                .unwrap();
            }
            let scripts: Vec<Script> = case
                .get("scripts")
                .and_then(Value::as_array)
                .map(|items| items.iter().map(parse_script).collect())
                .unwrap_or_default();
            let mut service = UpdateService::scripted(dir.clone(), scripts, &version, active_jobs);
            service.automatic_override =
                case.get("automaticChecksEnabled").and_then(Value::as_bool);
            let initial = service.get_state();
            let ops = case
                .get("ops")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut install_results: Vec<Value> = Vec::new();
            runtime.block_on(async {
                for op in &ops {
                    match op.get("op").and_then(Value::as_str).unwrap_or("") {
                        "check" => {
                            service
                                .check_for_updates(
                                    op.get("manual").and_then(Value::as_bool).unwrap_or(true),
                                )
                                .await;
                        }
                        "download" => {
                            service.download_update().await;
                        }
                        "cancel" => {
                            service.cancel_download();
                        }
                        "dismiss" => {
                            service.dismiss_update();
                        }
                        "setChannel" => {
                            let channel = if op.get("channel").and_then(Value::as_str)
                                == Some("prerelease")
                            {
                                UpdateChannel::Prerelease
                            } else {
                                UpdateChannel::Stable
                            };
                            service.set_channel(channel);
                        }
                        "install" => {
                            let res = service
                                .install_update(
                                    op.get("force").and_then(Value::as_bool).unwrap_or(false),
                                )
                                .await;
                            install_results.push(serde_json::to_value(&res).unwrap());
                        }
                        _ => {}
                    }
                }
            });
            let entry = json!({
                "id": id,
                "initial": initial,
                "snapshots": service.recorded(),
                "final": service.get_state(),
                "installs": install_results,
                "store": std::fs::read_to_string(dir.join("update-preferences.json")).ok(),
            });
            out.push_str(&serde_json::to_string(&entry).unwrap());
            out.push('\n');
            let _ = std::fs::remove_dir_all(&dir);
        }
        std::fs::write(dump_path, out).unwrap();
    }
}
