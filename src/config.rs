//! `config.toml` 全量配置：窗口 / 字体 / 轮盘比例 / 手柄 / 焦点后端 / 输出 / 词库 / 按键重绑定。

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

pub use crate::input::abxy::{AbxyLayout, AbxySource};

/// 顶层配置。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub window: WindowConfig,
    pub font: FontConfig,
    pub wheel: WheelConfig,
    pub input: InputConfig,
    pub focus: FocusConfig,
    pub output: OutputConfig,
    pub engine: EngineConfig,
    pub keys: KeyMap,
    /// 快捷短语页（LT 在“数字标点盘 / 快捷短语盘”间切换）。
    pub phrases: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            window: WindowConfig::default(),
            font: FontConfig::default(),
            wheel: WheelConfig::default(),
            input: InputConfig::default(),
            focus: FocusConfig::default(),
            output: OutputConfig::default(),
            engine: EngineConfig::default(),
            keys: KeyMap::default(),
            phrases: vec![
                "192.168.".into(),
                "https://".into(),
                "www.".into(),
                "你好".into(),
                "谢谢".into(),
                "再见".into(),
            ],
        }
    }
}

impl Config {
    /// 读取配置文件；不存在时返回默认配置。
    pub fn load_or_default(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Config::default());
        }
        let text = fs::read_to_string(path)
            .with_context(|| format!("读取配置失败: {}", path.display()))?;
        toml::from_str(&text).with_context(|| format!("解析配置失败: {}", path.display()))
    }

    /// 内嵌示例配置（`--print-example-config`）。
    pub fn example_toml() -> &'static str {
        include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/config.example.toml"))
    }

    pub fn validate(&self) -> Result<()> {
        if self.engine.page_size == 0 || self.engine.page_size > 20 {
            anyhow::bail!("engine.page_size 必须在 1..=20");
        }
        if !(0.0..=0.95).contains(&self.wheel.outer_ratio) || self.wheel.outer_ratio <= 0.0 {
            anyhow::bail!("wheel.outer_ratio 必须在 (0, 0.95]");
        }
        if !(0.10..=0.55).contains(&self.wheel.hub_ratio) {
            anyhow::bail!("wheel.hub_ratio（相对轮盘外径）必须在 [0.10, 0.55]");
        }
        if !(0.2..=1.0).contains(&self.wheel.opacity) {
            anyhow::bail!("wheel.opacity 必须在 [0.2, 1.0]");
        }
        if !(0.0..0.9).contains(&self.input.deadzone) {
            anyhow::bail!("input.deadzone 必须在 [0, 0.9)");
        }
        if !(0.0..=15.0).contains(&self.input.angle_hysteresis_deg) {
            anyhow::bail!("input.angle_hysteresis_deg 必须在 [0, 15]");
        }
        Ok(())
    }
}

/// 窗口尺寸策略：小窗只包住轮盘 / 全屏铺满。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum WindowFit {
    /// 只包住「轮盘 + 候选行」，底部停靠（默认，最不挡输入框）
    #[default]
    #[serde(rename = "wheel", alias = "content")]
    Wheel,
    /// 铺满屏幕（需要合成器支持 alpha，否则空区域是黑底）
    #[serde(rename = "screen", alias = "fullscreen")]
    Screen,
}

/// 窗口与分辨率。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct WindowConfig {
    /// `0` = 交给命令行 / 显示器（`fit=wheel` 时表示"目标屏幕尺寸"）。
    pub width: u32,
    pub height: u32,
    /// `0 | 90 | 180 | 270`
    pub rotation: u16,
    pub title: String,
    pub fullscreen: bool,
    /// `wheel`（小窗，默认）/ `screen`（全屏）
    pub fit: WindowFit,
    /// `bottom`（默认）/ `center` / `top`
    pub anchor: String,
    /// 请求合成器透明（缓冲仍是 XRGB，见 README「透明度」说明）
    pub transparent: bool,
    /// 置顶显示
    pub always_on_top: bool,
    /// 窗口边框
    pub decorations: bool,
}

