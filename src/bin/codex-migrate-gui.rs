#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

use codex_migrate::model::{
    DiagnosticReport, ImportOptions, ImportPlan, ImportTarget, MergeAction, SourceCatalog,
    SourceProject, SourceSession,
};
use codex_migrate::operations::{self, ImportSummary, TransactionSummary, VerificationReport};
use codex_migrate::path_mapper::{map_explicit, normalize};
use codex_migrate::selective_export::{self, SelectedExportSummary};
use codex_migrate::settings::{self, AppSettings, LanguagePreference};
use eframe::egui::{
    self, Align, Align2, Color32, FontData, FontDefinitions, FontFamily, FontId, Layout, Margin,
    Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextStyle, TextWrapMode, Vec2, WidgetText,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

#[path = "gui/choose.rs"]
mod choose;
#[path = "gui/sessions.rs"]
mod sessions;
use sessions::{selection_summary, session_list, SessionFilter};
#[path = "gui/design.rs"]
mod design;
use design::*;

#[cfg(feature = "standalone")]
const STANDALONE_NOTICES: &str = include_str!(concat!(env!("OUT_DIR"), "/standalone-notices.txt"));
#[cfg(target_os = "windows")]
const OPTICAL_TEXT_OFFSET_Y: f32 = 0.0;
#[cfg(not(target_os = "windows"))]
const OPTICAL_TEXT_OFFSET_Y: f32 = 3.0;

#[derive(Clone, Copy)]
enum LineIcon {
    Brand,
    Desktop,
    Terminal,
    Search,
    Close,
    Refresh,
    Arrow,
    Shield,
    Edit,
    Import,
    Export,
    Recovery,
    Logs,
    Folder,
    ChevronDown,
    ChevronRight,
    Check,
    Warning,
    Repair,
    Html,
    Settings,
}

fn main() -> eframe::Result<()> {
    let icon = application_icon();
    eframe::run_native(
        concat!("Codex Migrate ", env!("CARGO_PKG_VERSION")),
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([1160.0, 760.0])
                .with_min_inner_size([900.0, 600.0])
                .with_drag_and_drop(true)
                .with_icon(icon),
            ..Default::default()
        },
        Box::new(|context| Ok(Box::new(MigrationApp::new(context)))),
    )
}

