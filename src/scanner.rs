use crate::model::{ExportManifest, ScannedThread, ThreadRecord};
use crate::sqlite_adapter;
use anyhow::{anyhow, Context, Result};
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;
use walkdir::WalkDir;

#[derive(Debug, Default)]
struct DbMetadata {
    title: String,
    created_at: i64,
    updated_at: i64,
    cwd: String,
    source: String,
    thread_source: Option<String>,
    model_provider: String,
    cli_version: String,
    first_user_message: String,
    sandbox_policy: Option<String>,
    approval_mode: Option<String>,
    model: Option<String>,
    reasoning_effort: Option<String>,
    extra: BTreeMap<String, Value>,
}

pub fn scan_codex_home(home: &Path, state_db: Option<&Path>) -> Result<Vec<ScannedThread>> {
    let mut db_metadata = state_db
        .map(load_db_metadata)
        .transpose()?
        .unwrap_or_default();
    let manifest_path = home.join(crate::selective_export::MANIFEST_NAME);
    let manifest = if manifest_path.is_file() {
        let manifest: ExportManifest = serde_json::from_slice(&fs::read(&manifest_path)?)
            .with_context(|| {
                format!("read selected-export metadata {}", manifest_path.display())
            })?;
        if manifest.format_version != 1 {
            anyhow::bail!(
                "unsupported selected-export format: {}",
                manifest.format_version
            );
        }
        let mut ids = std::collections::HashSet::new();
        for record in &manifest.threads {
            if !ids.insert(record.id.as_str()) {
                anyhow::bail!(
                    "duplicate thread in selected-export metadata: {}",
                    record.id
                );
            }
            db_metadata
                .entry(record.id.clone())
                .or_insert_with(|| DbMetadata {
                    title: record.title.clone(),
                    created_at: record.created_at,
                    updated_at: record.updated_at,
                    cwd: record.cwd.clone(),
                    source: record.source.clone(),
                    thread_source: record.thread_source.clone(),
                    model_provider: record.model_provider.clone(),
                    cli_version: record.cli_version.clone(),
                    first_user_message: record.first_user_message.clone(),
                    sandbox_policy: record.sandbox_policy.clone(),
                    approval_mode: record.approval_mode.clone(),
                    model: record.model.clone(),
                    reasoning_effort: record.reasoning_effort.clone(),
                    extra: record.extra.clone(),
                });
        }
        Some(manifest)
    } else {
        None
    };
    let mut result = Vec::new();
    scan_directory(&home.join("sessions"), false, &db_metadata, &mut result)?;
    scan_directory(
        &home.join("archived_sessions"),
        true,
        &db_metadata,
        &mut result,
    )?;
    if let Some(manifest) = manifest {
        let records = result
            .iter()
            .map(|thread| (thread.record.id.as_str(), &thread.record))
            .collect::<HashMap<_, _>>();
        if records.len() != result.len() || records.len() != manifest.threads.len() {
            anyhow::bail!("selected-export conversation list does not match its metadata");
        }
        for expected in &manifest.threads {
            let actual = records.get(expected.id.as_str()).ok_or_else(|| {
                anyhow!("selected-export conversation is missing: {}", expected.id)
            })?;
            if actual.sha256 != expected.sha256 || actual.byte_len != expected.byte_len {
                anyhow::bail!(
                    "selected-export conversation checksum mismatch: {}",
                    expected.id
                );
            }
        }
    }
    result.sort_by(|left, right| {
        left.record
            .updated_at
            .cmp(&right.record.updated_at)
            .then_with(|| left.record.id.cmp(&right.record.id))
    });
    Ok(result)
}

fn scan_directory(
    root: &Path,
    archived: bool,
    db_metadata: &HashMap<String, DbMetadata>,
    output: &mut Vec<ScannedThread>,
) -> Result<()> {
    if !root.exists() {
        return Ok(());
    }
    for entry in WalkDir::new(root).follow_links(false) {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("jsonl") {
            continue;
        }
        output.push(scan_rollout(path, root, archived, db_metadata)?);
    }
    Ok(())
}

