//! 渲染层：**只画花瓣轮盘**的小窗叠加层。
//!
//! * 选型：`tiny-skia` 软件光栅 + `ab_glyph` 覆盖率文字 + `softbuffer` 呈现（零 GPU 依赖，
//!   桌面与 KMSDRM 共用同一份 `render()`）；
//! * 画面只有：轮盘（8 花瓣 + 中心圆）+ 顶部单行候选 + 极简提示，**没有输入框/状态栏/底栏**，
//!   左右两侧完全留空；
//! * 低不透明度：所有填充/描边按 `wheel.opacity` 缩放，文字单独保底可读性；
//! * 窗口默认 `fit = wheel`（只包住轮盘），底部停靠，因此不会盖住屏幕中上部的输入框；
//! * 透明说明：`softbuffer` 的缓冲格式是 XRGB（无 alpha 通道），所以逐像素真透明需要
//!   ARGB 后端（`wl_shm` ARGB8888 + layer-shell）；当前用「小窗 + 低不透明度 + 深色玻璃底」
//!   达到"不挡输入框"的效果，`window.transparent` 会同时向合成器请求透明属性。

use std::path::Path;

use anyhow::{Context, Result};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};

use crate::config::{FontConfig, WheelConfig};
use crate::layout::{Layout, Point, Quality, Rect, Rotation};
use crate::state::{CellState, CellView, ImeState, Mode};

/// 深色玻璃主题；`opacity` 越小越不挡背后的内容。
#[derive(Clone, Debug)]
pub struct Theme {
    pub opacity: f32,
    pub glow: bool,
}

impl Theme {
    pub fn new(quality: Quality, opacity: f32) -> Self {
        Theme {
            opacity: opacity.clamp(0.2, 1.0),
            glow: quality == Quality::Full,
        }
    }

    /// 填充色：给定 RGB 与"满不透明度"下的 alpha。
    fn fill(&self, rgb: (u8, u8, u8), alpha: f32) -> Color {
        let a = (alpha * self.opacity).clamp(0.0, 1.0);
        Color::from_rgba8(rgb.0, rgb.1, rgb.2, (a * 255.0).round() as u8)
    }

    /// 文字色：不随 opacity 线性衰减，保证可读性下限。
    fn text(&self, rgb: (u8, u8, u8), alpha: f32) -> Color {
        let a = (alpha * (0.55 + 0.45 * self.opacity)).clamp(0.0, 1.0);
        Color::from_rgba8(rgb.0, rgb.1, rgb.2, (a * 255.0).round() as u8)
    }

    pub fn bg(&self) -> Color {
        self.fill((8, 11, 16), 0.94)
    }
    pub fn panel_edge(&self) -> Color {
        self.fill((255, 255, 255), 0.10)
    }
    pub fn petal(&self) -> Color {
        // 深色底 + 高 alpha：白色背景下也能看清轮廓与文字
        self.fill((10, 14, 20), 0.88)
    }

    /// 花瓣外圈投影（白底上区分轮廓的关键）
    pub fn petal_shadow(&self) -> Color {
        self.fill((0, 0, 0), 0.45)
    }
    pub fn petal_active(&self) -> Color {
        self.fill((245, 185, 66), 0.10)
    }
    pub fn hairline(&self) -> Color {
        self.fill((255, 255, 255), 0.26)
    }
    pub fn cell_on(&self) -> Color {
        self.fill((255, 255, 255), 0.10)
    }
    pub fn cell_alias(&self) -> Color {
        self.fill((255, 255, 255), 0.06)
    }
    pub fn cell_off(&self) -> Color {
        self.fill((255, 255, 255), 0.05)
    }
    pub fn accent(&self) -> Color {
        self.fill((245, 185, 66), 0.95)
    }
    pub fn accent_soft(&self) -> Color {
        self.fill((245, 185, 66), 0.22)
    }
    pub fn cyan(&self) -> Color {
        self.fill((55, 224, 255), 0.85)
    }
    pub fn text_primary(&self) -> Color {
        self.text((248, 250, 255), 0.98)
    }
    pub fn text_dim(&self) -> Color {
        self.text((196, 206, 220), 0.88)
    }
    pub fn text_faint(&self) -> Color {
        self.text((168, 180, 196), 0.72)
    }
}

