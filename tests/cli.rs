//! 端到端 CLI 验证：直接跑编译出的二进制，覆盖规格要求的两种分辨率与全部关键交互。
//!
//! 这些用例在无桌面环境（CI / KMSDRM 掌机 / 本机 NAS）同样可跑，因为 `--headless`
//! 走的是与桌面 GUI 完全相同的绘制与状态机代码路径。

use std::path::PathBuf;
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_juyan-ime")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("juyan-ime-test-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("创建临时目录");
    dir
}

fn is_png(path: &std::path::Path) -> bool {
    match std::fs::read(path) {
        Ok(bytes) => bytes.len() > 64 && &bytes[..8] == b"\x89PNG\r\n\x1a\n",
        Err(_) => false,
    }
}

#[test]
fn renders_both_spec_resolutions() {
    let dir = temp_dir("resolutions");
    for (w, h) in [(640u32, 480u32), (1280, 720)] {
        let out = dir.join(format!("frame-{w}x{h}.png"));
        let status = Command::new(bin())
            .args([
                "--headless",
                "--mode",
                "stdout",
                "--width",
                &w.to_string(),
                "--height",
                &h.to_string(),
                "--screenshot",
            ])
            .arg(&out)
            .status()
            .expect("运行 juyan-ime");
        assert!(status.success(), "{w}×{h} 运行失败");
        assert!(is_png(&out), "{w}×{h} 未产出有效 PNG: {}", out.display());
    }
}

#[test]
fn print_layout_reports_breakpoints() {
    let wide = Command::new(bin())
        .args(["--print-layout", "--width", "1280", "--height", "720"])
        .output()
        .expect("运行 --print-layout");
    let text = String::from_utf8_lossy(&wide.stdout);
    assert!(wide.status.success());
    assert!(text.contains("1280×720"));
    assert!(text.contains("轮盘外径"), "{text}");
    assert!(text.contains("窗口策略"), "{text}");

    let compact = Command::new(bin())
        .args(["--print-layout", "--width", "640", "--height", "480"])
        .output()
        .expect("运行 --print-layout");
    let text = String::from_utf8_lossy(&compact.stdout);
    assert!(text.contains("LowRes"), "640×480 应为低分清晰模式:\n{text}");
    assert!(text.contains("只占屏幕"), "应报告轮盘占屏比例:\n{text}");
    assert!(text.contains("Wheel"), "默认应是小窗策略:\n{text}");
}

#[test]
fn demo_runs_full_interaction_and_writes_screenshots() {
    let dir = temp_dir("demo");
    let out = Command::new(bin())
        .args(["--headless", "--mode", "stdout", "--demo", "--demo-dir"])
        .arg(&dir)
        .current_dir(&dir)
        .output()
        .expect("运行 --demo");
    assert!(
        out.status.success(),
        "demo 失败: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    // 声韵两码、候选、布局互换、英文、回车 全部走通
    assert!(stdout.contains("initial-sh"), "{stdout}");
    assert!(stdout.contains("final-sha"), "{stdout}");
    assert!(stdout.contains("abxy-switch-layout"), "{stdout}");
    assert!(stdout.contains("english-mode"), "{stdout}");
    assert!(stdout.contains("累计上屏"), "{stdout}");
    let pngs: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().map(|x| x == "png").unwrap_or(false))
        .collect();
    assert!(pngs.len() >= 10, "截图数量 {} 偏少", pngs.len());
}

#[test]
fn example_config_is_printed_and_valid_toml() {
    let out = Command::new(bin())
        .arg("--print-example-config")
        .output()
        .expect("运行 --print-example-config");
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    let parsed: toml::Value = toml::from_str(&text).expect("示例配置必须是合法 TOML");
    assert_eq!(parsed["input"]["abxy_layout"].as_str(), Some("xbox"));
    assert_eq!(parsed["focus"]["debounce_ms"].as_integer(), Some(120));
}

#[test]
fn emit_focus_drives_visibility_state() {
    let dir = temp_dir("focus");
    let shot = dir.join("hidden.png");
    let out = Command::new(bin())
        .args([
            "--headless",
            "--mode",
            "stdout",
            "--width",
            "640",
            "--height",
            "480",
            "--emit-focus",
            "hide",
            "--screenshot",
        ])
        .arg(&shot)
        .output()
        .expect("运行 --emit-focus hide");
    assert!(out.status.success());
    assert!(is_png(&shot));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("可见 false"), "hide 后应不可见:\n{stdout}");
}
