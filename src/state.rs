//! 输入状态机：声韵两码流转、摇杆死区 + 角度滞回、候选词管理。
//!
//! 该模块**不依赖任何 GUI / 平台 API**，因此可以在 PC、掌机、单元测试里跑同样的逻辑。

use std::borrow::Cow;

use crate::config::{Action, Config};
use crate::engine::ImeEngine;
use crate::focus::FocusEvent;
use crate::input::abxy::{AbxyLayout, AbxySource, Slot};
use crate::pinyin_table::{
    self, final_display, final_state, initial_at, syllable, Final, FinalState, Lobe, ZERO_INITIAL,
};

/// 主模式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Chinese,
    English,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Chinese => "中",
            Mode::English => "EN",
        }
    }
}

/// 中文声韵两码的两态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// 声母态（含零声母瓣）。
    Initial,
    /// 韵母态（声母已确定，轮盘换成韵母盘）。
    Final,
}

/// 叠加盘：数字标点 / 快捷短语。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overlay {
    None,
    DigitPunct,
    Phrase,
}

impl Overlay {
    pub fn name(self) -> &'static str {
        match self {
            Overlay::None => "",
            Overlay::DigitPunct => "数字标点",
            Overlay::Phrase => "快捷短语",
        }
    }
}

/// 统一输入事件。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UiEvent {
    /// 焦点事件（来自 [`crate::focus::FocusWatcher`]，已过 120ms 防抖）。
    Focus(FocusEvent),
    /// 选中花瓣（方向键 / 摇杆稳定后）。
    SetLobe(Lobe),
    /// 按下当前花瓣内某个 ABXY **物理方位**。
    Cell(Slot),
    /// 摇杆原始值（-1.0 ..= 1.0，y 向上为正）。
    Stick { x: f32, y: f32 },
    /// 语义动作（键位表映射而来）。
    Action(Action),
}

/// 状态机副作用：由外壳（渲染 / 上屏 / 焦点）执行。
#[derive(Clone, Debug, PartialEq)]
pub enum SideEffect {
    Repaint,
    Show,
    Hide,
    /// 文本上屏。
    Commit(String),
    /// ABXY 布局已互换。
    LayoutSwapped(AbxyLayout),
    Notice(String),
}

/// 单格的 UI 显示状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellState {
    /// 正常可选。
    Enabled,
    /// 容错别名（如 j/q/x/y 下的 `ü`）。
    Alias,
    /// 非法组合或空档：置灰 + 逻辑拦截。
    Disabled,
}

/// 单格渲染数据：标签文本 + 状态 + ABXY 标签字形。
///
/// `label` 用 `Cow` 是因为快捷短语盘的内容来自用户配置（运行期 `String`），
/// 其余键位表内容都是 `&'static str`，不额外分配。
#[derive(Clone, Debug, PartialEq)]
pub struct CellView {
    pub label: std::borrow::Cow<'static, str>,
    pub state: CellState,
    pub badge: &'static str,
}

/// 运行期参数（来自 [`Config`]，也可被 `--layout`、热键覆盖）。
#[derive(Clone, Debug, PartialEq)]
pub struct ImeParams {
    pub page_size: usize,
    pub max_candidates: usize,
    pub deadzone: f32,
    pub hysteresis_deg: f32,
    pub layout: AbxyLayout,
    pub source: AbxySource,
    pub digit_lobe_shortcut: bool,
    pub phrases: Vec<String>,
}

impl Default for ImeParams {
    fn default() -> Self {
        ImeParams::from_config(&Config::default())
    }
}

impl ImeParams {
    pub fn from_config(cfg: &Config) -> Self {
        ImeParams {
            page_size: cfg.engine.page_size.max(1),
            max_candidates: cfg.engine.max_candidates.max(1),
            deadzone: cfg.input.deadzone,
            hysteresis_deg: cfg.input.angle_hysteresis_deg,
            layout: cfg.input.abxy_layout,
            source: cfg.input.abxy_source,
            digit_lobe_shortcut: cfg.input.digit_lobe_shortcut,
            phrases: cfg.phrases.clone(),
        }
    }
}

/// 摇杆 → 花瓣：**中心死区 + 扇区边界角度滞回**，专治廉价摇杆漂移闪烁。
#[derive(Clone, Debug)]
pub struct StickFilter {
    deadzone: f32,
    hysteresis_deg: f32,
    current: Option<Lobe>,
}

