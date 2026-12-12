//! Shared selection rules for migration, backup and HTML export.
use super::*;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Kind {
    #[default]
    All,
    Active,
    Archived,
}

#[derive(Default)]
pub(super) struct SessionFilter {
    query: String,
    kind: Kind,
}

impl SessionFilter {
    fn active(&self) -> bool {
        self.kind != Kind::All || !self.query.trim().is_empty()
    }

    fn matches(&self, projects: &[UiProject]) -> Vec<Vec<usize>> {
        let query = self.query.trim().to_lowercase();
        projects
            .iter()
            .map(|project| {
                let path_match =
                    query.is_empty() || project.original_cwd.to_lowercase().contains(&query);
                project
                    .sessions
                    .iter()
                    .enumerate()
                    .filter_map(|(index, session)| {
                        let thread = &session.source.thread;
                        let kind_matches = match self.kind {
                            Kind::All => true,
                            Kind::Archived => thread.archived,
                            Kind::Active => !thread.archived,
                        };
                        (kind_matches
                            && (path_match
                                || thread.title.to_lowercase().contains(&query)
                                || thread.id.to_lowercase().contains(&query)))
                        .then_some(index)
                    })
                    .collect()
            })
            .collect()
    }
}

fn checked_in(project: &UiProject, indices: &[usize]) -> usize {
    indices
        .iter()
        .filter(|&&i| project.sessions[i].selected)
        .count()
}

fn set_checked(project: &mut UiProject, indices: &[usize], checked: bool) {
    for &i in indices {
        project.sessions[i].selected = checked;
    }
}

fn check_state(checked: usize, total: usize) -> CheckState {
    if checked == 0 {
        CheckState::None
    } else if checked == total {
        CheckState::All
    } else {
        CheckState::Partial
    }
}

fn filter_switch(ui: &mut egui::Ui, filter: &mut SessionFilter, zh: bool) {
    let width = if zh { 54.0 } else { 72.0 };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(3.0 * width + 6.0, 36.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, 9.0, Color32::from_rgb(231, 237, 240));
    for (index, (kind, label)) in [
        (Kind::All, tr(zh, "全部", "All")),
        (Kind::Active, tr(zh, "活动", "Active")),
        (Kind::Archived, tr(zh, "归档", "Archived")),
    ]
    .into_iter()
    .enumerate()
    {
        let button = Rect::from_min_size(
            rect.min + Vec2::new(3.0 + index as f32 * width, 3.0),
            Vec2::new(width, 30.0),
        );
        let r = ui.interact(button, ui.id().with(("chat_kind", index)), Sense::click());
        let active = filter.kind == kind;
        if active || r.hovered() {
            ui.painter()
                .rect_filled(button, 7.0, if active { SURFACE } else { BACKGROUND });
        }
        focus_ring(ui, &r);
        ui.painter().text(
            button.center() + Vec2::new(0.0, OPTICAL_TEXT_OFFSET_Y),
            Align2::CENTER_CENTER,
            label,
            if active {
                bold(13.0)
            } else {
                FontId::proportional(13.0)
            },
            if active { ACCENT_DARK } else { MUTED },
        );
        if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            filter.kind = kind;
        }
    }
}

