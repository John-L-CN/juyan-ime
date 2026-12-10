//! 固定键位表 + 现代汉语合法音节拼合校验。
//!
//! 三张表（声母 / 韵母 / 英文）与一张数字标点表，**分区与顺序严禁随意打乱**：
//! 每个花瓣内 4 格严格按物理十字方位 `[上(North), 左(West), 右(East), 下(South)]` 排布，
//! 数组下标即 [`crate::input::abxy::Slot::index`]，逻辑层按物理方位触发。
//!
//! 声母盘沿用小学拼音顺序顺时针展开 `b p m f / d t n l / g k h / j q x / zh ch sh r /
//! z c s / (空) y w (空) / 零声母瓣`。

use crate::input::abxy::Slot;

/// 零声母显示符号（NW 瓣任意键均直接进入韵母态）。
pub const ZERO_INITIAL: &str = "Ø";

/// 轮盘 8 个方向（顺时针，N 为正上方）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lobe {
    N,
    NE,
    E,
    SE,
    S,
    SW,
    W,
    NW,
}

impl Lobe {
    /// 顺时针顺序 `N, NE, E, SE, S, SW, W, NW`。
    pub const ALL: [Lobe; 8] = [
        Lobe::N,
        Lobe::NE,
        Lobe::E,
        Lobe::SE,
        Lobe::S,
        Lobe::SW,
        Lobe::W,
        Lobe::NW,
    ];

    pub fn index(self) -> usize {
        match self {
            Lobe::N => 0,
            Lobe::NE => 1,
            Lobe::E => 2,
            Lobe::SE => 3,
            Lobe::S => 4,
            Lobe::SW => 5,
            Lobe::W => 6,
            Lobe::NW => 7,
        }
    }

    pub fn from_index(i: usize) -> Lobe {
        Lobe::ALL[i % 8]
    }

    pub fn short(self) -> &'static str {
        match self {
            Lobe::N => "N",
            Lobe::NE => "NE",
            Lobe::E => "E",
            Lobe::SE => "SE",
            Lobe::S => "S",
            Lobe::SW => "SW",
            Lobe::W => "W",
            Lobe::NW => "NW",
        }
    }

    /// 花瓣中心角（度）：`N = 0°`，顺时针增加。
    pub fn angle_deg(self) -> f32 {
        self.index() as f32 * 45.0
    }

    /// 角度（`N=0°` 顺时针，可为任意实数）→ 最近花瓣。
    pub fn from_angle_deg(deg: f32) -> Lobe {
        let normalized = deg.rem_euclid(360.0);
        let idx = ((normalized + 22.5) / 45.0).floor() as usize % 8;
        Lobe::from_index(idx)
    }

    /// 是否为零声母直通瓣。
    pub fn is_zero_initial(self) -> bool {
        matches!(self, Lobe::NW)
    }
}

/// 声母盘：`[上, 左, 右, 下]`；`None` 表示该格为空档。
pub const INITIAL_TABLE: [[Option<&'static str>; 4]; 8] = [
    // N : b p m f
    [Some("b"), Some("p"), Some("m"), Some("f")],
    // NE: d t n l
    [Some("d"), Some("t"), Some("n"), Some("l")],
    // E : g k h (空)
    [Some("g"), Some("k"), Some("h"), None],
    // SE: j q x (空)
    [Some("j"), Some("q"), Some("x"), None],
    // S : zh ch sh r
    [Some("zh"), Some("ch"), Some("sh"), Some("r")],
    // SW: z c s (空)
    [Some("z"), Some("c"), Some("s"), None],
    // W : (空) y w (空)
    [None, Some("y"), Some("w"), None],
    // NW: 零声母直通瓣
    [None, None, None, None],
];

/// 韵母枚举（32 个格位）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Final {
    A,
    O,
    E,
    Er,
    I,
    U,
    V,
    Ve,
    Ai,
    Ei,
    Ao,
    Ou,
    An,
    En,
    Ang,
    Eng,
    Ia,
    Ie,
    Iao,
    Iu,
    Ian,
    In,
    Iang,
    Ing,
    Ua,
    Uo,
    Uai,
    Ui,
    Uan,
    Un,
    Uang,
    /// NW 下键：`ong` / `iong` 同格动态显示。
    OngIong,
}

