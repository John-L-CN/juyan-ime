//! ABXY **物理方位**抽象与布局互换。
//!
//! # 为什么必须“物理对应”
//!
//! 掌机的 ABXY 是一颗菱形十字的四颗实体键。不同厂商只是**印字不同**：
//!
//! ```text
//!          Xbox              Switch
//!           Y                   X
//!        X     B            Y       A
//!           A                   B
//! ```
//!
//! 所以“上/左/右/下”是**物理事实**，`A/B/X/Y` 只是**标签**。本模块把两者彻底分开：
//!
//! * [`Slot`] —— 物理方位，逻辑层只认它，永不随布局变化；
//! * [`AbxyLayout`] —— 标签字形，UI 层可切换（Xbox / Switch / PlayStation / 纯方位圆点）；
//! * [`AbxySource`] —— 驱动上报语义：`Position`（内核 `BTN_SOUTH/EAST/NORTH/WEST`，天然是方位）
//!   或 `Letter`（驱动按字母上报，需要经布局反查）。
//!
//! 于是“Xbox 布局 ↔ Switch 布局互换”只是 `layout = layout.swapped()`：
//! 屏幕上每格的字母会跟着**实体键外壳上的印字**走，按下任意一颗键命中的永远是它**所在方位**的格子。

use serde::{Deserialize, Serialize};

/// ABXY 菱形十字的四个**物理方位**，数组顺序固定为阅读顺序 `[上, 左, 右, 下]`。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Slot {
    /// 上（North）
    Top,
    /// 左（West）
    Left,
    /// 右（East）
    Right,
    /// 下（South）
    Bottom,
}

impl Slot {
    /// 固定阅读顺序 `[上, 左, 右, 下]`，与键位表数组下标一一对应。
    pub const ALL: [Slot; 4] = [Slot::Top, Slot::Left, Slot::Right, Slot::Bottom];

    pub fn index(self) -> usize {
        match self {
            Slot::Top => 0,
            Slot::Left => 1,
            Slot::Right => 2,
            Slot::Bottom => 3,
        }
    }

    pub fn from_index(i: usize) -> Option<Slot> {
        Slot::ALL.get(i).copied()
    }

    /// 中文方位名（用于调试面板 / 日志）。
    pub fn cn(self) -> &'static str {
        match self {
            Slot::Top => "上",
            Slot::Left => "左",
            Slot::Right => "右",
            Slot::Bottom => "下",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Slot::Top => "N",
            Slot::Left => "W",
            Slot::Right => "E",
            Slot::Bottom => "S",
        }
    }

    /// 布局互换时同步旋转（上↔下、左↔右）。
    pub fn flipped(self) -> Slot {
        match self {
            Slot::Top => Slot::Bottom,
            Slot::Left => Slot::Right,
            Slot::Right => Slot::Left,
            Slot::Bottom => Slot::Top,
        }
    }
}

/// 手柄**标签布局**（只影响字形与“字母→方位”反查，不影响逻辑）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AbxyLayout {
    /// Xbox：下=`A`、右=`B`、左=`X`、上=`Y`
    #[default]
    #[serde(rename = "xbox")]
    Xbox,
    /// Nintendo Switch：右=`A`、下=`B`、上=`X`、左=`Y`
    #[serde(rename = "switch", alias = "nintendo")]
    Switch,
    /// PlayStation：`× ○ □ △`
    #[serde(rename = "playstation", alias = "ps", alias = "dualsense")]
    PlayStation,
    /// 纯方位圆点：`▲ ◀ ▶ ▼`
    #[serde(rename = "dots", alias = "dpad", alias = "arrows")]
    Dots,
}

impl AbxyLayout {
    pub const ALL: [AbxyLayout; 4] = [
        AbxyLayout::Xbox,
        AbxyLayout::Switch,
        AbxyLayout::PlayStation,
        AbxyLayout::Dots,
    ];

    /// 该布局下，某个**物理方位**应显示的标签字形。
    pub fn glyph(self, slot: Slot) -> &'static str {
        use AbxyLayout::*;
        match (self, slot) {
            (Xbox, Slot::Top) => "Y",
            (Xbox, Slot::Left) => "X",
            (Xbox, Slot::Right) => "B",
            (Xbox, Slot::Bottom) => "A",

            (Switch, Slot::Top) => "X",
            (Switch, Slot::Left) => "Y",
            (Switch, Slot::Right) => "A",
            (Switch, Slot::Bottom) => "B",

            (PlayStation, Slot::Top) => "△",
            (PlayStation, Slot::Left) => "□",
            (PlayStation, Slot::Right) => "○",
            (PlayStation, Slot::Bottom) => "×",

            (Dots, Slot::Top) => "▲",
            (Dots, Slot::Left) => "◀",
            (Dots, Slot::Right) => "▶",
            (Dots, Slot::Bottom) => "▼",
        }
    }

    /// 一键互换：Xbox ↔ Switch（PlayStation / Dots 保持自身，但同样可被换回 Xbox）。
    pub fn swapped(self) -> AbxyLayout {
        match self {
            AbxyLayout::Xbox => AbxyLayout::Switch,
            AbxyLayout::Switch => AbxyLayout::Xbox,
            AbxyLayout::PlayStation => AbxyLayout::Xbox,
            AbxyLayout::Dots => AbxyLayout::Xbox,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            AbxyLayout::Xbox => "Xbox",
            AbxyLayout::Switch => "Switch",
            AbxyLayout::PlayStation => "PlayStation",
            AbxyLayout::Dots => "方位",
        }
    }

    pub fn config_key(self) -> &'static str {
        match self {
            AbxyLayout::Xbox => "xbox",
            AbxyLayout::Switch => "switch",
            AbxyLayout::PlayStation => "playstation",
            AbxyLayout::Dots => "dots",
        }
    }

    /// 布局内 `[上, 左, 右, 下]` 的标签序列（渲染调试与测试用）。
    pub fn glyphs(self) -> [&'static str; 4] {
        [
            self.glyph(Slot::Top),
            self.glyph(Slot::Left),
            self.glyph(Slot::Right),
            self.glyph(Slot::Bottom),
        ]
    }
}