fn scan_rollout(
    path: &Path,
    root: &Path,
    archived: bool,
    db_metadata: &HashMap<String, DbMetadata>,
) -> Result<ScannedThread> {
    let content = fs::read(path).with_context(|| format!("read rollout {}", path.display()))?;
    if content.is_empty() {
        return Err(anyhow!("empty rollout: {}", path.display()));
    }
    let reader = BufReader::new(content.as_slice());
    let mut id = None;
    let mut cwd = None;
    let mut timestamp = None;
    let mut source = None;
    let mut thread_source = None;
    let mut provider = None;
    let mut cli_version = None;
    let mut title = None;
    let mut first_user_message = None;
    let mut extra = BTreeMap::new();
    let mut seen_session_meta = false;
    let mut workspace_paths = std::collections::BTreeSet::new();

    for (index, line) in reader.lines().enumerate() {
        let line =
            line.with_context(|| format!("read line {} in {}", index + 1, path.display()))?;
        let mut value: Value = serde_json::from_str(&line)
            .with_context(|| format!("invalid JSON line {} in {}", index + 1, path.display()))?;
        crate::rollout::collect_record_paths(&mut value, true, &mut workspace_paths)?;
        match value.get("type").and_then(Value::as_str) {
            Some("session_meta") if !seen_session_meta => {
                // The first header identifies this rollout. Forks can contain
                // copied ancestor headers later in their inline history; those
                // must not replace the child's identity or lineage metadata.
                seen_session_meta = true;
                let payload = &value["payload"];
                for key in [
                    "history_mode",
                    "history_base",
                    "forked_from_id",
                    "forked_from_ordinal_exclusive",
                    "parent_thread_id",
                    "runtime_workspace_roots",
                    "originator",
                    "creator_user_id",
                    "creator_account_id",
                ] {
                    if let Some(value) = payload.get(key) {
                        extra.insert(key.to_owned(), value.clone());
                    }
                }
                id = payload.get("id").and_then(Value::as_str).map(str::to_owned);
                cwd = payload
                    .get("cwd")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                timestamp = payload
                    .get("timestamp")
                    .and_then(Value::as_str)
                    .and_then(parse_timestamp);
                source = payload.get("source").map(|value| {
                    value
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| value.to_string())
                });
                thread_source = payload
                    .get("thread_source")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                provider = payload
                    .get("model_provider")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                cli_version = payload
                    .get("cli_version")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
            }
            Some("event_msg") => {
                let payload = &value["payload"];
                if payload.get("type").and_then(Value::as_str) == Some("thread_name_updated") {
                    title = payload
                        .get("thread_name")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                }
                if first_user_message.is_none()
                    && payload.get("type").and_then(Value::as_str) == Some("user_message")
                {
                    first_user_message = payload
                        .get("message")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                }
                if first_user_message.is_none()
                    && payload.get("type").and_then(Value::as_str) == Some("item_completed")
                    && payload["item"]["type"].as_str() == Some("UserMessage")
                {
                    first_user_message = extract_message_text(&payload["item"]);
                }
            }
            Some("response_item") if first_user_message.is_none() => {
                let payload = &value["payload"];
                if payload.get("type").and_then(Value::as_str) == Some("message")
                    && payload.get("role").and_then(Value::as_str) == Some("user")
                {
                    first_user_message = extract_message_text(payload);
                }
            }
            _ => {}
        }
    }

    let id = id
        .or_else(|| id_from_filename(path))
        .ok_or_else(|| anyhow!("cannot determine thread id for {}", path.display()))?;
    let metadata = db_metadata.get(&id);
    if let Some(metadata) = metadata {
        // Rollout lineage is authoritative; UI-only fields come from the DB.
        for (key, value) in &metadata.extra {
            extra.entry(key.clone()).or_insert_with(|| value.clone());
        }
    }
    let sha256 = hex::encode(Sha256::digest(&content));
    if let Some(roots) = extra
        .get("source_project")
        .and_then(|p| p["roots"].as_array())
    {
        workspace_paths.extend(
            roots
                .iter()
                .filter_map(Value::as_str)
                .map(crate::path_mapper::normalize),
        );
    }
    extra.insert(
        "_migrate_workspace_paths".to_owned(),
        serde_json::json!(workspace_paths),
    );
    let relative = path
        .strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/");
    let archive_path = if archived {
        format!("archived_sessions/{relative}")
    } else {
        format!("sessions/{relative}")
    };

    let record = ThreadRecord {
        id,
        title: metadata
            .and_then(|value| {
                value
                    .extra
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|name| !name.trim().is_empty())
                    .map(str::to_owned)
                    .or_else(|| Some(value.title.clone()))
            })
            .filter(|value| !value.is_empty())
            .or_else(|| title.filter(|value| !value.is_empty()))
            .or_else(|| first_user_message.as_deref().map(summarize_title))
            .unwrap_or_default(),
        created_at: metadata
            .map(|value| value.created_at)
            .or(timestamp)
            .unwrap_or_default(),
        updated_at: metadata
            .map(|value| value.updated_at)
            .or(timestamp)
            .unwrap_or_default(),
        cwd: cwd
            .or_else(|| metadata.map(|value| value.cwd.clone()))
            .unwrap_or_default(),
        source: source
            .or_else(|| metadata.map(|value| value.source.clone()))
            .unwrap_or_else(|| "unknown".to_owned()),
        thread_source: thread_source
            .or_else(|| metadata.and_then(|value| value.thread_source.clone())),
        model_provider: provider
            .or_else(|| metadata.map(|value| value.model_provider.clone()))
            .unwrap_or_else(|| "openai".to_owned()),
        cli_version: cli_version
            .or_else(|| metadata.map(|value| value.cli_version.clone()))
            .unwrap_or_default(),
        archived,
        archive_path,
        sha256,
        byte_len: content.len() as u64,
        first_user_message: metadata
            .map(|value| value.first_user_message.clone())
            .filter(|value| !value.is_empty())
            .or(first_user_message)
            .unwrap_or_default(),
        sandbox_policy: metadata.and_then(|value| value.sandbox_policy.clone()),
        approval_mode: metadata.and_then(|value| value.approval_mode.clone()),
        model: metadata.and_then(|value| value.model.clone()),
        reasoning_effort: metadata.and_then(|value| value.reasoning_effort.clone()),
        extra,
    };
    Ok(ScannedThread {
        record,
        source_path: path.to_path_buf(),
        content,
    })
}

