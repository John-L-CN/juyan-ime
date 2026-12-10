//! PC 键盘模拟：方向键 / `WASD` 选花瓣，`IJKL` 模拟十字 ABXY，功能键模拟肩键。
//!
//! | 键盘 | 手柄 | 说明 |
//! |---|---|---|
//! | 方向键 / `WASD` | 左摇杆 | 单键=四正方向，相邻两键同时按下=对角花瓣（8 向） |
//! | `1`..`8` | — | 直接选花瓣（`N, NE, E, SE, S, SW, W, NW`） |
//! | `I / J / K / L` | `上 / 左 / 下 / 右` 实体键 | 按下当前花瓣内对应物理方位的格子 |
//! | `Tab` | `LT` | 数字标点盘 / 快捷短语盘 |
//! | `Space` | `RB` | 空格 / 首选候选上屏 |
//! | `Backspace` | `LB` | 退格（韵母态优先回退声母态） |
//! | `Enter` | `Start` | 回车提交并隐藏 |
//! | `Esc` | `Select + B` | 取消 / 隐藏 |
//! | `F8` | `R3` | **ABXY 布局互换（Xbox ↔ Switch）** |
//! | `F9 / F10 / F11` | — | 模拟 `FocusEvent::Show / Hide / CommitReady` |

use crate::config::{Action, KeyMap};
use crate::focus::FocusEvent;
use crate::input::abxy::Slot;
use crate::input::RawInput;
use crate::pinyin_table::Lobe;

/// 与平台无关的按键标识（`main` 负责把 `winit` 键翻译成它）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyId {
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    W,
    A,
    S,
    D,
    I,
    J,
    K,
    L,
    Tab,
    Space,
    Backspace,
    Enter,
    Escape,
    F8,
    F9,
    F10,
    F11,
    Digit(u8),
    Other,
}

impl KeyId {
    /// 从小写名字解析（供 `--keys` 调试与单元测试使用）。
    pub fn parse(name: &str) -> KeyId {
        let n = name.trim();
        match n.to_ascii_lowercase().as_str() {
            "up" | "arrowup" | "arrow_up" => KeyId::ArrowUp,
            "down" | "arrowdown" | "arrow_down" => KeyId::ArrowDown,
            "left" | "arrowleft" | "arrow_left" => KeyId::ArrowLeft,
            "right" | "arrowright" | "arrow_right" => KeyId::ArrowRight,
            "w" => KeyId::W,
            "a" => KeyId::A,
            "s" => KeyId::S,
            "d" => KeyId::D,
            "i" => KeyId::I,
            "j" => KeyId::J,
            "k" => KeyId::K,
            "l" => KeyId::L,
            "tab" => KeyId::Tab,
            "space" => KeyId::Space,
            "backspace" => KeyId::Backspace,
            "enter" | "return" => KeyId::Enter,
            "escape" | "esc" => KeyId::Escape,
            "f8" => KeyId::F8,
            "f9" => KeyId::F9,
            "f10" => KeyId::F10,
            "f11" => KeyId::F11,
            other => match other.parse::<u8>() {
                Ok(d) if (1..=8).contains(&d) => KeyId::Digit(d),
                _ => KeyId::Other,
            },
        }
    }
}

/// 方向分量（用于 8 向合成）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    N,
    E,
    S,
    W,
}

impl Dir {
    fn index(self) -> usize {
        match self {
            Dir::N => 0,
            Dir::E => 1,
            Dir::S => 2,
            Dir::W => 3,
        }
    }
}

/// 8 向合成器：单键=正方向，两相邻键同时按下=对角。
#[derive(Clone, Copy, Debug, Default)]
pub struct KeyChord {
    held: [bool; 4],
}

impl KeyChord {
    pub fn new() -> Self {
        KeyChord::default()
    }

    pub fn down(&mut self, dir: Dir) -> Option<Lobe> {
        self.held[dir.index()] = true;
        self.resolve()
    }

    pub fn up(&mut self, dir: Dir) -> Option<Lobe> {
        self.held[dir.index()] = false;
        self.resolve()
    }

    pub fn clear(&mut self) {
        self.held = [false; 4];
    }

    pub fn held(&self) -> [bool; 4] {
        self.held
    }