fn application_icon() -> egui::IconData {
    let image = image::load_from_memory(include_bytes!("../../assets/icons/codex-migrate-512.png"))
        .expect("embedded app icon must be a valid PNG")
        .into_rgba8();
    let (width, height) = image.dimensions();
    egui::IconData {
        rgba: image.into_raw(),
        width,
        height,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Import,
    Export,
    Repair,
    Html,
    Recovery,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ImportStep {
    Choose,
    Select,
    Preview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CheckState {
    None,
    Partial,
    All,
}

struct UiSession {
    source: SourceSession,
    selected: bool,
}

struct UiProject {
    original_cwd: String,
    target_path: String,
    history_only: bool,
    expanded: bool,
    sessions: Vec<UiSession>,
    extra_roots: BTreeMap<String, String>,
}

struct ConfirmationSpec<'a> {
    title: &'a str,
    message: &'a str,
    details: &'a [&'a str],
    action: &'a str,
    destructive: bool,
    chinese: bool,
}

#[derive(Clone)]
struct CompletionNotice {
    title: String,
    message: String,
    detail: String,
}

impl UiProject {
    fn state(&self) -> CheckState {
        let selected = self
            .sessions
            .iter()
            .filter(|session| session.selected)
            .count();
        match selected {
            0 => CheckState::None,
            value if value == self.sessions.len() => CheckState::All,
            _ => CheckState::Partial,
        }
    }

    fn set_selected(&mut self, selected: bool) {
        for session in &mut self.sessions {
            session.selected = selected;
        }
    }

    fn selected_count(&self) -> usize {
        self.sessions
            .iter()
            .filter(|session| session.selected)
            .count()
    }

    fn is_ready(&self) -> bool {
        self.selected_count() == 0
            || self.history_only
            || (!self.target_path.is_empty() && Path::new(&self.target_path).is_dir())
    }

    fn required_extra_roots(&self) -> BTreeSet<String> {
        let cwd = normalize(&self.original_cwd);
        let paths = self
            .sessions
            .iter()
            .filter(|session| session.selected)
            .filter_map(|session| {
                session
                    .source
                    .thread
                    .extra
                    .get("_migrate_workspace_paths")?
                    .as_array()
            })
            .flatten()
            .filter_map(serde_json::Value::as_str);
        let paths = paths.map(normalize).collect::<BTreeSet<_>>();
        self.extra_roots
            .keys()
            .filter(|root| {
                paths.iter().any(|path| {
                    !codex_migrate::path_mapper::source_prefix_matches(path, &cwd)
                        && codex_migrate::path_mapper::source_prefix_matches(path, root)
                })
            })
            .cloned()
            .collect()
    }

    fn pending_import_path_count(&self) -> usize {
        if self.selected_count() == 0 || self.history_only {
            return 0;
        }
        usize::from(!self.is_ready())
            + self
                .required_extra_roots()
                .iter()
                .filter(|root| {
                    let target = &self.extra_roots[*root];
                    codex_migrate::path_mapper::validate_directory_destination(Path::new(target))
                        .is_err()
                })
                .count()
    }
}

enum TaskEvent {
    Progress(String),
    Complete(Box<TaskResult>),
}

enum TaskResult {
    Scan(Result<SourceCatalog, String>),
    RepairScan(Result<SourceCatalog, String>),
    HtmlScan(Result<SourceCatalog, String>),
    ExportScan(Result<SourceCatalog, String>),
    Plan(Result<ImportPlan, String>),
    Import(Result<ImportSummary, String>),
    Rebind(Result<ImportSummary, String>),
    HtmlExport(Result<codex_migrate::html_export::HtmlExportSummary, String>),
    Export(Result<SelectedExportSummary, String>),
    Diagnose(Result<DiagnosticReport, String>),
    Verify(Result<VerificationReport, String>),
    Transactions(Result<Vec<TransactionSummary>, String>),
    Rollback(Result<String, String>),
    DeleteTransactions(Result<usize, String>),
}

struct MigrationApp {
    import_target: ImportTarget,
    page: Page,
    step: ImportStep,
    source_folder: String,
    edit_source: bool,
    import_filter: SessionFilter,
    export_filter: SessionFilter,
    html_filter: SessionFilter,
    html_loaded: bool,
    repair_loaded: bool,
    transactions_loaded: bool,
    target_folder: String,
    export_source: String,
    export_parent: String,
    export_visited: bool,
    export_catalog: Option<SourceCatalog>,
    export_projects: Vec<UiProject>,
    projects: Vec<UiProject>,
    repair_projects: Vec<UiProject>,
    html_projects: Vec<UiProject>,
    html_export_folder: String,
    show_all_repair_projects: bool,
    repair_parent_source: String,
    repair_parent_target: String,
    parent_source: String,
    parent_target: String,
    plan: Option<ImportPlan>,
    diagnostic: Option<DiagnosticReport>,
    transactions: Vec<TransactionSummary>,
    selected_transaction: Option<String>,
    selected_transactions: BTreeSet<String>,
    busy: bool,
    receiver: Option<Receiver<TaskEvent>>,
    status: String,
    logs: Vec<String>,
    show_logs: bool,
    error: Option<String>,
    success: Option<String>,
    import_completion: Option<ImportSummary>,
    completion_notice: Option<CompletionNotice>,
    confirm_import: bool,
    confirm_rollback: bool,
    confirm_delete_transactions: bool,
    confirm_rebind: bool,
    settings: AppSettings,
    system_chinese: bool,
}

impl MigrationApp {
    fn new(context: &eframe::CreationContext<'_>) -> Self {
        configure_style(&context.egui_ctx);
        install_system_font(&context.egui_ctx);
        let default_home = codex_migrate::discovery::discover(None)
            .map(|environment| environment.codex_home)
            .unwrap_or_else(|_| PathBuf::from(".codex"))
            .to_string_lossy()
            .into_owned();
        Self::from_settings(
            default_home,
            AppSettings::load(),
            settings::system_is_chinese(),
        )
    }

    fn from_settings(default_home: String, settings: AppSettings, system_chinese: bool) -> Self {
        Self {
            import_target: ImportTarget::for_platform(),
            page: Page::Import,
            step: ImportStep::Choose,
            source_folder: String::new(),
            edit_source: false,
            import_filter: SessionFilter::default(),
            export_filter: SessionFilter::default(),
            html_filter: SessionFilter::default(),
            html_loaded: false,
            repair_loaded: false,
            transactions_loaded: false,
            target_folder: default_home.clone(),
            export_source: default_home,
            export_parent: dirs::download_dir()
                .or_else(dirs::desktop_dir)
                .unwrap_or_else(|| PathBuf::from("."))
                .to_string_lossy()
                .into_owned(),
            export_visited: false,
            export_catalog: None,
            export_projects: Vec::new(),
            projects: Vec::new(),
            repair_projects: Vec::new(),
            html_projects: Vec::new(),
            html_export_folder: String::new(),
            show_all_repair_projects: false,
            repair_parent_source: String::new(),
            repair_parent_target: String::new(),
            parent_source: String::new(),
            parent_target: String::new(),
            plan: None,
            diagnostic: None,
            transactions: Vec::new(),
            selected_transaction: None,
            selected_transactions: BTreeSet::new(),
            busy: false,
            receiver: None,
            status: String::new(),
            logs: Vec::new(),
            show_logs: false,
            error: None,
            success: None,
            import_completion: None,
            completion_notice: None,
            confirm_import: false,
            confirm_rollback: false,
            confirm_delete_transactions: false,
            confirm_rebind: false,
            settings,
            system_chinese,
        }
    }

    fn chinese(&self) -> bool {
        match self.settings.language {
            LanguagePreference::System => self.system_chinese,
            LanguagePreference::Chinese => true,
            LanguagePreference::English => false,
        }
    }

    fn start_task(&mut self, task: impl FnOnce(Sender<TaskEvent>) + Send + 'static) {
        if self.busy {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        self.busy = true;
        self.status = tr(self.chinese(), "正在处理…", "Working…").to_owned();
        self.error = None;
        self.success = None;
        self.receiver = Some(receiver);
        std::thread::spawn(move || task(sender));
    }

    fn poll_tasks(&mut self, context: &egui::Context) {
        let mut events = Vec::new();
        if let Some(receiver) = &self.receiver {
            while let Ok(event) = receiver.try_recv() {
                events.push(event);
            }
        }
        for event in events {
            match event {
                TaskEvent::Progress(message) => {
                    self.status = message.clone();
                    self.logs.push(message);
                }
                TaskEvent::Complete(result) => {
                    self.busy = false;
                    self.receiver = None;
                    self.apply_result(*result);
                    if !self.busy
                        && self.error.is_none()
                        && !self.status.is_empty()
                        && self.logs.last() != Some(&self.status)
                    {
                        self.logs.push(self.status.clone());
                    }
                }
            }
        }
        if self.busy {
            context.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    fn apply_result(&mut self, result: TaskResult) {
        let zh = self.chinese();
        match result {
            TaskResult::Scan(result) => match result {
                Ok(catalog) => {
                    self.import_filter = SessionFilter::default();
                    self.parent_target.clear();
                    self.projects = catalog
                        .projects
                        .iter()
                        .map(project_to_ui)
                        .collect::<Vec<_>>();
                    self.parent_source = common_parent(
                        self.projects
                            .iter()
                            .map(|project| project.original_cwd.as_str()),
                    )
                    .unwrap_or_default();
                    self.status = format!(
                        "{} {} {} · {} {}",
                        tr(zh, "已读取", "Loaded"),
                        self.projects.len(),
                        tr(zh, "个项目", "projects"),
                        catalog.thread_count,
                        tr(zh, "条对话", "chats")
                    );
                    self.success = Some(self.status.clone());
                    self.plan = None;
                    self.step = ImportStep::Select;
                }
                Err(error) => self.fail(error),
            },
            TaskResult::RepairScan(result) => match result {
                Ok(catalog) => {
                    self.repair_loaded = true;
                    self.repair_parent_target.clear();
                    self.repair_projects = catalog.projects.iter().map(project_to_ui).collect();
                    for project in &mut self.repair_projects {
                        project.set_selected(project_has_path_problem(project));
                    }
                    self.repair_parent_source = common_parent(
                        self.repair_projects
                            .iter()
                            .map(|project| project.original_cwd.as_str()),
                    )
                    .unwrap_or_default();
                    self.status = format!(
                        "{} {} {} · {} {}",
                        tr(zh, "已读取", "Loaded"),
                        self.repair_projects.len(),
                        tr(zh, "个项目", "projects"),
                        catalog.thread_count,
                        tr(zh, "条对话", "chats")
                    );
                }
                Err(error) => self.fail(error),
            },
            TaskResult::HtmlScan(result) => match result {
                Ok(catalog) => {
                    self.html_loaded = true;
                    self.html_filter = SessionFilter::default();
                    self.html_projects = unselected_projects(&catalog);
                    self.status = format!(
                        "{} {} {}",
                        tr(zh, "已读取", "Loaded"),
                        catalog.thread_count,
                        tr(zh, "条本机对话", "local chats")
                    );
                }
                Err(error) => self.fail(error),
            },
            TaskResult::ExportScan(result) => match result {
                Ok(catalog) => {
                    self.export_filter = SessionFilter::default();
                    self.export_projects = unselected_projects(&catalog);
                    self.status = format!(
                        "{} {} {}",
                        tr(zh, "已读取", "Loaded"),
                        catalog.thread_count,
                        tr(zh, "条本机对话", "local chats")
                    );
                    self.export_catalog = Some(catalog);
                }
                Err(error) => self.fail(error),
            },
            TaskResult::Plan(result) => match result {
                Ok(plan) => {
                    let conflicts = plan
                        .threads
                        .iter()
                        .filter(|thread| thread.action == MergeAction::Conflict)
                        .map(|thread| thread.thread.id.clone())
                        .collect::<BTreeSet<_>>();
                    if !conflicts.is_empty() {
                        for project in &mut self.projects {
                            for session in &mut project.sessions {
                                if conflicts.contains(&session.source.thread.id) {
                                    session.selected = false;
                                }
                            }
                        }
                        self.error = Some(format!(
                            "{} {}",
                            conflicts.len(),
                            tr(
                                zh,
                                "个分叉冲突会话已自动取消选择，请重新预览",
                                "divergent sessions were deselected; preview again"
                            )
                        ));
                        self.plan = None;
                        self.step = ImportStep::Select;
                    } else {
                        self.status = format!(
                            "{}: {} {}",
                            tr(zh, "预览完成", "Preview ready"),
                            plan.threads.len(),
                            tr(zh, "条对话", "chats")
                        );
                        self.success = Some(self.status.clone());
                        self.plan = Some(plan);
                        self.step = ImportStep::Preview;
                    }
                }
                Err(error) => self.fail(error),
            },
            TaskResult::Import(result) => match result {
                Ok(summary) => {
                    self.status = format!(
                        "{}: {} {}, {} {}",
                        tr(zh, "导入完成", "Import completed"),
                        summary.imported,
                        tr(zh, "个新增", "new"),
                        summary.refreshed,
                        tr(zh, "个索引已刷新", "indexes refreshed")
                    );
                    self.success = Some(format!(
                        "{}. {}: {}",
                        self.status,
                        tr(zh, "回滚事务", "Rollback transaction"),
                        summary.transaction_id
                    ));
                    self.import_completion = Some(summary);
                    self.transactions_loaded = false;
                }
                Err(error) => self.fail(error),
            },
            TaskResult::Rebind(result) => match result {
                Ok(summary) => {
                    self.status = format!(
                        "{}：{}",
                        tr(zh, "路径修复完成", "Path repair completed"),
                        summary.refreshed + summary.imported
                    );
                    self.import_completion = Some(summary);
                }
                Err(error) => self.fail(error),
            },
            TaskResult::HtmlExport(result) => match result {
                Ok(summary) => {
                    self.status = format!(
                        "{} {} {}",
                        tr(zh, "已导出", "Exported"),
                        summary.exported,
                        tr(zh, "个 HTML 会话", "HTML sessions")
                    );
                    self.success = Some(self.status.clone());
                    let detail = summary
                        .files
                        .first()
                        .and_then(|path| Path::new(path).parent())
                        .map(|path| path.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    self.completion_notice = Some(CompletionNotice {
                        title: tr(zh, "HTML 导出完成", "HTML export completed").to_owned(),
                        message: format!(
                            "{} {} {}",
                            tr(zh, "已导出", "Exported"),
                            summary.exported,
                            tr(zh, "条对话", "chats")
                        ),
                        detail,
                    });
                }
                Err(error) => self.fail(error),
            },
            TaskResult::Export(result) => match result {
                Ok(summary) => {
                    self.status = format!(
                        "{} {} {} · {} {}",
                        tr(zh, "已导出", "Exported"),
                        summary.selected_count,
                        tr(zh, "个所选对话", "selected conversations"),
                        summary.dependency_count,
                        tr(zh, "个依赖父对话", "required ancestors")
                    );
                    self.success = Some(format!("{}：{}", self.status, summary.output));
                    self.completion_notice = Some(CompletionNotice {
                        title: tr(zh, "所选对话导出完成", "Selected conversations exported")
                            .to_owned(),
                        message: self.status.clone(),
                        detail: summary.output,
                    });
                }
                Err(error) => self.fail(error),
            },
            TaskResult::Diagnose(result) => match result {
                Ok(report) => {
                    self.status = if report.issues.is_empty() {
                        tr(
                            zh,
                            "诊断完成，未发现迁移问题",
                            "Diagnostics completed; no migration issues found",
                        )
                        .to_owned()
                    } else {
                        format!(
                            "{} {} {}",
                            tr(zh, "诊断完成，发现", "Diagnostics found"),
                            report.issues.len(),
                            tr(zh, "个问题", "issues")
                        )
                    };
                    self.diagnostic = Some(report);
                }
                Err(error) => self.fail(error),
            },
            TaskResult::Verify(result) => match result {
                Ok(report) => {
                    self.status = tr(zh, "完整验证通过", "Full verification passed").to_owned();
                    self.success = Some(self.status.clone());
                    self.diagnostic = Some(report.migration_check);
                }
                Err(error) => self.fail(error),
            },
            TaskResult::Transactions(result) => match result {
                Ok(transactions) => {
                    self.selected_transaction = None;
                    self.transactions_loaded = true;
                    self.selected_transactions.clear();
                    self.status = if zh {
                        format!("已读取 {} 个回滚备份", transactions.len())
                    } else {
                        format!("Loaded {} rollback backups", transactions.len())
                    };
                    self.transactions = transactions;
                }
                Err(error) => self.fail(error),
            },
            TaskResult::Rollback(result) => match result {
                Ok(id) => {
                    self.status = format!(
                        "{} {}",
                        tr(zh, "已回滚事务", "Rolled back transaction"),
                        short_id(&id)
                    );
                    self.success = Some(self.status.clone());
                    self.selected_transaction = None;
                    self.refresh_transactions();
                }
                Err(error) => self.fail(error),
            },
            TaskResult::DeleteTransactions(result) => match result {
                Ok(deleted) => {
                    self.status = format!(
                        "{} {} {}",
                        tr(zh, "已删除", "Deleted"),
                        deleted,
                        tr(zh, "个回滚备份", "rollback backups")
                    );
                    self.completion_notice = Some(CompletionNotice {
                        title: tr(zh, "回滚数据已删除", "Rollback data deleted").to_owned(),
                        message: self.status.clone(),
                        detail: String::new(),
                    });
                    self.selected_transactions.clear();
                    self.refresh_transactions();
                }
                Err(error) => self.fail(error),
            },
        }
    }

    fn fail(&mut self, error: String) {
        self.status = tr(self.chinese(), "操作失败", "Operation failed").to_owned();
        self.logs.push(error.clone());
        self.error = Some(error);
        self.show_logs = true;
    }

    fn scan(&mut self) {
        let source = PathBuf::from(self.source_folder.trim());
        let zh = self.chinese();
        self.start_task(move |sender| {
            let _ = sender.send(TaskEvent::Progress(
                tr(
                    zh,
                    "正在读取来源 Codex 文件夹…",
                    "Reading source Codex folder…",
                )
                .to_owned(),
            ));
            let result = operations::scan_source(&source).map_err(display_error);
            let _ = sender.send(TaskEvent::Complete(Box::new(TaskResult::Scan(result))));
        });
    }

    fn scan_repair(&mut self) {
        let target = optional_path(&self.target_folder);
        self.start_task(move |sender| {
            let result = operations::scan_local(target.as_deref()).map_err(display_error);
            let _ = sender.send(TaskEvent::Complete(Box::new(TaskResult::RepairScan(
                result,
            ))));
        });
    }

    fn scan_html(&mut self) {
        let target = optional_path(&self.target_folder);
        self.start_task(move |sender| {
            let result = operations::scan_local(target.as_deref()).map_err(display_error);
            let _ = sender.send(TaskEvent::Complete(Box::new(TaskResult::HtmlScan(result))));
        });
    }

    fn rebind(&mut self) {
        let target = optional_path(&self.target_folder);
        let mut options = options_from_projects(&self.repair_projects);
        options.target = self.import_target;
        self.start_task(move |sender| {
            let progress_sender = sender.clone();
            let result = operations::rebind_existing(target.as_deref(), &options, move |message| {
                let _ = progress_sender.send(TaskEvent::Progress(message));
            })
            .map_err(display_error);
            let _ = sender.send(TaskEvent::Complete(Box::new(TaskResult::Rebind(result))));
        });
    }

    fn export_selected_html(&mut self) {
        let target = optional_path(&self.target_folder);
        let selected = selected_ids(&self.html_projects);
        let output = optional_path(&self.html_export_folder);
        self.start_task(move |sender| {
            let result = operations::export_html(target.as_deref(), &selected, output.as_deref())
                .map_err(display_error);
            let _ = sender.send(TaskEvent::Complete(Box::new(TaskResult::HtmlExport(
                result,
            ))));
        });
    }

    fn apply_parent_mapping(&mut self) {
        apply_parent_mapping_to(
            &mut self.repair_projects,
            &self.repair_parent_source,
            &self.repair_parent_target,
        );
    }

    fn apply_import_parent_mapping(&mut self) {
        apply_parent_mapping_to(&mut self.projects, &self.parent_source, &self.parent_target);
        self.plan = None;
    }

    fn preview(&mut self) {
        if self.pending_mapping_count() > 0 {
            self.fail(
                tr(
                    self.chinese(),
                    "请先映射所有待处理目录（包括额外目录），再预览导入。",
                    "Map all pending folders, including additional folders, before previewing.",
                )
                .to_owned(),
            );
            return;
        }
        let source = PathBuf::from(self.source_folder.trim());
        let target = optional_path(&self.target_folder);
        let options = self.import_options();
        let zh = self.chinese();
        self.start_task(move |sender| {
            let _ = sender.send(TaskEvent::Progress(
                tr(zh, "正在计算导入计划…", "Calculating import plan…").to_owned(),
            ));
            let result = operations::plan_directory_import(&source, target.as_deref(), &options)
                .map_err(display_error);
            let _ = sender.send(TaskEvent::Complete(Box::new(TaskResult::Plan(result))));
        });
    }

    fn import(&mut self) {
        self.import_completion = None;
        let source = PathBuf::from(self.source_folder.trim());
        let target = optional_path(&self.target_folder);
        let options = self.import_options();
        self.start_task(move |sender| {
            let progress_sender = sender.clone();
            let result = operations::import_directory(
                &source,
                target.as_deref(),
                &options,
                move |message| {
                    let _ = progress_sender.send(TaskEvent::Progress(message));
                },
            )
            .map_err(display_error);
            let _ = sender.send(TaskEvent::Complete(Box::new(TaskResult::Import(result))));
        });
    }

    fn export(&mut self) {
        let source = PathBuf::from(self.export_source.trim());
        let parent = PathBuf::from(self.export_parent.trim());
        let selected = selected_ids(&self.export_projects);
        self.start_task(move |sender| {
            let progress_sender = sender.clone();
            let result = selective_export::export(&source, &parent, &selected, move |message| {
                let _ = progress_sender.send(TaskEvent::Progress(message));
            })
            .map_err(display_error);
            let _ = sender.send(TaskEvent::Complete(Box::new(TaskResult::Export(result))));
        });
    }

    fn scan_export(&mut self) {
        let source = self.export_source.trim().to_owned();
        self.export_visited = true;
        if source.is_empty() {
            self.error = Some(
                tr(
                    self.chinese(),
                    "请先选择对话来源",
                    "Choose a source folder first",
                )
                .into(),
            );
            return;
        }
        self.export_catalog = None;
        self.export_projects.clear();
        self.start_task(move |sender| {
            let result = selective_export::scan(Path::new(&source)).map_err(display_error);
            let _ = sender.send(TaskEvent::Complete(Box::new(TaskResult::ExportScan(
                result,
            ))));
        });
    }

    fn diagnose(&mut self, verify: bool) {
        let target = optional_path(&self.target_folder);
        self.start_task(move |sender| {
            let result = if verify {
                TaskResult::Verify(operations::verify(target.as_deref()).map_err(display_error))
            } else {
                TaskResult::Diagnose(operations::diagnose(target.as_deref()).map_err(display_error))
            };
            let _ = sender.send(TaskEvent::Complete(Box::new(result)));
        });
    }

    fn refresh_transactions(&mut self) {
        let target = optional_path(&self.target_folder);
        self.start_task(move |sender| {
            let result = operations::list_transactions(target.as_deref()).map_err(display_error);
            let _ = sender.send(TaskEvent::Complete(Box::new(TaskResult::Transactions(
                result,
            ))));
        });
    }

    fn rollback(&mut self) {
        let Some(id) = self.selected_transaction.clone() else {
            self.error = Some(
                tr(
                    self.chinese(),
                    "请先选择一个回滚事务",
                    "Select a rollback transaction first",
                )
                .to_owned(),
            );
            return;
        };
        let target = optional_path(&self.target_folder);
        self.start_task(move |sender| {
            let result = operations::rollback(target.as_deref(), &id)
                .map(|_| id)
                .map_err(display_error);
            let _ = sender.send(TaskEvent::Complete(Box::new(TaskResult::Rollback(result))));
        });
    }

    fn delete_selected_transactions(&mut self) {
        if self.selected_transactions.is_empty() {
            self.error = Some(
                tr(
                    self.chinese(),
                    "请至少选择一个要删除的回滚事务",
                    "Select at least one rollback transaction to delete",
                )
                .to_owned(),
            );
            return;
        }
        let target = optional_path(&self.target_folder);
        let ids = self
            .selected_transactions
            .iter()
            .cloned()
            .collect::<Vec<_>>();
        self.start_task(move |sender| {
            let result =
                operations::delete_transactions(target.as_deref(), &ids).map_err(display_error);
            let _ = sender.send(TaskEvent::Complete(Box::new(
                TaskResult::DeleteTransactions(result),
            )));
        });
    }

    fn import_options(&self) -> ImportOptions {
        let mut options = options_from_projects(&self.projects);
        options.target = self.import_target;
        options
    }

    fn selected_count(&self) -> usize {
        self.projects.iter().map(UiProject::selected_count).sum()
    }

    fn pending_mapping_count(&self) -> usize {
        self.projects
            .iter()
            .map(UiProject::pending_import_path_count)
            .sum()
    }

    fn sidebar(&mut self, context: &egui::Context) {
        let zh = self.chinese();
        let old_page = self.page;
        egui::SidePanel::left("sidebar")
            .resizable(false)
            .exact_width(if context.screen_rect().width() < 1020.0 {
                182.0
            } else {
                208.0
            })
            .frame(
                egui::Frame::new()
                    .fill(SURFACE)
                    .inner_margin(Margin::symmetric(14, 20)),
            )
            .show(context, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(3.0);
                    line_icon(ui, LineIcon::Brand, 32.0, ACCENT);
                    ui.label(heading(
                        "Codex Migrate",
                        if ui.available_width() < 122.0 {
                            14.0
                        } else {
                            16.0
                        },
                    ));
                });
                if self.busy {
                    ui.disable();
                }
                ui.add_space(28.0);
                nav_group(ui, tr(zh, "对话迁移", "MIGRATION"));
                nav_button(
                    ui,
                    &mut self.page,
                    Page::Import,
                    LineIcon::Import,
                    tr(zh, "导入对话", "Import chats"),
                );
                nav_button(
                    ui,
                    &mut self.page,
                    Page::Export,
                    LineIcon::Export,
                    tr(zh, "导出对话", "Export chats"),
                );
                nav_button(
                    ui,
                    &mut self.page,
                    Page::Html,
                    LineIcon::Html,
                    tr(zh, "导出 HTML", "Export HTML"),
                );
                ui.add_space(20.0);
                nav_group(ui, tr(zh, "维护工具", "TOOLS"));
                nav_button(
                    ui,
                    &mut self.page,
                    Page::Repair,
                    LineIcon::Repair,
                    tr(zh, "路径修复", "Repair paths"),
                );
                nav_button(
                    ui,
                    &mut self.page,
                    Page::Recovery,
                    LineIcon::Recovery,
                    tr(zh, "诊断与回滚", "Diagnostics"),
                );
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(concat!("v", env!("CARGO_PKG_VERSION")))
                                .size(12.0)
                                .color(MUTED),
                        );
                    });
                    ui.add_space(5.0);
                    nav_button(
                        ui,
                        &mut self.page,
                        Page::Settings,
                        LineIcon::Settings,
                        tr(zh, "设置", "Settings"),
                    );
                    ui.add_space(6.0);
                    divider(ui);
                });
            });
        if self.page != old_page && !self.busy {
            self.status.clear();
            self.error = None;
            self.success = None;
            if self.page == Page::Recovery {
                self.refresh_transactions();
            }
        }
    }

    fn status_bar(&mut self, context: &egui::Context) {
        let zh = self.chinese();
        egui::TopBottomPanel::bottom("status")
            .resizable(false)
            .exact_height(42.0)
            .frame(
                egui::Frame::new()
                    .fill(SURFACE)
                    .inner_margin(Margin::symmetric(20, 7)),
            )
            .show(context, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if link_button(ui, Some(LineIcon::Logs), tr(zh, "运行日志", "Activity log"))
                        .clicked()
                    {
                        self.show_logs = true;
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let (color, message) = if let Some(error) = self.error.as_deref() {
                            (DANGER, error)
                        } else if self.status.is_empty() {
                            (MUTED, tr(zh, "就绪", "Ready"))
                        } else {
                            (TEXT, self.success.as_deref().unwrap_or(&self.status))
                        };
                        if self.busy {
                            ui.add(egui::Spinner::new().size(15.0).color(ACCENT));
                        } else if self.error.is_some() {
                            line_icon(ui, LineIcon::Warning, 16.0, DANGER);
                        } else {
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                            ui.painter().circle_filled(rect.center(), 5.5, ACTIVE);
                            ui.painter().circle_filled(rect.center(), 3.2, ACCENT);
                        }
                        truncated(ui, message, 12.5, color);
                    });
                });
            });
    }

    fn log_drawer(&mut self, context: &egui::Context) {
        if !self.show_logs {
            return;
        }
        let zh = self.chinese();
        let response = egui::Modal::new(egui::Id::new("logs"))
            .backdrop_color(Color32::from_black_alpha(75))
            .frame(panel().inner_margin(20.0))
            .show(context, |ui| {
                ui.set_width((context.screen_rect().width() - 96.0).min(820.0));
                ui.horizontal(|ui| {
                    line_icon(ui, LineIcon::Logs, 16.0, MUTED);
                    optical_label(
                        ui,
                        RichText::new(tr(zh, "详细日志", "Detailed logs"))
                            .size(14.0)
                            .strong()
                            .color(TEXT),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_only_button(ui, LineIcon::Close, tr(zh, "关闭", "Close")).clicked()
                        {
                            self.show_logs = false;
                        }
                        if secondary_button(ui, None, tr(zh, "清空", "Clear")).clicked() {
                            self.logs.clear();
                        }
                        if secondary_button(ui, None, tr(zh, "复制日志", "Copy logs")).clicked()
                        {
                            ui.ctx().copy_text(self.logs.join("\n"));
                        }
                        if secondary_button(ui, None, tr(zh, "保存日志", "Save logs")).clicked()
                        {
                            if let Some(path) = rfd::FileDialog::new()
                                .set_file_name("codex-migrate-diagnostics.log")
                                .save_file()
                            {
                                if let Err(error) = std::fs::write(&path, self.logs.join("\n")) {
                                    self.error = Some(format!(
                                        "{}: {error:#}",
                                        tr(zh, "保存日志失败", "Could not save logs")
                                    ));
                                }
                            }
                        }
                    });
                });
                divider(ui);
                egui::ScrollArea::vertical()
                    .max_height(context.screen_rect().height() * 0.54)
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        if self.logs.is_empty() {
                            blank_state(ui, LineIcon::Logs, tr(zh, "暂无日志", "No activity yet"));
                        }
                        for line in &self.logs {
                            ui.add(
                                egui::Label::new(RichText::new(line).monospace().size(13.0))
                                    .wrap()
                                    .selectable(true),
                            );
                        }
                    });
            });
        if response.should_close() {
            self.show_logs = false;
        }
    }

    fn select_step(&mut self, ui: &mut egui::Ui) {
        let zh = self.chinese();
        if parent_mapping(ui, &mut self.parent_source, &mut self.parent_target, zh) {
            self.apply_import_parent_mapping();
        }
        ui.add_space(3.0);
        let hidden = session_list(
            ui,
            &mut self.projects,
            &mut self.import_filter,
            Page::Import,
            zh,
        );
        let pending = self.pending_mapping_count();
        let selected = self.selected_count();
        sticky_action_bar(ui, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary_action(
                    ui,
                    tr(zh, "预览导入", "Preview import"),
                    selected > 0 && pending == 0 && !self.busy,
                )
                .clicked()
                {
                    self.preview();
                }
                if secondary_button(ui, None, tr(zh, "上一步", "Back")).clicked() {
                    self.step = ImportStep::Choose;
                    self.plan = None;
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    selection_summary(ui, &mut self.projects, hidden, zh);
                    if pending > 0 {
                        let hint = if zh {
                            format!("{pending} 个目录待指定")
                        } else {
                            format!("{pending} pending")
                        };
                        truncated(ui, &hint, 12.5, WARNING);
                    }
                });
            });
        });
    }

    fn preview_step(&mut self, ui: &mut egui::Ui) {
        let zh = self.chinese();
        let Some(plan) = self.plan.as_ref() else {
            self.step = ImportStep::Select;
            return;
        };
        let count = |action| plan.threads.iter().filter(|t| t.action == action).count();
        let total = plan.threads.len();
        let new = count(MergeAction::Import);
        let replace = count(MergeAction::ReplaceWithLonger);
        let retained = count(MergeAction::KeepTargetLonger) + count(MergeAction::SkipIdentical);
        metric_strip(
            ui,
            [
                (tr(zh, "对话总数", "Total chats"), total),
                (tr(zh, "新增", "New"), new),
                (tr(zh, "更新内容", "Updated"), replace),
                (tr(zh, "保留本机内容", "Keep local"), retained),
            ],
        );
        if !plan.dependency_thread_ids.is_empty() {
            status_message(
                ui,
                LineIcon::Shield,
                ACCENT,
                tr(
                    zh,
                    "已包含保持分叉历史所需的父对话。",
                    "Required parent chats are included to preserve fork history.",
                ),
            );
        }
        ui.add_space(6.0);
        list_area(ui, "preview_list", |ui| {
            let mut groups = BTreeMap::<&str, Vec<_>>::new();
            for thread in &plan.threads {
                groups.entry(&thread.mapped_cwd).or_default().push(thread);
            }
            for (cwd, threads) in groups {
                panel()
                    .inner_margin(Margin::symmetric(16, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            line_icon(ui, LineIcon::Folder, 18.0, ACCENT);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                badge(
                                    ui,
                                    &format!("{} {}", threads.len(), tr(zh, "条对话", "chats")),
                                    true,
                                );
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    let title = if threads.iter().all(|t| t.history_only) {
                                        tr(zh, "仅恢复历史", "History only")
                                    } else {
                                        cwd
                                    };
                                    ui.add(egui::Label::new(heading(title, 14.0)).truncate())
                                        .on_hover_text(cwd);
                                });
                            });
                        });
                        divider(ui);
                        for thread in threads {
                            ui.horizontal(|ui| {
                                action_badge(ui, &thread.action, zh);
                                if plan.dependency_thread_ids.contains(&thread.thread.id) {
                                    badge(ui, tr(zh, "父对话", "Parent"), false);
                                }
                                let title = if thread.thread.title.is_empty() {
                                    &thread.thread.id
                                } else {
                                    &thread.thread.title
                                };
                                ui.add(
                                    egui::Label::new(RichText::new(title).size(13.5)).truncate(),
                                )
                                .on_hover_ui(|ui| {
                                    ui.set_max_width(420.0);
                                    ui.label(title);
                                    ui.label(RichText::new(&thread.reason).color(MUTED).small());
                                });
                            });
                        }
                    });
                ui.add_space(4.0);
            }
        });
        sticky_action_bar(ui, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary_action(
                    ui,
                    tr(zh, "确认导入", "Confirm import"),
                    !self.busy && total > 0,
                )
                .clicked()
                {
                    self.confirm_import = true;
                }
                if secondary_button(ui, None, tr(zh, "返回修改", "Back")).clicked() {
                    self.step = ImportStep::Select;
                    self.plan = None;
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    status_message(
                        ui,
                        LineIcon::Warning,
                        WARNING,
                        tr(
                            zh,
                            "导入前请关闭 Desktop 和所有 Codex CLI 会话",
                            "Close Desktop and all Codex CLI sessions first.",
                        ),
                    );
                });
            });
        });
    }

    fn export_page(&mut self, ui: &mut egui::Ui) {
        if !self.export_visited && !self.busy {
            self.scan_export();
        }
        let zh = self.chinese();
        title_row(
            ui,
            tr(zh, "导出对话", "Export chats"),
            tr(
                zh,
                "在保存位置创建 Codex_backup 文件夹。导出前请关闭 Desktop 和 Codex CLI。",
                "Creates a Codex_backup folder. Close Desktop and Codex CLI before exporting.",
            ),
            |ui| {
                if icon_text_button(ui, LineIcon::Refresh, tr(zh, "刷新列表", "Refresh"))
                    .on_hover_text(tr(zh, "重新读取并清空选择", "Reload and clear selection"))
                    .clicked()
                {
                    self.scan_export();
                }
            },
        );
        card(ui, |ui| {
            if directory_row(
                ui,
                tr(zh, "对话来源", "Source"),
                &mut self.export_source,
                tr(zh, "选择本机 Codex 目录", "Choose a Codex folder"),
                zh,
            ) {
                self.export_catalog = None;
                self.export_projects.clear();
                self.error = None;
                self.status.clear();
            }
            ui.add_space(3.0);
            directory_row(
                ui,
                tr(zh, "保存位置", "Save to"),
                &mut self.export_parent,
                tr(
                    zh,
                    "选择备份的父目录",
                    "Choose a parent folder for the backup",
                ),
                zh,
            );
        });
        ui.add_space(10.0);
        let Some(catalog) = &self.export_catalog else {
            if self.busy {
                blank_state(
                    ui,
                    LineIcon::Refresh,
                    tr(zh, "正在读取对话…", "Loading chats…"),
                );
            } else {
                blank_state(
                    ui,
                    LineIcon::Folder,
                    tr(
                        zh,
                        "请刷新列表，读取此目录中的对话",
                        "Refresh to load chats from this folder",
                    ),
                );
                ui.vertical_centered(|ui| {
                    if primary_action(
                        ui,
                        tr(zh, "读取对话", "Load chats"),
                        !self.export_source.trim().is_empty(),
                    )
                    .clicked()
                    {
                        self.scan_export();
                    }
                });
            }
            return;
        };
        let hidden = session_list(
            ui,
            &mut self.export_projects,
            &mut self.export_filter,
            Page::Export,
            zh,
        );
        let selected = selected_ids(&self.export_projects);
        let plan = selective_export::plan(catalog, &selected);
        let total = plan.as_ref().map(|p| p.thread_ids.len()).unwrap_or(0);
        let enabled = !selected.is_empty()
            && plan.is_ok()
            && !self.busy
            && !self.export_parent.trim().is_empty();
        let label = if zh {
            format!("导出对话 ({total})")
        } else {
            format!("Export chats ({total})")
        };
        let mut export = false;
        sticky_action_bar(ui, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                export = primary_action(ui, &label, enabled).clicked();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    selection_summary(ui, &mut self.export_projects, hidden, zh);
                    match &plan {
                        Ok(plan) if !plan.dependency_thread_ids.is_empty() => {
                            sessions::ancestor_menu(ui, catalog, &plan.dependency_thread_ids, zh);
                        }
                        Err(error) => {
                            truncated(ui, &display_error(error), 12.5, DANGER);
                        }
                        _ => {}
                    }
                });
            });
        });
        if export {
            self.export();
        }
    }

    fn local_directory(&mut self, ui: &mut egui::Ui) {
        let zh = self.chinese();
        if directory_row(
            ui,
            tr(zh, "本机目录", "Codex home"),
            &mut self.target_folder,
            tr(zh, "默认使用本机 .codex 目录", "Default .codex folder"),
            zh,
        ) {
            self.target_changed();
        }
    }

    // A different local home cannot reuse a previous preview, report or rollback ID.
    fn target_changed(&mut self) {
        self.plan = None;
        if self.step == ImportStep::Preview {
            self.step = ImportStep::Select;
        }
        self.repair_projects.clear();
        self.html_projects.clear();
        self.html_loaded = false;
        self.repair_loaded = false;
        self.diagnostic = None;
        self.selected_transaction = None;
        self.selected_transactions.clear();
        self.transactions.clear();
        self.transactions_loaded = false;
        self.error = None;
        self.status.clear();
        self.success = None;
    }

    fn repair_page(&mut self, ui: &mut egui::Ui) {
        let zh = self.chinese();
        title_row(
            ui,
            tr(zh, "路径修复", "Repair paths"),
            tr(
                zh,
                "项目移动或更换设备后，重新绑定对话使用的本机目录。",
                "Reconnect chats to local folders after moving a project or switching devices.",
            ),
            |ui| {
                if self.repair_loaded
                    && icon_text_button(ui, LineIcon::Refresh, tr(zh, "刷新列表", "Refresh"))
                        .clicked()
                {
                    self.scan_repair();
                }
            },
        );
        card(ui, |ui| self.local_directory(ui));
        ui.add_space(10.0);
        if !self.repair_loaded {
            blank_state(
                ui,
                LineIcon::Repair,
                tr(
                    zh,
                    "读取本机项目，查找已失效的目录",
                    "Check local projects for missing folders",
                ),
            );
            ui.vertical_centered(|ui| {
                if primary_action(ui, tr(zh, "读取项目", "Load projects"), !self.busy).clicked()
                {
                    self.scan_repair();
                }
            });
            return;
        }
        if parent_mapping(
            ui,
            &mut self.repair_parent_source,
            &mut self.repair_parent_target,
            zh,
        ) {
            self.apply_parent_mapping();
        }
        ui.horizontal(|ui| {
            bool_control(
                ui,
                &mut self.show_all_repair_projects,
                tr(zh, "显示全部项目", "Show all projects"),
            );
            if !self.show_all_repair_projects {
                truncated(
                    ui,
                    tr(
                        zh,
                        "当前仅显示原目录不存在的项目",
                        "Only projects with missing folders are shown",
                    ),
                    12.0,
                    MUTED,
                );
            }
        });
        ui.add_space(4.0);
        let mut hidden = 0;
        list_area(ui, "repair_list", |ui| {
            let mut visible = 0;
            for project in &mut self.repair_projects {
                if self.show_all_repair_projects || project_has_path_problem(project) {
                    visible += 1;
                    repair_project_row(ui, project, zh);
                    ui.add_space(4.0);
                } else {
                    hidden += project.selected_count();
                }
            }
            if visible == 0 {
                blank_state(
                    ui,
                    LineIcon::Check,
                    tr(
                        zh,
                        "未发现失效的项目目录",
                        "No missing project folders found",
                    ),
                );
            }
        });
        let selected: usize = self
            .repair_projects
            .iter()
            .map(UiProject::selected_count)
            .sum();
        let pending = self
            .repair_projects
            .iter()
            .filter(|project| !project.is_ready())
            .count();
        sticky_action_bar(ui, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary_action(
                    ui,
                    tr(zh, "应用路径修复", "Apply repairs"),
                    selected > 0 && pending == 0 && !self.busy,
                )
                .clicked()
                {
                    self.confirm_rebind = true;
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    selection_summary(ui, &mut self.repair_projects, hidden, zh);
                    if pending > 0 {
                        let hint = if zh {
                            format!("{pending} 个目录待指定")
                        } else {
                            format!("{pending} pending")
                        };
                        truncated(ui, &hint, 12.5, WARNING);
                    }
                });
            });
        });
    }

    fn html_page(&mut self, ui: &mut egui::Ui) {
        let zh = self.chinese();
        let subtitle = tr(
            zh,
            "生成可离线阅读的网页。默认保存到各项目的 Codex_sessions 文件夹。",
            "Save readable pages to each project's Codex_sessions folder or a custom location.",
        );
        title_row(ui, tr(zh, "导出 HTML", "Export HTML"), subtitle, |ui| {
            if self.html_loaded
                && icon_text_button(ui, LineIcon::Refresh, tr(zh, "刷新列表", "Refresh")).clicked()
            {
                self.scan_html();
            }
        });
        card(ui, |ui| {
            self.local_directory(ui);
            ui.add_space(3.0);
            directory_row(
                ui,
                tr(zh, "保存位置", "Save to"),
                &mut self.html_export_folder,
                tr(
                    zh,
                    "默认使用各项目的 Codex_sessions 目录",
                    "Use each project's Codex_sessions folder",
                ),
                zh,
            );
            if !self.html_export_folder.is_empty()
                && link_button(ui, None, tr(zh, "恢复默认位置", "Reset output folder")).clicked()
            {
                self.html_export_folder.clear();
            }
        });
        ui.add_space(10.0);
        if !self.html_loaded {
            blank_state(
                ui,
                LineIcon::Html,
                tr(
                    zh,
                    "读取本机对话后，选择要保存为网页的内容",
                    "Load your chats and choose which to save as HTML",
                ),
            );
            ui.vertical_centered(|ui| {
                if primary_action(ui, tr(zh, "读取对话", "Load chats"), !self.busy).clicked() {
                    self.scan_html();
                }
            });
            return;
        }
        let hidden = session_list(
            ui,
            &mut self.html_projects,
            &mut self.html_filter,
            Page::Html,
            zh,
        );
        sticky_action_bar(ui, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let selected: usize = self
                    .html_projects
                    .iter()
                    .map(UiProject::selected_count)
                    .sum();
                if primary_action(
                    ui,
                    tr(zh, "导出 HTML", "Export HTML"),
                    selected > 0 && !self.busy,
                )
                .clicked()
                {
                    self.export_selected_html();
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    selection_summary(ui, &mut self.html_projects, hidden, zh);
                });
            });
        });
    }

    fn settings_page(&mut self, ui: &mut egui::Ui) {
        let zh = self.chinese();
        page_title(
            ui,
            tr(zh, "设置", "Settings"),
            tr(
                zh,
                "管理界面语言，查看程序版本和许可信息。",
                "Choose the display language and review version and license information.",
            ),
        );
        card(ui, |ui| {
            ui.label(heading(tr(zh, "界面语言", "Interface language"), 16.0));
            ui.add_space(6.0);
            let previous = self.settings.language;
            ui.horizontal(|ui| {
                for (language, label) in [
                    (
                        LanguagePreference::System,
                        tr(zh, "跟随系统", "System default"),
                    ),
                    (LanguagePreference::Chinese, "简体中文"),
                    (LanguagePreference::English, "English"),
                ] {
                    let active = self.settings.language == language;
                    let (rect, r) = ui.allocate_exact_size(Vec2::new(150.0, 38.0), Sense::click());
                    ui.painter().rect(
                        rect,
                        8.0,
                        if active || r.hovered() { TINT } else { SURFACE },
                        Stroke::new(1.0_f32, if active { ACCENT } else { BORDER }),
                        StrokeKind::Inside,
                    );
                    ui.painter().text(
                        rect.center() + Vec2::new(0.0, OPTICAL_TEXT_OFFSET_Y),
                        Align2::CENTER_CENTER,
                        label,
                        if active {
                            bold(13.5)
                        } else {
                            FontId::proportional(13.5)
                        },
                        if active { ACCENT_DARK } else { TEXT },
                    );
                    focus_ring(ui, &r);
                    if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.settings.language = language;
                    }
                }
            });
            if previous != self.settings.language {
                if let Err(error) = self.settings.save() {
                    self.settings.language = previous;
                    self.fail(display_error(error));
                } else {
                    self.error = None;
                    self.status = tr(
                        self.chinese(),
                        "已保存语言偏好",
                        "Language preference saved",
                    )
                    .into();
                }
            }
        });
        ui.add_space(10.0);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                line_icon(ui, LineIcon::Brand, 34.0, ACCENT);
                ui.label(heading("Codex Migrate", 17.0));
                badge(ui, concat!("v", env!("CARGO_PKG_VERSION")), true);
                #[cfg(feature = "standalone")]
                badge(ui, tr(zh, "Windows 独立版", "Windows standalone"), false);
            });
            ui.add_space(8.0);
            ui.label(tr(
                zh,
                "迁移本地 Codex 对话，导入时需安装兼容的 Desktop 或 Codex CLI。",
                "Install a compatible Desktop or Codex CLI runtime to import local Codex chats.",
            ));
            #[cfg(feature = "standalone")]
            ui.label(
                RichText::new(tr(
                    zh,
                    "Windows x64 单文件版，无需额外安装 VC++ 运行库。",
                    "Single Windows x64 executable. No additional VC++ runtime required.",
                ))
                .color(MUTED)
                .size(13.0),
            );
            ui.add_space(6.0);
            divider(ui);
            ui.horizontal(|ui| {
                ui.label(tr(zh, "项目主页", "Project"));
                ui.hyperlink_to(
                    "QShuiOwO/codex-migrate-current",
                    "https://github.com/QShuiOwO/codex-migrate-current",
                );
            });
            ui.horizontal(|ui| {
                ui.label(tr(zh, "上游项目", "Upstream"));
                ui.hyperlink_to(
                    "ChenglongLi777/codex-migrate (MIT)",
                    "https://github.com/ChenglongLi777/codex-migrate",
                );
            });
            ui.collapsing(tr(zh, "项目许可证", "Project license"), |ui| {
                ui.label(include_str!("../../LICENSE"));
            });
            #[cfg(feature = "standalone")]
            if secondary_button(
                ui,
                Some(LineIcon::Export),
                tr(zh, "保存完整许可说明", "Save license notices"),
            )
            .clicked()
            {
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name("Codex-Migrate-Licenses.txt")
                    .save_file()
                {
                    match std::fs::write(&path, STANDALONE_NOTICES) {
                        Ok(()) => {
                            self.status =
                                format!("{} {}", tr(zh, "已保存到", "Saved to"), path.display())
                        }
                        Err(error) => self.fail(display_error(error)),
                    }
                }
            }
        });
    }

    fn recovery_page(&mut self, ui: &mut egui::Ui) {
        let zh = self.chinese();
        page_title(
            ui,
            tr(zh, "诊断与回滚", "Diagnostics and rollback"),
            tr(
                zh,
                "检查本机对话索引，或从备份恢复到导入前的状态。",
                "Check local chat indexes or restore a pre-import snapshot.",
            ),
        );
        card(ui, |ui| {
            self.local_directory(ui);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if icon_text_button(ui, LineIcon::Recovery, tr(zh, "快速诊断", "Quick check"))
                    .clicked()
                {
                    self.diagnose(false);
                }
                if primary_action(ui, tr(zh, "完整验证", "Full verification"), !self.busy).clicked()
                {
                    self.diagnose(true);
                }
            });
        });
        if let Some(report) = &self.diagnostic {
            ui.add_space(10.0);
            metric_strip(
                ui,
                [
                    (tr(zh, "活动对话", "Active"), report.active_rollouts),
                    (tr(zh, "已归档", "Archived"), report.archived_rollouts),
                    (tr(zh, "数据库记录", "Database"), report.database_threads),
                    (tr(zh, "问题", "Issues"), report.issues.len()),
                ],
            );
            if !report.issues.is_empty() {
                ui.collapsing(
                    RichText::new(tr(zh, "查看诊断问题", "Review issues")).color(WARNING),
                    |ui| {
                        for issue in &report.issues {
                            status_message(ui, LineIcon::Warning, WARNING, issue);
                        }
                    },
                );
            }
        }
        ui.add_space(10.0);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(heading(tr(zh, "回滚备份", "Rollback backups"), 16.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if link_button(ui, Some(LineIcon::Refresh), tr(zh, "刷新备份", "Refresh"))
                        .clicked()
                    {
                        self.refresh_transactions();
                    }
                });
            });
            divider(ui);
            if self.transactions.is_empty() {
                ui.add_space(12.0);
                let hint = if self.transactions_loaded {
                    tr(zh, "暂无回滚备份", "No rollback backups found")
                } else {
                    tr(
                        zh,
                        "点击刷新，查看此目录中的备份",
                        "Refresh to check for backups in this folder",
                    )
                };
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(hint).color(MUTED));
                });
                ui.add_space(12.0);
                return;
            }
            for transaction in &self.transactions {
                ui.horizontal(|ui| {
                    let mut checked = self.selected_transactions.contains(&transaction.id);
                    if bool_control(ui, &mut checked, "")
                        .on_hover_text(tr(zh, "选择要删除的备份", "Select for deletion"))
                        .changed()
                    {
                        if checked {
                            self.selected_transactions.insert(transaction.id.clone());
                        } else {
                            self.selected_transactions.remove(&transaction.id);
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if secondary_button(ui, None, tr(zh, "回滚", "Rollback")).clicked() {
                            self.selected_transaction = Some(transaction.id.clone());
                            self.confirm_rollback = true;
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            let when =
                                chrono::DateTime::parse_from_rfc3339(&transaction.created_at)
                                    .map(|t| {
                                        t.with_timezone(&chrono::Local)
                                            .format("%Y-%m-%d %H:%M:%S")
                                            .to_string()
                                    })
                                    .unwrap_or_else(|_| transaction.created_at.clone());
                            ui.label(RichText::new(when).size(13.0))
                                .on_hover_text(&transaction.id);
                            if !transaction.completed {
                                badge(ui, tr(zh, "未完成", "Incomplete"), false);
                            }
                            truncated(ui, &transaction.source_codex_home, 13.0, MUTED);
                        });
                    });
                });
            }
            divider(ui);
            ui.horizontal(|ui| {
                let state =
                    transaction_selection_state(&self.transactions, &self.selected_transactions);
                if selection_control(ui, state, tr(zh, "全选", "Select all")).clicked() {
                    if state == CheckState::All {
                        self.selected_transactions.clear();
                    } else {
                        self.selected_transactions =
                            self.transactions.iter().map(|t| t.id.clone()).collect();
                    }
                }
                let count = self.selected_transactions.len();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let title = if zh {
                        format!("删除所选备份 ({count})")
                    } else {
                        format!("Delete backups ({count})")
                    };
                    if ui
                        .add_enabled(
                            count > 0 && !self.busy,
                            egui::Button::new(RichText::new(title).color(DANGER))
                                .min_size(Vec2::new(136.0, 34.0)),
                        )
                        .clicked()
                    {
                        self.confirm_delete_transactions = true;
                    }
                });
            });
        });
    }

    fn confirmation_windows(&mut self, context: &egui::Context) {
        let zh = self.chinese();
        let mut import_confirmed = false;
        if self.confirm_import {
            confirmation(
                context,
                ConfirmationSpec {
                    title: tr(zh, "确认导入", "Confirm import"),
                    message: tr(
                        zh,
                        "即将把所选会话写入本机 Codex。开始前请关闭 Codex 应用和所有 Codex CLI 会话。",
                        "Selected sessions will be written to local Codex. Quit Codex and all CLI sessions first.",
                    ),
                    details: &[
                        tr(zh, "先创建 SQLite 回滚快照", "Create a SQLite rollback snapshot"),
                        tr(zh, "复制并注册所选会话", "Copy and register selected sessions"),
                        tr(zh, "任何步骤失败都会自动恢复", "Automatically restore on failure"),
                    ],
                    action: tr(zh, "确认导入", "Confirm import"),
                    destructive: false,
                    chinese: zh,
                },
                &mut self.confirm_import,
                || import_confirmed = true,
            );
        }
        if import_confirmed {
            self.import();
        }

        let mut rollback_confirmed = false;
        if self.confirm_rollback {
            let id = self.selected_transaction.as_deref().unwrap_or_default();
            let message = if zh {
                format!("即将恢复到导入前的状态。请核对备份编号 {id}")
            } else {
                format!("Restore the state before this import? Check the backup ID {id}")
            };
            confirmation(
                context,
                ConfirmationSpec {
                    title: tr(zh, "确认回滚", "Confirm rollback"),
                    message: &message,
                    details: &[
                        tr(
                            zh,
                            "恢复导入前的数据库快照",
                            "Restore the database snapshot",
                        ),
                        tr(
                            zh,
                            "删除本次新增的会话文件",
                            "Remove newly added session files",
                        ),
                    ],
                    action: tr(zh, "确认回滚", "Confirm rollback"),
                    destructive: true,
                    chinese: zh,
                },
                &mut self.confirm_rollback,
                || rollback_confirmed = true,
            );
        }
        if rollback_confirmed {
            self.rollback();
        }

        let mut delete_confirmed = false;
        if self.confirm_delete_transactions {
            let count = self.selected_transactions.len();
            let message = format!(
                "{} {} {}{}",
                tr(zh, "即将永久删除所选的", "Permanently delete the selected"),
                count,
                tr(zh, "个回滚备份", "rollback backups"),
                tr(
                    zh,
                    "。删除后无法再使用这些快照回滚。",
                    ". They cannot be used again."
                )
            );
            let detail = tr(
                zh,
                "只删除 migration_transactions 中的备份，不修改当前会话",
                "Only backup data is removed; current sessions are unchanged",
            );
            confirmation(
                context,
                ConfirmationSpec {
                    title: tr(zh, "确认删除回滚数据", "Delete rollback data"),
                    message: &message,
                    details: &[detail],
                    action: tr(zh, "永久删除", "Delete permanently"),
                    destructive: true,
                    chinese: zh,
                },
                &mut self.confirm_delete_transactions,
                || delete_confirmed = true,
            );
        }
        if delete_confirmed {
            self.delete_selected_transactions();
        }

        let mut rebind_confirmed = false;
        if self.confirm_rebind {
            confirmation(
                context,
                ConfirmationSpec {
                    title: tr(zh, "确认修复路径", "Confirm path repair"),
                    message: tr(
                        zh,
                        "将修改所选会话的项目路径、会话索引和 SQLite 元数据。请先完全关闭 Codex。",
                        "Selected session paths, session index entries, and SQLite metadata will be updated. Quit Codex first.",
                    ),
                    details: &[
                        tr(zh, "创建可回滚备份", "Create a rollback backup"),
                        tr(zh, "只修改结构化路径，不修改对话正文", "Change structured paths only"),
                    ],
                    action: tr(zh, "应用修复", "Apply repair"),
                    destructive: false,
                    chinese: zh,
                },
                &mut self.confirm_rebind,
                || rebind_confirmed = true,
            );
        }
        if rebind_confirmed {
            self.rebind();
        }

        if let Some(summary) = self.import_completion.as_ref() {
            let mut close = false;
            import_success_modal(context, summary, &mut close, zh, self.import_target);
            if close {
                self.import_completion = None;
            }
        }
        if let Some(notice) = self.completion_notice.as_ref() {
            let mut close = false;
            completion_notice_modal(context, notice, &mut close, zh);
            if close {
                self.completion_notice = None;
            }
        }
    }

    fn current_page(&mut self, ui: &mut egui::Ui) {
        match self.page {
            Page::Import => self.import_page(ui),
            Page::Export => self.export_page(ui),
            Page::Repair => self.repair_page(ui),
            Page::Html => self.html_page(ui),
            Page::Recovery => self.recovery_page(ui),
            Page::Settings => self.settings_page(ui),
        }
    }
}