/// 驱动上报语义：决定“按字母上报”的手柄如何落到物理方位。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AbxySource {
    /// 内核 `BTN_SOUTH / BTN_EAST / BTN_NORTH / BTN_WEST` —— 本身就是方位，零映射。
    #[default]
    #[serde(rename = "position")]
    Position,
    /// 驱动按字母上报（部分 Switch 手柄 / 蓝牙栈），需按 [`AbxyLayout`] 反查方位。
    #[serde(rename = "letter")]
    Letter,
}

/// 字母标签 → 物理方位（在给定布局下反查）。只接受 `A/B/X/Y`（大小写无关）。
pub fn slot_for_letter(letter: &str, layout: AbxyLayout) -> Option<Slot> {
    let up = letter.trim().to_ascii_uppercase();
    let l = match up.as_str() {
        "A" => "a",
        "B" => "b",
        "X" => "x",
        "Y" => "y",
        _ => return None,
    };
    Slot::ALL
        .into_iter()
        .find(|&slot| layout.glyph(slot).eq_ignore_ascii_case(l))
}

/// 方位 → 字母标签（在给定布局下正查），`Dots` 布局返回方位圆点。
pub fn letter_for_slot(slot: Slot, layout: AbxyLayout) -> &'static str {
    layout.glyph(slot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xbox_switch_are_physically_mirrored_not_random() {
        // Xbox: A 在下、B 在右；Switch: A 在右、B 在下 —— 这正是“物理对应”的核心差异。
        assert_eq!(AbxyLayout::Xbox.glyph(Slot::Bottom), "A");
        assert_eq!(AbxyLayout::Xbox.glyph(Slot::Right), "B");
        assert_eq!(AbxyLayout::Switch.glyph(Slot::Right), "A");
        assert_eq!(AbxyLayout::Switch.glyph(Slot::Bottom), "B");
        // 上/左同样整体互换
        assert_eq!(AbxyLayout::Xbox.glyph(Slot::Top), "Y");
        assert_eq!(AbxyLayout::Switch.glyph(Slot::Top), "X");
        assert_eq!(AbxyLayout::Xbox.glyph(Slot::Left), "X");
        assert_eq!(AbxyLayout::Switch.glyph(Slot::Left), "Y");
    }

    #[test]
    fn swap_roundtrip() {
        assert_eq!(AbxyLayout::Xbox.swapped(), AbxyLayout::Switch);
        assert_eq!(AbxyLayout::Switch.swapped(), AbxyLayout::Xbox);
        assert_eq!(AbxyLayout::Xbox.swapped().swapped(), AbxyLayout::Xbox);
        assert_eq!(AbxyLayout::PlayStation.swapped(), AbxyLayout::Xbox);
    }

    #[test]
    fn letter_lookup_matches_each_layout() {
        assert_eq!(slot_for_letter("A", AbxyLayout::Xbox), Some(Slot::Bottom));
        assert_eq!(slot_for_letter("a", AbxyLayout::Xbox), Some(Slot::Bottom));
        assert_eq!(slot_for_letter("A", AbxyLayout::Switch), Some(Slot::Right));
        assert_eq!(slot_for_letter("B", AbxyLayout::Switch), Some(Slot::Bottom));
        assert_eq!(slot_for_letter("Y", AbxyLayout::Xbox), Some(Slot::Top));
        assert_eq!(slot_for_letter("X", AbxyLayout::Switch), Some(Slot::Top));
        assert_eq!(slot_for_letter("Z", AbxyLayout::Xbox), None);
    }

    #[test]
    fn dots_layout_has_no_letters_so_letter_source_is_impossible() {
        assert_eq!(slot_for_letter("A", AbxyLayout::Dots), None);
    }

    #[test]
    fn slot_index_roundtrip_and_order() {
        assert_eq!(
            Slot::ALL,
            [Slot::Top, Slot::Left, Slot::Right, Slot::Bottom]
        );
        for (i, s) in Slot::ALL.iter().enumerate() {
            assert_eq!(s.index(), i);
            assert_eq!(Slot::from_index(i), Some(*s));
        }
        assert_eq!(Slot::from_index(4), None);
        assert_eq!(Slot::Top.flipped(), Slot::Bottom);
    }
}