impl Final {
    /// ASCII 书写形式（`ü` 用 `v`，IME 通用约定）。
    pub fn ascii(self) -> &'static str {
        use Final::*;
        match self {
            A => "a",
            O => "o",
            E => "e",
            Er => "er",
            I => "i",
            U => "u",
            V => "v",
            Ve => "ve",
            Ai => "ai",
            Ei => "ei",
            Ao => "ao",
            Ou => "ou",
            An => "an",
            En => "en",
            Ang => "ang",
            Eng => "eng",
            Ia => "ia",
            Ie => "ie",
            Iao => "iao",
            Iu => "iu",
            Ian => "ian",
            In => "in",
            Iang => "iang",
            Ing => "ing",
            Ua => "ua",
            Uo => "uo",
            Uai => "uai",
            Ui => "ui",
            Uan => "uan",
            Un => "un",
            Uang => "uang",
            OngIong => "ong",
        }
    }

    /// 是否是 `ü` 家族（受 `j/q/x/y` 的省写规则影响）。
    pub fn is_umlaut(self) -> bool {
        matches!(self, Final::V | Final::Ve)
    }
}

/// 韵母盘：`[上, 左, 右, 下]`，分区顺时针、鼻韵母十字同位镜像。
pub const FINAL_TABLE: [[Final; 4]; 8] = [
    // N : a o e er
    [Final::A, Final::O, Final::E, Final::Er],
    // NE: i u ü üe
    [Final::I, Final::U, Final::V, Final::Ve],
    // E : ai ei ao ou
    [Final::Ai, Final::Ei, Final::Ao, Final::Ou],
    // SE: an en ang eng
    [Final::An, Final::En, Final::Ang, Final::Eng],
    // S : ia ie iao iu
    [Final::Ia, Final::Ie, Final::Iao, Final::Iu],
    // SW: ian in iang ing
    [Final::Ian, Final::In, Final::Iang, Final::Ing],
    // W : ua uo uai ui
    [Final::Ua, Final::Uo, Final::Uai, Final::Ui],
    // NW: uan un uang ong/iong
    [Final::Uan, Final::Un, Final::Uang, Final::OngIong],
];

/// 英文盘：顺时针字母序 `[上, 左, 右, 下]`。
pub const ENGLISH_TABLE: [[&str; 4]; 8] = [
    ["a", "b", "c", "d"],
    ["e", "f", "g", "h"],
    ["i", "j", "k", "l"],
    ["m", "n", "o", "p"],
    ["q", "r", "s", "t"],
    ["u", "v", "w", "x"],
    ["y", "z", ".", "/"],
    ["@", "-", "_", ":"],
];

/// 数字/标点盘（全角）：N/NE/E 为数字与小数点，其余 5 瓣放高频标点。
pub const SYMBOL_TABLE_FULL: [[&str; 4]; 8] = [
    ["1", "2", "3", "4"],
    ["5", "6", "7", "8"],
    ["9", "0", "．", "－"],
    ["，", "。", "？", "！"],
    ["：", "；", "、", "…"],
    ["（", "）", "“", "”"],
    ["《", "》", "【", "】"],
    ["＋", "＝", "％", "＊"],
];

/// 数字/标点盘（半角）：英文态自动启用。
pub const SYMBOL_TABLE_HALF: [[&str; 4]; 8] = [
    ["1", "2", "3", "4"],
    ["5", "6", "7", "8"],
    ["9", "0", ".", "-"],
    [",", ".", "?", "!"],
    [":", ";", "`", "~"],
    ["(", ")", "'", "\""],
    ["<", ">", "[", "]"],
    ["+", "=", "%", "*"],
];

/// 中文输入时，除“第三方输入法候选词”外需要直接上屏的标点映射：默认半角 `,` → 全角 `，`。
pub const PUNCT_FULLWIDTH_MAP: [(char, char); 8] = [
    (',', '，'),
    ('.', '。'),
    ('?', '？'),
    ('!', '！'),
    (':', '：'),
    (';', '；'),
    ('(', '（'),
    (')', '）'),
];

/// 取声母：`None` 表示空档（除 NW 瓣外需拦截），零声母请用 [`Lobe::is_zero_initial`]。
pub fn initial_at(lobe: Lobe, slot: Slot) -> Option<&'static str> {
    INITIAL_TABLE[lobe.index()][slot.index()]
}