/// Return the number of selected conversations outside the current filter.
pub(super) fn session_list(
    ui: &mut egui::Ui,
    projects: &mut [UiProject],
    filter: &mut SessionFilter,
    page: Page,
    zh: bool,
) -> usize {
    // Select all is scoped to the search result. Hidden selections stay untouched.
    let shown = ui
        .allocate_ui_with_layout(
            Vec2::new(ui.available_width(), 36.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                let width =
                    (ui.available_width() - if zh { 333.0 } else { 394.0 }).clamp(160.0, 475.0);
                text_field(
                    ui,
                    &mut filter.query,
                    tr(zh, "搜索标题、项目路径或 ID", "Search title, path or ID"),
                    LineIcon::Search,
                    width,
                );
                filter_switch(ui, filter, zh);
                let shown = filter.matches(projects);
                let count = shown.iter().map(Vec::len).sum::<usize>();
                let state = if filter.active() {
                    let checked = projects
                        .iter()
                        .zip(&shown)
                        .map(|(p, ids)| checked_in(p, ids))
                        .sum();
                    check_state(checked, count)
                } else {
                    projects_selection_state(projects)
                };
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = if filter.active() {
                        tr(zh, "全选结果", "All results")
                    } else {
                        tr(zh, "全选", "Select all")
                    };
                    ui.add_enabled_ui(count > 0, |ui| {
                        if selection_control(ui, state, &format!("{label} ({count})")).clicked() {
                            for (project, indices) in projects.iter_mut().zip(&shown) {
                                set_checked(project, indices, state != CheckState::All);
                            }
                        }
                    });
                });
                shown
            },
        )
        .inner;
    ui.add_space(4.0);
    list_area(
        ui,
        match page {
            Page::Import => "import_list",
            Page::Html => "html_list",
            _ => "backup_list",
        },
        |ui| {
            if shown.iter().all(Vec::is_empty) {
                if filter.active() {
                    blank_state(
                        ui,
                        LineIcon::Search,
                        tr(zh, "没有匹配的对话", "No matching chats"),
                    );
                    ui.vertical_centered(|ui| {
                        if link_button(ui, None, tr(zh, "清除筛选", "Clear filters")).clicked()
                        {
                            *filter = SessionFilter::default();
                        }
                    });
                } else {
                    blank_state(
                        ui,
                        LineIcon::Folder,
                        tr(zh, "此目录中没有对话", "No chats in this folder"),
                    );
                }
            }
            for (index, (project, indices)) in projects.iter_mut().zip(&shown).enumerate() {
                if !indices.is_empty() {
                    ui.push_id(index, |ui| {
                        project_card(ui, project, indices, page == Page::Import, zh)
                    });
                    ui.add_space(4.0);
                }
            }
        },
    );
    projects
        .iter()
        .zip(&shown)
        .map(|(p, ids)| p.selected_count() - checked_in(p, ids))
        .sum()
}

fn project_card(
    ui: &mut egui::Ui,
    project: &mut UiProject,
    shown: &[usize],
    import: bool,
    zh: bool,
) {
    let selected = checked_in(project, shown);
    let state = if shown.len() == project.sessions.len() {
        project.state()
    } else {
        check_state(selected, shown.len())
    };
    panel()
        .corner_radius(11.0)
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                if selection_control(ui, state, "")
                    .on_hover_text(tr(
                        zh,
                        "选择此项目中显示的对话",
                        "Select matching chats in this project",
                    ))
                    .clicked()
                {
                    set_checked(project, shown, state != CheckState::All);
                }
                if icon_only_button(
                    ui,
                    if project.expanded {
                        LineIcon::ChevronDown
                    } else {
                        LineIcon::ChevronRight
                    },
                    tr(zh, "展开或折叠", "Expand or collapse"),
                )
                .clicked()
                {
                    project.expanded = !project.expanded;
                }
                line_icon(ui, LineIcon::Folder, 18.0, ACCENT);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    badge(ui, &format!("{selected} / {}", shown.len()), selected > 0);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let path = &project.original_cwd;
                        let title = if path.is_empty() {
                            tr(zh, "无项目目录", "No project folder")
                        } else {
                            path.as_str()
                        };
                        let r = ui.add(
                            egui::Label::new(heading(title, 14.0))
                                .truncate()
                                .sense(Sense::click()),
                        );
                        if r.on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(title)
                            .clicked()
                        {
                            project.expanded = !project.expanded;
                        }
                    });
                });
            });
            if import && project.selected_count() > 0 {
                project_mapping(ui, project, zh);
            }
            if project.expanded {
                divider(ui);
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    for &index in shown {
                        session_row(ui, &mut project.sessions[index], zh);
                    }
                });
            }
        });
}

