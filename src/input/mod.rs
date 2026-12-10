//! 手柄 / 键盘输入层与平台抽象。
//!
//! * [`abxy`] —— ABXY **物理方位**抽象与 Xbox ↔ Switch 布局互换（与右侧实体键一一对应）；
//! * [`keyboard`] —— PC 键盘模拟（方向键/WASD 选花瓣，`IJKL` 模拟十字 ABXY）；
//! * [`gamepad`] —— Linux `evdev` 手柄后端 + `gamecontrollerdb.txt` 映射；
//! * [`evdev_grab`] —— `EVIOCGRAB` 独占的 RAII 守卫（`Drop` 时立即释放）。
//!
//! 所有后端只产出 [`RawInput`]，由 `main` 翻译成 [`crate::state::UiEvent`]，
//! 保持“输入源 ↔ 状态机 ↔ 渲染”三层解耦。

pub mod abxy;
#[cfg(target_os = "linux")]
pub mod evdev_grab;
pub mod gamepad;
pub mod keyboard;

pub use abxy::{AbxyLayout, AbxySource, Slot};

use crate::config::Action;
use crate::pinyin_table::Lobe;

/// 后端 → 主循环的统一输入帧。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RawInput {
    /// 摇杆稳定后的花瓣（已过死区 + 角度滞回）。
    Lobe(Lobe),
    /// 某个 ABXY 物理方位被按下。
    Cell(Slot),
    /// 语义动作（键位表映射后）。
    Action(Action),
    /// 摇杆原始值（由状态机的 [`crate::state::StickFilter`] 统一处理）。
    Stick { x: f32, y: f32 },
    /// 请求退出。
    Quit,
}
