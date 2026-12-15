//! 手动「检查更新」：只在用户点按钮时查询 GitHub 最新 Release。
//! 不常驻、不后台轮询、启动时不联网。
//! 网络请求走系统自带 WinHTTP，**不启动任何外部进程**（不会有命令行窗口闪出）。
#![cfg(target_os = "windows")]

use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::ptr;

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::*;

const CHECK_URL: &str =
    "https://api.github.com/repos/wuya51/DiskSweep/releases/latest";

#[derive(Clone, Debug)]
pub struct Release {
    /// 原始 tag，如 "v1.0.0"
    pub tag: String,
    /// 去掉 v 的版本号，如 "1.0.0"
    pub version: String,
    /// 可下载的 exe 文件名
    pub exe_name: String,
    pub exe_url: String,
    pub page_url: String,
    /// Release 说明（截断后的纯文本）
    pub notes: String,
}

/// 检查更新的失败原因。不把底层英文报错直接给用户看，
/// 而是归类成能看懂的原因和下一步建议。
#[derive(Clone, Debug)]
pub enum CheckError {
    /// 域名解析失败
    Dns,
    /// 连接/请求超时
    Timeout,
    /// TLS / 证书握手失败
    Tls,
    /// 连接被重置或拒绝
    Reset,
    /// 代理本身没有响应 / 代理配置有问题
    Proxy,
    /// GitHub 返回的非 200 状态码
    Http(u32),
    /// 返回内容不是预期的 Release 数据
    Format,
    /// 其它，保留错误码便于排查
    Other(String),
}

