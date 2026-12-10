//! 焦点后端：统一 [`FocusWatcher`] Trait + 120ms 状态防抖。
//!
//! | 后端 | 场景 | 实现 |
//! |---|---|---|
//! | [`wayland`] | Wayland 合成器 + `zwp_input_method_v2` | `activate` / `deactivate` → Show / Hide |
//! | [`x11_dbus`] | X11 桌面 | Fcitx5 状态信号 + AT-SPI2 `object:state-changed:focused` |
//! | [`fallback`] | KMSDRM / 无桌面 | 手柄热键唤起 + stdin 控制 + 独立 OSK（stdout） |
//! | [`sim`] | 调试 / 测试 | 键盘 F9/F10/F11 与 CLI 直接注入 [`FocusEvent`] |
//! | [`probe`] | 启动自检 | 判断本会话能否自动弹出（X11→AT-SPI2 / wlroots→input-method-v2 / GNOME→需 IBus） |
//!
//! 所有后端线程只做一件事：把 `FocusEvent` 推进 `mpsc` 通道；主循环按帧拉取，
//! 经 [`Debounce`] 稳定 120ms 后才交给状态机——这样合成器抖动不会造成轮盘闪烁。

pub mod fallback;
pub mod probe;
pub mod sim;
#[cfg(all(target_os = "linux", feature = "wayland-im"))]
pub mod wayland;
#[cfg(all(target_os = "linux", feature = "dbus"))]
pub mod x11_dbus;

use std::time::{Duration, Instant};

use crate::config::{FocusBackend, FocusConfig};

/// 焦点事件（已抽象掉平台差异）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FocusEvent {
    /// 文本控件获焦 → 自动弹出轮盘。
    Show,
    /// 失焦 → 自动隐藏。
    Hide,
    /// 提交已就绪（某些合成器在输入上下文提交后发出）。
    CommitReady,
}

impl FocusEvent {
    pub fn name(self) -> &'static str {
        match self {
            FocusEvent::Show => "show",
            FocusEvent::Hide => "hide",
            FocusEvent::CommitReady => "commit-ready",
        }
    }

    pub fn parse(s: &str) -> Option<FocusEvent> {
        match s.trim().to_ascii_lowercase().as_str() {
            "show" | "focus" | "activate" => Some(FocusEvent::Show),
            "hide" | "blur" | "deactivate" => Some(FocusEvent::Hide),
            "commit" | "commit-ready" | "commit_ready" => Some(FocusEvent::CommitReady),
            _ => None,
        }
    }
}

/// 焦点监听后端统一接口（非阻塞拉取）。
pub trait FocusWatcher: Send {
    fn poll(&mut self) -> Option<FocusEvent>;
    fn backend_name(&self) -> &'static str;
}

/// 120ms 状态防抖：同一事件必须稳定存在 `window` 才开始生效。
#[derive(Clone, Debug)]
pub struct Debounce {
    window: Duration,
    armed: Option<(FocusEvent, Instant)>,
}

impl Debounce {
    pub fn new(window_ms: u64) -> Self {
        Debounce {
            window: Duration::from_millis(window_ms.max(1)),
            armed: None,
        }
    }

    pub fn window_ms(&self) -> u64 {
        self.window.as_millis() as u64
    }

    pub fn reset(&mut self) {
        self.armed = None;
    }

    /// 推送一个原始事件；只有稳定满窗口才返回应派发的事件。
    pub fn push(&mut self, ev: FocusEvent, now: Instant) -> Option<FocusEvent> {
        match self.armed {
            Some((pending, since)) if pending == ev => {
                if now.saturating_duration_since(since) >= self.window {
                    self.armed = None;
                    Some(ev)
                } else {
                    None
                }
            }
            _ => {
                // 事件切换（含抖动）→ 重新计时，旧事件丢弃
                self.armed = Some((ev, now));
                None
            }
        }
    }

    /// 推进时间（处理“没有新事件但已稳定满窗口”的情况）。
    pub fn poll(&mut self, now: Instant) -> Option<FocusEvent> {
        match self.armed {
            Some((ev, since)) if now.saturating_duration_since(since) >= self.window => {
                self.armed = None;
                Some(ev)
            }
            _ => None,
        }
    }
}

/// 焦点运行时：一个后端 + 一个模拟触发器 + 防抖调度。
pub struct FocusRuntime {
    pub backend: &'static str,
    watcher: Box<dyn FocusWatcher>,
    debounce: Debounce,
    trigger: sim::SyntheticTrigger,
}

impl FocusRuntime {
    pub fn new(
        backend: &'static str,
        watcher: Box<dyn FocusWatcher>,
        debounce_ms: u64,
        trigger: sim::SyntheticTrigger,
    ) -> Self {
        FocusRuntime {
            backend,
            watcher,
            debounce: Debounce::new(debounce_ms),
            trigger,
        }
    }

    /// 拉取（已防抖）的焦点事件。
    pub fn poll(&mut self) -> Option<FocusEvent> {
        let now = Instant::now();
        while let Some(ev) = self.watcher.poll() {
            if let Some(out) = self.debounce.push(ev, now) {
                return Some(out);
            }
        }
        self.debounce.poll(Instant::now())
    }

    /// 模拟触发器（键盘 F9/F10/F11、`--emit-focus`、测试）。
    pub fn trigger(&self) -> &sim::SyntheticTrigger {
        &self.trigger
    }

    pub fn debounce_ms(&self) -> u64 {
        self.debounce.window_ms()
    }
}

