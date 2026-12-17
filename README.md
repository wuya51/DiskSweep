# DiskSweep

Windows 11 C 盘空间清扫工具。单个 exe，双击就用，不装服务、不驻留后台。

[下载](https://github.com/wuya51/DiskSweep/releases) · [项目仓库](https://github.com/wuya51/DiskSweep)

## 界面预览

| 概览 | 清理 |
|---|---|
| ![概览](docs/media/gui-overview.png) | ![清理](docs/media/gui-clean.png) |

| 大目录 | 卸载残留 |
|---|---|
| ![大目录](docs/media/gui-big.png) | ![卸载残留](docs/media/gui-orphan.png) |

| 重复文件 | 说明 |
|---|---|
| ![重复文件](docs/media/gui-dupes.png) | ![说明](docs/media/gui-about.png) |

## 它解决什么问题

C 盘满的时候，临时文件通常只是零头。真正占地方的是更新缓存、浏览器缓存、聊天数据、游戏和镜像目录。DiskSweep 把这些放在一个界面里处理。

1. 清理缓存：Windows 更新下载、浏览器缓存、微信和 QQ 缓存、开发工具缓存、缩略图、崩溃转储。逐条列出路径和体积，勾选后删除。
2. 找大目录：按体积列出 C 盘上最大的目录和文件。只读元数据，不读文件内容。
3. 找卸载残留：对照系统卸载登记表，找出已经没有对应程序的大目录（超过 32 MB、长期未访问）。
4. 查重复文件：自选扫描目录，按文件名、大小、头尾内容判断重复（只看 1 MB 以上）。每组默认保留第一份，其余由你勾选。

搬不走又占地方的目录，界面会建议用 [DirLink](https://github.com/wuya51/dirlink) 迁移到其它盘，原位置留目录联接，软件照常访问。

## 核心特性

- 打开就扫，勾选就清；删之前弹窗列出路径、体积和风险，确认后才动手
- 缓存规则按风险分级，默认只勾安全项
- 系统关键目录只显示，不提供删除
- 卸载残留、重复文件的扫描与删除都有进度显示
- 重复文件逐份勾选，被占用的文件单独标红，不影响其它副本
- 回收站统计和清空覆盖所有磁盘（C:/D/E…）
- 启动、扫描、清理全程不联网；只有手动点「检查更新」才查询一次 GitHub
- 检查更新不弹命令行窗口；失败时按实际错误说明原因，可重试或打开发布页

失败弹窗的样子：

![检查更新失败](docs/media/gui-update-fail.png)

删除失败时，路径按原因标色：占用红色、权限或空间橙色、不支持回收站黄色、已不存在灰色。

![重复文件删除失败](docs/media/gui-dupes-fail.png)

## 下载

到 [Releases](https://github.com/wuya51/DiskSweep/releases) 下载 `disksweep-v1.1.1.exe`，双击运行。当前版本 v1.1.1，需要清理系统级目录时可在界面里点「以管理员重启」。

## 使用

1. 打开软件，概览页会显示分区用量、可清理总量和系统关键大文件的说明。
2. 到「清理」页勾选要删的项目，点「开始清理」，在弹窗里核对路径和体积后确认。
3. 到「大目录」页看 C 盘上最占地方的位置，决定删还是搬。
4. 到「重复文件」页选扫描目录，查完后逐份勾选要删的副本。
5. 到「卸载残留」页找已经没有程序的目录，展开核对路径后再删。

## 安全边界

- 不删系统关键目录：`WinSxS`、`System32`、`Installer`、`C:\Windows`、`Program Files` 本体都不在清理规则里。
- 删除前逐项预览：路径、体积、风险一次列全，确认后才执行。
- 只读枚举注册表卸载表和磁盘目录，不写注册表，不改系统设置。
- 目录联接只删链接本身，不进目标目录，避免误删其它盘的数据。
- 回收站删除可还原；缓存类默认直接删除，以真正释放空间。
- 默认标准权限运行，不结束进程、不安装服务、不创建计划任务。

## 注意事项

- 仅在 Windows 11 64 位上开发和测试，其它系统未验证。
- `hiberfil.sys`、`pagefile.sys`、`WinSxS` 只展示说明，不提供删除。休眠文件需用 `powercfg /h off`，页面文件在系统设置里迁移，组件存储用 DISM 清理。
- 卸载残留是基于「目录名对不上已安装程序 + 体积够大 + 长期未访问」的推断，不是绝对判定，删除前请展开核对。
- 重复文件只比对文件名、大小和头尾各 64 KB 的哈希，不做全文件校验。
- exe 未签名，首次运行可能被 SmartScreen 提示，选「更多信息 → 仍要运行」。

## 更新记录

### v1.1.1（2026-12-17）

- 回收站改为统计并清空所有磁盘（C:/D/E…），不再只清 C 盘；一次清空全盘回收站。
- 释放量按清理前后差值统计，删不掉的项如实提示，不虚报。
- 同步 exe 的版本资源（此前一直是 1.0.0）。

### v1.1.0（2026-12-15）

- 检查更新改为程序内置请求，不弹命令行窗口；失败时按实际错误提示，不预设地区或代理。
- 重复文件删除改为逐个执行，被占用文件单独标红，不影响其它副本；扫描和删除都有进度动画。
- 卡片右边界对齐，仓库和 DirLink 网址可点击，按钮顺序调整为「复制链接 → 检查更新」。
- 版本号从这一版起同步递增。

### v1.0.0（2026-12-14）

- 四个页面：清理缓存、大目录、卸载残留、重复文件。
- 删除前逐项预览；新增微信和 QQ 缓存规则，只清 `Cache` 目录，不碰聊天记录。
- 回收站统计与清空只针对 C 盘。
- 侧边栏显示 exe 的构建时间。

## 构建

需要 Rust（MSVC 工具链）与 Windows SDK。

```powershell
$env:PATH = "C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Tools\MSVC\14.40.33807\bin\Hostx64\x64;C:\Program Files (x86)\Windows Kits\10\bin\10.0.19041.0\x64;$env:PATH"
$env:LIB  = "C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Tools\MSVC\14.40.33807\lib\x64;C:\Program Files (x86)\Windows Kits\10\Lib\10.0.19041.0\um\x64;C:\Program Files (x86)\Windows Kits\10\Lib\10.0.19041.0\ucrt\x64"
cargo build --release --bin disksweep
```

产物在 `target\release\disksweep.exe`，单文件约 5 MB。本地构建不带版本号，上传到 Release 的资产名带版本号。

exe 的构建时间由 `build.rs` 在编译时写入，显示在侧边栏和说明页，指的是这个 exe 的生成时刻，不是下载时间。

自检工具只读，不删文件：

```powershell
cargo run --release --bin disksweep-selftest
```

## 许可

MIT，见仓库 LICENSE。