impl CheckError {
    /// 返回 (原因, 建议)，UI 弹窗直接显示这两行。
    pub fn text(&self) -> (String, String) {
        match self {
            CheckError::Dns => (
                "连不上 GitHub：域名解析失败".into(),
                "本机网络可能不通，请检查网络连接；若你通过代理上网，确认代理已开启后重试。".into(),
            ),
            CheckError::Timeout => (
                "连不上 GitHub：请求超时".into(),
                "当前网络访问 GitHub 不通畅，稍后重试；或点「发布页」用浏览器查看。".into(),
            ),
            CheckError::Tls => (
                "安全连接建立失败".into(),
                "检查系统时间是否准确；若使用代理，确认代理没有拦截 HTTPS 连接。".into(),
            ),
            CheckError::Reset => (
                "GitHub 连接被中断".into(),
                "网络被重置，稍后重试或换一个网络环境。".into(),
            ),
            CheckError::Proxy => (
                "代理没有响应".into(),
                "本机设置的代理没有响应：确认代理正在运行、端口正确，或关闭代理后直接重试。".into(),
            ),
            CheckError::Http(403) => (
                "GitHub 查询次数暂时用完".into(),
                "api.github.com 有频率限制，稍后再试，或点「发布页」用浏览器查看。".into(),
            ),
            CheckError::Http(404) => (
                "仓库还没有正式发布".into(),
                "可以点「发布页」看看是否已有 Draft。".into(),
            ),
            CheckError::Http(code) => (
                format!("GitHub 返回 HTTP {code}"),
                "服务端暂时不可用，稍后重试。".into(),
            ),
            CheckError::Format => (
                "服务器返回内容无法识别".into(),
                "可能不是 GitHub 的正式 Release，点「发布页」核对。".into(),
            ),
            CheckError::Other(raw) => (
                "检查更新失败".into(),
                format!("{raw}。可点「发布页」用浏览器查看。"),
            ),
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// WinHTTP 句柄统一收口，避免任何分支提前返回时泄漏。
struct Handle(*mut c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// 把 CHECK_URL 拆成 (是否 HTTPS, 主机, 端口, 路径)。
fn parse_url(url: &str) -> Option<(bool, String, u16, String)> {
    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return None;
    };
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rfind(':') {
        Some(i) => (
            &authority[..i],
            authority[i + 1..].parse::<u16>().ok()?,
        ),
        None => (authority, if secure { 443 } else { 80 }),
    };
    if host.is_empty() {
        return None;
    }
    Some((secure, host.to_string(), port, path.to_string()))
}

/// 代理设置：优先读 HTTPS_PROXY / ALL_PROXY 环境变量（兼容命令行代理），
/// 没有则交给 WinHTTP 自动读取系统的 IE/系统代理设置。
fn proxy_setting() -> (WINHTTP_ACCESS_TYPE, Vec<u16>, bool) {
    for key in ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"] {
        let Ok(v) = std::env::var(key) else { continue };
        let v = v.trim();
        if v.is_empty() {
            continue;
        }
        // 形如 http://user:pass@127.0.0.1:7890 → 127.0.0.1:7890
        let s = v.split("://").last().unwrap_or(v);
        let s = s.split('/').next().unwrap_or(s);
        let s = s.rsplit('@').next().unwrap_or(s);
        if !s.is_empty() {
            return (WINHTTP_ACCESS_TYPE_NAMED_PROXY, wide(s), true);
        }
    }
    (
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
        wide(""),
        false,
    )
}

/// WinHTTP 错误码 → 用户能看懂的分类。
fn classify_winhttp_error(with_proxy: bool) -> CheckError {
    let code = unsafe { GetLastError() } as u32;
    match code {
        ERROR_WINHTTP_NAME_NOT_RESOLVED => CheckError::Dns,
        ERROR_WINHTTP_TIMEOUT => CheckError::Timeout,
        ERROR_WINHTTP_AUTODETECTION_FAILED
        | ERROR_WINHTTP_BAD_AUTO_PROXY_SCRIPT
        | ERROR_WINHTTP_AUTO_PROXY_SERVICE_ERROR
        | ERROR_WINHTTP_UNABLE_TO_DOWNLOAD_SCRIPT
        | ERROR_WINHTTP_SECURE_FAILURE_PROXY => CheckError::Proxy,
        ERROR_WINHTTP_CANNOT_CONNECT | ERROR_WINHTTP_CONNECTION_ERROR => {
            if with_proxy { CheckError::Proxy } else { CheckError::Reset }
        }
        ERROR_WINHTTP_SECURE_FAILURE
        | ERROR_WINHTTP_SECURE_CHANNEL_ERROR
        | ERROR_WINHTTP_SECURE_CERT_CN_INVALID
        | ERROR_WINHTTP_SECURE_CERT_DATE_INVALID
        | ERROR_WINHTTP_SECURE_CERT_REVOKED
        | ERROR_WINHTTP_SECURE_CERT_REV_FAILED
        | ERROR_WINHTTP_SECURE_CERT_WRONG_USAGE
        | ERROR_WINHTTP_SECURE_INVALID_CA
        | ERROR_WINHTTP_SECURE_INVALID_CERT => CheckError::Tls,
        ERROR_WINHTTP_INVALID_URL | ERROR_WINHTTP_UNRECOGNIZED_SCHEME => CheckError::Format,
        _ => CheckError::Other(format!("网络错误 {code}")),
    }
}

/// 用 WinHTTP 发起一次 GET。全程在进程内，不调用 curl、不弹控制台窗口。
fn http_get(url: &str) -> Result<(u32, Vec<u8>), CheckError> {
    let (secure, host, port, path) = parse_url(url).ok_or(CheckError::Format)?;
    let (access, proxy, with_proxy) = proxy_setting();

    let agent = wide("DiskSweep/1.0");
    let session = unsafe {
        WinHttpOpen(
            agent.as_ptr(),
            access,
            proxy.as_ptr(),
            ptr::null(),
            0,
        )
    };
    if session.is_null() {
        return Err(classify_winhttp_error(with_proxy));
    }
    let _session = Handle(session);

    // 解析 4s / 连接 4s / 发送 4s / 单次接收 12s
    unsafe {
        WinHttpSetTimeouts(session, 4000, 4000, 4000, 12000);
    }

    let host_w = wide(&host);
    let connect = unsafe { WinHttpConnect(session, host_w.as_ptr(), port, 0) };
    if connect.is_null() {
        return Err(classify_winhttp_error(with_proxy));
    }
    let _connect = Handle(connect);

    let verb = wide("GET");
    let path_w = wide(&path);
    let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
    let request = unsafe {
        WinHttpOpenRequest(
            connect,
            verb.as_ptr(),
            path_w.as_ptr(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            flags,
        )
    };
    if request.is_null() {
        return Err(classify_winhttp_error(with_proxy));
    }
    let _request = Handle(request);

    let headers = wide("User-Agent: DiskSweep\r\nAccept: application/vnd.github+json");
    unsafe {
        WinHttpAddRequestHeaders(
            request,
            headers.as_ptr(),
            (headers.len() - 1) as u32,
            WINHTTP_ADDREQ_FLAG_ADD,
        );
    }
    if unsafe { WinHttpSendRequest(request, ptr::null(), 0, ptr::null(), 0, 0, 0) } == 0 {
        return Err(classify_winhttp_error(with_proxy));
    }
    if unsafe { WinHttpReceiveResponse(request, ptr::null_mut()) } == 0 {
        return Err(classify_winhttp_error(with_proxy));
    }

    let mut status = 0u32;
    let mut status_len = std::mem::size_of::<u32>() as u32;
    unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            ptr::null(),
            &mut status as *mut u32 as *mut c_void,
            &mut status_len,
            ptr::null_mut(),
        );
    }

    let mut body: Vec<u8> = Vec::new();
    loop {
        let mut available = 0u32;
        if unsafe { WinHttpQueryDataAvailable(request, &mut available) } == 0 {
            return Err(classify_winhttp_error(with_proxy));
        }
        if available == 0 {
            break;
        }
        let take = available.min(64 * 1024);
        let mut buf = vec![0u8; take as usize];
        let mut read = 0u32;
        if unsafe {
            WinHttpReadData(
                request,
                buf.as_mut_ptr() as *mut c_void,
                take,
                &mut read,
            )
        } == 0
        {
            return Err(classify_winhttp_error(with_proxy));
        }
        if read == 0 {
            break;
        }
        body.extend_from_slice(&buf[..read as usize]);
        // Release JSON 正常几十 KB，超过 2 MB 视为异常，防内存被撑爆
        if body.len() > 2 * 1024 * 1024 {
            return Err(CheckError::Format);
        }
    }
    Ok((status, body))
}

/// 从 JSON 的指定位置开始读一个字符串字段的值（支持常见转义）。
fn string_at(json: &str, from: usize) -> Option<String> {
    let rest = json.get(from..)?;
    let colon = rest.find(':')?;
    let rest = rest[colon + 1..].trim_start();
    if !rest.starts_with('"') {
        return None;
    }
    let mut out = String::new();
    let mut escaped = false;
    for ch in rest[1..].chars() {
        if escaped {
            out.push(match ch {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                other => other,
            });
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            break;
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

fn field(json: &str, key: &str) -> Option<String> {
    let marker = format!("\"{key}\"");
    let i = json.find(&marker)? + marker.len();
    string_at(json, i)
}

/// 找到第一个以 .exe 结尾的资产下载地址。
fn first_exe_url(json: &str) -> Option<String> {
    let key = "\"browser_download_url\"";
    let mut pos = 0usize;
    while let Some(rel) = json.get(pos..).and_then(|s| s.find(key)) {
        let at = pos + rel + key.len();
        if let Some(url) = string_at(json, at) {
            if url.to_ascii_lowercase().ends_with(".exe") {
                return Some(url);
            }
        }
        pos = at;
    }
    None
}

/// 比较版本：1.10.0 > 1.9.0；非数字段按 0 处理。
pub fn newer(latest: &str, current: &str) -> bool {
    let parse = |s: &str| -> Vec<u64> {
        s.split('.')
            .map(|p| p.trim().parse::<u64>().unwrap_or(0))
            .collect()
    };
    let a = parse(latest);
    let b = parse(current);
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        if x != y {
            return x > y;
        }
    }
    false
}

/// 同步调用，供后台线程使用。不启动外部进程、不弹命令窗口。
pub fn check() -> Result<Release, CheckError> {
    let (status, body) = http_get(CHECK_URL)?;
    if status != 200 {
        return Err(CheckError::Http(status));
    }
    let json = String::from_utf8_lossy(&body).to_string();

    let tag = field(&json, "tag_name").ok_or(CheckError::Format)?;
    let exe_url = first_exe_url(&json).ok_or(CheckError::Format)?;
    let exe_name = exe_url
        .rsplit('/')
        .next()
        .unwrap_or("disksweep.exe")
        .to_string();
    let page_url = field(&json, "html_url")
        .unwrap_or_else(|| "https://github.com/wuya51/DiskSweep/releases".into());
    let notes = field(&json, "body")
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .take(4)
        .collect::<Vec<_>>()
        .join("\n");
    Ok(Release {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        tag,
        exe_name,
        exe_url,
        page_url,
        notes,
    })
}
