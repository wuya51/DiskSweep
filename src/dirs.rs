//! 大目录 / 大文件排行：一次遍历同时算出「一级目录」「二级目录」与超大文件。
#![cfg(target_os = "windows")]

use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::fsx::{self, Counter};

#[derive(Clone)]
pub struct BigDir {
    pub path: PathBuf,
    pub bytes: u64,
    pub files: u64,
    pub depth: u8,
    pub migratable: bool,
}

#[derive(Clone)]
pub struct BigFile {
    pub path: PathBuf,
    pub bytes: u64,
}

pub enum Msg {
    /// 进度快照：已扫文件数、已扫字节、当前目录
    #[allow(dead_code)]
    Progress(u64, u64, String),
    Dir(BigDir),
    File(BigFile),
    #[allow(dead_code)]
    Done(u64),
}

/// 是否适合用 DirLink 迁移：系统目录、顶层目录（太宽泛）一律不建议
pub fn is_migratable(path: &Path) -> bool {
    let s = path.to_string_lossy().to_lowercase();
    let s = s.trim_end_matches('\\');
    let blocked = [
        "c:\\windows",
        "c:\\program files",
        "c:\\programdata",
        "c:\\users\\public",
        "c:\\users\\default",
        "c:\\$recycle.bin",
        "c:\\system volume information",
        "c:\\recovery",
        "c:\\perflogs",
        "c:\\onedrivetemp",
    ];
    if blocked.iter().any(|b| s == *b || s.starts_with(&format!("{b}\\"))) {
        return false;
    }
    // 用户主目录与顶层目录不整体迁移
    let parts: Vec<&str> = s.split('\\').collect();
    if parts.len() <= 3 {
        return false;
    }
    // AppData 下的系统目录不迁移
    if s.contains("\\appdata\\local\\microsoft")
        || s.contains("\\appdata\\roaming\\microsoft")
        || s.contains("\\appdata\\locallow\\")
    {
        return false;
    }
    true
}

const BIG_FILE: u64 = 200 * 1024 * 1024;

struct Shared {
    files: Counter,
    cur: Mutex<String>,
}

fn scan_branch(
    dir: &Path,
    depth: u8,
    sh: &Shared,
    tx: &mpsc::Sender<Msg>,
    cancel: &AtomicBool,
) -> (u64, u64) {
    let mut total = 0u64;
    let mut count = 0u64;
    let Ok(rd) = std::fs::read_dir(dir) else { return (0, 0) };
    for ent in rd.flatten() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let Ok(md) = ent.metadata() else { continue };
        if md.file_attributes() & fsx::REPARSE_POINT != 0 {
            continue;
        }
        if md.is_dir() {
            if depth < 2 {
                let (b, c) = scan_branch(&ent.path(), depth + 1, sh, tx, cancel);
                total += b;
                count += c;
                if depth == 1 && b > 0 {
                    let _ = tx.send(Msg::Dir(BigDir {
                        migratable: is_migratable(&ent.path()),
                        path: ent.path(),
                        bytes: b,
                        files: c,
                        depth: 2,
                    }));
                }
            } else {
                let st = fsx::size_of(&ent.path(), cancel);
                total += st.bytes;
                count += st.files;
            }
        } else {
            let len = md.len();
            total += len;
            count += 1;
            if len >= BIG_FILE {
                let _ = tx.send(Msg::File(BigFile { path: ent.path(), bytes: len }));
            }
        }
    }
    sh.files.bump(count, total);
    (total, count)
}

/// 扫描一个磁盘根（如 `C:\`）
pub fn spawn_scan(root: String) -> (Receiver<Msg>, Arc<AtomicBool>) {
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let c2 = cancel.clone();
    std::thread::spawn(move || {
        let started = Instant::now();
        let sh = Arc::new(Shared { files: Counter::default(), cur: Mutex::new(String::new()) });

        // 进度心跳线程
        let (ptx, prx) = mpsc::channel::<()>();
        {
            let sh = sh.clone();
            let tx = tx.clone();
            let cancel = c2.clone();
            std::thread::spawn(move || loop {
                if prx.try_recv().is_ok() || cancel.load(Ordering::Relaxed) {
                    break;
                }
                let (f, b) = sh.files.read();
                let cur = sh.cur.lock().map(|s| s.clone()).unwrap_or_default();
                if tx.send(Msg::Progress(f, b, cur)).is_err() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(220));
            });
        }

        let root_path = PathBuf::from(&root);
        let mut first: Vec<PathBuf> = Vec::new();
        let mut root_files_bytes = 0u64;
        if let Ok(rd) = std::fs::read_dir(&root_path) {
            for ent in rd.flatten() {
                let Ok(md) = ent.metadata() else { continue };
                if md.file_attributes() & fsx::REPARSE_POINT != 0 {
                    continue;
                }
                if md.is_dir() {
                    first.push(ent.path());
                } else {
                    root_files_bytes += md.len();
                    if md.len() >= BIG_FILE {
                        let _ = tx.send(Msg::File(BigFile { path: ent.path(), bytes: md.len() }));
                    }
                }
            }
        }
        let _ = root_files_bytes;

        let workers = std::thread::available_parallelism()
            .map(|v| v.get())
            .unwrap_or(4)
            .clamp(2, 8);
        let queue = Arc::new(Mutex::new(first));
        let mut handles = Vec::new();
        for _ in 0..workers {
            let q = queue.clone();
            let tx = tx.clone();
            let sh = sh.clone();
            let cn = c2.clone();
            handles.push(std::thread::spawn(move || loop {
                if cn.load(Ordering::Relaxed) {
                    break;
                }
                let dir = {
                    let mut q = q.lock().unwrap();
                    if q.is_empty() {
                        break;
                    }
                    q.remove(0)
                };
                if let Ok(mut c) = sh.cur.lock() {
                    *c = dir.to_string_lossy().to_string();
                }
                let (bytes, files) = scan_branch(&dir, 1, &sh, &tx, &cn);
                if bytes > 0 {
                    let _ = tx.send(Msg::Dir(BigDir {
                        migratable: is_migratable(&dir),
                        path: dir,
                        bytes,
                        files,
                        depth: 1,
                    }));
                }
            }));
        }
        for h in handles {
            let _ = h.join();
        }
        let _ = ptx.send(());
        let _ = tx.send(Msg::Done(started.elapsed().as_secs()));
    });
    (rx, cancel)
}
