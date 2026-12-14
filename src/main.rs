//! DiskSweep —— Windows 11 C 盘空间清扫
//!
//! 单文件、免安装、用完即走：打开即扫，勾选即清，不常驻、不联网、不改系统设置。
#![cfg_attr(not(target_os = "windows"), allow(unused))]
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "windows")]
mod clean;
#[cfg(target_os = "windows")]
mod dirs;
#[cfg(target_os = "windows")]
mod fsx;
#[cfg(target_os = "windows")]
mod orphans;
#[cfg(target_os = "windows")]
mod reg;
#[cfg(target_os = "windows")]
mod rules;
#[cfg(target_os = "windows")]
mod scan;
#[cfg(target_os = "windows")]
mod theme;
#[cfg(target_os = "windows")]
mod verinfo;
#[cfg(target_os = "windows")]
mod winapi;

#[cfg(target_os = "windows")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "windows")]
use std::sync::mpsc::Receiver;
#[cfg(target_os = "windows")]
use std::sync::Arc;

#[cfg(target_os = "windows")]
use eframe::egui;
#[cfg(target_os = "windows")]
use egui::{Align, Align2, Color32, CornerRadius, FontId, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

#[cfg(target_os = "windows")]
use theme::*;

#[cfg(target_os = "windows")]
const VERSION: &str = "1.0.0";
#[cfg(target_os = "windows")]
const REPO: &str = "https://github.com/wuya51/DiskSweep";
#[cfg(target_os = "windows")]
const DIRLINK: &str = "https://github.com/wuya51/dirlink/releases";

// ── 状态 ────────────────────────────────────────────────────────────────

#[cfg(target_os = "windows")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Overview,
    Clean,
    Big,
    Orphan,
    About,
}

#[cfg(target_os = "windows")]
#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Size,
    Name,
}

#[cfg(target_os = "windows")]
struct App {
    page: Page,
    drives: Vec<winapi::Drive>,
    sys_big: Vec<scan::BigSystem>,

    // 清理页
    items: Vec<Option<scan::Item>>,
    checked: Vec<bool>,
    touched: Vec<bool>,
    expanded: Vec<usize>,
    scan_rx: Option<Receiver<scan::Msg>>,
    scan_cancel: Option<Arc<AtomicBool>>,
    scanning: bool,
    scanned_once: bool,
    trash: bool,
    clean_rx: Option<Receiver<clean::Msg>>,
    cleaning: bool,
    cleaning_name: String,
    last_report: Option<Vec<clean::Outcome>>,

    // 大文件页
    dir_root: String,
    dir_rx: Option<Receiver<dirs::Msg>>,
    dir_cancel: Option<Arc<AtomicBool>>,
    dir_scanning: bool,
    dir_progress: (u64, u64, String),
    big_dirs: Vec<dirs::BigDir>,
    big_files: Vec<dirs::BigFile>,
    dir_sort: Sort,
    show_only_migratable: bool,

    // 残留页
    orph_rx: Option<Receiver<orphans::Msg>>,
    orph_cancel: Option<Arc<AtomicBool>>,
    orph_scanning: bool,
    orph_list: Vec<orphans::Orphan>,
    orph_checked: Vec<bool>,
    include_user_data: bool,
    orph_scanned: bool,
    /// 残留页最近一次「移入回收站」的结果，就地显示，避免用户不知道做没做
    orph_action: Option<(bool, String)>,

    // 通用
    toast: String,
    toast_at: f64,
    toast_ok: bool,
    admin: bool,
    backdrop_done: bool,
    confirm: bool,
    focus_scroll: bool,
    /// 测试/自动化用：启动后自动执行一次默认清理
    auto_clean: bool,
    auto_done: bool,
}

#[cfg(target_os = "windows")]
impl App {
    fn new() -> Self {
        let n = rules::RULES.len();
        let admin = winapi::is_admin();
        // 便于截图与快速直达：--clean / --big / --orphan / --about
        let args: Vec<String> = std::env::args().collect();
        let start_page = if args.iter().any(|a| a == "--clean") {
            Page::Clean
        } else if args.iter().any(|a| a == "--big") {
            Page::Big
        } else if args.iter().any(|a| a == "--orphan") {
            Page::Orphan
        } else if args.iter().any(|a| a == "--about") {
            Page::About
        } else {
            Page::Overview
        };
        let mut app = Self {
            page: start_page,
            drives: winapi::fixed_drives(),
            sys_big: scan::system_big_files(&AtomicBool::new(false)),
            items: vec![None; n],
            checked: vec![false; n],
            touched: vec![false; n],
            expanded: Vec::new(),
            scan_rx: None,
            scan_cancel: None,
            scanning: false,
            scanned_once: false,
            trash: false,
            clean_rx: None,
            cleaning: false,
            cleaning_name: String::new(),
            last_report: None,
            dir_root: "C:\\".into(),
            dir_rx: None,
            dir_cancel: None,
            dir_scanning: false,
            dir_progress: (0, 0, String::new()),
            big_dirs: Vec::new(),
            big_files: Vec::new(),
            dir_sort: Sort::Size,
            show_only_migratable: false,
            orph_rx: None,
            orph_cancel: None,
            orph_scanning: false,
            orph_list: Vec::new(),
            orph_checked: Vec::new(),
            include_user_data: true,
            orph_scanned: false,
            orph_action: None,
            toast: String::new(),
            toast_at: 0.0,
            toast_ok: true,
            admin,
            backdrop_done: false,
            confirm: false,
            focus_scroll: false,
            auto_clean: std::env::args().any(|a| a == "--auto-clean"),
            auto_done: false,
        };
        app.start_scan();
        if start_page == Page::Big {
            app.start_dir_scan();
        } else if start_page == Page::Orphan {
            app.start_orphan_scan();
        }
        app
    }

    fn say(&mut self, s: impl Into<String>, ok: bool) {
        self.toast = s.into();
        self.toast_ok = ok;
        self.toast_at = 0.0; // 由 update 填真实时间
    }

    // ── 扫描调度 ──────────────────────────────────────────────���────────
    fn start_scan(&mut self) {
        if self.scanning {
            return;
        }
        if let Some(c) = &self.scan_cancel {
            c.store(true, Ordering::Relaxed);
        }
        let (rx, cancel) = scan::spawn_scan();
        self.scan_rx = Some(rx);
        self.scan_cancel = Some(cancel);
        self.scanning = true;
        self.items = vec![None; rules::RULES.len()];
    }

