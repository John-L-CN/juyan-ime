//! 会话探测：这台机器上「焦点自动弹出」到底走哪条路。
//!
//! 结论表（也是 README 里那张矩阵的代码版）：
//!
//! | 会话 | 可用自动弹出路径 |
//! |---|---|
//! | X11 / Xorg | AT-SPI2 `object:state-changed:focused`（`onboard` 同款） |
//! | wlroots Wayland（Sway / labwc / Hyprland / river） | `zwp_input_method_v2` 的 `activate` |
//! | GNOME / mutter Wayland | **外部进程拿不到焦点事件**；需 IBus 引擎或切 Xorg |
//! | KDE KWin Wayland | `zwp_input_method_v2` |
//! | 无桌面（KMSDRM / SSH） | 没有焦点概念 → 手柄热键 / stdin 唤起 |

/// 当前图形会话类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionKind {
    /// wlroots 系合成器（支持 input-method-v2）
    WaylandWlroots,
    /// GNOME / mutter（不支持 input-method-v2）
    WaylandGnome,
    /// 其它 Wayland 合成器
    WaylandOther,
    X11,
    Headless,
}

impl SessionKind {
    pub fn name(self) -> &'static str {
        match self {
            SessionKind::WaylandWlroots => "wayland(wlroots)",
            SessionKind::WaylandGnome => "wayland(gnome/mutter)",
            SessionKind::WaylandOther => "wayland(other)",
            SessionKind::X11 => "x11",
            SessionKind::Headless => "headless",
        }
    }
}

/// 自动弹出所依赖的机制。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoPopup {
    /// `zwp_input_method_v2`（需合成器把本进程当输入法启动）
    InputMethodV2,
    /// AT-SPI2 焦点事件（X11）
    Atspi,
    /// IBus 引擎（GNOME 下唯一正规路径，尚未实现）
    Ibus,
    /// 只能手柄热键 / stdin 唤起
    HotkeyOnly,
}

impl AutoPopup {
    pub fn name(self) -> &'static str {
        match self {
            AutoPopup::InputMethodV2 => "input-method-v2",
            AutoPopup::Atspi => "at-spi2",
            AutoPopup::Ibus => "ibus(未实现，暂降级热键)",
            AutoPopup::HotkeyOnly => "hotkey/stdin",
        }
    }

    /// 当前构建能否直接自动弹出。
    pub fn works_today(self) -> bool {
        matches!(
            self,
            AutoPopup::InputMethodV2 | AutoPopup::Atspi | AutoPopup::HotkeyOnly
        )
    }
}

/// 探测结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Probe {
    pub session: SessionKind,
    pub desktop: String,
    pub auto_popup: AutoPopup,
    pub advice: &'static str,
}

impl Probe {
    pub fn summary(&self) -> String {
        format!(
            "会话={} (XDG_CURRENT_DESKTOP={:?}) | 自动弹出={}{} | 建议：{}",
            self.session.name(),
            self.desktop,
            self.auto_popup.name(),
            if self.auto_popup.works_today() {
                ""
            } else {
                "（当前走热键降级）"
            },
            self.advice
        )
    }
}

/// 用真实环境变量探测。
pub fn probe() -> Probe {
    probe_with(|key| std::env::var(key).ok())
}

/// 可注入环境变量的探测（单测用）。
pub fn probe_with(get: impl Fn(&str) -> Option<String>) -> Probe {
    let desktop = get("XDG_CURRENT_DESKTOP")
        .or_else(|| get("XDG_SESSION_DESKTOP"))
        .unwrap_or_default()
        .to_ascii_lowercase();
    let wayland = get("WAYLAND_DISPLAY").is_some();
    let x11 = get("DISPLAY").is_some();

    let session = if wayland {
        if desktop.contains("gnome") || desktop.contains("ubuntu") {
            SessionKind::WaylandGnome
        } else if [
            "sway", "labwc", "hyprland", "river", "wayfire", "wlroots", "kwin",
        ]
        .iter()
        .any(|d| desktop.contains(d))
        {
            SessionKind::WaylandWlroots
        } else {
            SessionKind::WaylandOther
        }
    } else if x11 {
        SessionKind::X11
    } else {
        SessionKind::Headless
    };

    let (auto_popup, advice) = match session {
        SessionKind::X11 => (
            AutoPopup::Atspi,
            "Xorg 会话：AT-SPI2 直接可用（需开启辅助功能总线）",
        ),
        SessionKind::WaylandWlroots => (
            AutoPopup::InputMethodV2,
            "需由合成器把本程序作为输入法启动（Sway: `input method`）",
        ),
        SessionKind::WaylandOther => (
            AutoPopup::InputMethodV2,
            "先试 input-method-v2；不支持则用手柄热键或切 Xorg",
        ),
        SessionKind::WaylandGnome => (
            AutoPopup::Ibus,
            "GNOME 下建议登录时选 “Ubuntu on Xorg”，或等 IBus 引擎后端；现用手柄热键唤起",
        ),
        SessionKind::Headless => (
            AutoPopup::HotkeyOnly,
            "无桌面：轮盘常驻 + 手柄热键 / stdin（show/hide/commit）",
        ),
    };

    Probe {
        session,
        desktop,
        auto_popup,
        advice,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let owned: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |key: &str| owned.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    }

    #[test]
    fn xorg_uses_atspi() {
        let p = probe_with(env(&[
            ("DISPLAY", ":0"),
            ("XDG_CURRENT_DESKTOP", "ubuntu:GNOME"),
        ]));
        assert_eq!(p.session, SessionKind::X11);
        assert_eq!(p.auto_popup, AutoPopup::Atspi);
        assert!(p.auto_popup.works_today());
    }

    #[test]
    fn gnome_wayland_needs_ibus_and_is_flagged() {
        let p = probe_with(env(&[
            ("WAYLAND_DISPLAY", "wayland-0"),
            ("DISPLAY", ":0"),
            ("XDG_CURRENT_DESKTOP", "ubuntu:GNOME"),
        ]));
        assert_eq!(p.session, SessionKind::WaylandGnome);
        assert_eq!(p.auto_popup, AutoPopup::Ibus);
        assert!(
            !p.auto_popup.works_today(),
            "GNOME Wayland 下当前只能热键降级"
        );
        assert!(p.summary().contains("热键"));
    }

    #[test]
    fn wlroots_wayland_uses_input_method_v2() {
        for desk in ["sway", "labwc", "Hyprland", "river"] {
            let p = probe_with(env(&[
                ("WAYLAND_DISPLAY", "wayland-1"),
                ("XDG_CURRENT_DESKTOP", desk),
            ]));
            assert_eq!(p.session, SessionKind::WaylandWlroots, "{desk}");
            assert_eq!(p.auto_popup, AutoPopup::InputMethodV2);
            assert!(p.auto_popup.works_today());
        }
    }

    #[test]
    fn unknown_wayland_is_optimistic_but_advised() {
        let p = probe_with(env(&[("WAYLAND_DISPLAY", "wayland-2")]));
        assert_eq!(p.session, SessionKind::WaylandOther);
        assert_eq!(p.auto_popup, AutoPopup::InputMethodV2);
    }

    #[test]
    fn headless_falls_back_to_hotkey() {
        let p = probe_with(env(&[]));
        assert_eq!(p.session, SessionKind::Headless);
        assert_eq!(p.auto_popup, AutoPopup::HotkeyOnly);
        assert!(p.summary().contains("headless"));
    }
}
