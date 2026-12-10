//! 巨眼输入法入口：CLI + 无桌面（KMSDRM / stdout / CI）与桌面（winit）两条运行路径。
//!
//! ```bash
//! cargo run -- --width 1280 --height 720        # 宽屏：输入框与候选词左右并排
//! cargo run -- --width 640  --height 480        # 方屏：顶部两行堆叠 + 低分清晰模式
//! cargo run -- --demo                            # 完整交互脚本 + 逐帧截图
//! cargo run -- --headless --screenshot out.png   # 无桌面渲染一帧
//! cargo run -- --print-layout --width 720 --height 720
//! ```

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use clap::Parser;

use juyan_ime::config::{AbxyLayout, Action, Config, WindowFit};
use juyan_ime::engine::{self, ImeEngine};
use juyan_ime::focus::{self, FocusEvent, FocusRuntime};
use juyan_ime::input::abxy::Slot;
use juyan_ime::input::keyboard;
use juyan_ime::layout::{Anchor, Layout, Rotation};
use juyan_ime::output::{self, OutputSink};
use juyan_ime::pinyin_table::Lobe;
use juyan_ime::renderer::{self, FontStack};
use juyan_ime::state::{ImeParams, ImeState, SideEffect, UiEvent};

#[derive(Parser, Debug)]
#[command(
    name = "juyan-ime",
    about = "巨眼输入法 · 掌机单花瓣轮盘声韵两码输入法",
    version
)]
struct Args {
    /// 窗口宽（像素）；掌机常用 640 / 720 / 1280
    #[arg(long)]
    width: Option<u32>,
    /// 窗口高（像素）；4:3 用 480，方屏用 720
    #[arg(long)]
    height: Option<u32>,
    /// 运行模式：auto（有桌面就开窗）/ gui / stdout
    #[arg(long, default_value = "auto")]
    mode: String,
    /// 守护模式：不开窗，只看焦点事件并上屏
    #[arg(long)]
    daemon: bool,
    /// 激活时 EVIOCGRAB 独占手柄
    #[arg(long)]
    grab_input: bool,
    /// 旋转：0 / 90 / 180 / 270
    #[arg(long)]
    rotation: Option<u16>,
    /// 配置文件路径（默认 ./config.toml，缺失则用内置默认值）
    #[arg(long)]
    config: Option<PathBuf>,
    /// ABXY 标签布局：xbox / switch / playstation / dots
    #[arg(long)]
    layout: Option<String>,
    /// 导出当前帧 PNG
    #[arg(long)]
    screenshot: Option<PathBuf>,
    /// 强制无桌面渲染（KMSDRM / CI 用）
    #[arg(long)]
    headless: bool,
    /// 跑完整交互演示脚本（逐帧导出 PNG）
    #[arg(long)]
    demo: bool,
    /// 演示截图目录
    #[arg(long, default_value = "screenshots")]
    demo_dir: PathBuf,
    /// 直接注入焦点事件（可多次）：show / hide / commit
    #[arg(long = "emit-focus")]
    emit_focus: Vec<String>,
    /// 打印内嵌示例配置后退出
    #[arg(long)]
    print_example_config: bool,
    /// 打印几何布局自检表后退出
    #[arg(long)]
    print_layout: bool,
    /// 打印「本机会话 / 自动弹出可用性」诊断后退出
    #[arg(long)]
    diagnose: bool,
    /// 列出手柄设备与能力（排查"手柄没反应"）后退出
    #[arg(long)]
    list_inputs: bool,
    /// 窗口尺寸策略：wheel（小窗只包住轮盘）/ screen（全屏）
    #[arg(long)]
    fit: Option<String>,
    /// 停靠位置：bottom / center / top
    #[arg(long)]
    anchor: Option<String>,
    /// 整体不透明度 0.2 ~ 1.0（越小越不挡输入框）
    #[arg(long)]
    opacity: Option<f32>,
    /// 截图预览的合成背景色（RRGGBB），默认 10141a
    #[arg(long, default_value = "10141a")]
    screenshot_bg: String,
    /// 截图保留 alpha（不压背景）
    #[arg(long)]
    screenshot_raw: bool,
}