/// 取韵母。
pub fn final_at(lobe: Lobe, slot: Slot) -> Final {
    FINAL_TABLE[lobe.index()][slot.index()]
}

/// 取英文字符。
pub fn english_at(lobe: Lobe, slot: Slot) -> &'static str {
    ENGLISH_TABLE[lobe.index()][slot.index()]
}

/// 取数字/标点字符（`halfwidth` 为真时用半角盘，英文态自动切换）。
pub fn symbol_at(lobe: Lobe, slot: Slot, halfwidth: bool) -> &'static str {
    let table = if halfwidth {
        &SYMBOL_TABLE_HALF
    } else {
        &SYMBOL_TABLE_FULL
    };
    table[lobe.index()][slot.index()]
}

/// 中文态半角 ASCII 标点 → 全角（英文态原样返回）。
pub fn to_width(ch: char, halfwidth: bool) -> char {
    if halfwidth {
        return ch;
    }
    PUNCT_FULLWIDTH_MAP
        .iter()
        .find(|(ascii, _)| *ascii == ch)
        .map(|(_, full)| *full)
        .unwrap_or(ch)
}

// ───────────────────────── 合法拼合校验 ─────────────────────────

use Final::{
    Ai, An, Ang, Ao, Ei, En, Eng, Ia, Ian, Iang, Iao, Ie, In, Ing, Iu, OngIong, Ou, Ua, Uai, Uan,
    Uang, Ui, Un, Uo, Ve, A, E, I, O, U, V,
};

/// `b` 的合法韵母
const V_B: &[Final] = &[
    A, O, Ai, Ei, Ao, An, En, Ang, Eng, I, Ie, Iao, Ian, In, Ing, U,
];
/// `p`
const V_P: &[Final] = &[
    A, O, Ai, Ei, Ao, Ou, An, En, Ang, Eng, I, Ie, Iao, Ian, In, Ing, U,
];
/// `m`
const V_M: &[Final] = &[
    A, O, E, Ai, Ei, Ao, Ou, An, En, Ang, Eng, I, Ie, Iao, Iu, Ian, In, Ing, U,
];
/// `f`
const V_F: &[Final] = &[A, O, Ei, Ou, An, En, Ang, Eng, U];
/// `d`
const V_D: &[Final] = &[
    A, E, Ai, Ei, Ao, Ou, An, En, Ang, Eng, OngIong, I, Ia, Ie, Iao, Iu, Ian, Ing, U, Uo, Ui, Uan,
    Un,
];
/// `t`
const V_T: &[Final] = &[
    A, E, Ai, Ao, Ou, An, Ang, Eng, OngIong, I, Ie, Iao, Ian, Ing, U, Uo, Ui, Uan, Un,
];
/// `n`
const V_N: &[Final] = &[
    A, E, Ai, Ei, Ao, Ou, An, En, Ang, Eng, OngIong, I, Ie, Iao, Iu, Ian, In, Iang, Ing, U, Uo,
    Uan, V, Ve,
];
/// `l`
const V_L: &[Final] = &[
    A, E, Ai, Ei, Ao, Ou, An, Ang, Eng, OngIong, I, Ia, Ie, Iao, Iu, Ian, In, Iang, Ing, U, Uo,
    Uan, Un, V, Ve,
];
/// `g k h`
const V_GKH: &[Final] = &[
    A, E, Ai, Ei, Ao, Ou, An, En, Ang, Eng, OngIong, U, Ua, Uo, Uai, Ui, Uan, Un, Uang,
];
/// `j q x`（`u` 写作 `ü`、`ue/uan/un` 省写）
const V_JQX: &[Final] = &[
    I, Ia, Ie, Iao, Iu, Ian, In, Iang, Ing, OngIong, U, Ve, Uan, Un,
];
/// `zh ch`
const V_ZH_CH: &[Final] = &[
    A, E, I, Ai, Ei, Ao, Ou, An, En, Ang, Eng, OngIong, U, Ua, Uo, Uai, Ui, Uan, Un, Uang,
];
/// `sh`
const V_SH: &[Final] = &[
    A, E, I, Ai, Ei, Ao, Ou, An, En, Ang, Eng, U, Ua, Uo, Uai, Ui, Uan, Un, Uang,
];
/// `r`
const V_R: &[Final] = &[E, I, Ao, Ou, An, En, Ang, Eng, OngIong, U, Uo, Ui, Uan, Un];
/// `z`
const V_Z: &[Final] = &[
    A, E, I, Ai, Ei, Ao, Ou, An, En, Ang, Eng, OngIong, U, Uo, Ui, Uan, Un,
];
/// `c`
const V_C: &[Final] = &[
    A, E, I, Ai, Ao, Ou, An, En, Ang, Eng, OngIong, U, Uo, Ui, Uan, Un,
];
/// `s`
const V_S: &[Final] = &[
    A, E, I, Ai, Ao, Ou, An, En, Ang, Eng, OngIong, U, Uo, Ui, Uan, Un,
];
/// `y`：`yi/ya/ye/yao/you/yan/yin/yang/ying/yong` + `yu/yue/yuan/yun`
const V_Y: &[Final] = &[
    I, A, E, O, Ao, Ou, An, In, Ang, Ing, OngIong, U, Ve, Uan, Un,
];
/// `w`：`wu/wa/wo/wai/wei/wan/wen/wang/weng`
const V_W: &[Final] = &[A, O, Ai, Ei, An, En, Ang, Eng, U];
/// 零声母：只允许 `a o e er ai ei ao ou an en ang eng`
const V_ZERO: &[Final] = &[A, O, E, Final::Er, Ai, Ei, Ao, Ou, An, En, Ang, Eng];
/// `ong/iong` 里 “ong” 的合法声母集合
const ONG_INITIALS: &[&str] = &[
    "d", "t", "n", "l", "g", "k", "h", "zh", "ch", "r", "z", "c", "s", "y",
];
/// `ong/iong` 里 “iong” 的合法声母集合
const IONG_INITIALS: &[&str] = &["j", "q", "x"];

