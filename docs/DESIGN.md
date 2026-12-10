# 巨眼输入法 · 设计说明

> 本文对应交付要求中的「简要说明 Linux 渲染栈与焦点监听 + 不抢焦点弹窗的 Crate 选型与实现要点」，
> 并补上声韵合法性表、状态机事件表与几何推导，便于后续维护者接手。

## 1. Linux 渲染栈选型

| 方案 | 结论 | 原因 |
|---|---|---|
| `wgpu` / `iced` / `egui` | 不采用 | 需要可用 GPU + 现代驱动；ARM64 复古掌机常见只有 `fbdev`/`KMSDRM`，且体积与启动开销大 |
| `sdl2` / `SDL3` | 不采用 | C 依赖、字体/主题需另配，No-Focus 语义难以精细控制 |
| **`tiny-skia` + `ab_glyph` + `softbuffer`** | 采用 | 纯 CPU 光栅（SIMD 优化）、无 GPU 依赖、`Pixmap` 与呈现层解耦，桌面与 KMSDRM 共用同一份绘制代码 |

**绘制管线**（`src/renderer.rs`）：

1. `tiny_skia::Pixmap`（逻辑尺寸）→ 渐变背景 → 顶部输入/候选区 → 8 花瓣 + 32 格 → 中心圆 → 底栏提示；
2. 文字：`ab_glyph` 的 `outline_glyph().draw(|x,y,coverage| ...)` 得到覆盖率，逐像素 alpha 混合。
   不使用手写轮廓转路径，是因为 CJK 字体普遍存在**重叠笔画轮廓**，非零环绕与奇偶环绕都可能挖空；
   覆盖率光栅对所有字体天然正确，且不依赖字体引擎；
3. 旋转：`apply_rotation()` 对像素做 90/180/270 变换，几何始终在逻辑坐标系计算；
4. 呈现（桌面）：`winit 0.30` 窗口 + `softbuffer 0.4` 的 `Surface`，把 `Pixmap` 的 RGBA 转成
   `0x00RRGGBB` 写入 `Buffer` 后 `present()`；
5. 呈现（无桌面 / KMSDRM）：同一条 `render()` 结果直接 `save_png()` 或（后续）写 framebuffer。

**按需重绘**：状态机产生脏标记才 `request_redraw()`；`ControlFlow::Wait` 在隐藏时彻底休眠，
可见时用 `WaitUntil(now + 16ms)` 驱动吐司/动画类刷新。

## 2. 焦点监听 + 不抢焦点弹窗

### 2.1 统一抽象

```rust
pub trait FocusWatcher: Send {
    fn poll(&mut self) -> Option<FocusEvent>;   // 非阻塞
    fn backend_name(&self) -> &'static str;
}

pub enum FocusEvent { Show, Hide, CommitReady }
```

所有后端线程只做一件事：把 `FocusEvent` 推进 `mpsc` 通道。主循环按帧 `poll`，经
`Debounce { window: 120ms }` 稳定后交给状态机：

* 同一事件必须**持续满 120ms** 才放行 → 合成器抖动、AT-SPI2 反复 `focused=true/false` 不会让轮盘闪烁；
* 事件切换（Show→Hide）会重置计时并丢弃旧事件。

### 2.2 后端 1：Wayland `zwp_input_method_v2`（优先）

* Crate：`wayland-client 0.31` + `wayland-protocols 0.32`（`client` + `unstable`，feature `wayland-im`）。
* 流程：`wl_registry` 绑定 `zwp_input_method_manager_v2` → `get_input_method(seat)` →
  `activate` → `FocusEvent::Show`；`deactivate` → `Hide`；`done` 后取 `commit_string` 提交 Unicode。
* 提交文本走 `zwp_input_method_v2::commit_string`（不需要虚拟键盘）。
* 弹出层：winit 不暴露 `zwlr_layer_shell_v1`，生产环境改用 `smithay-client-toolkit`
  建 Overlay 层 + `KeyboardInteractivity::None` + `Anchor::All`；本仓库在 winit 路径上用
  `with_active(false)` 近似，`render()` 完全复用。

### 2.3 后端 2：X11 / 桌面 Linux（D-Bus）

