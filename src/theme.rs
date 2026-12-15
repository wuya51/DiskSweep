//! 视觉系统：浅色卡片式界面、统一字号与间距、自绘控件。
//!
//! 所有尺寸都在这里集中定义，避免各页面各写一套导致边框对不齐。
#![cfg(target_os = "windows")]

use egui::{
    Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Label, Margin,
    Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2,
};

// 字号阶梯（px）
pub const F_HEAD: f32 = 13.5;
pub const F_BODY: f32 = 12.5;
pub const F_TINY: f32 = 10.0;

// 间距阶梯
pub const PAD_CARD: f32 = 14.0;

pub struct Theme {
    pub text: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub ok: Color32,
    pub ok_soft: Color32,
    pub warn: Color32,
    pub warn_soft: Color32,
    /// 黄色：不支持回收站这类「换个删除方式即可」的失败（区别于橙色的权限/空间问题）
    pub caution: Color32,
    pub bad: Color32,
    pub bad_soft: Color32,
    pub surface: Color32,
    pub sunken: Color32,
    pub border: Color32,
    pub line: Color32,
    pub bg: Color32,
}

pub fn theme() -> Theme {
    Theme {
        text: Color32::from_rgb(24, 32, 48),
        muted: Color32::from_rgb(104, 118, 140),
        faint: Color32::from_rgb(150, 162, 180),
        accent: Color32::from_rgb(37, 99, 235),
        accent_soft: Color32::from_rgb(229, 239, 255),
        ok: Color32::from_rgb(15, 122, 84),
        ok_soft: Color32::from_rgb(224, 245, 234),
        warn: Color32::from_rgb(166, 101, 8),
        warn_soft: Color32::from_rgb(253, 242, 219),
        caution: Color32::from_rgb(176, 124, 0),
        bad: Color32::from_rgb(193, 44, 44),
        bad_soft: Color32::from_rgb(253, 233, 233),
        surface: Color32::from_rgb(255, 255, 255),
        sunken: Color32::from_rgb(244, 247, 252),
        border: Color32::from_rgb(219, 227, 240),
        line: Color32::from_rgb(229, 235, 245),
        bg: Color32::from_rgb(243, 246, 251),
    }
}

pub fn configure(cc: &eframe::CreationContext<'_>) {
    // 中文字体：优先微软雅黑
    let mut fonts = FontDefinitions::default();
    for path in [
        "C:\\Windows\\Fonts\\msyh.ttc",
        "C:\\Windows\\Fonts\\msyh.ttf",
        "C:\\Windows\\Fonts\\simhei.ttf",
    ] {
        if !std::path::Path::new(path).exists() {
            continue;
        }
        if let Ok(data) = std::fs::read(path) {
            if data.is_empty() {
                continue;
            }
            fonts.font_data.insert("cjk".into(), FontData::from_owned(data).into());
            for family in [FontFamily::Proportional, FontFamily::Monospace] {
                fonts.families.entry(family).or_default().insert(0, "cjk".into());
            }
            break;
        }
    }
    cc.egui_ctx.set_fonts(fonts);

    let mut style = (*cc.egui_ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 7.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.spacing.scroll.bar_width = 7.0;
    style.spacing.scroll.floating = false;
    style.visuals.panel_fill = theme().bg;
    style.visuals.window_fill = theme().surface;
    style.visuals.extreme_bg_color = theme().sunken;
    style.visuals.override_text_color = None;
    style.visuals.selection.bg_fill = theme().accent_soft;
    style.visuals.selection.stroke = Stroke::new(1.0_f32, theme().accent);
    cc.egui_ctx.set_style(style);
}

// ── 卡片 ────────────────────────────────────────────────────────────────

fn panel(ui: &mut Ui, t: &Theme, fill: Color32, inner: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, t.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(PAD_CARD as i8, 12))
        .show(ui, inner);
}

/// 内容自适应宽度。用于一行里并排的多张卡片。
pub fn card(ui: &mut Ui, t: &Theme, inner: impl FnOnce(&mut Ui)) {
    panel(ui, t, t.surface, inner);
}

pub fn card_tint(ui: &mut Ui, t: &Theme, fill: Color32, inner: impl FnOnce(&mut Ui)) {
    panel(ui, t, fill, inner);
}