impl Default for WindowConfig {
    fn default() -> Self {
        WindowConfig {
            width: 0,
            height: 0,
            rotation: 0,
            title: "巨眼输入法".into(),
            fullscreen: false,
            fit: WindowFit::Wheel,
            anchor: "bottom".into(),
            transparent: true,
            always_on_top: true,
            decorations: false,
        }
    }
}

/// 字体：优先 `path`，其次按 `family` 在系统字体库查找，最后按候选路径兜底。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct FontConfig {
    pub path: Option<String>,
    pub family: Vec<String>,
    pub fallback_paths: Vec<String>,
}

impl Default for FontConfig {
    fn default() -> Self {
        FontConfig {
            path: None,
            family: vec![
                "Noto Sans CJK SC".into(),
                "Source Han Sans SC".into(),
                "WenQuanYi Zen Hei".into(),
                "Droid Sans Fallback".into(),
                "DejaVu Sans".into(),
            ],
            fallback_paths: vec![
                "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc".into(),
                "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc".into(),
                "/usr/share/fonts/opentype/source-han-sans/SourceHanSansSC-Regular.otf".into(),
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".into(),
            ],
        }
    }
}

/// 轮盘相对尺寸（全部以短边 `U = min(W, H)` 为唯一基准，无硬编码像素）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct WheelConfig {
    /// 轮盘外径 = `outer_ratio * U`（默认 0.60，尽量少占屏幕）。
    pub outer_ratio: f32,
    /// 中心圆直径 = `hub_ratio * 轮盘外径`（默认 0.30）。
    pub hub_ratio: f32,
    /// 花瓣半径比例（1.0 = 自动取不重叠上限 0.2767·outer_r）。
    pub petal_ratio: f32,
    /// 花瓣内单格宽（相对花瓣半径）。
    pub cell_w_ratio: f32,
    /// 花瓣内单格高（相对花瓣半径）。
    pub cell_h_ratio: f32,
    /// 十字偏移（相对花瓣半径）。
    pub cell_offset_ratio: f32,
    /// 是否渲染发光；`H <= 480` 自动关闭。
    pub glow: bool,
    /// 整体不透明度（0.2 ~ 1.0）：越低越不挡背后的输入框。
    pub opacity: f32,
}

impl Default for WheelConfig {
    fn default() -> Self {
        WheelConfig {
            outer_ratio: 0.60,
            hub_ratio: 0.30,
            petal_ratio: 1.0,
            cell_w_ratio: 0.94,
            cell_h_ratio: 0.54,
            cell_offset_ratio: 0.46,
            glow: true,
            opacity: 0.90,
        }
    }
}

/// 手柄 / 摇杆 / ABXY。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct InputConfig {
    pub deadzone: f32,
    pub angle_hysteresis_deg: f32,
    /// ABXY 标签布局（`xbox` / `switch` / `playstation` / `dots`）。
    pub abxy_layout: AbxyLayout,
    /// 驱动上报语义（`position` / `letter`）。
    pub abxy_source: AbxySource,
    /// `gamecontrollerdb.txt` 路径。
    pub gamecontrollerdb: Option<String>,
    /// 直接指定 evdev 设备（如 `/dev/input/event3`），留空则自动挑选。
    pub evdev_path: Option<String>,
    /// 激活时 `EVIOCGRAB` 独占手柄。
    pub grab: bool,
    /// 数字键 1..8 直接选花瓣（键盘模拟）。
    pub digit_lobe_shortcut: bool,
}

impl Default for InputConfig {
    fn default() -> Self {
        InputConfig {
            deadzone: 0.35,
            angle_hysteresis_deg: 4.0,
            abxy_layout: AbxyLayout::Xbox,
            abxy_source: AbxySource::Position,
            gamecontrollerdb: Some("gamecontrollerdb.txt".into()),
            evdev_path: None,
            grab: false,
            digit_lobe_shortcut: true,
        }
    }
}

