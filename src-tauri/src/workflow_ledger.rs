// Mirror of src/main/workflows/workflow-ledger.ts — the JSON import ledger at
// <cacheDir>/workflow-import-ledger.json is shared with Electron, so records
// keep the Electron field set and the tolerant parse rules.
#![allow(dead_code)]

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Component, Path, PathBuf};

const MAX_RECORDS: usize = 500;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorkflowImportRecord {
    pub id: String,
    pub workflow_name: String,
    pub source_kind: String,
    pub source_label: String,
    pub source_url: Option<String>,
    pub civitai_model_id: Option<i64>,
    pub civitai_version_id: Option<i64>,
    pub original_file_name: Option<String>,
    pub file_name: String,
    pub file_path: String,
    pub folder: String,
    pub imported_at: String,
    pub format: String,
    pub compatibility: String,
    pub missing_node_count: i64,
    pub missing_model_count: i64,
    pub archive_entry: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct WorkflowImportLedger {
    file_path: PathBuf,
}

/// Lexical equivalent of Node `path.resolve` for already-absolute Windows or
/// POSIX paths (the only shapes this ledger ever sees).
pub(crate) fn lexical_resolve(raw: &str) -> PathBuf {
    let input = Path::new(raw);
    let base = if input.is_absolute() {
        input.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("/"))
            .join(input)
    };
    let mut out = PathBuf::new();
    let mut pending_up = 0usize;
    let parts: Vec<Component<'_>> = base.components().collect();
    // First pass counts ".." against preceding normal components (lexical).
    let mut kept: Vec<Component<'_>> = Vec::new();
    for part in parts.iter().rev() {
        match part {
            Component::ParentDir => pending_up += 1,
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) => {
                kept.push(*part);
                pending_up = 0;
            }
            _ => {
                if pending_up > 0 {
                    pending_up -= 1;
                } else {
                    kept.push(*part);
                }
            }
        }
    }
    for part in kept.into_iter().rev() {
        out.push(part.as_os_str());
    }
    out
}

fn same_resolved_path(left: &str, right: &str) -> bool {
    let left = lexical_resolve(left);
    let right = lexical_resolve(right);
    let key = |path: &PathBuf| -> String {
        let text = path.to_string_lossy().replace('\\', "/");
        // Windows paths are case-insensitive; Node's win32.resolve keeps the
        // original case, so comparisons here are case-folded for stability.
        if text.len() >= 2 && text.as_bytes()[1] == b':' && text.as_bytes()[0].is_ascii_alphabetic()
        {
            text.to_lowercase()
        } else {
            text
        }
    };
    key(&left) == key(&right)
}

fn optional_string(value: Option<&String>) -> Option<String> {
    value
        .filter(|value| !value.trim().is_empty())
        .map(|value| value.to_string())
}