impl eframe::App for MigrationApp {
    fn update(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        self.draw(context);
    }
}

impl MigrationApp {
    fn draw(&mut self, context: &egui::Context) {
        self.poll_tasks(context);
        self.sidebar(context);
        self.status_bar(context);
        let screen = context.screen_rect();
        let margin = if screen.width() < 1020.0 { 18 } else { 32 };
        let top = if screen.height() < 700.0 { 14 } else { 26 };
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BACKGROUND)
                    .inner_margin(Margin::symmetric(margin, top)),
            )
            .show(context, |ui| {
                let width = ui.available_width().min(1040.0);
                let rect = Rect::from_center_size(
                    ui.max_rect().center(),
                    Vec2::new(width, ui.available_height()),
                );
                let fixed = (self.page == Page::Import && self.step != ImportStep::Choose)
                    || matches!(self.page, Page::Export | Page::Html | Page::Repair);
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                    if self.busy {
                        ui.disable();
                    }
                    if fixed {
                        self.current_page(ui);
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt(("page", self.page as u8))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.set_width(width);
                                self.current_page(ui);
                            });
                    }
                });
            });
        self.log_drawer(context);
        self.confirmation_windows(context);
    }
}

fn unselected_projects(catalog: &SourceCatalog) -> Vec<UiProject> {
    let mut projects = catalog
        .projects
        .iter()
        .map(project_to_ui)
        .collect::<Vec<_>>();
    set_projects_selected(&mut projects, false);
    projects
}

