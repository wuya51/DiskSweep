//! Win32 薄封装：磁盘容量、管理员权限、DWM 背景、回收站删除、服务停止、Shell 打开。
//!
//! 原则：只做本工具需要的少数调用，不引入任何后台常驻或轮询。
#![cfg(target_os = "windows")]

use std::ffi::{c_void, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::ptr;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM};
use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE};
use windows_sys::Win32::Security::{
    CheckTokenMembership, CreateWellKnownSid, WinBuiltinAdministratorsSid,
};
use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, ControlService, OpenSCManagerW, OpenServiceW, QueryServiceStatus,
    StartServiceW, SC_MANAGER_CONNECT, SERVICE_CONTROL_STOP, SERVICE_QUERY_STATUS,
    SERVICE_START, SERVICE_STATUS, SERVICE_STOP, SERVICE_STOPPED,
    SERVICE_STOP_PENDING,
};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteW, SHFileOperationW, SHFILEOPSTRUCTW, SHEmptyRecycleBinW, FO_DELETE, FOF_ALLOWUNDO,
    FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_NOCONFIRMMKDIR, FOF_SILENT, SHERB_NOCONFIRMATION,
    SHERB_NOPROGRESSUI, SHERB_NOSOUND,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub fn wide(s: &str) -> Vec<u16> {
    OsString::from(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub fn from_wide(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..len]).to_string_lossy().into_owned()
}

// ── 磁盘 ────────────────────────────────────────────────────────────────

/// 返回 (总字节, 可用字节)。root 形如 `C:\`
pub fn disk_space(root: &str) -> Option<(u64, u64)> {
    let w = wide(root);
    let mut free_for_caller: u64 = 0;
    let mut total: u64 = 0;
    let mut total_free: u64 = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(w.as_ptr(), &mut free_for_caller, &mut total, &mut total_free)
    };
    if ok == 0 || total == 0 {
        None
    } else {
        Some((total, free_for_caller))
    }
}

#[derive(Clone)]
pub struct Drive {
    pub root: String,
    pub total: u64,
    pub free: u64,
}

/// 本机固定磁盘（含系统盘），按盘符排序
pub fn fixed_drives() -> Vec<Drive> {
    const DRIVE_FIXED: u32 = 3;
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let root = format!("{}:\\", (b'A' + i as u8) as char);
        let w = wide(&root);
        if unsafe { GetDriveTypeW(w.as_ptr()) } != DRIVE_FIXED {
            continue;
        }
        if let Some((total, free)) = disk_space(&root) {
            out.push(Drive { root, total, free });
        }
    }
    out
}

// ── 权限 ────────────────────────────────────────────────────────────────

/// 当前进程是否已在管理员（提权）上下文中运行
pub fn is_admin() -> bool {
    unsafe {
        let mut sid = [0u8; 68]; // SECURITY_MAX_SID_SIZE
        let mut size = sid.len() as u32;
        if CreateWellKnownSid(
            WinBuiltinAdministratorsSid,
            ptr::null_mut(),
            sid.as_mut_ptr() as *mut c_void,
            &mut size,
        ) == 0
        {
            return false;
        }
        let mut member: i32 = 0;
        if CheckTokenMembership(ptr::null_mut(), sid.as_ptr() as *mut c_void, &mut member) == 0 {
            return false;
        }
        member != 0
    }
}

/// 以管理员身份重新启动自己（会弹 UAC）。返回 true 表示已拉起新实例。
pub fn relaunch_elevated(extra_args: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let verb = wide("runas");
    let file = wide(&exe.to_string_lossy());
    let params = wide(extra_args);
    let rc = unsafe {
        ShellExecuteW(
            ptr::null_mut() as HWND,
            verb.as_ptr(),
            file.as_ptr(),
            params.as_ptr(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    rc as isize > 32
}

// ── 窗口外观 ────────────────────────────────────────────────────────────

/// Win11 系统背景材质：2 = Mica，3 = Acrylic（亚克力）
pub fn set_backdrop(hwnd: HWND, kind: i32) -> bool {
    if hwnd.is_null() {
        return false;
    }
    let v = kind;
    let hr = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE as u32,
            &v as *const i32 as *const c_void,
            std::mem::size_of::<i32>() as u32,
        )
    };
    hr == 0
}

// ── Shell ───────────────────────────────────────────────────────────────

/// 弹出系统文件夹选择框，返回所选目录。取消返回 None。
/// 用户主动点击才调用，不会自动弹窗。
pub fn pick_folder(title: &str) -> Option<String> {
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
    };
    use windows_sys::Win32::UI::Shell::{
        SHBrowseForFolderW, SHGetPathFromIDListW, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS,
        BROWSEINFOW,
    };

    // 部分宿主线程已初始化过 COM，这里失败也不影响后续调用
    let hr = unsafe { CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32) };
    let owned = hr == 0 || hr == 1; // S_OK / S_FALSE 才需要配对 CoUninitialize

    let title_w = wide(title);
    let mut display = vec![0u16; 260];
    let bi = BROWSEINFOW {
        hwndOwner: ptr::null_mut(),
        pidlRoot: ptr::null_mut(),
        pszDisplayName: display.as_mut_ptr(),
        lpszTitle: title_w.as_ptr(),
        ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
        lpfn: None,
        lParam: 0,
        iImage: 0,
    };
    let pidl = unsafe { SHBrowseForFolderW(&bi) };
    let mut out = None;
    if !pidl.is_null() {
        let mut buf = vec![0u16; 260];
        if unsafe { SHGetPathFromIDListW(pidl, buf.as_mut_ptr()) } != 0 {
            out = Some(from_wide(&buf));
        }
        unsafe { CoTaskMemFree(pidl as *mut c_void) };
    }
    if owned {
        unsafe { CoUninitialize() };
    }
    out
}

