use crate::discovery::Environment;
use crate::model::{
    ImportOptions, ImportPlan, ImportTarget, MergeAction, PlannedThread, ScannedThread,
    SourceCatalog,
};
use crate::path_mapper::{history_only_path, map_explicit, normalize};
use crate::rollout;
use crate::scanner;
use anyhow::{anyhow, Context, Result};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

pub fn build_plan(
    catalog: &SourceCatalog,
    source_threads: &[ScannedThread],
    environment: &Environment,
    options: &ImportOptions,
) -> Result<ImportPlan> {
    let existing =
        scanner::scan_codex_home(&environment.codex_home, environment.state_db.as_deref())?;
    let existing = existing
        .into_iter()
        .map(|thread| (thread.record.id.clone(), thread))
        .collect::<HashMap<_, _>>();
    let mut source = source_threads
        .iter()
        .map(|thread| (thread.record.id.clone(), thread))
        .collect::<HashMap<_, _>>();
    let source_ids = source.keys().cloned().collect::<HashSet<_>>();
    for (id, thread) in &existing {
        source.entry(id.clone()).or_insert(thread);
    }
    let order = dependency_order(&source, &options.selected_thread_ids)?;
    let dependency_thread_ids = order
        .iter()
        .filter(|id| !options.selected_thread_ids.contains(*id))
        .cloned()
        .collect();
    let mut threads = Vec::new();
    let mut workspace_directories = std::collections::BTreeSet::new();

    for thread_id in &order {
        let source_thread = source
            .get(thread_id)
            .ok_or_else(|| anyhow!("selected thread does not exist in source: {thread_id}"))?;
        let original_cwd = normalize(&source_thread.record.cwd);
        let implicit = !options.selected_thread_ids.contains(thread_id);
        let mapped =
            map_explicit(&original_cwd, &options.mappings, &environment.platform).or_else(|| {
                Path::new(&original_cwd)
                    .is_dir()
                    .then(|| PathBuf::from(&original_cwd))
            });
        let history_only =
            options.history_only_projects.contains(&original_cwd) || (implicit && mapped.is_none());
        let mapped_cwd = if history_only {
            history_only_path(
                &environment.codex_home.join("migration_history"),
                &original_cwd,
            )
        } else {
            mapped.ok_or_else(|| anyhow!("selected project is not mapped: {original_cwd}"))?
        };
        // CLI directory filtering needs the canonical location. Keep Desktop's
        // existing path spelling (including Windows 8.3 aliases) unchanged.
        let mapped_cwd = if options.target == ImportTarget::Cli {
            crate::path_mapper::local_directory(&mapped_cwd)?
        } else {
            mapped_cwd
        };
        let (action, mut reason) = match existing.get(thread_id) {
            None => (MergeAction::Import, "thread UUID is not present".to_owned()),
            Some(target) if target.record.sha256 == source_thread.record.sha256 => (
                MergeAction::SkipIdentical,
                "source and target hashes match".to_owned(),
            ),
            Some(target) => {
                compare_contents(&source_thread.content, &target.content, &options.mappings)
            }
        };
        if implicit {
            reason = format!("required history_base ancestor; {reason}");
        }
        let target_path = match (&action, existing.get(thread_id)) {
            (MergeAction::SkipIdentical | MergeAction::KeepTargetLonger, Some(existing_thread)) => {
                existing_thread.source_path.clone()
            }
            _ => environment
                .codex_home
                .join(&source_thread.record.archive_path),
        };
        let mut record = if action == MergeAction::KeepTargetLonger {
            existing[thread_id].record.clone()
        } else {
            source_thread.record.clone()
        };
        record.cwd = source_thread.record.cwd.clone();
        // Keep UI metadata from the longer target, but project identity belongs
        // to the source selection so repeating an import uses the same key.
        if let Some(project) = source_thread.record.extra.get("source_project") {
            record
                .extra
                .insert("source_project".to_owned(), project.clone());
        } else {
            record.extra.remove("source_project");
        }
        if implicit && !source_ids.contains(thread_id) {
            record.extra.insert(
                "_migrate_existing_dependency".to_owned(),
                serde_json::Value::Bool(true),
            );
        }
        let resume_in_cli = options.target == ImportTarget::Cli && !implicit && !history_only;
        if resume_in_cli {
            record.source = "cli".into();
            record.thread_source = Some("user".into());
            record.archived = false;
            reason.push_str("; activate for codex resume in the mapped working directory");
        }
        // Preflight the bytes actually kept/imported before starting any write transaction.
        let content = if matches!(
            action,
            MergeAction::SkipIdentical | MergeAction::KeepTargetLonger
        ) {
            &existing[thread_id].content
        } else {
            &source_thread.content
        };
        let (rewritten, _) =
            rollout::rewrite_workspace_bytes(content, &mapped_cwd, &options.mappings, history_only)
                .with_context(|| format!("check workspace mappings for thread {thread_id}"))?;
        workspace_directories.insert(mapped_cwd.to_string_lossy().into_owned());
        workspace_directories.extend(rollout::runtime_workspace_paths(&rewritten)?);
        if !history_only {
            // Create only mapping bases actually used by this selection. Permission
            // descendants such as .git and glob patterns must not become folders.
            for path in rollout::workspace_paths(content)? {
                if let Some((old, _)) = options
                    .mappings
                    .iter()
                    .filter(|(old, _)| crate::path_mapper::source_prefix_matches(&path, old))
                    .max_by_key(|(old, _)| old.len())
                {
                    let target = map_explicit(old, &options.mappings, &environment.platform)
                        .expect("mapping was selected above");
                    workspace_directories.insert(target.to_string_lossy().into_owned());
                }
            }
            if let Some(roots) = record
                .extra
                .get("source_project")
                .and_then(|p| p["roots"].as_array())
            {
                for root in roots.iter().filter_map(serde_json::Value::as_str) {
                    let mapped = map_explicit(root, &options.mappings, &environment.platform)
                        .or_else(|| Path::new(root).is_dir().then(|| PathBuf::from(root)))
                        .ok_or_else(|| anyhow!("source project root requires a mapping: {root} (thread {thread_id})"))?;
                    workspace_directories.insert(mapped.to_string_lossy().into_owned());
                }
            }
        }
        threads.push(PlannedThread {
            resume_in_cli,
            thread: record,
            source_path: source_thread.source_path.to_string_lossy().into_owned(),
            mapped_cwd: mapped_cwd.to_string_lossy().into_owned(),
            history_only,
            target_path: target_path.to_string_lossy().into_owned(),
            action,
            reason,
        });
    }
    // Keep topological order: register ancestors before their forks.
    let conflicts = threads
        .iter()
        .filter(|thread| thread.action == MergeAction::Conflict)
        .count();
    for directory in &workspace_directories {
        crate::path_mapper::validate_directory_destination(Path::new(directory))?;
    }
    Ok(ImportPlan {
        target: options.target,
        source_codex_home: catalog.source_codex_home.clone(),
        codex_home: environment.codex_home.to_string_lossy().into_owned(),
        threads,
        conflicts,
        dependency_thread_ids,
        mappings: options.mappings.clone(),
        workspace_directories,
    })
}

