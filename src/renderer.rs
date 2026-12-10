//! 渲染层：**tiny-skia 软件光栅 + ab_glyph 文字 + softbuffer 呈现**。
//!
//! # 选型理由（为什么不用 GPU / GUI 框架）
//!
//! | 需求 | 结论 |
//! |---|---|
//! | ARM64 复古掌机（Mali-450 / 无 GPU 驱动、无 GLES） | 纯 CPU 光栅，零 GPU 依赖 |
//! | 1280×800 x86 掌机 | 单帧 ~3ms（tiny-skia 已 SIMD 优化），够 60fps |
//! | 桌面调试与 KMSDRM 共用一套绘制代码 | 绘制只产出 `Pixmap`，呈现层可替换 |
//! | 中文文字 | `ab_glyph` 直接吃 `.ttf/.otf/.ttc`（含 Noto Sans CJK / 文泉驿兜底） |
//! | 苹果风圆角/细描边/柔光 | tiny-skia 自带抗锯齿路径填充 + 渐变着色器 |
//!
//! 因此：**tiny-skia 画 → softbuffer 贴图**。桌面（X11 / Wayland）用 `winit + softbuffer`；
//! KMSDRM 无桌面时，同一份 `Pixmap` 交给 `--headless`（PNG / 直写 `/dev/fb0`）即可，
//! 不需要第二套渲染实现。
//!
//! # No-Focus 弹窗（防止焦点乒乓）
//!
//! * X11：`with_override_redirect(true)`（绕过 WM 焦点管理）+ `with_x11_window_type([Dock])`
//!   + 从不调用 `focus_window()`；指针命中关闭（`set_cursor_hittest(false)`）。
//! * Wayland：`winit` 无法直接建 `zwlr_layer_shell_v1` 表面，生产环境应改由
//!   `smithay-client-toolkit` 建立 Overlay 层 + `KeyboardInteractivity::None`；
//!   本文件在 winit 路径上以 `with_active(false)` + 非激活窗口近似，并保留同一 `render()`。
//! * 输入独占：`EVIOCGRAB`（见 [`crate::input::evdev_grab`]），隐藏即释放。
//!
//! # 按需重绘
//!
//! 只有状态机产生「脏」时才 `request_redraw()`；空闲且已隐藏时 `ControlFlow::Wait` 休眠。

use std::path::Path;

use anyhow::{Context, Result};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};

use crate::config::{FontConfig, WheelConfig};
use crate::layout::{Layout, Point, Quality, Rect, Rotation};
use crate::state::{CellState, CellView, ImeState, Mode, Overlay};

/// 苹果风深色主题（低分屏自动降级为纯色高对比）。
#[derive(Clone, Debug)]
pub struct Theme {
    pub bg_top: Color,
    pub bg_bottom: Color,
    pub card: Color,
    pub card_strong: Color,
    pub card_off: Color,
    pub hairline: Color,
    pub text: Color,
    pub text_dim: Color,
    pub text_faint: Color,
    pub accent: Color,
    pub accent_deep: Color,
    pub cyan: Color,
    pub glow: bool,
    pub radius_scale: f32,
}