    fn resolve(&self) -> Option<Lobe> {
        let [n, e, s, w] = self.held;
        let lobe = match (n, e, s, w) {
            (true, true, _, _) => Lobe::NE,
            (true, _, _, true) => Lobe::NW,
            (_, true, true, _) => Lobe::SE,
            (_, _, true, true) => Lobe::SW,
            (true, false, false, false) => Lobe::N,
            (false, true, false, false) => Lobe::E,
            (false, false, true, false) => Lobe::S,
            (false, false, false, true) => Lobe::W,
            _ => return None,
        };
        Some(lobe)
    }
}

/// 按键语义。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KeyRole {
    /// 参与 8 向合成。
    Direction(Dir),
    /// 按下当前花瓣内的物理方位格。
    Cell(Slot),
    /// 映射到键位表里的语义动作。
    Action(Action),
    /// 直接选花瓣 `1..8`。
    Lobe(u8),
    /// 模拟焦点事件。
    Focus(FocusEvent),
}

/// `KeyId` → 语义（键位表优先）。
pub fn role_of(key: KeyId, keys: &KeyMap) -> Option<KeyRole> {
    let action = |a: Action| Some(KeyRole::Action(a));
    match key {
        KeyId::ArrowUp | KeyId::W => Some(KeyRole::Direction(Dir::N)),
        KeyId::ArrowRight | KeyId::D => Some(KeyRole::Direction(Dir::E)),
        KeyId::ArrowDown | KeyId::S => Some(KeyRole::Direction(Dir::S)),
        KeyId::ArrowLeft | KeyId::A => Some(KeyRole::Direction(Dir::W)),
        KeyId::I => Some(KeyRole::Cell(Slot::Top)),
        KeyId::J => Some(KeyRole::Cell(Slot::Left)),
        KeyId::K => Some(KeyRole::Cell(Slot::Bottom)),
        KeyId::L => Some(KeyRole::Cell(Slot::Right)),
        KeyId::Tab => action(keys.action_of(crate::config::VirtualKey::Lt)?),
        KeyId::Space => action(keys.action_of(crate::config::VirtualKey::Rb)?),
        KeyId::Backspace => action(keys.action_of(crate::config::VirtualKey::Lb)?),
        KeyId::Enter => action(keys.action_of(crate::config::VirtualKey::Start)?),
        KeyId::Escape => action(keys.action_of(crate::config::VirtualKey::SelectB)?),
        KeyId::F8 => action(keys.action_of(crate::config::VirtualKey::R3)?),
        KeyId::F9 => Some(KeyRole::Focus(FocusEvent::Show)),
        KeyId::F10 => Some(KeyRole::Focus(FocusEvent::Hide)),
        KeyId::F11 => Some(KeyRole::Focus(FocusEvent::CommitReady)),
        KeyId::Digit(d) => Some(KeyRole::Lobe(d.saturating_sub(1))),
        KeyId::Other => None,
    }
}

/// 键盘按下事件 → 输入帧（可能为空，例如合成器等待第二个方向键）。
pub fn key_down(key: KeyId, chord: &mut KeyChord, keys: &KeyMap) -> Vec<RawInput> {
    match role_of(key, keys) {
        Some(KeyRole::Direction(dir)) => chord.down(dir).map(RawInput::Lobe).into_iter().collect(),
        Some(KeyRole::Cell(slot)) => vec![RawInput::Cell(slot)],
        Some(KeyRole::Action(a)) => vec![RawInput::Action(a)],
        Some(KeyRole::Lobe(idx)) => vec![RawInput::Lobe(Lobe::from_index(idx as usize))],
        Some(KeyRole::Focus(_)) | None => Vec::new(),
    }
}

/// 键盘抬起事件。
pub fn key_up(key: KeyId, chord: &mut KeyChord, keys: &KeyMap) -> Vec<RawInput> {
    if let Some(KeyRole::Direction(dir)) = role_of(key, keys) {
        return chord.up(dir).map(RawInput::Lobe).into_iter().collect();
    }
    Vec::new()
}

/// 焦点模拟（`F9/F10/F11`）。
pub fn focus_flags(key: KeyId) -> Option<FocusEvent> {
    match key {
        KeyId::F9 => Some(FocusEvent::Show),
        KeyId::F10 => Some(FocusEvent::Hide),
        KeyId::F11 => Some(FocusEvent::CommitReady),
        _ => None,
    }
}

/// 动作的中文短标签（底部提示条用）。
pub fn action_cn(action: Action) -> &'static str {
    match action {
        Action::ModeToggle => "中英",
        Action::DigitPad => "标点/短语",
        Action::Backspace => "退格",
        Action::Space => "空格·上屏",
        Action::Page => "翻页",
        Action::Cancel => "取消",
        Action::Commit => "回车",
        Action::PrevCandidate => "上选",
        Action::NextCandidate => "下选",
        Action::SwapLayout => "ABXY 互换",
    }
}