fn load_db_metadata(path: &Path) -> Result<HashMap<String, DbMetadata>> {
    let connection = sqlite_adapter::open_readable(path)
        .with_context(|| format!("open state DB {}", path.display()))?;
    let has_threads: Option<i64> = connection
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='threads'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if has_threads.is_none() {
        return Ok(HashMap::new());
    }
    let columns = table_columns(&connection, "threads")?;
    let optional = |name: &str, fallback: &str| {
        if columns.iter().any(|column| column == name) {
            name.to_owned()
        } else {
            fallback.to_owned()
        }
    };
    let sql = format!(
        "SELECT id, title, created_at, updated_at, cwd, source, model_provider, \
         {}, {}, {}, {}, {}, {}, {} FROM threads",
        optional("cli_version", "''"),
        optional("first_user_message", "''"),
        optional("sandbox_policy", "NULL"),
        optional("approval_mode", "NULL"),
        optional("model", "NULL"),
        optional("reasoning_effort", "NULL"),
        optional("thread_source", "NULL"),
    );
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            DbMetadata {
                title: row.get(1)?,
                created_at: row.get(2)?,
                updated_at: row.get(3)?,
                cwd: row.get(4)?,
                source: row.get(5)?,
                model_provider: row.get(6)?,
                cli_version: row.get(7)?,
                first_user_message: row.get(8)?,
                sandbox_policy: row.get(9)?,
                approval_mode: row.get(10)?,
                model: row.get(11)?,
                reasoning_effort: row.get(12)?,
                thread_source: row.get(13)?,
                extra: BTreeMap::new(),
            },
        ))
    })?;
    let mut result = HashMap::new();
    for row in rows {
        let (id, metadata) = row?;
        result.insert(id, metadata);
    }
    drop(statement);
    let extras = [
        "history_mode",
        "name",
        "is_pinned",
        "originator",
        "creator_user_id",
        "creator_account_id",
        "agent_nickname",
        "agent_role",
        "agent_path",
        "memory_mode",
        "git_sha",
        "git_branch",
        "git_origin_url",
        "created_at_ms",
        "updated_at_ms",
        "project_id",
        "tokens_used",
        "has_user_event",
    ]
    .into_iter()
    .filter(|key| columns.iter().any(|column| column == key))
    .collect::<Vec<_>>();
    if !extras.is_empty() {
        let mut stmt =
            connection.prepare(&format!("SELECT id, {} FROM threads", extras.join(",")))?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            if let Some(metadata) = result.get_mut(&id) {
                for (index, key) in extras.iter().enumerate() {
                    use rusqlite::types::ValueRef;
                    let value = match row.get_ref(index + 1)? {
                        ValueRef::Null => Value::Null,
                        ValueRef::Integer(n) => Value::from(n),
                        ValueRef::Real(n) => Value::from(n),
                        ValueRef::Text(s) => Value::from(String::from_utf8_lossy(s).into_owned()),
                        ValueRef::Blob(_) => continue,
                    };
                    metadata.extra.insert((*key).to_owned(), value);
                }
            }
        }
    }
    attach_projects(&connection, &mut result)?;
    Ok(result)
}

