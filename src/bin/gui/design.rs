//! Shared layout and controls for the desktop interface.
use super::*;

pub(super) const ACCENT: Color32 = Color32::from_rgb(10, 120, 108);
pub(super) const ACCENT_DARK: Color32 = Color32::from_rgb(7, 94, 85);
pub(super) const TEXT: Color32 = Color32::from_rgb(29, 43, 53);
pub(super) const MUTED: Color32 = Color32::from_rgb(91, 108, 122);
pub(super) const BORDER: Color32 = Color32::from_rgb(218, 226, 230);
pub(super) const SURFACE: Color32 = Color32::WHITE;
pub(super) const BACKGROUND: Color32 = Color32::from_rgb(245, 248, 249);
pub(super) const SUBTLE: Color32 = Color32::from_rgb(239, 243, 246);
pub(super) const ACTIVE: Color32 = Color32::from_rgb(222, 244, 238);
pub(super) const TINT: Color32 = Color32::from_rgb(240, 250, 247);
pub(super) const WARNING: Color32 = Color32::from_rgb(157, 89, 13);
pub(super) const DANGER: Color32 = Color32::from_rgb(180, 60, 55);

pub(super) fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("heading".into()))
}

pub(super) fn heading(text: &str, size: f32) -> RichText {
    RichText::new(text).font(bold(size)).color(TEXT)
}

pub(super) fn focus_ring(ui: &egui::Ui, response: &egui::Response) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(2.0),
            9.0,
            Stroke::new(1.5_f32, ACCENT),
            StrokeKind::Outside,
        );
    }
}

pub(super) fn panel() -> egui::Frame {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(14.0)
}

pub(super) fn divider(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0_f32, BORDER),
    );
}

pub(super) fn link_button(
    ui: &mut egui::Ui,
    icon: Option<LineIcon>,
    label: &str,
) -> egui::Response {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), FontId::proportional(13.0), ACCENT);
    let padding = if icon.is_some() { 22.0 } else { 0.0 };
    let (rect, r) = ui.allocate_exact_size(
        Vec2::new(galley.size().x + padding + 8.0, 27.0),
        Sense::click(),
    );
    if r.hovered() {
        ui.painter().rect_filled(rect, 6.0, TINT);
    }
    focus_ring(ui, &r);
    if let Some(icon) = icon {
        paint_line_icon(
            ui.painter(),
            Rect::from_center_size(rect.left_center() + Vec2::new(12.0, 0.0), Vec2::splat(16.0)),
            icon,
            ACCENT,
        );
    }
    let offset = Vec2::new(
        4.0 + padding,
        -galley.size().y / 2.0 + OPTICAL_TEXT_OFFSET_Y,
    );
    ui.painter()
        .galley(rect.left_center() + offset, galley, ACCENT);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(super) fn title_row(
    ui: &mut egui::Ui,
    title: &str,
    subtitle: &str,
    right: impl FnOnce(&mut egui::Ui),
) {
    ui.horizontal(|ui| {
        ui.label(heading(title, 26.0));
        ui.with_layout(Layout::right_to_left(Align::Center), right);
    });
    ui.label(RichText::new(subtitle).size(13.5).color(MUTED));
    ui.add_space(if ui.available_height() < 490.0 {
        6.0
    } else {
        14.0
    });
}

// Keep fixed controls and metadata outside the text column, even for long paths.
pub(super) fn truncated(
    ui: &mut egui::Ui,
    text: &str,
    size: f32,
    color: Color32,
) -> egui::Response {
    ui.add(egui::Label::new(RichText::new(text).size(size).color(color)).truncate())
        .on_hover_text(text)
}

