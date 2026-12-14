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

/// 把一批路径移入回收站（可还原）。
///
/// 返回被拒绝/失败的条目数。回收站不可用的卷（网络盘、部分可移动盘）需要调用方回退。
pub fn recycle(paths: &[String]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    // pFrom 需要以 \0\0 结尾的连续路径列表
    let mut from: Vec<u16> = Vec::new();
    for p in paths {
        from.extend(OsString::from(p).encode_wide());
        from.push(0);
    }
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
        return Err(format!("回收站返回错误码 0x{rc:X}"));
    }
    if op.fAnyOperationsAborted != 0 {
        return Err("操作被中断".into());
    }
    Ok(())
}

/// 只清空 C 盘回收站（本工具是 C 盘清理工具，不动其它盘）。
/// 传入驱动根路径 "C:\\" 作为第二个参数，SHEmptyRecycleBinW 只清该盘。
/// 返回是否成功；S_FALSE(1) 表示本来就是空的，同样视为成功。
pub fn empty_recycle_bin() -> bool {
    let flags = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
    let root = wide("C:\\");
    let rc = unsafe {
        SHEmptyRecycleBinW(
            ptr::null_mut() as HWND,
            root.as_ptr(),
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
