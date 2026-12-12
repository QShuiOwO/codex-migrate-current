//! Path discovery, rewriting and comparison for structured rollout metadata.
use crate::path_mapper::{map_explicit, normalize};
use anyhow::{Context, Result};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Only structured metadata paths; conversation text is never inspected for mappings.
pub fn workspace_paths(content: &[u8]) -> Result<BTreeSet<String>> {
    collect_workspace_paths(content, true)
}

/// Actual workspace folders, excluding permission entries for files and globs.
pub fn runtime_workspace_paths(content: &[u8]) -> Result<BTreeSet<String>> {
    collect_workspace_paths(content, false)
}

fn collect_workspace_paths(content: &[u8], include_policy: bool) -> Result<BTreeSet<String>> {
    let mut paths = BTreeSet::new();
    for line in content.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        let mut value: Value = serde_json::from_slice(line)?;
        collect_record_paths(&mut value, include_policy, &mut paths)?;
    }
    Ok(paths)
}

pub(super) const WORKSPACE_KEYS: [&str; 2] = ["runtime_workspace_roots", "workspace_roots"];

pub(crate) fn collect_record_paths(
    value: &mut Value,
    include_policy: bool,
    paths: &mut BTreeSet<String>,
) -> Result<()> {
    if !matches!(
        value["type"].as_str(),
        Some("session_meta" | "turn_context")
    ) {
        return Ok(());
    }
    let Some(payload) = value.get_mut("payload").and_then(Value::as_object_mut) else {
        return Ok(());
    };
    for key in WORKSPACE_KEYS {
        if let Some(roots) = payload.get(key).and_then(Value::as_array) {
            paths.extend(roots.iter().filter_map(Value::as_str).map(normalize));
        }
    }
    if include_policy {
        if let Some(policy) = payload.get_mut("sandbox_policy") {
            visit_policy_paths(policy, |path, kind| {
                let normalized = normalize(path);
                let directory = if kind == PathKind::Glob {
                    glob_directory(&normalized)
                } else {
                    &normalized
                };
                paths.insert(directory.to_owned());
                Ok(())
            })?;
        }
    }
    Ok(())
}