pub(super) fn text_field(
    ui: &mut egui::Ui,
    value: &mut String,
    hint: &str,
    icon: LineIcon,
    width: f32,
) -> egui::Response {
    let width = width.max(60.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 36.0), Sense::hover());
    ui.painter().rect_filled(rect, 8.0, SURFACE);
    let bg = ui.painter().add(egui::Shape::Noop);
    let clear = matches!(icon, LineIcon::Search) && !value.is_empty();
    let mut input_rect = rect.shrink2(Vec2::new(10.0, 0.0));
    input_rect.min.x += 24.0;
    if clear {
        input_rect.max.x -= 21.0;
    }
    let mut editor = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(input_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let mut response = editor.add(
        egui::TextEdit::singleline(value)
            .font(FontId::proportional(13.5))
            .frame(false)
            .margin(0.0)
            .hint_text(RichText::new(hint).color(MUTED))
            .vertical_align(Align::Center)
            .desired_width(input_rect.width())
            .min_size(input_rect.size()),
    );
    let focused = response.has_focus();
    let stroke = if focused {
        Stroke::new(1.5_f32, ACCENT)
    } else {
        Stroke::new(1.0_f32, if response.hovered() { MUTED } else { BORDER })
    };
    ui.painter().set(
        bg,
        egui::Shape::rect_stroke(rect, 8.0, stroke, StrokeKind::Inside),
    );
    paint_line_icon(
        ui.painter(),
        Rect::from_center_size(rect.left_center() + Vec2::new(18.0, 0.0), Vec2::splat(17.0)),
        icon,
        if focused { ACCENT } else { MUTED },
    );
    if clear {
        let close = Rect::from_center_size(
            rect.right_center() - Vec2::new(16.0, 0.0),
            Vec2::splat(22.0),
        );
        let r = ui
            .interact(close, response.id.with("clear"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        paint_line_icon(
            ui.painter(),
            close.shrink(4.0),
            LineIcon::Close,
            if r.hovered() { ACCENT } else { MUTED },
        );
        if r.clicked() {
            value.clear();
            response.request_focus();
            response.mark_changed();
        }
    }
    if !focused && !value.is_empty() {
        response = response.on_hover_text(value.as_str());
    }
    response
}

pub(super) fn pick_folder(value: &mut String) -> bool {
    if let Some(path) = rfd::FileDialog::new().pick_folder() {
        *value = path.to_string_lossy().into_owned();
        true
    } else {
        false
    }
}

pub(super) fn folder_field(ui: &mut egui::Ui, value: &mut String, hint: &str, zh: bool) -> bool {
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), 36.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            let mut changed = false;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if secondary_button(ui, None, tr(zh, "浏览…", "Browse…")).clicked() {
                    changed = pick_folder(value);
                }
                // The editor always lays out left to right, including in a right-aligned toolbar.
                let width = ui.available_width();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    changed |= text_field(ui, value, hint, LineIcon::Folder, width).changed();
                });
            });
            changed
        },
    )
    .inner
}

pub(super) fn directory_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut String,
    hint: &str,
    zh: bool,
) -> bool {
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), 36.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            let (rect, _) = ui.allocate_exact_size(
                Vec2::new(if zh { 78.0 } else { 104.0 }, 36.0),
                Sense::hover(),
            );
            ui.painter().text(
                rect.left_center() + Vec2::new(0.0, OPTICAL_TEXT_OFFSET_Y),
                Align2::LEFT_CENTER,
                label,
                bold(13.0),
                TEXT,
            );
            folder_field(ui, value, hint, zh)
        },
    )
    .inner
}

pub(super) fn blank_state(ui: &mut egui::Ui, icon: LineIcon, message: &str) {
    ui.add_space((ui.available_height() * 0.22).clamp(0.0, 88.0));
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(46.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 23.0, ACTIVE);
        paint_line_icon(ui.painter(), rect.shrink(11.0), icon, ACCENT);
        ui.add_space(3.0);
        ui.label(RichText::new(message).color(MUTED).size(14.0));
    });
}

pub(super) fn list_area(ui: &mut egui::Ui, id: &str, content: impl FnOnce(&mut egui::Ui)) {
    let height = (ui.available_height() - 76.0).max(65.0);
    egui::ScrollArea::vertical()
        .id_salt(id)
        .max_height(height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_width(ui.available_width() - 6.0);
            content(ui);
        });
    ui.add_space(6.0);
}