fn dependency_order(
    source: &HashMap<String, &ScannedThread>,
    selected: &std::collections::BTreeSet<String>,
) -> Result<Vec<String>> {
    let records = source
        .iter()
        .map(|(id, thread)| (id.clone(), &thread.record))
        .collect();
    history_dependency_order(&records, selected)
}

pub(crate) fn history_dependency_order(
    source: &HashMap<String, &crate::model::ThreadRecord>,
    selected: &std::collections::BTreeSet<String>,
) -> Result<Vec<String>> {
    fn visit(
        id: &str,
        source: &HashMap<String, &crate::model::ThreadRecord>,
        visiting: &mut HashSet<String>,
        done: &mut HashSet<String>,
        order: &mut Vec<String>,
    ) -> Result<()> {
        if done.contains(id) {
            return Ok(());
        }
        if !visiting.insert(id.to_owned()) {
            anyhow::bail!("cyclic history_base lineage at {id}");
        }
        let thread = source
            .get(id)
            .ok_or_else(|| anyhow!("missing history_base ancestor or selected thread: {id}"))?;
        if let Some(parent) = thread.history_parent() {
            visit(parent, source, visiting, done, order)?;
        }
        visiting.remove(id);
        done.insert(id.to_owned());
        order.push(id.to_owned());
        Ok(())
    }
    let mut order = Vec::new();
    let mut visiting = HashSet::new();
    let mut done = HashSet::new();
    for id in selected {
        visit(id, source, &mut visiting, &mut done, &mut order)?;
    }
    Ok(order)
}