fn main() -> Result<()> {
    let args = Args::parse();

    if args.print_example_config {
        print!("{}", Config::example_toml());
        return Ok(());
    }

    // ── 配置 ──
    let config_path = args
        .config
        .clone()
        .unwrap_or_else(|| PathBuf::from("config.toml"));
    let mut cfg = Config::load_or_default(&config_path)?;
    if let Some(w) = args.width {
        cfg.window.width = w;
    }
    if let Some(h) = args.height {
        cfg.window.height = h;
    }
    if let Some(r) = args.rotation {
        cfg.window.rotation = r;
    }
    if args.grab_input {
        cfg.input.grab = true;
    }
    if let Some(fit) = args.fit.as_deref() {
        cfg.window.fit = match fit.trim().to_ascii_lowercase().as_str() {
            "wheel" | "content" => WindowFit::Wheel,
            "screen" | "full" => WindowFit::Screen,
            other => anyhow::bail!("未知 --fit `{other}`（可选 wheel / screen）"),
        };
    }
    if let Some(anchor) = args.anchor.as_deref() {
        cfg.window.anchor = Anchor::parse(anchor)
            .with_context(|| format!("未知 --anchor `{anchor}`（可选 bottom / center / top）"))?
            .name()
            .to_string();
    }
    if let Some(opacity) = args.opacity {
        cfg.wheel.opacity = opacity;
    }
    if let Some(l) = args.layout.as_deref() {
        cfg.input.abxy_layout = parse_layout(l).with_context(|| {
            format!("未知布局 `{l}`（可选 xbox / switch / playstation / dots）")
        })?;
    }
    cfg.validate()?;
    if Rotation::parse(cfg.window.rotation).is_none() {
        anyhow::bail!("rotation 只支持 0 / 90 / 180 / 270");
    }

    // ── 分辨率 ──
    let mut w = cfg.window.width;
    let mut h = cfg.window.height;
    if w == 0 || h == 0 {
        (w, h) = (1280, 720);
    }
    let rotation = Rotation::parse(cfg.window.rotation).unwrap_or(Rotation::R0);

    if args.list_inputs {
        juyan_ime::input::gamepad::print_inputs();
        return Ok(());
    }

    if args.diagnose {
        let p = focus::probe::probe();
        println!("会话类型      : {}", p.session.name());
        println!("XDG_CURRENT_DESKTOP : {:?}", p.desktop);
        println!("自动弹出路径  : {}", p.auto_popup.name());
        println!(
            "当前可用      : {}",
            if p.auto_popup.works_today() {
                "是"
            } else {
                "否（降级为手柄热键）"
            }
        );
        println!("建议          : {}", p.advice);
        return Ok(());
    }

    if args.print_layout {
        print_layout_table(&cfg, w, h, rotation);
        return Ok(());
    }

    // ── 引擎 / 状态 / 焦点 / 上屏 ──
    let engine = engine::build(&cfg.engine)?;
    let state = ImeState::new(ImeParams::from_config(&cfg));
    let focus_rt = focus::runtime_for(&cfg.focus);
    for ev in &args.emit_focus {
        match FocusEvent::parse(ev) {
            Some(ev) => focus_rt.trigger().send(ev),
            None => anyhow::bail!("--emit-focus 只接受 show / hide / commit（收到 `{ev}`）"),
        }
    }
    let sink = output::select(&cfg.output);

    let probe = focus::probe::probe();
    eprintln!(
        "[juyan-ime] v{} | 焦点后端: {} | 上屏: {} | 引擎: {}",
        juyan_ime::version(),
        focus_rt.backend,
        sink.name(),
        engine.name()
    );
    eprintln!("[juyan-ime] {}", probe.summary());

    let has_display =
        std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some();
    let want_gui = !args.headless
        && !args.daemon
        && args.mode != "stdout"
        && has_display
        && std::env::var_os("JYUAN_FORCE_HEADLESS").is_none();

    if want_gui {
        return run_gui(&args, &cfg, state, focus_rt, sink, w, h, rotation);
    }

    run_headless(
        &args,
        &cfg,
        engine.as_ref(),
        state,
        focus_rt,
        sink,
        w,
        h,
        rotation,
    )
}

