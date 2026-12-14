//! 清理执行：按规则删除、可选回收站、临时停用服务、统计实际释放量。
#![cfg(target_os = "windows")]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

use crate::fsx;
use crate::rules::Mode;
use crate::scan::Item;
use crate::winapi;

#[derive(Clone, Copy)]
pub struct Opts {
    /// true = 进回收站（可还原，慢）；false = 直接删除
    pub trash: bool,
}

#[derive(Clone, Copy, Default)]
pub struct Outcome {
    pub freed: u64,
    pub failed: u64,
}

pub enum Msg {
    Begin(usize),
    /// 第 idx 项已清理完成，freed 为该项实际释放量
    Done(usize, u64),
    Finished(Vec<Outcome>),
}

/// 规则要删的具体条目：`Contents` 取目录下的第一层，`Whole` 取目录本身
fn collect_targets(item: &Item) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for t in &item.targets {
        match item.rule.mode {
            Mode::Contents => {
                if t.path.is_dir() {
                    out.extend(fsx::children(&t.path));
                } else if t.path.exists() {
                    out.push(t.path.clone());
                }
            }
            Mode::Whole => {
                if t.path.exists() {
                    // 回收站规则的占位路径不是真实目录
                    if t.path.to_string_lossy().starts_with("C 盘回收站") {
                        continue;
                    }
                    out.push(t.path.clone());
                }
            }
        }
    }
    out
}

fn clean_one(item: &Item, opts: Opts, cancel: &AtomicBool, admin: bool) -> Outcome {
    let before = item.bytes;

    // 回收站走专用接口（一次清空，比逐项删快得多）
    if item.rule.id == "recycle-bin" {
        let ok = winapi::empty_recycle_bin();
        return Outcome {
            freed: if ok { before } else { 0 },
            failed: if ok { 0 } else { 1 },
        };
    }

    let paths = collect_targets(item);
    if paths.is_empty() {
        return Outcome::default();
    }

    // 更新缓存要先停服务，否则文件被锁住删不掉
    let mut stopped: Vec<&'static str> = Vec::new();
    if !item.rule.services.is_empty() && admin {
        for s in item.rule.services {
            if winapi::service_stop(s, 6000) {
                stopped.push(s);
            }
        }
    }

    let failed = if opts.trash {
        remove_via_recycle_bin(&paths)
    } else {
        remove_all(&paths, cancel)
    };

    for s in stopped {
        winapi::service_start(s);
    }

    // 重新统计剩余，前后差值才是真实释放（被占用的文件不会被算进去）
    let remaining: u64 = item
        .targets
        .iter()
        .filter(|t| t.path.exists())
        .map(|t| fsx::size_of(&t.path, &AtomicBool::new(false)).bytes)
        .sum();
    Outcome { freed: before.saturating_sub(remaining), failed }
}

fn remove_via_recycle_bin(paths: &[PathBuf]) -> u64 {
    // 回收站接口对单项路径有 260 字符限制，超长的退回直接删除
    let (short, long): (Vec<&PathBuf>, Vec<&PathBuf>) = paths
        .iter()
        .partition(|p| p.to_string_lossy().chars().count() < 250);
    let mut failed = 0u64;
    if !short.is_empty() {
        let list: Vec<String> = short.iter().map(|p| p.to_string_lossy().to_string()).collect();
        if winapi::recycle(&list).is_err() {
            for p in short {
                failed += fsx::remove_path(p);
            }
        }
    }
    for p in long {
        failed += fsx::remove_path(p);
    }
    failed
}

/// 上万个小文件逐个删很慢（杀软还会逐个扫描），按分片并行
fn remove_all(paths: &[PathBuf], cancel: &AtomicBool) -> u64 {
    let threads = if paths.len() >= 128 {
        std::thread::available_parallelism()
            .map(|v| v.get())
            .unwrap_or(4)
            .clamp(2, 4)
    } else {
        1
    };
    if threads <= 1 {
        let mut failed = 0u64;
        for p in paths {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            failed += fsx::remove_path(p);
        }
        return failed;
    }
    let chunk = paths.len().div_ceil(threads);
    let sums: Vec<u64> = std::thread::scope(|s| {
        let handles: Vec<_> = paths
            .chunks(chunk)
            .map(|part| {
                s.spawn(move || {
                    let mut f = 0u64;
                    for p in part {
                        if cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        f += fsx::remove_path(p);
                    }
                    f
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap_or(0)).collect()
    });
    sums.into_iter().sum()
}

/// 在后台线程执行清理
pub fn spawn_clean(items: Vec<Item>, opts: Opts) -> (Receiver<Msg>, Arc<AtomicBool>) {
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let c2 = cancel.clone();
    std::thread::spawn(move || {
        let admin = winapi::is_admin();
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            if c2.load(Ordering::Relaxed) {
                break;
            }
            let _ = tx.send(Msg::Begin(item.idx));
            let r = clean_one(&item, opts, &c2, admin);
            let _ = tx.send(Msg::Done(item.idx, r.freed));
            out.push(r);
        }
        let _ = tx.send(Msg::Finished(out));
    });
    (rx, cancel)
}
