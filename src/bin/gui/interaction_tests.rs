//! Exercise egui with a virtual window, synthetic pointer events, and no user data.
use super::tests::session;
use super::*;
use egui::{Event, RawInput};

struct Window {
    app: MigrationApp,
    ctx: egui::Context,
    labels: Vec<(String, Rect)>,
}

impl Window {
    fn new() -> Self {
        let ctx = egui::Context::default();
        configure_style(&ctx);
        // CI does not require system fonts or a window server.
        let mut fonts = FontDefinitions::default();
        let heading = fonts.families[&FontFamily::Proportional].clone();
        fonts
            .families
            .insert(FontFamily::Name("heading".into()), heading);
        ctx.set_fonts(fonts);
        let app = MigrationApp::from_settings(
            "/local".into(),
            AppSettings {
                language: LanguagePreference::English,
            },
            false,
        );
        Self {
            app,
            ctx,
            labels: Vec::new(),
        }
    }

    fn run(&mut self, mut input: RawInput) {
        input.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 600.0)));
        let output = self.ctx.run(input, |ctx| self.app.draw(ctx));
        self.labels.clear();
        for shape in output.shapes {
            if let egui::Shape::Text(text) = shape.shape {
                let rect = Rect::from_min_size(text.pos, text.galley.size());
                self.labels.push((text.galley.text().to_string(), rect));
            }
        }
    }

    fn locate(&self, label: &str) -> Pos2 {
        let rect = self
            .labels
            .iter()
            .find(|(s, _)| s == label)
            .unwrap_or_else(|| panic!("{label:?} not drawn: {:?}", self.labels))
            .1;
        assert!(
            rect.max.x <= 901.0 && rect.max.y <= 601.0,
            "{label} out of window: {rect:?}"
        );
        rect.center()
    }

    fn click(&mut self, label: &str) {
        let pos = self.locate(label);
        for pressed in [true, false] {
            self.run(RawInput {
                events: vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            });
        }
        self.run(RawInput::default());
    }
}

#[test]
fn folder_drop_selects_one_source_without_scanning_or_writing() {
    let mut window = Window::new();
    let source = tempfile::tempdir().unwrap();
    let file = egui::DroppedFile {
        path: Some(source.path().to_path_buf()),
        ..Default::default()
    };
    window.run(RawInput {
        dropped_files: vec![file.clone()],
        ..Default::default()
    });
    assert_eq!(Path::new(&window.app.source_folder), source.path());
    assert!(!window.app.busy);
    window.locate("Load chats");
    window.click("Codex CLI");
    assert_eq!(window.app.import_target, ImportTarget::Cli);
    window.click("ChatGPT Desktop");
    assert_eq!(window.app.import_target, ImportTarget::Desktop);
    window.run(RawInput {
        dropped_files: vec![file.clone(), file],
        ..Default::default()
    });
    assert!(window.app.error.is_some());
    assert_eq!(Path::new(&window.app.source_folder), source.path());
    assert_eq!(std::fs::read_dir(source.path()).unwrap().count(), 0);
}

fn catalog() -> SourceCatalog {
    let mut archived = session("archived-id").source;
    archived.thread.archived = true;
    archived.thread.title = "Old notes".into();
    SourceCatalog {
        source_codex_home: "/local".into(),
        source_platform: codex_migrate::model::PlatformKind::Windows,
        source_codex_version: None,
        projects: vec![SourceProject {
            original_cwd: "/workspace".into(),
            suggested_target: None,
            sessions: vec![session("Alpha").source, archived, session("Beta").source],
        }],
        thread_count: 3,
    }
}

