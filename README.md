# 巨眼输入法 · juyan-ime

面向 **Linux 开源掌机**（Nintendo Switch 刷 Ubuntu、640×480 / 720×720 ARM64 复古掌机、
1280×800 x86 掌机）的 **单花瓣轮盘（Daisywheel）声韵两码中文输入法**。

纯 Rust、无 GPU 依赖；界面**只有花瓣**——小窗贴底、低不透明度，不挡输入框。

[![CI](https://github.com/John-L-CN/juyan-ime/actions/workflows/ci.yml/badge.svg)](https://github.com/John-L-CN/juyan-ime/actions/workflows/ci.yml)
![license](https://img.shields.io/badge/license-MIT-blue)
![rust](https://img.shields.io/badge/rust-1.75%2B-orange)

![1280×720 叠加层](docs/screenshots/overlay-1280x720.png)

## 目录

- [v0.2 的变化](#v02-的变化)
- [快速开始](#快速开始)
- [Nintendo Switch（Ubuntu）](#nintendo-switchubuntu)
- [键位表](#键位表)
- [ABXY 布局互换（Xbox ↔ Switch）](#abxy-布局互换xbox--switch)
- [焦点自动弹出](#焦点自动弹出)
- [配置](#配置)
- [架构与选型](#架构与选型)
- [测试](#测试)
- [路线图](#路线图)

## v0.2.1 修复（实机反馈）

| 问题 | 原因 | 修复 |
|---|---|---|
| 白色背景下几乎看不见 | 默认 `opacity = 0.55` 太透，浅色文字叠浅底 | 默认改 **0.90**；花瓣加深 + 外圈投影；方向标签自带深色底片；文字提亮 |
| 花屏（大片彩色噪点） | 窗口用 `LogicalSize` 建，被缩放因子放大后 **Pixmap 比窗口小**，未写入区域是未初始化内存 | 改用 **`PhysicalSize`**；每帧先把整块缓冲刷黑；尺寸不一致时按最近邻贴合，绝不留脏区 |
| 手柄没反应 / 无法退出 | 设备选择过严（要求同时有 SOUTH+EAST）、权限失败只静默；且没有退出路径 | 放宽到"任意 ABXY 或摇杆"并优先带摇杆的设备；启动即打印设备名/失败原因；新增 `--list-inputs`；新增 **Ctrl+Q** 与 **手柄 Select+Start** 退出 |

![白底可读性](docs/screenshots/overlay-white-bg.png)

## v0.2 的变化

| 之前 | 现在 |
|---|---|
| 全屏面板：顶部输入框 + 候选栏 + 底栏 + 轮盘 | **只有花瓣轮盘**（+ 单行候选），左右留空 |
| 轮盘 0.72·U | **0.58–0.60·U**，可调 |
| 窗口铺满屏幕 | **小窗只包住轮盘**（`window.fit = "wheel"`），贴底居中 |
| 不透明深色卡片 | **低不透明度**（`wheel.opacity = 0.55`），背后文字仍可见 |
| 无边框、置顶、指针穿透 | 保留，并新增 `anchor = bottom/center/top` |

![640×480](docs/screenshots/overlay-640x480.png)

## 快速开始

```bash
sudo apt install build-essential pkg-config libx11-xcb-dev libxcb1-dev \
                 libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev fonts-noto-cjk

cargo build --release
cargo test

# 1280×720（Switch / x86 掌机常见）
cargo run -- --width 1280 --height 720
# 640×480（低分复古掌机）
cargo run -- --width 640 --height 480
# 无桌面（KMSDRM / CI）：只渲染一帧并导出 PNG
cargo run -- --width 640 --height 480 --headless --screenshot /tmp/juyan.png
# 完整交互演示（焦点弹出 → 声韵两码 → 候选 → 上屏 → 布局互换 → 英文 → 回车）
cargo run -- --demo --demo-dir screenshots
# 本机会话 / 自动弹出可用性诊断
cargo run -- --diagnose
```

没有 `DISPLAY`/`WAYLAND_DISPLAY` 时自动降级为无桌面渲染，所以纯命令行机器也能跑通并出图。

键盘调试：方向键/`WASD` 选花瓣（相邻两键同按=对角）、`1..8` 直选花瓣、
`I J K L` = 上/左/下/右 实体键、`Tab/Space/Backspace/Enter/Esc` = `LT/RB/LB/Start/Select+B`、
`F8` 换 ABXY 布局、`F9/F10/F11` 模拟焦点 `Show/Hide/CommitReady`。

## Nintendo Switch（Ubuntu）

已交叉编译 aarch64 版本（glibc ≥ 2.34，Ubuntu 22.04/23.10/24.04 均可）：

```bash
# 在 Debian/Ubuntu 主机上打包
rustup target add aarch64-unknown-linux-gnu
sudo apt install gcc-aarch64-linux-gnu
sudo dpkg --add-architecture arm64
sudo apt install libx11-xcb-dev:arm64 libxcb1-dev:arm64 libx11-dev:arm64
scripts/package-switch.sh 0.2.0      # → dist/juyan-ime-0.2.0-aarch64-linux.tar.gz
```

Switch 上：

```bash
tar -xzf juyan-ime-0.2.0-aarch64-linux.tar.gz
mv juyan-ime-0.2.0-aarch64-linux ~/juyan-ime && cd ~/juyan-ime
./juyan-ime --diagnose     # 先确认自动弹出走哪条路
./run.sh                   # 小窗轮盘出现在屏幕底部
```

细节（udev 权限、开机自启、Joy-Con 配对、排错）见
[dist/switch/README-SWITCH.md](dist/switch/README-SWITCH.md)。

## 键位表

声母盘（顺时针小学拼音顺序，数组顺序 `[上, 左, 右, 下]`）：

| 花瓣 | 上 | 左 | 右 | 下 |
|---|---|---|---|---|
| N  | b | p | m | f |
| NE | d | t | n | l |
| E  | g | k | h | — |
| SE | j | q | x | — |
| S  | zh | ch | sh | r |
| SW | z | c | s | — |
| W  | — | y | w | — |
| NW | Ø | Ø | Ø | Ø（零声母，任意键进入韵母态） |

韵母盘（顺时针分区 + 鼻韵母十字同位镜像）：

| 花瓣 | 上 | 左 | 右 | 下 |
|---|---|---|---|---|
| N  | a | o | e | er |
| NE | i | u | ü | üe |
| E  | ai | ei | ao | ou |
| SE | an | en | ang | eng |
| S  | ia | ie | iao | iu |
| SW | ian | in | iang | ing |
| W  | ua | uo | uai | ui |
| NW | uan | un | uang | **ong / iong**（按声母动态） |

英文盘 `N:[a,b,c,d] NE:[e,f,g,h] E:[i,j,k,l] SE:[m,n,o,p] S:[q,r,s,t] SW:[u,v,w,x] W:[y,z,.,/] NW:[@,-,_,:]`；
数字/标点盘 `N:[1,2,3,4] NE:[5,6,7,8] E:[9,0,.,-]`，其余 5 瓣高频标点（中英自动全角/半角），
`LT` 再按一次切到快捷短语页（默认 `192.168.`、`https://`、`你好`…）。

| 按键 | 动作 |
|---|---|
| `L3` / `Select` | 中 / 英切换 |
| `LT` | 数字标点盘 / 快捷短语盘 |
| `LB` | 退格（韵母态优先撤销声母） |
| `RB` | 空格 / 首选候选上屏 |
| `RT` | 候选翻页 / 英文 Shift |
| `D-Pad 左/右` | 切换选中候选 |
| `R3` | **ABXY 布局互换** |
| `Start` | 回车提交并隐藏 |
| `Select + B` | 取消 / 隐藏 |
| **`Select + Start`** | **退出程序**（叠加层没有关闭按钮） |
| **`Ctrl + Q`**（键盘） | **退出程序** |

## ABXY 布局互换（Xbox ↔ Switch）

```text
        Xbox                Switch
         Y                    X
      X     B              Y     A
         A                    B
```

* 逻辑层只认**物理方位** `Slot::{Top,Left,Right,Bottom}`，标签只是显示；
* `abxy_layout = "xbox" | "switch" | "playstation" | "dots"`，运行期 `R3`/`F8` 一键互换；
* `abxy_source = "position"`（内核 `BTN_SOUTH/EAST/NORTH/WEST`，推荐）或 `"letter"`
  （驱动按字母上报时按布局反查）；
* 顶栏徽标与四格小徽标同步变化，按下实体键永远命中它**所在方位**的格子。

![Switch 布局](docs/screenshots/overlay-switch-layout.png)

## 焦点自动弹出

`--diagnose` 输出本机会话与可用路径：

| 会话 | 自动弹出 | 说明 |
|---|---|---|
| **X11 / Xorg** | ✅ AT-SPI2 | `object:state-changed:focused` + 角色过滤（`onboard` 同款） |
| **wlroots Wayland**（Sway/labwc/Hyprland） | ✅ `zwp_input_method_v2` | 需由合成器把本程序作为 IME 启动 |
| **KDE KWin Wayland** | ✅ `zwp_input_method_v2` | 同上 |
| **GNOME / mutter Wayland** | ⚠️ 需 IBus 引擎（路线图） | 外部进程拿不到焦点事件；建议切 Xorg 会话 |
| 无桌面（KMSDRM/SSH） | ✅ 手柄热键 / stdin | `show` / `hide` / `commit` |

所有后端共用 `FocusWatcher` trait + **120ms 状态防抖**，合成器抖动不会让轮盘闪烁。

## 配置

```bash
cp config.example.toml config.toml
cargo run -- --print-example-config     # 打印内嵌示例
```

关键项：

```toml
[window]
fit = "wheel"        # wheel = 小窗只包轮盘；screen = 铺满
anchor = "bottom"    # bottom / center / top
transparent = true   # 向合成器请求透明
always_on_top = true
decorations = false

[wheel]
outer_ratio = 0.60   # 轮盘外径 / 屏幕短边
hub_ratio = 0.30     # 中心圆直径 / 轮盘外径
opacity = 0.55       # 越低越透（0.2 ~ 1.0）
glow = true          # H ≤ 480 自动关闭

[input]
abxy_layout = "xbox"
abxy_source = "position"
deadzone = 0.35
angle_hysteresis_deg = 4.0
grab = false         # EVIOCGRAB 独占
```

CLI：`--width/--height`、`--rotation`、`--fit wheel|screen`、`--anchor bottom|center|top`、
`--opacity 0.2..1.0`、`--layout xbox|switch|playstation|dots`、`--grab-input`、
`--headless`、`--demo`、`--diagnose`、`--screenshot`、`--screenshot-bg`、`--screenshot-raw`、
`--emit-focus show|hide|commit`、`--list-inputs`（列手柄设备与能力）、`--diagnose`、
`--print-layout`、`--print-example-config`。

> **透明度说明**：`softbuffer` 的缓冲格式是 XRGB（无 alpha 通道），窗口四角仍是深色底。
> 逐像素真透明需要 ARGB 后端（`wl_shm` ARGB8888 + layer-shell），已列入路线图；
> 现阶段用「小窗 + 低不透明度 + 指针穿透」实现不挡输入框。

## 架构与选型

```
 gamepad/keyboard ──RawInput──▶ state.rs（状态机 + 死区 + 角度滞回）──SideEffect──▶ output.rs
 focus/{wayland,x11_dbus,fallback,sim} ──FocusEvent(120ms 防抖)──▶      │
                                                                        ▼
                                                     renderer.rs（tiny-skia + ab_glyph）
                                                                        │
                                                            softbuffer（桌面）/ PNG（KMSDRM/CI）
```

| 模块 | 职责 |
|---|---|
| `pinyin_table.rs` | 声母/韵母/英文/数字标点固定表 + 合法拼合校验 + `ong/iong` 动态格 |
| `state.rs` | 声韵两码状态机、候选分页、摇杆死区/滞回 |
| `layout.rs` | 纯数学几何：`U = min(W,H)`、花瓣不重叠约束、小窗尺寸、停靠 |
| `renderer.rs` | 软件光栅、覆盖率文字、低不透明度、No-Focus 窗口、按需重绘 |
| `focus/` | 三后端 + 防抖 + 会话探测（`probe.rs`） |
| `input/` | evdev 手柄、gamecontrollerdb、键盘模拟、`EVIOCGRAB` RAII |
| `output.rs` | stdout / Wayland VK / Fcitx5 / 剪贴板 |
| `engine.rs` | `ImeEngine` + 离线词库 + librime 接入点 |

渲染选 `tiny-skia + ab_glyph + softbuffer`：ARM64 掌机常无可用 GPU，纯 CPU 光栅零依赖，
桌面与 KMSDRM 共用同一份 `render()`；文字用 `ab_glyph` 覆盖率光栅（CJK 重叠笔画不会挖空）。

## 测试

```bash
cargo test      # 88 单元测试 + 5 端到端 CLI 用例
```

覆盖：`ong/iong` 动态格、`ü/üe`、零声母 12 韵母、非法音节拦截、五组分辨率几何
（花瓣不重叠、格子内切花瓣、小窗尺寸收敛）、摇杆死区与角度滞回、候选翻页、
ABXY 互换可逆、焦点 120ms 防抖、会话探测、`gamecontrollerdb` 解析。

## 路线图

- [ ] ARGB 后端（`wl_shm` ARGB8888 + `zwlr_layer_shell_v1`）→ 逐像素真透明
- [ ] IBus 引擎后端 → GNOME Wayland 下自动弹出
- [ ] `zwp_input_method_v2` 状态机文本 → `commit_string` 接线
- [ ] KMSDRM 直写 `/dev/fb0` / `drm` dumb buffer
- [ ] librime 整句输入、模糊音、用户词频

## 许可证

MIT，见 [LICENSE](LICENSE)。
