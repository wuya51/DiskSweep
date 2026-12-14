//! 文件系统工具：大小统计、环境变量展开、通配匹配、强制删除。
//!
//! 全部走 std（Windows 上 std 会自动使用 `\\?\` 前缀，天然支持长路径），
//! 不引入额外 crate，保证体积与启动速度。
#![cfg(target_os = "windows")]

use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub const REPARSE_POINT: u32 = 0x400;

#[derive(Clone, Copy, Default, Debug)]
pub struct SizeStat {
    pub bytes: u64,
    pub files: u64,
    pub dirs: u64,
    pub denied: u64,
}

impl SizeStat {
    pub fn add(&mut self, o: SizeStat) {
        self.bytes += o.bytes;
        self.files += o.files;
        self.dirs += o.dirs;
        self.denied += o.denied;
    }
}

/// 递归统计大小。跳过符号链接/目录联接（避免重复计数与死循环）。
pub fn size_of(root: &Path, cancel: &AtomicBool) -> SizeStat {
    let mut stat = SizeStat::default();
    let meta = match std::fs::symlink_metadata(root) {
        Ok(m) => m,
        Err(_) => {
            stat.denied = 1;
            return stat;
        }
    };
    if meta.file_type().is_file() {
        stat.bytes = meta.len();
        stat.files = 1;
        return stat;
    }
    if !meta.is_dir() {
        return stat;
    }
    // 显式栈，避免深层目录爆栈
    let mut stack: Vec<PathBuf> = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let rd = match std::fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(_) => {
                stat.denied += 1;
                continue;
            }
        };
        for ent in rd {
            let Ok(ent) = ent else {
                stat.denied += 1;
                continue;
            };
            let Ok(md) = ent.metadata() else {
                stat.denied += 1;
                continue;
            };
            if md.file_attributes() & REPARSE_POINT != 0 {
                continue;
            }
            if md.is_dir() {
                stat.dirs += 1;
                stack.push(ent.path());
            } else {
                stat.files += 1;
                stat.bytes += md.len();
            }
        }
    }
    stat
}

// ── 环境变量与通配 ──────────────────────────────────────────────────────