fn session_row(ui: &mut egui::Ui, session: &mut UiSession, zh: bool) {
    let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::click());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let thread = &session.source.thread;
    let title = if thread.title.trim().is_empty() {
        tr(zh, "未命名对话", "Untitled chat")
    } else {
        &thread.title
    };
    if r.clicked() {
        session.selected = !session.selected;
    }
    let p = ui.painter();
    if r.hovered() || session.selected {
        p.rect_filled(
            rect,
            6.0,
            if r.hovered() {
                if session.selected {
                    ACTIVE
                } else {
                    SUBTLE
                }
            } else {
                TINT
            },
        );
    }
    focus_ring(ui, &r);
    paint_check(
        p,
        rect.left_center() + Vec2::new(47.0, 0.0),
        if session.selected {
            CheckState::All
        } else {
            CheckState::None
        },
    );
    let y = rect.center().y + OPTICAL_TEXT_OFFSET_Y;
    let right = rect.right() - 10.0;
    let date = chrono::DateTime::from_timestamp(thread.updated_at, 0)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default();
    let time = p.text(
        Pos2::new(right, y),
        Align2::RIGHT_CENTER,
        date,
        FontId::proportional(12.0),
        MUTED,
    );
    let mut end = time.left() - 14.0;
    if thread.archived {
        let label = tr(zh, "已归档", "Archived");
        let size = Vec2::new(if zh { 50.0 } else { 66.0 }, 21.0);
        let tag = Rect::from_center_size(Pos2::new(end - size.x * 0.5, rect.center().y), size);
        p.rect_filled(tag, 5.0, Color32::from_rgb(235, 238, 248));
        p.text(
            Pos2::new(tag.center().x, y),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(11.5),
            Color32::from_rgb(76, 83, 131),
        );
        end = tag.left() - 10.0;
    }
    let x = rect.left() + 68.0;
    let mut job = egui::text::LayoutJob::simple_singleline(
        title.to_owned(),
        FontId::proportional(13.5),
        TEXT,
    );
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.max_width = (end - x).max(1.0);
    let galley = p.layout_job(job);
    let clipped = galley.elided;
    p.galley(Pos2::new(x, y - galley.size().y * 0.5), galley, TEXT);
    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
    if clipped || r.hover_pos().is_some_and(|pos| time.contains(pos)) {
        r.on_hover_ui(|ui| {
            ui.set_max_width(480.0);
            ui.label(title);
            ui.label(RichText::new(&thread.id).color(MUTED).small());
        });
    }
}