* Crate：`zbus 5`（`blocking-api` + `async-io`，feature `dbus`），用
  `zbus::blocking::MessageIterator::for_match_rule()` 在独立线程里同步收信号。
* **AT-SPI2（主路径）**：向 `org.a11y.atspi.Registry` 的 `/org/a11y/atspi/registry` 调用
  `RegisterEvent("object:state-changed:focused")`；收到
  `org.a11y.atspi.Event.Object.StateChanged` 且 `state == "focused"`，`detail1 != 0` 即获焦。
  再用 `org.a11y.atspi.Accessible.GetRoleName` 过滤角色（含 `text`/`entry`/`paragraph`），
  避免按钮/菜单焦点误判。
* **Fcitx5（辅路径）**：监听 `org.fcitx.Fcitx5.Controller1` 的 `InputContextCreated` /
  `InputContextClosed`。

### 2.4 后端 3：KMSDRM / 独立降级

无 `DISPLAY` / `WAYLAND_DISPLAY` 时：启动即推一次 `Show`（轮盘常驻），并起一个 stdin 线程，
接受 `show` / `hide` / `commit` 文本指令；掌机上也可由 `LB+RB` 等组合热键直接唤起。

### 2.5 不抢焦点（防焦点乒乓）

| 平台 | 做法 |
|---|---|
| X11 | `with_override_redirect(true)`（绕过 WM 焦点管理）、`_NET_WM_WINDOW_TYPE = Dock`、从不 `focus_window()`、`set_cursor_hittest(false)` 指针穿透 |
| Wayland | 生产：`zwlr_layer_shell_v1` Overlay + `KeyboardInteractivity::None`；winit 近似：`with_active(false)` |
| 输入 | 激活期 `EVIOCGRAB` 独占手柄（`GrabGuard` 的 `Drop` 立即 `ungrab`），隐藏/退出/panic 全路径释放 |

## 3. 声韵表与合法性校验

### 3.1 数据表

* 声母：8 瓣 × 4 格的 `[[Option<&str>; 4]; 8]`，`None` 为空档，NW 瓣四格均为零声母 `Ø`。
* 韵母：`[[Final; 4]; 8]`（32 格），`Final::OngIong` 为 NW 下键的“同格动态”位。
* 英文/数字标点各一张表；标点按中英模式自动全角/半角（`to_width()`）。

### 3.2 合法拼合

用「声母 → 允许韵母集合」的静态切片表达（`allowed_finals`），按现代汉语音节表推导：

| 声母 | 关键约束 |
|---|---|
| `b p m f` | 无 `ü` 家族；`f` 只接 `a o ei ou an en ang eng u` |
| `d t` | 无 `ü` 家族；`t` 无 `ei/en` |
| `n l` | **严格区分** `u` 与 `ü/üe`（`nu` vs `nv`） |
| `g k h` | 无 `i` 家族，有 `ong` 与合口呼 |
| `j q x` | 只有 `i` 家族 + `ü/üe/üan/ün`（写作 `ju/jue/juan/jun`） |
| `zh ch sh r z c s` | 无 `ü` 家族；`sh`/`r` 无 `ong` |
| `y w` | `y` 负责零声母 `i` 家族（`yi/ya/ye/yao/you/yan/yin/yang/ying/yong`）与 `yu/yue/yuan/yun` |
| 零声母 | 仅 `a o e er ai ei ao ou an en ang eng` |

派生 API：

* `final_state(initial, final) -> Enabled | Alias | Disabled`：`Alias` 专用于 `j/q/x/y` 下的 `ü`
  （既保证容错可点，又在 UI 上区分于主选 `u`）；
* `syllable(initial, final) -> Option<String>`：`Disabled` 返回 `None`（逻辑层拦截的唯一依据）；
* `final_display()`：`ong/iong` 动态显示、`ü/üe` 带两点；
* `is_valid_syllable()`：遍历全部合法组合比对，供词库/测试校验。

UI 置灰与逻辑拦截同源：`ImeState::cell_view()` 用 `final_state()` 决定 `CellState`，
`press_cell()` 再据同一函数拦截，二者不可能不一致。

## 4. 状态机

```
UiEvent: Focus(FocusEvent) | SetLobe(Lobe) | Cell(Slot) | Stick{x,y} | Action(Action)
SideEffect: Repaint | Show | Hide | Commit(String) | LayoutSwapped(AbxyLayout) | Notice(String)
```

