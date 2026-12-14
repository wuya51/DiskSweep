//! 读取 exe 的版本信息（公司名、文件描述），用于判断目录是否属于某个仍在用的软件。
#![cfg(target_os = "windows")]

use std::ffi::OsString;
use std::os::windows::ffi::OsStrExt;

use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};

fn wide(s: &str) -> Vec<u16> {
    OsString::from(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn query(path: &str, field: &str) -> Option<String> {
    let w = wide(path);
    let size = unsafe { GetFileVersionInfoSizeW(w.as_ptr(), std::ptr::null_mut()) };
    if size == 0 || size > 4 * 1024 * 1024 {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    if unsafe { GetFileVersionInfoW(w.as_ptr(), 0, size, buf.as_mut_ptr() as *mut _) } == 0 {
        return None;
    }
    // 依次尝试常见语言代码页，取第一个非空
    for lang in ["080404b0", "040904b0", "000004b0"] {
        let key = format!("\\StringFileInfo\\{lang}\\{field}");
        let k = wide(&key);
        let mut ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        let mut len: u32 = 0;
        let ok = unsafe {
            VerQueryValueW(
                buf.as_ptr() as *const _,
                k.as_ptr(),
                &mut ptr,
                &mut len,
            )
        };
        if ok == 0 || ptr.is_null() || len == 0 {
            continue;
        }
        let slice = unsafe { std::slice::from_raw_parts(ptr as *const u16, len as usize) };
        let s = String::from_utf16_lossy(slice).trim_end_matches('\0').trim().to_string();
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

/// 公司名（未签名软件常为空）
#[allow(dead_code)]
pub fn company(exe: &str) -> Option<String> {
    query(exe, "CompanyName")
}

/// 文件描述，最可靠的产品名来源
pub fn description(exe: &str) -> Option<String> {
    query(exe, "FileDescription")
}

/// 产品名
#[allow(dead_code)]
pub fn product(exe: &str) -> Option<String> {
    query(exe, "ProductName")
}