/// 某个声母（`None` = 零声母）允许的韵母集合。
pub fn allowed_finals(initial: Option<&str>) -> &'static [Final] {
    match initial {
        None => V_ZERO,
        Some("b") => V_B,
        Some("p") => V_P,
        Some("m") => V_M,
        Some("f") => V_F,
        Some("d") => V_D,
        Some("t") => V_T,
        Some("n") => V_N,
        Some("l") => V_L,
        Some("g") | Some("k") | Some("h") => V_GKH,
        Some("j") | Some("q") | Some("x") => V_JQX,
        Some("zh") | Some("ch") => V_ZH_CH,
        Some("sh") => V_SH,
        Some("r") => V_R,
        Some("z") => V_Z,
        Some("c") => V_C,
        Some("s") => V_S,
        Some("y") => V_Y,
        Some("w") => V_W,
        Some(_) => &[],
    }
}

/// 韵母在给定声母下的 UI 状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinalState {
    /// 合法：正常高亮，可选。
    Enabled,
    /// 容错别名（如 `j/q/x/y` 下的 `ü`）：可点，语义等同另一格。
    Alias,
    /// 非法：UI 置灰 + 逻辑层拦截。
    Disabled,
}

/// 韵母显示标签：`ong/iong` 按声母动态显示，`ü` 家族显示带两点。
pub fn final_display(initial: Option<&str>, f: Final) -> &'static str {
    match f {
        Final::OngIong => {
            if matches!(initial, Some("j") | Some("q") | Some("x")) {
                "iong"
            } else {
                "ong"
            }
        }
        Final::V => "ü",
        Final::Ve => "üe",
        other => other.ascii(),
    }
}

/// 校验并给出韵母状态。
pub fn final_state(initial: Option<&str>, f: Final) -> FinalState {
    let allowed = allowed_finals(initial);
    if allowed.contains(&f) {
        return FinalState::Enabled;
    }
    // `j/q/x/y` 下的 `ü` 家族：合法但写法省写为 u，作为容错别名保留（`ju/qu/xu/yu`）。
    if f.is_umlaut()
        && matches!(initial, Some("j") | Some("q") | Some("x") | Some("y"))
        && allowed.contains(&Final::U)
    {
        return FinalState::Alias;
    }
    FinalState::Disabled
}