    fn poll_scan(&mut self) {
        let mut done = false;
        if let Some(rx) = &self.scan_rx {
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    scan::Msg::Item(item) => {
                        let idx = item.idx;
                        let default_on = item.rule.default_on;
                        let exists = item.exists();
                        let is_recycle = item.rule.id == "recycle-bin";
                        self.items[idx] = Some(item);
                        if !self.touched[idx] {
                            self.checked[idx] = default_on && (exists || is_recycle);
                        }
                    }
                    scan::Msg::Done(_) => done = true,
                }
            }
        }
        if done {
            self.scanning = false;
            self.scanned_once = true;
            // 通道关闭后残留的 None 视为不存在
            for (i, slot) in self.items.iter().enumerate() {
                if slot.is_none() {
                    self.checked[i] = false;
                }
            }
            self.sys_big = scan::system_big_files(&AtomicBool::new(false));
            self.drives = winapi::fixed_drives();
        }
    }

    // ── 清理执行 ───────────────────────────────────────────────────────
    fn start_clean(&mut self) {
        let picked: Vec<scan::Item> = (0..self.items.len())
            .filter(|&i| self.checked.get(i).copied().unwrap_or(false))
            .filter_map(|i| self.items[i].clone())
            .filter(|it| it.exists() || it.rule.id == "recycle-bin")
            .collect();
        if picked.is_empty() {
            self.say("没有勾选任何项目", false);
            return;
        }
        if self.cleaning {
            return;
        }
        let (rx, _cancel) = clean::spawn_clean(picked, clean::Opts { trash: self.trash });
        self.clean_rx = Some(rx);
        self.cleaning = true;
        self.cleaning_name.clear();
        self.last_report = None;
        self.confirm = false;
    }

    fn poll_clean(&mut self) {
        let mut finished: Option<Vec<clean::Outcome>> = None;
        if let Some(rx) = &self.clean_rx {
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    clean::Msg::Begin(idx) => {
                        self.cleaning_name = rules::RULES[idx].name.to_string();
                    }
                    clean::Msg::Finished(list) => finished = Some(list),
                }
            }
        }
        if let Some(list) = finished {
            let total: u64 = list.iter().map(|o| o.freed).sum();
            let failed: u64 = list.iter().filter(|o| o.failed > 0).count() as u64;
            self.cleaning = false;
            self.clean_rx = None;
            self.cleaning_name.clear();
            self.last_report = Some(list);
            self.drives = winapi::fixed_drives();
            if failed > 0 {
                self.say(
                    format!("已释放 {}，{} 项有文件被占用", fsx::human_size(total), failed),
                    failed == 0,
                );
            } else {
                self.say(format!("已释放 {}", fsx::human_size(total)), true);
            }
            // 重扫一遍，数字才是真实的
            self.scanning = false;
            self.start_scan();
        }
    }

    // ── 大文件扫描 ─────────────────────────────────────────────────────
    fn start_dir_scan(&mut self) {
        if self.dir_scanning {
            return;
        }
        if let Some(c) = &self.dir_cancel {
            c.store(true, Ordering::Relaxed);
        }
        self.big_dirs.clear();
        self.big_files.clear();
        self.dir_progress = (0, 0, String::new());
        let (rx, cancel) = dirs::spawn_scan(self.dir_root.clone());
        self.dir_rx = Some(rx);
        self.dir_cancel = Some(cancel);
        self.dir_scanning = true;
    }

    fn poll_dirs(&mut self) {
        let mut done = false;
        if let Some(rx) = &self.dir_rx {
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    dirs::Msg::Progress(f, b, cur) => {
                        self.dir_progress = (f, b, cur);
                    }
                    dirs::Msg::Dir(d) => self.big_dirs.push(d),
                    dirs::Msg::File(f) => self.big_files.push(f),
                    dirs::Msg::Done(_) => done = true,
                }
            }
        }
        if done {
            self.dir_scanning = false;
            self.big_dirs.sort_by(|a, b| b.bytes.cmp(&a.bytes));
            self.big_dirs.truncate(120);
            self.big_files.sort_by(|a, b| b.bytes.cmp(&a.bytes));
            self.big_files.truncate(150);
        }
    }

    // ── 残留扫描 ───────────────────────────────────────────────────────
    fn start_orphan_scan(&mut self) {
        if self.orph_scanning {
            return;
        }
        if let Some(c) = &self.orph_cancel {
            c.store(true, Ordering::Relaxed);
        }
        self.orph_list.clear();
        self.orph_checked.clear();
        self.orph_action = None;
        let (rx, cancel) = orphans::spawn_scan(self.include_user_data);
        self.orph_rx = Some(rx);
        self.orph_cancel = Some(cancel);
        self.orph_scanning = true;
    }

    fn poll_orphans(&mut self) {
        let mut closed = false;
        if let Some(rx) = &self.orph_rx {
            loop {
                match rx.try_recv() {
                    Ok(orphans::Msg::Item(o)) => {
                        self.orph_list.push(o);
                        self.orph_checked.push(false);
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        closed = true;
                        break;
                    }
                }
            }
        }
        if closed {
            self.orph_scanning = false;
            self.orph_scanned = true;
            self.orph_list.sort_by(|a, b| b.bytes.cmp(&a.bytes));
        }
    }

    // ── 汇总 ───────────────────────────────────────────────────────────
    fn cleanable_total(&self) -> u64 {
        self.items
            .iter()
            .flatten()
            .filter(|i| i.rule.risk != rules::Risk::Danger)
            .map(|i| i.bytes)
            .sum()
    }

    fn checked_total(&self) -> u64 {
        (0..self.items.len())
            .filter(|&i| self.checked.get(i).copied().unwrap_or(false))
            .filter_map(|i| self.items[i].as_ref())
            .map(|i| i.bytes)
            .sum()
    }

    fn group_total(&self, g: rules::Group) -> u64 {
        self.items
            .iter()
            .flatten()
            .filter(|i| i.rule.group == g && i.rule.id != "recycle-bin")
            .map(|i| i.bytes)
            .sum()
    }

    /// 回收站单独统计：它不属于「临时文件」，但往往是大头
    fn bin_total(&self) -> u64 {
        self.items
            .iter()
            .flatten()
            .filter(|i| i.rule.id == "recycle-bin")
            .map(|i| i.bytes)
            .sum()
    }
}

// ── 主循环 ──────────────────────────────────────────────────────────────

#[cfg(target_os = "windows")]
impl eframe::App for App {
    fn clear_color(&self, _v: &egui::Visuals) -> [f32; 4] {
        [0.953, 0.965, 0.984, 1.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let t = theme();

        if !self.backdrop_done {
            if let Some(hwnd) = winapi::find_own_window() {
                if !winapi::set_backdrop(hwnd, 2) {
                    winapi::set_backdrop(hwnd, 3);
                }
                self.backdrop_done = true;
            }
        }

        self.poll_scan();
        self.poll_clean();
        self.poll_dirs();
        self.poll_orphans();

        // 有后台任务时保持刷新
        if self.scanning || self.cleaning || self.dir_scanning || self.orph_scanning {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
        let now = ctx.input(|i| i.time);
        if !self.toast.is_empty() {
            if self.toast_at == 0.0 {
                self.toast_at = now;
            } else if now - self.toast_at > 4.5 {
                self.toast.clear();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            }
        }

        self.top_bar(ctx, &t);
        self.side_bar(ctx, &t);
        if self.page == Page::Clean {
            self.footer(ctx, &t);
        }

        // 自动化：扫描完成后自动执行一次默认清理（仅 --auto-clean 时）
        if self.auto_clean && !self.auto_done && self.scanned_once && !self.scanning && now > 2.0 {
            self.auto_done = true;
            self.start_clean();
        }

        egui::CentralPanel::default()
            // 左右内边距放在面板层：所有页面的 available_width 都天然扣除边距，
            // 卡片/按钮不会贴着窗口边框，也不会因重复 set_width 而超宽被裁切。
            .frame(
                egui::Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .inner_margin(egui::Margin::symmetric(14, 0)),
            )
            .show(ctx, |ui| {
                ui.add_space(2.0);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        match self.page {
                            Page::Overview => self.page_overview(ui, &t),
                            Page::Clean => self.page_clean(ui, &t),
                            Page::Big => self.page_big(ui, &t),
                            Page::Orphan => self.page_orphan(ui, &t),
                            Page::About => self.page_about(ui, &t),
                        }
                        ui.add_space(10.0);
                    });
            });

        if self.confirm {
            self.confirm_modal(ctx, &t);
        }
        self.draw_toast(ctx, &t);
    }
}

// ── 顶栏 ────────────────────────────────────────────────────────────────