fn project_to_ui(project: &SourceProject) -> UiProject {
    UiProject {
        extra_roots: extra_root_mappings(project),
        original_cwd: project.original_cwd.clone(),
        target_path: project.suggested_target.clone().unwrap_or_default(),
        history_only: false,
        expanded: true,
        sessions: project
            .sessions
            .iter()
            .cloned()
            .map(|source| UiSession {
                source,
                selected: true,
            })
            .collect(),
    }
}

fn extra_root_mappings(project: &SourceProject) -> BTreeMap<String, String> {
    let mut paths = BTreeSet::new();
    for session in &project.sessions {
        if let Some(roots) = session
            .thread
            .extra
            .get("_migrate_workspace_paths")
            .and_then(|p| p.as_array())
        {
            paths.extend(
                roots
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(normalize),
            );
        }
    }
    let cwd = normalize(&project.original_cwd);
    paths
        .iter()
        .filter(|path| {
            !codex_migrate::path_mapper::source_prefix_matches(path, &cwd)
                && !paths.iter().any(|parent| {
                    parent.len() < path.len()
                        && codex_migrate::path_mapper::source_prefix_matches(path, parent)
                })
        })
        .map(|path| {
            (
                path.clone(),
                if codex_migrate::path_mapper::validate_directory_destination(Path::new(path))
                    .is_ok()
                {
                    path.clone()
                } else {
                    String::new()
                },
            )
        })
        .collect()
}

