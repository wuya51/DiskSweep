//! 清理规则表：每一条都写明目标路径、删除范围与风险等级。
//!
//! 设计原则：
//! 1. 只清「删掉会自动重建」的缓存/临时数据，以及用户明确勾选的残留；
//! 2. 系统关键目录（WinSxS、System32、Installer）一律不碰；
//! 3. `Contents` 只清目录里的内容、保留目录本身，避免破坏依赖该目录存在的程序。
#![cfg(target_os = "windows")]

use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    System,
    Update,
    App,
    Dev,
    Bin,
}

impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Group::System => "系统临时与日志",
            Group::Update => "Windows 更新与升级残留",
            Group::App => "浏览器与应用缓存",
            Group::Dev => "开发工具缓存",
            Group::Bin => "回收站",
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Group::System => "删掉会自动重建，属于最安全的清理对象",
            Group::Update => "更新下载包与升级残留，清理后不影响已安装的更新",
            Group::App => "浏览器与微信/QQ 缓存，登录状态、书签与聊天记录不受影响",
            Group::Dev => "包管理器缓存，下次安装依赖会重新下载",
            Group::Bin => "清空后里面的文件无法再还原",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Risk {
    Safe,
    Careful,
    Danger,
}

impl Risk {
    pub fn text(self) -> &'static str {
        match self {
            Risk::Safe => "安全",
            Risk::Careful => "注意",
            Risk::Danger => "谨慎",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// 清空目录内所有条目，保留目录本身
    Contents,
    /// 整个目录/文件一并删除
    Whole,
}

pub struct Rule {
    pub id: &'static str,
    pub group: Group,
    pub name: &'static str,
    pub desc: &'static str,
    /// 支持 `%ENV%` 与某级目录的 `*` 通配
    pub targets: &'static [&'static str],
    pub mode: Mode,
    pub risk: Risk,
    /// 需要管理员权限才有完整效果
    pub admin: bool,
    pub default_on: bool,
    /// 清理前需要短暂停用的服务
    pub services: &'static [&'static str],
}