/// 依 `window.fit` 计算布局：小窗（只包轮盘）或全屏。
fn build_layout(cfg: &Config, w: u32, h: u32, rotation: Rotation) -> Layout {
    let anchor = Anchor::parse(&cfg.window.anchor).unwrap_or_default();
    match cfg.window.fit {
        WindowFit::Wheel => {
            let (ww, wh) = Layout::fitted_size(w, h, rotation, &cfg.wheel);
            let d = Layout::wheel_diameter(w, h, rotation, &cfg.wheel);
            Layout::fitted(ww, wh, rotation, &cfg.wheel, d, h)
        }
        WindowFit::Screen => Layout::compute(w, h, rotation, &cfg.wheel, anchor),
    }
}

fn parse_rgb(s: &str) -> (u8, u8, u8) {
    let hex = s.trim_start_matches('#');
    let v = u32::from_str_radix(hex, 16).unwrap_or(0x10141a);
    (
        ((v >> 16) & 0xff) as u8,
        ((v >> 8) & 0xff) as u8,
        (v & 0xff) as u8,
    )
}

/// 截图：默认压到深色背景（模拟 XRGB 屏幕合成结果），`raw` 时保留 alpha。
fn shoot(args: &Args, pixmap: &tiny_skia::Pixmap, path: &std::path::Path) -> anyhow::Result<()> {
    if args.screenshot_raw {
        renderer::save_png(pixmap, path)
    } else {
        let flat = renderer::flatten_over(pixmap, parse_rgb(&args.screenshot_bg));
        renderer::save_png(&flat, path)
    }
}

fn parse_layout(s: &str) -> Option<AbxyLayout> {
    match s.trim().to_ascii_lowercase().as_str() {
        "xbox" => Some(AbxyLayout::Xbox),
        "switch" | "nintendo" => Some(AbxyLayout::Switch),
        "playstation" | "ps" | "dualsense" => Some(AbxyLayout::PlayStation),
        "dots" | "dpad" | "arrows" => Some(AbxyLayout::Dots),
        _ => None,
    }
}

fn print_layout_table(cfg: &Config, w: u32, h: u32, rotation: Rotation) {
    let layout = build_layout(cfg, w, h, rotation);
    let d = layout.wheel.outer_r * 2.0;
    println!("屏幕           : {w}×{h}（rotation={}）", rotation.deg());
    println!(
        "窗口策略       : {:?} · 停靠 {} · 画布 {}×{}",
        cfg.window.fit,
        layout.anchor.name(),
        layout.logical_w,
        layout.logical_h
    );
    let screen_short = w.min(h) as f32;
    println!(
        "轮盘外径       : {:.1}px（{:.2}·屏幕短边，只占屏幕 {:.1}% 面积）",
        d,
        d / screen_short,
        100.0 * (d * d) / (w as f32 * h as f32)
    );
    println!(
        "中心圆直径     : {:.1}px · 花瓣半径 {:.1}px · 环半径 {:.1}px",
        layout.wheel.hub_r * 2.0,
        layout.wheel.petals[0].r,
        layout.wheel.ring_r
    );
    println!(
        "候选行         : x={:.0} y={:.0} w={:.0} h={:.0}",
        layout.candidates.x, layout.candidates.y, layout.candidates.w, layout.candidates.h
    );
    println!(
        "内容框         : {:.0}×{:.0} · 不透明度 {:.2} · 清晰度 {:?}",
        layout.content.w, layout.content.h, cfg.wheel.opacity, layout.quality
    );
    println!("ABXY 当前布局  : {}", cfg.input.abxy_layout.name());
    for petal in layout.wheel.petals.iter() {
        println!(
            "花瓣 {:<2} 中心=({:.0},{:.0}) r={:.1} 角度={:>3}° 格={:.0}×{:.0}",
            petal.lobe.short(),
            petal.center.x,
            petal.center.y,
            petal.r,
            petal.angle_deg as i32,
            petal.cells[0].rect.w,
            petal.cells[0].rect.h
        );
    }
}

// ───────────────────────── 无桌面路径 ─────────────────────────