/// 焦点后端选择。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum FocusBackend {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "wayland")]
    Wayland,
    #[serde(rename = "x11")]
    X11,
    /// 无桌面环境：手柄热键 / stdin / 命令行触发。
    #[serde(rename = "fallback")]
    Fallback,
}

/// `FocusWatcher` 配置。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct FocusConfig {
    pub backend: FocusBackend,
    /// 状态防抖窗口（毫秒）。
    pub debounce_ms: u64,
    pub x11_atspi: bool,
    pub x11_fcitx5: bool,
}

impl Default for FocusConfig {
    fn default() -> Self {
        FocusConfig {
            backend: FocusBackend::Auto,
            debounce_ms: 120,
            x11_atspi: true,
            x11_fcitx5: true,
        }
    }
}

/// 上屏注入方式。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum SinkKind {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "stdout")]
    Stdout,
    #[serde(rename = "wayland")]
    Wayland,
    #[serde(rename = "fcitx5")]
    Fcitx5,
    #[serde(rename = "clipboard")]
    Clipboard,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct OutputConfig {
    pub sink: SinkKind,
    /// 剪贴板命令（按顺序尝试首个可用的）。
    pub clipboard_cmds: Vec<String>,
}

impl Default for OutputConfig {
    fn default() -> Self {
        OutputConfig {
            sink: SinkKind::Auto,
            clipboard_cmds: vec![
                "wl-copy".into(),
                "xclip -selection clipboard".into(),
                "xsel --clipboard --input".into(),
            ],
        }
    }
}

/// 词库 / librime 接入点。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct EngineConfig {
    /// 外部词库（TSV：`音节<TAB>候选1 候选2 ...`）；留空只用内嵌词库。
    pub lexicon: Option<String>,
    pub max_candidates: usize,
    pub page_size: usize,
    /// 预留 librime 接入点（编译期可选，运行期按可用性降级）。
    pub rime: bool,
}

impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig {
            lexicon: None,
            max_candidates: 9,
            page_size: 5,
            rime: false,
        }
    }
}

/// 可映射的“功能键”。物理手柄按键与 PC 键盘都归一到这个集合。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum VirtualKey {
    #[serde(rename = "lb")]
    Lb,
    #[serde(rename = "rb")]
    Rb,
    #[serde(rename = "lt")]
    Lt,
    #[serde(rename = "rt")]
    Rt,
    #[serde(rename = "l3")]
    L3,
    #[serde(rename = "r3")]
    R3,
    #[serde(rename = "select")]
    Select,
    #[serde(rename = "start")]
    Start,
    #[serde(rename = "dpad_left")]
    DpadLeft,
    #[serde(rename = "dpad_right")]
    DpadRight,
    #[serde(rename = "dpad_up")]
    DpadUp,
    #[serde(rename = "dpad_down")]
    DpadDown,
    /// `Select + B` 组合（不可单独触发）。
    #[serde(rename = "select_b")]
    SelectB,
}

impl VirtualKey {
    pub fn all() -> &'static [VirtualKey] {
        &[
            VirtualKey::Lb,
            VirtualKey::Rb,
            VirtualKey::Lt,
            VirtualKey::Rt,
            VirtualKey::L3,
            VirtualKey::R3,
            VirtualKey::Select,
            VirtualKey::Start,
            VirtualKey::DpadLeft,
            VirtualKey::DpadRight,
            VirtualKey::DpadUp,
            VirtualKey::DpadDown,
            VirtualKey::SelectB,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            VirtualKey::Lb => "lb",
            VirtualKey::Rb => "rb",
            VirtualKey::Lt => "lt",
            VirtualKey::Rt => "rt",
            VirtualKey::L3 => "l3",
            VirtualKey::R3 => "r3",
            VirtualKey::Select => "select",
            VirtualKey::Start => "start",
            VirtualKey::DpadLeft => "dpad_left",
            VirtualKey::DpadRight => "dpad_right",
            VirtualKey::DpadUp => "dpad_up",
            VirtualKey::DpadDown => "dpad_down",
            VirtualKey::SelectB => "select_b",
        }
    }
}

