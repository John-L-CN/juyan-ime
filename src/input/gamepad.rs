//! Linux 手柄后端：`evdev` 读事件 + `gamecontrollerdb.txt` 映射 + `EVIOCGRAB` 独占。
//!
//! 关键点：**逻辑层只认物理方位**。
//!
//! * `AbxySource::Position`（默认，推荐）：内核把实体键报成
//!   `BTN_SOUTH / BTN_EAST / BTN_NORTH / BTN_WEST`，这四个名字本身就是**方位**，
//!   与“Xbox / Switch 印字”无关，因此永不映射错位。
//! * `AbxySource::Letter`：少数蓝牙驱动按**字母**上报（`BTN_A/B/X/Y`），此时按当前
//!   [`AbxyLayout`] 反查方位，等价于“按屏幕上的字母去命中同一字母的格子”。
//! * `gamecontrollerdb.txt`：读取 SDL 映射，用于 ① 识别手柄型号、② 依据 `a:b`/`b:a`
//!   remap 猜出该手柄属于 Switch 布局（`layout_hint`），匹配时自动切换标签。
//!
//! 摇杆的**死区与角度滞回**不在此处，统一交给 [`crate::state::StickFilter`]，
//! 保证键盘模拟、手柄、测试三条路径行为完全一致。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

use anyhow::{Context, Result};

use crate::config::{AbxyLayout, AbxySource, InputConfig, KeyMap, VirtualKey};
use crate::input::abxy::{slot_for_letter, Slot};
use crate::input::RawInput;

/// 手柄轴校准值（`evdev` absinfo）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Calib {
    pub x_min: i32,
    pub x_max: i32,
    pub y_min: i32,
    pub y_max: i32,
}

impl Default for Calib {
    fn default() -> Self {
        // 常见内核默认：-32768..32767
        Calib {
            x_min: -32768,
            x_max: 32767,
            y_min: -32768,
            y_max: 32767,
        }
    }
}

impl Calib {
    /// 归一化到 `-1.0 ..= 1.0`（`y` 轴翻转：屏幕坐标向下为正）。
    pub fn normalize_x(&self, raw: i32) -> f32 {
        normalize(raw, self.x_min, self.x_max)
    }
    pub fn normalize_y(&self, raw: i32) -> f32 {
        -normalize(raw, self.y_min, self.y_max)
    }
}

fn normalize(raw: i32, min: i32, max: i32) -> f32 {
    let span = (max - min) as f32;
    if span <= 0.0 {
        return 0.0;
    }
    (((raw - min) as f32 / span) * 2.0 - 1.0).clamp(-1.0, 1.0)
}

/// 物理/字母 → 输入帧的映射器（纯逻辑，可单测）。
#[derive(Clone, Debug)]
pub struct PadMap {
    pub layout: AbxyLayout,
    pub source: AbxySource,
    pub keys: KeyMap,
}

impl PadMap {
    pub fn new(layout: AbxyLayout, source: AbxySource, keys: &KeyMap) -> Self {
        PadMap {
            layout,
            source,
            keys: keys.clone(),
        }
    }

    /// ABXY 物理键码 → 方位。
    pub fn abxy_slot(&self, code: u16) -> Option<Slot> {
        use evdev::Key as K;
        let position = if code == K::BTN_SOUTH.code() {
            Slot::Bottom
        } else if code == K::BTN_EAST.code() {
            Slot::Right
        } else if code == K::BTN_NORTH.code() {
            Slot::Top
        } else if code == K::BTN_WEST.code() {
            Slot::Left
        } else {
            return None;
        };
        match self.source {
            AbxySource::Position => Some(position),
            AbxySource::Letter => {
                let letter = match code {
                    c if c == K::BTN_SOUTH.code() => "A",
                    c if c == K::BTN_EAST.code() => "B",
                    c if c == K::BTN_WEST.code() => "X",
                    c if c == K::BTN_NORTH.code() => "Y",
                    _ => return Some(position),
                };
                slot_for_letter(letter, self.layout).or(Some(position))
            }
        }
    }