/// 拼合出的 ASCII 音节（`None` = 非法，逻辑层应拦截）。
pub fn syllable(initial: Option<&str>, f: Final) -> Option<String> {
    match final_state(initial, f) {
        FinalState::Disabled => None,
        _ => Some(format!(
            "{}{}",
            initial.unwrap_or(""),
            final_suffix(initial, f)
        )),
    }
}

/// 韵母在音节中的 ASCII 后缀（处理 `ü` 省写与 `ong/iong`）。
fn final_suffix(initial: Option<&str>, f: Final) -> &'static str {
    use Final::*;
    let jqxy = matches!(initial, Some("j") | Some("q") | Some("x") | Some("y"));
    match f {
        // ü 家族：j/q/x/y 省写为 u / ue / uan / un
        V if jqxy => "u",
        Ve if jqxy => "ue",
        V => "v",
        Ve => "ve",
        OngIong => {
            if matches!(initial, Some("j") | Some("q") | Some("x")) {
                "iong"
            } else {
                "ong"
            }
        }
        other => other.ascii(),
    }
}

/// 所有声母（含零声母 `None`）。顺序稳定，供测试与词库校验使用。
pub const ALL_INITIALS: [Option<&str>; 22] = [
    None,
    Some("b"),
    Some("p"),
    Some("m"),
    Some("f"),
    Some("d"),
    Some("t"),
    Some("n"),
    Some("l"),
    Some("g"),
    Some("k"),
    Some("h"),
    Some("j"),
    Some("q"),
    Some("x"),
    Some("zh"),
    Some("ch"),
    Some("sh"),
    Some("r"),
    Some("z"),
    Some("c"),
    Some("s"),
];

/// 枚举全部合法音节（零声母 + 声母表）。
pub fn all_valid_syllables() -> Vec<String> {
    let mut out = Vec::new();
    for init in ALL_INITIALS
        .iter()
        .copied()
        .chain(std::iter::once(Some("y")).chain(std::iter::once(Some("w"))))
    {
        for f in Final::ALL {
            if let Some(s) = syllable(init, f) {
                if !out.contains(&s) {
                    out.push(s);
                }
            }
        }
    }
    out.sort();
    out
}

impl Final {
    pub const ALL: [Final; 32] = [
        Final::A,
        Final::O,
        Final::E,
        Final::Er,
        Final::I,
        Final::U,
        Final::V,
        Final::Ve,
        Final::Ai,
        Final::Ei,
        Final::Ao,
        Final::Ou,
        Final::An,
        Final::En,
        Final::Ang,
        Final::Eng,
        Final::Ia,
        Final::Ie,
        Final::Iao,
        Final::Iu,
        Final::Ian,
        Final::In,
        Final::Iang,
        Final::Ing,
        Final::Ua,
        Final::Uo,
        Final::Uai,
        Final::Ui,
        Final::Uan,
        Final::Un,
        Final::Uang,
        Final::OngIong,
    ];
}

/// ASCII 音节是否合法（把 `v` 视为 `ü`）。
pub fn is_valid_syllable(input: &str) -> bool {
    let s = input.trim().to_ascii_lowercase();
    if s.is_empty() {
        return false;
    }
    for init in ALL_INITIALS
        .iter()
        .copied()
        .chain(std::iter::once(Some("y")))
        .chain(std::iter::once(Some("w")))
    {
        for f in Final::ALL {
            if let Some(cand) = syllable(init, f) {
                if cand == s {
                    return true;
                }
            }
        }
    }
    false
}