#[test]
fn filtered_select_all_preserves_hidden_rows_and_clear_all_removes_them() {
    let mut window = Window::new();
    window.app.page = Page::Export;
    window.app.export_visited = true;
    window
        .app
        .apply_result(TaskResult::ExportScan(Ok(catalog())));
    window.run(RawInput::default());
    window.click("Alpha");
    assert_eq!(
        selected_ids(&window.app.export_projects),
        ["Alpha".into()].into()
    );
    window.click("Archived");
    window.locate("1 selected (1 hidden)");
    window.click("All results (1)");
    assert_eq!(
        selected_ids(&window.app.export_projects),
        ["Alpha".into(), "archived-id".into()].into()
    );
    window.click("Active");
    window.click("All results (2)");
    window.locate("Export chats (3)");
    window.click("All results (2)");
    assert_eq!(
        selected_ids(&window.app.export_projects),
        ["archived-id".into()].into()
    );
    window.click("Clear all");
    window.locate("Export chats (0)");
    assert!(selected_ids(&window.app.export_projects).is_empty());
}

#[test]
fn typing_search_keeps_folders_unchanged_and_filters_by_id_path_or_title() {
    for (query, count) in [
        ("OLD Notes", 1),
        ("Archived-ID", 1),
        ("WORKSPACE", 3),
        ("missing", 0),
    ] {
        let mut window = Window::new();
        window.app.page = Page::Html;
        window.app.apply_result(TaskResult::HtmlScan(Ok(catalog())));
        window.run(RawInput::default());
        window.click("Search title, path or ID");
        window.run(RawInput {
            events: vec![Event::Text(query.into())],
            ..Default::default()
        });
        window.run(RawInput::default());
        window.locate(&format!("All results ({count})"));
        assert_eq!(window.app.target_folder, "/local");
        assert!(window.app.html_export_folder.is_empty());
    }
}

#[test]
fn rollback_never_preselects_deletions_and_changing_home_clears_local_state() {
    let mut window = Window::new();
    window.app.page = Page::Recovery;
    window
        .app
        .apply_result(TaskResult::Transactions(Ok(vec![TransactionSummary {
            id: "abc".to_owned(),
            created_at: "2026-11-01T10:30:00Z".into(),
            source_codex_home: "/backup".into(),
            completed: true,
        }])));
    assert!(window.app.selected_transactions.is_empty());
    window.run(RawInput::default());
    window.locate("Delete backups (0)");
    window.click("Select all");
    assert!(window.app.selected_transactions.contains("abc"));
    window.app.apply_result(TaskResult::HtmlScan(Ok(catalog())));
    window.app.step = ImportStep::Preview;
    window.app.target_changed();
    assert!(window.app.transactions.is_empty() && window.app.selected_transactions.is_empty());
    assert!(!window.app.html_loaded && window.app.html_projects.is_empty());
    assert!(window.app.step == ImportStep::Select);
}

#[test]
fn project_mapping_is_required_until_history_only_is_selected() {
    let mut window = Window::new();
    window.app.apply_result(TaskResult::Scan(Ok(catalog())));
    window.run(RawInput::default());
    assert_eq!(window.app.pending_mapping_count(), 1);
    window.click("Preview import");
    assert!(!window.app.busy);
    window.click("History only");
    assert_eq!(window.app.pending_mapping_count(), 0);
    assert!(window
        .app
        .import_options()
        .history_only_projects
        .contains("/workspace"));
    window.click("History only");
    assert_eq!(window.app.pending_mapping_count(), 1);
    window.click("Back");
    window.locate("Load chats");
}

#[test]
fn export_footer_shows_full_parent_history_in_addition_to_selected_chats() {
    let mut window = Window::new();
    window.app.page = Page::Export;
    window.app.export_visited = true;
    let mut source = catalog();
    source.projects[0].sessions[0].thread.extra.insert(
        "history_base".into(),
        serde_json::json!({"thread_id":"archived-id"}),
    );
    window.app.apply_result(TaskResult::ExportScan(Ok(source)));
    window.run(RawInput::default());
    window.click("Alpha");
    window.locate("1 selected");
    window.locate("Export chats (2)");
    window.click("+ 1 parent");
    window.run(RawInput::default());
    window.locate("archived-id");
    assert_eq!(
        selected_ids(&window.app.export_projects),
        ["Alpha".into()].into()
    );
}