| 阶段 | 事件 | 行为 |
|---|---|---|
| 声母态 | `Cell(slot)` | NW 瓣 → 零声母进入韵母态；其它瓣取 `INITIAL_TABLE`，空档只提示 |
| 韵母态 | `Cell(slot)` | 取 `FINAL_TABLE`；`Disabled` → 提示并拦截；否则拼出音节、查词、重排候选 |
| 任意 | `Action(Backspace)` | 韵母态 → 撤回声母态（清缓冲/候选）；声母态/英文 → 弹一个字符 |
| 任意 | `Action(Space)` | 候选优先上屏，否则提交缓冲（英文按 Shift 转大写） |
| 任意 | `Action(Page)` | 中文翻页；英文切 Shift |
| 任意 | `Action(SwapLayout)` | `params.layout = layout.swapped()` → `LayoutSwapped` |
| 任意 | `Focus(Hide)` | 隐藏 + 清空输入态 |

摇杆：`StickFilter`（`state.rs`）统一处理死区（0.35）与扇区边界角度滞回（±4°）：
角度 `angle = atan2(x, y)`（上=0°顺时针），若当前瓣与新候选瓣不同但仍在
`22.5° + hysteresis` 范围内则**保持原瓣**，越过才切换。回中（幅值 < 死区）复位。

## 5. 几何推导（`src/layout.rs`）

v0.2 起画面**只有花瓣轮盘 + 单行候选**，所有尺寸以轮盘外径 `D` 为基准：

```
U = min(W, H)                                  # 屏幕短边（fit=wheel 时是窗口短边）
D = outer_ratio · U                            # 默认 0.60·U
outer_r = D / 2
hub_r   = 0.5 · hub_ratio · D                  # hub_ratio 相对 D，默认 0.30
petal_r = 0.2767 · outer_r                     # 相邻圆心距 ≥ 2r 的不重叠上限
ring_r  = outer_r − petal_r                    # 花瓣外缘贴住轮盘外径
petal_i = center + (sin θ_i·ring_r, −cos θ_i·ring_r), θ_i = 45°·i
cell    = petal_center + (±cell_off, ±cell_off)  # [上, 左, 右, 下] 物理十字
cell_w = 0.94·petal_r, cell_h = 0.54·petal_r, cell_off = 0.46·petal_r
```

不重叠约束推导：相邻圆心距 `d = 2·ring_r·sin(22.5°) = 0.7654·ring_r`，要 `d ≥ 2·petal_r`
即 `petal_r ≤ 0.3827·ring_r`；代入 `ring_r = outer_r − petal_r` 得 `petal_r ≤ 0.2767·outer_r`。
格子的最远角点 `cell_off + cell_w/2 = 0.93·petal_r ≤ 0.92·petal_r` 的放宽版，仍在圆内。

**小窗（`window.fit = "wheel"`）**：

```
pad      = 0.11·D          # 容纳花瓣外侧的方向标签
cand_h   = 0.095·D
gap      = 0.02·D
窗口尺寸  = (D + 2·pad) × (D + 2·pad + cand_h + gap)
停靠      = anchor（默认 bottom：贴屏幕底边居中）
```

1280×720 时窗口约 528×577（占屏 33% 面积），轮盘本身只占 20%；
640×480 时窗口约 353×386。因为**只包住轮盘且贴底**，屏幕中上部的输入框完全不被覆盖。

## 5.1 不透明度与透明窗口

* `wheel.opacity`（默认 0.55）线性缩放所有填充/描边 alpha；文字用
  `0.55 + 0.45·opacity` 保底可读性；
* 花瓣用「深色半透明底 + 亮描边」：深色保证任意背景下文字可读，描边保证暗背景下轮廓可见；
* `softbuffer` 的缓冲是 **XRGB8888**（无 alpha 通道），因此窗口四角仍是深色底——
  逐像素真透明需要 ARGB 后端（`wl_shm` ARGB8888 + `zwlr_layer_shell_v1`），已列入路线图；
* 截图默认压到深色背景（`--screenshot-bg 10141a`）以还原屏幕合成效果，
  `--screenshot-raw` 保留 alpha 便于检查。

## 5.2 会话探测（`src/focus/probe.rs`）

