//! First step of the import wizard. Browsing and dropping only select the source.
use super::*;

impl MigrationApp {
    pub(super) fn import_page(&mut self, ui: &mut egui::Ui) {
        let zh = self.chinese();
        let subtitle = match self.step {
            ImportStep::Choose => tr(
                zh,
                "从备份或旧设备的 Codex 文件夹恢复对话。",
                "Restore conversations from a backup or a previous Codex folder.",
            ),
            ImportStep::Select => tr(
                zh,
                "勾选要恢复的对话，并为项目指定本机目录。",
                "Select conversations and map each project to a local folder.",
            ),
            ImportStep::Preview => tr(
                zh,
                "核对导入方式和项目位置，确认后才会写入本机。",
                "Review the changes and project locations before writing to this device.",
            ),
        };
        title_row(ui, tr(zh, "导入对话", "Import chats"), subtitle, |ui| {
            stepper(ui, self.step, zh)
        });
        match self.step {
            ImportStep::Choose => self.choose_step(ui),
            ImportStep::Select => self.select_step(ui),
            ImportStep::Preview => self.preview_step(ui),
        }
    }

    fn choose_step(&mut self, ui: &mut egui::Ui) {
        let zh = self.chinese();
        let compact = ui.ctx().screen_rect().height() < 695.0;
        let padding = if compact { 16 } else { 24 };
        let gap = if compact { 4.0 } else { 12.0 };
        let accept_drop = ui.is_enabled()
            && !self.show_logs
            && self.import_completion.is_none()
            && self.completion_notice.is_none();
        if accept_drop {
            let dropped = ui.input(|i| i.raw.dropped_files.clone());
            if !dropped.is_empty() {
                match dropped.as_slice() {
                    [file] if file.path.as_ref().is_some_and(|p| p.is_dir()) => {
                        self.source_folder =
                            file.path.as_ref().unwrap().to_string_lossy().into_owned();
                        self.edit_source = false;
                        self.error = None;
                    }
                    _ => {
                        self.error = Some(
                            tr(
                                zh,
                                "请一次拖入一个备份文件夹。",
                                "Drop a single backup folder.",
                            )
                            .to_owned(),
                        )
                    }
                }
            }
        }
        let dragging = accept_drop && ui.input(|i| !i.raw.hovered_files.is_empty());
        panel()
            .inner_margin(Margin::symmetric(padding, if compact { 12 } else { 20 }))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(heading(tr(zh, "备份来源", "Backup source"), 15.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let toggle = if self.edit_source {
                            tr(zh, "返回选择", "Use folder picker")
                        } else {
                            tr(zh, "输入路径", "Enter path")
                        };
                        if link_button(
                            ui,
                            Some(if self.edit_source {
                                LineIcon::Folder
                            } else {
                                LineIcon::Edit
                            }),
                            toggle,
                        )
                        .clicked()
                        {
                            self.edit_source = !self.edit_source;
                        }
                    });
                });
                ui.add_space(2.0);
                let zone_height = if compact {
                    122.0
                } else {
                    (ui.ctx().screen_rect().height() - 578.0).clamp(154.0, 212.0)
                };
                if self.edit_source && !dragging {
                    egui::Frame::new()
                        .inner_margin(Margin::symmetric(16, 12))
                        .fill(BACKGROUND)
                        .corner_radius(10.0)
                        .show(ui, |ui| {
                            ui.set_min_height(zone_height - 24.0);
                            ui.add_space((zone_height - 106.0) * 0.5);
                            ui.label(
                                RichText::new(tr(
                                    zh,
                                    "粘贴旧设备的 Codex 目录或备份路径",
                                    "Paste a Codex folder or backup path",
                                ))
                                .color(MUTED),
                            );
                            if folder_field(
                                ui,
                                &mut self.source_folder,
                                tr(zh, "输入完整路径", "Enter a folder path"),
                                zh,
                            ) {
                                self.error = None;
                            }
                        });
                } else if drop_zone(ui, self.source_folder.trim(), zone_height, dragging, zh)
                    && pick_folder(&mut self.source_folder)
                {
                    self.error = None;
                }
                ui.add_space(gap + 2.0);
                ui.label(heading(tr(zh, "导入后使用", "Continue in"), 15.0));
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let width = (ui.available_width() - 12.0) * 0.5;
                    for target in [ImportTarget::Desktop, ImportTarget::Cli] {
                        if target_option(
                            ui,
                            target,
                            target == self.import_target,
                            width,
                            compact,
                            zh,
                        ) {
                            self.import_target = target;
                        }
                    }
                });
                ui.add_space(gap + 2.0);
                ui.label(heading(
                    tr(zh, "本机 Codex 目录", "Local Codex folder"),
                    15.0,
                ));
                ui.add_space(2.0);
                if folder_field(
                    ui,
                    &mut self.target_folder,
                    tr(
                        zh,
                        "默认使用本机 .codex 目录",
                        "Use the default .codex folder",
                    ),
                    zh,
                ) {
                    self.target_changed();
                }
                ui.add_space(gap + 2.0);
                divider(ui);
                ui.add_space(gap);
                ui.allocate_ui_with_layout(
                    Vec2::new(
                        ui.available_width(),
                        ui.available_height().clamp(42.0, 76.0),
                    ),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        let ready = !self.busy && !self.source_folder.trim().is_empty();
                        if primary_action(ui, tr(zh, "读取对话", "Load chats"), ready)
                            .on_disabled_hover_text(tr(
                                zh,
                                "请先选择备份来源",
                                "Select a backup folder first",
                            ))
                            .clicked()
                        {
                            self.scan();
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            line_icon(ui, LineIcon::Shield, 17.0, ACCENT);
                            truncated(
                                ui,
                                tr(
                                    zh,
                                    "读取和预览不会修改本机对话",
                                    "Loading and previewing won't change local chats.",
                                ),
                                13.0,
                                MUTED,
                            );
                        });
                    },
                );
            });
    }
}

