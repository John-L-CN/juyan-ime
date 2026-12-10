# 巨眼输入法 · juyan-ime

面向 **Linux 开源掌机**（640×480 / 720×720 ARM64 复古掌机、1280×800 x86 掌机）的
**单花瓣轮盘（Daisywheel）声韵两码中文输入法**。纯 Rust，无 GPU 依赖，苹果风简约界面。

[![CI](https://github.com/John-L-CN/juyan-ime/actions/workflows/ci.yml/badge.svg)](https://github.com/John-L-CN/juyan-ime/actions/workflows/ci.yml)
![license](https://img.shields.io/badge/license-MIT-blue)
![rust](https://img.shields.io/badge/rust-1.75%2B-orange)

![1280×720 宽屏](docs/screenshots/wide-1280x720-final.png)

---

## 目录

- [特性](#特性)
- [快速开始](#快速开始)
- [键位表](#键位表)
- [ABXY 布局互换（Xbox ↔ Switch）](#abxy-布局互换xbox--switch)
- [架构](#架构)
- [技术选型](#技术选型)
- [分辨率自适应](#分辨率自适应)
- [配置](#配置)
- [命令行](#命令行)
- [测试](#测试)
- [路线图](#路线图)

## 特性

- **单轮盘 8 方向**：屏幕只渲染 1 个花瓣轮盘（N/NE/E/SE/S/SW/W/NW），每瓣内 4 格严格按
  **物理十字方位 `[上, 左, 右, 下]`** 排布。
- **声韵两码**：先选声母（含 NW 零声母直通瓣），中心圆放大显示当前声母，轮盘就地切为韵母盘；
  韵母位置固定不变，**非法韵母实时置灰且逻辑层拦截**。
- **动态 `ong/iong` 同格**：`j/q/x` 显示 `iong`，`d/t/n/l/g/k/h/zh/ch/r/z/c/s/y` 显示 `ong`，其余置灰。
- **`ü` 家族规则**：`j/q/x/y` 下 `u` 高亮（`ju/qu/xu/yu`）、`ü` 作为容错别名；`n/l` 严格区分 `u` 与 `ü`。
- **零声母**只高亮 `a o e er ai ei ao ou an en ang eng`。
- **ABXY 物理对应 + 布局互换**：Xbox ↔ Switch 一键互换，标签跟着**实体键外壳的印字**走，
  上下左右永远命中同一物理方位的格子（详见下节）。
- **焦点自动弹出**：`FocusWatcher` 三后端（Wayland `zwp_input_method_v2` / X11 D-Bus AT-SPI2+Fcitx5 /
  KMSDRM 降级），内置 **120ms 状态防抖**，并强制 **No-Focus** 悬浮窗口（不抢目标输入框焦点）。
- **手柄独占**：`EVIOCGRAB` RAII 守卫，轮盘期间按键不穿透，隐藏即释放。
- **纯相对尺寸**：`U = min(W, H)` 唯一基准，无硬编码像素；双断点布局 + `H ≤ 480` 低分清晰模式；
  支持 `rotation = 0/90/180/270`、事件驱动按需重绘。
- **离线词库 + librime 接入点**：`ImeEngine` trait + `ChainedEngine`，插到链首即可接 librime。

| 640×480（方屏 / 低分清晰） | 720×720 | 1280×800 |
|---|---|---|
| 顶部两行堆叠、纯色块、整数像素 | Compact 断点 | Wide 断点、输入框与候选词左右并排 |

![640×480](docs/screenshots/compact-640x480-final.png)

## 快速开始

```bash
# 依赖（Debian/Ubuntu，桌面窗口用；KMSDRM 掌机可跳过 X11/Wayland 部分）
sudo apt install build-essential pkg-config libx11-xcb-dev libxcb1-dev \
                 libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev

# 构建 / 测试
cargo build --release
cargo test

# 宽屏（输入框与候选词左右并排）
cargo run -- --width 1280 --height 720

# 方屏（顶部两行堆叠 + 低分清晰模式）
cargo run -- --width 640 --height 480

# 无桌面（KMSDRM / CI / 无 X11）：渲染一帧并导出 PNG
cargo run -- --width 640 --height 480 --headless --screenshot /tmp/juyan-640.png

# 完整交互演示：焦点弹出 → 声韵两码 → 候选翻页 → 上屏 → 布局互换 → 英文 → 回车
cargo run -- --demo --demo-dir screenshots
```

> 桌面端没有 `DISPLAY`/`WAYLAND_DISPLAY` 时会自动降级为无桌面渲染，所以
> `cargo run -- --width 640 --height 480` 在纯命令行机器上也能跑通并产出截图。

键盘调试（PC 上完整跑通所有交互）：

| 键盘 | 作用 |
|---|---|
| 方向键 / `WASD` | 选花瓣（相邻两键同按 = 对角瓣） |
| `1`..`8` | 直接选 `N NE E SE S SW W NW` |
| `I J K L` | 模拟 ABXY **上 / 左 / 下 / 右** 四颗实体键 |
| `Tab` `Space` `Backspace` `Enter` `Esc` | `LT` `RB` `LB` `Start` `Select+B` |
| `F8` | **ABXY 布局互换（Xbox ↔ Switch）** |
| `F9` / `F10` / `F11` | 模拟 `FocusEvent::Show / Hide / CommitReady` |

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

英文盘：`N:[a,b,c,d] NE:[e,f,g,h] E:[i,j,k,l] SE:[m,n,o,p] S:[q,r,s,t] SW:[u,v,w,x] W:[y,z,.,/] NW:[@,-,_,:]`。

数字/标点盘：`N:[1,2,3,4] NE:[5,6,7,8] E:[9,0,.,-]`，其余 5 瓣放高频标点（**随中英状态自动全角/半角**），
`LT` 再按一次切到可自定义的快捷短语页（默认含 `192.168.`、`https://`、`你好`…）。

默认功能键（`config.toml` 可全量重绑定）：

| 按键 | 动作 |
|---|---|
| `L3` / `Select` | 中 / 英模式切换 |
| `LT` | 数字标点盘 / 快捷短语盘 |
| `LB` | 退格（韵母态优先撤销声母回到声母态） |
| `RB` | 空格 / 确认首选候选上屏 |
| `RT` | 中文候选翻页 / 英文 Shift 大小写 |
| `D-Pad 左/右` | 切换选中候选词 |
| `R3` | **ABXY 布局互换** |
| `Start` | 回车提交并隐藏 |
| `Select + B` | 取消 / 隐藏 |

## ABXY 布局互换（Xbox ↔ Switch）

掌机的 ABXY 是一颗菱形十字的四颗实体键，厂商只是**印字不同**：

```text
        Xbox                Switch
         Y                    X
      X     B              Y     A
         A                    B
```

所以「上 / 左 / 右 / 下」是**物理事实**，`A/B/X/Y` 只是**标签**。本项目把两者彻底分离：

| 概念 | 位置 | 说明 |
|---|---|---|
| 物理方位 | `input::abxy::Slot` | `Top / Left / Right / Bottom`，逻辑层只认它，**永不随布局变化** |
| 标签布局 | `config::AbxyLayout` | `xbox` / `switch` / `playstation` / `dots`，只决定屏幕上的字形 |
| 上报语义 | `config::AbxySource` | `position`（内核 `BTN_SOUTH/EAST/NORTH/WEST`，推荐）或 `letter`（驱动按字母上报，按布局反查方位） |

**互换只换标签，不换命中**：无论当前是 Xbox 还是 Switch 布局，按下实体键命中的永远是它
**所在方位**的格子；屏幕上的字母跟着外壳印字走。

```toml
[input]
abxy_layout = "switch"   # 或 "xbox" / "playstation" / "dots"
```

运行期随时互换：`R3`（默认绑定 `swap_layout`，可改）或键盘 `F8`。互换后顶栏徽标立即显示
`[中] Switch` / `[中] Xbox`，四格内的小徽标同步变成 `X Y A B`。

`dots` 布局把徽标换成 `▲ ◀ ▶ ▼`，适合印字磨损或双机混用的掌机。

> 若你的驱动按**字母**上报（部分蓝牙 Switch 手柄），把 `abxy_source = "letter"`，
> 并按手感把 `abxy_layout` 设成与手柄外壳一致，即可获得同样的“按哪个字母命中哪个字母格子”的效果。

## 架构

```
            ┌──────────────┐   RawInput    ┌──────────────┐  UiEvent   ┌──────────────┐
 gamepad ──▶│ input/{evdev,  │──────────────▶│   state.rs   │───────────▶│  renderer.rs │
 keyboard──▶│ keyboard}     │               │ 状态机 + 死区 │  SideEffect │ tiny-skia    │
            └──────────────┘               │ + 角度滞回    │◀───────────│ + softbuffer │
                                           └──────┬───────┘            └──────────────┘
 focus/{wayland,x11_dbus,fallback,sim} ──FocusEvent─▶│ (120ms 防抖)
                                                    ▼
                                            engine.rs (ImeEngine / 离线词库 / librime 接入点)
                                                    │
                                                    ▼
                                            output.rs (stdout / Wayland VK / Fcitx5 / 剪贴板)
```

| 模块 | 职责 |
|---|---|
| `src/pinyin_table.rs` | 声母/韵母/英文/数字标点固定表 + 现代汉语合法拼合校验 + `ong/iong` 动态格 |
| `src/config.rs` | `config.toml` 全量配置（含按键重绑定、ABXY 布局） |
| `src/input/abxy.rs` | 物理方位抽象、Xbox/Switch 布局互换、字母反查 |
| `src/layout.rs` | 纯数学响应式几何（双断点、低分屏、旋转、命中测试） |
| `src/state.rs` | 状态机、摇杆死区 + 角度滞回、候选词管理 |
| `src/engine.rs` | `ImeEngine` trait + 离线词库 + `ChainedEngine`（librime 接入点） |
| `src/focus/` | `FocusWatcher` 三后端 + 120ms 防抖 + 模拟触发器 |
| `src/input/` | evdev 手柄、`gamecontrollerdb`、PC 键盘模拟、`EVIOCGRAB` RAII |
| `src/output.rs` | `OutputSink` 四实现（stdout / Wayland / Fcitx5 / 剪贴板） |
| `src/renderer.rs` | 苹果风软件光栅 + No-Focus 窗口 + 按需重绘 + 离屏 PNG |

原则：**核心状态机、几何布局、渲染后端、平台焦点后端彻底解耦**，状态机不依赖任何 GUI/平台 API，
因此 PC、掌机、单元测试跑的是同一套逻辑。

## 技术选型

### 渲染栈：`tiny-skia` 光栅 + `ab_glyph` 文字 + `softbuffer` 呈现

| 需求 | 结论 |
|---|---|
| ARM64 复古掌机常无可用 GLES/Mali 驱动 | 纯 CPU 光栅，零 GPU 依赖 |
| 1280×800 x86 掌机要 60fps | 单帧 ≈ 3ms（tiny-skia 已 SIMD 优化） |
| 桌面调试与 KMSDRM 共用一套绘制 | 绘制只产出 `Pixmap`，呈现层可替换 |
| 中文与苹果风圆角/柔光 | `ab_glyph` 直接吃 `.ttf/.otf/.ttc`；tiny-skia 自带抗锯齿路径与渐变 |

不用 `wgpu`/`iced`/`egui`：它们的 GPU 与字体/主题栈在低端掌机上不可控、体积大、启动慢；
不用 `sdl2`：需要 C 依赖与窗口焦点语义，反而更难做 No-Focus。

### 焦点栈

| 场景 | 后端 | Crate |
|---|---|---|
| Wayland（优先） | `zwp_input_method_v2` 的 `activate / deactivate` | `wayland-client` + `wayland-protocols`（`wayland-im` feature） |
| X11 桌面 | AT-SPI2 `object:state-changed:focused` + Fcitx5 `Controller1` 上下文信号 | `zbus`（`dbus` feature，同步 `MessageIterator`） |
| KMSDRM / 无桌面 | 手柄热键唤起 + stdin 控制 + 独立 OSK（stdout） | 标准库 |
| 调试 / 测试 | 键盘 `F9/F10/F11`、`--emit-focus` | 内部 `mpsc` |

**No-Focus 弹窗**：X11 用 `override_redirect(true)` + `_NET_WM_WINDOW_TYPE= Dock` +
从不调用 `focus_window()` + `set_cursor_hittest(false)`；Wayland 端 production 建议用
`smithay-client-toolkit` 建 `zwlr_layer_shell_v1` Overlay 层并设 `KeyboardInteractivity::None`
（winit 不暴露 layer-shell，因此本实现以 `with_active(false)` 近似并保留同一 `render()`）。
轮盘激活期间用 `EVIOCGRAB` 独占手柄，隐藏即 `ungrab`。

## 分辨率自适应

- 唯一基准 `U = min(W, H)`：轮盘外径 `0.72·U`、中心圆直径 `0.20·U`，字号/间距全部按 `U` 推导。
- `W/H ≥ 1.5` → Wide：输入框与候选词左右并排；否则 Compact：顶部两行堆叠。
- `H ≤ 480` → LowRes：关闭柔光、纯色高对比块、整数像素对齐、底栏精简。
- `rotation = 90/270` 时逻辑画布交换宽高，渲染层最后做像素旋转。
- 8 瓣相邻圆心距必须 ≥ `2r`（`petal_r ≤ 0.2767·outer_r`），保证格子不压字；有单测守护。

## 配置

```bash
cp config.example.toml config.toml     # 全部字段可省略，省略即默认值
cargo run -- --print-example-config    # 直接打印内嵌示例
```

```toml
[input]
deadzone = 0.35
angle_hysteresis_deg = 4.0
abxy_layout = "xbox"        # xbox / switch / playstation / dots
abxy_source = "position"    # position（推荐）/ letter
grab = false                # EVIOCGRAB 独占

[focus]
backend = "auto"            # auto / wayland / x11 / fallback
debounce_ms = 120

[keys]
r3 = "swap_layout"          # ← 布局互换热键，可改/可禁用
lb = "backspace"
```

## 命令行

```text
--width / --height      分辨率（默认 1280×720）
--rotation 0|90|180|270 旋转
--mode auto|gui|stdout  运行模式
--daemon                不开窗，只看焦点事件并上屏
--grab-input            激活时 EVIOCGRAB 独占手柄
--layout xbox|switch|playstation|dots
--headless              强制无桌面渲染
--demo / --demo-dir     跑完整交互脚本并逐帧导出 PNG
--emit-focus show|hide|commit   直接注入焦点事件（可多次）
--print-layout          打印几何自检表
--print-example-config  打印示例配置
```

## 测试

```bash
cargo test        # 82 单元测试 + 5 端到端 CLI 用例
```

覆盖重点：`ong/iong` 动态格、`ü/üe` 省写与严格区分、零声母 12 韵母、非法音节拦截、
三套分辨率布局（640×480 / 720×720 / 1280×720）不越界不压字、摇杆死区与角度滞回、
候选翻页、布局互换可逆、焦点 120ms 防抖、ABXY 字母语义、`gamecontrollerdb` 解析。

无桌面验证：

```bash
cargo run -- --width 640  --height 480  --headless --screenshot /tmp/a.png
cargo run -- --width 1280 --height 720  --headless --screenshot /tmp/b.png
cargo run -- --demo --demo-dir screenshots
```

## 路线图

- [ ] `wayland-im`：把状态机上屏文本接到 `commit_string`（现已完成 `activate/deactivate/done/unavailable` 派发）
- [ ] `zwp_virtual_keyboard_v1` 真实注入（当前输出到 stdout 兜底）
- [ ] KMSDRM 直写 `/dev/fb0` 与 `drm` dumb-buffer 后端
- [ ] librime（`rime-sys`）整句输入与词组候选
- [ ] 拼音缩写/模糊音容错、常用词学习（用户词频）

## 许可证

MIT，见 [LICENSE](LICENSE)。