fn selected_ids(projects: &[UiProject]) -> BTreeSet<String> {
    projects
        .iter()
        .flat_map(|project| project.sessions.iter())
        .filter(|session| session.selected)
        .map(|session| session.source.thread.id.clone())
        .collect()
}

fn projects_selection_state(projects: &[UiProject]) -> CheckState {
    let selected = projects
        .iter()
        .map(UiProject::selected_count)
        .sum::<usize>();
    let total = projects
        .iter()
        .map(|project| project.sessions.len())
        .sum::<usize>();
    match selected {
        0 => CheckState::None,
        value if value == total && total > 0 => CheckState::All,
        _ => CheckState::Partial,
    }
}

fn set_projects_selected(projects: &mut [UiProject], selected: bool) {
    for project in projects {
        project.set_selected(selected);
    }
}

fn transaction_selection_state(
    transactions: &[TransactionSummary],
    selected: &BTreeSet<String>,
) -> CheckState {
    let count = transactions
        .iter()
        .filter(|transaction| selected.contains(&transaction.id))
        .count();
    match count {
        0 => CheckState::None,
        value if value == transactions.len() && !transactions.is_empty() => CheckState::All,
        _ => CheckState::Partial,
    }
}

fn options_from_projects(projects: &[UiProject]) -> ImportOptions {
    let mut mappings = BTreeMap::new();
    let mut history_only_projects = BTreeSet::new();
    for project in projects {
        if project.history_only {
            history_only_projects.insert(normalize(&project.original_cwd));
            continue;
        }
        if project.selected_count() > 0 && !project.target_path.is_empty() {
            mappings.insert(
                normalize(&project.original_cwd),
                project.target_path.clone(),
            );
            mappings.extend(
                project
                    .extra_roots
                    .iter()
                    .filter(|(_, target)| !target.is_empty())
                    .map(|(old, target)| (old.clone(), target.clone())),
            );
        }
    }
    ImportOptions {
        target: ImportTarget::Desktop,
        selected_thread_ids: selected_ids(projects),
        mappings,
        history_only_projects,
    }
}

fn common_parent<'a>(paths: impl Iterator<Item = &'a str>) -> Option<String> {
    let paths = paths.map(normalize).collect::<Vec<_>>();
    let first = paths.first()?;
    let mut parts = first.split('/').collect::<Vec<_>>();
    for path in &paths[1..] {
        let other = path.split('/').collect::<Vec<_>>();
        let shared = parts
            .iter()
            .zip(other.iter())
            .take_while(|(left, right)| left == right)
            .count();
        parts.truncate(shared);
    }
    let joined = parts.join("/");
    Some(if first.starts_with('/') {
        format!("/{joined}").replace("//", "/")
    } else {
        joined
    })
}

fn apply_parent_mapping_to(projects: &mut [UiProject], source: &str, target: &str) {
    let source = normalize(source);
    let target = normalize(target);
    if source.is_empty() || target.is_empty() {
        return;
    }
    let mappings = [(source, target)].into_iter().collect::<BTreeMap<_, _>>();
    let platform = codex_migrate::discovery::current_platform();
    for project in projects {
        if let Some(mapped) = map_explicit(&project.original_cwd, &mappings, &platform) {
            project.target_path = if mapped.is_dir() {
                mapped.to_string_lossy().into_owned()
            } else {
                String::new()
            };
            project.history_only = false;
        }
    }
}

fn project_has_path_problem(project: &UiProject) -> bool {
    !Path::new(&project.original_cwd).is_dir()
}

fn repair_project_row(ui: &mut egui::Ui, project: &mut UiProject, zh: bool) {
    panel()
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                if selection_control(ui, project.state(), "").clicked() {
                    project.set_selected(project.state() != CheckState::All);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_text_button(ui, LineIcon::Folder, tr(zh, "选择目录", "Choose folder"))
                        .clicked()
                    {
                        pick_folder(&mut project.target_path);
                    }
                    ui.vertical(|ui| {
                        ui.add(egui::Label::new(heading(&project.original_cwd, 14.0)).truncate())
                            .on_hover_text(&project.original_cwd);
                        if project.target_path.is_empty() {
                            ui.label(
                                RichText::new(tr(
                                    zh,
                                    "请选择本机项目目录",
                                    "Choose a local project folder",
                                ))
                                .size(12.5)
                                .color(WARNING),
                            );
                        } else {
                            truncated(
                                ui,
                                &project.target_path,
                                12.5,
                                if project.is_ready() {
                                    ACCENT_DARK
                                } else {
                                    WARNING
                                },
                            );
                        }
                    });
                });
            });
        });
}

fn tr<'a>(chinese: bool, chinese_text: &'a str, english_text: &'a str) -> &'a str {
    if chinese {
        chinese_text
    } else {
        english_text
    }
}

fn nav_group(ui: &mut egui::Ui, label: &str) {
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        ui.label(RichText::new(label).size(12.0).color(MUTED));
    });
    ui.add_space(1.0);
}

fn nav_button(ui: &mut egui::Ui, page: &mut Page, value: Page, icon: LineIcon, label: &str) {
    let selected = *page == value;
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 42.0), Sense::click());
    let color = if selected { ACCENT_DARK } else { TEXT };
    if selected || response.hovered() {
        ui.painter()
            .rect_filled(rect, 9.0, if selected { ACTIVE } else { BACKGROUND });
    }
    focus_ring(ui, &response);
    paint_line_icon(
        ui.painter(),
        Rect::from_center_size(rect.left_center() + Vec2::new(24.0, 0.0), Vec2::splat(19.0)),
        icon,
        if selected { ACCENT } else { MUTED },
    );
    ui.painter().text(
        rect.left_center() + Vec2::new(47.0, OPTICAL_TEXT_OFFSET_Y),
        Align2::LEFT_CENTER,
        label,
        if selected {
            bold(14.0)
        } else {
            FontId::proportional(14.0)
        },
        color,
    );
    if response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        *page = value;
    }
}

fn page_title(ui: &mut egui::Ui, title: &str, subtitle: &str) {
    title_row(ui, title, subtitle, |_| {});
}

fn parent_mapping(ui: &mut egui::Ui, source: &mut String, target: &mut String, zh: bool) -> bool {
    let mut apply = false;
    ui.collapsing(tr(zh, "批量映射父目录", "Map parent folders"), |ui| {
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 200.0) * 0.5;
            text_field(
                ui,
                source,
                tr(zh, "旧父目录", "Previous parent"),
                LineIcon::Folder,
                width,
            );
            line_icon(ui, LineIcon::Arrow, 17.0, MUTED);
            text_field(
                ui,
                target,
                tr(zh, "新父目录", "Local parent"),
                LineIcon::Folder,
                width,
            );
            if icon_only_button(
                ui,
                LineIcon::Folder,
                tr(zh, "选择新父目录", "Choose local parent"),
            )
            .clicked()
            {
                pick_folder(target);
            }
            apply = secondary_button(ui, None, tr(zh, "自动匹配", "Auto match")).clicked();
        });
    });
    apply
}