impl StickFilter {
    pub fn new(deadzone: f32, hysteresis_deg: f32) -> Self {
        StickFilter {
            deadzone: deadzone.clamp(0.0, 0.95),
            hysteresis_deg: hysteresis_deg.clamp(0.0, 22.0),
            current: None,
        }
    }

    pub fn current(&self) -> Option<Lobe> {
        self.current
    }

    pub fn reset(&mut self) {
        self.current = None;
    }

    /// 输入摇杆原始值，输出**稳定**的花瓣（`None` = 已回中）。
    pub fn update(&mut self, x: f32, y: f32) -> Option<Lobe> {
        let x = x.clamp(-1.0, 1.0);
        let y = y.clamp(-1.0, 1.0);
        let mag = (x * x + y * y).sqrt();
        if !mag.is_finite() || mag < self.deadzone {
            self.current = None;
            return None;
        }
        // 上 = 0°，顺时针
        let angle = x.atan2(y).to_degrees().rem_euclid(360.0);
        let candidate = Lobe::from_angle_deg(angle);
        if let Some(cur) = self.current {
            if cur != candidate {
                let half_sector = 22.5 + self.hysteresis_deg;
                let delta = (angle - cur.angle_deg() + 540.0).rem_euclid(360.0) - 180.0;
                if delta.abs() <= half_sector {
                    // 仍在滞回区内：保持原花瓣，避免边界抖动
                    return Some(cur);
                }
            } else {
                return Some(cur);
            }
        }
        self.current = Some(candidate);
        Some(candidate)
    }
}

/// 输入法状态机。
#[derive(Clone, Debug)]
pub struct ImeState {
    pub params: ImeParams,
    pub mode: Mode,
    pub phase: Phase,
    pub overlay: Overlay,
    /// 当前选中的花瓣（摇杆推开 / 方向键）。
    pub active_lobe: Lobe,
    /// 焦点状态。
    pub visible: bool,
    /// 当前声母（`None` = 零声母）。
    pub initial: Option<&'static str>,
    /// 已选韵母。
    pub final_picked: Option<Final>,
    /// ASCII 输入缓冲（中文=拼音音节，英文=字母）。
    pub buffer: String,
    /// 已上屏累计（调试面板与 `--daemon` 摘要）。
    pub committed: String,
    pub last_commit: Option<String>,
    pub notice: Option<String>,
    /// 英文态是否大写。
    pub shift: bool,
    candidates: Vec<String>,
    selected: usize,
    page: usize,
    stick: StickFilter,
}

impl ImeState {
    pub fn new(params: ImeParams) -> Self {
        let stick = StickFilter::new(params.deadzone, params.hysteresis_deg);
        ImeState {
            params,
            mode: Mode::Chinese,
            phase: Phase::Initial,
            overlay: Overlay::None,
            active_lobe: Lobe::N,
            visible: true,
            initial: None,
            final_picked: None,
            buffer: String::new(),
            committed: String::new(),
            last_commit: None,
            notice: None,
            shift: false,
            candidates: Vec::new(),
            selected: 0,
            page: 0,
            stick,
        }
    }

    // ── 只读视图 ──

    pub fn layout(&self) -> AbxyLayout {
        self.params.layout
    }