fn stepper(ui: &mut egui::Ui, active: ImportStep, zh: bool) {
    let labels = if zh {
        ["选择来源", "映射与选择", "确认导入"]
    } else {
        ["Source", "Map & select", "Confirm"]
    };
    let active = active as usize;
    let size = 13.0;
    let widths = labels.map(|s| {
        ui.painter()
            .layout_no_wrap(s.into(), bold(size), TEXT)
            .size()
            .x
    });
    let gap = if ui.available_width() < 480.0 {
        36.0
    } else {
        58.0
    };
    let width = widths.iter().sum::<f32>() + 3.0 * 32.0 + gap * 2.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::hover());
    let painter = ui.painter();
    let mut x = rect.left();
    let y = rect.center().y;
    for (i, label) in labels.iter().enumerate() {
        let center = Pos2::new(x + 11.0, y);
        let color = if i <= active { ACCENT } else { MUTED };
        painter.circle_filled(
            center,
            11.0,
            if i <= active {
                ACCENT
            } else {
                Color32::from_rgb(228, 234, 238)
            },
        );
        if i < active {
            paint_line_icon(
                painter,
                Rect::from_center_size(center, Vec2::splat(14.0)),
                LineIcon::Check,
                SURFACE,
            );
        } else {
            painter.text(
                center + Vec2::new(0.0, OPTICAL_TEXT_OFFSET_Y),
                Align2::CENTER_CENTER,
                i + 1,
                bold(12.0),
                if i == active { SURFACE } else { MUTED },
            );
        }
        painter.text(
            Pos2::new(x + 30.0, y + OPTICAL_TEXT_OFFSET_Y),
            Align2::LEFT_CENTER,
            label,
            if i == active {
                bold(size)
            } else {
                FontId::proportional(size)
            },
            color,
        );
        x += 32.0 + widths[i];
        if i < 2 {
            painter.hline(
                x + 8.0..=x + gap - 10.0,
                y,
                Stroke::new(1.5_f32, if i < active { ACCENT } else { BORDER }),
            );
            x += gap;
        }
    }
}

