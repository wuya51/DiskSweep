//! 扫描编排：多线程统计每条规则的占用，边扫边汇报（UI 增量刷新）。
#![cfg(target_os = "windows")]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::fsx::{self, SizeStat};
use crate::rules::{Rule, RULES};

#[derive(Clone)]
pub struct Target {
    pub path: PathBuf,
    pub bytes: u64,
    #[allow(dead_code)]
    pub files: u64,
}

#[derive(Clone)]
pub struct Item {
    pub idx: usize,
    pub rule: &'static Rule,
    pub targets: Vec<Target>,
    pub bytes: u64,
    #[allow(dead_code)]
    pub files: u64,
}

impl Item {
    pub fn exists(&self) -> bool {
        !self.targets.is_empty()
    }
}

pub enum Msg {
    Item(Item),
    /// 全部规则扫完，附带耗时
    #[allow(dead_code)]
    Done(u64),
}

fn scan_one(idx: usize, cancel: &AtomicBool) -> Item {
    let rule = &RULES[idx];
    if rule.id == "recycle-bin" {
        // 回收站统计所有固定盘（C:/D/E/…），每盘一个占位条目，界面能看到各自的占用。
        let mut targets = Vec::new();
        let mut bytes = 0u64;
        let mut files = 0u64;
        for d in crate::winapi::fixed_drives() {
            let rb = PathBuf::from(format!("{}$Recycle.Bin", d.root));
            let st = if rb.is_dir() { fsx::size_of(&rb, cancel) } else { SizeStat::default() };
            bytes += st.bytes;
            files += st.files;
            if st.bytes > 0 || st.files > 0 {
                let letter = d.root.chars().next().unwrap_or('C');
                targets.push(Target {
                    path: PathBuf::from(format!("{letter} 盘回收站")),
                    bytes: st.bytes,
                    files: st.files,
                });
            }
        }
        return Item { idx, rule, bytes, files, targets };
    }

    let mut targets = Vec::new();
    let mut bytes = 0u64;
    let mut files = 0u64;
    for p in crate::rules::resolve(rule) {
        let st = fsx::size_of(&p, cancel);
        bytes += st.bytes;
        files += st.files;
        targets.push(Target { path: p, bytes: st.bytes, files: st.files });
    }
    Item { idx, rule, targets, bytes, files }
}

/// 启动全量扫描，返回消息通道。所有线程退出后通道关闭。
pub fn spawn_scan() -> (Receiver<Msg>, Arc<AtomicBool>) {
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let c2 = cancel.clone();
    std::thread::spawn(move || {
        let started = Instant::now();
        let workers = std::thread::available_parallelism()
            .map(|v| v.get())
            .unwrap_or(4)
            .clamp(2, 8);
        let queue = Arc::new(Mutex::new((0..RULES.len()).collect::<Vec<usize>>()));
        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            let tx: Sender<Msg> = tx.clone();
            let q = queue.clone();
            let cn = c2.clone();
            handles.push(std::thread::spawn(move || loop {
                if cn.load(Ordering::Relaxed) {
                    break;
                }
                let idx = {
                    let mut q = q.lock().unwrap();
                    if q.is_empty() {
                        break;
                    }
                    q.remove(0)
                };
                let item = scan_one(idx, &cn);
                if tx.send(Msg::Item(item)).is_err() {
                    break;
                }
            }));
        }
        for h in handles {
            let _ = h.join();
        }
        let _ = tx.send(Msg::Done(started.elapsed().as_secs()));
    });
    let cancel_for_ui = cancel.clone();
    (rx, cancel_for_ui)
}

/// 重新统计所有固定盘回收站当前占用，供清理前后核对真实释放量。
pub fn recycle_bin_bytes(cancel: &AtomicBool) -> u64 {
    let mut total = 0u64;
    for d in crate::winapi::fixed_drives() {
        let rb = PathBuf::from(format!("{}$Recycle.Bin", d.root));
        if rb.is_dir() {
            total += fsx::size_of(&rb, cancel).bytes;
        }
    }
    total
}

/// 估算总览需要的大块占用（只读展示，不进清理列表）
pub struct BigSystem {
    pub name: &'static str,
    pub path: String,
    pub bytes: u64,
    pub note: &'static str,
}

/// 系统关键大文件：只做展示与说明，不提供删除
pub fn system_big_files(cancel: &AtomicBool) -> Vec<BigSystem> {
    let mut out = Vec::new();
    let items: [(&'static str, &'static str, &'static str); 4] = [
        ("休眠文件", "C:\\hiberfil.sys", "与内存等大。关闭休眠可释放：powercfg /h off"),
        ("页面文件", "C:\\pagefile.sys", "虚拟内存，建议保留，可在系统设置里移到其它盘"),
        ("交换文件", "C:\\swapfile.sys", "供商店应用使用的交换文件，系统托管"),
        ("内存转储", "C:\\Windows\\MEMORY.DMP", "蓝屏完整转储，排障后可删"),
    ];
    for (name, path, note) in items {
        let p = std::path::Path::new(path);
        let bytes = match std::fs::metadata(p) {
            Ok(md) => md.len(),
            Err(_) => {
                if p.is_dir() {
                    fsx::size_of(p, cancel).bytes
                } else {
                    0
                }
            }
        };
        if bytes > 0 {
            out.push(BigSystem { name, path: path.to_string(), bytes, note });
        }
    }
    out
}