#[cfg(target_os = "windows")]
impl App {
    fn top_bar(&mut self, ctx: &egui::Context, t: &Theme) {
        egui::TopBottomPanel::top("top")
            .exact_height(58.0)
            .frame(egui::Frame::new().fill(t.surface).inner_margin(egui::Margin::symmetric(18, 0)))
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    // 品牌图标
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(rect, CornerRadius::same(7), t.accent);
                    p.circle_stroke(
                        rect.center(),
                        7.0,
                        Stroke::new(2.4_f32, Color32::WHITE),
                    );
                    p.circle_filled(rect.center(), 2.2, Color32::WHITE);

                    ui.add_space(8.0);
                    ui.label(RichText::new("DiskSweep").size(15.0).strong().color(t.text));

                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        // 权限状态
                        if self.admin {
                            chip(ui, "管理员", t.ok, t.ok_soft);
                        } else {
                            let r = chip(ui, "标准权限", t.muted, t.sunken);
                            r.on_hover_text("部分系统目录需要管理员权限；点左侧「以管理员身份重启」");
                        }
                        ui.add_space(4.0);
                        if !self.admin {
                            if theme::button(ui, t, "以管理员重启", Btn::Subtle, true).clicked() {
                                winapi::relaunch_elevated("");
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            ui.add_space(6.0);
                        }
                        // 磁盘可用
                        if let Some(c) = self.drives.iter().find(|d| d.root.starts_with('C')) {
                            let used = c.total.saturating_sub(c.free);
                            let pct = if c.total > 0 { used as f32 / c.total as f32 } else { 0.0 };
                            let color = if pct > 0.92 {
                                t.bad
                            } else if pct > 0.82 {
                                t.warn
                            } else {
                                t.ok
                            };
                            ui.label(
                                RichText::new(format!("可用 {}", fsx::human_size(c.free)))
                                    .size(12.5)
                                    .strong()
                                    .color(color),
                            );
                            ui.add_space(6.0);
                            bar(ui, 1.0 - pct, color, t.sunken, 6.0, 86.0);
                            ui.add_space(2.0);
                        }
                    });
                });
            });
    }

    fn side_bar(&mut self, ctx: &egui::Context, t: &Theme) {
        egui::SidePanel::left("nav")
            .exact_width(174.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(t.surface)
                    .inner_margin(egui::Margin::symmetric(12, 12)),
            )
            .show(ctx, |ui| {
                ui.add_space(2.0);
                let w = ui.available_width();
                if theme::nav(ui, t, IconKind::Overview, "概览", self.page == Page::Overview, w) {
                    self.page = Page::Overview;
                }
                ui.add_space(3.0);
                if theme::nav(ui, t, IconKind::Clean, "清理", self.page == Page::Clean, w) {
                    self.page = Page::Clean;
                }
                ui.add_space(3.0);
                if theme::nav(ui, t, IconKind::Folder, "大目录", self.page == Page::Big, w) {
                    self.page = Page::Big;
                }
                ui.add_space(3.0);
                if theme::nav(ui, t, IconKind::Orphan, "卸载残留", self.page == Page::Orphan, w) {
                    self.page = Page::Orphan;
                }

                ui.with_layout(egui::Layout::bottom_up(Align::LEFT), |ui| {
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(format!("v{VERSION} · MIT"))
                            .size(9.5)
                            .color(t.faint),
                    );
                    if theme::button(ui, t, "说明与安全边界", Btn::Subtle, true).clicked() {
                        self.page = Page::About;
                    }
                    ui.add_space(6.0);
                    theme::hr(ui, t);
                });
            });
    }

    fn footer(&mut self, ctx: &egui::Context, t: &Theme) {
        egui::TopBottomPanel::bottom("footer")
            .exact_height(62.0)
            .frame(
                egui::Frame::new()
                    .fill(t.surface)
                    .inner_margin(egui::Margin::symmetric(18, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let picked = self.checked.iter().filter(|v| **v).count();
                    let total = self.checked_total();
                    ui.vertical(|ui| {
                        ui.add_space(1.0);
                        ui.label(
                            RichText::new(format!(
                                "已选 {picked} 项 · 预计释放 {}",
                                fsx::human_size(total)
                            ))
                            .size(12.5)
                            .strong()
                            .color(if picked > 0 { t.text } else { t.faint }),
                        );
                        ui.label(
                            RichText::new(if self.trash {
                                "删除方式：移入回收站（可还原，较慢）"
                            } else {
                                "删除方式：直接删除 · 被占用的文件会跳过，实际释放以完成为准"
                            })
                            .size(9.5)
                            .color(t.faint),
                        );
                    });

                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        let busy = self.cleaning;
                        let label = if busy {
                            if self.cleaning_name.is_empty() {
                                "正在清理…".to_string()
                            } else {
                                format!("清理中 · {}", fsx::cut(&self.cleaning_name, 10))
                            }
                        } else {
                            "开始清理".to_string()
                        };
                        if theme::button(ui, t, &label, Btn::Primary, !busy && picked > 0).clicked() {
                            let risky = (0..self.items.len()).any(|i| {
                                self.checked.get(i).copied().unwrap_or(false)
                                    && self.items[i]
                                        .as_ref()
                                        .map(|it| it.rule.risk == rules::Risk::Danger)
                                        .unwrap_or(false)
                            });
                            if risky {
                                self.confirm = true;
                            } else {
                                self.start_clean();
                            }
                        }
                        ui.add_space(8.0);
                        // 删除方式切换
                        theme::toggle(ui, t, &mut self.trash)
                            .on_hover_text("勾选后删除的文件进回收站，可从回收站还原");
                        ui.label(RichText::new("移入回收站").size(11.0).color(t.muted));
                        ui.add_space(10.0);
                        if theme::button(ui, t, "刷新", Btn::Ghost, !self.scanning).clicked() {
                            self.start_scan();
                        }
                    });
                });
            });
    }

    fn draw_toast(&mut self, ctx: &egui::Context, t: &Theme) {
        if self.toast.is_empty() {
            return;
        }
        let fg = if self.toast_ok { t.ok } else { t.warn };
        let bg = if self.toast_ok { t.ok_soft } else { t.warn_soft };
        egui::Area::new("toast".into())
            .anchor(Align2::CENTER_TOP, [0.0, 68.0])
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(bg)
                    .stroke(Stroke::new(1.0_f32, fg))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(14, 7))
                    .show(ui, |ui| {
                        ui.label(RichText::new(&self.toast).size(11.5).color(fg));
                    });
            });
    }

    fn confirm_modal(&mut self, ctx: &egui::Context, t: &Theme) {
        let screen = ctx.screen_rect();
        egui::Area::new("mask".into())
            .fixed_pos(screen.min)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let p = ui.painter();
                p.rect_filled(screen, CornerRadius::same(0), Color32::from_black_alpha(70));
            });
        egui::Area::new("confirm".into())
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .order(egui::Order::Tooltip)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(t.surface)
                    .stroke(Stroke::new(1.0_f32, t.border))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(egui::Margin::symmetric(20, 16))
                    .show(ui, |ui| {
                        ui.set_width(380.0);
                        ui.label(
                            RichText::new("这些项目删除后不可恢复")
                                .size(14.0)
                                .strong()
                                .color(t.text),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(
                                "你勾选了「谨慎」级别的项目（升级残留 / Windows.old / 安装缓存）。\
                                 删除后无法回退旧版本，也无法再修复对应安装。确定继续？",
                            )
                            .size(11.0)
                            .color(t.muted),
                        );
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            if theme::button(ui, t, "取消", Btn::Ghost, true).clicked() {
                                self.confirm = false;
                            }
                            ui.add_space(6.0);
                            if theme::button(ui, t, "确认清理", Btn::Danger, true).clicked() {
                                self.confirm = false;
                                self.start_clean();
                            }
                        });
                    });
            });
    }
}

// ── 页面 ────────────────────────────────────────────────────────────────