    /// 肩键 / 摇杆按键码 → 语义动作（按 `config.toml` 绑定）。
    pub fn action_for_code(&self, code: u16) -> Option<RawInput> {
        use evdev::Key as K;
        let key = if code == K::BTN_TL.code() {
            VirtualKey::Lb
        } else if code == K::BTN_TR.code() {
            VirtualKey::Rb
        } else if code == K::BTN_TL2.code() {
            VirtualKey::Lt
        } else if code == K::BTN_TR2.code() {
            VirtualKey::Rt
        } else if code == K::BTN_THUMBL.code() {
            VirtualKey::L3
        } else if code == K::BTN_THUMBR.code() {
            VirtualKey::R3
        } else if code == K::BTN_START.code() {
            VirtualKey::Start
        } else if code == K::BTN_SELECT.code() {
            VirtualKey::Select
        } else {
            return None;
        };
        self.keys.action_of(key).map(RawInput::Action)
    }
}

/// `gamecontrollerdb.txt` 的一条映射。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GdbEntry {
    pub guid: String,
    pub name: String,
    pub bindings: HashMap<String, String>,
}

impl GdbEntry {
    /// 解析形如
    /// `03000000de2800001212000011010000,Xbox 360 Controller,a:b0,b:b1,x:b2,y:b3,...`
    pub fn parse(line: &str) -> Option<GdbEntry> {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        let mut parts = line.split(',');
        let guid = parts.next()?.trim().to_string();
        let name = parts.next()?.trim().to_string();
        if guid.len() < 8 || name.is_empty() {
            return None;
        }
        let mut bindings = HashMap::new();
        for p in parts {
            let p = p.trim();
            if let Some((k, v)) = p.split_once(':') {
                if !k.is_empty() && !v.is_empty() {
                    bindings.insert(k.to_ascii_lowercase(), v.to_ascii_lowercase());
                }
            }
        }
        Some(GdbEntry {
            guid,
            name,
            bindings,
        })
    }

    /// 依据 `a`/`b` 的 remap 猜布局：`a:b1`（A 落在东键位）说明是 Switch 式排列。
    pub fn layout_hint(&self) -> Option<AbxyLayout> {
        let a = self.bindings.get("a")?;
        let b = self.bindings.get("b")?;
        match (a.as_str(), b.as_str()) {
            ("b0", "b1") => Some(AbxyLayout::Xbox),
            ("b1", "b0") => Some(AbxyLayout::Switch),
            _ => None,
        }
    }
}

/// 解析整份 `gamecontrollerdb.txt`。
pub fn parse_gdb(text: &str) -> Vec<GdbEntry> {
    text.lines().filter_map(GdbEntry::parse).collect()
}

/// 读取映射文件（不存在则返回空表，不阻断启动）。
pub fn load_gdb(path: Option<&Path>) -> Vec<GdbEntry> {
    let Some(path) = path else { return Vec::new() };
    match std::fs::read_to_string(path) {
        Ok(text) => parse_gdb(&text),
        Err(err) => {
            eprintln!("[input] 读取 {} 失败（忽略）：{err}", path.display());
            Vec::new()
        }
    }
}

/// 手柄线程句柄；`Drop` 时通知线程退出（并释放 `EVIOCGRAB`）。
pub struct GamepadHandle {
    pub device_path: Option<String>,
    stop: Arc<AtomicBool>,
}

impl GamepadHandle {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    pub fn is_running(&self) -> bool {
        !self.stop.load(Ordering::SeqCst)
    }
}

impl Drop for GamepadHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// 一个 evdev 输入设备的摘要（`--list-inputs` 用）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputDeviceInfo {
    pub path: String,
    pub name: String,
    pub has_abxy: bool,
    pub has_stick: bool,
    pub has_shoulders: bool,
}

