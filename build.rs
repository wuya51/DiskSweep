//! 把自定义图标 + 版本信息注入 EXE 的 PE 资源。非 Windows/MSVC 构建优雅跳过。
fn main() {
    // 有意不声明 rerun-if-changed：让 Cargo 在任意源码变化时重跑本脚本，
    // 从而把真正的「二进制构建时刻」写进 EXE（不是下载时间、也不是运行时间）。
    println!("cargo:rustc-env=DS_BUILD_TIME={}", build_time());
    embed_icon();
}

/// 生成构建时刻（北京时间 UTC+8）字符串，形如 `2026-12-14 21:00`。
fn build_time() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let local = secs + 8 * 3600;
    let days = local.div_euclid(86_400);
    let sod = local.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", sod / 3600, (sod % 3600) / 60)
}

/// Howard Hinnant 的 days -> (year, month, day) 换算（1970-01-01 记为第 0 天）。
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn embed_icon() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let dir = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let rc = dir.join("resources/disksweep.rc");
    let res = dir.join("resources/disksweep.res");
    if !rc.exists() {
        return;
    }
    let compiler = std::env::var_os("RC")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            [
                "C:\\Program Files (x86)\\Windows Kits\\10\\bin\\10.0.26100.0\\x64\\rc.exe",
                "C:\\Program Files (x86)\\Windows Kits\\10\\bin\\10.0.22621.0\\x64\\rc.exe",
                "C:\\Program Files (x86)\\Windows Kits\\10\\bin\\10.0.19041.0\\x64\\rc.exe",
            ]
            .iter()
            .map(std::path::PathBuf::from)
            .find(|p| p.exists())
        });
    let Some(rc_exe) = compiler else {
        println!("cargo:warning=rc.exe not found; exe will use default icon");
        return;
    };
    match std::process::Command::new(&rc_exe)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res)
        .arg(&rc)
        .status()
    {
        Ok(s) if s.success() => println!("cargo:rustc-link-arg={}", res.display()),
        other => println!("cargo:warning=failed to compile icon resource: {other:?}"),
    }
}