fn card(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    panel().inner_margin(18.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        content(ui);
    });
}

fn badge(ui: &mut egui::Ui, text: &str, active: bool) {
    egui::Frame::new()
        .fill(if active { ACTIVE } else { SUBTLE })
        .corner_radius(20.0)
        .inner_margin(Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .size(12.0)
                    .color(if active { ACCENT } else { MUTED }),
            );
        });
}

fn selection_control(ui: &mut egui::Ui, state: CheckState, label: &str) -> egui::Response {
    let response = egui::Frame::new()
        .inner_margin(Margin::symmetric(2, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                check_icon(ui, state);
                if !label.is_empty() {
                    ui.add_space(4.0);
                    optical_label(ui, RichText::new(label).size(13.0).color(TEXT));
                }
            });
        })
        .response
        .interact(Sense::click());
    focus_ring(ui, &response);
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

fn bool_control(ui: &mut egui::Ui, value: &mut bool, label: &str) -> egui::Response {
    let state = if *value {
        CheckState::All
    } else {
        CheckState::None
    };
    let mut response = selection_control(ui, state, label);
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response
}

fn optical_label(ui: &mut egui::Ui, text: RichText) -> egui::Response {
    let galley = WidgetText::from(text).into_galley(
        ui,
        Some(TextWrapMode::Extend),
        f32::INFINITY,
        TextStyle::Body,
    );
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(
        rect.min + Vec2::new(0.0, OPTICAL_TEXT_OFFSET_Y),
        galley,
        TEXT,
    );
    response
}

fn check_icon(ui: &mut egui::Ui, state: CheckState) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
    paint_check(ui.painter(), rect.center(), state);
}

fn paint_check(painter: &egui::Painter, center: Pos2, state: CheckState) {
    let box_rect = Rect::from_center_size(center, Vec2::splat(15.0));
    let active = state != CheckState::None;
    painter.rect_filled(
        box_rect,
        3.5,
        if active { ACCENT } else { Color32::TRANSPARENT },
    );
    painter.rect_stroke(
        box_rect,
        3.5,
        Stroke::new(
            1.4_f32,
            if active {
                ACCENT
            } else {
                Color32::from_rgb(151, 168, 179)
            },
        ),
        StrokeKind::Inside,
    );
    match state {
        CheckState::None => {}
        CheckState::Partial => {
            painter.line_segment(
                [
                    Pos2::new(box_rect.left() + 3.5, box_rect.center().y),
                    Pos2::new(box_rect.right() - 3.5, box_rect.center().y),
                ],
                Stroke::new(1.7_f32, Color32::WHITE),
            );
        }
        CheckState::All => {
            paint_line_icon(
                painter,
                box_rect.shrink(3.0),
                LineIcon::Check,
                Color32::WHITE,
            );
        }
    }
}

fn line_icon(ui: &mut egui::Ui, icon: LineIcon, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_line_icon(ui.painter(), rect, icon, color);
}

fn icon_only_button(ui: &mut egui::Ui, icon: LineIcon, hover_text: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    focus_ring(ui, &response);
    if response.hovered() {
        ui.painter().rect_filled(rect, 6.0, TINT);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    paint_line_icon(ui.painter(), rect.shrink(6.0), icon, MUTED);
    response.on_hover_text(hover_text)
}

fn icon_text_button(ui: &mut egui::Ui, icon: LineIcon, label: &str) -> egui::Response {
    secondary_button(ui, Some(icon), label)
}

fn secondary_button(ui: &mut egui::Ui, icon: Option<LineIcon>, label: &str) -> egui::Response {
    let font = FontId::proportional(13.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), TEXT);
    let icon_space = if icon.is_some() { 22.0 } else { 0.0 };
    let width = galley.size().x + icon_space + 24.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width.max(72.0), 34.0), Sense::click());
    let fill = if response.hovered() || response.has_focus() {
        TINT
    } else {
        SURFACE
    };
    ui.painter().rect(
        rect,
        7.0,
        fill,
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
    let mut text_x = rect.center().x - galley.size().x / 2.0;
    if let Some(icon) = icon {
        let icon_rect = Rect::from_center_size(
            Pos2::new(
                rect.center().x - (galley.size().x + icon_space) / 2.0 + 8.0,
                rect.center().y,
            ),
            Vec2::splat(16.0),
        );
        paint_line_icon(ui.painter(), icon_rect, icon, MUTED);
        text_x += icon_space / 2.0;
    }
    ui.painter().galley(
        Pos2::new(
            text_x,
            rect.center().y - galley.size().y / 2.0 + OPTICAL_TEXT_OFFSET_Y,
        ),
        galley,
        TEXT,
    );
    focus_ring(ui, &response);
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

fn status_message(ui: &mut egui::Ui, icon: LineIcon, color: Color32, text: &str) {
    ui.horizontal(|ui| {
        line_icon(ui, icon, 15.0, color);
        ui.add(egui::Label::new(RichText::new(text).size(13.0).color(color)).wrap());
    });
}

fn paint_line_icon(painter: &egui::Painter, rect: Rect, icon: LineIcon, color: Color32) {
    let stroke = Stroke::new(1.5_f32, color);
    let x = |value: f32| rect.left() + rect.width() * value;
    let y = |value: f32| rect.top() + rect.height() * value;
    let point = |x_value: f32, y_value: f32| Pos2::new(x(x_value), y(y_value));
    match icon {
        LineIcon::Brand => {
            painter.rect_filled(rect, 10.0, ACCENT);
            let s = Stroke::new(2.1_f32, Color32::WHITE);
            for (h, start, end, dy) in [(0.37, 0.23, 0.77, -0.14), (0.63, 0.77, 0.23, 0.14)] {
                painter.line_segment([point(start, h), point(end, h)], s);
                painter.line_segment([point(end, h), point(end + dy, h + dy)], s);
            }
        }
        LineIcon::Import | LineIcon::Export => {
            let (a, b, dy) = if matches!(icon, LineIcon::Import) {
                (0.09, 0.62, -0.21)
            } else {
                (0.62, 0.09, 0.21)
            };
            painter.line_segment([point(0.5, a), point(0.5, b)], stroke);
            painter.add(egui::Shape::line(
                vec![point(0.28, b + dy), point(0.5, b), point(0.72, b + dy)],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![
                    point(0.12, 0.57),
                    point(0.12, 0.87),
                    point(0.88, 0.87),
                    point(0.88, 0.57),
                ],
                stroke,
            ));
        }
        LineIcon::Desktop => {
            painter.rect_stroke(
                Rect::from_min_max(point(0.06, 0.12), point(0.94, 0.72)),
                2.0,
                stroke,
                StrokeKind::Inside,
            );
            painter.line_segment([point(0.5, 0.72), point(0.5, 0.89)], stroke);
            painter.line_segment([point(0.28, 0.89), point(0.72, 0.89)], stroke);
        }
        LineIcon::Terminal => {
            painter.rect_stroke(
                Rect::from_min_max(point(0.06, 0.12), point(0.94, 0.88)),
                3.0,
                stroke,
                StrokeKind::Inside,
            );
            painter.add(egui::Shape::line(
                vec![point(0.25, 0.34), point(0.4, 0.49), point(0.25, 0.64)],
                stroke,
            ));
            painter.line_segment([point(0.5, 0.65), point(0.73, 0.65)], stroke);
        }
        LineIcon::Search => {
            painter.circle_stroke(point(0.42, 0.42), rect.width() * 0.3, stroke);
            painter.line_segment([point(0.66, 0.66), point(0.88, 0.88)], stroke);
        }
        LineIcon::Close => {
            painter.line_segment([point(0.2, 0.2), point(0.8, 0.8)], stroke);
            painter.line_segment([point(0.8, 0.2), point(0.2, 0.8)], stroke);
        }
        LineIcon::Arrow => {
            painter.line_segment([point(0.09, 0.5), point(0.9, 0.5)], stroke);
            painter.add(egui::Shape::line(
                vec![point(0.56, 0.16), point(0.9, 0.5), point(0.56, 0.84)],
                stroke,
            ));
        }
        LineIcon::Refresh => {
            let arc = (0..=26)
                .map(|i| {
                    rect.center() + Vec2::angled(-0.46 + i as f32 * 0.202) * rect.width() * 0.36
                })
                .collect();
            painter.add(egui::Shape::line(arc, stroke));
            painter.add(egui::Shape::line(
                vec![point(0.62, 0.33), point(0.84, 0.33), point(0.84, 0.1)],
                stroke,
            ));
        }
        LineIcon::Shield => {
            painter.add(egui::Shape::line(
                vec![
                    point(0.5, 0.06),
                    point(0.86, 0.2),
                    point(0.84, 0.56),
                    point(0.76, 0.74),
                    point(0.5, 0.93),
                    point(0.24, 0.74),
                    point(0.16, 0.56),
                    point(0.14, 0.2),
                    point(0.5, 0.06),
                ],
                stroke,
            ));
            paint_line_icon(
                painter,
                rect.shrink(rect.width() * 0.26),
                LineIcon::Check,
                color,
            );
        }
        LineIcon::Edit => {
            painter.add(egui::Shape::closed_line(
                vec![
                    point(0.12, 0.88),
                    point(0.16, 0.65),
                    point(0.72, 0.09),
                    point(0.91, 0.28),
                    point(0.35, 0.84),
                ],
                stroke,
            ));
            painter.line_segment([point(0.56, 0.25), point(0.75, 0.44)], stroke);
        }
        LineIcon::Recovery => {
            painter.circle_stroke(
                rect.center(),
                rect.width().min(rect.height()) * 0.36,
                stroke,
            );
            paint_line_icon(
                painter,
                Rect::from_min_max(point(0.28, 0.29), point(0.72, 0.7)),
                LineIcon::Check,
                color,
            );
        }
        LineIcon::Logs => {
            for offset in [0.28, 0.5, 0.72] {
                painter.circle_filled(point(0.18, offset), 1.2, color);
                painter.line_segment([point(0.3, offset), point(0.84, offset)], stroke);
            }
        }
        LineIcon::Folder => {
            painter.line_segment([point(0.1, 0.34), point(0.1, 0.8)], stroke);
            painter.line_segment([point(0.1, 0.8), point(0.9, 0.8)], stroke);
            painter.line_segment([point(0.9, 0.8), point(0.9, 0.38)], stroke);
            painter.line_segment([point(0.9, 0.38), point(0.5, 0.38)], stroke);
            painter.line_segment([point(0.5, 0.38), point(0.4, 0.23)], stroke);
            painter.line_segment([point(0.4, 0.23), point(0.1, 0.23)], stroke);
            painter.line_segment([point(0.1, 0.23), point(0.1, 0.34)], stroke);
        }
        LineIcon::ChevronDown => {
            painter.line_segment([point(0.25, 0.4), point(0.5, 0.65)], stroke);
            painter.line_segment([point(0.5, 0.65), point(0.75, 0.4)], stroke);
        }
        LineIcon::ChevronRight => {
            painter.line_segment([point(0.4, 0.25), point(0.65, 0.5)], stroke);
            painter.line_segment([point(0.65, 0.5), point(0.4, 0.75)], stroke);
        }
        LineIcon::Check => {
            painter.line_segment([point(0.15, 0.52), point(0.4, 0.75)], stroke);
            painter.line_segment([point(0.4, 0.75), point(0.86, 0.25)], stroke);
        }
        LineIcon::Warning => {
            painter.line_segment([point(0.5, 0.12), point(0.08, 0.85)], stroke);
            painter.line_segment([point(0.08, 0.85), point(0.92, 0.85)], stroke);
            painter.line_segment([point(0.92, 0.85), point(0.5, 0.12)], stroke);
            painter.line_segment([point(0.5, 0.36), point(0.5, 0.6)], stroke);
            painter.circle_filled(point(0.5, 0.72), 1.2, color);
        }
        LineIcon::Repair => {
            painter.line_segment([point(0.18, 0.78), point(0.62, 0.34)], stroke);
            painter.circle_stroke(point(0.7, 0.26), rect.width() * 0.18, stroke);
            painter.line_segment([point(0.16, 0.8), point(0.34, 0.82)], stroke);
        }
        LineIcon::Html => {
            painter.rect_stroke(rect.shrink(2.0), 2.0, stroke, StrokeKind::Inside);
            painter.line_segment([point(0.38, 0.38), point(0.22, 0.5)], stroke);
            painter.line_segment([point(0.22, 0.5), point(0.38, 0.62)], stroke);
            painter.line_segment([point(0.62, 0.38), point(0.78, 0.5)], stroke);
            painter.line_segment([point(0.78, 0.5), point(0.62, 0.62)], stroke);
        }
        LineIcon::Settings => {
            painter.circle_stroke(rect.center(), rect.width() * 0.2, stroke);
            for angle in 0..8 {
                let radians = angle as f32 * std::f32::consts::TAU / 8.0;
                let direction = Vec2::angled(radians);
                painter.line_segment(
                    [
                        rect.center() + direction * rect.width() * 0.31,
                        rect.center() + direction * rect.width() * 0.43,
                    ],
                    stroke,
                );
            }
        }
    }
}

fn sticky_action_bar(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(10.0)
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(content);
        });
}

fn primary_action(ui: &mut egui::Ui, text: &str, enabled: bool) -> egui::Response {
    filled_action(ui, text, enabled, ACCENT, ACCENT_DARK)
}

fn danger_action(ui: &mut egui::Ui, text: &str) -> egui::Response {
    filled_action(ui, text, true, DANGER, Color32::from_rgb(149, 50, 45))
}