/// 语义动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// 中 / 英模式切换。
    ModeToggle,
    /// 数字标点盘 / 快捷短语盘切换。
    DigitPad,
    /// 退格：韵母态优先撤销声母回到声母态。
    Backspace,
    /// 空格 / 确认首选候选词上屏。
    Space,
    /// 中文候选翻页；英文 Shift 大小写切换。
    Page,
    Cancel,
    /// 回车：提交最终文本并隐藏。
    Commit,
    PrevCandidate,
    NextCandidate,
    /// **Xbox ↔ Switch 布局互换**（本次新增：上下左右与右侧 ABXY 物理对应）。
    SwapLayout,
}

impl Action {
    pub fn name(self) -> &'static str {
        match self {
            Action::ModeToggle => "mode_toggle",
            Action::DigitPad => "digit_pad",
            Action::Backspace => "backspace",
            Action::Space => "space",
            Action::Page => "page",
            Action::Cancel => "cancel",
            Action::Commit => "commit",
            Action::PrevCandidate => "prev_candidate",
            Action::NextCandidate => "next_candidate",
            Action::SwapLayout => "swap_layout",
        }
    }

    pub fn parse(s: &str) -> Option<Action> {
        let s = s.trim().to_ascii_lowercase();
        if s.is_empty() || s == "none" {
            return None;
        }
        Some(match s.as_str() {
            "mode_toggle" | "mode" | "ime_toggle" => Action::ModeToggle,
            "digit_pad" | "digit" | "symbol" | "phrase" => Action::DigitPad,
            "backspace" | "back" => Action::Backspace,
            "space" | "confirm_candidate" => Action::Space,
            "page" | "shift" => Action::Page,
            "cancel" | "hide" => Action::Cancel,
            "commit" | "enter" | "submit" => Action::Commit,
            "prev_candidate" | "prev" => Action::PrevCandidate,
            "next_candidate" | "next" => Action::NextCandidate,
            "swap_layout" | "swap_abxy" | "layout_swap" => Action::SwapLayout,
            _ => return None,
        })
    }
}

/// 按键重绑定：全部为 [`Action::name`] 字符串，`""` / `none` 表示禁用。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct KeyMap {
    pub lb: String,
    pub rb: String,
    pub lt: String,
    pub rt: String,
    pub l3: String,
    pub r3: String,
    pub select: String,
    pub start: String,
    pub dpad_left: String,
    pub dpad_right: String,
    pub dpad_up: String,
    pub dpad_down: String,
    pub select_b: String,
}

impl Default for KeyMap {
    fn default() -> Self {
        KeyMap {
            lb: Action::Backspace.name().into(),
            rb: Action::Space.name().into(),
            lt: Action::DigitPad.name().into(),
            rt: Action::Page.name().into(),
            l3: Action::ModeToggle.name().into(),
            r3: Action::SwapLayout.name().into(),
            select: Action::ModeToggle.name().into(),
            start: Action::Commit.name().into(),
            dpad_left: Action::PrevCandidate.name().into(),
            dpad_right: Action::NextCandidate.name().into(),
            dpad_up: String::new(),
            dpad_down: String::new(),
            select_b: Action::Cancel.name().into(),
        }
    }
}

impl KeyMap {
    pub fn raw(&self, key: VirtualKey) -> &str {
        match key {
            VirtualKey::Lb => &self.lb,
            VirtualKey::Rb => &self.rb,
            VirtualKey::Lt => &self.lt,
            VirtualKey::Rt => &self.rt,
            VirtualKey::L3 => &self.l3,
            VirtualKey::R3 => &self.r3,
            VirtualKey::Select => &self.select,
            VirtualKey::Start => &self.start,
            VirtualKey::DpadLeft => &self.dpad_left,
            VirtualKey::DpadRight => &self.dpad_right,
            VirtualKey::DpadUp => &self.dpad_up,
            VirtualKey::DpadDown => &self.dpad_down,
            VirtualKey::SelectB => &self.select_b,
        }
    }