impl Theme {
    pub fn new(quality: Quality) -> Self {
        let glow = quality == Quality::Full;
        Theme {
            bg_top: Color::from_rgba8(10, 14, 20, 255),
            bg_bottom: Color::from_rgba8(18, 24, 32, 255),
            card: Color::from_rgba8(255, 255, 255, if glow { 14 } else { 22 }),
            card_strong: Color::from_rgba8(255, 255, 255, if glow { 26 } else { 40 }),
            card_off: Color::from_rgba8(255, 255, 255, if glow { 8 } else { 14 }),
            hairline: Color::from_rgba8(255, 255, 255, 38),
            text: Color::from_rgba8(242, 245, 250, 255),
            text_dim: Color::from_rgba8(163, 175, 192, 255),
            text_faint: Color::from_rgba8(110, 122, 140, 255),
            accent: Color::from_rgba8(245, 185, 66, 255),
            accent_deep: Color::from_rgba8(196, 138, 30, 255),
            cyan: Color::from_rgba8(55, 224, 255, 255),
            glow,
            radius_scale: 1.0,
        }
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

    /// 文本宽度（像素）。
    pub fn measure(&self, size: f32, text: &str) -> f32 {
        use ab_glyph::{Font, ScaleFont};
        let scaled = self.font.as_scaled(ab_glyph::PxScale::from(size.max(1.0)));
        text.chars()
            .map(|c| scaled.h_advance(scaled.glyph_id(c)))
            .sum()
    }
}

/// 绘制所需的界面装饰信息（键位提示、后端名等）。
#[derive(Clone, Debug, Default)]
pub struct Chrome {
    pub hints: Vec<(String, String)>,
    pub backend: String,
    pub layout_name: String,
}

/// 主绘制入口：产出逻辑尺寸的 `Pixmap`。
pub fn render(
    state: &ImeState,
    layout: &Layout,
    fonts: &FontStack,
    wcfg: &WheelConfig,
    chrome: &Chrome,
) -> Pixmap {
    let mut px = Pixmap::new(layout.logical_w, layout.logical_h).expect("pixmap 尺寸非法");
    let theme = Theme::new(layout.quality);
    fill_background(&mut px, layout, &theme);
    draw_top_bar(&mut px, state, layout, fonts, &theme, chrome);
    if state.visible {
        draw_wheel(&mut px, state, layout, fonts, &theme, wcfg);
        draw_footer(&mut px, layout, fonts, &theme, chrome);
        draw_toast(&mut px, state, layout, fonts, &theme);
    } else {
        draw_hidden(&mut px, layout, fonts, &theme);
    }
    px
}

/// 像素旋转（`rotation = 90 / 180 / 270`），返回屏幕尺寸的新 `Pixmap`。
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

/// 导出 PNG（无桌面 / CI/ 截图验证）。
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

// ───────────────────────── 基础图元 ─────────────────────────

fn fill_background(px: &mut Pixmap, layout: &Layout, theme: &Theme) {
    let (w, h) = (px.width() as f32, px.height() as f32);
    let stops = vec![
        tiny_skia::GradientStop::new(0.0, theme.bg_top),
        tiny_skia::GradientStop::new(1.0, theme.bg_bottom),
    ];
    let gradient = tiny_skia::LinearGradient::new(
        tiny_skia::Point::from_xy(0.0, 0.0),
        tiny_skia::Point::from_xy(w * 0.35, h),
        stops,
        tiny_skia::SpreadMode::Pad,
        Transform::identity(),
    );
    match gradient {
        Some(shader) => {
            let paint = Paint {
                shader,
                anti_alias: true,
                ..Default::default()
            };
            if let Some(rect) = tiny_skia::Rect::from_xywh(0.0, 0.0, w, h) {
                let path = PathBuilder::from_rect(rect);
                px.fill_path(
                    &path,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
        None => px.fill(theme.bg_top),
    }
    let _ = layout;
}

fn fill_round_rect(px: &mut Pixmap, rect: Rect, radius: f32, color: Color) {
    if let Some(path) = round_rect_path(rect, radius) {
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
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
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        let stroke = Stroke {
            width: width.max(0.6),
            ..Default::default()
        };
        px.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

fn fill_circle(px: &mut Pixmap, center: Point, r: f32, color: Color) {
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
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
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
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
    Left,
    Center,
    Right,
}

/// 画一行文字，返回实际宽度。
///
/// 直接用 `ab_glyph` 的覆盖率光栅（`outline_glyph().draw()`）逐像素混合：
/// 对 CJK 字体里重叠的笔画轮廓天然正确，也不依赖任何 GPU/字体引擎。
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
        Align::Left => anchor.x,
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

/// 单像素 alpha 混合（目标为不透明背景，输出保持 alpha=255）。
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
    let c = (coverage * color.alpha()).clamp(0.0, 1.0);
    let inv = 1.0 - c;
    for (offset, channel) in [(0usize, color.red()), (1, color.green()), (2, color.blue())] {
        let dst = data[idx + offset] as f32 / 255.0;
        data[idx + offset] = ((dst * inv + channel * c) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8;
    }
    data[idx + 3] = 255;
}

/// 自适应字号：把文本压进 `max_w`，最小缩到 `min_size`。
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

fn draw_top_bar(
    px: &mut Pixmap,
    state: &ImeState,
    layout: &Layout,
    fonts: &FontStack,
    theme: &Theme,
    _chrome: &Chrome,
) {
    let input = layout.top.input;
    let radius = (input.h * 0.34).max(4.0);
    fill_round_rect(px, input, radius, theme.card);
    let border = if state.visible {
        theme.hairline
    } else {
        theme.card_off
    };
    stroke_round_rect(px, input, radius, border, (layout.short * 0.0035).max(1.0));

    // 前缀 + 输入缓冲 + 光标
    let pad = input.h * 0.34;
    let baseline_y = input.center().y;
    let prefix = match (state.mode, state.overlay) {
        (_, Overlay::DigitPunct) => "123",
        (_, Overlay::Phrase) => "短语",
        (Mode::Chinese, _) => "输入",
        (Mode::English, _) => "EN",
    };
    let prefix_w = draw_text(
        px,
        fonts,
        layout.top.font * 0.72,
        Point::new(input.x + pad, baseline_y),
        prefix,
        theme.text_faint,
        Align::Left,
    );
    let caret_x = input.x + pad + prefix_w + input.h * 0.12;
    let shown = if state.buffer.is_empty() {
        "·".to_string()
    } else {
        state.buffer.clone()
    };
    let text_color = if state.buffer.is_empty() {
        theme.text_faint
    } else {
        theme.text
    };
    let text_w = draw_text_fit(
        px,
        fonts,
        layout.top.font,
        layout.top.font * 0.5,
        Point::new(caret_x, baseline_y),
        &shown,
        text_color,
        Align::Left,
        input.right() - caret_x - pad,
    );
    // 光标
    let caret = Rect::new(
        caret_x + text_w + input.h * 0.05,
        input.y + input.h * 0.24,
        (layout.short * 0.005).max(1.5),
        input.h * 0.52,
    );
    fill_round_rect(px, caret, caret.w * 0.5, theme.accent);

    // 模式徽标（右上角）：ABXY 布局直接取状态机，保证互换后立刻反映
    let badge = format!("[{}] {}", state.mode.name(), state.layout().name());
    draw_text(
        px,
        fonts,
        layout.top.font * 0.62,
        Point::new(input.right() - pad, input.y + input.h * 0.26),
        &badge,
        theme.text_dim,
        Align::Right,
    );

    // 候选区
    let cand = layout.top.candidate;
    let cand_radius = (cand.h * 0.30).max(4.0);
    fill_round_rect(px, cand, cand_radius, theme.card);
    stroke_round_rect(
        px,
        cand,
        cand_radius,
        theme.hairline,
        (layout.short * 0.0032).max(1.0),
    );

    let items = state.candidates_page();
    let inner = cand.inset(cand.h * 0.18);
    if items.is_empty() {
        draw_text(
            px,
            fonts,
            layout.top.candidate_font * 0.8,
            cand.center(),
            "候选…",
            theme.text_faint,
            Align::Center,
        );
    } else {
        let selected_in_page = state.selected_in_page();
        let n = items.len() as f32;
        let reserve = if state.page_count() > 1 {
            layout.top.candidate_font * 1.6
        } else {
            0.0
        };
        let slot_w = ((inner.w - reserve) / n).max(1.0);
        for (i, item) in items.iter().enumerate() {
            let chip = Rect::new(
                inner.x + slot_w * i as f32 + slot_w * 0.06,
                inner.y,
                slot_w * 0.88,
                inner.h,
            );
            let is_sel = i == selected_in_page;
            if is_sel {
                fill_round_rect(px, chip, cand_radius * 0.7, theme.accent);
            }
            let label = format!("{}.{}", state.page() * state.params.page_size + i + 1, item);
            draw_text_fit(
                px,
                fonts,
                layout.top.candidate_font,
                layout.top.candidate_font * 0.55,
                chip.center(),
                &label,
                if is_sel { theme.bg_top } else { theme.text },
                Align::Center,
                chip.w * 0.94,
            );
        }
        if state.page_count() > 1 {
            draw_text(
                px,
                fonts,
                layout.top.candidate_font * 0.62,
                Point::new(cand.right() - pad, cand.center().y),
                &format!("{}/{}", state.page() + 1, state.page_count()),
                theme.text_faint,
                Align::Right,
            );
        }
    }
}

fn draw_wheel(
    px: &mut Pixmap,
    state: &ImeState,
    layout: &Layout,
    fonts: &FontStack,
    theme: &Theme,
    wcfg: &WheelConfig,
) {
    let wheel = &layout.wheel;
    let glow = layout.glow_enabled(wcfg) && theme.glow;
    let u = layout.short;

    // 外层柔光
    if glow {
        for (i, alpha) in [(1.06_f32, 12_u8), (1.12, 8)] {
            fill_circle(
                px,
                wheel.center,
                wheel.outer_r * i,
                Color::from_rgba8(120, 170, 230, alpha),
            );
        }
    }

    // 花瓣
    for petal in wheel.petals.iter() {
        let active = petal.lobe == state.active_lobe;
        if glow && active {
            fill_circle(
                px,
                petal.center,
                petal.r * 1.28,
                Color::from_rgba8(245, 185, 66, 26),
            );
        }
        fill_circle(px, petal.center, petal.r, theme.card);
        stroke_circle(
            px,
            petal.center,
            petal.r,
            if active { theme.accent } else { theme.hairline },
            if active {
                (u * 0.006).max(1.6)
            } else {
                (u * 0.003).max(1.0)
            },
        );

        // 方向标签：放在花瓣**外侧**，避免和格子文字互相压字
        let rad = petal.angle_deg.to_radians();
        let label_dist = wheel.ring_r + petal.r + (u * 0.022).max(6.0);
        let label_pos = Point::new(
            wheel.center.x + rad.sin() * label_dist,
            wheel.center.y - rad.cos() * label_dist,
        );
        draw_text(
            px,
            fonts,
            (petal.r * 0.22).max(7.0),
            label_pos,
            petal.lobe.short(),
            if active {
                theme.accent
            } else {
                theme.text_faint
            },
            Align::Center,
        );

        // 四格
        for slot in crate::input::abxy::Slot::ALL {
            let cell = petal.cell(slot);
            let view = state.cell_view(petal.lobe, slot);
            draw_cell(px, fonts, cell.rect, &view, theme, layout.short);
        }
    }

    // 中心圆
    fill_circle(px, wheel.center, wheel.hub_r, theme.bg_top);
    if glow {
        fill_circle(
            px,
            wheel.center,
            wheel.hub_r * 0.98,
            Color::from_rgba8(30, 60, 90, 120),
        );
    }
    stroke_circle(
        px,
        wheel.center,
        wheel.hub_r,
        theme.cyan,
        (u * 0.006).max(1.6),
    );

    let main = state.hub_main();
    if !main.is_empty() {
        draw_text_fit(
            px,
            fonts,
            wheel.hub_r * 0.95,
            wheel.hub_r * 0.42,
            wheel.center,
            &main,
            theme.text,
            Align::Center,
            wheel.hub_r * 1.5,
        );
    } else {
        let hint = match state.mode {
            Mode::Chinese => "拼音",
            Mode::English => "EN",
        };
        draw_text(
            px,
            fonts,
            wheel.hub_r * 0.34,
            wheel.center,
            hint,
            theme.text_faint,
            Align::Center,
        );
    }
    let sub = state.hub_sub();
    if !sub.is_empty() && sub != main {
        draw_text_fit(
            px,
            fonts,
            wheel.hub_r * 0.30,
            wheel.hub_r * 0.18,
            Point::new(wheel.center.x, wheel.center.y + wheel.hub_r * 0.55),
            &sub,
            theme.accent,
            Align::Center,
            wheel.hub_r * 1.4,
        );
    }
}

fn draw_cell(
    px: &mut Pixmap,
    fonts: &FontStack,
    rect: Rect,
    view: &CellView,
    theme: &Theme,
    u: f32,
) {
    let radius = rect.h * 0.34;
    let (fill, border, text) = match view.state {
        CellState::Enabled => (theme.card_strong, theme.hairline, theme.text),
        CellState::Alias => (theme.card_strong, theme.hairline, theme.text_dim),
        CellState::Disabled => (theme.card_off, Color::TRANSPARENT, theme.text_faint),
    };
    fill_round_rect(px, rect, radius, fill);
    if view.state != CellState::Disabled {
        stroke_round_rect(px, rect, radius, border, (u * 0.0022).max(0.9));
    }

    // 标签（自动缩字）
    let label_size = rect.h * 0.52;
    draw_text_fit(
        px,
        fonts,
        label_size,
        (rect.h * 0.28).max(6.0),
        Point::new(rect.center().x, rect.center().y - rect.h * 0.08),
        view.label.as_ref(),
        text,
        Align::Center,
        rect.w * 0.92,
    );

    // ABXY 标签（跟随布局：Xbox / Switch / PS / 方位）
    let badge = view.badge;
    let badge_color = if view.state == CellState::Disabled {
        theme.text_faint
    } else {
        theme.accent
    };
    let badge_w = (rect.w * 0.40).max(10.0);
    let badge_h = (rect.h * 0.30).max(8.0);
    fill_round_rect(
        px,
        Rect::new(
            rect.center().x - badge_w * 0.5,
            rect.bottom() - badge_h - rect.h * 0.10,
            badge_w,
            badge_h,
        ),
        badge_h * 0.45,
        Color::from_rgba8(245, 185, 66, 34),
    );
    draw_text_fit(
        px,
        fonts,
        (rect.h * 0.24).max(7.0),
        (rect.h * 0.16).max(6.0),
        Point::new(
            rect.center().x,
            rect.bottom() - badge_h * 0.5 - rect.h * 0.10,
        ),
        badge,
        badge_color,
        Align::Center,
        badge_w * 0.92,
    );
}

fn draw_footer(
    px: &mut Pixmap,
    layout: &Layout,
    fonts: &FontStack,
    theme: &Theme,
    chrome: &Chrome,
) {
    let footer = &layout.footer;
    let rect = footer.rect;
    fill_round_rect(px, rect, rect.h * 0.30, theme.card);

    let mut x = rect.x + rect.h * 0.35;
    let limit = if footer.compact {
        rect.w * 0.92
    } else {
        rect.w
    };
    for (key, action) in chrome.hints.iter() {
        let key_w = draw_text(
            px,
            fonts,
            footer.font * 0.92,
            Point::new(x, rect.center().y),
            key,
            theme.accent,
            Align::Left,
        );
        x += key_w + rect.h * 0.16;
        let action_w = draw_text(
            px,
            fonts,
            footer.font * 0.86,
            Point::new(x, rect.center().y),
            action,
            theme.text_dim,
            Align::Left,
        );
        x += action_w + rect.h * 0.5;
        if x > limit {
            break;
        }
    }
    if !chrome.backend.is_empty() && !footer.compact {
        draw_text(
            px,
            fonts,
            footer.font * 0.78,
            Point::new(rect.right() - rect.h * 0.3, rect.center().y),
            &format!("焦点: {}", chrome.backend),
            theme.text_faint,
            Align::Right,
        );
    }
}

fn draw_toast(
    px: &mut Pixmap,
    state: &ImeState,
    layout: &Layout,
    fonts: &FontStack,
    theme: &Theme,
) {
    let Some(notice) = &state.notice else { return };
    let h = (layout.short * 0.058).max(14.0);
    let w = (fonts.measure(h * 0.52, notice) + h * 1.2).min(layout.logical_w as f32 * 0.8);
    let rect = Rect::new(
        layout.wheel.center.x - w * 0.5,
        layout.footer.rect.y - h - layout.short * 0.02,
        w,
        h,
    );
    fill_round_rect(px, rect, h * 0.5, Color::from_rgba8(245, 185, 66, 235));
    draw_text_fit(
        px,
        fonts,
        h * 0.54,
        h * 0.36,
        rect.center(),
        notice,
        theme.bg_top,
        Align::Center,
        rect.w * 0.92,
    );
}

fn draw_hidden(px: &mut Pixmap, layout: &Layout, fonts: &FontStack, theme: &Theme) {
    let center = Point::new(layout.logical_w as f32 * 0.5, layout.logical_h as f32 * 0.5);
    draw_text(
        px,
        fonts,
        (layout.short * 0.055).max(12.0),
        center,
        "巨眼输入法 · 已隐藏（F9 / 手柄热键唤起）",
        theme.text_faint,
        Align::Center,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::abxy::Slot;
    use crate::layout::Breakpoint;
    use crate::pinyin_table::Lobe;
    use crate::state::{ImeParams, UiEvent};

    fn fonts() -> FontStack {
        FontStack::load(&FontConfig::default()).expect("需要系统中文字体（CI 上可跳过）")
    }

    fn state_for_demo() -> ImeState {
        let mut st = ImeState::new(ImeParams::default());
        let engine = crate::engine::OfflineLexicon::embedded();
        st.handle(UiEvent::Focus(crate::focus::FocusEvent::Show), &engine);
        st.handle(UiEvent::SetLobe(Lobe::S), &engine);
        st.handle(UiEvent::Cell(SLOT_RIGHT), &engine);
        st
    }

    const SLOT_RIGHT: Slot = Slot::Right;

    fn chrome() -> Chrome {
        Chrome {
            hints: crate::input::keyboard::hints(&crate::config::KeyMap::default()),
            backend: "test".into(),
            layout_name: "Xbox".into(),
        }
    }

    #[test]
    fn renders_both_breakpoints_and_sizes() {
        let f = fonts();
        let engine = crate::engine::OfflineLexicon::embedded();
        for (w, h) in [(640u32, 480u32), (720, 720), (1280, 720)] {
            let layout = Layout::compute(w, h, Rotation::R0, &WheelConfig::default());
            let mut st = ImeState::new(ImeParams::default());
            st.handle(UiEvent::Focus(crate::focus::FocusEvent::Show), &engine);
            st.handle(UiEvent::SetLobe(Lobe::S), &engine);
            st.handle(UiEvent::Cell(SLOT_RIGHT), &engine);
            let px = render(&st, &layout, &f, &WheelConfig::default(), &chrome());
            assert_eq!(px.width(), w);
            assert_eq!(px.height(), h);
            // 不是纯黑：中心区应有可见内容
            let idx = ((h / 2) * w + w / 2) as usize * 4;
            let center_px = &px.data()[idx..idx + 4];
            assert!(center_px[0] > 0 || center_px[1] > 0 || center_px[2] > 0);
        }
    }

    #[test]
    fn hidden_state_renders_and_differs() {
        let f = fonts();
        let layout = Layout::compute(1280, 720, Rotation::R0, &WheelConfig::default());
        let mut st = state_for_demo();
        let shown = render(&st, &layout, &f, &WheelConfig::default(), &chrome());
        st.visible = false;
        let hidden = render(&st, &layout, &f, &WheelConfig::default(), &chrome());
        assert_ne!(shown.data(), hidden.data());
    }

    #[test]
    fn rotation_produces_swapped_dimensions() {
        let layout = Layout::compute(1280, 720, Rotation::R90, &WheelConfig::default());
        assert_eq!(layout.breakpoint, Breakpoint::Compact);
        let f = fonts();
        let st = state_for_demo();
        let px = render(&st, &layout, &f, &WheelConfig::default(), &chrome());
        let rotated = apply_rotation(&px, Rotation::R90);
        assert_eq!(rotated.width(), 1280);
        assert_eq!(rotated.height(), 720);
    }

    #[test]
    fn text_measurement_is_positive() {
        let f = fonts();
        assert!(f.measure(24.0, "是") > 5.0);
        assert_eq!(f.measure(24.0, ""), 0.0);
    }
}
