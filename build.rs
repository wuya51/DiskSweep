//! 把自定义图标 + 版本信息注入 EXE 的 PE 资源。非 Windows/MSVC 构建优雅跳过。
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=resources/disksweep.ico");
    println!("cargo:rerun-if-changed=resources/disksweep.rc");
    embed_icon();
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