#[cfg(target_os = "windows")]
impl App {
    fn page_overview(&mut self, ui: &mut Ui, t: &Theme) {
        let w = ui.available_width() - 4.0;

        // 磁盘卡
        theme::card(ui, t, |ui| {
            let Some(c) = self.drives.iter().find(|d| d.root.starts_with('C')).cloned() else {
                ui.label(RichText::new("读不到 C 盘信息").color(t.bad).size(12.5));
                return;
            };
            let used = c.total.saturating_sub(c.free);
            let pct = if c.total > 0 { used as f32 / c.total as f32 } else { 0.0 };
            let color = if pct > 0.92 {
                t.bad
            } else if pct > 0.82 {
                t.warn
            } else {
                t.ok
            };
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new("系统盘 C:").size(11.0).color(t.muted));
                    ui.label(
                        RichText::new(fsx::human_size(c.free))
                            .size(28.0)
                            .strong()
                            .color(color),
                    );
                    ui.label(RichText::new("当前可用").size(9.5).color(t.faint));
                });
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    ui.vertical(|ui| {
                        ui.add_space(4.0);
                        bar(ui, pct, color, t.sunken, 10.0, 360.0);
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!(
                                "已用 {} / 共 {} · {:.0}%",
                                fsx::human_size(used),
                                fsx::human_size(c.total),
                                pct * 100.0
                            ))
                            .size(10.5)
                            .color(t.muted),
                        );
                    });
                });
            });
        });

        ui.add_space(8.0);

        // 可清理总量
        let scan_total = self.cleanable_total();
        let mut go_clean = false;
        theme::card_tint(ui, t, t.accent_soft, |ui| {
            split_row(
                ui,
                96.0,
                44.0,
                |ui| {
                    ui.vertical(|ui| {
                        let txt = if self.scanning {
                            "正在扫描可清理项…".to_string()
                        } else if !self.scanned_once {
                            "准备扫描".to_string()
                        } else {
                            format!("可清理 {}", fsx::human_size(scan_total))
                        };
                        ui.label(RichText::new(txt).size(15.0).strong().color(t.accent));
                        ui.label(
                            RichText::new("临时文件、更新缓存、浏览器缓存与开发者缓存的总和")
                                .size(9.5)
                                .color(t.muted),
                        );
                    });
                },
                |ui| {
                    if theme::button(ui, t, "去清理", Btn::Primary, !self.scanning).clicked() {
                        go_clean = true;
                    }
                },
            );
        });
        if go_clean {
            self.page = Page::Clean;
        }

        ui.add_space(8.0);

        // 回收站单独提示：它经常是最容易立刻腾出的一块
        let bin = self.bin_total();
        if bin > 0 {
            let mut go_bin = false;
            theme::card(ui, t, |ui| {
                split_row(
                    ui,
                    84.0,
                    40.0,
                    |ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(format!("C 盘回收站占用 {}", fsx::human_size(bin)))
                                    .size(12.0)
                                    .strong()
                                    .color(t.text),
                            );
                            ui.label(
                                RichText::new("清空后立刻释放，注意里面的文件将无法还原")
                                    .size(9.5)
                                    .color(t.muted),
                            );
                        });
                    },
                    |ui| {
                        if theme::button(ui, t, "去清空", Btn::Ghost, true).clicked() {
                            go_bin = true;
                        }
                    },
                );
            });
            if go_bin {
                self.page = Page::Clean;
            }
            ui.add_space(8.0);
        }

        // 四类分布
        let groups = [
            (rules::Group::System, "临时与日志"),
            (rules::Group::Update, "更新残留"),
            (rules::Group::App, "应用缓存"),
            (rules::Group::Dev, "开发缓存"),
        ];
        let cell = (w - 8.0 * 3.0) / 4.0;
        ui.horizontal(|ui| {
            // 只保留 egui 默认的 8px item_spacing，不再手动 add_space，
            // 否则间距翻倍导致整行宽度 w+24，撑破 ScrollArea 让卡片右边框超出窗口。
            for (g, label) in groups {
                let bytes = self.group_total(g);
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(cell, 64.0), Sense::click());
                let p = ui.painter();
                p.rect_filled(rect, CornerRadius::same(9), t.surface);
                p.rect_stroke(
                    rect,
                    CornerRadius::same(9),
                    Stroke::new(1.0_f32, if resp.hovered() { t.accent } else { t.border }),
                    StrokeKind::Inside,
                );
                p.text(
                    egui::pos2(rect.left() + 11.0, rect.top() + 13.0),
                    Align2::LEFT_TOP,
                    label,
                    FontId::proportional(10.5),
                    t.muted,
                );
                p.text(
                    egui::pos2(rect.left() + 11.0, rect.top() + 30.0),
                    Align2::LEFT_TOP,
                    fsx::human_size(bytes),
                    FontId::proportional(17.0),
                    t.text,
                );
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    self.page = Page::Clean;
                    self.focus_scroll = true;
                }
            }
        });

        ui.add_space(8.0);

        // 空间去哪了：系统大文件
        if !self.sys_big.is_empty() {
            theme::card(ui, t, |ui| {
                theme::head(ui, t, "空间去哪了");
                ui.add_space(2.0);
                theme::tiny(ui, t, "这些是系统托管的大文件，本工具只显示不代删，避免破坏系统");
                ui.add_space(6.0);
                for it in &self.sys_big {
                    split_row(
                        ui,
                        80.0,
                        20.0,
                        |ui| {
                            ui.label(
                                RichText::new(it.name).size(11.5).color(t.text),
                            )
                            .on_hover_text(format!("{}\n{}", it.path, it.note));
                        },
                        |ui| {
                            ui.label(
                                RichText::new(fsx::human_size(it.bytes))
                                    .size(11.5)
                                    .strong()
                                    .color(t.muted),
                            );
                        },
                    );
                    ui.add_space(4.0);
                }
            });
            ui.add_space(8.0);
        }

        // 迁移建议
        let mut go_dirlink = false;
        theme::card(ui, t, |ui| {
            split_row(
                ui,
                128.0,
                44.0,
                |ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new("把大目录搬走，比删更划算").size(F_HEAD).strong().color(t.text));
                        ui.add_space(2.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(
                                    "有些目录（微信聊天记录、游戏、Docker 镜像）不能删，但可以整体搬到 D 盘，\
                                     原位置留一个目录联接，软件完全无感知。",
                                )
                                .size(10.0)
                                .color(t.muted),
                            )
                            .wrap(),
                        );
                    });
                },
                |ui| {
                    if theme::button(ui, t, "用 DirLink 迁移", Btn::Ghost, true).clicked() {
                        go_dirlink = true;
                    }
                },
            );
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(RichText::new(DIRLINK).size(9.5).color(t.accent)).wrap(),
            );
        });
        if go_dirlink {
            winapi::open_url(DIRLINK);
        }
    }

    fn page_clean(&mut self, ui: &mut Ui, t: &Theme) {
        let w = ui.available_width() - 4.0;

        // 说明条
        let mut select: Option<bool> = None;
        theme::card_tint(ui, t, t.sunken, |ui| {
            split_row(
                ui,
                132.0,
                42.0,
                |ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("只清缓存，不动你的文件和设置")
                                .size(11.5)
                                .strong()
                                .color(t.text),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new(
                                    "每一条都写明目标路径，展开可以逐条核对。系统关键目录（WinSxS、System32、Installer）不在清理范围。",
                                )
                                .size(9.5)
                                .color(t.muted),
                            )
                            .wrap(),
                        );
                    });
                },
                |ui| {
                    if theme::button(ui, t, "全不选", Btn::Subtle, true).clicked() {
                        select = Some(false);
                    }
                    if theme::button(ui, t, "全选", Btn::Subtle, true).clicked() {
                        select = Some(true);
                    }
                },
            );
        });
        if let Some(on) = select {
            for i in 0..self.items.len() {
                let ok = self.items[i]
                    .as_ref()
                    .map(|it| it.exists() && it.rule.risk != rules::Risk::Danger)
                    .unwrap_or(false)
                    || self.items[i]
                        .as_ref()
                        .map(|it| it.rule.id == "recycle-bin")
                        .unwrap_or(false);
                self.checked[i] = on && ok;
                self.touched[i] = true;
            }
        }

        ui.add_space(6.0);

        let groups = [
            rules::Group::System,
            rules::Group::Update,
            rules::Group::App,
            rules::Group::Dev,
            rules::Group::Bin,
        ];
        for g in groups {
            let idxs: Vec<usize> = (0..self.items.len())
                .filter(|&i| rules::RULES[i].group == g)
                .filter(|&i| {
                    self.items[i].as_ref().map(|it| it.exists()).unwrap_or(false)
                        || rules::RULES[i].id == "recycle-bin"
                })
                .collect();
            if idxs.is_empty() {
                continue;
            }
            let gtotal: u64 = idxs
                .iter()
                .filter_map(|&i| self.items[i].as_ref())
                .map(|it| it.bytes)
                .sum();
            theme::card(ui, t, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(g.title()).size(12.5).strong().color(t.text));
                    ui.add_space(8.0);
                    ui.label(RichText::new(g.hint()).size(9.5).color(t.faint));
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(fsx::human_size(gtotal))
                                .size(12.0)
                                .strong()
                                .color(t.muted),
                        );
                    });
                });
                ui.add_space(4.0);
                theme::hr(ui, t);
                for (n, &i) in idxs.iter().enumerate() {
                    self.rule_row(ui, t, i, w - 30.0);
                    if n + 1 < idxs.len() {
                        theme::hr(ui, t);
                    }
                }
            });
            ui.add_space(8.0);
        }

        if self.scanning {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("正在统计各项目占用…").size(11.0).color(t.muted));
            });
        }
    }

    // ── 大目录 ─────────────────────────────────────────────────────────
    fn page_big(&mut self, ui: &mut Ui, t: &Theme) {
        let w = ui.available_width() - 4.0;

        let mut start_scan = false;
        let mut stop_scan = false;
        let roots: Vec<String> = self.drives.iter().map(|d| d.root.clone()).collect();
        let mut pick_root: Option<String> = None;
        theme::card(ui, t, |ui| {
            split_row(
                ui,
                300.0,
                44.0,
                |ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new("看看空间到底被谁吃掉了").size(F_HEAD).strong().color(t.text));
                        ui.add_space(1.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(
                                    "按目录和文件两种视角列出占用最大的对象。扫描只读元数据，不读取文件内容。",
                                )
                                .size(9.5)
                                .color(t.muted),
                            )
                            .wrap(),
                        );
                    });
                },
                |ui| {
                    let label = if self.dir_scanning { "扫描中…" } else { "开始扫描" };
                    if theme::button(ui, t, label, Btn::Primary, !self.dir_scanning).clicked() {
                        start_scan = true;
                    }
                    if self.dir_scanning {
                        if theme::button(ui, t, "停止", Btn::Ghost, true).clicked() {
                            stop_scan = true;
                        }
                    }
                    ui.add_space(6.0);
                    for r in roots.iter().rev() {
                        let sel = self.dir_root == *r;
                        let name = r.trim_end_matches('\\').to_string();
                        if theme::button(
                            ui,
                            t,
                            &name,
                            if sel { Btn::Ghost } else { Btn::Subtle },
                            true,
                        )
                        .clicked()
                        {
                            pick_root = Some(r.clone());
                        }
                    }
                },
            );

            if self.dir_scanning {
                ui.add_space(6.0);
                let (f, b, cur) = &self.dir_progress;
                let pct_txt = format!("已扫 {} 个文件 · {}", f, fsx::human_size(*b));
                ui.label(RichText::new(pct_txt).size(9.5).color(t.muted));
                ui.add_space(2.0);
                let short = fsx::cut(cur, 78);
                ui.label(RichText::new(short).size(9.0).color(t.faint));
            }
        });

        if let Some(r) = pick_root {
            self.dir_root = r;
        }
        if stop_scan {
            if let Some(c) = &self.dir_cancel {
                c.store(true, Ordering::Relaxed);
            }
        }
        if start_scan {
            self.start_dir_scan();
        }

        if !self.big_dirs.is_empty() || !self.big_files.is_empty() {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let on = self.show_only_migratable;
                if theme::button(
                    ui,
                    t,
                    if on { "只看可迁移" } else { "全部目录" },
                    if on { Btn::Ghost } else { Btn::Subtle },
                    true,
                )
                .on_hover_text("可迁移 = 非系统目录，可用 DirLink 搬到其它盘")
                .clicked()
                {
                    self.show_only_migratable = !on;
                }
                ui.add_space(4.0);
                let is_size = self.dir_sort == Sort::Size;
                if theme::button(ui, t, "按大小", if is_size { Btn::Ghost } else { Btn::Subtle }, true).clicked() {
                    self.dir_sort = Sort::Size;
                }
                if theme::button(ui, t, "按名称", if !is_size { Btn::Ghost } else { Btn::Subtle }, true).clicked() {
                    self.dir_sort = Sort::Name;
                }
            });
            ui.add_space(6.0);

            // 目录排行：顶层按大小，各自下面缩进列出占比最大的子目录
            let filtered: Vec<dirs::BigDir> = self
                .big_dirs
                .iter()
                .filter(|d| !self.show_only_migratable || d.migratable)
                .cloned()
                .collect();
            let mut tops: Vec<dirs::BigDir> =
                filtered.iter().filter(|d| d.depth == 1).cloned().collect();
            let subs: Vec<dirs::BigDir> =
                filtered.iter().filter(|d| d.depth == 2).cloned().collect();
            if self.dir_sort == Sort::Name {
                tops.sort_by(|a, b| {
                    a.path
                        .to_string_lossy()
                        .to_lowercase()
                        .cmp(&b.path.to_string_lossy().to_lowercase())
                });
            }
            let mut tree: Vec<(dirs::BigDir, bool)> = Vec::new();
            for t in tops {
                let tp = t.path.to_string_lossy().to_lowercase();
                tree.push((t, false));
                let mut kids: Vec<dirs::BigDir> = subs
                    .iter()
                    .filter(|s| {
                        s.path
                            .parent()
                            .map(|p| p.to_string_lossy().to_lowercase() == tp)
                            .unwrap_or(false)
                    })
                    .cloned()
                    .collect();
                kids.sort_by(|a, b| b.bytes.cmp(&a.bytes));
                for k in kids.into_iter().take(6) {
                    tree.push((k, true));
                }
            }
            let cw = ui.available_width();
            theme::card(ui, t, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("目录占用排行").size(12.0).strong().color(t.text));
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} 个目录 · {} 个大文件",
                                self.big_dirs.len(),
                                self.big_files.len()
                            ))
                            .size(9.0)
                            .color(t.faint),
                        );
                    });
                });
                ui.add_space(3.0);
                theme::hr(ui, t);
                for (d, sub) in tree.iter().take(90) {
                    dir_row(ui, t, d, cw - 14.0, *sub);
                }
            });

            ui.add_space(8.0);

            // 大文件
            if !self.big_files.is_empty() {
                theme::card(ui, t, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("大文件（> 200 MB）")
                                .size(12.0)
                                .strong()
                                .color(t.text),
                        );
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new("删除前请确认用途")
                                    .size(9.0)
                                    .color(t.faint),
                            );
                        });
                    });
                    ui.add_space(3.0);
                    theme::hr(ui, t);
                    for f in self.big_files.iter().take(60) {
                        let h = 34.0;
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w - 30.0, h), Sense::click());
                        let p = ui.painter();
                        // 悬停底色必须先画，否则会盖住后画的文字（之前文字看不见的原因）
                        if resp.hovered() {
                            p.rect_filled(rect, CornerRadius::same(6), t.sunken);
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        let name = f
                            .path
                            .file_name()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_default();
                        p.text(
                            egui::pos2(rect.left() + 2.0, rect.top() + 9.0),
                            Align2::LEFT_TOP,
                            fsx::cut(&name, ((rect.width() - 110.0) / 6.4) as usize),
                            FontId::proportional(11.5),
                            t.text,
                        );
                        p.text(
                            egui::pos2(rect.left() + 2.0, rect.bottom() - 15.0),
                            Align2::LEFT_TOP,
                            fsx::cut(&f.path.to_string_lossy(), (rect.width() / 5.2) as usize),
                            FontId::proportional(9.0),
                            t.faint,
                        );
                        p.text(
                            egui::pos2(rect.right() - 2.0, rect.center().y),
                            Align2::RIGHT_CENTER,
                            fsx::human_size(f.bytes),
                            FontId::proportional(11.5),
                            t.muted,
                        );
                        if resp.clicked() {
                            winapi::reveal(&f.path.to_string_lossy());
                        }
                        theme::hr(ui, t);
                    }
                });
            }
        } else if !self.dir_scanning {
            ui.add_space(6.0);
            theme::card_tint(ui, t, t.sunken, |ui| {
                ui.label(
                    RichText::new(
                        "点「开始扫描」统计整个磁盘。1 万个文件大约需要 1 秒，全盘通常 10-40 秒。",
                    )
                    .size(10.5)
                    .color(t.muted),
                );
            });
        }
    }

    // ── 卸载残留 ───────────────────────────────────────────────────────
    fn page_orphan(&mut self, ui: &mut Ui, t: &Theme) {
        let w = ui.available_width() - 4.0;

        let mut start_orph = false;
        let mut ud = self.include_user_data;
        theme::card(ui, t, |ui| {
            split_row(
                ui,
                230.0,
                44.0,
                |ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new("软件卸了，目录还在").size(F_HEAD).strong().color(t.text));
                        ui.add_space(1.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(
                                    "对照系统卸载表，把 Program Files 里已经没有主的目录找出来。\
                                     目录里的程序已不存在、名字又对不上任何已安装软件，基本就是卸载残留。",
                                )
                                .size(9.5)
                                .color(t.muted),
                            )
                            .wrap(),
                        );
                    });
                },
                |ui| {
                    let label = if self.orph_scanning { "扫描中…" } else { "开始检测" };
                    if theme::button(ui, t, label, Btn::Primary, !self.orph_scanning).clicked() {
                        start_orph = true;
                    }
                    ui.add_space(10.0);
                    theme::toggle(ui, t, &mut ud)
                        .on_hover_text("同时检查 AppData / ProgramData 下的大目录");
                    ui.label(RichText::new("含数据目录").size(10.0).color(t.muted));
                },
            );
        });
        if self.include_user_data != ud {
            self.include_user_data = ud;
        }
        if start_orph {
            self.start_orphan_scan();
        }

        ui.add_space(8.0);

        if self.orph_scanning {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("正在比对各安装目录…").size(11.0).color(t.muted));
            });
            return;
        }

        if self.orph_list.is_empty() {
            theme::card_tint(ui, t, t.sunken, |ui| {
                let msg = if self.orph_scanned {
                    "没有发现明显的卸载残留。你的 Program Files 很干净。"
                } else {
                    "点「开始检测」后开始比对。检测只读注册表与目录名，不会改动任何东西。"
                };
                ui.label(RichText::new(msg).size(10.5).color(t.muted));
            });
            return;
        }

        let checked: Vec<usize> = self
            .orph_checked
            .iter()
            .enumerate()
            .filter(|(_, v)| **v)
            .map(|(i, _)| i)
            .collect();
        let total: u64 = checked.iter().filter_map(|&i| self.orph_list.get(i)).map(|o| o.bytes).sum();

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("发现 {} 项可疑残留", self.orph_list.len()))
                    .size(12.0)
                    .strong()
                    .color(t.text),
            );
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let enabled = !checked.is_empty();
                let label = if checked.is_empty() {
                    "移入回收站".to_string()
                } else {
                    format!("移入回收站 · {}", fsx::human_size(total))
                };
                if theme::button(ui, t, &label, Btn::Danger, enabled).clicked() {
                    let paths: Vec<String> = checked
                        .iter()
                        .filter_map(|&i| self.orph_list.get(i))
                        .map(|o| o.path.to_string_lossy().to_string())
                        .collect();
                    let n = checked.len();
                    match winapi::recycle(&paths) {
                        Ok(()) => {
                            let mut idxs = checked.clone();
                            idxs.sort_unstable_by(|a, b| b.cmp(a));
                            for i in idxs {
                                if i < self.orph_list.len() {
                                    self.orph_list.remove(i);
                                    self.orph_checked.remove(i);
                                }
                            }
                            let msg = format!("已将 {} 项（{}）移入回收站，可随时还原", n, fsx::human_size(total));
                            self.say(&msg, true);
                            self.orph_action = Some((true, msg));
                            self.drives = winapi::fixed_drives();
                        }
                        Err(e) => {
                            let msg = format!("移入回收站失败：{e}");
                            self.say(&msg, false);
                            self.orph_action = Some((false, msg));
                        }
                    }
                }
                ui.add_space(8.0);
                if theme::button(ui, t, "全选", Btn::Subtle, true).clicked() {
                    for v in self.orph_checked.iter_mut() {
                        *v = true;
                    }
                }
            });
        });
        ui.add_space(4.0);

        // 操作结果就地反馈：比顶部 toast 更醒目、停留更久，让用户明确知道做没做
        if let Some((ok, msg)) = &self.orph_action {
            let (fg, bg) = if *ok { (t.ok, t.ok_soft) } else { (t.warn, t.warn_soft) };
            theme::card_tint(ui, t, bg, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if *ok { "✓" } else { "!" }).size(11.0).strong().color(fg));
                    ui.label(RichText::new(msg).size(10.5).color(fg));
                });
            });
            ui.add_space(4.0);
        }

        for (i, o) in self.orph_list.clone().iter().enumerate() {
            let h = 50.0;
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
            let p = ui.painter();
            p.rect_filled(rect, CornerRadius::same(9), t.surface);
            p.rect_stroke(
                rect,
                CornerRadius::same(9),
                Stroke::new(1.0_f32, t.border),
                StrokeKind::Inside,
            );

            let cb_rect = Rect::from_center_size(
                egui::pos2(rect.left() + 18.0, rect.center().y),
                Vec2::splat(18.0),
            );
            let cb = ui.interact(cb_rect, ui.auto_id_with(("ocb", i)), Sense::click());
            let on = self.orph_checked.get(i).copied().unwrap_or(false);
            draw_checkbox(p, cb_rect, on, cb.hovered(), t);

            let x = rect.left() + 36.0;
            let name = match o.kind {
                orphans::Kind::ProgramDir => o.name.clone(),
                orphans::Kind::UserData => format!("{} · 数据目录", o.name),
            };
            p.text(
                egui::pos2(x, rect.top() + 10.0),
                Align2::LEFT_TOP,
                fsx::cut(&name, ((rect.width() - 150.0) / 7.0) as usize),
                FontId::proportional(12.0),
                t.text,
            );
            let sub = if o.hint.is_empty() {
                format!("{} · {} 个文件", o.reason, o.files)
            } else {
                format!("{} · 残留程序：{}", o.reason, o.hint)
            };
            p.text(
                egui::pos2(x, rect.bottom() - 16.0),
                Align2::LEFT_TOP,
                fsx::cut(&sub, ((rect.width() - 150.0) / 5.4) as usize),
                FontId::proportional(9.0),
                t.faint,
            );
            p.text(
                egui::pos2(rect.right() - 46.0, rect.top() + 12.0),
                Align2::RIGHT_TOP,
                fsx::human_size(o.bytes),
                FontId::proportional(12.5),
                t.muted,
            );
            p.text(
                egui::pos2(rect.right() - 46.0, rect.bottom() - 16.0),
                Align2::RIGHT_TOP,
                orphans::human_idle(o.idle_days),
                FontId::proportional(9.0),
                t.faint,
            );

            if cb.clicked() {
                if let Some(v) = self.orph_checked.get_mut(i) {
                    *v = !on;
                }
            }
            if resp.clicked() {
                winapi::open_folder(&o.path.to_string_lossy());
            }
            ui.add_space(5.0);
        }
    }

    // ── 说明 ───────────────────────────────────────────────────────────
    fn page_about(&mut self, ui: &mut Ui, t: &Theme) {
        theme::card(ui, t, |ui| {
            ui.label(RichText::new("DiskSweep").size(15.0).strong().color(t.text));
            ui.label(
                RichText::new(
                    "Windows 11 的 C 盘空间清扫工具。单个 exe，双击就用，不装服务、不驻留后台、不联网。",
                )
                .size(10.5)
                .color(t.muted),
            );
            ui.add_space(5.0);
            ui.label(
                RichText::new(format!("版本 {VERSION} · MIT · 约 4 MB"))
                    .size(9.5)
                    .color(t.faint),
            );
        });

        ui.add_space(8.0);
        theme::card(ui, t, |ui| {
            theme::head(ui, t, "它凭什么真能腾出空间");
            ui.add_space(3.0);
            for line in [
                "1. 直接读真实目录：%TEMP%、SoftwareDistribution\\Download、浏览器 profile 缓存、包管理器缓存，逐字节统计后才给你看数字。",
                "2. 系统托管的大块（休眠文件、页面文件、WinSxS）只显示不代删，避免为了几个 GB 把系统弄坏。",
                "3. 卸载残留靠比对系统卸载表：安装位置、程序名、发布者都对不上，且目录里已无可执行文件，才判定为残留。",
                "4. 需要的话先停 wuauserv / bits / DoSvc，清完自动拉起，更新服务状态不会被破坏。",
            ] {
                ui.label(RichText::new(line).size(10.5).color(t.text));
                ui.add_space(3.0);
            }
        });

        ui.add_space(8.0);
        theme::card(ui, t, |ui| {
            theme::head(ui, t, "安全边界");
            ui.add_space(3.0);
            for line in [
                "· 不联网：可执行文件不包含任何网络调用，也没有自动更新。",
                "· 注册表只读：卸载表仅用于比对，全程不写入、不删除任何键值。",
                "· 不碰系统目录：WinSxS、System32、Windows\\Installer 主库都不在清理范围。",
                "· 目录联接只删链接本身，不会顺着链接删到别的盘。",
                "· 默认跳过只读/占用文件，失败了如实报出来，不假装成功。",
            ] {
                ui.label(RichText::new(line).size(10.5).color(t.muted));
                ui.add_space(2.0);
            }
        });

        ui.add_space(8.0);
        theme::card(ui, t, |ui| {
            theme::head(ui, t, "删不掉但能搬走：用 DirLink");
            ui.add_space(3.0);
            ui.label(
                RichText::new(
                    "微信聊天记录、Docker 镜像、游戏本体这类不能删的目录，可以用同作者的 DirLink 做目录联接搬到其它盘：\
                     软件仍按原路径访问，数据实际已经在 D 盘。",
                )
                .size(10.5)
                .color(t.muted),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if theme::button(ui, t, "打开 DirLink 下载页", Btn::Ghost, true).clicked() {
                    winapi::open_url(DIRLINK);
                }
                ui.add_space(6.0);
                ui.label(RichText::new(DIRLINK).size(9.5).color(t.accent));
            });
        });

        ui.add_space(8.0);
        theme::card(ui, t, |ui| {
            theme::head(ui, t, "项目仓库");
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(REPO.replace("https://", ""))
                        .size(11.0)
                        .color(t.accent),
                );
                ui.add_space(8.0);
                if theme::button(ui, t, "打开", Btn::Subtle, true).clicked() {
                    winapi::open_url(REPO);
                }
                if theme::button(ui, t, "复制链接", Btn::Subtle, true).clicked() {
                    ui.ctx().copy_text(REPO.to_string());
                    self.say("仓库地址已复制", true);
                }
            });
        });

        ui.add_space(8.0);
        theme::card(ui, t, |ui| {
            theme::head(ui, t, "适用与限制");
            ui.add_space(3.0);
            for line in [
                "· 只在 Windows 11 64 位实机测试；Windows 10 以下未验证。",
                "· 部分系统目录需要管理员权限，标题栏会显示当前权限；可点「以管理员重启」。",
                "· 被程序占用的文件会跳过，关掉对应软件再清一次即可。",
                "· 本工具不申请签名证书，首次运行 SmartScreen 可能提示，属正常现象。",
            ] {
                ui.label(RichText::new(line).size(10.5).color(t.muted));
                ui.add_space(2.0);
            }
        });
    }

    fn rule_row(&mut self, ui: &mut Ui, t: &Theme, idx: usize, w: f32) {
        let Some(item) = self.items[idx].clone() else {
            return;
        };
        let checked = self.checked[idx];
        let expanded = self.expanded.contains(&idx);
        let h = 38.0;
        let (rect, row) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
        let p = ui.painter();

        let cb_rect = Rect::from_center_size(
            egui::pos2(rect.left() + 11.0, rect.center().y),
            Vec2::splat(18.0),
        );
        let cb = ui.interact(cb_rect, ui.auto_id_with(("cb", idx)), Sense::click());
        draw_checkbox(p, cb_rect, checked, cb.hovered(), t);

        // 名称
        let name_x = rect.left() + 30.0;
        p.text(
            egui::pos2(name_x, rect.center().y),
            Align2::LEFT_CENTER,
            &item.rule.name,
            FontId::proportional(F_BODY),
            if item.exists() || item.rule.id == "recycle-bin" { t.text } else { t.faint },
        );

        // 风险徽章
        let name_w = ui
            .painter()
            .layout_no_wrap(item.rule.name.to_string(), FontId::proportional(F_BODY), t.text)
            .size()
            .x;
        let chip_x = name_x + name_w + 8.0;
        let (fg, bg) = match item.rule.risk {
            rules::Risk::Safe => (t.ok, t.ok_soft),
            rules::Risk::Careful => (t.warn, t.warn_soft),
            rules::Risk::Danger => (t.bad, t.bad_soft),
        };
        let label = if !self.admin && item.rule.admin {
            "需管理员"
        } else {
            item.rule.risk.text()
        };
        let (lfg, lbg) = if !self.admin && item.rule.admin {
            (t.muted, t.sunken)
        } else {
            (fg, bg)
        };
        let g = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(10.0), lfg);
        let cw = g.size().x + 12.0;
        let crect = Rect::from_min_size(egui::pos2(chip_x, rect.center().y - 8.5), Vec2::new(cw, 17.0));
        if crect.right() < rect.right() - 130.0 {
            p.rect_filled(crect, CornerRadius::same(5), lbg);
            p.text(crect.center(), Align2::CENTER_CENTER, label, FontId::proportional(10.0), lfg);
        }

        // 右侧：大小 + 展开箭头
        p.text(
            egui::pos2(rect.right() - 30.0, rect.center().y),
            Align2::RIGHT_CENTER,
            fsx::human_size(item.bytes),
            FontId::proportional(12.5),
            if item.bytes > 0 { t.text } else { t.faint },
        );
        let ar = Rect::from_center_size(
            egui::pos2(rect.right() - 12.0, rect.center().y),
            Vec2::splat(18.0),
        );
        let arrow = ui.interact(ar, ui.auto_id_with(("ar", idx)), Sense::click());
        draw_chevron(p, ar, if expanded { 1.0 } else { 0.0 }, if arrow.hovered() { t.accent } else { t.faint });

        let toggled = cb.clicked();
        if toggled {
            self.checked[idx] = !checked;
            self.touched[idx] = true;
        }
        if arrow.clicked() {
            if expanded {
                self.expanded.retain(|&x| x != idx);
            } else {
                self.expanded.push(idx);
            }
        }
        if row.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Default);
        }

        if expanded {
            self.rule_detail(ui, t, idx, w);
        }
    }

    fn rule_detail(&mut self, ui: &mut Ui, t: &Theme, idx: usize, w: f32) {
        let Some(item) = self.items[idx].clone() else { return };
        egui::Frame::new()
            .fill(t.sunken)
            .corner_radius(CornerRadius::same(7))
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(w - 8.0);
                ui.label(
                    RichText::new(item.rule.desc)
                        .size(10.5)
                        .color(t.muted),
                );
                ui.add_space(4.0);
                for tg in &item.targets {
                    ui.horizontal(|ui| {
                        let path_w = ui.available_width() - 64.0;
                        let s = fsx::cut(&tg.path.to_string_lossy(), (path_w / 5.6) as usize);
                        ui.add(
                            egui::Label::new(
                                RichText::new(s).size(9.5).color(t.text),
                            )
                            .truncate(),
                        );
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            if theme::button(ui, t, "打开", Btn::Subtle, true).clicked() {
                                if item.rule.id == "recycle-bin" {
                                    // 回收站的 path 只是展示文字，不是真实目录，必须走 shell 命名空间
                                    winapi::open_recycle_bin();
                                } else if tg.path.is_dir() {
                                    winapi::open_folder(&tg.path.to_string_lossy());
                                } else {
                                    winapi::reveal(&tg.path.to_string_lossy());
                                }
                            }
                            ui.label(
                                RichText::new(fsx::human_size(tg.bytes))
                                    .size(9.5)
                                    .color(t.faint),
                            );
                        });
                    });
                }
                if item.rule.services.len() > 0 {
                    ui.add_space(3.0);
                    ui.label(
                        RichText::new(format!(
                            "清理时会短暂停用 {}，完成后自动恢复",
                            item.rule.services.join(" / ")
                        ))
                        .size(9.0)
                        .color(t.faint),
                    );
                }
            });
        ui.add_space(4.0);
    }
}

