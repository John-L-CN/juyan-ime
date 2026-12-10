//! 调试 / 测试用焦点后后端：`mpsc` 通道 + 模拟触发器。
//!
//! 键盘 `F9 / F10 / F11`、命令行 `--emit-focus show --emit-focus hide` 以及单元测试
//! 都通过 [`SyntheticTrigger`] 直接注入 [`FocusEvent`]，用于验证“自动弹出/隐藏”状态机。

use std::sync::mpsc::{self, Receiver as MpscReceiver, Sender as MpscSender};

pub use super::FocusEvent;
use super::FocusWatcher;

/// 通道发送端别名（便于跨模块引用）。
pub type Sender = MpscSender<FocusEvent>;
/// 通道接收端别名。
pub type Receiver = MpscReceiver<FocusEvent>;

/// 基于通道的后端：所有真实后端都把事件推进同一条通道。
pub struct ChannelWatcher {
    rx: MpscReceiver<FocusEvent>,
    name: &'static str,
}

impl ChannelWatcher {
    /// 返回 `(发送端, 后端)`；发送端交给真实后端线程使用。
    pub fn pair(name: &'static str) -> (Sender, ChannelWatcher) {
        let (tx, rx) = mpsc::channel();
        (tx, ChannelWatcher { rx, name })
    }

    pub fn name(&self) -> &'static str {
        self.name
    }
}

impl FocusWatcher for ChannelWatcher {
    fn poll(&mut self) -> Option<FocusEvent> {
        self.rx.try_recv().ok()
    }

    fn backend_name(&self) -> &'static str {
        self.name
    }
}

/// 模拟触发器：调试热键 / CLI / 测试注入焦点事件。
#[derive(Clone, Debug)]
pub struct SyntheticTrigger {
    tx: Sender,
}

impl SyntheticTrigger {
    pub fn new(tx: Sender) -> Self {
        SyntheticTrigger { tx }
    }

    pub fn send(&self, ev: FocusEvent) {
        let _ = self.tx.send(ev);
    }

    pub fn show(&self) {
        self.send(FocusEvent::Show);
    }

    pub fn hide(&self) {
        self.send(FocusEvent::Hide);
    }

    pub fn commit_ready(&self) {
        self.send(FocusEvent::CommitReady);
    }

    /// 取出内部发送端（供 `FocusRuntime` 组装测试用）。
    pub fn clone_sender(&self) -> Sender {
        self.tx.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigger_pushes_into_channel() {
        let (tx, mut w) = ChannelWatcher::pair("sim");
        let trigger = SyntheticTrigger::new(tx);
        assert_eq!(w.poll(), None);
        trigger.show();
        assert_eq!(w.poll(), Some(FocusEvent::Show));
        trigger.commit_ready();
        assert_eq!(w.poll(), Some(FocusEvent::CommitReady));
        assert_eq!(w.backend_name(), "sim");
        assert_eq!(w.poll(), None);
    }
}