/// `ong/iong` 同名格：返回该声母下应高亮的书写形式（`None` = 该格置灰）。
pub fn ong_display(initial: Option<&str>) -> Option<&'static str> {
    match initial {
        Some(i) if IONG_INITIALS.contains(&i) => Some("iong"),
        Some(i) if ONG_INITIALS.contains(&i) => Some("ong"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(init: Option<&str>, lobe: Lobe, slot: Slot) -> (FinalState, String) {
        let f = final_at(lobe, slot);
        let st = final_state(init, f);
        let syl = syllable(init, f).unwrap_or_default();
        (st, syl)
    }

    #[test]
    fn initial_table_is_exactly_the_fixed_layout() {
        // 顺序：N NE E SE S SW W NW，每瓣 [上, 左, 右, 下]
        let expect: [[Option<&str>; 4]; 8] = [
            [Some("b"), Some("p"), Some("m"), Some("f")],
            [Some("d"), Some("t"), Some("n"), Some("l")],
            [Some("g"), Some("k"), Some("h"), None],
            [Some("j"), Some("q"), Some("x"), None],
            [Some("zh"), Some("ch"), Some("sh"), Some("r")],
            [Some("z"), Some("c"), Some("s"), None],
            [None, Some("y"), Some("w"), None],
            [None, None, None, None],
        ];
        assert_eq!(INITIAL_TABLE, expect);
        assert_eq!(initial_at(Lobe::S, Slot::Right), Some("sh"));
        assert_eq!(initial_at(Lobe::E, Slot::Bottom), None);
    }

    #[test]
    fn final_table_is_exactly_the_fixed_layout() {
        assert_eq!(final_at(Lobe::N, Slot::Top), Final::A);
        assert_eq!(final_at(Lobe::NE, Slot::Right), Final::V);
        assert_eq!(final_at(Lobe::NE, Slot::Bottom), Final::Ve);
        assert_eq!(final_at(Lobe::NW, Slot::Bottom), Final::OngIong);
        assert_eq!(final_at(Lobe::SE, Slot::Left), Final::En);
    }

    #[test]
    fn english_and_symbol_tables_match_spec() {
        assert_eq!(english_at(Lobe::N, Slot::Top), "a");
        assert_eq!(english_at(Lobe::W, Slot::Left), "z");
        assert_eq!(english_at(Lobe::NW, Slot::Bottom), ":");
        assert_eq!(symbol_at(Lobe::E, Slot::Right, false), "．");
        assert_eq!(symbol_at(Lobe::E, Slot::Right, true), ".");
        assert_eq!(symbol_at(Lobe::N, Slot::Bottom, true), "4");
    }

    #[test]
    fn ong_and_iong_follow_the_initial() {
        // j/q/x → iong
        for i in ["j", "q", "x"] {
            assert_eq!(final_display(Some(i), Final::OngIong), "iong");
            assert_eq!(
                syllable(Some(i), Final::OngIong).as_deref(),
                Some(&*format!("{i}iong"))
            );
            assert_eq!(final_state(Some(i), Final::OngIong), FinalState::Enabled);
        }
        // d/t/n/l/g/k/h/zh/ch/r/z/c/s/y → ong
        for i in [
            "d", "t", "n", "l", "g", "k", "h", "zh", "ch", "r", "z", "c", "s", "y",
        ] {
            assert_eq!(final_display(Some(i), Final::OngIong), "ong");
            assert_eq!(final_state(Some(i), Final::OngIong), FinalState::Enabled);
            assert!(syllable(Some(i), Final::OngIong).unwrap().ends_with("ong"));
        }
        // sh / b / 零声母 → 置灰
        for i in [Some("sh"), Some("b"), None] {
            assert_eq!(final_state(i, Final::OngIong), FinalState::Disabled);
            assert_eq!(ong_display(i), None);
            assert_eq!(syllable(i, Final::OngIong), None);
        }
        // p 也不合法（pong 不是标准音节）
        assert_eq!(final_state(Some("p"), Final::OngIong), FinalState::Disabled);
    }

    #[test]
    fn umlaut_rules() {
        // j/q/x/y：u 合法，ü 作为别名（同样拼成 ju/qu/xu/yu）
        for i in ["j", "q", "x", "y"] {
            assert_eq!(final_state(Some(i), Final::U), FinalState::Enabled);
            assert_eq!(
                syllable(Some(i), Final::U).as_deref(),
                Some(&*format!("{i}u"))
            );
            assert_eq!(final_state(Some(i), Final::V), FinalState::Alias);
            assert_eq!(
                syllable(Some(i), Final::V).as_deref(),
                Some(&*format!("{i}u"))
            );
            assert_eq!(final_state(Some(i), Final::Ve), FinalState::Enabled);
            assert_eq!(
                syllable(Some(i), Final::Ve).as_deref(),
                Some(&*format!("{i}ue"))
            );
            // juan / jun 省写
            assert_eq!(
                syllable(Some(i), Final::Uan).as_deref(),
                Some(&*format!("{i}uan"))
            );
            assert_eq!(
                syllable(Some(i), Final::Un).as_deref(),
                Some(&*format!("{i}un"))
            );
        }
        // n/l 严格区分 u 与 ü
        for i in ["n", "l"] {
            assert_eq!(
                syllable(Some(i), Final::U).as_deref(),
                Some(&*format!("{i}u"))
            );
            assert_eq!(
                syllable(Some(i), Final::V).as_deref(),
                Some(&*format!("{i}v"))
            );
            assert_eq!(
                syllable(Some(i), Final::Ve).as_deref(),
                Some(&*format!("{i}ve"))
            );
        }
        assert_eq!(syllable(Some("l"), Final::V).as_deref(), Some("lv"));
        assert_eq!(syllable(Some("l"), Final::Ve).as_deref(), Some("lve"));
        // 其余声母不接受 ü
        assert_eq!(final_state(Some("b"), Final::V), FinalState::Disabled);
        assert_eq!(final_state(Some("zh"), Final::Ve), FinalState::Disabled);
    }

    #[test]
    fn zero_initial_only_allows_the_12_standalone_finals() {
        let enabled: Vec<&str> = Final::ALL
            .iter()
            .filter(|f| final_state(None, **f) == FinalState::Enabled)
            .map(|f| final_display(None, *f))
            .collect();
        assert_eq!(
            enabled,
            vec!["a", "o", "e", "er", "ai", "ei", "ao", "ou", "an", "en", "ang", "eng"]
        );
        for f in [Final::I, Final::U, Final::Ia, Final::OngIong, Final::Uan] {
            assert_eq!(final_state(None, f), FinalState::Disabled);
        }
    }

    #[test]
    fn illegal_combinations_are_rejected() {
        // 经典非法音节
        for (init, lobe, slot) in [
            (Some("b"), Lobe::S, Slot::Top),     // b + ia 非法
            (Some("zh"), Lobe::NE, Slot::Right), // zh + ü 非法
            (Some("sh"), Lobe::N, Slot::Bottom), // sh + er 非法
        ] {
            let (st, _) = state(init, lobe, slot);
            assert_eq!(
                st,
                FinalState::Disabled,
                "init={init:?} lobe={lobe:?} slot={slot:?}"
            );
        }
        assert!(!is_valid_syllable("biong"));
        assert!(!is_valid_syllable("hiong"));
        assert!(!is_valid_syllable("shiong"));
        assert!(!is_valid_syllable("jiangx"));
        // 单独声母不是完整音节（输入途中允许存在，提交前必须补齐韵母）
        assert!(!is_valid_syllable("sh"));
        assert!(is_valid_syllable("shai"));
        assert!(is_valid_syllable("jiong"));
        assert!(is_valid_syllable("dong"));
        assert!(is_valid_syllable("lve"));
        assert!(is_valid_syllable("ju"));
        assert!(is_valid_syllable("yuan"));
        assert!(is_valid_syllable("er"));
    }

    #[test]
    fn gkh_do_not_take_i_family() {
        for i in ["g", "k", "h"] {
            for f in [
                Final::I,
                Final::Ia,
                Final::Ie,
                Final::Iu,
                Final::In,
                Final::Ing,
            ] {
                assert_eq!(final_state(Some(i), f), FinalState::Disabled, "{i}+{f:?}");
            }
            assert_eq!(final_state(Some(i), Final::OngIong), FinalState::Enabled);
        }
    }

    #[test]
    fn lobe_angle_mapping_is_clockwise_from_north() {
        assert_eq!(Lobe::N.angle_deg(), 0.0);
        assert_eq!(Lobe::E.angle_deg(), 90.0);
        assert_eq!(Lobe::S.angle_deg(), 180.0);
        assert_eq!(Lobe::W.angle_deg(), 270.0);
        assert_eq!(Lobe::from_angle_deg(0.0), Lobe::N);
        assert_eq!(Lobe::from_angle_deg(44.0), Lobe::NE);
        assert_eq!(Lobe::from_angle_deg(-90.0), Lobe::W);
        assert_eq!(Lobe::from_angle_deg(359.0), Lobe::N);
        assert_eq!(Lobe::from_angle_deg(135.0), Lobe::SE);
    }

    #[test]
    fn syllable_enumeration_is_sane() {
        let all = all_valid_syllables();
        assert!(all.len() > 350, "合法音节数量 {} 偏少", all.len());
        assert!(all.windows(2).all(|w| w[0] <= w[1]));
    }
}