fn filled_action(
    ui: &mut egui::Ui,
    text: &str,
    enabled: bool,
    normal_fill: Color32,
    hover_fill: Color32,
) -> egui::Response {
    let font = bold(14.0);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, Color32::WHITE);
    let width = (galley.size().x + 32.0).max(136.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 39.0), sense);
    let fill = if !enabled {
        Color32::from_rgb(123, 151, 154)
    } else if response.hovered() {
        hover_fill
    } else {
        normal_fill
    };
    ui.painter().rect_filled(rect, 7.0, fill);
    ui.painter().galley(
        Pos2::new(
            rect.center().x - galley.size().x / 2.0,
            rect.center().y - galley.size().y / 2.0 + OPTICAL_TEXT_OFFSET_Y,
        ),
        galley,
        Color32::WHITE,
    );
    focus_ring(ui, &response);
    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

fn metric_strip<const N: usize>(ui: &mut egui::Ui, entries: [(&str, usize); N]) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 64.0), Sense::hover());
    let p = ui.painter();
    p.rect(
        rect,
        11.0,
        SURFACE,
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
    let width = rect.width() / N as f32;
    for (i, (name, value)) in entries.iter().enumerate() {
        let x = rect.left() + width * i as f32;
        if i != 0 {
            p.vline(
                x,
                rect.top() + 14.0..=rect.bottom() - 14.0,
                Stroke::new(1.0_f32, BORDER),
            );
        }
        let y = rect.center().y + OPTICAL_TEXT_OFFSET_Y;
        p.text(
            Pos2::new(x + width * 0.5, y - 10.0),
            Align2::CENTER_CENTER,
            value,
            bold(19.0),
            if i == 0 { ACCENT_DARK } else { TEXT },
        );
        p.text(
            Pos2::new(x + width * 0.5, y + 13.0),
            Align2::CENTER_CENTER,
            name,
            FontId::proportional(12.0),
            MUTED,
        );
    }
}

fn confirmation(
    context: &egui::Context,
    spec: ConfirmationSpec<'_>,
    open: &mut bool,
    mut confirm: impl FnMut(),
) {
    let ConfirmationSpec {
        title,
        message,
        details,
        action,
        destructive,
        chinese,
    } = spec;
    let response = egui::Modal::new(egui::Id::new(("confirmation", title)))
        .backdrop_color(Color32::from_black_alpha(72))
        .frame(
            egui::Frame::new()
                .fill(SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER))
                .corner_radius(14.0)
                .inner_margin(Margin::symmetric(24, 22)),
        )
        .show(context, |ui| {
            ui.set_width(430.0);
            ui.horizontal(|ui| {
                egui::Frame::new()
                    .fill(if destructive {
                        Color32::from_rgb(249, 235, 233)
                    } else {
                        ACTIVE
                    })
                    .corner_radius(9.0)
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        line_icon(
                            ui,
                            if destructive {
                                LineIcon::Warning
                            } else {
                                LineIcon::Import
                            },
                            20.0,
                            if destructive { DANGER } else { ACCENT },
                        );
                    });
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    optical_label(ui, RichText::new(title).size(18.0).strong().color(TEXT));
                    ui.label(
                        RichText::new(if destructive {
                            tr(chinese, "请确认此操作", "Confirm this action")
                        } else {
                            tr(chinese, "最后一步", "Final step")
                        })
                        .size(12.0)
                        .color(MUTED),
                    );
                });
            });
            ui.add_space(16.0);
            ui.label(RichText::new(message).size(13.0).color(TEXT));
            ui.add_space(14.0);
            egui::Frame::new()
                .fill(SUBTLE)
                .corner_radius(9.0)
                .inner_margin(Margin::symmetric(14, 11))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    for detail in details {
                        ui.horizontal(|ui| {
                            line_icon(
                                ui,
                                if destructive {
                                    LineIcon::Warning
                                } else {
                                    LineIcon::Check
                                },
                                14.0,
                                if destructive { DANGER } else { ACCENT },
                            );
                            optical_label(ui, RichText::new(*detail).size(13.0).color(TEXT));
                        });
                    }
                });
            ui.add_space(18.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let confirmed = if destructive {
                    danger_action(ui, action).clicked()
                } else {
                    primary_action(ui, action, true).clicked()
                };
                if confirmed {
                    *open = false;
                    confirm();
                }
                if secondary_button(ui, None, tr(chinese, "取消", "Cancel")).clicked() {
                    *open = false;
                }
            });
        });
    if response.should_close() {
        *open = false;
    }
}

fn import_success_modal(
    context: &egui::Context,
    summary: &ImportSummary,
    close: &mut bool,
    zh: bool,
    target: ImportTarget,
) {
    let response = egui::Modal::new(egui::Id::new("import-success"))
        .backdrop_color(Color32::from_black_alpha(72))
        .frame(
            egui::Frame::new()
                .fill(SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER))
                .corner_radius(14.0)
                .inner_margin(Margin::symmetric(24, 22)),
        )
        .show(context, |ui| {
            ui.set_width(430.0);
            ui.horizontal(|ui| {
                egui::Frame::new()
                    .fill(ACTIVE)
                    .corner_radius(24.0)
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        line_icon(ui, LineIcon::Check, 22.0, ACCENT);
                    });
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    optical_label(
                        ui,
                        RichText::new(tr(zh, "操作完成", "Operation completed"))
                            .size(18.0)
                            .strong()
                            .color(TEXT),
                    );
                    ui.label(
                        RichText::new(tr(
                            zh,
                            "会话元数据已安全更新",
                            "Session metadata was updated safely",
                        ))
                        .size(12.0)
                        .color(MUTED),
                    );
                });
            });
            ui.add_space(18.0);
            metric_strip(
                ui,
                [
                    (tr(zh, "写入对话", "Chats written"), summary.imported),
                    (tr(zh, "刷新索引", "Refreshed"), summary.refreshed),
                ],
            );
            ui.add_space(14.0);
            egui::Frame::new()
                .fill(SUBTLE)
                .corner_radius(9.0)
                .inner_margin(Margin::symmetric(14, 11))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(tr(zh, "回滚事务", "Rollback transaction"))
                            .size(12.0)
                            .color(MUTED),
                    );
                    ui.label(
                        RichText::new(short_id(&summary.transaction_id))
                            .size(13.0)
                            .monospace()
                            .color(TEXT),
                    );
                    ui.add_space(5.0);
                    ui.label(
                        RichText::new(match target {
                            ImportTarget::Cli => tr(
                                zh,
                                "在工作文件夹中打开终端，运行 codex resume 并选择对话继续。",
                                "Run codex resume from the selected work folder and choose a chat.",
                            ),
                            ImportTarget::Desktop => tr(
                                zh,
                                "重新打开 ChatGPT Desktop 查看对话。",
                                "Reopen ChatGPT Desktop to see your chats.",
                            ),
                        })
                        .size(13.0)
                        .color(TEXT),
                    );
                });
            ui.add_space(18.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary_action(ui, tr(zh, "完成", "Done"), true).clicked() {
                    *close = true;
                }
            });
        });
    if response.should_close() {
        *close = true;
    }
}

fn completion_notice_modal(
    context: &egui::Context,
    notice: &CompletionNotice,
    close: &mut bool,
    zh: bool,
) {
    let response = egui::Modal::new(egui::Id::new("task-completion"))
        .backdrop_color(Color32::from_black_alpha(72))
        .frame(
            egui::Frame::new()
                .fill(SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER))
                .corner_radius(14.0)
                .inner_margin(Margin::symmetric(24, 22)),
        )
        .show(context, |ui| {
            ui.set_width(430.0);
            ui.horizontal(|ui| {
                egui::Frame::new()
                    .fill(ACTIVE)
                    .corner_radius(24.0)
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        line_icon(ui, LineIcon::Check, 22.0, ACCENT);
                    });
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    optical_label(
                        ui,
                        RichText::new(&notice.title).size(18.0).strong().color(TEXT),
                    );
                    ui.label(RichText::new(&notice.message).size(13.0).color(MUTED));
                });
            });
            if !notice.detail.is_empty() {
                ui.add_space(16.0);
                egui::Frame::new()
                    .fill(SUBTLE)
                    .corner_radius(9.0)
                    .inner_margin(Margin::symmetric(14, 11))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new(tr(zh, "输出位置", "Output location"))
                                .size(12.0)
                                .color(MUTED),
                        );
                        ui.add(
                            egui::Label::new(RichText::new(&notice.detail).size(13.0).color(TEXT))
                                .wrap(),
                        );
                    });
            }
            ui.add_space(18.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary_action(ui, tr(zh, "完成", "Done"), true).clicked() {
                    *close = true;
                }
            });
        });
    if response.should_close() {
        *close = true;
    }
}

fn action_label(action: &MergeAction, zh: bool) -> &'static str {
    match action {
        MergeAction::Import => tr(zh, "新增", "New"),
        MergeAction::SkipIdentical => tr(zh, "重复，刷新索引", "Duplicate, refresh index"),
        MergeAction::ReplaceWithLonger => tr(zh, "更新为较长版本", "Use longer version"),
        MergeAction::KeepTargetLonger => tr(zh, "保留并刷新索引", "Keep and refresh"),
        MergeAction::Conflict => tr(zh, "冲突", "Conflict"),
    }
}

fn action_badge(ui: &mut egui::Ui, action: &MergeAction, zh: bool) {
    let color = action_color(action);
    let fill = match action {
        MergeAction::Import | MergeAction::ReplaceWithLonger => ACTIVE,
        MergeAction::Conflict => Color32::from_rgb(249, 235, 233),
        MergeAction::SkipIdentical | MergeAction::KeepTargetLonger => SUBTLE,
    };
    egui::Frame::new()
        .fill(fill)
        .corner_radius(12.0)
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(
                RichText::new(action_label(action, zh))
                    .size(12.0)
                    .strong()
                    .color(color),
            );
        });
}

fn action_color(action: &MergeAction) -> Color32 {
    match action {
        MergeAction::Import | MergeAction::ReplaceWithLonger => ACCENT,
        MergeAction::SkipIdentical | MergeAction::KeepTargetLonger => MUTED,
        MergeAction::Conflict => DANGER,
    }
}

fn optional_path(value: &str) -> Option<PathBuf> {
    (!value.trim().is_empty()).then(|| PathBuf::from(value.trim()))
}

fn short_id(value: &str) -> &str {
    value.get(..value.len().min(24)).unwrap_or(value)
}

fn display_error(error: impl std::fmt::Display) -> String {
    format!("{error:#}")
}

fn configure_style(context: &egui::Context) {
    context.set_theme(egui::ThemePreference::Light);
    let mut visuals = egui::Visuals::light();
    visuals.panel_fill = BACKGROUND;
    visuals.window_fill = SURFACE;
    visuals.extreme_bg_color = SUBTLE;
    visuals.override_text_color = Some(TEXT);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.inactive.weak_bg_fill = SURFACE;
    visuals.widgets.hovered.weak_bg_fill = TINT;
    visuals.selection.bg_fill = Color32::from_rgb(185, 232, 221);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.hyperlink_color = ACCENT;
    visuals.widgets.inactive.corner_radius = 7.0.into();
    visuals.widgets.hovered.corner_radius = 7.0.into();
    visuals.widgets.active.corner_radius = 7.0.into();
    context.set_visuals(visuals);

    let mut style = (*context.style()).clone();
    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(24.0, FontFamily::Proportional),
    );
    style
        .text_styles
        .insert(TextStyle::Body, FontId::new(14.0, FontFamily::Proportional));
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(14.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(12.0, FontFamily::Proportional),
    );
    style.spacing.item_spacing = Vec2::new(8.0, 5.0);
    style.spacing.button_padding = Vec2::new(12.0, 7.0);
    style.spacing.interact_size.y = 24.0;
    style.interaction.tooltip_delay = 0.7;
    style.animation_time = 0.1;
    style.spacing.scroll.floating = true;
    context.set_style(style);
}

fn install_system_font(context: &egui::Context) {
    let candidates = if cfg!(target_os = "macos") {
        vec![
            "/System/Library/Fonts/PingFang.ttc",
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
        ]
    } else if cfg!(target_os = "windows") {
        vec![r"C:\Windows\Fonts\msyh.ttc", r"C:\Windows\Fonts\simhei.ttf"]
    } else {
        vec![
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ]
    };
    let system = candidates
        .into_iter()
        .find_map(|path| std::fs::read(path).ok());
    let mut fonts = FontDefinitions::default();
    if let Some(bytes) = system {
        fonts
            .font_data
            .insert("system-ui".to_owned(), FontData::from_owned(bytes).into());
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "system-ui".to_owned());
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .push("system-ui".to_owned());
    }
    let mut bold = fonts.families[&FontFamily::Proportional].clone();
    let bold_paths: &[&str] = if cfg!(windows) {
        &[
            r"C:\Windows\Fonts\msyhbd.ttc",
            r"C:\Windows\Fonts\segoeuib.ttf",
        ]
    } else {
        &[
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        ]
    };
    if let Some(bytes) = bold_paths.iter().find_map(|path| std::fs::read(path).ok()) {
        fonts
            .font_data
            .insert("bold".to_owned(), FontData::from_owned(bytes).into());
        bold.insert(0, "bold".to_owned());
    }
    fonts
        .families
        .insert(FontFamily::Name("heading".into()), bold);
    context.set_fonts(fonts);
}

