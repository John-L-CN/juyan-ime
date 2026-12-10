//! 纯数学响应式几何：**只画花瓣轮盘**，尽量少占屏幕。
//!
//! * 全部尺寸以轮盘外径 `D` 为基准（`D = outer_ratio · U`，`U = min(W, H)`），无硬编码像素；
//! * 窗口默认 `fit = wheel`：窗口尺寸 = 轮盘 + 顶部候选行 + 内边距，底部/居中停靠，
//!   因此**不会盖住屏幕中上部的输入框**；
//! * 8 瓣沿圆周排布，`petal_r = 0.2767 · outer_r` 是不互相压字的最大值；
//! * 低分屏（`H ≤ 480`）关闭发光、整数像素对齐。

use crate::config::WheelConfig;
use crate::input::abxy::Slot;
use crate::pinyin_table::Lobe;

/// 花瓣数量（单轮盘 8 方向）。
pub const PETAL_COUNT: usize = 8;

/// 屏幕旋转。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Rotation {
    #[default]
    R0,
    R90,
    R180,
    R270,
}

impl Rotation {
    pub fn deg(self) -> u16 {
        match self {
            Rotation::R0 => 0,
            Rotation::R90 => 90,
            Rotation::R180 => 180,
            Rotation::R270 => 270,
        }
    }

    pub fn parse(deg: u16) -> Option<Rotation> {
        match deg {
            0 => Some(Rotation::R0),
            90 => Some(Rotation::R90),
            180 => Some(Rotation::R180),
            270 => Some(Rotation::R270),
            _ => None,
        }
    }

    pub fn swaps_axes(self) -> bool {
        matches!(self, Rotation::R90 | Rotation::R270)
    }
}

/// 窗口停靠位置（`fit = wheel` 时决定窗口贴哪条边）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Anchor {
    /// 贴屏幕底部居中（默认：输入框通常在顶部/中部，不会被挡）
    #[default]
    Bottom,
    Center,
    Top,
}

impl Anchor {
    pub fn parse(s: &str) -> Option<Anchor> {
        match s.trim().to_ascii_lowercase().as_str() {
            "bottom" | "down" => Some(Anchor::Bottom),
            "center" | "middle" => Some(Anchor::Center),
            "top" | "up" => Some(Anchor::Top),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Anchor::Bottom => "bottom",
            Anchor::Center => "center",
            Anchor::Top => "top",
        }
    }
}

/// 清晰度档位：低分屏关闭发光、纯色块、整数像素。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    Full,
    LowRes,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Point { x, y }
    }
    pub fn dist(self, other: Point) -> f32 {
        ((self.x - other.x).powi(2) + (self.y - other.y).powi(2)).sqrt()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Rect { x, y, w, h }
    }
    pub fn right(self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }
    pub fn center(self) -> Point {
        Point::new(self.x + self.w * 0.5, self.y + self.h * 0.5)
    }
    pub fn contains(self, p: Point) -> bool {
        p.x >= self.x && p.x <= self.right() && p.y >= self.y && p.y <= self.bottom()
    }
    pub fn snap(self) -> Rect {
        Rect::new(
            self.x.round(),
            self.y.round(),
            self.w.round().max(1.0),
            self.h.round().max(1.0),
        )
    }
}

/// 花瓣内的一格（十字四格之一）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellGeom {
    pub slot: Slot,
    pub rect: Rect,
    pub center: Point,
}

/// 一个花瓣（8 方向之一）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PetalGeom {
    pub lobe: Lobe,
    pub center: Point,
    pub r: f32,
    pub cells: [CellGeom; 4],
    pub angle_deg: f32,
}

impl PetalGeom {
    pub fn cell(&self, slot: Slot) -> CellGeom {
        self.cells[slot.index()]
    }
}

/// 轮盘几何。
#[derive(Clone, Debug, PartialEq)]
pub struct WheelGeom {
    pub center: Point,
    pub outer_r: f32,
    pub hub_r: f32,
    pub ring_r: f32,
    pub petals: [PetalGeom; PETAL_COUNT],
}

impl WheelGeom {
    pub fn petal(&self, lobe: Lobe) -> &PetalGeom {
        &self.petals[lobe.index()]
    }
}

/// 布局结果：只有轮盘 + 顶部候选行。
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub logical_w: u32,
    pub logical_h: u32,
    pub rotation: Rotation,
    /// 画布短边（`fit=wheel` 时是窗口短边）。
    pub short: f32,
    pub quality: Quality,
    pub anchor: Anchor,
    pub wheel: WheelGeom,
    /// 候选行（轮盘上方，单行；无候选时渲染层不画）。
    pub candidates: Rect,
    /// 全部可见内容的外接框（含内边距），`fit=wheel` 时即整块画布。
    pub content: Rect,
}