// A glob's literal prefix may end at the root of a Windows drive or at /.
fn glob_directory(pattern: &str) -> &str {
    let prefix = pattern.split(['*', '?', '[']).next().unwrap_or(pattern);
    match prefix.rfind('/') {
        Some(0) => "/",
        Some(2) if prefix.as_bytes()[1] == b':' => &prefix[..3],
        Some(i) => &prefix[..i],
        None => prefix,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PathKind {
    WritableRoot,
    Literal,
    Glob,
}

fn visit_file_system(
    fs: &mut Value,
    mut visit: impl FnMut(&mut String, PathKind) -> Result<()>,
) -> Result<()> {
    let Some(entries) = fs.get_mut("entries").and_then(Value::as_array_mut) else {
        return Ok(());
    };
    for entry in entries {
        let Some(path) = entry.get_mut("path") else {
            continue;
        };
        match path["type"].as_str() {
            Some("path") => {
                for key in ["path", "value"] {
                    if let Some(Value::String(original)) = path.get_mut(key) {
                        visit(original, PathKind::Literal)?;
                    }
                }
            }
            Some("glob_pattern") => {
                if let Some(Value::String(pattern)) = path.get_mut("pattern") {
                    if crate::path_mapper::is_absolute_source_path(pattern) {
                        visit(pattern, PathKind::Glob)?;
                    }
                }
            }
            _ => {} // Special, relative and unknown descriptors keep their semantics.
        }
    }
    Ok(())
}

pub(super) fn visit_policy_paths(
    policy: &mut Value,
    mut visit: impl FnMut(&mut String, PathKind) -> Result<()>,
) -> Result<()> {
    if let Some(roots) = policy
        .get_mut("writable_roots")
        .and_then(Value::as_array_mut)
    {
        for root in roots {
            if let Value::String(path) = root {
                visit(path, PathKind::WritableRoot)?;
            }
        }
    }
    if let Some(fs) = policy.get_mut("file_system") {
        visit_file_system(fs, visit)?;
    }
    Ok(())
}

// Modern turn contexts mirror workspace restrictions in two more places.
// Entries can be files, protected subdirectories or globs. Only rebase entries
// under declared workspaces; they are never additional directories to create.
#[derive(Default)]
pub(super) struct WorkspaceScopes {
    session_roots: BTreeSet<String>,
}

impl WorkspaceScopes {
    pub(super) fn rebase_profiles(
        &mut self,
        payload: &mut Map<String, Value>,
        is_header: bool,
        aliases: &BTreeMap<String, String>,
        mut destination: impl FnMut(&str) -> String,
    ) -> Result<()> {
        if is_header {
            self.session_roots.clear();
            for key in WORKSPACE_KEYS {
                if let Some(roots) = payload.get(key).and_then(Value::as_array) {
                    self.session_roots
                        .extend(roots.iter().filter_map(Value::as_str).map(normalize));
                }
            }
        }
        if !payload.contains_key("permission_profile")
            && !payload.contains_key("file_system_sandbox_policy")
        {
            return Ok(());
        }
        let cwd = payload.get("cwd").and_then(Value::as_str);
        let writable = payload
            .get("sandbox_policy")
            .and_then(|v| v.get("writable_roots"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str);
        let mut mapping = self
            .session_roots
            .iter()
            .map(String::as_str)
            .chain(cwd)
            .chain(writable)
            .filter(|root| crate::path_mapper::is_absolute_source_path(root))
            .map(|root| (normalize(root), destination(root)))
            .collect::<BTreeMap<_, _>>();
        // An older import may already have the new cwd while its profile still
        // points at the source. Only trust aliases of this record's own roots.
        for (source, target) in aliases {
            if let Some(mapped) = mapping.get(&normalize(target)).cloned() {
                mapping.entry(normalize(source)).or_insert(mapped);
            }
        }
        let rebase = |path: &mut String, _| {
            if let Some(mapped) = map_explicit(path, &mapping, &crate::model::PlatformKind::Unknown)
            {
                *path = mapped.to_string_lossy().into_owned();
            }
            Ok(())
        };
        if let Some(fs) = payload
            .get_mut("permission_profile")
            .and_then(|p| p.get_mut("file_system"))
        {
            visit_file_system(fs, rebase)?;
        }
        if let Some(fs) = payload.get_mut("file_system_sandbox_policy") {
            visit_file_system(fs, rebase)?;
        }
        Ok(())
    }
}

pub fn rewrite_cwd_bytes(content: &[u8], cwd: &Path) -> Result<(Vec<u8>, usize)> {
    rewrite_workspace_bytes(content, cwd, &BTreeMap::new(), false)
}

pub fn rewrite_workspace_bytes(
    content: &[u8],
    cwd: &Path,
    mappings: &BTreeMap<String, String>,
    history_only: bool,
) -> Result<(Vec<u8>, usize)> {
    let cwd = cwd.to_string_lossy();
    let mut output = Vec::with_capacity(content.len());
    let mut changed = 0;
    let mut scopes = WorkspaceScopes::default();
    for (line_number, line) in content.split(|byte| *byte == b'\n').enumerate() {
        if line.is_empty() {
            continue;
        }
        let mut value: Value = serde_json::from_slice(line)
            .with_context(|| format!("parse rollout line {}", line_number + 1))?;
        let is_header = value["type"] == "session_meta";
        if !is_header && value["type"] != "turn_context" {
            output.extend_from_slice(line);
            output.push(b'\n');
            continue;
        }
        let original = value.clone();
        if let Some(payload) = value.get_mut("payload").and_then(Value::as_object_mut) {
            let old_cwd = payload
                .get("cwd")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let mut effective = mappings.clone();
            if !old_cwd.is_empty() {
                effective
                    .entry(normalize(&old_cwd))
                    .or_insert(cwd.to_string());
            }
            scopes.rebase_profiles(payload, is_header, mappings, |root| {
                if history_only {
                    cwd.to_string()
                } else {
                    map_explicit(root, &effective, &crate::discovery::current_platform())
                        .map(|path| path.to_string_lossy().into_owned())
                        .unwrap_or_else(|| root.to_owned())
                }
            })?;
            for key in WORKSPACE_KEYS {
                if let Some(roots) = payload.get_mut(key).and_then(Value::as_array_mut) {
                    for root in roots {
                        if let Some(path) = root.as_str() {
                            *root = Value::String(map_root(
                                path,
                                &effective,
                                cwd.as_ref(),
                                history_only,
                            )?);
                        }
                    }
                }
            }
            if let Some(policy) = payload.get_mut("sandbox_policy") {
                rewrite_policy_roots(policy, &effective, cwd.as_ref(), history_only)?;
            }
            if payload.get("cwd").and_then(Value::as_str) != Some(cwd.as_ref()) {
                payload.insert("cwd".to_owned(), Value::String(cwd.to_string()));
            }
        }
        if value != original {
            changed += 1;
            output.extend_from_slice(&serde_json::to_vec(&value)?);
        } else {
            output.extend_from_slice(line);
        }
        output.push(b'\n');
    }
    Ok((output, changed))
}

fn map_root(
    path: &str,
    mappings: &BTreeMap<String, String>,
    cwd: &str,
    history_only: bool,
) -> Result<String> {
    if history_only {
        return Ok(cwd.to_owned());
    }
    let mapped = map_explicit(path, mappings, &crate::discovery::current_platform())
        .or_else(|| Path::new(path).is_dir().then(|| path.into()))
        .ok_or_else(|| anyhow::anyhow!("workspace root requires an explicit mapping: {path}"))?;
    if !mapped.is_absolute() {
        anyhow::bail!("mapped root must be absolute: {}", mapped.display());
    }
    // Permission entries may name files/globs, so canonicalize the workspace
    // directory in the plan, not every policy entry here.
    Ok(mapped.to_string_lossy().into_owned())
}

pub fn rewrite_policy_roots(
    policy: &mut Value,
    mappings: &BTreeMap<String, String>,
    cwd: &str,
    history_only: bool,
) -> Result<()> {
    visit_policy_paths(policy, |path, _| {
        *path = map_root(path, mappings, cwd, history_only)?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rollout::{canonicalize_cwd, canonicalize_with_mappings};

    #[test]
    fn profiles_follow_workspace_roots_but_do_not_create_new_roots() {
        use serde_json::json;
        let tmp = tempfile::tempdir().unwrap();
        let work = normalize(&tmp.path().join("new").to_string_lossy());
        let assets = normalize(&tmp.path().join("assets").to_string_lossy());
        let mappings = BTreeMap::from([
            ("C:/Work".into(), work.clone()),
            ("C:/Assets".into(), assets.clone()),
        ]);
        let entries = json!([
            {"access":"read","path":{"type":"path","path":r"\\?\C:\Work\.git"}},
            {"access":"read","path":{"type":"glob_pattern","pattern":"C:/Assets/out/**/*.png"}},
            {"access":"read","path":{"type":"special","value":{"kind":"root"}}},
            {"access":"read","path":{"type":"path","value":"C:/Work-other/config"}},
            {"access":"read","path":{"type":"glob_pattern","pattern":"relative/*.png"}}
        ]);
        let header = json!({"type":"session_meta","payload":{"cwd":"C:/Work","runtime_workspace_roots":["C:/Work","C:/Assets"]}});
        let turn = json!({"type":"turn_context","payload":{"cwd":"c:/work",
            "permission_profile":{"file_system":{"entries":entries}},
            "file_system_sandbox_policy":{"entries":entries}}});
        let msg = json!({"type":"event_msg","payload":{"message":"C:/Work","permission_profile":{"file_system":{"entries":entries}}}});
        let source = format!("{header}\n{turn}\n{msg}\n");
        assert_eq!(
            workspace_paths(source.as_bytes()).unwrap(),
            BTreeSet::from(["C:/Work".into(), "C:/Assets".into()])
        );
        for history_only in [false, true] {
            let (output, changed) = rewrite_workspace_bytes(
                source.as_bytes(),
                Path::new(&work),
                &mappings,
                history_only,
            )
            .unwrap();
            assert_eq!(changed, 2);
            let lines = std::str::from_utf8(&output)
                .unwrap()
                .lines()
                .collect::<Vec<_>>();
            assert_eq!(lines[2], msg.to_string());
            let mapped: Value = serde_json::from_str(lines[1]).unwrap();
            let mut expected = entries.clone();
            expected[0]["path"]["path"] = json!(format!("{work}/.git"));
            let destination = if history_only { &work } else { &assets };
            expected[1]["path"]["pattern"] = json!(format!("{destination}/out/**/*.png"));
            assert_eq!(
                mapped["payload"]["permission_profile"]["file_system"]["entries"],
                expected
            );
            assert_eq!(
                mapped["payload"]["file_system_sandbox_policy"]["entries"],
                expected
            );
            assert_eq!(
                canonicalize_cwd(source.as_bytes()),
                canonicalize_cwd(&output)
            );
            let changed_policy = String::from_utf8(output)
                .unwrap()
                .replace("/.git", "/.other");
            assert_ne!(
                canonicalize_cwd(source.as_bytes()),
                canonicalize_cwd(changed_policy.as_bytes())
            );
        }
    }

    #[test]
    fn previous_import_with_stale_permission_metadata_can_be_refreshed() {
        let tmp = tempfile::tempdir().unwrap();
        let new = normalize(&tmp.path().to_string_lossy());
        let mappings = BTreeMap::from([("C:/Old".into(), new.clone())]);
        let source = r#"{"type":"turn_context","payload":{"cwd":"C:/Old","permission_profile":{"file_system":{"entries":[{"access":"read","path":{"type":"path","path":"C:/Old/.git"}}]}}}}"#;
        let stale = source.replacen("C:/Old", &new, 1);
        assert_eq!(
            canonicalize_with_mappings(source.as_bytes(), &mappings),
            canonicalize_with_mappings(stale.as_bytes(), &mappings)
        );
        let (fixed, _) =
            rewrite_workspace_bytes(stale.as_bytes(), tmp.path(), &mappings, false).unwrap();
        let value: Value = serde_json::from_slice(&fixed).unwrap();
        let path = value["payload"]["permission_profile"]["file_system"]["entries"][0]["path"]
            ["path"]
            .as_str()
            .unwrap();
        assert_eq!(normalize(path), format!("{new}/.git"));
    }

    #[test]
    fn glob_directory_handles_drive_and_unix_roots() {
        assert_eq!(glob_directory("C:/*.png"), "C:/");
        assert_eq!(glob_directory("/*.png"), "/");
        assert_eq!(
            glob_directory("//server/share/data/*.png"),
            "//server/share/data"
        );
    }

    #[test]
    fn extra_glob_mapping_preserves_file_and_wildcard_restrictions() {
        let root = tempfile::tempdir().unwrap();
        let old = normalize(&root.path().join("old").to_string_lossy());
        let new = normalize(&root.path().join("new").to_string_lossy());
        for suffix in ["readme.txt", "*.png"] {
            let pattern = format!("{old}/{suffix}");
            let content = serde_json::json!({"type":"turn_context","payload":{"cwd":new,"sandbox_policy":{"file_system":{"entries":[{"path":{"type":"glob_pattern","pattern":pattern}}]}}}}).to_string();
            assert_eq!(
                workspace_paths(content.as_bytes()).unwrap(),
                BTreeSet::from([old.clone()])
            );
            let (mapped, _) = rewrite_workspace_bytes(
                content.as_bytes(),
                Path::new(&new),
                &BTreeMap::from([(old.clone(), new.clone())]),
                false,
            )
            .unwrap();
            let value: Value = serde_json::from_slice(&mapped).unwrap();
            assert_eq!(
                value["payload"]["sandbox_policy"]["file_system"]["entries"][0]["path"]["pattern"],
                format!("{new}/{suffix}")
            );
        }
    }
}