/// 满宽卡片：左右边界都对齐到页面可用宽度。用于上下堆叠的单张卡片。
pub fn card_full(ui: &mut Ui, t: &Theme, inner: impl FnOnce(&mut Ui)) {
    let w = ui.available_width() - 2.0 * PAD_CARD - 2.0;
    panel(ui, t, t.surface, |ui| {
        ui.set_width(w);
        inner(ui);
    });
}

pub fn card_tint_full(ui: &mut Ui, t: &Theme, fill: Color32, inner: impl FnOnce(&mut Ui)) {
    let w = ui.available_width() - 2.0 * PAD_CARD - 2.0;
    panel(ui, t, fill, |ui| {
        ui.set_width(w);
        inner(ui);
    });
}

// ── 文字 ────────────────────────────────────────────────────────────────

pub fn head(ui: &mut Ui, t: &Theme, s: &str) {
    // 显式 wrap：窄窗口下长文本换行，不把卡片宽度撑破
    ui.add(Label::new(RichText::new(s).size(F_HEAD).strong().color(t.text)).wrap());
}

pub fn tiny(ui: &mut Ui, t: &Theme, s: &str) {
    ui.add(Label::new(RichText::new(s).size(F_TINY).color(t.faint)).wrap());
}

// ── 徽章 ────────────────────────────────────────────────────────────────

pub fn chip(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) -> Response {
    let galley = ui.painter().layout_no_wrap(
        text.to_string(),
        FontId::proportional(10.0),
        fg,
    );
    let w = galley.size().x + 12.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 17.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(5), bg);
    p.text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(10.0), fg);
    resp
}

// ── 按钮 ────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq)]
pub enum Btn {
    Primary,
    Ghost,
    Danger,
    Subtle,
}

/// 自绘按钮：宽高由文字实测，垂直居中，悬停有明确反馈。
pub fn button(ui: &mut Ui, t: &Theme, label: &str, kind: Btn, enabled: bool) -> Response {
    let (h, pad, size) = match kind {
        Btn::Primary => (34.0, 20.0, 12.5),
        Btn::Danger => (30.0, 16.0, 12.0),
        Btn::Ghost => (30.0, 16.0, 12.0),
        Btn::Subtle => (22.0, 10.0, 10.5),
    };
    let fg = match kind {
        Btn::Primary => Color32::WHITE,
        Btn::Danger => t.bad,
        Btn::Ghost => t.text,
        Btn::Subtle => t.muted,
    };
    let fg = if enabled { fg } else { t.faint };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), FontId::proportional(size), fg);
    let w = galley.size().x + pad * 2.0;
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), sense);
    let hot = enabled && resp.hovered();

    let (bg, stroke) = if !enabled {
        (
            Color32::from_rgb(245, 247, 251),
            Color32::from_rgb(228, 233, 242),
        )
    } else {
        match kind {
            Btn::Primary => (
                if hot {
                    Color32::from_rgb(30, 84, 210)
                } else {
                    t.accent
                },
                Color32::TRANSPARENT,
            ),
            Btn::Danger => (
                if hot { t.bad_soft } else { t.surface },
                if hot { t.bad } else { Color32::from_rgb(238, 205, 205) },
            ),
            Btn::Ghost => (
                if hot { t.accent_soft } else { t.surface },
                if hot { t.accent } else { t.border },
            ),
            Btn::Subtle => (
                if hot { t.sunken } else { Color32::TRANSPARENT },
                Color32::TRANSPARENT,
            ),
        }
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(7), bg);
    if stroke != Color32::TRANSPARENT {
        p.rect_stroke(rect, CornerRadius::same(7), Stroke::new(1.0_f32, stroke), StrokeKind::Inside);
    }
    p.text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(size), fg);
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

// ── 导航 ────────────────────────────────────────────────────────────────