#[cfg(test)]
#[path = "gui/interaction_tests.rs"]
mod interaction_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_selection_starts_empty_and_keeps_only_checked_sessions() {
        let catalog = SourceCatalog {
            source_codex_home: "/source".into(),
            source_platform: codex_migrate::model::PlatformKind::Windows,
            source_codex_version: None,
            projects: vec![SourceProject {
                original_cwd: "/old/project".into(),
                suggested_target: None,
                sessions: vec![session("one").source, session("two").source],
            }],
            thread_count: 2,
        };
        let mut projects = unselected_projects(&catalog);
        assert!(selected_ids(&projects).is_empty());
        projects[0].sessions[1].selected = true;
        assert_eq!(selected_ids(&projects), ["two".to_owned()].into());
        assert_eq!(
            selective_export::plan(&catalog, &selected_ids(&projects))
                .unwrap()
                .thread_ids,
            ["two"]
        );
        set_projects_selected(&mut projects, true);
        assert_eq!(selected_ids(&projects).len(), 2);
    }
    use codex_migrate::model::{SourceSession, ThreadRecord};

    #[test]
    fn pending_paths_include_unmapped_visualization_directory() {
        let root = tempfile::tempdir().unwrap();
        let extra = "relative-source/.codex/visualizations/2026/10/09/synthetic-thread";
        let mut source = session("selected").source;
        source.thread.extra.insert(
            "_migrate_workspace_paths".into(),
            serde_json::json!(["/old/project", extra, format!("{extra}/.git")]),
        );
        let mut project = project_to_ui(&SourceProject {
            original_cwd: "/old/project".into(),
            suggested_target: None,
            sessions: vec![source],
        });
        assert_eq!(project.pending_import_path_count(), 2);
        project.target_path = root.path().to_string_lossy().into_owned();
        assert!(project.is_ready());
        assert_eq!(project.pending_import_path_count(), 1);
        project
            .extra_roots
            .insert(extra.into(), project.target_path.clone());
        assert_eq!(project.pending_import_path_count(), 0);
        assert_eq!(
            options_from_projects(&[project]).mappings[extra],
            root.path().to_string_lossy()
        );
    }

    #[test]
    fn pending_paths_only_include_selected_sessions_and_ignore_history_only() {
        let root = tempfile::tempdir().unwrap();
        let mut selected = session("selected").source;
        let mut unselected = session("unselected").source;
        selected.thread.extra.insert(
            "_migrate_workspace_paths".into(),
            serde_json::json!(["/old/project", "relative/selected"]),
        );
        unselected.thread.extra.insert(
            "_migrate_workspace_paths".into(),
            serde_json::json!(["/old/project", "relative/unselected"]),
        );
        let mut project = project_to_ui(&SourceProject {
            original_cwd: "/old/project".into(),
            suggested_target: None,
            sessions: vec![selected, unselected],
        });
        project.target_path = root.path().to_string_lossy().into_owned();
        project.sessions[1].selected = false;
        assert_eq!(
            project.required_extra_roots(),
            BTreeSet::from(["relative/selected".into()])
        );
        assert_eq!(project.pending_import_path_count(), 1);
        project
            .extra_roots
            .insert("relative/selected".into(), project.target_path.clone());
        assert_eq!(project.pending_import_path_count(), 0);
        project.sessions[1].selected = true;
        assert_eq!(project.pending_import_path_count(), 1);
        project.history_only = true;
        assert_eq!(project.pending_import_path_count(), 0);
        project.history_only = false;
        project.set_selected(false);
        assert_eq!(project.pending_import_path_count(), 0);
    }

    #[test]
    fn missing_local_extra_directory_is_ready_without_creating_it() {
        let root = tempfile::tempdir().unwrap();
        let extra = normalize(&root.path().join("missing/visualizations").to_string_lossy());
        let unused = normalize(&root.path().join("unselected").to_string_lossy());
        let mut selected = session("selected").source;
        selected.thread.extra.insert(
            "_migrate_workspace_paths".into(),
            serde_json::json!([extra, format!("{extra}/.git")]),
        );
        let mut unselected = session("unselected").source;
        unselected.thread.extra.insert(
            "_migrate_workspace_paths".into(),
            serde_json::json!([unused]),
        );
        let mut project = project_to_ui(&SourceProject {
            original_cwd: "/old/project".into(),
            suggested_target: None,
            sessions: vec![selected, unselected],
        });
        project.target_path = root.path().to_string_lossy().into_owned();
        project.sessions[1].selected = false;
        assert_eq!(project.extra_roots[&extra], extra);
        assert_eq!(project.pending_import_path_count(), 0);
        let options = options_from_projects(std::slice::from_ref(&project));
        assert_eq!(options.mappings[&extra], extra);
        // Keep mappings available for implicit fork ancestors; the import plan
        // only creates directories actually referenced by included threads.
        assert_eq!(options.mappings[&unused], unused);
        assert!(!Path::new(&extra).exists());
        std::fs::write(root.path().join("occupied"), "keep").unwrap();
        project.extra_roots.insert(
            extra,
            root.path().join("occupied").to_string_lossy().into_owned(),
        );
        assert_eq!(project.pending_import_path_count(), 1);
    }

    #[test]
    fn gui_preserves_error_chain_and_maps_additional_roots() {
        let mut selected = session("selected");
        selected.source.thread.extra.insert(
            "_migrate_workspace_paths".into(),
            serde_json::json!([
                "/old/project",
                "/old/project/.git",
                "/old/artifacts",
                "/old/artifacts/.git"
            ]),
        );
        let source = SourceProject {
            original_cwd: "/old/project".into(),
            suggested_target: None,
            sessions: vec![selected.source],
        };
        let mut project = project_to_ui(&source);
        assert_eq!(
            project.extra_roots.keys().collect::<Vec<_>>(),
            vec!["/old/artifacts"]
        );
        project.target_path = "/new/project".into();
        project
            .extra_roots
            .insert("/old/artifacts".into(), "/new/artifacts".into());
        let options = options_from_projects(&[project]);
        assert_eq!(options.mappings["/old/artifacts"], "/new/artifacts");
        let error = anyhow::anyhow!("workspace root requires an explicit mapping: /old/artifacts")
            .context("import failed and was rolled back");
        assert!(display_error(error).contains("/old/artifacts"));
    }

    #[test]
    #[ignore = "requires CODEX_MIGRATE_CODEX_BIN pointing to a real native runtime; synthetic data only"]
    fn gui_export_preview_and_import_with_native_runtime() {
        use serde_json::json;
        assert!(std::env::var_os("CODEX_MIGRATE_CODEX_BIN").is_some_and(|p| !p.is_empty()));
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        let target = root.path().join("target");
        let old = format!("C:/missing-codex-migrate-{}/project", uuid::Uuid::new_v4());
        let artifacts = root.path().join("自动创建/额外目录");
        let extra = normalize(&artifacts.to_string_lossy());
        let id = uuid::Uuid::new_v4().to_string();
        let turn = uuid::Uuid::new_v4().to_string();
        let records = [
            json!({"type":"session_meta","payload":{"id":id,"timestamp":"2026-10-01T00:00:00Z","cwd":old,"source":"vscode","originator":"Codex Desktop","model_provider":"openai","cli_version":"0.162.0-alpha.2","history_mode":"paginated","runtime_workspace_roots":[old,extra]}}),
            json!({"type":"event_msg","payload":{"type":"task_started","turn_id":turn,"root_turn_id":turn,"model_context_window":272000,"collaboration_mode_kind":"default"}}),
            json!({"type":"turn_context","payload":{"cwd":old,"sandbox_policy":{"type":"workspace-write","writable_roots":[old,extra],"network_access":false,"exclude_tmpdir_env_var":false,"exclude_slash_tmp":false}}}),
            json!({"type":"event_msg","payload":{"type":"item_completed","thread_id":id,"turn_id":turn,"started_at_ms":1790812800000_i64,"completed_at_ms":1790812800100_i64,"item":{"type":"UserMessage","id":uuid::Uuid::new_v4().to_string(),"content":[{"type":"text","text":"Synthetic GUI migration","text_elements":[]}],"client_id":null}}}),
            json!({"type":"event_msg","payload":{"type":"task_complete","turn_id":turn,"last_agent_message":"Synthetic"}}),
        ];
        std::fs::create_dir_all(source.join("sessions")).unwrap();
        let mut bytes = Vec::new();
        for (ordinal, mut value) in records.into_iter().enumerate() {
            value["timestamp"] = json!("2026-10-01T00:00:00Z");
            value["ordinal"] = json!(ordinal);
            bytes.extend(serde_json::to_vec(&value).unwrap());
            bytes.push(b'\n');
        }
        std::fs::write(
            source
                .join("sessions")
                .join(format!("rollout-2026-10-01T00-00-00-{id}.jsonl")),
            &bytes,
        )
        .unwrap();
        let export_catalog = selective_export::scan(&source).unwrap();
        let mut export_projects = unselected_projects(&export_catalog);
        export_projects[0].sessions[0].selected = true;
        let exported = selective_export::export(
            &source,
            &root.path().join("backups"),
            &selected_ids(&export_projects),
            |_| {},
        )
        .unwrap();
        let backup = PathBuf::from(exported.output);
        let catalog = operations::scan_source(&backup).unwrap();
        let mut projects = catalog
            .projects
            .iter()
            .map(project_to_ui)
            .collect::<Vec<_>>();
        let main = root.path().join("新项目");
        std::fs::create_dir(&main).unwrap();
        projects[0].target_path = main.to_string_lossy().into_owned();
        assert_eq!(projects[0].extra_roots[&extra], extra);
        let options = options_from_projects(&projects);
        assert_eq!(projects[0].pending_import_path_count(), 0);
        operations::plan_directory_import(&backup, Some(&target), &options).unwrap();
        assert!(!artifacts.exists(), "preview must not create extra folders");
        assert!(!target.exists());
        let summary =
            operations::import_directory(&backup, Some(&target), &options, |_| {}).unwrap();
        assert_eq!(summary.imported, 1);
        assert!(artifacts.is_dir());
        assert!(!artifacts.join(".git").exists());
        let imported = operations::scan_local(Some(&target)).unwrap();
        assert_eq!(imported.thread_count, 1);
        assert_eq!(
            normalize(&imported.projects[0].original_cwd),
            normalize(&main.to_string_lossy())
        );
        let imported_path = &imported.projects[0].sessions[0].source_path;
        let db = rusqlite::Connection::open(target.join("state_5.sqlite")).unwrap();
        assert_eq!(
            db.query_row("SELECT count(*) FROM project_roots", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
        // A JSONL-only source has no native project record, but keeps both runtime roots.
        let value: serde_json::Value = serde_json::from_str(
            std::fs::read_to_string(imported_path)
                .unwrap()
                .lines()
                .next()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            value["payload"]["runtime_workspace_roots"],
            json!([main.to_string_lossy(), extra])
        );
        assert_eq!(
            std::fs::read(
                source
                    .join("sessions")
                    .join(format!("rollout-2026-10-01T00-00-00-{id}.jsonl"))
            )
            .unwrap(),
            bytes
        );
        // Match the GUI's "Use project folder" action for an unmapped visualization root.
        let shared_workspace = projects[0].target_path.clone();
        projects[0]
            .extra_roots
            .insert(normalize(&extra), shared_workspace);
        assert_eq!(projects[0].pending_import_path_count(), 0);
        let collapsed_target = root.path().join("target-shared-workspace");
        let summary = operations::import_directory(
            &backup,
            Some(&collapsed_target),
            &options_from_projects(&projects),
            |_| {},
        )
        .unwrap();
        assert_eq!(summary.imported, 1);
    }

    #[test]
    fn project_selection_supports_all_partial_and_none() {
        let mut project = UiProject {
            original_cwd: "/old/project".to_owned(),
            target_path: String::new(),
            history_only: false,
            expanded: true,
            extra_roots: BTreeMap::new(),
            sessions: vec![session("one"), session("two")],
        };
        assert_eq!(project.state(), CheckState::All);

        project.sessions[0].selected = false;
        assert_eq!(project.state(), CheckState::Partial);

        project.set_selected(false);
        assert_eq!(project.state(), CheckState::None);

        project.set_selected(true);
        assert_eq!(project.state(), CheckState::All);
    }

    #[test]
    fn common_parent_and_parent_mapping_match_existing_projects() {
        assert_eq!(
            common_parent(["/old/projects/a", "/old/projects/b"].into_iter()).as_deref(),
            Some("/old/projects")
        );
        let root = tempfile::tempdir().unwrap();
        let project_path = root.path().join("demo");
        std::fs::create_dir_all(&project_path).unwrap();
        let mut projects = vec![UiProject {
            original_cwd: "/old/projects/demo".to_owned(),
            target_path: String::new(),
            history_only: false,
            expanded: true,
            extra_roots: BTreeMap::new(),
            sessions: vec![session("one")],
        }];
        apply_parent_mapping_to(
            &mut projects,
            "/old/projects",
            root.path().to_string_lossy().as_ref(),
        );
        assert_eq!(
            normalize(&projects[0].target_path),
            normalize(project_path.to_string_lossy().as_ref())
        );
    }

    #[test]
    fn path_problem_filter_detects_missing_project_folder() {
        let project = UiProject {
            original_cwd: "/definitely/missing/codex-migrate-project".to_owned(),
            target_path: String::new(),
            history_only: false,
            expanded: true,
            extra_roots: BTreeMap::new(),
            sessions: vec![session("one")],
        };
        assert!(project_has_path_problem(&project));
    }

    #[test]
    fn html_selection_defaults_to_none_and_supports_select_all() {
        let mut projects = vec![UiProject {
            original_cwd: "/project".to_owned(),
            target_path: "/project".to_owned(),
            history_only: false,
            expanded: true,
            extra_roots: BTreeMap::new(),
            sessions: vec![session("one"), session("two")],
        }];
        set_projects_selected(&mut projects, false);
        assert_eq!(projects_selection_state(&projects), CheckState::None);
        set_projects_selected(&mut projects, true);
        assert_eq!(projects_selection_state(&projects), CheckState::All);
        projects[0].sessions[0].selected = false;
        assert_eq!(projects_selection_state(&projects), CheckState::Partial);
    }

    pub(super) fn session(id: &str) -> UiSession {
        UiSession {
            selected: true,
            source: SourceSession {
                source_path: format!("/source/{id}.jsonl"),
                thread: ThreadRecord {
                    id: id.to_owned(),
                    title: id.to_owned(),
                    created_at: 0,
                    updated_at: 0,
                    cwd: "/old/project".to_owned(),
                    source: "test".to_owned(),
                    thread_source: Some("user".to_owned()),
                    model_provider: "openai".to_owned(),
                    cli_version: String::new(),
                    archived: false,
                    archive_path: format!("sessions/{id}.jsonl"),
                    sha256: String::new(),
                    byte_len: 0,
                    first_user_message: String::new(),
                    sandbox_policy: None,
                    approval_mode: None,
                    model: None,
                    reasoning_effort: None,
                    extra: Default::default(),
                },
            },
        }
    }
}
