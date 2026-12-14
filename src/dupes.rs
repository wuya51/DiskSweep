//! 重复文件查找（同名同大小粗筛 + 头尾采样哈希确认）。
//!
//! 思路：
//! 1. 递归遍历目录，按 (文件名, 大小) 建索引；只有大小相同且同名才可能是副本；
//! 2. 对候选组读文件头 64KB + 尾 64KB + 大小做快速哈希，确认内容一致；
//! 3. 只做「疑似」判断并交给用户决定删哪个，绝不自动删除。
#![cfg(target_os = "windows")]

use std::collections::HashMap;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

use crate::fsx;

#[derive(Clone)]
pub struct DupGroup {
    /// 文件名（同组一致）
    pub name: String,
    /// 单个文件大小
    pub bytes: u64,
    /// 该组的全部路径
    pub paths: Vec<PathBuf>,
    /// 可释放量 = (份数 - 1) * 单大小
    pub wasted: u64,
}

pub enum Msg {
    /// 扫描进度：(已看文件数)
    Progress(u64),
    Group(DupGroup),
    Done,
}

/// FNV-1a 风格哈希，配合头尾采样足以区分绝大多数缓存/媒体副本。
fn sample_hash(path: &Path, size: u64) -> Option<u64> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut buf = [0u8; 64 * 1024];
    let mix = |b: &[u8], h: &mut u64| {
        for &x in b {
            *h ^= x as u64;
            *h = h.wrapping_mul(0x100_0000_01b3);
        }
    };
    let n = f.read(&mut buf).ok()?;
    mix(&buf[..n], &mut h);
    if size > buf.len() as u64 {
        f.seek(SeekFrom::End(-(buf.len() as i64))).ok()?;
        let n = f.read(&mut buf).ok()?;
        mix(&buf[..n], &mut h);
    }
    h ^= size;
    Some(h)
}

/// 后台扫描。`min_bytes` 过滤小文件，避免把海量几 KB 的配置也算进来。
pub fn spawn_scan(root: PathBuf, min_bytes: u64, cancel: Arc<AtomicBool>) -> (Receiver<Msg>, Arc<AtomicBool>) {
    let (tx, rx) = mpsc::channel();
    let c2 = cancel.clone();
    std::thread::spawn(move || {
        // key = (小写文件名, 大小) -> 路径列表
        let mut index: HashMap<(String, u64), Vec<PathBuf>> = HashMap::new();
        let mut stack = vec![root];
        let mut seen = 0u64;
        let mut last_report = 0u64;
        while let Some(dir) = stack.pop() {
            if c2.load(Ordering::Relaxed) {
                break;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for ent in rd.flatten() {
                if c2.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(md) = ent.metadata() else { continue };
                // 跳过目录联接 / 符号链接，避免顺链删到别的盘
                if md.file_attributes() & fsx::REPARSE_POINT != 0 {
                    continue;
                }
                if md.is_dir() {
                    stack.push(ent.path());
                } else if md.is_file() && md.len() >= min_bytes {
                    let name = ent.file_name().to_string_lossy().to_lowercase();
                    index.entry((name, md.len())).or_default().push(ent.path());
                    seen += 1;
                    if seen - last_report >= 200 {
                        last_report = seen;
                        let _ = tx.send(Msg::Progress(seen));
                    }
                }
            }
        }
        if c2.load(Ordering::Relaxed) {
            let _ = tx.send(Msg::Done);
            return;
        }
        let _ = tx.send(Msg::Progress(seen));

        // 对同名同大小的候选做采样哈希确认
        let mut groups: Vec<DupGroup> = Vec::new();
        for ((name, bytes), paths) in index {
            if paths.len() < 2 || c2.load(Ordering::Relaxed) {
                continue;
            }
            // 同组内按哈希分桶，避免"同名不同内容"被误判
            let mut buckets: HashMap<u64, Vec<PathBuf>> = HashMap::new();
            for p in &paths {
                if let Some(h) = sample_hash(p, bytes) {
                    buckets.entry(h).or_default().push(p.clone());
                }
            }
            for (_, same) in buckets {
                if same.len() < 2 {
                    continue;
                }
                let wasted = bytes * (same.len() as u64 - 1);
                groups.push(DupGroup {
                    name: name.clone(),
                    bytes,
                    paths: same,
                    wasted,
                });
            }
        }
        groups.sort_by(|a, b| b.wasted.cmp(&a.wasted));
        for g in groups.into_iter().take(120) {
            if c2.load(Ordering::Relaxed) {
                break;
            }
            let _ = tx.send(Msg::Group(g));
        }
        let _ = tx.send(Msg::Done);
    });
    (rx, cancel)
}