impl Layout {
    /// 轮盘外径：`outer_ratio · U`。
    pub fn wheel_diameter(
        screen_w: u32,
        screen_h: u32,
        rotation: Rotation,
        cfg: &WheelConfig,
    ) -> f32 {
        let (lw, lh) = if rotation.swaps_axes() {
            (screen_h.max(1), screen_w.max(1))
        } else {
            (screen_w.max(1), screen_h.max(1))
        };
        (cfg.outer_ratio * lw.min(lh) as f32).max(64.0)
    }

    /// `fit = wheel` 时的窗口尺寸（轮盘 + 候选行 + 内边距）。
    pub fn fitted_size(
        screen_w: u32,
        screen_h: u32,
        rotation: Rotation,
        cfg: &WheelConfig,
    ) -> (u32, u32) {
        let d = Self::wheel_diameter(screen_w, screen_h, rotation, cfg);
        let pad = (0.11 * d).max(12.0);
        let cand_h = (0.095 * d).max(16.0);
        let gap = (0.02 * d).max(4.0);
        let w = d + 2.0 * pad;
        let h = d + 2.0 * pad + cand_h + gap;
        ((w.ceil() as u32).max(64), (h.ceil() as u32).max(64))
    }

    /// 全屏画布布局（`fit = screen`）：轮盘按 `anchor` 摆放。
    pub fn compute(
        screen_w: u32,
        screen_h: u32,
        rotation: Rotation,
        cfg: &WheelConfig,
        anchor: Anchor,
    ) -> Layout {
        let d = Self::wheel_diameter(screen_w, screen_h, rotation, cfg);
        Self::build(screen_w, screen_h, rotation, cfg, d, anchor, screen_h)
    }

    /// 小窗布局（`fit = wheel`）：画布即窗口，轮盘居中于候选行下方。
    pub fn fitted(
        window_w: u32,
        window_h: u32,
        rotation: Rotation,
        cfg: &WheelConfig,
        diameter: f32,
        screen_h: u32,
    ) -> Layout {
        Self::build(
            window_w,
            window_h,
            rotation,
            cfg,
            diameter,
            Anchor::Bottom,
            screen_h,
        )
    }

    fn build(
        canvas_w: u32,
        canvas_h: u32,
        rotation: Rotation,
        cfg: &WheelConfig,
        diameter: f32,
        anchor: Anchor,
        screen_h: u32,
    ) -> Layout {
        let (cw, ch) = if rotation.swaps_axes() {
            (canvas_h.max(1), canvas_w.max(1))
        } else {
            (canvas_w.max(1), canvas_h.max(1))
        };
        let fw = cw as f32;
        let fh = ch as f32;
        let u = fw.min(fh);
        let quality = if screen_h <= 480 {
            Quality::LowRes
        } else {
            Quality::Full
        };

        let d = diameter.max(48.0);
        let outer_r = d * 0.5;
        let pad = (0.11 * d).max(12.0);
        let cand_h = (0.095 * d).max(16.0);
        let gap = (0.02 * d).max(4.0);

        // 轮盘中心
        let center_y = match anchor {
            Anchor::Bottom => fh - pad - outer_r,
            Anchor::Center => fh * 0.5,
            Anchor::Top => pad + cand_h + gap + outer_r,
        }
        .clamp(outer_r + pad, (fh - outer_r - pad).max(outer_r + pad));
        let center = Point::new(fw * 0.5, center_y);

        // 中心圆直径 = hub_ratio · D
        let hub_r = (0.5 * cfg.hub_ratio * d).clamp(4.0, outer_r * 0.45);
        // 8 瓣不重叠上限：petal_r ≤ 0.2767 · outer_r
        let petal_r = (0.2767 * outer_r).max(6.0);
        let ring_r = (outer_r - petal_r).max(hub_r + petal_r * 0.15);

        // 格子在花瓣内成十字：四角必须落在花瓣圆内
        let cell_w = (cfg.cell_w_ratio * petal_r).max(12.0);
        let cell_h = (cfg.cell_h_ratio * petal_r).max(8.0);
        let cell_off = (cfg.cell_offset_ratio * petal_r)
            .min(petal_r * 0.92 - cell_w * 0.5)
            .max(cell_h * 0.60);

        let mut petals = [PetalGeom {
            lobe: Lobe::N,
            center: Point::new(0.0, 0.0),
            r: petal_r,
            cells: [CellGeom {
                slot: Slot::Top,
                rect: Rect::default(),
                center: Point::default(),
            }; 4],
            angle_deg: 0.0,
        }; PETAL_COUNT];

        for lobe in Lobe::ALL {
            let ang = lobe.angle_deg();
            let rad = ang.to_radians();
            let pc = Point::new(center.x + rad.sin() * ring_r, center.y - rad.cos() * ring_r);
            let mut cells = [CellGeom {
                slot: Slot::Top,
                rect: Rect::default(),
                center: Point::default(),
            }; 4];
            for slot in Slot::ALL {
                let (dx, dy) = match slot {
                    Slot::Top => (0.0, -cell_off),
                    Slot::Left => (-cell_off, 0.0),
                    Slot::Right => (cell_off, 0.0),
                    Slot::Bottom => (0.0, cell_off),
                };
                let c = Point::new(pc.x + dx, pc.y + dy);
                let mut rect = Rect::new(c.x - cell_w * 0.5, c.y - cell_h * 0.5, cell_w, cell_h);
                if quality == Quality::LowRes {
                    rect = rect.snap();
                }
                if let Some(target) = cells.get_mut(slot.index()) {
                    *target = CellGeom {
                        slot,
                        rect,
                        center: rect.center(),
                    };
                }
            }
            if let Some(target) = petals.get_mut(lobe.index()) {
                *target = PetalGeom {
                    lobe,
                    center: pc,
                    r: petal_r,
                    cells,
                    angle_deg: ang,
                };
            }
        }

        let wheel = WheelGeom {
            center,
            outer_r,
            hub_r,
            ring_r,
            petals,
        };

        // 候选行：轮盘正上方，单行
        let cand_w = (d * 0.94).min(fw - 2.0 * pad).max(40.0);
        let cand_y = (center.y - outer_r - gap - cand_h).max(pad * 0.5);
        let candidates = Rect::new(center.x - cand_w * 0.5, cand_y, cand_w, cand_h);

        let content = Rect::new(
            (center.x - outer_r - pad).max(0.0),
            (candidates.y - pad * 0.4).max(0.0),
            (d + 2.0 * pad).min(fw),
            (center.y + outer_r + pad - (candidates.y - pad * 0.4)).min(fh),
        );

        Layout {
            logical_w: cw,
            logical_h: ch,
            rotation,
            short: u,
            quality,
            anchor,
            wheel,
            candidates,
            content,
        }
    }