    pub fn candidates(&self) -> &[String] {
        &self.candidates
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn page(&self) -> usize {
        self.page
    }

    pub fn page_count(&self) -> usize {
        if self.candidates.is_empty() {
            0
        } else {
            self.candidates.len().div_ceil(self.params.page_size)
        }
    }

    /// 当前页候选（最多 `page_size` 条）。
    pub fn candidates_page(&self) -> &[String] {
        let start = self.page * self.params.page_size;
        let end = (start + self.params.page_size).min(self.candidates.len());
        if start >= self.candidates.len() {
            &[]
        } else {
            &self.candidates[start..end]
        }
    }

    /// 当前页内选中下标（0-based）。
    pub fn selected_in_page(&self) -> usize {
        self.selected
            .saturating_sub(self.page * self.params.page_size)
    }

    /// 中心圆主文本：韵母态显示声母，声母态留空（渲染层显示提示）。
    pub fn hub_main(&self) -> String {
        match (self.mode, self.phase) {
            (Mode::Chinese, Phase::Final) => match self.initial {
                Some(i) => i.to_string(),
                None => ZERO_INITIAL.to_string(),
            },
            (Mode::Chinese, Phase::Initial) => {
                if self.active_lobe.is_zero_initial() {
                    ZERO_INITIAL.to_string()
                } else {
                    String::new()
                }
            }
            (Mode::English, _) => String::new(),
        }
    }

    /// 中心圆副文本（拼音缓冲 / 英文缓冲 / 覆盖盘提示）。
    pub fn hub_sub(&self) -> String {
        let mut s = self.buffer.clone();
        if let Some(f) = self.final_picked {
            s = pinyin_table::syllable(self.initial, f).unwrap_or(s);
        }
        if self.mode == Mode::English && self.shift && !s.is_empty() {
            s = s.to_uppercase();
        }
        s
    }

    /// 某格的显示数据（渲染层唯一入口）。
    pub fn cell_view(&self, lobe: Lobe, slot: Slot) -> CellView {
        let badge = self.params.layout.glyph(slot);
        match self.overlay {
            Overlay::DigitPunct => CellView {
                label: Cow::Borrowed(pinyin_table::symbol_at(
                    lobe,
                    slot,
                    self.mode == Mode::English,
                )),
                state: CellState::Enabled,
                badge,
            },
            Overlay::Phrase => {
                let idx = lobe.index() * 4 + slot.index();
                CellView {
                    label: match self.params.phrases.get(idx) {
                        Some(s) => Cow::Owned(s.clone()),
                        None => Cow::Borrowed("—"),
                    },
                    state: if idx < self.params.phrases.len() {
                        CellState::Enabled
                    } else {
                        CellState::Disabled
                    },
                    badge,
                }
            }
            Overlay::None => match self.mode {
                Mode::English => CellView {
                    label: Cow::Borrowed(pinyin_table::english_at(lobe, slot)),
                    state: CellState::Enabled,
                    badge,
                },
                Mode::Chinese => match self.phase {
                    Phase::Initial => {
                        if lobe.is_zero_initial() {
                            CellView {
                                label: Cow::Borrowed(ZERO_INITIAL),
                                state: CellState::Enabled,
                                badge,
                            }
                        } else {
                            match initial_at(lobe, slot) {
                                Some(i) => CellView {
                                    label: Cow::Borrowed(i),
                                    state: CellState::Enabled,
                                    badge,
                                },
                                None => CellView {
                                    label: Cow::Borrowed("·"),
                                    state: CellState::Disabled,
                                    badge,
                                },
                            }
                        }
                    }
                    Phase::Final => {
                        let f = pinyin_table::final_at(lobe, slot);
                        CellView {
                            label: Cow::Borrowed(final_display(self.initial, f)),
                            state: match final_state(self.initial, f) {
                                FinalState::Enabled => CellState::Enabled,
                                FinalState::Alias => CellState::Alias,
                                FinalState::Disabled => CellState::Disabled,
                            },
                            badge,
                        }
                    }
                },
            },
        }
    }

    /// 该格是否可触发（逻辑层拦截依据，与 UI 置灰同源）。
    pub fn cell_enabled(&self, lobe: Lobe, slot: Slot) -> bool {
        matches!(
            self.cell_view(lobe, slot).state,
            CellState::Enabled | CellState::Alias
        )
    }

    // ── 事件处理 ──

    pub fn handle(&mut self, ev: UiEvent, engine: &dyn ImeEngine) -> Vec<SideEffect> {
        let mut fx = Vec::new();
        let prev_notice = self.notice.clone();
        match ev {
            UiEvent::Focus(FocusEvent::Show) => {
                self.visible = true;
                self.notice = Some("获焦：轮盘自动弹出".into());
                fx.push(SideEffect::Show);
            }
            UiEvent::Focus(FocusEvent::Hide) => {
                self.visible = false;
                self.reset_pinyin();
                self.notice = None;
                fx.push(SideEffect::Hide);
            }
            UiEvent::Focus(FocusEvent::CommitReady) => {
                if let Some(text) = self.current_text() {
                    fx.push(SideEffect::Commit(text));
                }
            }
            UiEvent::SetLobe(lobe) => {
                self.active_lobe = lobe;
                self.notice = None;
            }
            UiEvent::Stick { x, y } => {
                let lobe = self.stick.update(x, y);
                if let Some(l) = lobe {
                    if self.active_lobe != l {
                        self.active_lobe = l;
                    }
                    self.notice = None;
                } else {
                    self.notice = None;
                }
            }
            UiEvent::Cell(slot) => {
                self.press_cell(slot, engine, &mut fx);
            }
            UiEvent::Action(action) => {
                self.apply_action(action, engine, &mut fx);
            }
        }
        if self.notice != prev_notice {
            if let Some(n) = self.notice.clone() {
                fx.push(SideEffect::Notice(n));
            }
        }
        if fx.is_empty() {
            fx.push(SideEffect::Repaint);
        }
        fx
    }

    fn press_cell(&mut self, slot: Slot, engine: &dyn ImeEngine, fx: &mut Vec<SideEffect>) {
        let lobe = self.active_lobe;
        match self.overlay {
            Overlay::DigitPunct => {
                // 符号盘按 OSK 语义：按下即上屏（不进入候选缓冲）
                let sym = pinyin_table::symbol_at(lobe, slot, self.mode == Mode::English);
                let text = sym.to_string();
                self.committed.push_str(&text);
                self.last_commit = Some(text.clone());
                fx.push(SideEffect::Commit(text));
            }
            Overlay::Phrase => {
                let idx = lobe.index() * 4 + slot.index();
                match self.params.phrases.get(idx).cloned() {
                    Some(p) => {
                        self.committed.push_str(&p);
                        self.last_commit = Some(p.clone());
                        self.overlay = Overlay::None;
                        fx.push(SideEffect::Commit(p));
                    }
                    None => self.set_notice("该格没有短语"),
                }
            }
            Overlay::None => match self.mode {
                Mode::English => {
                    let ch = pinyin_table::english_at(lobe, slot);
                    self.buffer.push_str(ch);
                    self.candidates = vec![self.buffer.clone()];
                    self.selected = 0;
                    self.page = 0;
                }
                Mode::Chinese => match self.phase {
                    Phase::Initial => {
                        if lobe.is_zero_initial() {
                            self.begin_final(None, engine);
                        } else {
                            match initial_at(lobe, slot) {
                                Some(i) => self.begin_final(Some(i), engine),
                                None => self.set_notice("该格为空档"),
                            }
                        }
                    }
                    Phase::Final => {
                        let f = pinyin_table::final_at(lobe, slot);
                        match final_state(self.initial, f) {
                            FinalState::Disabled => {
                                let name = final_display(self.initial, f);
                                self.set_notice(&format!("「{name}」不与当前声母拼合"));
                            }
                            _ => {
                                if let Some(syl) = syllable(self.initial, f) {
                                    self.final_picked = Some(f);
                                    self.buffer = syl.clone();
                                    self.refresh_candidates(engine, &syl);
                                }
                            }
                        }
                    }
                },
            },
        }
    }

    fn begin_final(&mut self, initial: Option<&'static str>, engine: &dyn ImeEngine) {
        self.initial = initial;
        self.final_picked = None;
        self.phase = Phase::Final;
        self.buffer = initial.unwrap_or("").to_string();
        self.notice = None;
        if let Some(i) = initial {
            self.refresh_candidates(engine, i);
        } else {
            self.candidates.clear();
            self.selected = 0;
            self.page = 0;
        }
    }

    fn refresh_candidates(&mut self, engine: &dyn ImeEngine, buffer: &str) {
        let mut items = engine.query(buffer, self.params.max_candidates);
        if items.is_empty() {
            items.push(buffer.to_string());
        }
        self.candidates = items;
        self.selected = 0;
        self.page = 0;
    }

    fn apply_action(&mut self, action: Action, engine: &dyn ImeEngine, fx: &mut Vec<SideEffect>) {
        match action {
            Action::ModeToggle => {
                self.mode = match self.mode {
                    Mode::Chinese => Mode::English,
                    Mode::English => Mode::Chinese,
                };
                self.reset_pinyin();
                self.shift = false;
                self.candidates = vec![self.buffer.clone()];
                self.notice = Some(format!("{} 模式", self.mode.name()));
            }
            Action::DigitPad => {
                self.overlay = match self.overlay {
                    Overlay::None => Overlay::DigitPunct,
                    Overlay::DigitPunct => Overlay::Phrase,
                    Overlay::Phrase => Overlay::None,
                };
                self.notice = Some(match self.overlay {
                    Overlay::None => "键盘轮盘".into(),
                    other => other.name().to_string(),
                });
            }
            Action::Backspace => match self.overlay {
                Overlay::None => match self.mode {
                    Mode::Chinese => {
                        if self.phase == Phase::Final {
                            // 韵母态优先撤销当前声母，回到声母态
                            self.reset_pinyin();
                            self.candidates.clear();
                            self.selected = 0;
                            self.page = 0;
                        } else if !self.buffer.is_empty() {
                            self.buffer.pop();
                        }
                    }
                    Mode::English => {
                        self.buffer.pop();
                        self.candidates = vec![self.buffer.clone()];
                    }
                },
                _ => {
                    self.buffer.pop();
                }
            },
            Action::Space => {
                if let Some(text) = self.current_text() {
                    fx.push(SideEffect::Commit(text));
                }
            }
            Action::Page => match (self.mode, self.overlay) {
                (Mode::Chinese, Overlay::None) => {
                    if self.page_count() > 1 {
                        self.page = (self.page + 1) % self.page_count();
                        self.selected = self.page * self.params.page_size;
                    } else {
                        self.set_notice("没有更多候选");
                    }
                }
                (Mode::English, _) => {
                    self.shift = !self.shift;
                    self.notice = Some(if self.shift { "大写" } else { "小写" }.into());
                }
                _ => {}
            },
            Action::PrevCandidate => self.move_selection(-1, engine),
            Action::NextCandidate => self.move_selection(1, engine),
            Action::Cancel => {
                self.visible = false;
                self.reset_pinyin();
                self.candidates.clear();
                self.notice = None;
                fx.push(SideEffect::Hide);
            }
            Action::Commit => {
                if let Some(text) = self.current_text() {
                    fx.push(SideEffect::Commit(text));
                }
                self.visible = false;
                fx.push(SideEffect::Hide);
            }
            Action::SwapLayout => {
                let new = self.params.layout.swapped();
                self.params.layout = new;
                self.notice = Some(format!("ABXY 布局：{}", new.name()));
                fx.push(SideEffect::LayoutSwapped(new));
            }
        }
    }

    fn move_selection(&mut self, delta: i32, _engine: &dyn ImeEngine) {
        if self.candidates.is_empty() {
            return;
        }
        let ps = self.params.page_size;
        let max = self.candidates.len();
        let mut idx = self.selected as i32 + delta;
        if idx < 0 {
            idx = max as i32 - 1;
        } else if idx >= max as i32 {
            idx = 0;
        }
        self.selected = idx as usize;
        self.page = self.selected / ps;
    }

    /// 取当前应上屏文本：候选优先，其次缓冲区；空则 `None`。
    fn current_text(&mut self) -> Option<String> {
        let text = if self.overlay == Overlay::Phrase {
            None
        } else if !self.candidates.is_empty() && self.overlay == Overlay::None {
            self.candidates.get(self.selected).cloned()
        } else if !self.buffer.is_empty() {
            Some(self.buffer.clone())
        } else {
            None
        }?;
        let text = if self.mode == Mode::English && self.shift {
            text.to_uppercase()
        } else {
            text
        };
        self.committed.push_str(&text);
        self.last_commit = Some(text.clone());
        self.reset_after_commit();
        Some(text)
    }

    fn reset_after_commit(&mut self) {
        self.reset_pinyin();
        self.candidates.clear();
        self.selected = 0;
        self.page = 0;
    }

    fn reset_pinyin(&mut self) {
        self.phase = Phase::Initial;
        self.initial = None;
        self.final_picked = None;
        self.buffer.clear();
    }

    fn set_notice(&mut self, msg: &str) {
        self.notice = Some(msg.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ImeEngine;

    struct FakeEngine;
    impl ImeEngine for FakeEngine {
        fn query(&self, buffer: &str, limit: usize) -> Vec<String> {
            let mut v: Vec<String> = buffer.chars().map(|c| c.to_string()).collect();
            v.truncate(limit);
            v
        }
        fn name(&self) -> &'static str {
            "fake"
        }
    }

    fn state() -> ImeState {
        ImeState::new(ImeParams::default())
    }

    fn press(st: &mut ImeState, lobe: Lobe, slot: Slot) -> Vec<SideEffect> {
        st.handle(UiEvent::SetLobe(lobe), &FakeEngine);
        st.handle(UiEvent::Cell(slot), &FakeEngine)
    }

    /// 选中韵母：先把摇杆推到该韵母所在花瓣，再按物理方位。
    fn pick_final(st: &mut ImeState, lobe: Lobe, slot: Slot) -> Vec<SideEffect> {
        st.handle(UiEvent::SetLobe(lobe), &FakeEngine);
        st.handle(UiEvent::Cell(slot), &FakeEngine)
    }

    #[test]
    fn sh_lobe_right_selects_sh_initial() {
        let mut st = state();
        press(&mut st, Lobe::S, Slot::Right);
        assert_eq!(st.phase, Phase::Final);
        assert_eq!(st.initial, Some("sh"));
        assert_eq!(st.buffer, "sh");
        assert!(!st.candidates().is_empty());
    }

    #[test]
    fn zero_initial_lobe_accepts_any_slot() {
        let mut st = state();
        st.handle(UiEvent::SetLobe(Lobe::NW), &FakeEngine);
        for slot in Slot::ALL {
            let mut st2 = st.clone();
            st2.handle(UiEvent::Cell(slot), &FakeEngine);
            assert_eq!(st2.phase, Phase::Final);
            assert_eq!(st2.initial, None);
            assert_eq!(st2.hub_main(), ZERO_INITIAL);
            // 零声母只高亮 12 个韵母
            let enabled = Final::ALL
                .iter()
                .filter(|f| {
                    st2.cell_view(Lobe::N, Slot::Top).label.as_ref() == final_display(None, **f)
                })
                .count();
            assert!(enabled <= 32);
        }
    }

    #[test]
    fn zero_initial_blocks_i_and_u_family() {
        let mut st = state();
        st.handle(UiEvent::SetLobe(Lobe::NW), &FakeEngine);
        st.handle(UiEvent::Cell(Slot::Top), &FakeEngine);
        // NE 上 = i，零声母不允许
        let fx = pick_final(&mut st, Lobe::NE, Slot::Top);
        assert!(st.buffer.is_empty());
        assert!(fx.iter().any(|e| matches!(e, SideEffect::Notice(_))));
        assert!(!st.cell_enabled(Lobe::NE, Slot::Top));
        // N 上 = a，允许
        assert!(st.cell_enabled(Lobe::N, Slot::Top));
    }

    #[test]
    fn jqx_u_and_umlaut_are_aliases() {
        let mut st = state();
        press(&mut st, Lobe::SE, Slot::Top); // j
        assert_eq!(st.initial, Some("j"));
        pick_final(&mut st, Lobe::NE, Slot::Left); // u → ju
        assert_eq!(st.buffer, "ju");
        assert_eq!(st.final_picked, Some(Final::U));

        let mut st = state();
        press(&mut st, Lobe::SE, Slot::Top); // j
        pick_final(&mut st, Lobe::NE, Slot::Right); // ü → 别名 ju
        assert_eq!(st.buffer, "ju");
        assert_eq!(st.cell_view(Lobe::NE, Slot::Right).state, CellState::Alias);
    }

    #[test]
    fn n_l_distinguish_u_and_umlaut() {
        let mut st = state();
        press(&mut st, Lobe::NE, Slot::Right); // n
        pick_final(&mut st, Lobe::NE, Slot::Left); // u
        assert_eq!(st.buffer, "nu");
        let mut st = state();
        press(&mut st, Lobe::NE, Slot::Right); // n
        pick_final(&mut st, Lobe::NE, Slot::Right); // ü
        assert_eq!(st.buffer, "nv");
    }

    #[test]
    fn ong_iong_dynamic_cell() {
        let mut st = state();
        press(&mut st, Lobe::NE, Slot::Top); // d
        assert_eq!(st.cell_view(Lobe::NW, Slot::Bottom).label.as_ref(), "ong");
        pick_final(&mut st, Lobe::NW, Slot::Bottom); // NW 下 = ong
        assert_eq!(st.buffer, "dong");

        let mut st = state();
        press(&mut st, Lobe::SE, Slot::Top); // j
        assert_eq!(st.cell_view(Lobe::NW, Slot::Bottom).label.as_ref(), "iong");
        pick_final(&mut st, Lobe::NW, Slot::Bottom);
        assert_eq!(st.buffer, "jiong");

        let mut st = state();
        press(&mut st, Lobe::S, Slot::Right); // sh
        assert_eq!(
            st.cell_view(Lobe::NW, Slot::Bottom).state,
            CellState::Disabled
        );
        let fx = pick_final(&mut st, Lobe::NW, Slot::Bottom);
        assert_eq!(st.buffer, "sh");
        assert!(fx.iter().any(|e| matches!(e, SideEffect::Notice(_))));
    }

    #[test]
    fn backspace_in_final_phase_reverts_to_initial_phase() {
        let mut st = state();
        press(&mut st, Lobe::S, Slot::Right);
        pick_final(&mut st, Lobe::N, Slot::Top); // sh + a = sha
        assert_eq!(st.buffer, "sha");
        st.handle(UiEvent::Action(Action::Backspace), &FakeEngine);
        assert_eq!(st.phase, Phase::Initial);
        assert_eq!(st.buffer, "");
        assert!(st.candidates().is_empty());
    }

    #[test]
    fn space_commits_first_candidate_and_resets() {
        let mut st = state();
        press(&mut st, Lobe::S, Slot::Right);
        pick_final(&mut st, Lobe::N, Slot::Top);
        let first = st.candidates()[0].clone();
        let fx = st.handle(UiEvent::Action(Action::Space), &FakeEngine);
        assert!(matches!(fx.first(), Some(SideEffect::Commit(t)) if *t == first));
        assert_eq!(st.phase, Phase::Initial);
        assert!(st.buffer.is_empty());
        assert_eq!(st.committed, first);
    }

    #[test]
    fn layout_swap_toggles_xbox_and_switch_badges() {
        let mut st = state();
        assert_eq!(st.layout(), AbxyLayout::Xbox);
        assert_eq!(st.cell_view(Lobe::N, Slot::Bottom).badge, "A");
        let fx = st.handle(UiEvent::Action(Action::SwapLayout), &FakeEngine);
        assert!(fx
            .iter()
            .any(|e| matches!(e, SideEffect::LayoutSwapped(l) if *l == AbxyLayout::Switch)));
        assert_eq!(st.layout(), AbxyLayout::Switch);
        // 物理方位不变，只是标签跟着外壳走
        assert_eq!(st.cell_view(Lobe::N, Slot::Bottom).badge, "B");
        assert_eq!(st.cell_view(Lobe::N, Slot::Right).badge, "A");
        st.handle(UiEvent::Action(Action::SwapLayout), &FakeEngine);
        assert_eq!(st.layout(), AbxyLayout::Xbox);
    }

    #[test]
    fn stick_deadzone_and_hysteresis() {
        let mut f = StickFilter::new(0.35, 4.0);
        assert_eq!(f.update(0.0, 0.0), None);
        assert_eq!(f.update(0.2, 0.2), None); // 死区内
        assert_eq!(f.update(0.0, 1.0), Some(Lobe::N));
        // 边界抖动：22.4° 仍在 N 扇区，23.6° 因滞回保持 N
        let (x, y) = (22.4f32.to_radians().sin(), 22.4f32.to_radians().cos());
        assert_eq!(f.update(x, y), Some(Lobe::N));
        let (x, y) = (23.6f32.to_radians().sin(), 23.6f32.to_radians().cos());
        assert_eq!(f.update(x, y), Some(Lobe::N));
        // 越过滞回区 → NE
        let (x, y) = (27.0f32.to_radians().sin(), 27.0f32.to_radians().cos());
        assert_eq!(f.update(x, y), Some(Lobe::NE));
        // 回中复位
        assert_eq!(f.update(0.0, 0.0), None);
    }

    #[test]
    fn stick_drives_active_lobe() {
        let mut st = state();
        st.handle(UiEvent::Stick { x: 1.0, y: 0.0 }, &FakeEngine);
        assert_eq!(st.active_lobe, Lobe::E);
        st.handle(UiEvent::Stick { x: 0.0, y: -1.0 }, &FakeEngine);
        assert_eq!(st.active_lobe, Lobe::S);
    }

    #[test]
    fn english_mode_accumulates_and_commits() {
        let mut st = state();
        st.handle(UiEvent::Action(Action::ModeToggle), &FakeEngine);
        assert_eq!(st.mode, Mode::English);
        pick_final(&mut st, Lobe::N, Slot::Top); // a
        pick_final(&mut st, Lobe::N, Slot::Left); // b
        assert_eq!(st.buffer, "ab");
        // RT → 大写
        st.handle(UiEvent::Action(Action::Page), &FakeEngine);
        assert!(st.shift);
        assert_eq!(st.hub_sub(), "AB");
        let fx = st.handle(UiEvent::Action(Action::Space), &FakeEngine);
        assert!(matches!(fx.first(), Some(SideEffect::Commit(t)) if t == "AB"));
        assert!(st.buffer.is_empty());
    }

    #[test]
    fn overlay_cycles_and_phrase_commits() {
        let mut st = state();
        st.handle(UiEvent::Action(Action::DigitPad), &FakeEngine);
        assert_eq!(st.overlay, Overlay::DigitPunct);
        let fx = press(&mut st, Lobe::N, Slot::Top);
        assert!(matches!(fx.first(), Some(SideEffect::Commit(t)) if t == "1"));
        st.handle(UiEvent::Action(Action::DigitPad), &FakeEngine);
        assert_eq!(st.overlay, Overlay::Phrase);
        let fx = press(&mut st, Lobe::N, Slot::Top);
        assert!(matches!(fx.first(), Some(SideEffect::Commit(t)) if t == "192.168."));
        // 短语上屏后自动收盘，避免遮挡
        assert_eq!(st.overlay, Overlay::None);
        st.handle(UiEvent::Action(Action::DigitPad), &FakeEngine);
        assert_eq!(st.overlay, Overlay::DigitPunct);
    }

    #[test]
    fn focus_show_hide_drives_visibility() {
        let mut st = state();
        st.visible = false;
        let fx = st.handle(UiEvent::Focus(FocusEvent::Show), &FakeEngine);
        assert!(st.visible);
        assert!(fx.contains(&SideEffect::Show));
        let fx = st.handle(UiEvent::Focus(FocusEvent::Hide), &FakeEngine);
        assert!(!st.visible);
        assert!(fx.contains(&SideEffect::Hide));
    }

    #[test]
    fn illegal_final_is_intercepted_not_silently_accepted() {
        let mut st = state();
        press(&mut st, Lobe::NE, Slot::Right); // n
                                               // n + uang（NW 右）不存在 → 置灰
        assert!(!st.cell_enabled(Lobe::NW, Slot::Right));
        let before = st.buffer.clone();
        let fx = pick_final(&mut st, Lobe::NW, Slot::Right);
        assert_eq!(st.buffer, before);
        assert!(fx.iter().any(|e| matches!(e, SideEffect::Notice(_))));
    }

    #[test]
    fn page_navigation_wraps() {
        struct Many;
        impl ImeEngine for Many {
            fn query(&self, _b: &str, limit: usize) -> Vec<String> {
                (0..limit).map(|i| format!("c{i}")).collect()
            }
            fn name(&self) -> &'static str {
                "many"
            }
        }
        let mut st = ImeState::new(ImeParams {
            page_size: 3,
            max_candidates: 7,
            ..ImeParams::default()
        });
        st.handle(UiEvent::SetLobe(Lobe::S), &Many);
        st.handle(UiEvent::Cell(Slot::Right), &Many);
        assert_eq!(st.candidates().len(), 7);
        assert_eq!(st.page_count(), 3);
        assert_eq!(st.candidates_page().len(), 3);
        st.handle(UiEvent::Action(Action::Page), &Many);
        assert_eq!(st.page(), 1);
        st.handle(UiEvent::Action(Action::Page), &Many);
        st.handle(UiEvent::Action(Action::Page), &Many);
        assert_eq!(st.page(), 0);
        for _ in 0..8 {
            st.handle(UiEvent::Action(Action::NextCandidate), &Many);
        }
        assert!(st.selected() < st.candidates().len());
    }
}