/// 字体栈：优先外部路径，其次系统字体族，最后兜底路径。
pub struct FontStack {
    pub font: ab_glyph::FontArc,
    pub source: String,
}

impl FontStack {
    pub fn load(cfg: &FontConfig) -> Result<Self> {
        if let Some(path) = cfg.path.as_deref() {
            if let Some(stack) = Self::from_path(Path::new(path), 0) {
                return Ok(stack);
            }
            eprintln!("[renderer] 指定字体加载失败：{path}");
        }

        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        for family in &cfg.family {
            let query = fontdb::Query {
                families: &[fontdb::Family::Name(family.as_str())],
                weight: fontdb::Weight::NORMAL,
                style: fontdb::Style::Normal,
                stretch: fontdb::Stretch::Normal,
            };
            if let Some(id) = db.query(&query) {
                if let Some(face) = db.face(id) {
                    let loaded = match &face.source {
                        fontdb::Source::File(path) => Self::from_path(path, face.index),
                        fontdb::Source::Binary(data) => ab_glyph::FontVec::try_from_vec_and_index(
                            data.as_ref().as_ref().to_vec(),
                            face.index,
                        )
                        .ok()
                        .map(|f| FontStack {
                            font: ab_glyph::FontArc::new(f),
                            source: format!("<binary:{family}>"),
                        }),
                        _ => None,
                    };
                    if let Some(f) = loaded {
                        return Ok(f);
                    }
                }
            }
        }
        for path in &cfg.fallback_paths {
            if let Some(stack) = Self::from_path(Path::new(path), 0) {
                return Ok(stack);
            }
        }
        anyhow::bail!("找不到可用字体，请在 config.toml 的 font.path 指定 .ttf/.otf/.ttc 中文字体")
    }

    fn from_path(path: &Path, index: u32) -> Option<FontStack> {
        let data = std::fs::read(path).ok()?;
        let font = ab_glyph::FontVec::try_from_vec_and_index(data, index).ok()?;
        Some(FontStack {
            font: ab_glyph::FontArc::new(font),
            source: path.display().to_string(),
        })
    }

    pub fn measure(&self, size: f32, text: &str) -> f32 {
        use ab_glyph::{Font, ScaleFont};
        let scaled = self.font.as_scaled(ab_glyph::PxScale::from(size.max(1.0)));
        text.chars()
            .map(|c| scaled.h_advance(scaled.glyph_id(c)))
            .sum()
    }
}

/// 主绘制入口：只画轮盘 + 候选行。
pub fn render(state: &ImeState, layout: &Layout, fonts: &FontStack, wcfg: &WheelConfig) -> Pixmap {
    let mut px = Pixmap::new(layout.logical_w, layout.logical_h).expect("pixmap 尺寸非法");
    let theme = Theme::new(layout.quality, wcfg.opacity);

    if !state.visible {
        draw_hidden(&mut px, layout, fonts, &theme);
        return px;
    }

    draw_wheel(&mut px, state, layout, fonts, &theme, wcfg);
    draw_candidates(&mut px, state, layout, fonts, &theme);
    px
}

/// 像素旋转（`rotation = 90 / 180 / 270`）。
pub fn apply_rotation(src: &Pixmap, rotation: Rotation) -> Pixmap {
    if rotation == Rotation::R0 {
        return src.clone();
    }
    let (sw, sh) = (src.width(), src.height());
    let (dw, dh) = if rotation.swaps_axes() {
        (sh, sw)
    } else {
        (sw, sh)
    };
    let mut out = Pixmap::new(dw, dh).expect("pixmap");
    let data = src.data();
    let dst = out.data_mut();
    for y in 0..sh {
        for x in 0..sw {
            let s = ((y * sw + x) * 4) as usize;
            let (nx, ny) = match rotation {
                Rotation::R90 => (sh - 1 - y, x),
                Rotation::R180 => (sw - 1 - x, sh - 1 - y),
                Rotation::R270 => (y, sw - 1 - x),
                Rotation::R0 => (x, y),
            };
            let d = ((ny * dw + nx) * 4) as usize;
            dst[d..d + 4].copy_from_slice(&data[s..s + 4]);
        }
    }
    out
}

