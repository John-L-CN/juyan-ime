//! 上屏注入：`OutputSink` Trait + 四种实现。
//!
//! | Sink | 场景 | 说明 |
//! |---|---|---|
//! | [`StdoutSink`] | 独立 OSK / `--mode stdout` / CI | 直接打印提交文本（最可靠，永不失败） |
//! | [`Fcitx5Sink`] | X11 桌面 | D-Bus `Controller1.CreateInputContext` + `CommitString`（骨架） |
//! | [`WaylandSink`] | Wayland 合成器 | `zwp_virtual_keyboard_v1`（`wayland-im` feature，骨架） |
//! | [`ClipboardSink`] | 兜底 | `wl-copy` / `xclip` / `xsel` 写剪贴板 |
//!
//! `auto` 的探测顺序：Wayland → Fcitx5 → 剪贴板 → stdout。

use std::io::Write;
use std::process::{Command, Stdio};

use crate::config::{OutputConfig, SinkKind};

/// 上屏接口。
pub trait OutputSink: Send {
    fn commit(&mut self, text: &str);
    fn name(&self) -> &'static str;
}

/// 标准输出（独立 OSK / 调试）。
pub struct StdoutSink;

impl OutputSink for StdoutSink {
    fn commit(&mut self, text: &str) {
        println!("{text}");
        let _ = std::io::stdout().flush();
    }
    fn name(&self) -> &'static str {
        "stdout"
    }
}

/// 剪贴板（`wl-copy` / `xclip` / `xsel`）。剪贴板成功也视为“上屏”兜底。
pub struct ClipboardSink {
    cmd: String,
}

impl ClipboardSink {
    pub fn new(cmd: String) -> Self {
        ClipboardSink { cmd }
    }

    /// 探测可用命令。
    pub fn detect(candidates: &[String]) -> Option<Self> {
        for c in candidates {
            let bin = c.split_whitespace().next().unwrap_or("");
            if bin.is_empty() {
                continue;
            }
            if which(bin) {
                return Some(ClipboardSink::new(c.clone()));
            }
        }
        None
    }
}

impl OutputSink for ClipboardSink {
    fn commit(&mut self, text: &str) {
        let parts: Vec<&str> = self.cmd.split_whitespace().collect();
        if parts.is_empty() {
            return;
        }
        let mut child = match Command::new(parts[0])
            .args(&parts[1..])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(c) => c,
            Err(err) => {
                eprintln!("[output] 剪贴板命令启动失败：{err}");
                return;
            }
        };
        if let Some(stdin) = child.stdin.as_mut() {
            let _ = stdin.write_all(text.as_bytes());
        }
        let _ = child.wait();
    }
    fn name(&self) -> &'static str {
        "clipboard"
    }
}

/// Fcitx5 D-Bus 注入（骨架）：创建输入上下文并提交字符串。
#[cfg(all(target_os = "linux", feature = "dbus"))]
pub struct Fcitx5Sink {
    conn: Option<zbus::blocking::Connection>,
    context: Option<String>,
}

#[cfg(all(target_os = "linux", feature = "dbus"))]
impl Fcitx5Sink {
    pub fn detect() -> Option<Self> {
        let conn = zbus::blocking::Connection::session().ok()?;
        let reply = conn
            .call_method(
                Some("org.fcitx.Fcitx5"),
                "/controller",
                Some("org.fcitx.Fcitx5.Controller1"),
                "CreateInputContext",
                &("juyan-ime",),
            )
            .ok()?;
        let path: zbus::zvariant::OwnedObjectPath = reply.body().deserialize().ok()?;
        Some(Fcitx5Sink {
            conn: Some(conn),
            context: Some(path.to_string()),
        })
    }
}

#[cfg(all(target_os = "linux", feature = "dbus"))]
impl OutputSink for Fcitx5Sink {
    fn commit(&mut self, text: &str) {
        let (Some(conn), Some(path)) = (&self.conn, &self.context) else {
            eprintln!("[output] Fcitx5 上下文不可用");
            return;
        };
        if let Err(err) = conn.call_method(
            Some("org.fcitx.Fcitx5"),
            path.as_str(),
            Some("org.fcitx.Fcitx5.InputContext1"),
            "CommitString",
            &(text,),
        ) {
            eprintln!("[output] Fcitx5 CommitString 失败：{err}");
        }
    }
    fn name(&self) -> &'static str {
        "fcitx5"
    }
}

/// Wayland 虚拟键盘注入（骨架，`wayland-im` feature）。
#[cfg(all(target_os = "linux", feature = "wayland-im"))]
pub struct WaylandSink;