/// 按配置装配焦点运行时（自动探测可用后端）。
pub fn runtime_for(cfg: &FocusConfig) -> FocusRuntime {
    let (tx, watcher) = sim::ChannelWatcher::pair("channel");
    let trigger = sim::SyntheticTrigger::new(tx.clone());

    let backend = match cfg.backend {
        FocusBackend::Fallback => spawn_fallback(&tx),
        FocusBackend::Wayland => spawn_wayland(&tx)
            .or_else(|| spawn_x11(&tx, cfg))
            .unwrap_or_else(|| spawn_fallback(&tx)),
        FocusBackend::X11 => spawn_x11(&tx, cfg).unwrap_or_else(|| spawn_fallback(&tx)),
        FocusBackend::Auto => {
            if std::env::var_os("WAYLAND_DISPLAY").is_some() {
                spawn_wayland(&tx)
                    .or_else(|| {
                        if std::env::var_os("DISPLAY").is_some() {
                            spawn_x11(&tx, cfg)
                        } else {
                            None
                        }
                    })
                    .unwrap_or_else(|| spawn_fallback(&tx))
            } else if std::env::var_os("DISPLAY").is_some() {
                spawn_x11(&tx, cfg).unwrap_or_else(|| spawn_fallback(&tx))
            } else {
                spawn_fallback(&tx)
            }
        }
    };

    FocusRuntime::new(backend, Box::new(watcher), cfg.debounce_ms, trigger)
}

#[cfg(all(target_os = "linux", feature = "wayland-im"))]
fn spawn_wayland(tx: &sim::Sender) -> Option<&'static str> {
    match wayland::spawn(tx.clone()) {
        Ok(()) => Some("wayland(input-method-v2)"),
        Err(err) => {
            eprintln!("[focus] Wayland input-method-v2 不可用（{err:#}），降级");
            None
        }
    }
}

#[cfg(not(all(target_os = "linux", feature = "wayland-im")))]
fn spawn_wayland(_tx: &sim::Sender) -> Option<&'static str> {
    eprintln!("[focus] 未启用 `wayland-im` feature，跳过 Wayland 后端");
    None
}

#[cfg(all(target_os = "linux", feature = "dbus"))]
fn spawn_x11(tx: &sim::Sender, cfg: &FocusConfig) -> Option<&'static str> {
    match x11_dbus::spawn(tx.clone(), cfg.x11_atspi, cfg.x11_fcitx5) {
        Ok(()) => Some("x11(dbus)"),
        Err(err) => {
            eprintln!("[focus] D-Bus 焦点后端不可用（{err:#}），降级");
            None
        }
    }
}

#[cfg(not(all(target_os = "linux", feature = "dbus")))]
fn spawn_x11(_tx: &sim::Sender, _cfg: &FocusConfig) -> Option<&'static str> {
    eprintln!("[focus] 未启用 `dbus` feature，跳过 X11 D-Bus 后端");
    None
}

fn spawn_fallback(tx: &sim::Sender) -> &'static str {
    fallback::spawn(tx.clone());
    "fallback(stdin+hotkey)"
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn debounce_holds_until_stable() {
        let mut d = Debounce::new(120);
        let t0 = Instant::now();
        assert_eq!(d.push(FocusEvent::Show, t0), None);
        assert_eq!(
            d.push(FocusEvent::Show, t0 + Duration::from_millis(60)),
            None
        );
        assert_eq!(
            d.push(FocusEvent::Show, t0 + Duration::from_millis(121)),
            Some(FocusEvent::Show)
        );
    }

    #[test]
    fn debounce_swallows_flapping() {
        let mut d = Debounce::new(120);
        let t0 = Instant::now();
        assert_eq!(d.push(FocusEvent::Show, t0), None);
        assert_eq!(
            d.push(FocusEvent::Hide, t0 + Duration::from_millis(30)),
            None,
            "焦点抖动（Show→Hide）不得放行"
        );
        assert_eq!(
            d.push(FocusEvent::Show, t0 + Duration::from_millis(50)),
            None
        );
        assert_eq!(
            d.push(FocusEvent::Show, t0 + Duration::from_millis(171)),
            Some(FocusEvent::Show)
        );
    }

    #[test]
    fn poll_releases_without_new_events() {
        let mut d = Debounce::new(120);
        let t0 = Instant::now();
        d.push(FocusEvent::Hide, t0);
        assert_eq!(d.poll(t0 + Duration::from_millis(80)), None);
        assert_eq!(
            d.poll(t0 + Duration::from_millis(200)),
            Some(FocusEvent::Hide)
        );
        assert_eq!(d.poll(t0 + Duration::from_millis(400)), None);
    }

    #[test]
    fn synthetic_trigger_reaches_dispatcher_through_debounce() {
        let (tx, watcher) = sim::ChannelWatcher::pair("sim");
        let trigger = sim::SyntheticTrigger::new(tx);
        let mut rt = FocusRuntime::new("sim", Box::new(watcher), 10, trigger.clone());
        trigger.show();
        assert_eq!(rt.poll(), None, "第一次拉取只 arm，不满 10ms 不放行");
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(rt.poll(), Some(FocusEvent::Show));
        assert_eq!(rt.poll(), None);
        assert_eq!(rt.debounce_ms(), 10);
    }

    #[test]
    fn focus_event_parsing() {
        assert_eq!(FocusEvent::parse("show"), Some(FocusEvent::Show));
        assert_eq!(FocusEvent::parse("deactivate"), Some(FocusEvent::Hide));
        assert_eq!(
            FocusEvent::parse("commit-ready"),
            Some(FocusEvent::CommitReady)
        );
        assert_eq!(FocusEvent::parse("??"), None);
    }
}