#[allow(clippy::too_many_arguments)]
fn run_headless(
    args: &Args,
    cfg: &Config,
    engine: &dyn ImeEngine,
    mut state: ImeState,
    mut focus: FocusRuntime,
    mut sink: Box<dyn OutputSink>,
    w: u32,
    h: u32,
    rotation: Rotation,
) -> Result<()> {
    let fonts = FontStack::load(&cfg.font).context("加载字体失败")?;
    let layout = build_layout(cfg, w, h, rotation);

    eprintln!(
        "[juyan-ime] 无桌面渲染路径（KMSDRM / CI）：屏幕 {}×{} → 窗口 {}×{}，字体 {}",
        w, h, layout.logical_w, layout.logical_h, fonts.source
    );

    if args.daemon {
        eprintln!("[daemon] 守护模式：等待焦点事件（stdin 输入 show/hide/commit，Ctrl-C 退出）");
        loop {
            if let Some(ev) = focus.poll() {
                dispatch(&mut state, engine, &mut sink, UiEvent::Focus(ev));
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    if args.demo {
        return run_demo(
            args, cfg, engine, &mut state, &mut focus, &mut sink, &fonts, w, h, rotation,
        );
    }

    // 单帧：先把已排队的焦点事件走完防抖
    drain_focus(&mut focus, &mut state, engine, &mut sink, 220);
    let pixmap = renderer::render(&state, &layout, &fonts, &cfg.wheel);
    let rotated = renderer::apply_rotation(&pixmap, rotation);
    let out = args
        .screenshot
        .clone()
        .unwrap_or_else(|| PathBuf::from(format!("frame-{w}x{h}.png")));
    shoot(args, &rotated, &out)?;
    println!(
        "已渲染 {w}×{h}（rotation={}）→ {}",
        rotation.deg(),
        out.display()
    );
    println!(
        "状态机: {}{} | 缓冲 `{}` | 候选 {:?} | 可见 {} | ABXY {}",
        state.mode.name(),
        if state.visible { "" } else { "(隐藏)" },
        state.buffer,
        state.candidates(),
        state.visible,
        state.layout().name()
    );
    print_layout_table(cfg, w, h, rotation);
    Ok(())
}

/// 跑一遍完整交互脚本：焦点弹出 → 声韵两码 → 候选翻页 → 上屏 → 布局互换 → 英文 → 回车。
#[allow(clippy::too_many_arguments)]
fn run_demo(
    args: &Args,
    cfg: &Config,
    engine: &dyn ImeEngine,
    state: &mut ImeState,
    focus: &mut FocusRuntime,
    sink: &mut Box<dyn OutputSink>,
    fonts: &FontStack,
    w: u32,
    h: u32,
    rotation: Rotation,
) -> Result<()> {
    std::fs::create_dir_all(&args.demo_dir).ok();
    let layout = build_layout(cfg, w, h, rotation);
    let mut step = 0usize;
    let mut shoot = |state: &ImeState, name: &str| -> Result<()> {
        step += 1;
        let px = renderer::render(state, &layout, fonts, &cfg.wheel);
        let rotated = renderer::apply_rotation(&px, rotation);
        let path = args.demo_dir.join(format!("{step:02}-{name}.png"));
        shoot(args, &rotated, &path)?;
        println!(
            "[{step:02}] {:<22} 模式={} 缓冲=`{}` 候选={:?} 布局={} 可见={}",
            name,
            state.mode.name(),
            state.buffer,
            state.candidates(),
            state.layout().name(),
            state.visible
        );
        Ok(())
    };

    // 1) 焦点弹出（FocusWatcher → 120ms 防抖 → Show）
    focus.trigger().show();
    std::thread::sleep(Duration::from_millis(180));
    drain_focus(focus, state, engine, sink, 240);
    shoot(state, "focus-show")?;

    // 2) 声母 sh
    dispatch(state, engine, sink, UiEvent::SetLobe(Lobe::S));
    dispatch(state, engine, sink, UiEvent::Cell(Slot::Right));
    shoot(state, "initial-sh")?;

    // 3) 韵母 a（先推摇杆到 N 瓣，再按上格）→ sha
    dispatch(state, engine, sink, UiEvent::SetLobe(Lobe::N));
    dispatch(state, engine, sink, UiEvent::Cell(Slot::Top));
    shoot(state, "final-sha")?;

    // 4) 候选翻页 + 上屏
    dispatch(state, engine, sink, UiEvent::Action(Action::Page));
    shoot(state, "candidate-page")?;
    dispatch(state, engine, sink, UiEvent::Action(Action::Space));
    shoot(state, "commit-sha")?;

    // 5) 失焦自动隐藏
    focus.trigger().hide();
    std::thread::sleep(Duration::from_millis(180));
    drain_focus(focus, state, engine, sink, 240);
    shoot(state, "focus-hide")?;

    // 6) 再弹出 + 零声母瓣 → 非法韵母被拦截
    focus.trigger().show();
    std::thread::sleep(Duration::from_millis(180));
    drain_focus(focus, state, engine, sink, 240);
    dispatch(state, engine, sink, UiEvent::SetLobe(Lobe::NW));
    dispatch(state, engine, sink, UiEvent::Cell(Slot::Top));
    dispatch(state, engine, sink, UiEvent::SetLobe(Lobe::NE));
    dispatch(state, engine, sink, UiEvent::Cell(Slot::Top)); // 零声母 + i：拦截
    shoot(state, "zero-initial-blocked")?;

    // 7) ABXY 布局互换（Xbox → Switch）
    dispatch(state, engine, sink, UiEvent::Action(Action::SwapLayout));
    shoot(state, "abxy-switch-layout")?;

    // 8) 换回 Xbox，验证可逆
    dispatch(state, engine, sink, UiEvent::Action(Action::SwapLayout));

    // 9) 英文模式
    dispatch(state, engine, sink, UiEvent::Action(Action::ModeToggle));
    dispatch(state, engine, sink, UiEvent::SetLobe(Lobe::N));
    dispatch(state, engine, sink, UiEvent::Cell(Slot::Top));
    dispatch(state, engine, sink, UiEvent::Cell(Slot::Left));
    shoot(state, "english-mode")?;

    // 10) 回车提交并隐藏
    dispatch(state, engine, sink, UiEvent::Action(Action::Commit));
    shoot(state, "commit-and-hide")?;

    println!("\n演示完成：{} 张截图在 {}", step, args.demo_dir.display());
    println!("累计上屏：`{}`", state.committed);
    Ok(())
}

fn drain_focus(
    focus: &mut FocusRuntime,
    state: &mut ImeState,
    engine: &dyn ImeEngine,
    sink: &mut Box<dyn OutputSink>,
    budget_ms: u64,
) {
    let deadline = Instant::now() + Duration::from_millis(budget_ms);
    while Instant::now() < deadline {
        if let Some(ev) = focus.poll() {
            dispatch(state, engine, sink, UiEvent::Focus(ev));
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// 处理一个 UI 事件并把副作用落到 sink / 终端。
fn dispatch(
    state: &mut ImeState,
    engine: &dyn ImeEngine,
    sink: &mut Box<dyn OutputSink>,
    ev: UiEvent,
) {
    let fx = state.handle(ev, engine);
    for effect in fx {
        match effect {
            SideEffect::Commit(text) => {
                sink.commit(&text);
                eprintln!("[commit] {text}");
            }
            SideEffect::LayoutSwapped(l) => eprintln!("[layout] ABXY 布局切换为 {}", l.name()),
            SideEffect::Notice(msg) => eprintln!("[notice] {msg}"),
            SideEffect::Show => eprintln!("[focus] 弹出"),
            SideEffect::Hide => eprintln!("[focus] 隐藏"),
            SideEffect::Repaint => {}
        }
    }
}

// ───────────────────────── 桌面 GUI 路径 ─────────────────────────

#[cfg(all(target_os = "linux", feature = "gui"))]
#[allow(clippy::too_many_arguments)]
fn run_gui(
    args: &Args,
    cfg: &Config,
    state: ImeState,
    focus: FocusRuntime,
    sink: Box<dyn OutputSink>,
    w: u32,
    h: u32,
    rotation: Rotation,
) -> Result<()> {
    gui::run(args, cfg, state, focus, sink, w, h, rotation)
}

#[cfg(not(all(target_os = "linux", feature = "gui")))]
#[allow(clippy::too_many_arguments)]
fn run_gui(
    _args: &Args,
    _cfg: &Config,
    _state: ImeState,
    _focus: FocusRuntime,
    _sink: Box<dyn OutputSink>,
    _w: u32,
    _h: u32,
    _rotation: Rotation,
) -> Result<()> {
    anyhow::bail!("本构建未启用 gui feature")
}

#[cfg(all(target_os = "linux", feature = "gui"))]
mod gui {
    use std::num::NonZeroU32;
    use std::path::PathBuf;
    use std::sync::{mpsc, Arc};
    use std::time::{Duration, Instant};

    use anyhow::{Context, Result};
    use winit::application::ApplicationHandler;
    use winit::dpi::PhysicalSize;
    use winit::event::{ElementState, WindowEvent};
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
    use winit::keyboard::{Key, NamedKey};
    use winit::platform::x11::{WindowAttributesExtX11, WindowType};
    use winit::window::{Window, WindowId, WindowLevel};

    use super::*;
    use juyan_ime::input::{gamepad, RawInput};

    #[allow(clippy::too_many_arguments)]
    pub fn run(
        args: &Args,
        cfg: &Config,
        state: ImeState,
        focus: FocusRuntime,
        sink: Box<dyn OutputSink>,
        w: u32,
        h: u32,
        rotation: Rotation,
    ) -> Result<()> {
        let fonts = FontStack::load(&cfg.font).context("加载字体失败")?;
        let engine = engine::build(&cfg.engine)?;
        let (tx, rx) = mpsc::channel::<RawInput>();
        let layout = build_layout(cfg, w, h, rotation);
        let anchor = Anchor::parse(&cfg.window.anchor).unwrap_or_default();

        // 手柄线程（evdev + gamecontrollerdb + 可选 EVIOCGRAB）
        let _gamepad = match gamepad::spawn(tx.clone(), &cfg.input, &cfg.keys) {
            Ok(h) => Some(h),
            Err(err) => {
                eprintln!("[juyan-ime] 手柄后端未启动：{err:#}");
                None
            }
        };

        let event_loop = EventLoop::new().context("创建事件循环失败（无显示服务器？）")?;
        event_loop.set_control_flow(ControlFlow::Wait);
        let mut app = App {
            cfg: cfg.clone(),
            state,
            focus,
            sink,
            engine,
            fonts,
            layout,
            anchor,
            rotation,
            rx,
            chord: keyboard::KeyChord::new(),
            window: None,
            surface: None,
            context: None,
            dirty: true,
            exit_requested: false,
            modifiers: winit::keyboard::ModifiersState::empty(),
            screenshot: args.screenshot.clone(),
        };
        event_loop.run_app(&mut app).context("事件循环异常退出")?;
        Ok(())
    }

    pub struct App {
        cfg: Config,
        state: ImeState,
        focus: FocusRuntime,
        sink: Box<dyn OutputSink>,
        engine: Box<dyn ImeEngine>,
        fonts: FontStack,
        layout: Layout,
        rotation: Rotation,
        anchor: Anchor,
        rx: mpsc::Receiver<RawInput>,
        chord: keyboard::KeyChord,
        window: Option<Arc<Window>>,
        surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
        context: Option<softbuffer::Context<Arc<Window>>>,
        dirty: bool,
        exit_requested: bool,
        modifiers: winit::keyboard::ModifiersState,
        screenshot: Option<PathBuf>,
    }

    impl App {
        fn apply_effects(&mut self, fx: Vec<SideEffect>) {
            for effect in fx {
                match effect {
                    SideEffect::Repaint => self.dirty = true,
                    SideEffect::Show => {
                        self.state.visible = true;
                        self.dirty = true;
                        if let Some(win) = self.window.as_ref() {
                            win.set_visible(true);
                        }
                    }
                    SideEffect::Hide => {
                        self.state.visible = false;
                        self.dirty = true;
                    }
                    SideEffect::Commit(text) => {
                        self.sink.commit(&text);
                        self.state.notice = Some(format!("上屏：{text}"));
                        self.dirty = true;
                    }
                    SideEffect::LayoutSwapped(_) => {
                        // 布局只影响格子徽标，状态机已更新，重绘即可
                        self.dirty = true;
                    }
                    SideEffect::Notice(_) => self.dirty = true,
                }
            }
        }

        fn present(&mut self) {
            let (Some(window), Some(surface)) = (self.window.as_ref(), self.surface.as_mut())
            else {
                return;
            };
            let size = window.inner_size();
            let (Some(nw), Some(nh)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
            else {
                return;
            };
            if surface.resize(nw, nh).is_err() {
                return;
            }
            let pixmap = renderer::render(&self.state, &self.layout, &self.fonts, &self.cfg.wheel);
            let rotated = renderer::apply_rotation(&pixmap, self.rotation);
            if let Some(path) = self.screenshot.take() {
                let _ = renderer::save_png(&rotated, &path);
            }
            let Ok(mut buffer) = surface.buffer_mut() else {
                return;
            };
            // 先把整块缓冲刷成不透明黑：任何未覆盖区域都不会是未初始化内存（花屏根因）
            for px in buffer.iter_mut() {
                *px = 0x0000_0000;
            }
            let bw = size.width as usize;
            let bh = size.height as usize;
            let (sw, sh) = (rotated.width() as usize, rotated.height() as usize);
            let src = rotated.data();
            if (sw, sh) == (bw, bh) {
                for (i, dst) in buffer.iter_mut().enumerate() {
                    let s = i * 4;
                    *dst = ((src[s] as u32) << 16) | ((src[s + 1] as u32) << 8) | src[s + 2] as u32;
                }
            } else if sw > 0 && sh > 0 && bw > 0 && bh > 0 {
                // 尺寸不一致（缩放因子变化 / 合成器改了尺寸）时按最近邻贴合，绝不留脏区
                for y in 0..bh {
                    let sy = (y * sh / bh).min(sh - 1);
                    for x in 0..bw {
                        let sx = (x * sw / bw).min(sw - 1);
                        let s = (sy * sw + sx) * 4;
                        buffer[y * bw + x] = ((src[s] as u32) << 16)
                            | ((src[s + 1] as u32) << 8)
                            | src[s + 2] as u32;
                    }
                }
            }
            let _ = buffer.present();
        }

        fn handle_raw(&mut self, raw: RawInput) {
            let ev = match raw {
                RawInput::Lobe(l) => UiEvent::SetLobe(l),
                RawInput::Cell(s) => UiEvent::Cell(s),
                RawInput::Action(a) => UiEvent::Action(a),
                RawInput::Stick { x, y } => UiEvent::Stick { x, y },
                RawInput::Quit => {
                    self.exit_requested = true;
                    return;
                }
            };
            let engine = self.engine.as_ref();
            let fx = self.state.handle(ev, engine);
            self.apply_effects(fx);
        }
    }

    impl ApplicationHandler for App {
        fn resumed(&mut self, el: &ActiveEventLoop) {
            if self.window.is_some() {
                return;
            }
            // 关键：用**物理像素**指定尺寸。LogicalSize 会被缩放因子放大，
            // 导致窗口比 Pixmap 大，未写入的区域就是"花屏"。
            let mut attrs = Window::default_attributes()
                .with_title(self.cfg.window.title.clone())
                .with_inner_size(PhysicalSize::new(
                    self.layout.logical_w,
                    self.layout.logical_h,
                ))
                // 不主动抢焦点 + 覆盖重定向 + Dock 类型：轮盘弹出不打断目标输入框
                .with_active(false)
                .with_resizable(false)
                .with_transparent(self.cfg.window.transparent)
                .with_decorations(self.cfg.window.decorations)
                .with_override_redirect(true)
                .with_x11_window_type(vec![WindowType::Dock]);
            if self.cfg.window.always_on_top {
                attrs = attrs.with_window_level(WindowLevel::AlwaysOnTop);
            }

            let window = Arc::new(match el.create_window(attrs) {
                Ok(w) => w,
                Err(err) => {
                    eprintln!("[juyan-ime] 创建窗口失败：{err}");
                    el.exit();
                    return;
                }
            });
            // 指针穿透：轮盘只是显示层，不拦截点击
            let _ = window.set_cursor_hittest(false);
            let context = match softbuffer::Context::new(window.clone()) {
                Ok(c) => c,
                Err(err) => {
                    eprintln!("[juyan-ime] softbuffer 上下文失败：{err}");
                    el.exit();
                    return;
                }
            };
            let surface = match softbuffer::Surface::new(&context, window.clone()) {
                Ok(s) => s,
                Err(err) => {
                    eprintln!("[juyan-ime] softbuffer 表面失败：{err}");
                    el.exit();
                    return;
                }
            };
            // 贴边定位：小窗只占屏幕一角，避免遮挡输入框
            if let Some(monitor) = window.current_monitor().or_else(|| el.primary_monitor()) {
                let msize = monitor.size();
                let wsize = window.outer_size();
                let x = msize.width.saturating_sub(wsize.width) / 2;
                let y = match self.anchor {
                    Anchor::Bottom => msize.height.saturating_sub(wsize.height),
                    Anchor::Center => msize.height.saturating_sub(wsize.height) / 2,
                    Anchor::Top => 0,
                };
                window.set_outer_position(winit::dpi::PhysicalPosition::new(x as i32, y as i32));
            }
            self.context = Some(context);
            self.surface = Some(surface);
            self.window = Some(window);
            self.dirty = true;
        }

        fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
            match event {
                WindowEvent::CloseRequested => el.exit(),
                WindowEvent::ScaleFactorChanged { .. } => {
                    if let Some(win) = self.window.as_ref() {
                        let size = win.inner_size();
                        self.layout = build_layout(
                            &self.cfg,
                            size.width.max(1),
                            size.height.max(1),
                            self.rotation,
                        );
                    }
                    self.dirty = true;
                }
                WindowEvent::Resized(size) => {
                    self.layout = build_layout(
                        &self.cfg,
                        size.width.max(1),
                        size.height.max(1),
                        self.rotation,
                    );
                    self.dirty = true;
                }
                WindowEvent::RedrawRequested => {
                    if self.dirty {
                        self.present();
                        self.dirty = false;
                    }
                }
                WindowEvent::ModifiersChanged(mods) => {
                    self.modifiers = mods.state();
                }
                WindowEvent::KeyboardInput { event, .. } => {
                    let Some(key) = map_key(&event.logical_key) else {
                        return;
                    };
                    if event.state == ElementState::Pressed {
                        // Ctrl+Q 退出（无边框叠加层没有关闭按钮）
                        if self.modifiers.control_key()
                            && matches!(key, keyboard::KeyId::Other)
                            && matches!(&event.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("q"))
                        {
                            self.exit_requested = true;
                            return;
                        }
                        if let Some(fev) = keyboard::focus_flags(key) {
                            // F9/F10/F11：模拟 FocusWatcher 的 Show/Hide/CommitReady
                            self.focus.trigger().send(fev);
                        } else {
                            for raw in keyboard::key_down(key, &mut self.chord, &self.cfg.keys) {
                                self.handle_raw(raw);
                            }
                        }
                    } else {
                        for raw in keyboard::key_up(key, &mut self.chord, &self.cfg.keys) {
                            self.handle_raw(raw);
                        }
                    }
                }
                _ => {}
            }
        }

        fn about_to_wait(&mut self, el: &ActiveEventLoop) {
            if self.exit_requested {
                el.exit();
                return;
            }
            while let Ok(raw) = self.rx.try_recv() {
                self.handle_raw(raw);
            }
            if let Some(ev) = self.focus.poll() {
                let engine = self.engine.as_ref();
                let fx = self.state.handle(UiEvent::Focus(ev), engine);
                self.apply_effects(fx);
            }
            if self.dirty {
                if let Some(win) = self.window.as_ref() {
                    win.request_redraw();
                }
            }
            // 按需重绘：可见时低频 tick，隐藏时彻底休眠
            if self.state.visible {
                el.set_control_flow(ControlFlow::WaitUntil(
                    Instant::now() + Duration::from_millis(16),
                ));
            } else {
                el.set_control_flow(ControlFlow::Wait);
            }
        }
    }

    fn map_key(key: &Key) -> Option<keyboard::KeyId> {
        use keyboard::KeyId::*;
        Some(match key {
            Key::Named(NamedKey::ArrowUp) => ArrowUp,
            Key::Named(NamedKey::ArrowDown) => ArrowDown,
            Key::Named(NamedKey::ArrowLeft) => ArrowLeft,
            Key::Named(NamedKey::ArrowRight) => ArrowRight,
            Key::Named(NamedKey::Tab) => Tab,
            Key::Named(NamedKey::Space) => Space,
            Key::Named(NamedKey::Backspace) => Backspace,
            Key::Named(NamedKey::Enter) => Enter,
            Key::Named(NamedKey::Escape) => Escape,
            Key::Named(NamedKey::F8) => F8,
            Key::Named(NamedKey::F9) => F9,
            Key::Named(NamedKey::F10) => F10,
            Key::Named(NamedKey::F11) => F11,
            Key::Character(s) => keyboard::KeyId::parse(s.as_str()),
            _ => keyboard::KeyId::Other,
        })
    }
}