fn compare_contents(
    source: &[u8],
    target: &[u8],
    mappings: &BTreeMap<String, String>,
) -> (MergeAction, String) {
    if let (Some(source), Some(target)) = (
        rollout::canonicalize_with_mappings(source, mappings),
        rollout::canonicalize_with_mappings(target, mappings),
    ) {
        if source == target {
            return (
                MergeAction::SkipIdentical,
                "source and target differ only by mapped cwd metadata".to_owned(),
            );
        }
        if source.starts_with(&target) {
            return (
                MergeAction::ReplaceWithLonger,
                "target rollout is a normalized prefix of source".to_owned(),
            );
        }
        if target.starts_with(&source) {
            return (
                MergeAction::KeepTargetLonger,
                "source rollout is a normalized prefix of target".to_owned(),
            );
        }
    }
    if source.starts_with(target) {
        (
            MergeAction::ReplaceWithLonger,
            "target rollout is a byte-for-byte prefix of source".to_owned(),
        )
    } else if target.starts_with(source) {
        (
            MergeAction::KeepTargetLonger,
            "source rollout is a byte-for-byte prefix of target".to_owned(),
        )
    } else {
        (
            MergeAction::Conflict,
            "same UUID has divergent rollout content".to_owned(),
        )
    }
}

pub fn selected_source_bytes<'a>(
    source_threads: &'a [ScannedThread],
    source_path: &Path,
) -> Option<&'a [u8]> {
    source_threads
        .iter()
        .find(|thread| thread.source_path == source_path)
        .map(|thread| thread.content.as_slice())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_prefix_and_conflict() {
        let mappings = BTreeMap::new();
        assert_eq!(
            compare_contents(b"abc", b"ab", &mappings).0,
            MergeAction::ReplaceWithLonger
        );
        assert_eq!(
            compare_contents(b"ab", b"abc", &mappings).0,
            MergeAction::KeepTargetLonger
        );
        assert_eq!(
            compare_contents(b"abc", b"abd", &mappings).0,
            MergeAction::Conflict
        );
        assert_eq!(
            compare_contents(
                br#"{"type":"session_meta","payload":{"cwd":"/old"}}"#,
                br#"{"type":"session_meta","payload":{"cwd":"/new"}}"#,
                &mappings
            )
            .0,
            MergeAction::SkipIdentical
        );
    }

    #[test]
    fn lineage_is_topological_and_rejects_missing_or_cyclic_ancestors() {
        let home = tempfile::TempDir::new().unwrap();
        std::fs::create_dir(home.path().join("sessions")).unwrap();
        for (id, parent) in [("parent", None), ("child", Some("parent"))] {
            let mut meta = serde_json::json!({"id":id,"cwd":"/old","history_mode":"paginated"});
            if let Some(parent) = parent {
                meta["history_base"] = serde_json::json!({"thread_id":parent});
            }
            std::fs::write(
                home.path().join("sessions").join(format!("{id}.jsonl")),
                serde_json::json!({"type":"session_meta","payload":meta}).to_string(),
            )
            .unwrap();
        }
        let mut threads = scanner::scan_codex_home(home.path(), None).unwrap();
        let selected = std::collections::BTreeSet::from(["child".to_owned()]);
        let map = threads.iter().map(|t| (t.record.id.clone(), t)).collect();
        assert_eq!(
            dependency_order(&map, &selected).unwrap(),
            ["parent", "child"]
        );
        let missing = threads
            .iter()
            .filter(|t| t.record.id != "parent")
            .map(|t| (t.record.id.clone(), t))
            .collect();
        assert!(dependency_order(&missing, &selected)
            .unwrap_err()
            .to_string()
            .contains("missing"));
        threads
            .iter_mut()
            .find(|t| t.record.id == "parent")
            .unwrap()
            .record
            .extra
            .insert(
                "history_base".to_owned(),
                serde_json::json!({"thread_id":"child"}),
            );
        let cyclic = threads.iter().map(|t| (t.record.id.clone(), t)).collect();
        assert!(dependency_order(&cyclic, &selected)
            .unwrap_err()
            .to_string()
            .contains("cyclic"));
    }
}