/// 底部提示条内容（键位与动作随配置变化）。
pub fn hints(keys: &KeyMap) -> Vec<(String, String)> {
    let name = |k: crate::config::VirtualKey, default: &str| -> String {
        keys.action_of(k)
            .map(|a| action_cn(a).to_string())
            .unwrap_or_else(|| default.to_string())
    };
    vec![
        ("LB".into(), name(crate::config::VirtualKey::Lb, "禁")),
        ("RB".into(), name(crate::config::VirtualKey::Rb, "禁")),
        ("LT".into(), name(crate::config::VirtualKey::Lt, "禁")),
        ("RT".into(), name(crate::config::VirtualKey::Rt, "禁")),
        ("R3".into(), name(crate::config::VirtualKey::R3, "禁")),
        ("Start".into(), name(crate::config::VirtualKey::Start, "禁")),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chord_makes_diagonals() {
        let mut c = KeyChord::new();
        assert_eq!(c.down(Dir::N), Some(Lobe::N));
        assert_eq!(c.down(Dir::E), Some(Lobe::NE));
        assert_eq!(c.up(Dir::E), Some(Lobe::N));
        assert_eq!(c.up(Dir::N), None);
        assert_eq!(c.down(Dir::S), Some(Lobe::S));
        assert_eq!(c.down(Dir::W), Some(Lobe::SW));
    }

    #[test]
    fn ijkl_map_to_physical_slots() {
        let keys = KeyMap::default();
        assert_eq!(role_of(KeyId::I, &keys), Some(KeyRole::Cell(Slot::Top)));
        assert_eq!(role_of(KeyId::J, &keys), Some(KeyRole::Cell(Slot::Left)));
        assert_eq!(role_of(KeyId::L, &keys), Some(KeyRole::Cell(Slot::Right)));
        assert_eq!(role_of(KeyId::K, &keys), Some(KeyRole::Cell(Slot::Bottom)));
    }

    #[test]
    fn function_keys_follow_keymap() {
        let keys = KeyMap::default();
        assert_eq!(
            key_down(KeyId::Backspace, &mut KeyChord::new(), &keys),
            vec![RawInput::Action(Action::Backspace)]
        );
        assert_eq!(
            key_down(KeyId::Space, &mut KeyChord::new(), &keys),
            vec![RawInput::Action(Action::Space)]
        );
        assert_eq!(
            key_down(KeyId::F8, &mut KeyChord::new(), &keys),
            vec![RawInput::Action(Action::SwapLayout)]
        );
        let custom = KeyMap {
            lb: "cancel".into(),
            ..KeyMap::default()
        };
        assert_eq!(
            key_down(KeyId::Backspace, &mut KeyChord::new(), &custom),
            vec![RawInput::Action(Action::Cancel)]
        );
    }

    #[test]
    fn focus_simulation_keys() {
        assert_eq!(focus_flags(KeyId::F9), Some(FocusEvent::Show));
        assert_eq!(focus_flags(KeyId::F10), Some(FocusEvent::Hide));
        assert_eq!(focus_flags(KeyId::F11), Some(FocusEvent::CommitReady));
        assert_eq!(focus_flags(KeyId::Enter), None);
    }

    #[test]
    fn digits_select_lobes() {
        let keys = KeyMap::default();
        assert_eq!(
            key_down(KeyId::Digit(1), &mut KeyChord::new(), &keys),
            vec![RawInput::Lobe(Lobe::N)]
        );
        assert_eq!(
            key_down(KeyId::Digit(8), &mut KeyChord::new(), &keys),
            vec![RawInput::Lobe(Lobe::NW)]
        );
    }

    #[test]
    fn key_parsing_and_hints() {
        assert_eq!(KeyId::parse("Up"), KeyId::ArrowUp);
        assert_eq!(KeyId::parse("F8"), KeyId::F8);
        assert_eq!(KeyId::parse("7"), KeyId::Digit(7));
        assert_eq!(KeyId::parse("7j"), KeyId::Other);
        let h = hints(&KeyMap::default());
        assert!(h.iter().any(|(k, v)| k == "RB" && v.contains("上屏")));
        assert!(h.iter().any(|(k, v)| k == "R3" && v.contains("互换")));
    }
}
