//! 卸载残留检测。
//!
//! 思路：读卸载表里所有「已安装程序」的名字、发布者与安装位置，
//! 再与 Program Files / Program Files (x86) / %LOCALAPPDATA%\Programs 下的实际目录对照。
//! 名字与安装位置都对不上、且目录里已经没有可执行文件的，基本就是当年卸载没扫干净的残留。
//!
//! 这里只做「疑似」判定并交给用户确认，绝不自动删除。
#![cfg(target_os = "windows")]

use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

use crate::fsx;
use crate::reg;
use crate::verinfo;

pub struct Installed {
    pub name: String,
    pub publisher: String,
    pub locations: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Program Files 下的安装目录残留（准确率高）
    ProgramDir,
    /// AppData / ProgramData 下的数据目录残留（误报率略高）
    UserData,
}

#[derive(Clone)]
pub struct Orphan {
    pub path: PathBuf,
    pub name: String,
    pub bytes: u64,
    pub files: u64,
    pub idle_days: u64,
    pub kind: Kind,
    /// 0-5，越高越确定是残留（排序参考，暂未在列表单独展示）
    #[allow(dead_code)]
    pub score: u8,
    pub reason: String,
    /// 目录里最后一个 exe 的描述（用于让用户判断这是什么软件留下的）
    pub hint: String,
}

fn norm(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_alphanumeric() {
            for lc in c.to_lowercase() {
                out.push(lc);
            }
        }
    }
    out
}

