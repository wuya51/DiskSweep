# DiskSweep 开发约定（Agent 必读）

> 放在应用目录里，任何会话开始前先读本文件，不要只靠对话记忆。
> 用户已多次强调下面第一条，务必遵守，不要等用户再次提醒。

## 一、用户硬性要求

- **思考过程必须用简体中文**，不要用英文推理；回复默认简体中文。
- 说"完成"之前必须真实编译通过，不能只凭代码推断。
- **git 提交 / 发布 Release 前必须先问用户**；提交前同步 `README.md` 和版本号（所有出现版本号的位置一起改）。
- 改功能后同步更新 `README.md`；不要无故加新 crate（依赖是离线可用的）。
- 验证脚本、项目笔记放在应用目录内，不要放 `%TEMP%` 或其它可能被删的地方。

## 二、构建环境（直接复用，不要重新查找）

- Rust / cargo：`C:\Users\Administrator\.cargo\bin`（cargo 一律 `--offline`）
- MSVC：`C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Tools\MSVC\14.40.33807`
- Windows SDK：`C:\Program Files (x86)\Windows Kits\10`，版本 `10.0.19041.0`

PowerShell 构建命令（每次直接整段复制使用）：

```powershell
$msvc='C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Tools\MSVC\14.40.33807'
$sdk='C:\Program Files (x86)\Windows Kits\10'; $ver='10.0.19041.0'
$env:PATH="C:\Users\Administrator\.cargo\bin;$msvc\bin\Hostx64\x64;$sdk\bin\$ver\x64;"+$env:PATH
$env:LIB="$msvc\lib\x64;$sdk\Lib\$ver\ucrt\x64;$sdk\Lib\$ver\um\x64;"+$env:LIB
$env:INCLUDE="$msvc\include;$sdk\Include\$ver\ucrt;$sdk\Include\$ver\shared;$sdk\Include\$ver\um;$sdk\Include\$ver\winrt;$sdk\Include\$ver\cppwinrt;"+$env:INCLUDE
Set-Location E:\DiskSweep
cargo test --offline --bin disksweep
cargo build --offline --release --bin disksweep
```

工具限制（踩过的坑）：

- 沙箱 Bash 写文件/编译不可靠，编译一律用 PowerShell。
- `cmd.exe`、`Add-Type` 会被安全策略拦截，不要用。
- 不要用 `Get-Content` 显示含中文的文件来判断编码（PowerShell 5 控制台可能乱码），用 `[IO.File]::ReadAllText(path, [Text.Encoding]::UTF8)`。

## 三、架构与关键约定

- 入口 `src/main.rs`（eframe/egui 0.31，glow 渲染，单个 exe，不驻留后台）。
- 清理规则表 `src/rules.rs`；扫描编排 `src/scan.rs`；清理执行 `src/clean.rs`；Win32 封装 `src/winapi.rs`；文件工具 `src/fsx.rs`。
- **回收站清理是「所有磁盘」**：`winapi::empty_recycle_bins_all()` 调 `SHEmptyRecycleBinW(hwnd, NULL, flags)`——第二个参数传 `NULL` 才是清空所有驱动器，传 `"C:\\"` 只会清 C 盘。统计用 `scan::recycle_bin_bytes()` 遍历 `fixed_drives()`。不要再把回收站写死成单 C 盘。
- 回收站项在 `Item.targets` 里用占位路径（如「C 盘回收站」），不是真实目录，`exists()` 为 false；清理走专用接口而非 `collect_targets()`。
- 释放量用清理前后重新统计的差值，避免把删不掉的文件虚报成已释放。
- `Mode::Contents` 只清目录内容、保留目录本身；系统关键目录（WinSxS/System32/Installer）一律不碰。
- 删除分「直接删」和「移入回收站」两种，后者用 `SHFileOperationW` + `FOF_ALLOWUNDO`；被占用/权限/空间失败按类别上色并说明原因。
- 删普通文件走 `fsx::remove_path`（快路径 + 只读属性清除 + 逐层兜底）。
- 图标与版本信息由 `build.rs` + `resources/` 注入 PE；版本号在 `Cargo.toml` 与 README 变更日志里，改版本要全量同步。
