//! 后端 3（KMSDRM / 独立降级）：无桌面环境或未检测到焦点服务时的兜底。
//!
//! 两种唤起方式：
//! 1. **全局手柄热键**：掌机上由 `input` 层把 `LB+RB`（可配）直接翻译成 [`FocusEvent::Show`]；
//! 2. **独立 OSK / stdin 控制**：`--mode stdout` 下由外部脚本或 FIFO 发送
//!    `show / hide / commit` 文本指令（见本模块的 stdin 线程）。
//!
//! 启动即推一次 `Show`：无焦点服务时轮盘默认常驻，符合掌机“独立 OSK”的用法。

use std::io::BufRead;

use super::sim::{self, FocusEvent};

/// 启动 stdin 控制线程，并在启动时推一次 `Show`。
pub fn spawn(tx: sim::Sender) {
    // 无桌面：默认常驻，先 Show（防抖 120ms 后才生效，用户不会看到抖动）。
    let _ = tx.send(FocusEvent::Show);

    std::thread::Builder::new()
        .name("juyan-focus-stdin".into())
        .spawn(move || {
            let stdin = std::io::stdin();
            let mut line = String::new();
            loop {
                line.clear();
                match stdin.lock().read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {
                        if let Some(ev) = FocusEvent::parse(&line) {
                            let _ = tx.send(ev);
                        }
                    }
                    Err(_) => break,
                }
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawn_emits_initial_show() {
        use super::super::FocusWatcher;
        let (tx, mut w) = super::super::sim::ChannelWatcher::pair("fallback");
        spawn(tx);
        // 第一次 poll 一定是 Show
        assert_eq!(w.poll(), Some(FocusEvent::Show));
    }
}