fn target_option(
    ui: &mut egui::Ui,
    target: ImportTarget,
    selected: bool,
    width: f32,
    compact: bool,
    zh: bool,
) -> bool {
    let (icon, title, subtitle) = match target {
        ImportTarget::Desktop => (
            LineIcon::Desktop,
            "ChatGPT Desktop",
            tr(
                zh,
                "保留项目分组与归档状态",
                "Keep projects and archive status",
            ),
        ),
        ImportTarget::Cli => (
            LineIcon::Terminal,
            "Codex CLI",
            tr(
                zh,
                "激活归档对话，用 codex resume 继续",
                "Activate archives for codex resume",
            ),
        ),
    };
    let (rect, r) = ui.allocate_exact_size(
        Vec2::new(width, if compact { 62.0 } else { 76.0 }),
        Sense::click(),
    );
    let p = ui.painter();
    let color = if selected || r.hovered() {
        ACCENT
    } else {
        BORDER
    };
    p.rect(
        rect,
        10.0,
        if selected { TINT } else { SURFACE },
        Stroke::new(if selected { 1.5_f32 } else { 1.0_f32 }, color),
        StrokeKind::Inside,
    );
    let inset = if width < 340.0 { 12.0 } else { 17.0 };
    let icon_rect = Rect::from_center_size(
        rect.left_center() + Vec2::new(inset + 12.0, 0.0),
        Vec2::splat(24.0),
    );
    paint_line_icon(p, icon_rect, icon, if selected { ACCENT } else { MUTED });
    let x = icon_rect.right() + 13.0;
    let y = rect.center().y + OPTICAL_TEXT_OFFSET_Y;
    p.text(
        Pos2::new(x, y - 11.0),
        Align2::LEFT_CENTER,
        title,
        bold(14.0),
        TEXT,
    );
    let radio = rect.right_center() - Vec2::new(inset + 7.0, 0.0);
    let sub_rect = Rect::from_min_max(
        Pos2::new(x, rect.top()),
        Pos2::new(radio.x - 12.0, rect.bottom()),
    );
    p.with_clip_rect(sub_rect.intersect(p.clip_rect())).text(
        Pos2::new(x, y + 11.0),
        Align2::LEFT_CENTER,
        subtitle,
        FontId::proportional(12.0),
        MUTED,
    );
    p.circle_stroke(
        radio,
        7.5,
        Stroke::new(
            1.5_f32,
            if selected {
                ACCENT
            } else {
                Color32::from_rgb(166, 181, 190)
            },
        ),
    );
    if selected {
        p.circle_filled(radio, 4.0, ACCENT);
    }
    focus_ring(ui, &r);
    r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn drop_zone(ui: &mut egui::Ui, path: &str, height: f32, dragging: bool, zh: bool) -> bool {
    let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
    let p = ui.painter();
    let hot = dragging || r.hovered() || r.has_focus();
    let picked = !path.is_empty();
    p.rect_filled(
        rect,
        12.0,
        if hot {
            ACTIVE
        } else {
            Color32::from_rgb(246, 251, 250)
        },
    );
    let outline = if hot || picked {
        ACCENT
    } else {
        Color32::from_rgb(135, 191, 181)
    };
    let mut points = Vec::with_capacity(38);
    for (i, center) in [
        rect.right_top() + Vec2::new(-12.0, 12.0),
        rect.right_bottom() - Vec2::splat(12.0),
        rect.left_bottom() + Vec2::new(12.0, -12.0),
        rect.left_top() + Vec2::splat(12.0),
    ]
    .iter()
    .enumerate()
    {
        for j in 0..=8 {
            let angle = (i as f32 - 1.0 + j as f32 / 8.0) * std::f32::consts::FRAC_PI_2;
            points.push(*center + Vec2::angled(angle) * 12.0);
        }
    }
    points.push(points[0]);
    p.extend(egui::Shape::dashed_line(
        &points,
        Stroke::new(1.25_f32, outline),
        6.0,
        4.0,
    ));
    let scale = (height / 165.0).clamp(0.70, 1.06);
    let center = rect.center();
    folder_art(p, center - Vec2::new(0.0, 26.0), scale, picked);
    let title = if dragging {
        tr(zh, "松开以选择文件夹", "Drop to select this folder")
    } else if picked {
        tr(
            zh,
            "已选择备份文件夹，点击更换",
            "Folder selected. Click to change",
        )
    } else {
        tr(
            zh,
            "拖入备份文件夹，或点击选择",
            "Drop a backup folder here or click to browse",
        )
    };
    p.text(
        center + Vec2::new(0.0, 22.0 * scale + OPTICAL_TEXT_OFFSET_Y),
        Align2::CENTER_CENTER,
        title,
        bold(16.0),
        if hot { ACCENT_DARK } else { TEXT },
    );
    let hint = if picked {
        path
    } else {
        tr(
            zh,
            "支持 Codex_backup、backup、Codex 和 .codex 文件夹",
            "Supports Codex_backup, backup, Codex and .codex folders",
        )
    };
    let galley = p.layout_no_wrap(
        hint.to_owned(),
        FontId::proportional(13.0),
        if picked { ACCENT_DARK } else { MUTED },
    );
    let width = galley.size().x;
    let offset = Vec2::new(
        -width * 0.5,
        22.0 * scale + 24.0 + OPTICAL_TEXT_OFFSET_Y - galley.size().y * 0.5,
    );
    let clip = rect.shrink(10.0).intersect(p.clip_rect());
    p.with_clip_rect(clip)
        .galley(center + offset, galley, MUTED);
    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
    if picked {
        r.on_hover_text(path).clicked()
    } else {
        r.clicked()
    }
}

// Vector artwork stays crisp when the desktop scale factor changes.
fn folder_art(p: &egui::Painter, center: Pos2, scale: f32, selected: bool) {
    let point = |x: f32, y: f32| center + Vec2::new(x, y) * scale;
    let rect =
        |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(point(x, y), Vec2::new(w, h) * scale);
    let light = Color32::from_rgb(164, 220, 207);
    p.circle_filled(point(0.0, 1.0), 36.0 * scale, ACTIVE);
    for (x, y, r) in [
        (48.0, -8.0, 2.8),
        (-46.0, 12.0, 2.5),
        (-33.0, -23.0, 1.8),
        (38.0, 20.0, 1.6),
    ] {
        p.circle_filled(point(x, y), r * scale, light);
    }
    for (x, y) in [(-50.0, -9.0), (33.0, -24.0)] {
        p.line_segment(
            [point(x - 3.5, y), point(x + 3.5, y)],
            Stroke::new(1.6_f32, light),
        );
        p.line_segment(
            [point(x, y - 3.5), point(x, y + 3.5)],
            Stroke::new(1.6_f32, light),
        );
    }
    p.rect_filled(rect(-30.0, -20.0, 25.0, 16.0), 5.0, ACCENT_DARK);
    p.rect_filled(rect(-30.0, -14.0, 59.0, 37.0), 5.0, ACCENT_DARK);
    p.rect(
        rect(-19.0, -24.0, 39.0, 40.0),
        4.0,
        SURFACE,
        Stroke::new(1.0_f32, light),
        StrokeKind::Inside,
    );
    for y in [-15.0, -9.0] {
        p.rect_filled(
            rect(-11.0, y, if y < -10.0 { 21.0 } else { 14.0 }, 2.7),
            1.5,
            light,
        );
    }
    let green = Color32::from_rgb(41, 165, 144);
    p.rect_filled(rect(-30.0, -2.0, 62.0, 26.0), 5.0, green);
    p.rect_filled(
        rect(-25.0, 1.0, 52.0, 1.0),
        1.0,
        Color32::from_white_alpha(65),
    );
    let badge = point(24.0, 17.0);
    p.circle_filled(badge, 13.0 * scale, SURFACE);
    p.circle_filled(badge, 10.8 * scale, ACCENT_DARK);
    paint_line_icon(
        p,
        Rect::from_center_size(badge, Vec2::splat(13.5 * scale)),
        if selected {
            LineIcon::Check
        } else {
            LineIcon::Import
        },
        SURFACE,
    );
}
