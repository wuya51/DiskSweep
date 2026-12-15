//! 重复文件副本的删除：后台逐文件移入回收站，并把进度回报给 UI。
//!
//! 主线程只负责收消息和重绘，SHFileOperation 阻塞时界面仍然响应；
//! 每个文件单独调用，失败原因按文件记录，不会被整批操作的 0x20 掩盖。
#![cfg(target_os = "windows")]

use std::sync::mpsc::{channel, Receiver, Sender};

use crate::winapi::{self, RecycleReport};

pub enum Msg {
    /// 已处理数量 / 总数量
    Progress { done: usize, total: usize },
    Done(RecycleReport),
}

/// 启动一次删除，立刻返回接收端供 UI 轮询。
pub fn start(paths: Vec<String>) -> Receiver<Msg> {
    let (tx, rx) = channel();
    std::thread::spawn(move || run(paths, tx));
    rx
}

fn run(paths: Vec<String>, tx: Sender<Msg>) {
    let report = winapi::recycle_each_with(&paths, |done, total| {
        let _ = tx.send(Msg::Progress { done, total });
    });
    let _ = tx.send(Msg::Done(report));
}
