//! 注册表读取（只读）：枚举子键、读取字符串值。
//!
//! 本工具对注册表**只读**，不写入、不删除任何键值。
#![cfg(target_os = "windows")]

use std::ffi::OsString;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::ffi::OsStringExt;
use std::ptr;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, KEY_READ, REG_EXPAND_SZ,
    REG_SZ,
};

fn wide(s: &str) -> Vec<u16> {
    OsString::from(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn from_wide(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..len]).to_string_lossy().into_owned()
}

pub fn enum_subkeys(root: HKEY, path: &str) -> Vec<String> {
    let w = wide(path);
    let mut hk: HKEY = ptr::null_mut();
    if unsafe { RegOpenKeyExW(root, w.as_ptr(), 0, KEY_READ, &mut hk) } != 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut idx = 0u32;
    loop {
        let mut name = [0u16; 512];
        let mut len = name.len() as u32;
        let rc = unsafe {
            RegEnumKeyExW(
                hk,
                idx,
                name.as_mut_ptr(),
                &mut len,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        if rc != 0 {
            break;
        }
        out.push(from_wide(&name[..len as usize]));
        idx += 1;
        if idx > 20_000 {
            break;
        }
    }
    unsafe { RegCloseKey(hk) };
    out
}

pub fn get_string(root: HKEY, path: &str, name: &str) -> Option<String> {
    let w = wide(path);
    let n = wide(name);
    let mut hk: HKEY = ptr::null_mut();
    if unsafe { RegOpenKeyExW(root, w.as_ptr(), 0, KEY_READ, &mut hk) } != 0 {
        return None;
    }
    let mut typ = 0u32;
    let mut size = 0u32;
    let rc = unsafe {
        RegQueryValueExW(hk, n.as_ptr(), ptr::null_mut(), &mut typ, ptr::null_mut(), &mut size)
    };
    if rc != 0 || size == 0 || size > 32_768 {
        unsafe { RegCloseKey(hk) };
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    let rc = unsafe {
        RegQueryValueExW(hk, n.as_ptr(), ptr::null_mut(), &mut typ, buf.as_mut_ptr(), &mut size)
    };
    unsafe { RegCloseKey(hk) };
    if rc != 0 {
        return None;
    }
    if typ != REG_SZ && typ != REG_EXPAND_SZ {
        return None;
    }
    let u16s: Vec<u16> = buf
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let s = from_wide(&u16s);
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

#[allow(dead_code)]
pub fn handle_valid(h: HANDLE) -> bool {
    !h.is_null()
}