/// 把半透明画面压到指定背景上（截图预览用：`softbuffer` 是 XRGB，实际屏幕看到的就是这种合成结果）。
pub fn flatten_over(pixmap: &Pixmap, bg: (u8, u8, u8)) -> Pixmap {
    let mut out = pixmap.clone();
    let data = out.data_mut();
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as f32 / 255.0;
        let inv = 1.0 - a;
        px[0] = (px[0] as f32 + bg.0 as f32 * inv).round().clamp(0.0, 255.0) as u8;
        px[1] = (px[1] as f32 + bg.1 as f32 * inv).round().clamp(0.0, 255.0) as u8;
        px[2] = (px[2] as f32 + bg.2 as f32 * inv).round().clamp(0.0, 255.0) as u8;
        px[3] = 255;
    }
    out
}

/// 导出 PNG（无桌面 / CI / 截图）。
pub fn save_png(pixmap: &Pixmap, path: &Path) -> Result<()> {
    let file = std::fs::File::create(path)
        .with_context(|| format!("创建 PNG 失败: {}", path.display()))?;
    let mut encoder = png::Encoder::new(
        std::io::BufWriter::new(file),
        pixmap.width(),
        pixmap.height(),
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().context("写 PNG header 失败")?;
    writer
        .write_image_data(pixmap.data())
        .context("写 PNG 数据失败")?;
    Ok(())
}

// ───────────────────────── 图元 ─────────────────────────

fn fill_round_rect(px: &mut Pixmap, rect: Rect, radius: f32, color: Color) {
    if let Some(path) = round_rect_path(rect, radius) {
        let paint = Paint {
            shader: tiny_skia::Shader::SolidColor(color),
            anti_alias: true,
            ..Default::default()
        };
        px.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn stroke_round_rect(px: &mut Pixmap, rect: Rect, radius: f32, color: Color, width: f32) {
    if let Some(path) = round_rect_path(rect, radius) {
        let paint = Paint {
            shader: tiny_skia::Shader::SolidColor(color),
            anti_alias: true,
            ..Default::default()
        };
        let stroke = Stroke {
            width: width.max(0.6),
            ..Default::default()
        };
        px.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

fn fill_circle(px: &mut Pixmap, center: Point, r: f32, color: Color) {
    let paint = Paint {
        shader: tiny_skia::Shader::SolidColor(color),
        anti_alias: true,
        ..Default::default()
    };
    if let Some(path) = PathBuilder::from_circle(center.x, center.y, r.max(0.5)) {
        px.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn stroke_circle(px: &mut Pixmap, center: Point, r: f32, color: Color, width: f32) {
    let paint = Paint {
        shader: tiny_skia::Shader::SolidColor(color),
        anti_alias: true,
        ..Default::default()
    };
    let stroke = Stroke {
        width: width.max(0.6),
        ..Default::default()
    };
    if let Some(path) = PathBuilder::from_circle(center.x, center.y, r.max(0.5)) {
        px.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

fn round_rect_path(rect: Rect, radius: f32) -> Option<tiny_skia::Path> {
    let r = radius.max(0.0).min(rect.w * 0.5).min(rect.h * 0.5);
    let mut pb = PathBuilder::new();
    pb.move_to(rect.x + r, rect.y);
    pb.line_to(rect.right() - r, rect.y);
    pb.quad_to(rect.right(), rect.y, rect.right(), rect.y + r);
    pb.line_to(rect.right(), rect.bottom() - r);
    pb.quad_to(rect.right(), rect.bottom(), rect.right() - r, rect.bottom());
    pb.line_to(rect.x + r, rect.bottom());
    pb.quad_to(rect.x, rect.bottom(), rect.x, rect.bottom() - r);
    pb.line_to(rect.x, rect.y + r);
    pb.quad_to(rect.x, rect.y, rect.x + r, rect.y);
    pb.close();
    pb.finish()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Align {
    Center,
    Right,
}

/// 画一行文字（`ab_glyph` 覆盖率光栅 + 预乘 alpha 混合）。
fn draw_text(
    px: &mut Pixmap,
    fonts: &FontStack,
    size: f32,
    anchor: Point,
    text: &str,
    color: Color,
    align: Align,
) -> f32 {
    use ab_glyph::{Font, ScaleFont};
    if text.is_empty() || size < 3.0 {
        return 0.0;
    }
    let scaled = fonts.font.as_scaled(ab_glyph::PxScale::from(size));
    let width: f32 = text
        .chars()
        .map(|c| scaled.h_advance(scaled.glyph_id(c)))
        .sum();
    let mut pen_x = match align {
        Align::Center => anchor.x - width * 0.5,
        Align::Right => anchor.x - width,
    };
    let baseline = anchor.y + (scaled.ascent() + scaled.descent()) * 0.5;
    let (w, h) = (px.width(), px.height());

    for ch in text.chars() {
        let gid = scaled.glyph_id(ch);
        let advance = scaled.h_advance(gid);
        let glyph = scaled.scaled_glyph(ch);
        if let Some(outlined) = fonts.font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            let ox = pen_x + bounds.min.x;
            let oy = baseline + bounds.min.y;
            let data = px.data_mut();
            outlined.draw(|gx, gy, coverage| {
                blend_pixel(data, w, h, ox + gx as f32, oy + gy as f32, color, coverage);
            });
        }
        pen_x += advance;
    }
    width
}

/// 单像素 source-over 混合（目标为**预乘** RGBA，支持半透明叠加）。
fn blend_pixel(data: &mut [u8], w: u32, h: u32, x: f32, y: f32, color: Color, coverage: f32) {
    if coverage <= 0.002 {
        return;
    }
    let xi = x.round();
    let yi = y.round();
    if xi < 0.0 || yi < 0.0 || xi >= w as f32 || yi >= h as f32 {
        return;
    }
    let idx = ((yi as u32 * w + xi as u32) * 4) as usize;
    let sa = (coverage * color.alpha()).clamp(0.0, 1.0);
    let inv = 1.0 - sa;
    // 目标为预乘：dst = src + dst*(1-sa)
    for (offset, channel) in [(0usize, color.red()), (1, color.green()), (2, color.blue())] {
        let dst = data[idx + offset] as f32 / 255.0;
        let out = channel * sa + dst * inv;
        data[idx + offset] = (out * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    let dst_a = data[idx + 3] as f32 / 255.0;
    let out_a = sa + dst_a * inv;
    data[idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

#[allow(clippy::too_many_arguments)]
fn draw_text_fit(
    px: &mut Pixmap,
    fonts: &FontStack,
    size: f32,
    min_size: f32,
    anchor: Point,
    text: &str,
    color: Color,
    align: Align,
    max_w: f32,
) -> f32 {
    let mut s = size;
    let mut w = fonts.measure(s, text);
    while w > max_w && s > min_size {
        s = (s * 0.92).max(min_size);
        w = fonts.measure(s, text);
    }
    draw_text(px, fonts, s, anchor, text, color, align)
}

// ───────────────────────── 组件 ─────────────────────────

fn draw_wheel(
    px: &mut Pixmap,
    state: &ImeState,
    layout: &Layout,
    fonts: &FontStack,
    theme: &Theme,
    wcfg: &WheelConfig,
) {
    let wheel = &layout.wheel;
    let glow = layout.glow_enabled(wcfg);
    let u = layout.short;

    // 花瓣底
    for petal in wheel.petals.iter() {
        let active = petal.lobe == state.active_lobe;
        if glow && active {
            fill_circle(px, petal.center, petal.r * 1.25, theme.accent_soft());
        }
        fill_circle(px, petal.center, petal.r * 1.05, theme.petal_shadow());
        fill_circle(px, petal.center, petal.r, theme.petal());
        stroke_circle(
            px,
            petal.center,
            petal.r,
            if active {
                theme.accent()
            } else {
                theme.hairline()
            },
            if active { (u * 0.004).max(1.4) } else { 1.0 },
        );
    }

    // 方向标签：放在「花瓣内缘与中心圆之间」的环缝里，自带小底片，白底/深底都可读
    let label_size = (wheel.petals[0].r * 0.20).max(7.0);
    for petal in wheel.petals.iter() {
        let active = petal.lobe == state.active_lobe;
        let rad = petal.angle_deg.to_radians();
        let dist = (wheel.ring_r - petal.r - label_size * 1.15).max(wheel.hub_r + label_size * 0.8);
        let pos = Point::new(
            wheel.center.x + rad.sin() * dist,
            wheel.center.y - rad.cos() * dist,
        );
        let text = petal.lobe.short();
        let tw = fonts.measure(label_size, text).max(label_size * 0.9);
        let badge = Rect::new(
            pos.x - tw * 0.5 - label_size * 0.4,
            pos.y - label_size * 0.95,
            tw + label_size * 0.8,
            label_size * 1.9,
        );
        fill_round_rect(px, badge, label_size * 0.95, theme.fill((5, 8, 13), 0.90));
        draw_text(
            px,
            fonts,
            label_size,
            pos,
            text,
            if active {
                theme.accent()
            } else {
                theme.text_dim()
            },
            Align::Center,
        );
    }

    // 四格
    for petal in wheel.petals.iter() {
        for slot in crate::input::abxy::Slot::ALL {
            let cell = petal.cell(slot);
            let view = state.cell_view(petal.lobe, slot);
            draw_cell(px, fonts, cell.rect, &view, theme);
        }
    }

    // 中心圆
    fill_circle(px, wheel.center, wheel.hub_r, theme.fill((4, 7, 12), 0.96));
    stroke_circle(
        px,
        wheel.center,
        wheel.hub_r,
        theme.cyan(),
        (u * 0.004).max(1.4),
    );
    let main = state.hub_main();
    if !main.is_empty() {
        draw_text_fit(
            px,
            fonts,
            wheel.hub_r * 0.95,
            wheel.hub_r * 0.40,
            wheel.center,
            &main,
            theme.text_primary(),
            Align::Center,
            wheel.hub_r * 1.5,
        );
    } else {
        draw_text(
            px,
            fonts,
            wheel.hub_r * 0.30,
            wheel.center,
            match state.mode {
                Mode::Chinese => "拼音",
                Mode::English => "EN",
            },
            theme.text_faint(),
            Align::Center,
        );
    }
    let sub = state.hub_sub();
    if !sub.is_empty() && sub != main {
        draw_text_fit(
            px,
            fonts,
            wheel.hub_r * 0.28,
            wheel.hub_r * 0.16,
            Point::new(wheel.center.x, wheel.center.y + wheel.hub_r * 0.55),
            &sub,
            theme.accent(),
            Align::Center,
            wheel.hub_r * 1.4,
        );
    }
}

fn draw_cell(px: &mut Pixmap, fonts: &FontStack, rect: Rect, view: &CellView, theme: &Theme) {
    let radius = rect.h * 0.34;
    let (fill, stroke) = match view.state {
        CellState::Enabled => (theme.cell_on(), theme.hairline()),
        CellState::Alias => (theme.cell_alias(), theme.hairline()),
        CellState::Disabled => (theme.cell_off(), Color::TRANSPARENT),
    };
    fill_round_rect(px, rect, radius, fill);
    if view.state != CellState::Disabled {
        stroke_round_rect(px, rect, radius, stroke, 0.9);
    }

    let label_color = match view.state {
        CellState::Enabled => theme.text_primary(),
        CellState::Alias => theme.text_dim(),
        CellState::Disabled => theme.text_faint(),
    };
    draw_text_fit(
        px,
        fonts,
        rect.h * 0.56,
        (rect.h * 0.30).max(6.0),
        Point::new(rect.center().x, rect.center().y - rect.h * 0.06),
        view.label.as_ref(),
        label_color,
        Align::Center,
        rect.w * 0.92,
    );

    // ABXY 小徽标（跟随布局：Xbox / Switch / PS / 方位）
    let badge_size = (rect.h * 0.26).max(7.0);
    draw_text_fit(
        px,
        fonts,
        badge_size,
        badge_size * 0.8,
        Point::new(rect.center().x, rect.bottom() - rect.h * 0.20),
        view.badge,
        if view.state == CellState::Disabled {
            theme.text_faint()
        } else {
            theme.fill((245, 185, 66), 1.0)
        },
        Align::Center,
        rect.w * 0.9,
    );
}

fn draw_candidates(
    px: &mut Pixmap,
    state: &ImeState,
    layout: &Layout,
    fonts: &FontStack,
    theme: &Theme,
) {
    let rect = layout.candidates;
    let font = (rect.h * 0.52).max(9.0);
    let pill = Rect::new(rect.x, rect.y, rect.w, rect.h);
    fill_round_rect(px, pill, rect.h * 0.5, theme.fill((8, 11, 16), 0.88));

    // 提示优先（非法韵母拦截等）
    if let Some(notice) = state.notice.as_deref() {
        draw_text_fit(
            px,
            fonts,
            font * 0.92,
            font * 0.55,
            rect.center(),
            notice,
            theme.accent(),
            Align::Center,
            rect.w,
        );
        return;
    }

    let items = state.candidates_page();
    if items.is_empty() {
        let hint = match (state.mode, state.phase) {
            (Mode::English, _) => "英文：IJKL 选字母",
            _ => "摇杆选花瓣 · ABXY 选格",
        };
        draw_text(
            px,
            fonts,
            font * 0.8,
            rect.center(),
            hint,
            theme.text_faint(),
            Align::Center,
        );
        return;
    }

    let page_mark = if state.page_count() > 1 {
        format!("{}/{}", state.page() + 1, state.page_count())
    } else {
        String::new()
    };
    let reserve = if page_mark.is_empty() {
        0.0
    } else {
        font * 1.9
    };
    let slot_w = ((rect.w - reserve) / items.len() as f32).max(1.0);
    let selected = state.selected_in_page();
    for (i, item) in items.iter().enumerate() {
        let x = rect.x + slot_w * (i as f32 + 0.5);
        let is_sel = i == selected;
        let label = format!("{}.{}", state.page() * state.params.page_size + i + 1, item);
        draw_text_fit(
            px,
            fonts,
            font,
            font * 0.55,
            Point::new(x, rect.center().y),
            &label,
            if is_sel {
                theme.accent()
            } else {
                theme.text_dim()
            },
            Align::Center,
            slot_w * 0.94,
        );
        if is_sel {
            let bar = Rect::new(x - slot_w * 0.30, rect.bottom() - 2.0, slot_w * 0.60, 2.0);
            fill_round_rect(px, bar, 1.0, theme.accent());
        }
    }
    if !page_mark.is_empty() {
        draw_text(
            px,
            fonts,
            font * 0.72,
            Point::new(rect.right() - rect.h * 0.30, rect.center().y),
            &page_mark,
            theme.text_faint(),
            Align::Right,
        );
    }
}

fn draw_hidden(px: &mut Pixmap, layout: &Layout, fonts: &FontStack, theme: &Theme) {
    let rect = layout.content;
    fill_round_rect(
        px,
        rect,
        rect.w.min(rect.h) * 0.18,
        theme.fill((8, 11, 16), 0.55),
    );
    draw_text(
        px,
        fonts,
        (layout.wheel.hub_r * 0.24).max(9.0),
        rect.center(),
        "已隐藏 · L3+R3 唤起",
        theme.text_faint(),
        Align::Center,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::abxy::Slot;
    use crate::layout::Anchor;
    use crate::pinyin_table::Lobe;
    use crate::state::{ImeParams, UiEvent};

    fn fonts() -> FontStack {
        FontStack::load(&FontConfig::default()).expect("需要系统中文字体")
    }

    fn demo_state() -> ImeState {
        let engine = crate::engine::OfflineLexicon::embedded();
        let mut st = ImeState::new(ImeParams::default());
        st.handle(UiEvent::Focus(crate::focus::FocusEvent::Show), &engine);
        st.handle(UiEvent::SetLobe(Lobe::S), &engine);
        st.handle(UiEvent::Cell(Slot::Right), &engine);
        st.handle(UiEvent::SetLobe(Lobe::N), &engine);
        st.handle(UiEvent::Cell(Slot::Top), &engine);
        st
    }

    #[test]
    fn renders_small_overlay_at_all_sizes() {
        let f = fonts();
        let engine = crate::engine::OfflineLexicon::embedded();
        let cfg = WheelConfig::default();
        for (w, h) in [(640u32, 480u32), (720, 720), (1280, 720)] {
            let mut st = ImeState::new(ImeParams::default());
            st.handle(UiEvent::Focus(crate::focus::FocusEvent::Show), &engine);
            st.handle(UiEvent::SetLobe(Lobe::S), &engine);
            st.handle(UiEvent::Cell(Slot::Right), &engine);

            let (ww, wh) = Layout::fitted_size(w, h, Rotation::R0, &cfg);
            let d = Layout::wheel_diameter(w, h, Rotation::R0, &cfg);
            let layout = Layout::fitted(ww, wh, Rotation::R0, &cfg, d, h);
            let px = render(&st, &layout, &f, &cfg);
            assert_eq!(px.width(), ww);
            assert_eq!(px.height(), wh);
            // 只占屏幕一小块
            assert!(ww < w && wh < h);
        }
    }

    #[test]
    fn full_screen_anchor_layout_renders() {
        let f = fonts();
        let cfg = WheelConfig::default();
        for anchor in [Anchor::Bottom, Anchor::Center, Anchor::Top] {
            let layout = Layout::compute(1280, 720, Rotation::R0, &cfg, anchor);
            let px = render(&demo_state(), &layout, &f, &cfg);
            assert_eq!((px.width(), px.height()), (1280, 720));
        }
    }

    #[test]
    fn opacity_changes_pixels() {
        let f = fonts();
        let cfg_hi = WheelConfig {
            opacity: 1.0,
            ..WheelConfig::default()
        };
        let cfg_lo = WheelConfig {
            opacity: 0.3,
            ..WheelConfig::default()
        };
        let layout = Layout::compute(1280, 720, Rotation::R0, &cfg_hi, Anchor::Center);
        let st = demo_state();
        let hi = render(&st, &layout, &f, &cfg_hi);
        let lo = render(&st, &layout, &f, &cfg_lo);
        assert_ne!(hi.data(), lo.data());
        let sum = |px: &Pixmap| px.data().iter().map(|b| *b as u64).sum::<u64>();
        assert!(sum(&hi) > sum(&lo), "低不透明度应当更暗");
    }

    #[test]
    fn hidden_state_renders_hint() {
        let f = fonts();
        let cfg = WheelConfig::default();
        let layout = Layout::compute(1280, 720, Rotation::R0, &cfg, Anchor::Bottom);
        let mut st = demo_state();
        st.visible = false;
        let px = render(&st, &layout, &f, &cfg);
        assert_eq!((px.width(), px.height()), (1280, 720));
    }

    #[test]
    fn rotation_produces_swapped_dimensions() {
        let f = fonts();
        let cfg = WheelConfig::default();
        let layout = Layout::compute(1280, 720, Rotation::R90, &cfg, Anchor::Bottom);
        let px = render(&demo_state(), &layout, &f, &cfg);
        let rotated = apply_rotation(&px, Rotation::R90);
        assert_eq!((rotated.width(), rotated.height()), (1280, 720));
    }
}
