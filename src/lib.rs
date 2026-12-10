//! 巨眼输入法（`juyan-ime`）—— Linux 开源掌机单花瓣轮盘（Daisywheel）声韵两码中文输入法。
//!
//! 模块分层（核心状态机 / 几何布局 / 渲染 / 焦点后端彻底解耦）：
//!
//! | 模块 | 职责 |
//! |---|---|
//! | [`pinyin_table`] | 声母/韵母/英文/数字标点固定键位表 + 现代汉语合法拼合校验 |
//! | [`config`] | `config.toml` 全量配置（含按键重绑定、ABXY 布局） |
//! | [`input::abxy`] | ABXY **物理方位**抽象、Xbox / Switch 布局互换 |
//! | [`layout`] | 纯数学响应式几何（无硬编码像素） |
//! | [`state`] | 输入状态机、摇杆死区+角度滞回、候选词管理 |
//! | [`engine`] | [`engine::ImeEngine`] 抽象 + 离线词库（预留 librime） |
//! | [`focus`] | [`focus::FocusWatcher`] 三后端（Wayland / X11-DBus / 降级）+ 120ms 防抖 |
//! | [`input`] | 手柄（evdev + gamecontrollerdb）、PC 键盘模拟、`EVIOCGRAB` RAII |
//! | [`output`] | [`output::OutputSink`] 上屏注入（stdout / Wayland / Fcitx5 / 剪贴板） |
//! | [`renderer`] | 苹果风软件光栅渲染 + No-Focus 窗口 + 按需重绘 + 离屏 PNG |
//!
//! 设计红线：**逻辑层永远按物理方位（上/左/右/下）触发**，ABXY 布局只影响标签字形与
//! “字母→方位”的反查，因此 Xbox ↔ Switch 互换不会产生错位。

pub mod config;
pub mod engine;
pub mod focus;
pub mod input;
pub mod layout;
pub mod output;
pub mod pinyin_table;
pub mod renderer;
pub mod state;

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