// Read ordered roots once, then match threads by ID instead of rescanning every
// thread for each project. Older stores have neither of these tables.
fn attach_projects(
    connection: &Connection,
    threads: &mut HashMap<String, DbMetadata>,
) -> Result<()> {
    let projects_exist: bool = connection.query_row(
        "SELECT count(*)=2 FROM sqlite_master WHERE type='table' AND name IN ('projects','project_roots')",
        [], |row| row.get(0))?;
    if !projects_exist {
        return Ok(());
    }
    let mut roots = HashMap::<String, Vec<String>>::new();
    let mut stmt = connection
        .prepare("SELECT project_id, path FROM project_roots ORDER BY project_id, position")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        roots.entry(row.get(0)?).or_default().push(row.get(1)?);
    }
    let mut projects = HashMap::new();
    let mut stmt = connection.prepare("SELECT id, name, metadata FROM projects")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let name: String = row.get(1)?;
        let metadata: Option<String> = row.get(2)?;
        let metadata = metadata
            .as_deref()
            .and_then(|text| serde_json::from_str::<Value>(text).ok());
        let project = serde_json::json!({
            "id": id, "name": name, "metadata": metadata, "roots": roots.remove(&id).unwrap_or_default()
        });
        projects.insert(id, project);
    }
    for thread in threads.values_mut() {
        if let Some(project) = thread
            .extra
            .get("project_id")
            .and_then(Value::as_str)
            .and_then(|id| projects.get(id))
        {
            thread
                .extra
                .insert("source_project".into(), project.clone());
        }
    }
    Ok(())
}

fn table_columns(connection: &Connection, table: &str) -> Result<Vec<String>> {
    let mut statement = connection.prepare(&format!("PRAGMA table_info({table})"))?;
    let rows = statement.query_map([], |row| row.get::<_, String>(1))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

fn parse_timestamp(value: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|value| value.timestamp())
}

fn id_from_filename(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    let suffix = stem.rsplit('-').take(5).collect::<Vec<_>>();
    if suffix.len() != 5 {
        return None;
    }
    Some(suffix.into_iter().rev().collect::<Vec<_>>().join("-"))
}

fn extract_message_text(payload: &Value) -> Option<String> {
    let content = payload.get("content")?.as_array()?;
    for item in content {
        if let Some(text) = item.get("text").and_then(Value::as_str) {
            return Some(text.to_owned());
        }
    }
    None
}