/// 展开 `%TEMP%` 这类环境变量；失败保留原样
pub fn expand_env(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == '%' {
            if let Some(end) = bytes[i + 1..].iter().position(|&c| c == '%') {
                let name: String = bytes[i + 1..i + 1 + end].iter().collect();
                if !name.is_empty() {
                    if let Ok(v) = std::env::var(&name) {
                        out.push_str(&v);
                        i += end + 2;
                        continue;
                    }
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

/// 简易通配：`*` 匹配任意段，`?` 匹配单字符。大小写不敏感。
pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (usize::MAX, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = pi;
            mark = ti;
            pi += 1;
        } else if star != usize::MAX {
            pi = star + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// 展开一个目标模板（可能含 `*`），返回实际存在的条目。
///
/// 只支持「某一级目录名含通配」的情况，足够覆盖浏览器 profile 这类路径。
pub fn resolve_target(template: &str) -> Vec<PathBuf> {
    let expanded = expand_env(template);
    if !expanded.contains('*') && !expanded.contains('?') {
        let p = PathBuf::from(&expanded);
        return if p.exists() { vec![p] } else { Vec::new() };
    }
    // 逐级展开
    let mut current: Vec<PathBuf> = Vec::new();
    let (first, rest) = match expanded.split_once('\\') {
        Some((a, b)) => (a.to_string(), b.split('\\').map(|s| s.to_string()).collect::<Vec<_>>()),
        None => (expanded.clone(), Vec::new()),
    };
    let head = if first.ends_with(':') { format!("{first}\\") } else { first };
    current.push(PathBuf::from(head));
    for seg in rest {
        let mut next = Vec::new();
        for base in &current {
            if seg.contains('*') || seg.contains('?') {
                let Ok(rd) = std::fs::read_dir(base) else { continue };
                for ent in rd.flatten() {
                    let name = ent.file_name().to_string_lossy().to_string();
                    if wildcard_match(&seg, &name) {
                        next.push(ent.path());
                    }
                }
            } else {
                let p = base.join(&seg);
                if p.exists() {
                    next.push(p);
                }
            }
        }
        current = next;
        if current.is_empty() {
            break;
        }
    }
    current
}

// ── 删除 ────────────────────────────────────────────────────────────────

fn clear_readonly(path: &Path) {
    if let Ok(md) = std::fs::symlink_metadata(path) {
        let mut perms = md.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            let _ = std::fs::set_permissions(path, perms);
        }
    }
}

/// 永久删除（文件或整棵目录）。返回失败条目数。
///
/// 快路径：先直接删文件（一次系统调用）；失败才判断是不是目录/只读，
/// 上万个小文件的缓存目录用这种方式能快一个数量级。
pub fn remove_path(path: &Path) -> u64 {
    if std::fs::remove_file(path).is_ok() {
        return 0;
    }
    let md = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(_) => return 1,
    };
    if md.is_dir() {
        // 目录联接只删链接本身，绝不深入目标
        if md.file_attributes() & REPARSE_POINT != 0 {
            return if std::fs::remove_dir(path).is_ok() { 0 } else { 1 };
        }
        if std::fs::remove_dir_all(path).is_ok() {
            return 0;
        }
        return force_remove_dir(path, 0);
    }
    clear_readonly(path);
    if std::fs::remove_file(path).is_ok() { 0 } else { 1 }
}

/// 逐层清只读属性后再删，返回失败数
fn force_remove_dir(dir: &Path, depth: u32) -> u64 {
    if depth > 64 {
        return 1;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return 1 };
    let mut fail = 0u64;
    for ent in rd.flatten() {
        let p = ent.path();
        let Ok(md) = std::fs::symlink_metadata(&p) else {
            fail += 1;
            continue;
        };
        if md.is_dir() && md.file_attributes() & REPARSE_POINT == 0 {
            fail += force_remove_dir(&p, depth + 1);
            clear_readonly(&p);
            if std::fs::remove_dir(&p).is_err() {
                fail += 1;
            }
        } else {
            clear_readonly(&p);
            let r = if md.is_dir() {
                std::fs::remove_dir(&p)
            } else {
                std::fs::remove_file(&p)
            };
            if r.is_err() {
                fail += 1;
            }
        }
    }
    clear_readonly(dir);
    if std::fs::remove_dir(dir).is_err() {
        fail += 1;
    }
    fail
}

/// 目录下第一层条目（用于「清内容、留目录」）
pub fn children(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    rd.flatten().map(|e| e.path()).collect()
}

// ── 显示 ────────────────────────────────────────────────────────────────

pub fn human_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    if b < KB * KB {
        format!("{:.1} KB", b / KB)
    } else if b < KB * KB * KB {
        format!("{:.1} MB", b / (KB * KB))
    } else if b < KB * KB * KB * KB {
        format!("{:.2} GB", b / (KB * KB * KB))
    } else {
        format!("{:.2} TB", b / (KB * KB * KB * KB))
    }
}

/// 文件数（万为单位，避免一长串数字）
pub fn human_count(n: u64) -> String {
    if n >= 100_000 {
        format!("{:.0} 万", n as f64 / 10_000.0)
    } else if n >= 10_000 {
        format!("{:.1} 万", n as f64 / 10_000.0)
    } else {
        n.to_string()
    }
}

/// 按字符截断（中文安全）
pub fn cut(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// 原子累加辅助（并行扫描进度用）
#[derive(Default)]
pub struct Counter {
    pub files: AtomicU64,
    pub bytes: AtomicU64,
}

impl Counter {
    pub fn bump(&self, files: u64, bytes: u64) {
        self.files.fetch_add(files, Ordering::Relaxed);
        self.bytes.fetch_add(bytes, Ordering::Relaxed);
    }
    pub fn read(&self) -> (u64, u64) {
        (self.files.load(Ordering::Relaxed), self.bytes.load(Ordering::Relaxed))
    }
}