pub fn nav(ui: &mut Ui, t: &Theme, kind: IconKind, label: &str, selected: bool, width: f32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::click());
    let hot = resp.hovered();
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, CornerRadius::same(8), t.accent_soft);
    } else if hot {
        p.rect_filled(rect, CornerRadius::same(8), t.sunken);
    }
    let fg = if selected { t.accent } else if hot { t.text } else { t.muted };
    let icon_rect = Rect::from_center_size(
        egui::pos2(rect.left() + 18.0, rect.center().y),
        Vec2::splat(16.0),
    );
    draw_icon(p, icon_rect, kind, fg);
    p.text(
        egui::pos2(rect.left() + 34.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(F_BODY),
        fg,
    );
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

#[derive(Clone, Copy)]
pub enum IconKind {
    Overview,
    Clean,
    Folder,
    Dupes,
    Orphan,
}

fn draw_icon(p: &egui::Painter, r: Rect, kind: IconKind, color: Color32) {
    let s = Stroke::new(1.7_f32, color);
    match kind {
        IconKind::Overview => {
            let g = 2.0;
            let w = (r.width() - g) / 2.0;
            for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let rect = Rect::from_min_size(
                    egui::pos2(r.left() + i as f32 * (w + g), r.top() + j as f32 * (w + g)),
                    Vec2::splat(w),
                );
                p.rect(
                    rect,
                    CornerRadius::same(2),
                    Color32::TRANSPARENT,
                    Stroke::new(1.6_f32, color),
                    StrokeKind::Inside,
                );
            }
        }
        IconKind::Clean => {
            p.circle_stroke(r.center(), r.width() * 0.34, s);
            let a = egui::pos2(r.left() + r.width() * 0.30, r.bottom() - 2.0);
            let b = egui::pos2(r.right() - 1.0, r.top() + 2.0);
            p.line_segment([a, b], Stroke::new(1.8_f32, color));
        }
        IconKind::Folder => {
            let body = Rect::from_min_max(
                egui::pos2(r.left(), r.top() + r.height() * 0.22),
                egui::pos2(r.right(), r.bottom() - 1.0),
            );
            p.rect(
                body,
                CornerRadius::same(2),
                Color32::TRANSPARENT,
                Stroke::new(1.6_f32, color),
                StrokeKind::Inside,
            );
            p.line_segment(
                [
                    egui::pos2(r.left() + 1.0, r.top() + r.height() * 0.22),
                    egui::pos2(r.left() + r.width() * 0.42, r.top() + 2.0),
                ],
                Stroke::new(1.6_f32, color),
            );
            p.line_segment(
                [
                    egui::pos2(r.left() + r.width() * 0.42, r.top() + 2.0),
                    egui::pos2(r.right() - 2.0, r.top() + 2.0),
                ],
                Stroke::new(1.6_f32, color),
            );
        }
        IconKind::Dupes => {
            // 两张叠放的纸，表示"重复"
            let a = Rect::from_min_size(
                egui::pos2(r.left() + 1.0, r.top() + 2.0),
                Vec2::splat(r.width() * 0.62),
            );
            let b = Rect::from_min_size(
                egui::pos2(r.left() + r.width() * 0.30, r.top() + r.height() * 0.28),
                Vec2::splat(r.width() * 0.62),
            );
            p.rect(a, CornerRadius::same(2), Color32::TRANSPARENT, Stroke::new(1.5_f32, color), StrokeKind::Inside);
            p.rect(b, CornerRadius::same(2), Color32::TRANSPARENT, Stroke::new(1.5_f32, color), StrokeKind::Inside);
        }
        IconKind::Orphan => {
            p.circle_stroke(r.center(), r.width() * 0.36, s);
            p.circle_filled(
                egui::pos2(r.center().x, r.bottom() - 3.0),
                r.width() * 0.10,
                color,
            );
            p.line_segment(
                [
                    egui::pos2(r.center().x + 1.0, r.center().y - 1.0),
                    egui::pos2(r.center().x + 1.0, r.center().y - r.width() * 0.20),
                ],
                Stroke::new(1.6_f32, color),
            );
        }
    }
}

// ── 进度条 ──────────────────────────────────────────────────────────────

pub fn bar(ui: &mut Ui, ratio: f32, fill: Color32, bg: Color32, h: f32, w: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same((h / 2.0) as u8), bg);
    let ratio = ratio.clamp(0.0, 1.0);
    if ratio > 0.001 {
        let mut fg = rect;
        fg.set_width((rect.width() * ratio).max(h));
        p.rect_filled(fg, CornerRadius::same((h / 2.0) as u8), fill);
    }
    resp
}