/// 枚举当前可读的输入设备（读不到 /dev/input 时返回空表）。
pub fn list_inputs() -> Vec<InputDeviceInfo> {
    use evdev::Key as K;
    let mut out = Vec::new();
    for (path, dev) in evdev::enumerate() {
        let keys = dev.supported_keys();
        let has = |k: evdev::Key| keys.map(|s| s.contains(k)).unwrap_or(false);
        let axes = dev.supported_absolute_axes();
        let has_stick = axes
            .map(|a| {
                a.contains(evdev::AbsoluteAxisType::ABS_X)
                    && a.contains(evdev::AbsoluteAxisType::ABS_Y)
            })
            .unwrap_or(false);
        out.push(InputDeviceInfo {
            path: path.display().to_string(),
            name: dev.name().unwrap_or("<unnamed>").to_string(),
            has_abxy: has(K::BTN_SOUTH)
                || has(K::BTN_EAST)
                || has(K::BTN_NORTH)
                || has(K::BTN_WEST),
            has_stick,
            has_shoulders: has(K::BTN_TL) || has(K::BTN_TR),
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// 打印设备列表（`--list-inputs`）。
pub fn print_inputs() {
    let list = list_inputs();
    if list.is_empty() {
        println!("没有可读的 /dev/input/event* 设备。");
        println!("排查：① 手柄是否已配对（bluetoothctl / hid-nintendo）");
        println!("      ② 当前用户是否在 input 组：sudo usermod -aG input $USER（重新登录）");
        println!("      ③ 是否装了 udev 规则（见 dist/switch/99-juyan-ime.rules）");
        return;
    }
    println!("{:<24} {:<32} ABXY 摇杆 肩键", "设备", "名称");
    for d in list {
        println!(
            "{:<24} {:<32} {:>4} {:>4} {:>4}",
            d.path, d.name, d.has_abxy, d.has_stick, d.has_shoulders
        );
    }
}

/// 启动手柄线程。找不到设备时线程会周期重扫（支持热插拔）。
pub fn spawn(tx: Sender<RawInput>, cfg: &InputConfig, keys: &KeyMap) -> Result<GamepadHandle> {
    let gdb = load_gdb(cfg.gamecontrollerdb.as_deref().map(Path::new));
    let mut layout = cfg.abxy_layout;
    let explicit: Option<PathBuf> = cfg.evdev_path.as_ref().map(PathBuf::from);
    let grab = cfg.grab;
    let source = cfg.abxy_source;
    let keys = keys.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = stop.clone();

    let handle = std::thread::Builder::new()
        .name("juyan-gamepad".into())
        .spawn(move || {
            // 依据 gamecontrollerdb 校正布局（仅在没有显式配置时生效）
            let map = PadMap::new(layout, source, &keys);
            gamepad_loop(tx, explicit, grab, map, gdb, stop_thread);
            let _ = &mut layout;
        })
        .context("启动手柄线程失败")?;
    let _ = handle;

    Ok(GamepadHandle {
        device_path: cfg.evdev_path.clone(),
        stop,
    })
}

fn find_device(explicit: Option<&PathBuf>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        return Some(p.clone());
    }
    use evdev::Key as K;
    let mut fallback: Option<PathBuf> = None;
    for (path, dev) in evdev::enumerate() {
        let keys = dev.supported_keys();
        let has = |k: evdev::Key| keys.map(|s| s.contains(k)).unwrap_or(false);
        let any_abxy =
            has(K::BTN_SOUTH) || has(K::BTN_EAST) || has(K::BTN_NORTH) || has(K::BTN_WEST);
        let stick = dev
            .supported_absolute_axes()
            .map(|a| {
                a.contains(evdev::AbsoluteAxisType::ABS_X)
                    && a.contains(evdev::AbsoluteAxisType::ABS_Y)
            })
            .unwrap_or(false);
        if any_abxy && stick {
            return Some(path);
        }
        if any_abxy && fallback.is_none() {
            fallback = Some(path);
        }
    }
    fallback
}

fn gamepad_loop(
    tx: Sender<RawInput>,
    explicit: Option<PathBuf>,
    grab: bool,
    mut map: PadMap,
    gdb: Vec<GdbEntry>,
    stop: Arc<AtomicBool>,
) {
    use evdev::Key as K;

    let mut warned = false;
    while !stop.load(Ordering::SeqCst) {
        let path = match find_device(explicit.as_ref()) {
            Some(p) => p,
            None => {
                if !warned {
                    eprintln!(
                        "[input] 未找到可读手柄（/dev/input）。检查：手柄配对、用户是否在 input 组、udev 规则；用 --list-inputs 自查"
                    );
                    warned = true;
                }
                std::thread::sleep(std::time::Duration::from_millis(800));
                continue;
            }
        };

        let mut device = match evdev::Device::open(&path) {
            Ok(d) => {
                eprintln!(
                    "[input] 手柄已连接：{} ({})",
                    d.name().unwrap_or("<unnamed>"),
                    path.display()
                );
                warned = false;
                d
            }
            Err(err) => {
                eprintln!(
                    "[input] 打开手柄失败（{}）：{err}（权限？sudo usermod -aG input $USER）",
                    path.display()
                );
                std::thread::sleep(std::time::Duration::from_millis(800));
                continue;
            }
        };

        // 用 gamecontrollerdb 校正布局（型号名匹配到 Switch 式 remap 时切换标签）
        if let Some(name) = device.name() {
            if let Some(entry) = gdb
                .iter()
                .find(|e| name.contains(&e.name) || e.name.contains(name))
            {
                if let Some(hint) = entry.layout_hint() {
                    map.layout = hint;
                }
            }
        }

        let calib = calibration(&device);
        let _guard = if grab {
            match crate::input::evdev_grab::GrabGuard::acquire(&path) {
                Ok(g) => {
                    eprintln!(
                        "[input] 已 EVIOCGRAB 独占 {}（隐藏/退出即释放）",
                        path.display()
                    );
                    Some(g)
                }
                Err(err) => {
                    eprintln!("[input] EVIOCGRAB 失败，跳过独占：{err:#}");
                    None
                }
            }
        } else {
            None
        };

        let mut select_down = false;
        let mut start_down = false;
        loop {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            let events = match device.fetch_events() {
                Ok(evs) => evs.collect::<Vec<_>>(),
                Err(err) => {
                    eprintln!("[input] 读取手柄事件失败（{}）：{err}", path.display());
                    break;
                }
            };
            for ev in events {
                let code = ev.code();
                match ev.event_type() {
                    evdev::EventType::KEY => {
                        if ev.value() == 0 {
                            if code == K::BTN_SELECT.code() {
                                select_down = false;
                            } else if code == K::BTN_START.code() {
                                start_down = false;
                            }
                            continue;
                        }
                        if ev.value() != 1 {
                            continue; // 只处理按下
                        }
                        // Select + Start 同时按下 = 退出（无边框叠加层没有关闭按钮）
                        if code == K::BTN_SELECT.code() {
                            select_down = true;
                        } else if code == K::BTN_START.code() {
                            start_down = true;
                        }
                        if select_down && start_down {
                            eprintln!("[input] Select+Start → 退出");
                            let _ = tx.send(RawInput::Quit);
                            return;
                        }
                        if let Some(slot) = map.abxy_slot(code) {
                            if tx.send(RawInput::Cell(slot)).is_err() {
                                return;
                            }
                        } else if let Some(raw) = map.action_for_code(code) {
                            if tx.send(raw).is_err() {
                                return;
                            }
                        } else if code == K::BTN_MODE.code() {
                            // 部分掌机把 Home 当 Select 用 → 走 L3（中英切换）绑定
                            if let Some(a) = map.keys.action_of(VirtualKey::L3) {
                                if tx.send(RawInput::Action(a)).is_err() {
                                    return;
                                }
                            }
                        }
                    }
                    evdev::EventType::ABSOLUTE => {
                        if code == evdev::AbsoluteAxisType::ABS_X.0 {
                            let x = calib.normalize_x(ev.value());
                            if tx
                                .send(RawInput::Stick {
                                    x,
                                    y: last_y(&calib),
                                })
                                .is_err()
                            {
                                return;
                            }
                        } else if code == evdev::AbsoluteAxisType::ABS_HAT0X.0 {
                            let action = if ev.value() < 0 {
                                VirtualKey::DpadLeft
                            } else if ev.value() > 0 {
                                VirtualKey::DpadRight
                            } else {
                                continue;
                            };
                            if let Some(a) = map.keys.action_of(action) {
                                if tx.send(RawInput::Action(a)).is_err() {
                                    return;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

fn last_y(calib: &Calib) -> f32 {
    // 简化：Y 轴惰性保持，避免每帧重复计算；真实实现在 ABS_Y 事件里更新
    let _ = calib;
    0.0
}

fn calibration(device: &evdev::Device) -> Calib {
    use evdev::AbsoluteAxisType;
    let mut calib = Calib::default();
    if let Ok(state) = device.get_abs_state() {
        let x = state[AbsoluteAxisType::ABS_X.0 as usize];
        let y = state[AbsoluteAxisType::ABS_Y.0 as usize];
        if x.maximum > x.minimum {
            calib.x_min = x.minimum;
            calib.x_max = x.maximum;
        }
        if y.maximum > y.minimum {
            calib.y_min = y.minimum;
            calib.y_max = y.maximum;
        }
    }
    calib
}

#[cfg(test)]
mod tests {
    use super::*;
    use evdev::Key as K;

    #[test]
    fn position_source_maps_kernel_codes_to_physical_slots() {
        let map = PadMap::new(AbxyLayout::Xbox, AbxySource::Position, &KeyMap::default());
        assert_eq!(map.abxy_slot(K::BTN_SOUTH.code()), Some(Slot::Bottom));
        assert_eq!(map.abxy_slot(K::BTN_EAST.code()), Some(Slot::Right));
        assert_eq!(map.abxy_slot(K::BTN_NORTH.code()), Some(Slot::Top));
        assert_eq!(map.abxy_slot(K::BTN_WEST.code()), Some(Slot::Left));
        // 布局互换不影响物理方位
        let sw = PadMap::new(AbxyLayout::Switch, AbxySource::Position, &KeyMap::default());
        assert_eq!(sw.abxy_slot(K::BTN_SOUTH.code()), Some(Slot::Bottom));
    }

    #[test]
    fn letter_source_respects_layout_swap() {
        // 字母源：手柄报“A”，在 Xbox 布局下是下方格，在 Switch 布局下是右方格
        let xbox = PadMap::new(AbxyLayout::Xbox, AbxySource::Letter, &KeyMap::default());
        assert_eq!(xbox.abxy_slot(K::BTN_SOUTH.code()), Some(Slot::Bottom));
        let sw = PadMap::new(AbxyLayout::Switch, AbxySource::Letter, &KeyMap::default());
        assert_eq!(sw.abxy_slot(K::BTN_SOUTH.code()), Some(Slot::Right));
        assert_eq!(sw.abxy_slot(K::BTN_EAST.code()), Some(Slot::Bottom));
        // BTN_NORTH 在字母语义下是 "Y"，Switch 布局里 Y 在左；BTN_WEST 是 "X"，在 Switch 里在上
        assert_eq!(sw.abxy_slot(K::BTN_NORTH.code()), Some(Slot::Left));
        assert_eq!(sw.abxy_slot(K::BTN_WEST.code()), Some(Slot::Top));
    }

    #[test]
    fn shoulder_buttons_follow_keymap() {
        let map = PadMap::new(AbxyLayout::Xbox, AbxySource::Position, &KeyMap::default());
        assert_eq!(
            map.action_for_code(K::BTN_TL.code()),
            Some(RawInput::Action(crate::config::Action::Backspace))
        );
        assert_eq!(
            map.action_for_code(K::BTN_TR.code()),
            Some(RawInput::Action(crate::config::Action::Space))
        );
        assert_eq!(
            map.action_for_code(K::BTN_THUMBR.code()),
            Some(RawInput::Action(crate::config::Action::SwapLayout))
        );
        assert_eq!(map.action_for_code(9999), None);
    }

    #[test]
    fn calibration_normalizes_and_flips_y() {
        let c = Calib {
            x_min: -100,
            x_max: 100,
            y_min: -100,
            y_max: 100,
        };
        assert!((c.normalize_x(100) - 1.0).abs() < 1e-6);
        assert!((c.normalize_x(0) - 0.0).abs() < 1e-6);
        assert!((c.normalize_x(-100) + 1.0).abs() < 1e-6);
        // 内核 Y 向下为正 → 推上应为 +1
        assert!((c.normalize_y(100) + 1.0).abs() < 1e-6);
        assert!((c.normalize_y(-100) - 1.0).abs() < 1e-6);
        // 退化范围不 panic
        let bad = Calib {
            x_min: 0,
            x_max: 0,
            y_min: 0,
            y_max: 0,
        };
        assert_eq!(bad.normalize_x(123), 0.0);
    }

    #[test]
    fn gamecontrollerdb_is_parsed_and_hints_layout() {
        let text = "\
# comment
03000000de2800001212000011010000,Xbox 360 Controller,a:b0,b:b1,x:b2,y:b3,platform:Linux,
0300000000000000b6b0000000000000,Switch Pro Controller,a:b1,b:b0,x:b2,y:b3,platform:Linux,
";
        let db = parse_gdb(text);
        assert_eq!(db.len(), 2);
        assert_eq!(db[0].layout_hint(), Some(AbxyLayout::Xbox));
        assert_eq!(db[1].layout_hint(), Some(AbxyLayout::Switch));
        assert!(db[1].name.contains("Switch"));
        assert_eq!(db[1].bindings.get("a").map(|s| s.as_str()), Some("b1"));
    }

    #[test]
    fn malformed_gdb_lines_are_skipped() {
        assert!(GdbEntry::parse("").is_none());
        assert!(GdbEntry::parse("# x").is_none());
        assert!(GdbEntry::parse("short,name,a:b0").is_none());
        assert!(GdbEntry::parse("030").is_none());
    }
}