fn path_norm(p: &str) -> String {
    p.replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// 目录与某个已安装程序是否有关联。
///
/// `loose` 用于 AppData/ProgramData 下的数据目录：目录名常是发布者（Tencent、Adobe），
/// 反向往发布者全名里找也算相关，宁可漏报不误报。
fn related(
    dir_name: &str,
    dir_path: &Path,
    installed: &[Installed],
    loose: bool,
) -> Option<String> {
    let dn = norm(dir_name);
    let dp = path_norm(&dir_path.to_string_lossy());
    for ins in installed {
        for loc in &ins.locations {
            let l = path_norm(loc);
            if l.is_empty() || l.len() < 4 {
                continue;
            }
            if l == dp || dp.starts_with(&format!("{l}\\")) || l.starts_with(&format!("{dp}\\")) {
                return Some(format!("安装位置与「{}」一致", ins.name));
            }
        }
        let nn = norm(&ins.name);
        if nn.len() >= 4 && dn.len() >= 4 && (nn.contains(&dn) || dn.contains(&nn)) {
            return Some(format!("名称与「{}」相符", ins.name));
        }
        let pn = norm(&ins.publisher);
        if pn.len() >= 5 && dn.len() >= 4 {
            if dn.contains(&pn) {
                return Some(format!("目录名包含发布者「{}」", ins.publisher));
            }
            if loose && pn.contains(&dn) {
                return Some(format!("可能是「{}」的数据目录", ins.name));
            }
        }
    }
    None
}

/// 目录里最浅的几个 exe 的文件描述（给用户看"这是谁留下的"）
fn peek_exe(dir: &Path) -> (bool, String) {
    let mut found_any = false;
    let mut hint = String::new();
    let mut stack = vec![(dir.to_path_buf(), 0usize)];
    let mut checked = 0;
    while let Some((d, depth)) = stack.pop() {
        if depth > 2 || checked >= 6 {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for ent in rd.flatten() {
            if checked >= 6 {
                break;
            }
            let p = ent.path();
            let Ok(md) = ent.metadata() else { continue };
            if md.file_attributes() & fsx::REPARSE_POINT != 0 {
                continue;
            }
            if md.is_dir() {
                stack.push((p, depth + 1));
            } else if p.extension().map(|e| e.eq_ignore_ascii_case("exe")).unwrap_or(false) {
                found_any = true;
                checked += 1;
                if hint.is_empty() {
                    if let Some(d) = verinfo::description(&p.to_string_lossy()) {
                        hint = d;
                    }
                }
            }
        }
    }
    (found_any, hint)
}

fn idle_days(dir: &Path) -> u64 {
    let Ok(md) = std::fs::metadata(dir) else { return 0 };
    let Ok(modified) = md.modified() else { return 0 };
    let Ok(now) = SystemTime::now().duration_since(UNIX_EPOCH) else { return 0 };
    let Ok(mt) = modified.duration_since(UNIX_EPOCH) else { return 0 };
    now.as_secs().saturating_sub(mt.as_secs()) / 86_400
}

const SYSTEM_DIRS: &[&str] = &[
    "microsoft",
    "windowsapps",
    "windows",
    "common files",
    "internet explorer",
    "modifiablewindowsapps",
    "reference assemblies",
    "uninstall information",
    "dotnet",
    "msbuild",
    "windows defender",
    "windows mail",
    "windows media player",
    "windows multimedia platform",
    "windows nt",
    "windows photo viewer",
    "windows portable devices",
    "windows security",
    "windows sidebar",
    "windows synchronization",
    "windows system32",
    "windows powerShell",
    "xbox",
];

fn is_system_dir(name: &str) -> bool {
    let n = name.trim().to_lowercase();
    SYSTEM_DIRS.iter().any(|s| n == *s || n.starts_with(&format!("{s} ")))
}

pub fn installed_programs() -> Vec<Installed> {
    const ROOTS: [(&str, *mut std::ffi::c_void); 3] = [
        ("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall", HKEY_LOCAL_MACHINE),
        ("SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall", HKEY_LOCAL_MACHINE),
        ("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall", HKEY_CURRENT_USER),
    ];
    let mut out: Vec<Installed> = Vec::new();
    for (root_path, root) in ROOTS {
        for key in reg::enum_subkeys(root, root_path) {
            let sub = format!("{root_path}\\{key}");
            let Some(name) = reg::get_string(root, &sub, "DisplayName") else { continue };
            if name.trim().is_empty() {
                continue;
            }
            let publisher = reg::get_string(root, &sub, "Publisher").unwrap_or_default();
            let mut locations = Vec::new();
            if let Some(loc) = reg::get_string(root, &sub, "InstallLocation") {
                if loc.trim().len() > 3 {
                    locations.push(loc.trim().to_string());
                }
            }
            if let Some(icon) = reg::get_string(root, &sub, "DisplayIcon") {
                let p = icon.trim_matches('"').split(',').next().unwrap_or("").to_string();
                if let Some(idx) = p.rfind('\\') {
                    locations.push(p[..idx].to_string());
                }
            }
            out.push(Installed { name: name.trim().to_string(), publisher, locations });
        }
    }
    out
}

fn candidate_roots() -> Vec<(PathBuf, Kind)> {
    let mut out = Vec::new();
    for p in ["C:\\Program Files", "C:\\Program Files (x86)"] {
        let pb = PathBuf::from(p);
        if pb.is_dir() {
            out.push((pb, Kind::ProgramDir));
        }
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let p = PathBuf::from(&local).join("Programs");
        if p.is_dir() {
            out.push((p, Kind::ProgramDir));
        }
    }
    out
}

fn data_roots() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for var in ["LOCALAPPDATA", "APPDATA"] {
        if let Ok(v) = std::env::var(var) {
            out.push(PathBuf::from(v));
        }
    }
    let pd = PathBuf::from("C:\\ProgramData");
    if pd.is_dir() {
        out.push(pd);
    }
    out
}

struct Cand {
    path: PathBuf,
    name: String,
    kind: Kind,
}

pub enum Msg {
    Item(Orphan),
    /// 进度：(已检查目录数, 候选目录总数)
    Progress(usize, usize),
}

/// 后台扫描残留。`include_user_data` 为 true 时附带 AppData/ProgramData 的可疑大数据目录。
pub fn spawn_scan(include_user_data: bool) -> (Receiver<Msg>, Arc<AtomicBool>) {
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let c2 = cancel.clone();
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        let installed = Arc::new(installed_programs());
        let running = Arc::new(crate::winapi::running_exe_paths());
        let mut cands: Vec<Cand> = Vec::new();
        for (root, kind) in candidate_roots() {
            let Ok(rd) = std::fs::read_dir(&root) else { continue };
            for ent in rd.flatten() {
                let Ok(md) = ent.metadata() else { continue };
                if !md.is_dir() || md.file_attributes() & fsx::REPARSE_POINT != 0 {
                    continue;
                }
                let name = ent.file_name().to_string_lossy().to_string();
                if is_system_dir(&name) || name.starts_with('$') || name.starts_with('.') {
                    continue;
                }
                cands.push(Cand { path: ent.path(), name, kind });
            }
        }
        if include_user_data {
            for root in data_roots() {
                let Ok(rd) = std::fs::read_dir(&root) else { continue };
                for ent in rd.flatten() {
                    let Ok(md) = ent.metadata() else { continue };
                    if !md.is_dir() || md.file_attributes() & fsx::REPARSE_POINT != 0 {
                        continue;
                    }
                    let name = ent.file_name().to_string_lossy().to_string();
                    if is_system_dir(&name)
                        || name.starts_with('$')
                        || name.starts_with('.')
                        || name.eq_ignore_ascii_case("Programs")
                        || name.eq_ignore_ascii_case("Packages")
                        || name.eq_ignore_ascii_case("Temp")
                    {
                        continue;
                    }
                    cands.push(Cand { path: ent.path(), name, kind: Kind::UserData });
                }
            }
        }

        // 并行统计大小
        let total_cands = cands.len();
        let queue = Arc::new(Mutex::new(cands));
        let done = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let workers = std::thread::available_parallelism()
            .map(|v| v.get())
            .unwrap_or(4)
            .clamp(2, 8);
        let mut handles = Vec::new();
        for _ in 0..workers {
            let q = queue.clone();
            let tx = tx.clone();
            let installed = installed.clone();
            let running = running.clone();
            let cn = c2.clone();
            let done = done.clone();
            handles.push(std::thread::spawn(move || loop {
                if cn.load(Ordering::Relaxed) {
                    break;
                }
                let cand = {
                    let mut q = q.lock().unwrap();
                    if q.is_empty() {
                        break;
                    }
                    q.remove(0)
                };
                // 每检查一个候选就上报进度，扫描条才能持续前进
                let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                let _ = tx.send(Msg::Progress(n, total_cands));
                let st = fsx::size_of(&cand.path, &cn);
                if st.bytes < 32 * 1024 * 1024 {
                    continue;
                }
                // 目录里还跑着程序，就不可能是残留
                let dl = format!("{}\\", cand.path.to_string_lossy().to_lowercase());
                if running.iter().any(|p| p.starts_with(&dl)) {
                    continue;
                }
                let days = idle_days(&cand.path);
                let loose = cand.kind == Kind::UserData;
                if let Some(why) = related(&cand.name, &cand.path, &installed, loose) {
                    let _ = why;
                    continue;
                }
                let (has_exe, hint) = peek_exe(&cand.path);
                if has_exe && cand.kind == Kind::ProgramDir {
                    // 有可执行文件且没登记，可能是便携版/绿色软件，交由"大目录"页判断
                    continue;
                }
                let mut score = 2u8;
                let mut reason = String::from("卸载表里没有对应程序");
                if !has_exe {
                    score += 2;
                    reason.push_str("，且目录里已无可执行文件");
                }
                if days >= 30 {
                    score += 1;
                    reason.push_str(&format!("，{days} 天未改动"));
                }
                if st.bytes >= 200 * 1024 * 1024 {
                    score += 1;
                }
                if cand.kind == Kind::UserData {
                    if st.bytes < 300 * 1024 * 1024 || days < 60 {
                        continue;
                    }
                    score = score.saturating_sub(1);
                } else if score < 3 {
                    continue;
                }
                let item = Orphan {
                    name: cand.name.clone(),
                    path: cand.path.clone(),
                    bytes: st.bytes,
                    files: st.files,
                    idle_days: days,
                    kind: cand.kind,
                    score,
                    reason,
                    hint,
                };
                if tx.send(Msg::Item(item)).is_err() {
                    break;
                }
            }));
        }
        drop(tx);
        for h in handles {
            let _ = h.join();
        }
        let _ = started.elapsed();
    });
    (rx, cancel)
}

pub fn human_idle(days: u64) -> String {
    if days == 0 {
        "今天".into()
    } else if days < 30 {
        format!("{days} 天前")
    } else if days < 365 {
        format!("{} 个月前", days / 30)
    } else {
        format!("{} 年前", days / 365)
    }
}