fn project_mapping(ui: &mut egui::Ui, project: &mut UiProject, zh: bool) {
    egui::Frame::new()
        .fill(BACKGROUND)
        .inner_margin(Margin::symmetric(12, 8))
        .corner_radius(8.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), 34.0),
                Layout::right_to_left(Align::Center),
                |ui| {
                    bool_control(
                        ui,
                        &mut project.history_only,
                        tr(zh, "仅恢复历史", "History only"),
                    )
                    .on_hover_text(tr(
                        zh,
                        "只恢复可查看的历史，不绑定本机项目",
                        "Restore history without binding a project",
                    ));
                    if !project.history_only
                        && icon_text_button(
                            ui,
                            LineIcon::Folder,
                            tr(zh, "选择目录", "Choose folder"),
                        )
                        .clicked()
                    {
                        pick_folder(&mut project.target_path);
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        line_icon(ui, LineIcon::Arrow, 16.0, MUTED);
                        let (target, color) = if project.history_only {
                            (tr(zh, "不绑定本机项目", "No project binding"), MUTED)
                        } else if project.target_path.is_empty() {
                            (
                                tr(zh, "请指定本机项目目录", "Choose a local project folder"),
                                WARNING,
                            )
                        } else {
                            (
                                project.target_path.as_str(),
                                if project.is_ready() { TEXT } else { WARNING },
                            )
                        };
                        truncated(ui, target, 13.0, color);
                    });
                },
            );
            if project.history_only {
                return;
            }
            let required = project.required_extra_roots();
            if !required.is_empty() {
                divider(ui);
                ui.label(
                    RichText::new(tr(
                        zh,
                        "额外目录 · 缺失的目录将在导入时自动创建",
                        "Additional folders will be created during import if missing.",
                    ))
                    .small()
                    .color(MUTED),
                );
                for (old, target) in project
                    .extra_roots
                    .iter_mut()
                    .filter(|(old, _)| required.contains(*old))
                {
                    ui.add(
                        egui::Label::new(RichText::new(old.as_str()).size(12.5).color(TEXT)).wrap(),
                    );
                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), 34.0),
                        Layout::right_to_left(Align::Center),
                        |ui| {
                            if !project.target_path.is_empty()
                                && secondary_button(
                                    ui,
                                    None,
                                    tr(zh, "使用项目目录", "Use project folder"),
                                )
                                .clicked()
                            {
                                *target = project.target_path.clone();
                            }
                            if secondary_button(
                                ui,
                                Some(LineIcon::Folder),
                                tr(zh, "更改", "Change"),
                            )
                            .clicked()
                            {
                                pick_folder(target);
                            }
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                let valid =
                                    codex_migrate::path_mapper::validate_directory_destination(
                                        Path::new(target),
                                    )
                                    .is_ok();
                                let label = if !valid {
                                    tr(zh, "请选择有效的本机目录", "Choose a valid local folder")
                                } else if normalize(old) == normalize(target) {
                                    tr(zh, "使用原目录", "Keep original path")
                                } else {
                                    target.as_str()
                                };
                                truncated(
                                    ui,
                                    label,
                                    12.5,
                                    if valid { ACCENT_DARK } else { WARNING },
                                );
                            });
                        },
                    );
                }
            }
        });
}

pub(super) fn selection_summary(
    ui: &mut egui::Ui,
    projects: &mut [UiProject],
    hidden: usize,
    zh: bool,
) {
    let count: usize = projects.iter().map(UiProject::selected_count).sum();
    let mut text = if zh {
        format!("已选 {count} 条")
    } else {
        format!("{count} selected")
    };
    if hidden > 0 {
        text += &if zh {
            format!("（筛选外 {hidden} 条）")
        } else {
            format!(" ({hidden} hidden)")
        };
    }
    ui.label(heading(&text, 13.0).color(ACCENT_DARK));
    if count > 0 && link_button(ui, None, tr(zh, "清空选择", "Clear all")).clicked() {
        set_projects_selected(projects, false);
    }
}

pub(super) fn ancestor_menu(ui: &mut egui::Ui, catalog: &SourceCatalog, ids: &[String], zh: bool) {
    let label = if zh {
        format!("另含 {} 条父对话", ids.len())
    } else if ids.len() == 1 {
        "+ 1 parent".into()
    } else {
        format!("+ {} parents", ids.len())
    };
    ui.menu_button(RichText::new(label).color(WARNING), |ui| {
        ui.set_width(360.0);
        ui.label(tr(
            zh,
            "为保留分叉历史，将一并导出以下完整对话。",
            "The backup also includes the full history of these parent chats.",
        ));
        divider(ui);
        let required = ids.iter().collect::<BTreeSet<_>>();
        egui::ScrollArea::vertical()
            .max_height(200.0)
            .show(ui, |ui| {
                for session in catalog.projects.iter().flat_map(|p| &p.sessions) {
                    if required.contains(&session.thread.id) {
                        ui.label(&session.thread.title);
                        ui.label(RichText::new(&session.thread.id).small().color(MUTED));
                    }
                }
            });
    });
}