    pub fn action_of(&self, key: VirtualKey) -> Option<Action> {
        Action::parse(self.raw(key))
    }

    /// 全部绑定（用于 `--print-config` 与调试面板）。
    pub fn bindings(&self) -> BTreeMap<&'static str, String> {
        VirtualKey::all()
            .iter()
            .map(|k| (k.name(), self.raw(*k).to_string()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_spec_sheet() {
        let c = Config::default();
        // v0.2：轮盘缩小到 0.60·U、中心圆改为相对轮盘 0.30，默认底部小窗
        assert_eq!(c.wheel.outer_ratio, 0.60);
        assert_eq!(c.wheel.hub_ratio, 0.30);
        assert_eq!(c.wheel.opacity, 0.90);
        assert_eq!(c.window.fit, WindowFit::Wheel);
        assert_eq!(c.window.anchor, "bottom");
        assert!(!c.window.decorations);
        assert!(c.window.transparent);
        assert_eq!(c.input.deadzone, 0.35);
        assert_eq!(c.input.angle_hysteresis_deg, 4.0);
        assert_eq!(c.focus.debounce_ms, 120);
        assert_eq!(c.keys.action_of(VirtualKey::L3), Some(Action::ModeToggle));
        assert_eq!(
            c.keys.action_of(VirtualKey::Select),
            Some(Action::ModeToggle)
        );
        assert_eq!(c.keys.action_of(VirtualKey::Lt), Some(Action::DigitPad));
        assert_eq!(c.keys.action_of(VirtualKey::Lb), Some(Action::Backspace));
        assert_eq!(c.keys.action_of(VirtualKey::Rb), Some(Action::Space));
        assert_eq!(c.keys.action_of(VirtualKey::Rt), Some(Action::Page));
        assert_eq!(c.keys.action_of(VirtualKey::Start), Some(Action::Commit));
        assert_eq!(c.keys.action_of(VirtualKey::SelectB), Some(Action::Cancel));
        assert_eq!(c.keys.action_of(VirtualKey::R3), Some(Action::SwapLayout));
        c.validate().unwrap();
    }

    #[test]
    fn example_config_parses_and_equals_defaults_semantically() {
        let cfg: Config = toml::from_str(Config::example_toml()).expect("example config");
        cfg.validate().unwrap();
        assert_eq!(cfg.wheel.outer_ratio, 0.60);
        assert_eq!(cfg.wheel.opacity, 0.90);
        assert_eq!(cfg.input.abxy_layout, AbxyLayout::Xbox);
        assert!(cfg.phrases.iter().any(|p| p == "192.168."));
    }

    #[test]
    fn rebinding_is_honoured() {
        let mut cfg: Config = toml::from_str(Config::example_toml()).unwrap();
        cfg.keys.l3 = "cancel".into();
        cfg.keys.r3 = "none".into();
        assert_eq!(cfg.keys.action_of(VirtualKey::L3), Some(Action::Cancel));
        assert_eq!(cfg.keys.action_of(VirtualKey::R3), None);
    }

    #[test]
    fn validation_rejects_nonsense() {
        let mut cfg = Config::default();
        cfg.engine.page_size = 0;
        assert!(cfg.validate().is_err());
        let mut cfg = Config::default();
        cfg.input.deadzone = 0.99;
        assert!(cfg.validate().is_err());
        let mut cfg = Config::default();
        cfg.wheel.hub_ratio = 0.0;
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn action_names_roundtrip() {
        for a in [
            Action::ModeToggle,
            Action::DigitPad,
            Action::Backspace,
            Action::Space,
            Action::Page,
            Action::Cancel,
            Action::Commit,
            Action::PrevCandidate,
            Action::NextCandidate,
            Action::SwapLayout,
        ] {
            assert_eq!(Action::parse(a.name()), Some(a));
        }
        assert_eq!(Action::parse(""), None);
        assert_eq!(Action::parse("nonsense"), None);
    }
}
