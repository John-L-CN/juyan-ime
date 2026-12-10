//! 后端 1（Wayland 优先）：`zwp_input_method_v2` 适配层。
//!
//! 协议 XML 已 vendored 到 `protocols/input-method-unstable-v2.xml`（wlroots 上游，MIT），
//! 编译期由 `wayland-scanner` 生成客户端绑定——**不依赖合成器实现细节**，也不用旧的
//! `input-method-unstable-v1`。
//!
//! 事件映射（合成器 → 输入法）：
//!
//! | 协议事件 | 本项目语义 |
//! |---|---|
//! | `activate` | 文本控件获焦 → [`FocusEvent::Show`] |
//! | `deactivate` | 失焦 → [`FocusEvent::Hide`] |
//! | `done` | 上下文就绪（此后可 `commit_string`） |
//! | `unavailable` | 合成器拒绝（如已被 fcitx5 占用）→ 报错降级 |
//!
//! 提交上屏走 `zwp_input_method_v2::commit_string`，无需额外绑定 `zwp_virtual_keyboard_v1`。
//! `surrounding_text` / `content_type` 预留给候选栏跟随输入框位置。
//!
//! 弹出层：winit 不暴露 `zwlr_layer_shell_v1`，生产环境应改用 `smithay-client-toolkit`
//! 建 Overlay 层 + `KeyboardInteractivity::None`；焦点/上屏语义与此处完全一致。

use anyhow::{anyhow, Context, Result};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, QueueHandle};

use super::sim::{FocusEvent, Sender};

/// 编译期生成的协议绑定（`zwp_input_method_manager_v2` / `zwp_input_method_v2` / ...）。
///
/// 结构与 `wayland-protocols` 的 `wayland_protocol!` 完全一致：
/// `__interfaces` 生成接口常量，`generate_client_code!` 生成 Proxy/Dispatch 主体。
mod protocol {
    #![allow(dead_code, non_camel_case_types, unused_unsafe, unused_variables)]
    #![allow(non_upper_case_globals, non_snake_case, unused_imports, missing_docs)]
    #![allow(clippy::all)]

    pub mod client {
        //! 客户端侧绑定
        use wayland_client;
        use wayland_client::protocol::*;

        pub mod __interfaces {
            // 接口常量用到的 Interface/Message 类型来自 wayland-backend
            use wayland_backend;
            use wayland_client::protocol::__interfaces::*;
            wayland_scanner::generate_interfaces!("protocols/input-method-unstable-v2.xml");
        }
        use self::__interfaces::*;

        wayland_scanner::generate_client_code!("protocols/input-method-unstable-v2.xml");
    }
}

use protocol::client::zwp_input_method_manager_v2::ZwpInputMethodManagerV2;
use protocol::client::zwp_input_method_v2::{Event as ImEvent, ZwpInputMethodV2};

/// 适配层状态：只保留向通道推送事件所需的最小信息。
pub struct InputMethodState {
    tx: Sender,
}

impl InputMethodState {
    fn push(&self, ev: FocusEvent) {
        let _ = self.tx.send(ev);
    }
}

/// 启动 Wayland 输入法上下文（在独立线程里跑事件循环）。
pub fn spawn(tx: Sender) -> Result<()> {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return Err(anyhow!("WAYLAND_DISPLAY 未设置"));
    }
    let conn = Connection::connect_to_env().context("连接 Wayland 合成器失败")?;
    let (globals, mut queue) =
        registry_queue_init::<InputMethodState>(&conn).context("读取 wl_registry 全局对象失败")?;
    let qh: QueueHandle<InputMethodState> = queue.handle();

    let manager: ZwpInputMethodManagerV2 = globals
        .bind(&qh, 1..=1, ())
        .map_err(|err| anyhow!("合成器未提供 zwp_input_method_manager_v2：{err}"))?;
    let seat: wl_seat::WlSeat = globals
        .bind(&qh, 1..=9, ())
        .map_err(|err| anyhow!("未找到 wl_seat：{err}"))?;

    let _im: ZwpInputMethodV2 = manager.get_input_method(&seat, &qh, ());

    let mut state = InputMethodState { tx };

    std::thread::Builder::new()
        .name("juyan-focus-wayland".into())
        .spawn(move || {
            // 阻塞派发：activate/deactivate 的抖动由上层 120ms 防抖吸收
            while queue.blocking_dispatch(&mut state).is_ok() {}
        })
        .context("启动 Wayland 焦点线程失败")?;

    Ok(())
}

/// 后端名称（调试面板 / 日志）。
pub fn backend_name() -> &'static str {
    "wayland(input-method-v2)"
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for InputMethodState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for InputMethodState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_seat::WlSeat,
        _event: wl_seat::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpInputMethodManagerV2, ()> for InputMethodState {
    fn event(
        _state: &mut Self,
        _proxy: &ZwpInputMethodManagerV2,
        _event: <ZwpInputMethodManagerV2 as wayland_client::Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpInputMethodV2, ()> for InputMethodState {
    fn event(
        state: &mut Self,
        proxy: &ZwpInputMethodV2,
        event: ImEvent,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            ImEvent::Activate => state.push(FocusEvent::Show),
            ImEvent::Deactivate => state.push(FocusEvent::Hide),
            ImEvent::Done => {
                // 参数交换完成：此后 commit_string 才被合成器接受
                proxy.commit_string(String::new());
            }
            ImEvent::Unavailable => {
                eprintln!("[focus] 合成器报告输入法不可用（可能已被其它 IME 占用）");
                state.push(FocusEvent::Hide);
            }
            // 以下事件预留给后续 UI 增强
            ImEvent::SurroundingText { .. }
            | ImEvent::TextChangeCause { .. }
            | ImEvent::ContentType { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_name_is_stable() {
        assert_eq!(backend_name(), "wayland(input-method-v2)");
    }
}
