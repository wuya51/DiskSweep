# DiskSweep

Windows 11 C 盘空间清扫工具。单文件、免安装、用完即走：打开即扫，勾选即清，不常驻后台、不联网、不改系统设置。

**项目仓库**：https://github.com/wuya51/DiskSweep

## 它做什么

普通清理工具只清临时文件，往往腾不出多少空间。DiskSweep 把三类真正占地方的东西放在一起处理：

1. **可安全删除的缓存与残留**——Windows 更新下载、浏览器缓存、开发工具缓存、缩略图、崩溃转储等，逐条列出真实路径与体积，勾选后并行删除。
2. **大目录定位**——按体积列出 C 盘上最大的目录与文件，只读元数据、不读文件内容。适合找出聊天记录、游戏、镜像仓库这类「不能删但能搬」的大块头。
3. **卸载残留**——对照系统卸载登记表，找出 `Program Files` / `AppData` 里已经没有对应程序的目录（超过 32 MB、长期未访问），避免误报已安装软件。

对第 2、3 类里不便删除、但体积很大的目录，界面直接给出建议：用 [DirLink](https://github.com/wuya51/dirlink/releases) 迁移到其它盘，原位置留目录联接，软件无感知。

## 界面

![概览](docs/media/gui-overview.png)

![清理](docs/media/gui-clean.png)

![大目录](docs/media/gui-big.png)

![卸载残留](docs/media/gui-orphan.png)

![说明](docs/media/gui-about.png)

## 安全边界

- **不删除任何系统关键目录**：`WinSxS`、`System32`、`Installer`、`C:\Windows`、`Program Files` 本体都不在清理规则里。
- **每条规则写明路径**，删除前可展开逐条核对；风险等级分为安全 / 注意 / 谨慎，默认只勾选安全项。
- **只做两件事**：删除你勾选的缓存路径；只读枚举注册表卸载表与磁盘目录。
- **不联网、不提权、不常驻**：默认以标准权限运行，需要清理系统级目录时可手动「以管理员重启」。
- **目录联接只删链接本身**，绝不深入目标目录，避免误删 D 盘数据。
- **回收站可选**：勾选后删除走回收站，可还原；缓存类默认直接删除以真正释放空间。

## 构建

需要 Rust（MSVC 工具链）与 Windows SDK 的资源编译器 `rc.exe`。

```powershell
$env:PATH = "C:\Program Files (x86)\Windows Kits\10\bin\10.0.19041.0\x64;$env:PATH"
cargo build --release --bin disksweep
```

产物：`target\release\disksweep.exe`（单文件约 4.7 MB）。

自检（只读，不删任何文件）：

```powershell
cargo run --release --bin disksweep-selftest
```

## 适用与限制

- 仅在 **Windows 11 64 位** 上开发与测试。其它 Windows 版本未验证；非 Windows 平台代码不编译（界面与系统 API 均为 Windows 专用）。
- 系统关键大文件（`hiberfil.sys`、`pagefile.sys`、`WinSxS`）只展示说明，不提供删除：休眠文件需用 `powercfg /h off`，页面文件应在系统设置里迁移，组件存储只能用 DISM 清理。
- 卸载残留是基于「目录名对不上已安装程序 + 体积够大 + 长期未访问」的推断，不是绝对判定；删除前请展开核对路径。
- EXE 未做代码签名，首次运行可能被 SmartScreen 提示，选择「更多信息 → 仍要运行」即可。

## License

见仓库 LICENSE。