fn summarize_title(value: &str) -> String {
    let compact = value.split_whitespace().collect::<Vec<_>>().join(" ");
    compact.chars().take(80).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn rejects_malformed_jsonl() {
        let home = TempDir::new().unwrap();
        let sessions = home.path().join("sessions");
        fs::create_dir_all(&sessions).unwrap();
        fs::write(
            sessions.join("rollout-2026-06-19T12-00-00-11111111-2222-3333-4444-555555555555.jsonl"),
            b"{not-json}\n",
        )
        .unwrap();
        assert!(scan_codex_home(home.path(), None).is_err());
    }

    #[test]
    fn scans_archived_unicode_session() {
        let home = TempDir::new().unwrap();
        let archived = home.path().join("archived_sessions");
        fs::create_dir_all(&archived).unwrap();
        let id = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
        let line = serde_json::json!({
            "timestamp": "2026-06-19T04:00:00Z",
            "type": "session_meta",
            "payload": {
                "id": id,
                "timestamp": "2026-06-19T04:00:00Z",
                "cwd": "/项目/论文",
                "source": "vscode",
                "model_provider": "openai",
                "cli_version": "0.142.0"
            }
        });
        fs::write(
            archived.join(format!("rollout-2026-06-19T12-00-00-{id}.jsonl")),
            format!("{line}\n"),
        )
        .unwrap();
        let threads = scan_codex_home(home.path(), None).unwrap();
        assert_eq!(threads.len(), 1);
        assert!(threads[0].record.archived);
        assert_eq!(threads[0].record.cwd, "/项目/论文");
    }

    #[test]
    fn inline_ancestor_headers_do_not_replace_the_rollout_identity_or_lineage() {
        let home = TempDir::new().unwrap();
        let sessions = home.path().join("sessions");
        fs::create_dir_all(&sessions).unwrap();
        let child = serde_json::json!({"type":"session_meta","payload":{
            "id":"child","timestamp":"2026-10-24T00:00:00Z","cwd":"/child",
            "source":"cli","thread_source":"user","model_provider":"child-provider",
            "cli_version":"0.166.0","history_mode":"paginated","forked_from_id":"parent",
            "runtime_workspace_roots":["/child"],"originator":"child-origin"
        }});
        let ancestor = serde_json::json!({"type":"session_meta","payload":{
            "id":"parent","timestamp":"2026-10-01T00:00:00Z","cwd":"/parent",
            "source":"vscode","thread_source":"other","model_provider":"parent-provider",
            "cli_version":"0.164.0","history_mode":"legacy","forked_from_id":"grandparent",
            "history_base":{"thread_id":"grandparent","end_ordinal_exclusive":3,"end_byte_offset":10},
            "runtime_workspace_roots":["/parent"],"originator":"parent-origin"
        }});
        let message = serde_json::json!({"type":"event_msg","payload":{"type":"user_message","message":"Preserved inline history"}});
        let bytes = format!("{child}\n{ancestor}\n{message}\n");
        fs::write(sessions.join("rollout-child.jsonl"), &bytes).unwrap();
        let threads = scan_codex_home(home.path(), None).unwrap();
        let record = &threads[0].record;
        assert_eq!(record.id, "child");
        assert_eq!(record.cwd, "/child");
        assert_eq!(record.source, "cli");
        assert_eq!(record.thread_source.as_deref(), Some("user"));
        assert_eq!(record.model_provider, "child-provider");
        assert_eq!(record.cli_version, "0.166.0");
        assert_eq!(
            record.created_at,
            parse_timestamp("2026-10-24T00:00:00Z").unwrap()
        );
        assert!(record.paginated());
        assert_eq!(record.extra["forked_from_id"], "parent");
        assert_eq!(record.extra["originator"], "child-origin");
        assert_eq!(
            record.extra["runtime_workspace_roots"],
            serde_json::json!(["/child"])
        );
        assert!(
            record.history_parent().is_none(),
            "inline history must not inherit an external ancestor dependency"
        );
        assert_eq!(record.first_user_message, "Preserved inline history");
        assert_eq!(threads[0].content, bytes.as_bytes());
    }
}