pub const RULES: &[Rule] = &[
    // ── 系统临时与日志 ──────────────────────────────────────────────
    Rule {
        id: "user-temp",
        group: Group::System,
        name: "用户临时文件",
        desc: "软件安装、解压、渲染时留下的 %TEMP% 残留，删除后自动重建",
        targets: &["%TEMP%"],
        mode: Mode::Contents,
        risk: Risk::Safe,
        admin: false,
        default_on: true,
        services: &[],
    },
    Rule {
        id: "win-temp",
        group: Group::System,
        name: "Windows 临时文件",
        desc: "系统级 Temp，安装程序与驱动留下的中间文件",
        targets: &["C:\\Windows\\Temp"],
        mode: Mode::Contents,
        risk: Risk::Safe,
        admin: true,
        default_on: true,
        services: &[],
    },
    Rule {
        id: "crash-dumps",
        group: Group::System,
        name: "崩溃转储文件",
        desc: "程序崩溃时写下的 .dmp 内存快照，单个常有几百 MB",
        targets: &["%LOCALAPPDATA%\\CrashDumps", "C:\\Windows\\Minidump"],
        mode: Mode::Contents,
        risk: Risk::Safe,
        admin: false,
        default_on: true,
        services: &[],
    },
    Rule {
        id: "wer",
        group: Group::System,
        name: "Windows 错误报告",
        desc: "错误报告队列与存档，长期不看就是纯占地方",
        targets: &[
            "C:\\ProgramData\\Microsoft\\Windows\\WER\\ReportQueue",
            "C:\\ProgramData\\Microsoft\\Windows\\WER\\ReportArchive",
            "C:\\ProgramData\\Microsoft\\Windows\\WER\\Temp",
        ],
        mode: Mode::Contents,
        risk: Risk::Safe,
        admin: true,
        default_on: true,
        services: &[],
    },
    Rule {
        id: "thumbnails",
        group: Group::System,
        name: "缩略图与图标缓存",
        desc: "资源管理器的图片预览缓存，删除后首次浏览稍慢，随后重建",
        targets: &[
            "%LOCALAPPDATA%\\Microsoft\\Windows\\Explorer\\thumbcache_*.db",
            "%LOCALAPPDATA%\\Microsoft\\Windows\\Explorer\\iconcache_*.db",
        ],
        mode: Mode::Whole,
        risk: Risk::Safe,
        admin: false,
        default_on: true,
        services: &[],
    },
    Rule {
        id: "d3d-cache",
        group: Group::System,
        name: "DirectX 着色器缓存",
        desc: "游戏与显卡驱动的着色器编译缓存，删掉后游戏首次加载会重新编译",
        targets: &["%LOCALAPPDATA%\\D3DSCache"],
        mode: Mode::Contents,
        risk: Risk::Safe,
        admin: false,
        default_on: true,
        services: &[],
    },
    Rule {
        id: "store-cache",
        group: Group::System,
        name: "Microsoft Store 缓存",
        desc: "应用商店的下载与图片缓存",
        targets: &[
            "%LOCALAPPDATA%\\Packages\\Microsoft.WindowsStore_8wekyb3d8bbwe\\LocalCache",
            "%LOCALAPPDATA%\\Packages\\Microsoft.WindowsStore_8wekyb3d8bbwe\\TempState",
        ],
        mode: Mode::Contents,
        risk: Risk::Safe,
        admin: false,
        default_on: false,
        services: &[],
    },
    Rule {
        id: "win-logs",
        group: Group::System,
        name: "系统组件日志",
        desc: "CBS / DISM 等服务日志，排障时才用得上，平时可有几百 MB",
        targets: &[
            "C:\\Windows\\Logs\\CBS",
            "C:\\Windows\\Logs\\DISM",
            "C:\\Windows\\Logs\\MoSetup",
            "C:\\Windows\\Logs\\WindowsUpdate",
        ],
        mode: Mode::Contents,
        risk: Risk::Careful,
        admin: true,
        default_on: false,
        services: &[],
    },
    Rule {
        id: "prefetch",
        group: Group::System,
        name: "预读取文件（Prefetch）",
        desc: "加速程序启动的预读数据，清掉后前几天启动会略慢，之后自动恢复",
        targets: &["C:\\Windows\\Prefetch"],
        mode: Mode::Contents,
        risk: Risk::Careful,
        admin: true,
        default_on: false,
        services: &[],
    },
    Rule {
        id: "recycle-bin",
        group: Group::Bin,
        name: "回收站",
        desc: "只清空 C 盘回收站，里面的文件将无法再还原；其它磁盘不受影响",
        targets: &[],
        mode: Mode::Whole,
        risk: Risk::Careful,
        admin: false,
        default_on: false,
        services: &[],
    },

    // ── 更新与升级残留 ──────────────────────────────────────────────
    Rule {
        id: "wu-download",
        group: Group::Update,
        name: "Windows 更新下载缓存",
        desc: "已安装更新的安装包，删掉不会卸载更新；清理时会短暂停用更新服务",
        targets: &["C:\\Windows\\SoftwareDistribution\\Download"],
        mode: Mode::Contents,
        risk: Risk::Safe,
        admin: true,
        default_on: true,
        services: &["wuauserv", "bits"],
    },
    Rule {
        id: "delivery-opt",
        group: Group::Update,
        name: "传递优化缓存",
        desc: "局域网/互联网分发更新时缓存的碎片",
        targets: &[
            "C:\\Windows\\SoftwareDistribution\\DeliveryOptimization",
            "C:\\Windows\\ServiceProfiles\\NetworkService\\AppData\\Local\\Microsoft\\Windows\\DeliveryOptimization",
        ],
        mode: Mode::Contents,
        risk: Risk::Safe,
        admin: true,
        default_on: true,
        services: &["DoSvc"],
    },
    Rule {
        id: "panther",
        group: Group::Update,
        name: "安装与升级日志",
        desc: "Windows 安装、升级过程记录的日志与临时文件",
        targets: &["C:\\Windows\\Panther", "C:\\Windows\\System32\\Sysprep\\Panther"],
        mode: Mode::Contents,
        risk: Risk::Careful,
        admin: true,
        default_on: false,
        services: &[],
    },
    Rule {
        id: "upgrade-temp",
        group: Group::Update,
        name: "升级临时目录",
        desc: "$WINDOWS.~BT 等升级中间产物，功能更新下载后常残留数 GB",
        targets: &["C:\\$WINDOWS.~BT", "C:\\$WINDOWS.~WS", "C:\\$GetCurrent", "C:\\ESD"],
        mode: Mode::Whole,
        risk: Risk::Danger,
        admin: true,
        default_on: false,
        services: &[],
    },
    Rule {
        id: "windows-old",
        group: Group::Update,
        name: "上一版本 Windows（Windows.old）",
        desc: "系统升级前的完整备份，删除后无法回退到旧版本，通常 10 GB 以上",
        targets: &["C:\\Windows.old"],
        mode: Mode::Whole,
        risk: Risk::Danger,
        admin: true,
        default_on: false,
        services: &[],
    },

    // ── 浏览器与应用缓存 ────────────────────────────────────────────
    Rule {
        id: "edge-cache",
        group: Group::App,
        name: "Microsoft Edge 网页缓存",
        desc: "所有浏览器配置文件的 Cache、代码缓存与 GPU 缓存，不影响书签和密码",
        targets: &[
            "%LOCALAPPDATA%\\Microsoft\\Edge\\User Data\\*\\Cache",
            "%LOCALAPPDATA%\\Microsoft\\Edge\\User Data\\*\\Code Cache",
            "%LOCALAPPDATA%\\Microsoft\\Edge\\User Data\\*\\GPUCache",
            "%LOCALAPPDATA%\\Microsoft\\Edge\\User Data\\*\\ShaderCache",
            "%LOCALAPPDATA%\\Microsoft\\Edge\\User Data\\*\\Service Worker\\CacheStorage",
        ],
        mode: Mode::Contents,
        risk: Risk::Safe,
        admin: false,
        default_on: true,
        services: &[],
    },
    Rule {
        id: "chrome-cache",
        group: Group::App,
        name: "Chrome 网页缓存",
        desc: "Chrome 各配置文件的缓存，清理后网页首次打开稍慢",
        targets: &[
            "%LOCALAPPDATA%\\Google\\Chrome\\User Data\\*\\Cache",
            "%LOCALAPPDATA%\\Google\\Chrome\\User Data\\*\\Code Cache",
            "%LOCALAPPDATA%\\Google\\Chrome\\User Data\\*\\GPUCache",
            "%LOCALAPPDATA%\\Google\\Chrome\\User Data\\*\\ShaderCache",
            "%LOCALAPPDATA%\\Google\\Chrome\\User Data\\*\\Service Worker\\CacheStorage",
        ],
        mode: Mode::Contents,
        risk: Risk::Safe,
        admin: false,
        default_on: true,
        services: &[],
    },
    Rule {
        id: "firefox-cache",
        group: Group::App,
        name: "Firefox 网页缓存",
        desc: "Firefox 各配置文件的 cache2 目录",
        targets: &["%LOCALAPPDATA%\\Mozilla\\Firefox\\Profiles\\*\\cache2"],
        mode: Mode::Contents,
        risk: Risk::Safe,
        admin: false,
        default_on: true,
        services: &[],
    },
    Rule {
        id: "chat-cache",
        group: Group::App,
        name: "聊天与办公软件缓存",
        desc: "Discord、Slack、Teams 的图片与代码缓存，不含聊天记录",
        targets: &[
            "%APPDATA%\\Discord\\Cache",
            "%APPDATA%\\Discord\\Code Cache",
            "%APPDATA%\\Discord\\GPUCache",
            "%APPDATA%\\Slack\\Cache",
            "%APPDATA%\\Slack\\Code Cache",
            "%APPDATA%\\Microsoft\\Teams\\Cache",
            "%APPDATA%\\Microsoft\\Teams\\Code Cache",
            "%APPDATA%\\Microsoft\\Teams\\GPUCache",
        ],
        mode: Mode::Contents,
        risk: Risk::Safe,
        admin: false,
        default_on: true,
        services: &[],
    },
    Rule {
        id: "wechat-cache",
        group: Group::App,
        name: "微信缓存",
        desc: "只清微信的 Cache 缓存目录，不碰聊天记录、图片、视频与接收的文件；清理后首次打开可能稍慢",
        targets: &[
            "%LOCALAPPDATA%\\Tencent\\WeChat\\Cache",
            "%APPDATA%\\Tencent\\WeChat\\Cache",
            "%LOCALAPPDATA%\\Tencent\\xwechat\\cache",
            "%USERPROFILE%\\Documents\\WeChat Files\\*\\FileStorage\\Cache",
        ],
        mode: Mode::Contents,
        risk: Risk::Careful,
        admin: false,
        default_on: false,
        services: &[],
    },
    Rule {
        id: "qq-cache",
        group: Group::App,
        name: "QQ 缓存",
        desc: "只清 QQ / QQNT 的 Cache、Code Cache、GPUCache，不碰聊天记录与接收的文件",
        targets: &[
            "%APPDATA%\\Tencent\\QQ\\Cache",
            "%APPDATA%\\Tencent\\QQNT\\Cache",
            "%LOCALAPPDATA%\\Tencent\\QQNT\\Cache",
            "%APPDATA%\\Tencent\\QQNT\\Code Cache",
            "%APPDATA%\\Tencent\\QQNT\\GPUCache",
        ],
        mode: Mode::Contents,
        risk: Risk::Careful,
        admin: false,
        default_on: false,
        services: &[],
    },

    // ── 开发工具缓存 ────────────────────────────────────────────────
    Rule {
        id: "npm-cache",
        group: Group::Dev,
        name: "npm 缓存",
        desc: "npm 下载过的包副本，项目本身不受影响，重装依赖会重新下载",
        targets: &["%LOCALAPPDATA%\\npm-cache\\_cacache"],
        mode: Mode::Contents,
        risk: Risk::Safe,
        admin: false,
        default_on: true,
        services: &[],
    },
    Rule {
        id: "pnpm-yarn",
        group: Group::Dev,
        name: "pnpm / Yarn 缓存",
        desc: "pnpm store 与 Yarn 缓存目录",
        targets: &[
            "%LOCALAPPDATA%\\pnpm-cache",
            "%LOCALAPPDATA%\\pnpm\\store",
            "%LOCALAPPDATA%\\Yarn\\Cache",
        ],
        mode: Mode::Contents,
        risk: Risk::Safe,
        admin: false,
        default_on: true,
        services: &[],
    },
    Rule {
        id: "pip-cache",
        group: Group::Dev,
        name: "pip 缓存",
        desc: "Python 包下载缓存，wheel 文件可重新下载",
        targets: &["%LOCALAPPDATA%\\pip\\Cache"],
        mode: Mode::Contents,
        risk: Risk::Safe,
        admin: false,
        default_on: true,
        services: &[],
    },
    Rule {
        id: "cargo-cache",
        group: Group::Dev,
        name: "Cargo 下载缓存",
        desc: "只清 .crate 压缩包缓存，已编译的 target 目录不动",
        targets: &["%USERPROFILE%\\.cargo\\registry\\cache"],
        mode: Mode::Contents,
        risk: Risk::Safe,
        admin: false,
        default_on: true,
        services: &[],
    },
    Rule {
        id: "gradle-cache",
        group: Group::Dev,
        name: "Gradle 缓存",
        desc: "Gradle 依赖与构建缓存，Android 项目常见占几 GB",
        targets: &["%USERPROFILE%\\.gradle\\caches"],
        mode: Mode::Contents,
        risk: Risk::Careful,
        admin: false,
        default_on: false,
        services: &[],
    },
    Rule {
        id: "nuget-cache",
        group: Group::Dev,
        name: "NuGet 全局包目录",
        desc: "已安装的 .NET 包，删除后下次还原要重新下载，项目多时较慢",
        targets: &["%USERPROFILE%\\.nuget\\packages"],
        mode: Mode::Contents,
        risk: Risk::Careful,
        admin: false,
        default_on: false,
        services: &[],
    },
    Rule {
        id: "installer-cache",
        group: Group::Dev,
        name: "Windows Installer 补丁缓存",
        desc: "MSI 补丁缓存，删除后部分软件无法修复/卸载，仅在空间极度紧张时使用",
        targets: &["C:\\Windows\\Installer\\$PatchCache$"],
        mode: Mode::Contents,
        risk: Risk::Danger,
        admin: true,
        default_on: false,
        services: &[],
    },
    Rule {
        id: "package-cache",
        group: Group::Dev,
        name: "Visual Studio 安装缓存",
        desc: "VS / Build Tools 的安装包缓存，删除后修复与修改安装需重新下载",
        targets: &["C:\\ProgramData\\Package Cache"],
        mode: Mode::Contents,
        risk: Risk::Danger,
        admin: true,
        default_on: false,
        services: &[],
    },
];

/// 把规则的模板解析为实际存在的路径
pub fn resolve(rule: &Rule) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for t in rule.targets {
        for p in fsx::resolve_target(t) {
            if !out.iter().any(|x| x == &p) {
                out.push(p);
            }
        }
    }
    out
}

use crate::fsx;