    pub fn glow_enabled(&self, cfg: &WheelConfig) -> bool {
        cfg.glow && self.quality == Quality::Full
    }

    /// 命中测试：画面坐标 → (花瓣, 格)。
    pub fn hit_test(&self, p: Point) -> Option<(Lobe, Option<Slot>)> {
        for petal in self.wheel.petals.iter() {
            for cell in petal.cells.iter() {
                if cell.rect.contains(p) {
                    return Some((petal.lobe, Some(cell.slot)));
                }
            }
        }
        for petal in self.wheel.petals.iter() {
            if petal.center.dist(p) <= petal.r {
                return Some((petal.lobe, None));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> WheelConfig {
        WheelConfig::default()
    }

    fn layout(w: u32, h: u32) -> Layout {
        Layout::compute(w, h, Rotation::R0, &cfg(), Anchor::Bottom)
    }

    fn panels() -> Vec<(u32, u32)> {
        vec![(640, 480), (720, 720), (1280, 720), (1280, 800), (960, 544)]
    }

    #[test]
    fn wheel_diameter_follows_short_side() {
        for (w, h) in panels() {
            let l = layout(w, h);
            let expect = 0.60 * w.min(h) as f32;
            assert!(
                (l.wheel.outer_r * 2.0 - expect).abs() < 1.0,
                "{w}x{h}: {} vs {expect}",
                l.wheel.outer_r * 2.0
            );
        }
    }

    #[test]
    fn low_res_triggers_at_480_and_glow_is_off() {
        assert_eq!(layout(640, 480).quality, Quality::LowRes);
        assert!(!layout(640, 480).glow_enabled(&cfg()));
        assert_eq!(layout(720, 720).quality, Quality::Full);
        assert!(layout(1280, 720).glow_enabled(&cfg()));
    }

    #[test]
    fn eight_petals_four_cells_each() {
        for (w, h) in panels() {
            let l = layout(w, h);
            assert_eq!(l.wheel.petals.len(), PETAL_COUNT);
            for petal in l.wheel.petals.iter() {
                for (i, cell) in petal.cells.iter().enumerate() {
                    assert_eq!(cell.slot, Slot::ALL[i]);
                    assert!(cell.rect.w > 8.0 && cell.rect.h > 5.0);
                }
                assert!(petal.cell(Slot::Top).center.y < petal.cell(Slot::Bottom).center.y);
                assert!(petal.cell(Slot::Left).center.x < petal.cell(Slot::Right).center.x);
            }
        }
    }

    #[test]
    fn neighbor_petals_do_not_crush_each_other() {
        for (w, h) in panels() {
            let l = layout(w, h);
            for i in 0..PETAL_COUNT {
                let a = l.wheel.petals[i].center;
                let b = l.wheel.petals[(i + 1) % PETAL_COUNT].center;
                assert!(
                    a.dist(b) >= l.wheel.petals[i].r * 1.92,
                    "{w}x{h} 相邻花瓣过近"
                );
            }
        }
    }

    #[test]
    fn cells_stay_inside_their_petal() {
        for (w, h) in panels() {
            let l = layout(w, h);
            for petal in l.wheel.petals.iter() {
                for cell in petal.cells.iter() {
                    for (cx, cy) in [
                        (cell.rect.x, cell.rect.y),
                        (cell.rect.right(), cell.rect.y),
                        (cell.rect.x, cell.rect.bottom()),
                        (cell.rect.right(), cell.rect.bottom()),
                    ] {
                        let d = petal.center.dist(Point::new(cx, cy));
                        assert!(d <= petal.r + 0.5, "{w}x{h} 格子溢出花瓣 d={d:.1}");
                    }
                }
            }
        }
    }

    #[test]
    fn everything_stays_inside_the_canvas() {
        for (w, h) in panels() {
            let l = layout(w, h);
            for petal in l.wheel.petals.iter() {
                for cell in petal.cells.iter() {
                    assert!(cell.rect.x >= 0.0 && cell.rect.y >= 0.0);
                    assert!(cell.rect.right() <= w as f32 && cell.rect.bottom() <= h as f32);
                }
            }
            assert!(l.wheel.center.y + l.wheel.outer_r <= h as f32);
            assert!(l.wheel.center.y - l.wheel.outer_r >= 0.0);
        }
    }

    #[test]
    fn anchor_moves_the_wheel_without_leaving_canvas() {
        for anchor in [Anchor::Bottom, Anchor::Center, Anchor::Top] {
            let l = Layout::compute(1280, 720, Rotation::R0, &cfg(), anchor);
            assert!(l.wheel.center.y + l.wheel.outer_r <= 720.0);
            assert!(l.wheel.center.y - l.wheel.outer_r >= 0.0);
            assert!(l.candidates.bottom() <= l.wheel.center.y - l.wheel.outer_r + 0.5);
        }
        let bottom = Layout::compute(1280, 720, Rotation::R0, &cfg(), Anchor::Bottom);
        let top = Layout::compute(1280, 720, Rotation::R0, &cfg(), Anchor::Top);
        assert!(bottom.wheel.center.y > top.wheel.center.y);
    }

    #[test]
    fn fitted_window_only_covers_the_wheel() {
        for (w, h) in panels() {
            let (ww, wh) = Layout::fitted_size(w, h, Rotation::R0, &cfg());
            // 远小于全屏
            assert!(ww < w && wh < h, "{w}x{h} 窗口 {ww}x{wh} 未收敛");
            let d = Layout::wheel_diameter(w, h, Rotation::R0, &cfg());
            let l = Layout::fitted(ww, wh, Rotation::R0, &cfg(), d, h);
            assert!((l.wheel.outer_r * 2.0 - d).abs() < 1.5);
            // 轮盘 + 候选行都在窗口内
            for petal in l.wheel.petals.iter() {
                for cell in petal.cells.iter() {
                    assert!(cell.rect.x >= 0.0 && cell.rect.right() <= ww as f32);
                    assert!(cell.rect.y >= 0.0 && cell.rect.bottom() <= wh as f32);
                }
            }
            assert!(l.candidates.y >= 0.0);
        }
    }

    #[test]
    fn rotation_swaps_logical_axes() {
        let l = Layout::compute(1280, 720, Rotation::R90, &cfg(), Anchor::Bottom);
        assert_eq!(l.logical_w, 720);
        assert_eq!(l.logical_h, 1280);
        let l0 = Layout::compute(1280, 720, Rotation::R0, &cfg(), Anchor::Bottom);
        assert_eq!(l0.logical_w, 1280);
        assert_eq!(l0.logical_h, 720);
    }

    #[test]
    fn hit_test_round_trips_cell_centers() {
        let l = layout(1280, 720);
        for petal in l.wheel.petals.iter() {
            for cell in petal.cells.iter() {
                assert_eq!(l.hit_test(cell.center), Some((petal.lobe, Some(cell.slot))));
            }
        }
    }

    #[test]
    fn tiny_screens_degrade_gracefully() {
        let l = layout(320, 240);
        assert!(l.wheel.outer_r >= 30.0);
        assert_eq!(l.quality, Quality::LowRes);
        let (ww, wh) = Layout::fitted_size(320, 240, Rotation::R0, &cfg());
        assert!(ww >= 64 && wh >= 64);
    }
}