/// 小巧的自绘复选框
pub fn checkbox(ui: &mut Ui, t: &Theme, checked: bool) -> bool {
    let side = 15.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    let p = ui.painter();
    let bg = if checked { t.accent } else { t.surface };
    let stroke = if checked { t.accent } else { t.border };
    p.rect_filled(rect, CornerRadius::same(4), bg);
    p.rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0_f32, stroke), StrokeKind::Inside);
    if checked {
        let a = egui::pos2(rect.left() + 3.5, rect.center().y);
        let b = egui::pos2(rect.center().x - 0.5, rect.bottom() - 3.5);
        let c = egui::pos2(rect.right() - 3.0, rect.top() + 3.5);
        p.line_segment([a, b], Stroke::new(1.8_f32, Color32::WHITE));
        p.line_segment([b, c], Stroke::new(1.8_f32, Color32::WHITE));
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

/// 开关（比 Checkbox 更适合"设置项"的语境）
pub fn toggle(ui: &mut Ui, t: &Theme, on: &mut bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(34.0, 19.0), Sense::click());
    let p = ui.painter();
    let bg = if *on {
        t.accent
    } else {
        Color32::from_rgb(205, 214, 228)
    };
    p.rect_filled(rect, CornerRadius::same(9), bg);
    let cx = if *on { rect.right() - 9.5 } else { rect.left() + 9.5 };
    p.circle_filled(egui::pos2(cx, rect.center().y), 7.0, Color32::WHITE);
    if resp.clicked() {
        *on = !*on;
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// 水平分隔线（比 egui 自带 separator 更贴合卡片）
pub fn hr(ui: &mut Ui, t: &Theme) {
    ui.add_space(2.0);
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::hover());
    ui.painter()
        .hline(rect.x_range(), rect.center().y, Stroke::new(1.0_f32, t.line));
    ui.add_space(2.0);
}

// ── 动态进度 ────────────────────────────────────────────────────────────

/// 确定进度条：带一个随进度末端脉动的亮点，忙时每帧重绘即可看到流动感。
pub fn progress(ui: &mut Ui, t: &Theme, ratio: f32, w: f32, h: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same((h / 2.0) as u8), t.sunken);
    let ratio = ratio.clamp(0.0, 1.0);
    if ratio > 0.0 {
        let mut fg = rect;
        fg.set_width((rect.width() * ratio).max(h));
        p.rect_filled(fg, CornerRadius::same((h / 2.0) as u8), t.accent);
        // 末端脉冲亮点
        let time = ui.ctx().input(|i| i.time) as f32;
        let pulse = 0.5 + 0.5 * (time * 5.0).sin();
        let head_x = fg.right() - h * 0.5;
        p.circle_filled(
            egui::pos2(head_x, rect.center().y),
            h * 0.30 * (0.85 + 0.15 * pulse),
            Color32::WHITE,
        );
    }
}

/// 不确定进度条：一段高光循环往返，用于无法给出精确百分比的扫描过程。
pub fn busy_bar(ui: &mut Ui, t: &Theme, w: f32, h: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same((h / 2.0) as u8), t.sunken);
    let time = ui.ctx().input(|i| i.time) as f32;
    let seg = (rect.width() * 0.3).max(h);
    let loop_t = (time * 0.65) % 1.0;
    let x = rect.left() - seg + loop_t * (rect.width() + seg);
    let mut hi = Rect::from_min_size(egui::pos2(x, rect.top()), Vec2::new(seg, h)).intersect(rect);
    if hi.width() > 0.0 {
        hi.set_width(hi.width().max(h));
        p.rect_filled(hi, CornerRadius::same((h / 2.0) as u8), t.accent);
    }
}

/// 「进行中」按钮：蓝底白字 + 旋转弧线 spinner，明确表达正在忙，文字不被调暗。
pub fn busy_button(ui: &mut Ui, t: &Theme, label: &str) -> Response {
    let h = 34.0;
    let size = 12.5;
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), FontId::proportional(size), Color32::WHITE);
    let spin_w = 24.0;
    let w = galley.size().x + 18.0 * 2.0 + spin_w;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(7), t.accent);

    // 旋转弧线（依赖忙时的 request_repaint 持续重绘）
    let time = ui.ctx().input(|i| i.time) as f32;
    let c = egui::pos2(rect.left() + 18.0, rect.center().y);
    let a0 = time * 3.4;
    let r = 6.0;
    // 用折线近似一段旋转弧（egui 0.31 的 Painter 没有 arc 方法）
    let span = std::f32::consts::PI * 1.35;
    let steps = 16;
    let pts: Vec<egui::Pos2> = (0..=steps)
        .map(|k| {
            let a = a0 + span * k as f32 / steps as f32;
            egui::pos2(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect();
    for w in pts.windows(2) {
        p.line_segment([w[0], w[1]], Stroke::new(2.2_f32, Color32::WHITE));
    }

    p.text(
        egui::pos2(rect.left() + 18.0 + spin_w, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(size),
        Color32::WHITE,
    );
    resp
}

