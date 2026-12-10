//! 纯数学响应式几何：以短边 `U = min(W, H)` 为唯一基准，无任何硬编码像素。
//!
//! * 轮盘外径 `0.72 * U`、中心圆直径 `0.20 * U`、字号与间距全部按 `U` 推导；
//! * 双断点：`W / H >= 1.5` 宽屏（顶部输入框与候选词左右并排）/ 其它方屏紧凑两行堆叠；
//! * 低分屏 `H <= 480`：启用整数像素对齐与高对比纯色块（关闭发光由渲染层执行）；
//! * `rotation = 0 | 90 | 180 | 270`：逻辑画布随旋转交换宽高，渲染层负责像素旋转。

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

    /// 90 / 270 度会交换逻辑宽高。
    pub fn swaps_axes(self) -> bool {
        matches!(self, Rotation::R90 | Rotation::R270)
    }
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
    pub fn offset(self, dx: f32, dy: f32) -> Point {
        Point::new(self.x + dx, self.y + dy)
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
    pub fn inset(self, dx: f32) -> Rect {
        Rect::new(
            self.x + dx,
            self.y + dx * 0.5,
            self.w - dx * 2.0,
            self.h - dx,
        )
    }
    pub fn contains(self, p: Point) -> bool {
        p.x >= self.x && p.x <= self.right() && p.y >= self.y && p.y <= self.bottom()
    }
    pub fn overlaps(self, other: Rect) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }
    /// 低分屏整数像素对齐。
    pub fn snap(self) -> Rect {
        Rect::new(
            self.x.round(),
            self.y.round(),
            self.w.round().max(1.0),
            self.h.round().max(1.0),
        )
    }
}

/// 断点：宽屏 / 紧凑。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breakpoint {
    /// `W / H >= 1.5`：顶部输入框与候选词左右并排。
    Wide,
    /// 方屏 / 4:3：顶部两行紧凑堆叠。
    Compact,
}

/// 清晰度档位：低分屏关闭发光、纯色块、整数像素。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    Full,
    LowRes,
}

/// 花瓣内的一格（十字四格之一）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellGeom {
    pub slot: Slot,
    pub rect: Rect,
    pub center: Point,
}

impl CellGeom {
    pub fn font_size(self, u: f32) -> f32 {
        (self.rect.h * 0.56).max((u * 0.020).max(8.0))
    }
}

/// 一个花瓣（8 方向之一）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PetalGeom {
    pub lobe: Lobe,
    pub center: Point,
    pub r: f32,
    pub cells: [CellGeom; 4],
    /// 花瓣中心角（度，N = 0 顺时针）。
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

/// 顶部区域（输入框 + 候选词）。
#[derive(Clone, Debug, PartialEq)]
pub struct TopBarGeom {
    pub input: Rect,
    pub candidate: Rect,
    pub stacked: bool,
    pub font: f32,
    pub candidate_font: f32,
}

/// 底部按键提示。
#[derive(Clone, Debug, PartialEq)]
pub struct FooterGeom {
    pub rect: Rect,
    pub compact: bool,
    pub font: f32,
}

/// 完整布局结果。
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// 逻辑画布宽（已按旋转交换）。
    pub logical_w: u32,
    pub logical_h: u32,
    pub rotation: Rotation,
    /// 短边基准 `U`。
    pub short: f32,
    pub breakpoint: Breakpoint,
    pub quality: Quality,
    pub top: TopBarGeom,
    pub wheel: WheelGeom,
    pub footer: FooterGeom,
}