`--diagnose` 依据 `WAYLAND_DISPLAY` / `DISPLAY` / `XDG_CURRENT_DESKTOP` 判定会话，
并给出自动弹出路径：

| 会话 | 路径 | 现版本可用 |
|---|---|---|
| X11 | AT-SPI2 | ✅ |
| wlroots Wayland | `zwp_input_method_v2` | ✅（需合成器当 IME 启动） |
| GNOME/mutter Wayland | IBus 引擎 | ❌ 需新增后端 → 建议切 Xorg |
| 无桌面 | 手柄热键 / stdin | ✅ |

## 6. 输入独占（`input/evdev_grab.rs`）

```rust
pub struct GrabGuard { device: Option<evdev::Device>, path: PathBuf }
impl GrabGuard { pub fn acquire(path: &Path) -> Result<Self>; pub fn release(&mut self); }
impl Drop for GrabGuard { fn drop(&mut self) { self.release(); } }
```

`acquire()` 调 `Device::grab()`（内核 `EVIOCGRAB`），失败只告警不阻断（部分发行版需 root 或
`uinput` 权限）；`Drop` 保证隐藏/退出/panic 都会 `ungrab`。

`gamecontrollerdb.txt` 只用于两件事：识别手柄型号、依据 `a:b1,b:b0` 这类 remap 推断该手柄是否
Switch 式排列（`layout_hint()`），从而自动切换标签布局。物理方位判断始终来自内核键码
（`BTN_SOUTH/EAST/NORTH/WEST`），所以位置语义不会被映射表搞乱。

## 7. 上屏注入（`src/output.rs`）

`OutputSink::commit(&str)`：`auto` 探测顺序 Wayland 虚拟键盘 → Fcitx5(`Controller1.CreateInputContext`
+ `InputContext1.CommitString`) → 剪贴板（`wl-copy`/`xclip`/`xsel`）→ `stdout`。
`StdoutSink` 永远可用，因此任何环境下输入都不会丢。

## 8. 性能与省电

| 项 | 数值 |
|---|---|
| 1280×720 全帧光栅 | ~3 ms（x86 debug 下 ~8 ms） |
| 单帧分配 | 1 个 `Pixmap`（逻辑尺寸）+ 1 个旋转缓冲 |
| 空闲 | 隐藏时 `ControlFlow::Wait`，无定时器 |
| 低分屏 | 关闭柔光（多次大圆填充），只画纯色块 |

## 9. 测试矩阵

| 模块 | 用例数 | 关注点 |
|---|---|---|
| `pinyin_table` | 8 | 表结构、`ong/iong`、`ü/üe`、零声母、非法音节 |
| `layout` | 10 | 断点、低分、旋转、不越界、花瓣不重叠、格子内切、命中测试 |
| `state` | 16 | 声韵流转、拦截、退格回退、候选翻页、Shift、布局互换、死区滞回 |
| `engine` | 6 | 精确/前缀、去重、链式优先级、外部词库覆盖 |
| `focus` | 5 | 120ms 防抖、抖动吞掉、无新事件放行、模拟触发器 |
| `input` | 8 | 物理/字母语义、`gamecontrollerdb`、校准归一化、键盘 8 向合成 |
| `renderer` | 4 | 三种分辨率可渲染、隐藏帧、旋转尺寸、字体度量 |
| `tests/cli.rs` | 5 | 端到端：两分辨率渲染、断点报告、demo 全流程、示例配置、焦点注入 |

## 10. 已知限制

1. Wayland 后端（`wayland-im` feature）已用 vendored 协议 XML 生成真实绑定，并派发
   `activate / deactivate / done / unavailable`；状态机文本到 `commit_string` 的接线
   （以及候选栏跟随 `surrounding_text`）留在路线图；`zwp_virtual_keyboard_v1` 注入暂以 stdout 兜底。
2. KMSDRM 直写 framebuffer（`/dev/fb0` / `drm` dumb buffer）尚未接入，当前用离屏 PNG 验证，
   绘制代码与桌面路径完全一致。
3. 词库为单音节候选；多音节词组与整句交由 librime 接入点（`ChainedEngine::with_rime`）。
4. `gamecontrollerdb` 目前用于型号识别与布局提示，未做完整按钮重映射（evdev 键位语义已足够）。