pub fn open_url(url: &str) -> bool {
    let op = wide("open");
    let target = wide(url);
    let rc = unsafe {
        ShellExecuteW(
            ptr::null_mut() as HWND,
            op.as_ptr(),
            target.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    rc as isize > 32
}

pub fn open_folder(path: &str) -> bool {
    let op = wide("open");
    let target = wide(path);
    let rc = unsafe {
        ShellExecuteW(
            ptr::null_mut() as HWND,
            op.as_ptr(),
            target.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    rc as isize > 32
}

/// 打开系统回收站（shell 命名空间），而不是桌面或某个真实目录
pub fn open_recycle_bin() -> bool {
    let op = wide("open");
    let target = wide("shell:RecycleBinFolder");
    let rc = unsafe {
        ShellExecuteW(
            ptr::null_mut() as HWND,
            op.as_ptr(),
            target.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    rc as isize > 32
}

/// 在资源管理器里选中某个文件或文件夹
pub fn reveal(path: &str) -> bool {
    let op = wide("open");
    let file = wide("explorer.exe");
    let params = wide(&format!("/select,\"{path}\""));
    let rc = unsafe {
        ShellExecuteW(
            ptr::null_mut() as HWND,
            op.as_ptr(),
            file.as_ptr(),
            params.as_ptr(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    rc as isize > 32
}

/// 彻底隐藏控制台窗口（释放后不用管）
#[allow(dead_code)]
pub fn close_handle(h: HANDLE) {
    if !h.is_null() {
        unsafe { CloseHandle(h) };
    }
}

// ── 进程 ────────────────────────────────────────────────────────────────

/// 当前运行的所有进程 exe 全路径（小写）。用于判断某个目录是否仍被程序使用。
pub fn running_exe_paths() -> Vec<String> {
    use windows_sys::Win32::System::ProcessStatus::EnumProcesses;
    let mut pids = vec![0u32; 2048];
    let mut needed: u32 = 0;
    let ok = unsafe {
        EnumProcesses(
            pids.as_mut_ptr(),
            (pids.len() * std::mem::size_of::<u32>()) as u32,
            &mut needed,
        )
    };
    if ok == 0 {
        return Vec::new();
    }
    let n = (needed as usize / std::mem::size_of::<u32>()).min(pids.len());
    let mut out = Vec::with_capacity(n);
    for &pid in &pids[..n] {
        if pid == 0 {
            continue;
        }
        if let Some(p) = process_exe(pid) {
            out.push(p.to_lowercase());
        }
    }
    out
}

fn process_exe(pid: u32) -> Option<String> {
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        if ok == 0 {
            return None;
        }
        Some(from_wide(&buf[..len as usize]))
    }
}

// ── 窗口查找（给 DWM 背景用）────────────────────────────────────────────

/// 本进程的可见主窗口
pub fn find_own_window() -> Option<HWND> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible,
    };
    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> i32 {
        let out = &mut *(lparam as *mut Option<HWND>);
        if unsafe { IsWindowVisible(hwnd) } == 0 {
            return 1;
        }
        if unsafe { GetWindowTextLengthW(hwnd) } <= 0 {
            return 1;
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid == std::process::id() {
            *out = Some(hwnd);
            return 0;
        }
        1
    }
    let mut found: Option<HWND> = None;
    unsafe {
        EnumWindows(Some(cb), &mut found as *mut _ as LPARAM);
    }
    found
}

// ── 回收站删除 ──────────────────────────────────────────────────────────

/// 回收站删除失败的类别。UI 按类别决定路径用什么颜色、给什么处理建议。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailKind {
    /// 文件被其它进程占用或锁定 —— 红色
    Locked,
    /// 权限不足、只读、系统保护 —— 橙色
    Permission,
    /// 回收站空间或配额不足 —— 橙色
    Space,
    /// 路径过长、文件名非法 —— 橙色
    Path,
    /// 所在卷不支持回收站（网络盘、可移动盘、跨设备）—— 黄色
    Unsupported,
    /// 文件已不存在或已被移走 —— 灰色
    Gone,
    /// 其它未知错误 —— 中性色
    Other,
}

impl FailKind {
    /// 失败原因，用在失败条目的说明文字里。
    pub fn reason(self) -> &'static str {
        match self {
            FailKind::Locked => "被其它程序占用或锁定",
            FailKind::Permission => "权限不足或文件只读",
            FailKind::Space => "回收站空间或配额不足",
            FailKind::Path => "路径过长或文件名非法",
            FailKind::Unsupported => "所在位置不支持回收站",
            FailKind::Gone => "文件已不存在或已被移走",
            FailKind::Other => "其它系统错误",
        }
    }

    /// 处理建议，hover 时显示。
    pub fn advice(self) -> &'static str {
        match self {
            FailKind::Locked => "关掉正在使用该文件的程序后重试",
            FailKind::Permission => "以管理员身份重启，或检查文件只读属性",
            FailKind::Space => "先清空回收站，或改用直接删除",
            FailKind::Path => "把文件移到较短的路径下再重试",
            FailKind::Unsupported => "网络盘/可移动盘无法进回收站，可改用直接删除",
            FailKind::Gone => "无需处理，重新扫描即可",
            FailKind::Other => "可记下错误码后重试",
        }
    }
}

/// 单个文件的删除失败记录。
#[derive(Clone, Debug)]
pub struct RecycleFail {
    pub path: String,
    pub code: u32,
    pub kind: FailKind,
}

/// 一次逐文件删除的结果：成功的数量 + 每个失败文件的原因。
#[derive(Clone, Debug, Default)]
pub struct RecycleReport {
    pub done: usize,
    /// 真正删掉的路径，用来从列表里剔除（失败的不剔除，方便重试）
    pub deleted: Vec<String>,
    pub failed: Vec<RecycleFail>,
}

/// 把 SHFileOperation 返回码归类。
///
/// 返回码既可能是 Win32 错误码（如 0x20），也可能是 HRESULT（0x8007xxxx），
/// 还可能是 SHFileOperation 自己的 DE_ 码（0x71..0x85），这里一并处理。
pub fn classify_recycle_error(code: u32) -> FailKind {
    let c = if code & 0xFFFF_0000 == 0x8007_0000 {
        code & 0xFFFF
    } else {
        code
    };
    match c {
        // Win32：文件正在被使用
        32 | 33 => FailKind::Locked,
        // Win32 / DE_：拒绝访问、只读、根目录、目标子树、源被拒
        5 | 116 | 118 | 120 => FailKind::Permission,
        // Win32：磁盘满；DE_：目标已存在（回收站里同名冲突）
        112 | 183 | 223 => FailKind::Space,
        // DE_：路径过深 / 文件名过长；Win32：文件名超出范围
        121 | 129 | 206 => FailKind::Path,
        // Win32 / DE_：跨设备、网络路径不可达、目标为网络盘/光盘
        17 | 53 | 67 | 130 | 131 | 132 => FailKind::Unsupported,
        // 文件/路径已不存在或已被移走
        2 | 3 | 124 => FailKind::Gone,
        _ => FailKind::Other,
    }
}

fn recycle_one(path: &str) -> Result<(), u32> {
    // pFrom 需要以 \0\0 结尾的连续路径列表
    let mut from: Vec<u16> = Vec::new();
    from.extend(OsString::from(path).encode_wide());
    from.push(0);
    from.push(0);

    let mut op = SHFILEOPSTRUCTW {
        hwnd: ptr::null_mut() as HWND,
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        pTo: ptr::null(),
        fFlags: (FOF_ALLOWUNDO
            | FOF_NOCONFIRMATION
            | FOF_SILENT
            | FOF_NOERRORUI
            | FOF_NOCONFIRMMKDIR) as u16,
        fAnyOperationsAborted: 0,
        hNameMappings: ptr::null_mut(),
        lpszProgressTitle: ptr::null(),
    };
    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc != 0 {
        return Err(rc as u32);
    }
    if op.fAnyOperationsAborted != 0 {
        return Err(117); // DE_OPCANCELLED
    }
    Ok(())
}

/// 逐个文件移入回收站。
///
/// 关键：不能整批交给一次 SHFileOperation —— 只要其中一个文件被占用，
/// 整批都会返回 0x20，UI 会误以为全部失败。逐文件删除才能让能删的删掉、
/// 失败的单独记录原因。
pub fn recycle_each_with(
    paths: &[String],
    mut on_each: impl FnMut(usize, usize),
) -> RecycleReport {
    let mut rep = RecycleReport::default();
    let total = paths.len();
    for (i, p) in paths.iter().enumerate() {
        match recycle_one(p) {
            Ok(()) => {
                rep.done += 1;
                rep.deleted.push(p.clone());
            }
            Err(code) => rep.failed.push(RecycleFail {
                path: p.clone(),
                code,
                kind: classify_recycle_error(code),
            }),
        }
        on_each(i + 1, total);
    }
    rep
}

pub fn recycle_each(paths: &[String]) -> RecycleReport {
    recycle_each_with(paths, |_, _| {})
}

/// 兼容原调用点：逐文件删除，有失败时返回带原因的摘要。
pub fn recycle(paths: &[String]) -> Result<(), String> {
    let rep = recycle_each(paths);
    if rep.failed.is_empty() {
        return Ok(());
    }
    let first = &rep.failed[0];
    let detail = format!(
        "{}：{}（0x{:X}）",
        first.path,
        first.kind.reason(),
        first.code
    );
    if rep.failed.len() == 1 {
        Err(detail)
    } else {
        Err(format!("{} 项失败，例如 {detail}", rep.failed.len()))
    }
}

/// 清空所有磁盘的回收站。
///
/// SHEmptyRecycleBinW 的第二个参数 pszRootPath：
/// - 传 NULL → 清空所有驱动器的回收站（C:/D/E/…）
/// - 传 "C:\\" → 只清 C 盘（这是过去只清 C 盘的根因）
///
/// S_OK(0)=已清空，S_FALSE(1)=本来就是空的，两者都算成功。
pub fn empty_recycle_bins_all() -> bool {
    let flags = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
    let rc = unsafe {
        SHEmptyRecycleBinW(
            ptr::null_mut() as HWND,
            ptr::null(), // pszRootPath = NULL → 所有盘，而不是只 C 盘
            flags,
        )
    };
    rc == 0 || rc == 1
}

// ── Windows 服务（清理更新缓存时需要短暂停用）────────────────────────────
fn open_service(name: &str) -> Option<HANDLE> {
    unsafe {
        let scm = OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_CONNECT);
        if scm.is_null() {
            return None;
        }
        let wname = wide(name);
        let svc = OpenServiceW(
            scm,
            wname.as_ptr(),
            SERVICE_STOP | SERVICE_START | SERVICE_QUERY_STATUS,
        );
        CloseServiceHandle(scm);
        if svc.is_null() {
            None
        } else {
            Some(svc)
        }
    }
}

/// 停止服务并等待（最多 await_ms 毫秒）。返回是否已停止（原本就停也算成功）。
pub fn service_stop(name: &str, await_ms: u64) -> bool {
    let Some(svc) = open_service(name) else { return true };
    let mut st: SERVICE_STATUS = unsafe { std::mem::zeroed() };
    if unsafe { QueryServiceStatus(svc, &mut st) } == 0 {
        unsafe { CloseServiceHandle(svc) };
        return false;
    }
    if st.dwCurrentState == SERVICE_STOPPED || st.dwCurrentState == SERVICE_STOP_PENDING {
        // 等待停稳
    } else {
        let mut tmp: SERVICE_STATUS = unsafe { std::mem::zeroed() };
        unsafe { ControlService(svc, SERVICE_CONTROL_STOP, &mut tmp) };
    }
    let step = 120u64;
    let mut waited = 0u64;
    let mut stopped = false;
    while waited <= await_ms {
        let mut cur: SERVICE_STATUS = unsafe { std::mem::zeroed() };
        if unsafe { QueryServiceStatus(svc, &mut cur) } == 0 {
            break;
        }
        if cur.dwCurrentState == SERVICE_STOPPED {
            stopped = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(step));
        waited += step;
    }
    unsafe { CloseServiceHandle(svc) };
    stopped
}

pub fn service_start(name: &str) -> bool {
    let Some(svc) = open_service(name) else { return false };
    let ok = unsafe { StartServiceW(svc, 0, ptr::null()) };
    unsafe { CloseServiceHandle(svc) };
    ok != 0
}
