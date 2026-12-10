//! 后端 2（X11 / 桌面 Linux）：D-Bus 焦点监听。
//!
//! 两条信号源，任一条可用即可：
//!
//! 1. **AT-SPI2**（主路径）：向 `org.a11y.atspi.Registry` 注册
//!    `object:state-changed:focused`，收到 `StateChanged` 且 `detail1 != 0` 即视为获焦。
//!    再用 `org.a11y.atspi.Accessible.GetRoleName` 过滤“文本输入控件”角色，
//!    避免把按钮/菜单的焦点变化误判成输入框获焦。
//! 2. **Fcitx5**（辅路径）：监听 `org.fcitx.Fcitx5.Controller1` 的输入上下文
//!    `InputContextCreated` / `InputContextClosed` 信号，作为无 AT-SPI 环境下的替代。
//!
//! 骨架说明：真实部署里，本进程若是输入法引擎本身（即以 fcitx5 addon 形式加载），
//! 应改为在 addon 内直接读取 `InputContext.focus` 状态；本模块的监听方式适用于
//! “独立 OSK + 观察桌面状态”的部署，两者共用同一个 [`super::FocusEvent`] 通道。

use std::thread;

use anyhow::{bail, Context, Result};
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type as MessageType;
use zbus::MatchRule;

use super::sim::{FocusEvent, Sender};

const ATSPI_REGISTRY_DEST: &str = "org.a11y.atspi.Registry";
const ATSPI_REGISTRY_PATH: &str = "/org/a11y/atspi/registry";
const ATSPI_REGISTRY_IFACE: &str = "org.a11y.atspi.Registry";
const ATSPI_EVENT_IFACE: &str = "org.a11y.atspi.Event.Object";

/// 启动可用的 D-Bus 焦点信号源。
pub fn spawn(tx: Sender, atspi: bool, fcitx5: bool) -> Result<()> {
    if !atspi && !fcitx5 {
        bail!("focus.x11_atspi 与 focus.x11_fcitx5 均为 false");
    }
    let conn = Connection::session().context("连接 session bus 失败")?;
    let mut started = 0usize;

    if fcitx5 {
        match spawn_fcitx5(tx.clone(), &conn) {
            Ok(()) => started += 1,
            Err(err) => eprintln!("[focus] Fcitx5 信号监听不可用：{err:#}"),
        }
    }
    if atspi {
        match spawn_atspi(tx.clone(), &conn) {
            Ok(()) => started += 1,
            Err(err) => eprintln!("[focus] AT-SPI2 信号监听不可用：{err:#}"),
        }
    }
    if started == 0 {
        bail!("D-Bus 上未找到 AT-SPI2 / Fcitx5 焦点信号");
    }
    Ok(())
}

fn spawn_fcitx5(tx: Sender, conn: &Connection) -> Result<()> {
    let mut builder = MatchRule::builder().msg_type(MessageType::Signal);
    builder = builder.interface("org.fcitx.Fcitx5.Controller1")?;
    let rule = builder.build();
    let iter = MessageIterator::for_match_rule(rule, conn, Some(64))?;

    thread::Builder::new()
        .name("juyan-focus-fcitx5".into())
        .spawn(move || {
            for item in iter {
                let msg = match item {
                    Ok(m) => m,
                    Err(err) => {
                        eprintln!("[focus] Fcitx5 信号读取失败：{err}");
                        continue;
                    }
                };
                let member = match msg.header().member() {
                    Some(m) => m.as_str().to_string(),
                    None => continue,
                };
                let ev = match member.as_str() {
                    "InputContextCreated" | "Activate" | "InputContextActivated" => {
                        Some(FocusEvent::Show)
                    }
                    "InputContextClosed" | "InputContextDeactivated" => Some(FocusEvent::Hide),
                    _ => None,
                };
                if let Some(ev) = ev {
                    if tx.send(ev).is_err() {
                        break;
                    }
                }
            }
        })
        .context("启动 fcitx5 监视线程失败")?;
    Ok(())
}

fn spawn_atspi(tx: Sender, conn: &Connection) -> Result<()> {
    // 1) 注册事件：object:state-changed:focused
    let registered = conn
        .call_method(
            Some(ATSPI_REGISTRY_DEST),
            ATSPI_REGISTRY_PATH,
            Some(ATSPI_REGISTRY_IFACE),
            "RegisterEvent",
            &("object:state-changed:focused",),
        )
        .is_ok();
    if !registered {
        bail!("AT-SPI2 注册 RegisterEvent 失败（辅助功能总线未开启）");
    }

    // 2) 监听事件信号
    let mut builder = MatchRule::builder().msg_type(MessageType::Signal);
    builder = builder.interface(ATSPI_EVENT_IFACE)?;
    let rule = builder.build();
    let iter = MessageIterator::for_match_rule(rule, conn, Some(256))?;
    let role_conn = conn.clone();

    thread::Builder::new()
        .name("juyan-focus-atspi".into())
        .spawn(move || {
            for item in iter {
                let msg = match item {
                    Ok(m) => m,
                    Err(err) => {
                        eprintln!("[focus] AT-SPI2 信号读取失败：{err}");
                        continue;
                    }
                };
                let member = match msg.header().member() {
                    Some(m) => m.as_str().to_string(),
                    None => continue,
                };
                if member != "StateChanged" {
                    continue;
                }
                // 事件签名形如 (s state, i detail1, i detail2, ...)，用 unchecked 忽略尾随字段
                let parsed = msg
                    .body()
                    .deserialize_unchecked::<(String, i32)>()
                    .map_err(|e| e.to_string());
                let (state, detail1) = match parsed {
                    Ok(v) => v,
                    Err(err) => {
                        eprintln!("[focus] AT-SPI2 事件体解析失败：{err}");
                        continue;
                    }
                };
                if state != "focused" {
                    continue;
                }
                if is_text_role(&role_conn, &msg) == Some(false) {
                    continue;
                }
                let ev = if detail1 != 0 {
                    FocusEvent::Show
                } else {
                    FocusEvent::Hide
                };
                if tx.send(ev).is_err() {
                    break;
                }
            }
        })
        .context("启动 AT-SPI2 监视线程失败")?;
    Ok(())
}

/// 角色过滤：`None` = 查不到（保守放行）。
fn is_text_role(conn: &Connection, msg: &zbus::Message) -> Option<bool> {
    let sender = msg.header().sender()?.as_str().to_string();
    let path = msg.header().path()?.as_str().to_string();
    let reply = conn
        .call_method(
            Some(sender.as_str()),
            path.as_str(),
            Some("org.a11y.atspi.Accessible"),
            "GetRoleName",
            &(),
        )
        .ok()?;
    let name: String = reply.body().deserialize().ok()?;
    let lower = name.to_ascii_lowercase();
    Some(lower.contains("text") || lower.contains("entry") || lower.contains("paragraph"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_role_names_are_recognized() {
        // 仅验证判定逻辑（真实 GetRoleName 需要运行中的 AT-SPI2）
        for name in ["text", "entry", "password text", "paragraph"] {
            let lower = name.to_ascii_lowercase();
            assert!(
                lower.contains("text") || lower.contains("entry") || lower.contains("paragraph")
            );
        }
        let lower = "push button".to_string();
        assert!(
            !(lower.contains("text") || lower.contains("entry") || lower.contains("paragraph"))
        );
    }

    #[test]
    fn spawn_without_sources_is_an_error() {
        let (tx, _rx) = super::super::sim::ChannelWatcher::pair("x11");
        let err = spawn(tx, false, false).unwrap_err();
        assert!(err.to_string().contains("均为 false"));
    }
}
