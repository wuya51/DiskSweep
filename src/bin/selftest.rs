//! 自检：只读验证规则解析、磁盘统计、注册表读取是否正常。不删除任何文件。
#![allow(dead_code)]
#![allow(unused_imports)]
#[path = "../clean.rs"]
mod clean;
#[path = "../fsx.rs"]
mod fsx;
#[path = "../orphans.rs"]
mod orphans;
#[path = "../reg.rs"]
mod reg;
#[path = "../rules.rs"]
mod rules;
#[path = "../scan.rs"]
mod scan;
#[path = "../verinfo.rs"]
mod verinfo;
#[path = "../winapi.rs"]
mod winapi;

use std::sync::atomic::AtomicBool;

fn main() {
    println!("DiskSweep 自检（只读，不删除任何文件）");
    println!("管理员上下文: {}", winapi::is_admin());

    let drives = winapi::fixed_drives();
    for d in &drives {
        println!(
            "磁盘 {} 总 {} 可用 {}",
            d.root,
            fsx::human_size(d.total),
            fsx::human_size(d.free)
        );
    }

    println!("\n── 清理规则 ──");
    let cancel = AtomicBool::new(false);
    let mut total = 0u64;
    let mut hit = 0usize;
    let mut gsum: std::collections::BTreeMap<&str, u64> = std::collections::BTreeMap::new();
    for rule in rules::RULES {
        let paths = rules::resolve(rule);
        if paths.is_empty() {
            continue;
        }
        let mut bytes = 0u64;
        let mut files = 0u64;
        for p in &paths {
            let st = fsx::size_of(p, &cancel);
            bytes += st.bytes;
            files += st.files;
        }
        total += bytes;
        hit += 1;
        *gsum.entry(rule.group.title()).or_insert(0) += bytes;
        println!(
            "{:<26} {:>10}  {:>3} 路径 {:>7} 文件  [{}]",
            rule.name,
            fsx::human_size(bytes),
            paths.len(),
            files,
            rule.risk.text()
        );
    }
    println!("命中 {hit} 条规则，合计可清理 {}", fsx::human_size(total));
    println!("\n── 分组小计 ──");
    for (k, v) in &gsum {
        println!("{:<24} {}", k, fsx::human_size(*v));
    }
    println!("TEMP = {:?}", std::env::var("TEMP"));

    println!("\n── 卸载表（只读）──");
    let inst = orphans::installed_programs();
    println!("已安装程序登记 {} 条", inst.len());
    for i in inst.iter().take(5) {
        println!("  {} / {}", i.name, i.publisher);
    }

    println!("\n── 系统大文件 ──");
    for b in scan::system_big_files(&cancel) {
        println!("  {:<16} {:>10}  {}", b.name, fsx::human_size(b.bytes), b.note);
    }

    println!("\n自检完成。");
}