// ── 绘制小件 ────────────────────────────────────────────────────────────

/// 一行两栏：左侧自适应文字，右侧固定操作区。
///
/// egui 的 horizontal 不给子控件限宽，长文字会把右侧按钮顶出卡片，
/// 所以这里显式分配左侧宽度，所有「文字 + 按钮」的行都走这个函数。
#[cfg(target_os = "windows")]
fn split_row(
    ui: &mut Ui,
    right_w: f32,
    h: f32,
    left: impl FnOnce(&mut Ui),
    right: impl FnOnce(&mut Ui),
) {
    // 左侧固定宽 = 可用宽 - 右侧预估宽 - 留白；右侧按内容自然排。
    // 注意：必须先给左侧 allocate 固定宽，再用 right_to_left 画右侧，
    // 否则右侧 with_layout 会先占满整行，把左侧挤成竖排文字。
    let w = ui.available_width();
    let lw = (w - right_w - 12.0).max(60.0);
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(lw, h),
            egui::Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_max_width(lw);
                ui.set_min_width(lw);
                left(ui);
            },
        );
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            // 右侧留白：按钮边框不与卡片右边框贴合
            ui.add_space(3.0);
            right(ui);
        });
    });
}


#[cfg(target_os = "windows")]
fn dir_row(ui: &mut Ui, t: &Theme, d: &dirs::BigDir, w: f32, sub: bool) {
    // 父行 / 子行统一用固定锚点：名称在 top+6，路径在 top+23，永远不重叠。
    // 行高只影响留白，不再用 bottom-15 反推路径位置（那是错位的根源）。
    let h = if sub { 38.0 } else { 42.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(6), t.sunken);
    }
    let name_y = rect.top() + 6.0;
    let path_y = rect.top() + 23.0;
    let indent = if sub { 20.0 } else { 0.0 };
    if sub {
        // 树形连接：竖线贯穿本行，横线对准「名称」这一行，而不是整行中心。
        let x = rect.left() + 8.0;
        let branch_y = name_y + 6.0;
        p.line_segment(
            [egui::pos2(x, rect.top() + 2.0), egui::pos2(x, path_y + 5.0)],
            Stroke::new(1.0_f32, t.border),
        );
        p.line_segment(
            [egui::pos2(x, branch_y), egui::pos2(x + 6.0, branch_y)],
            Stroke::new(1.0_f32, t.border),
        );
    }
    let name = d
        .path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| d.path.to_string_lossy().to_string());
    p.text(
        egui::pos2(rect.left() + 4.0 + indent, name_y),
        Align2::LEFT_TOP,
        fsx::cut(&name, ((rect.width() - 150.0) / 7.0) as usize),
        FontId::proportional(if sub { 11.0 } else { 11.5 }),
        if sub { t.muted } else { t.text },
    );
    p.text(
        egui::pos2(rect.left() + 4.0 + indent, path_y),
        Align2::LEFT_TOP,
        fsx::cut(
            &format!("{} · {} 个文件", d.path.to_string_lossy(), fsx::human_count(d.files)),
            ((rect.width() - indent) / 5.2) as usize,
        ),
        FontId::proportional(9.0),
        t.faint,
    );
    // 右侧体积与「可迁移」标签：纵向对齐名称行，彼此不重叠。
    p.text(
        egui::pos2(rect.right() - 6.0, name_y + 1.0),
        Align2::RIGHT_TOP,
        fsx::human_size(d.bytes),
        FontId::proportional(if sub { 11.5 } else { 12.0 }),
        if sub { t.faint } else { t.muted },
    );
    if d.migratable && d.bytes > 2 * 1024 * 1024 * 1024 {
        let label = "可迁移";
        let g = p.layout_no_wrap(label.to_string(), FontId::proportional(9.0), t.accent);
        let cw = g.size().x + 10.0;
        let crect = Rect::from_min_size(
            egui::pos2(rect.right() - 70.0 - cw, path_y - 1.0),
            Vec2::new(cw, 15.0),
        );
        p.rect_filled(crect, CornerRadius::same(4), t.accent_soft);
        p.text(crect.center(), Align2::CENTER_CENTER, label, FontId::proportional(9.0), t.accent);
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        winapi::open_folder(&d.path.to_string_lossy());
    }
    if !sub {
        theme::hr(ui, t);
    }
}