impl Layout {
    /// 计算布局。`cfg` 提供相对比例（默认即规格值）。
    pub fn compute(screen_w: u32, screen_h: u32, rotation: Rotation, cfg: &WheelConfig) -> Layout {
        let (lw, lh) = if rotation.swaps_axes() {
            (screen_h.max(1), screen_w.max(1))
        } else {
            (screen_w.max(1), screen_h.max(1))
        };
        let fw = lw as f32;
        let fh = lh as f32;
        let u = fw.min(fh);

        let breakpoint = if fw / fh >= 1.5 {
            Breakpoint::Wide
        } else {
            Breakpoint::Compact
        };
        let quality = if lh <= 480 {
            Quality::LowRes
        } else {
            Quality::Full
        };
        let airborne = quality == Quality::LowRes;

        let margin = (0.030 * u).max(6.0);
        let gap = (0.016 * u).max(4.0);

        // ── 顶部区域 ──
        let input_h = match (breakpoint, quality) {
            (Breakpoint::Wide, Quality::Full) => 0.115 * u,
            (Breakpoint::Wide, Quality::LowRes) => 0.095 * u,
            (Breakpoint::Compact, Quality::Full) => 0.095 * u,
            (Breakpoint::Compact, Quality::LowRes) => 0.082 * u,
        };
        let cand_h = match (breakpoint, quality) {
            (Breakpoint::Wide, _) => input_h,
            (Breakpoint::Compact, Quality::Full) => 0.085 * u,
            (Breakpoint::Compact, Quality::LowRes) => 0.072 * u,
        };

        let (input, candidate, stacked) = match breakpoint {
            Breakpoint::Wide => {
                let input_w = (fw * 0.44).min(fw - 2.0 * margin - 4.0 * gap);
                let input = Rect::new(margin, margin, input_w, input_h);
                let cand_x = input.right() + gap * 2.0;
                let cand_w = (fw - margin - cand_x).max(fw * 0.25);
                let candidate = Rect::new(cand_x, margin, cand_w, cand_h);
                (input, candidate, false)
            }
            Breakpoint::Compact => {
                let w = fw - 2.0 * margin;
                let input = Rect::new(margin, margin, w, input_h);
                let candidate = Rect::new(margin, input.bottom() + gap, w, cand_h);
                (input, candidate, true)
            }
        };

        let top_bottom = if stacked {
            candidate.bottom()
        } else {
            input.bottom().max(candidate.bottom())
        };

        // ── 底部按键提示 ──
        let footer_h = match (breakpoint, quality) {
            (_, Quality::LowRes) => (0.062 * u).max(18.0),
            (Breakpoint::Compact, Quality::Full) => (0.070 * u).max(22.0),
            (Breakpoint::Wide, Quality::Full) => (0.072 * u).max(22.0),
        };
        let footer = FooterGeom {
            rect: Rect::new(margin, fh - margin - footer_h, fw - 2.0 * margin, footer_h),
            compact: quality == Quality::LowRes || breakpoint == Breakpoint::Compact,
            font: (footer_h * 0.46).max(8.0),
        };

        // ── 轮盘 ──
        let area_top = top_bottom + gap * 1.5;
        let area_bottom = footer.rect.y - gap * 1.5;
        let area_h = (area_bottom - area_top).max(u * 0.30);
        let area_w = fw - 2.0 * margin;
        let outer_r = (0.5 * cfg.outer_ratio * u)
            .min(area_h * 0.5)
            .min(area_w * 0.5)
            .max(8.0);
        let center = Point::new(fw * 0.5, area_top + area_h * 0.5);
        let hub_r = (0.5 * cfg.hub_ratio * u).min(outer_r * 0.42).max(4.0);
        // 8 个圆瓣沿圆周排布：圆瓣半径取 0.098·U，则相邻圆心距需 ≥ 2r 才不互相压字。
        // 花瓣外缘仍然贴住 0.36·U 的轮盘外径，所以圆心环半径 = 外半径 − 花瓣半径。
        // 相邻圆心距 = 2·ring_r·sin(22.5°) ≥ 2·petal_r  →  petal_r ≤ 0.2767·outer_r
        let petal_r = (0.098 * u).min(outer_r * 0.2767).max(4.0);
        let ring_r = (outer_r - petal_r).max(hub_r + petal_r * 0.20);

        // 格子必须完整落在花瓣圆内：最远角点 = offset + 半格宽 ≤ 0.92·petal_r
        let cell_w = (cfg.cell_w_ratio * u).min(petal_r * 1.50).max(10.0);
        let cell_h = (cfg.cell_h_ratio * u).min(petal_r * 0.86).max(7.0);
        let cell_off = (cfg.cell_offset_ratio * u)
            .min(petal_r * 0.92 - cell_w * 0.5)
            .max(cell_h * 0.62);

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
                if airborne {
                    rect = rect.snap();
                }
                if let Some(slot_ref) = cells.get_mut(slot.index()) {
                    *slot_ref = CellGeom {
                        slot,
                        rect,
                        center: Point::new(rect.center().x, rect.center().y),
                    };
                }
            }
            if let Some(slot_ref) = petals.get_mut(lobe.index()) {
                *slot_ref = PetalGeom {
                    lobe,
                    center: pc,
                    r: petal_r,
                    cells,
                    angle_deg: ang,
                };
            }
        }

        let font = match quality {
            Quality::Full => (input.h * 0.46).max(12.0),
            Quality::LowRes => (input.h * 0.50).max(10.0),
        };
        let candidate_font = match quality {
            Quality::Full => (candidate.h * 0.44).max(11.0),
            Quality::LowRes => (candidate.h * 0.48).max(9.0),
        };

        Layout {
            logical_w: lw,
            logical_h: lh,
            rotation,
            short: u,
            breakpoint,
            quality,
            top: TopBarGeom {
                input: if airborne { input.snap() } else { input },
                candidate: if airborne {
                    candidate.snap()
                } else {
                    candidate
                },
                stacked,
                font,
                candidate_font,
            },
            wheel: WheelGeom {
                center,
                outer_r,
                hub_r,
                ring_r,
                petals,
            },
            footer,
        }
    }

    /// 是否为低分清晰模式（关闭模糊发光）。
    pub fn glow_enabled(&self, cfg: &WheelConfig) -> bool {
        cfg.glow && self.quality == Quality::Full
    }

    /// 命中测试：画面坐标 → (花瓣, 格)；用于触摸/鼠标调试。
    pub fn hit_test(&self, p: Point) -> Option<(Lobe, Option<Slot>)> {
        // 先看格
        for petal in self.wheel.petals.iter() {
            for cell in petal.cells.iter() {
                if cell.rect.contains(p) {
                    return Some((petal.lobe, Some(cell.slot)));
                }
            }
        }
        // 再看花瓣本体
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

    fn layout(w: u32, h: u32) -> Layout {
        Layout::compute(w, h, Rotation::R0, &WheelConfig::default())
    }

    fn panel_sizes() -> Vec<(u32, u32)> {
        vec![(640, 480), (720, 720), (1280, 720), (1280, 800), (960, 544)]
    }

    #[test]
    fn short_side_is_the_only_scale_base() {
        for (w, h) in panel_sizes() {
            let l = layout(w, h);
            assert_eq!(l.short, w.min(h) as f32);
            let u = l.short;
            assert!((l.wheel.outer_r * 2.0 - 0.72 * u).abs() <= 1.0 || l.wheel.outer_r < 0.36 * u);
            assert!((l.wheel.hub_r * 2.0 - 0.20 * u).abs() <= 1.0 || l.wheel.hub_r < 0.10 * u);
        }
    }

    #[test]
    fn breakpoints_follow_spec() {
        assert_eq!(layout(1280, 720).breakpoint, Breakpoint::Wide);
        assert_eq!(layout(1280, 800).breakpoint, Breakpoint::Wide);
        assert_eq!(layout(640, 480).breakpoint, Breakpoint::Compact);
        assert_eq!(layout(720, 720).breakpoint, Breakpoint::Compact);
        assert!(!layout(1280, 720).top.stacked);
        assert!(layout(640, 480).top.stacked);
    }

    #[test]
    fn low_res_mode_triggers_at_480() {
        assert_eq!(layout(640, 480).quality, Quality::LowRes);
        assert_eq!(layout(854, 480).quality, Quality::LowRes);
        assert_eq!(layout(720, 720).quality, Quality::Full);
        assert_eq!(layout(1280, 720).quality, Quality::Full);
        assert!(!layout(640, 480).glow_enabled(&WheelConfig::default()));
        assert!(layout(1280, 720).glow_enabled(&WheelConfig::default()));
    }

    #[test]
    fn eight_petals_with_four_cells_each() {
        for (w, h) in panel_sizes() {
            let l = layout(w, h);
            assert_eq!(l.wheel.petals.len(), PETAL_COUNT);
            assert_eq!(l.wheel.petals[0].lobe, Lobe::N);
            assert_eq!(l.wheel.petals[7].lobe, Lobe::NW);
            for petal in l.wheel.petals.iter() {
                for (i, cell) in petal.cells.iter().enumerate() {
                    assert_eq!(cell.slot, Slot::ALL[i]);
                    assert!(cell.rect.w > 6.0 && cell.rect.h > 4.0);
                }
                // 十字方位：上格在上、下格在下、左格在左、右格在右
                assert!(petal.cell(Slot::Top).center.y < petal.cell(Slot::Bottom).center.y);
                assert!(petal.cell(Slot::Left).center.x < petal.cell(Slot::Right).center.x);
            }
        }
    }

    #[test]
    fn everything_stays_inside_the_screen() {
        for (w, h) in panel_sizes() {
            let l = layout(w, h);
            let screen = Rect::new(0.0, 0.0, w as f32, h as f32);
            assert!(screen.contains(l.top.input.center()));
            assert!(screen.contains(l.top.candidate.center()));
            assert!(screen.contains(l.footer.rect.center()));
            for petal in l.wheel.petals.iter() {
                for cell in petal.cells.iter() {
                    assert!(
                        cell.rect.x >= 0.0
                            && cell.rect.y >= 0.0
                            && cell.rect.right() <= w as f32
                            && cell.rect.bottom() <= h as f32,
                        "{w}x{h} 越界: {cell:?}"
                    );
                }
            }
            // 轮盘不能侵入顶部 / 底部
            let wheel_top = l.wheel.center.y - l.wheel.outer_r;
            let wheel_bottom = l.wheel.center.y + l.wheel.outer_r;
            assert!(
                wheel_top >= l.top.input.bottom() - 1.0,
                "{w}x{h} 轮盘压到输入框"
            );
            assert!(
                wheel_bottom <= l.footer.rect.y + 1.0,
                "{w}x{h} 轮盘压到底栏"
            );
        }
    }

    #[test]
    fn neighbor_petals_do_not_crush_each_other() {
        for (w, h) in panel_sizes() {
            let l = layout(w, h);
            for i in 0..PETAL_COUNT {
                let a = l.wheel.petals[i].center;
                let b = l.wheel.petals[(i + 1) % PETAL_COUNT].center;
                let d = a.dist(b);
                assert!(
                    d >= l.wheel.petals[i].r * 1.92,
                    "{w}x{h} 相邻花瓣过近: d={d:.1} r={:.1}",
                    l.wheel.petals[i].r
                );
            }
        }
    }

    #[test]
    fn cells_stay_inside_their_petal() {
        for (w, h) in panel_sizes() {
            let l = layout(w, h);
            for petal in l.wheel.petals.iter() {
                for cell in petal.cells.iter() {
                    // 四角都要落在花瓣圆内
                    for (cx, cy) in [
                        (cell.rect.x, cell.rect.y),
                        (cell.rect.right(), cell.rect.y),
                        (cell.rect.x, cell.rect.bottom()),
                        (cell.rect.right(), cell.rect.bottom()),
                    ] {
                        let d = petal.center.dist(Point::new(cx, cy));
                        assert!(
                            d <= petal.r + 0.5,
                            "{w}x{h} 格子溢出花瓣: d={d:.1} r={:.1}",
                            petal.r
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn top_bar_regions_do_not_overlap() {
        for (w, h) in panel_sizes() {
            let l = layout(w, h);
            assert!(!l.top.input.overlaps(l.top.candidate), "{w}x{h}");
            assert!(l.top.input.w > 0.0 && l.top.candidate.w > 0.0);
            if l.top.stacked {
                assert!(l.top.candidate.y > l.top.input.y);
            } else {
                assert!((l.top.candidate.y - l.top.input.y).abs() < 0.01);
            }
        }
    }

    #[test]
    fn rotation_swaps_logical_axes() {
        let l = Layout::compute(1280, 720, Rotation::R90, &WheelConfig::default());
        assert_eq!(l.logical_w, 720);
        assert_eq!(l.logical_h, 1280);
        let l0 = Layout::compute(1280, 720, Rotation::R0, &WheelConfig::default());
        assert_eq!(l0.logical_w, 1280);
        assert_eq!(l0.logical_h, 720);
        assert!(Rotation::R90.swaps_axes());
        assert!(!Rotation::R180.swaps_axes());
    }

    #[test]
    fn hit_test_round_trips_cell_centers() {
        let l = layout(1280, 720);
        for petal in l.wheel.petals.iter() {
            for cell in petal.cells.iter() {
                let hit = l.hit_test(cell.center);
                assert_eq!(hit, Some((petal.lobe, Some(cell.slot))));
            }
        }
    }

    #[test]
    fn tiny_screens_degrade_gracefully() {
        // 极端小屏（例如 320×240 缩略图）不 panic 且几何有效
        let l = layout(320, 240);
        assert!(l.wheel.outer_r >= 8.0);
        assert!(l.wheel.hub_r >= 4.0);
        assert_eq!(l.quality, Quality::LowRes);
    }
}