fn optional_number(value: Option<&serde_json::Value>) -> Option<i64> {
    value
        .and_then(|value| value.as_f64())
        .filter(|value| value.is_finite())
        .map(|value| value as i64)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRecord {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    workflow_name: Option<String>,
    #[serde(default)]
    source_kind: Option<String>,
    #[serde(default)]
    source_label: Option<String>,
    #[serde(default)]
    source_url: Option<String>,
    #[serde(default)]
    civitai_model_id: Option<serde_json::Value>,
    #[serde(default)]
    civitai_version_id: Option<serde_json::Value>,
    #[serde(default)]
    original_file_name: Option<String>,
    #[serde(default)]
    file_name: Option<String>,
    #[serde(default)]
    file_path: Option<String>,
    #[serde(default)]
    folder: Option<String>,
    #[serde(default)]
    imported_at: Option<String>,
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    compatibility: Option<String>,
    #[serde(default)]
    missing_node_count: Option<serde_json::Value>,
    #[serde(default)]
    missing_model_count: Option<serde_json::Value>,
    #[serde(default)]
    archive_entry: Option<String>,
}

fn parse_record(value: serde_json::Value) -> Option<WorkflowImportRecord> {
    let raw: RawRecord = serde_json::from_value(value).ok()?;
    // JS checks `typeof field === "string"` — empty strings are valid records.
    Some(WorkflowImportRecord {
        id: raw.id?,
        workflow_name: raw.workflow_name?,
        file_name: raw.file_name?,
        file_path: raw.file_path?,
        folder: raw.folder?,
        imported_at: raw.imported_at?,
        source_kind: match raw.source_kind.as_deref() {
            Some("file") | Some("civitai") | Some("archive") => raw.source_kind?,
            _ => "url".into(),
        },
        format: match raw.format.as_deref() {
            Some("api") => "api".into(),
            _ => "ui".into(),
        },
        compatibility: match raw.compatibility.as_deref() {
            Some("compatible") | Some("incompatible") => raw.compatibility?,
            _ => "unknown".into(),
        },
        source_label: raw.source_label.unwrap_or_default(),
        source_url: optional_string(raw.source_url.as_ref()),
        civitai_model_id: optional_number(raw.civitai_model_id.as_ref()),
        civitai_version_id: optional_number(raw.civitai_version_id.as_ref()),
        original_file_name: optional_string(raw.original_file_name.as_ref()),
        missing_node_count: optional_number(raw.missing_node_count.as_ref()).unwrap_or(0),
        missing_model_count: optional_number(raw.missing_model_count.as_ref()).unwrap_or(0),
        archive_entry: optional_string(raw.archive_entry.as_ref()),
    })
}

impl WorkflowImportLedger {
    pub(crate) fn new(file_path: PathBuf) -> Self {
        Self { file_path }
    }

    pub(crate) fn list(&self) -> Vec<WorkflowImportRecord> {
        if !self.file_path.exists() {
            return Vec::new();
        }
        let Ok(text) = fs::read_to_string(&self.file_path) else {
            return Vec::new();
        };
        let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&text) else {
            return Vec::new();
        };
        match parsed.as_array() {
            Some(items) => items.iter().cloned().filter_map(parse_record).collect(),
            None => Vec::new(),
        }
    }

    pub(crate) fn get_by_file_path(&self, file_path: &str) -> Option<WorkflowImportRecord> {
        self.list()
            .into_iter()
            .find(|record| same_resolved_path(&record.file_path, file_path))
    }

    pub(crate) fn upsert(&self, record: &WorkflowImportRecord) {
        let mut records: Vec<WorkflowImportRecord> = self
            .list()
            .into_iter()
            .filter(|entry| !same_resolved_path(&entry.file_path, &record.file_path))
            .collect();
        records.insert(0, record.clone());
        records.truncate(MAX_RECORDS);
        self.write(&records);
    }

    pub(crate) fn remove_by_file_path(&self, file_path: &str) -> bool {
        let records = self.list();
        let next: Vec<WorkflowImportRecord> = records
            .into_iter()
            .filter(|record| !same_resolved_path(&record.file_path, file_path))
            .collect();
        if next.len() == self.list().len() {
            return false;
        }
        self.write(&next);
        true
    }

    fn write(&self, records: &[WorkflowImportRecord]) {
        if let Some(parent) = self.file_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let rendered = serde_json::to_string_pretty(records).unwrap_or_else(|_| "[]".into());
        let temp = PathBuf::from(format!("{}.tmp", self.file_path.to_string_lossy()));
        if fs::write(&temp, format!("{rendered}\n")).is_ok() {
            let _ = fs::rename(&temp, &self.file_path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_ledger_path(tag: &str) -> PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!(
            "kirea-ledger-test-{}-{tag}.json",
            std::process::id()
        ));
        let _ = fs::remove_file(&path);
        path
    }

    fn record(id: &str, file_path: &str) -> WorkflowImportRecord {
        WorkflowImportRecord {
            id: id.into(),
            workflow_name: format!("Workflow {id}"),
            source_kind: "url".into(),
            source_label: "https://example.test".into(),
            source_url: Some("https://example.test/w.json".into()),
            civitai_model_id: None,
            civitai_version_id: None,
            original_file_name: None,
            file_name: format!("{id}.json"),
            file_path: file_path.into(),
            folder: "C:\\ComfyUI\\user\\default\\workflows".into(),
            imported_at: "2026-12-21T00:00:00.000Z".into(),
            format: "ui".into(),
            compatibility: "unknown".into(),
            missing_node_count: 0,
            missing_model_count: 0,
            archive_entry: None,
        }
    }

    #[test]
    fn upsert_get_and_remove_round_trip() {
        let path = temp_ledger_path("round");
        let ledger = WorkflowImportLedger::new(path.clone());
        assert!(ledger.list().is_empty());
        ledger.upsert(&record("a", "C:\\wf\\one.json"));
        ledger.upsert(&record("b", "C:\\wf\\two.json"));
        // Newest first, like unshift + slice.
        let binding = ledger.list();
        let ids: Vec<&str> = binding.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec!["b", "a"]);
        assert!(ledger.get_by_file_path("C:\\wf\\one.json").is_some());
        assert!(ledger
            .get_by_file_path("C:\\wf\\sub\\..\\one.json")
            .is_some());
        assert!(ledger.remove_by_file_path("C:\\wf\\one.json"));
        assert!(!ledger.remove_by_file_path("C:\\wf\\one.json"));
        assert_eq!(ledger.list().len(), 1);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn tolerant_parse_drops_invalid_records() {
        let path = temp_ledger_path("tolerant");
        fs::write(
            &path,
            r#"[{"id":"ok","workflowName":"n","fileName":"f.json","filePath":"C:\\wf\\f.json","folder":"C:\\wf","importedAt":"x","sourceKind":"weird","missingNodeCount":"7"},
{"id":"","workflowName":"keep-empty-id","fileName":"e.json","filePath":"C:\\wf\\e.json","folder":"C:\\wf","importedAt":"x"},
{"id":7,"workflowName":"skip-nonstring-id","fileName":"f.json","filePath":"C:\\x","folder":"C:","importedAt":"x"},
{"workflowName":"skip2"},
42]"#,
        )
        .unwrap();
        let ledger = WorkflowImportLedger::new(path.clone());
        let records = ledger.list();
        // Empty-string ids survive (JS only checks typeof); numeric/missing ids drop.
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].id, "ok");
        assert_eq!(records[0].source_kind, "url"); // unknown enum falls back
        assert_eq!(records[0].format, "ui");
        assert_eq!(records[0].compatibility, "unknown");
        assert_eq!(records[0].missing_node_count, 0); // non-finite → 0
        assert_eq!(records[0].source_label, "");
        assert_eq!(records[1].id, "");
        let _ = fs::remove_file(&path);

        fs::write(&path, "not json at all").unwrap();
        assert!(WorkflowImportLedger::new(path.clone()).list().is_empty());
        let _ = fs::remove_file(&path);
    }
}