#[cfg(target_os = "windows")]
fn draw_checkbox(p: &egui::Painter, rect: Rect, checked: bool, hovered: bool, t: &Theme) {
    if checked {
        p.rect_filled(rect, CornerRadius::same(5), t.accent);
        let a = egui::pos2(rect.left() + 4.5, rect.center().y + 0.5);
        let b = egui::pos2(rect.left() + 7.5, rect.bottom() - 4.5);
        let c = egui::pos2(rect.right() - 4.0, rect.top() + 5.0);
        p.add(egui::Shape::line(
            vec![a, b, c],
            Stroke::new(1.9_f32, Color32::WHITE),
        ));
    } else {
        p.rect(
            rect,
            CornerRadius::same(5),
            if hovered { t.sunken } else { Color32::TRANSPARENT },
            Stroke::new(1.3_f32, if hovered { t.accent } else { t.border }),
            StrokeKind::Inside,
        );
    }
}

#[cfg(target_os = "windows")]
fn draw_chevron(p: &egui::Painter, rect: Rect, open: f32, color: Color32) {
    let c = rect.center();
    let s = 3.6;
    if open > 0.5 {
        p.add(egui::Shape::line(
            vec![
                egui::pos2(c.x - s, c.y + 1.6),
                egui::pos2(c.x, c.y - 2.0),
                egui::pos2(c.x + s, c.y + 1.6),
            ],
            Stroke::new(1.6_f32, color),
        ));
    } else {
        p.add(egui::Shape::line(
            vec![
                egui::pos2(c.x - s, c.y - 2.0),
                egui::pos2(c.x, c.y + 1.6),
                egui::pos2(c.x + s, c.y - 2.0),
            ],
            Stroke::new(1.6_f32, color),
        ));
    }
}

// ── 入口 ────────────────────────────────────────────────────────────────

#[cfg(target_os = "windows")]
fn run() -> eframe::Result<()> {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../resources/disksweep-icon.png"))
        .ok();
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1010.0, 680.0])
        .with_min_inner_size([880.0, 600.0])
        .with_title("DiskSweep · C 盘空间清扫");
    if let Some(icon) = icon {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "DiskSweep",
        options,
        Box::new(|cc| {
            theme::configure(cc);
            Ok(Box::new(App::new()))
        }),
    )
}

#[cfg(target_os = "windows")]
fn main() {
    std::panic::set_hook(Box::new(|info| {
        let msg = format!("{info}");
        let _ = std::fs::write(std::env::temp_dir().join("disksweep-panic.txt"), msg);
    }));
    if let Err(e) = run() {
        eprintln!("DiskSweep 启动失败: {e}");
    }
}

#[cfg(not(target_os = "windows"))]
fn main() {
    eprintln!("DiskSweep 仅支持 Windows 11（64 位）。其它系统请查看 README 的说明。");
}