#[cfg(all(target_os = "linux", feature = "wayland-im"))]
impl WaylandSink {
    pub fn detect() -> Option<Self> {
        std::env::var_os("WAYLAND_DISPLAY").map(|_| WaylandSink)
    }
}

#[cfg(all(target_os = "linux", feature = "wayland-im"))]
impl OutputSink for WaylandSink {
    fn commit(&mut self, text: &str) {
        // 真实实现：绑定 zwp_virtual_keyboard_manager_v1 → 创建 keyboard →
        // keymap(xkb) → commit 字符串按 keysym 逐个 key(press/release)。
        // 规划态：先把文本放到 stdout，保证不丢内容。
        println!("{text}");
    }
    fn name(&self) -> &'static str {
        "wayland-virtual-keyboard"
    }
}

/// 是否在 PATH 中。
pub fn which(bin: &str) -> bool {
    if bin.contains('/') {
        return std::path::Path::new(bin).exists();
    }
    std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths).any(|p| {
                let candidate = p.join(bin);
                candidate.is_file()
            })
        })
        .unwrap_or(false)
}

/// 依配置挑选 sink（保证总有可用实现）。
pub fn select(cfg: &OutputConfig) -> Box<dyn OutputSink> {
    match cfg.sink {
        SinkKind::Stdout => Box::new(StdoutSink),
        SinkKind::Clipboard => match ClipboardSink::detect(&cfg.clipboard_cmds) {
            Some(s) => Box::new(s),
            None => {
                eprintln!("[output] 未找到剪贴板命令，退回 stdout");
                Box::new(StdoutSink)
            }
        },
        SinkKind::Fcitx5 => select_fcitx5(cfg),
        SinkKind::Wayland => select_wayland(cfg),
        SinkKind::Auto => {
            if let Some(s) = detect_wayland() {
                return s;
            }
            if let Some(s) = detect_fcitx5() {
                return s;
            }
            if let Some(s) = ClipboardSink::detect(&cfg.clipboard_cmds) {
                return Box::new(s);
            }
            Box::new(StdoutSink)
        }
    }
}

fn select_fcitx5(cfg: &OutputConfig) -> Box<dyn OutputSink> {
    #[cfg(all(target_os = "linux", feature = "dbus"))]
    {
        if let Some(s) = Fcitx5Sink::detect() {
            return Box::new(s);
        }
        eprintln!("[output] Fcitx5 不可用");
    }
    let _ = cfg;
    Box::new(StdoutSink)
}

fn select_wayland(cfg: &OutputConfig) -> Box<dyn OutputSink> {
    detect_wayland().unwrap_or_else(|| {
        eprintln!("[output] Wayland 虚拟键盘不可用，退回剪贴板/stdout");
        ClipboardSink::detect(&cfg.clipboard_cmds)
            .map(|s| Box::new(s) as Box<dyn OutputSink>)
            .unwrap_or_else(|| Box::new(StdoutSink))
    })
}

fn detect_wayland() -> Option<Box<dyn OutputSink>> {
    #[cfg(all(target_os = "linux", feature = "wayland-im"))]
    {
        if let Some(s) = WaylandSink::detect() {
            return Some(Box::new(s));
        }
    }
    None
}

fn detect_fcitx5() -> Option<Box<dyn OutputSink>> {
    #[cfg(all(target_os = "linux", feature = "dbus"))]
    {
        if let Some(s) = Fcitx5Sink::detect() {
            return Some(Box::new(s));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stdout_sink_never_fails() {
        let mut s = StdoutSink;
        s.commit("是");
        assert_eq!(s.name(), "stdout");
    }

    #[test]
    fn clipboard_detects_available_binary() {
        let found = ClipboardSink::detect(&["definitely-not-a-real-binary".into()]);
        assert!(found.is_none());
        // sh 一定存在
        assert!(which("sh"));
        assert!(!which("definitely-not-a-real-binary"));
    }

    #[test]
    fn select_always_returns_a_sink() {
        let stdout_cfg = OutputConfig {
            sink: SinkKind::Stdout,
            ..OutputConfig::default()
        };
        assert_eq!(select(&stdout_cfg).name(), "stdout");
        let fcitx_cfg = OutputConfig {
            sink: SinkKind::Fcitx5, // 无 fcitx5 时降级
            ..OutputConfig::default()
        };
        let name = select(&fcitx_cfg).name();
        assert!(name == "fcitx5" || name == "stdout");
    }
}
