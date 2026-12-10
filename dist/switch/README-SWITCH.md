# 巨眼输入法 · Nintendo Switch（Ubuntu）安装说明

面向 **Switch 刷 Ubuntu（aarch64）** 的打包版本：轮盘缩小、底部停靠、低不透明度，
**只占屏幕下方一小块**，不会盖住输入框。

## 1. 环境要求

| 项 | 要求 |
|---|---|
| 系统 | Ubuntu 22.04 / 23.10 / 24.04（aarch64，glibc ≥ 2.34） |
| 显示 | 掌机模式 1280×720（桌面会话：GNOME/Wayland 或 Xorg） |
| 依赖库 | `libX11.so.6`、`libX11-xcb.so.1`、中文字体（`fonts-noto-cjk`） |
| 手柄 | Joy-Con / Pro Controller 已用 `bluetoothctl` 配对（内核 `hid-nintendo` 识别为 evdev 手柄） |

```bash
sudo apt install libx11-xcb1 libx11-6 fonts-noto-cjk
```

## 2. 安装

```bash
tar -xzf juyan-ime-0.2.0-aarch64-linux.tar.gz
mv juyan-ime-0.2.0-aarch64-linux ~/juyan-ime
cd ~/juyan-ime
./juyan-ime --diagnose          # 先看本机会话能走哪条「自动弹出」路径
./run.sh                        # 启动（小窗出现在屏幕底部）
```

手柄权限（`EVIOCGRAB` 独占需要读 `/dev/input/event*`）：

```bash
sudo cp 99-juyan-ime.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules && sudo udevadm trigger
# 当前用户加入 input 组后重新登录
sudo usermod -aG input "$USER"
```

开机自启（可选）：

```bash
mkdir -p ~/.config/autostart
sed "s|%h|$HOME|" juyan-ime.desktop > ~/.config/autostart/juyan-ime.desktop
```

## 3. 操作

| 手柄 | 作用 |
|---|---|
| 左摇杆 8 方向 | 选花瓣（`N/NE/E/SE/S/SW/W/NW`） |
| `A/B/X/Y`（按 Joy-Con 印字） | 按**物理方位**选当前花瓣里的格子 |
| `LB / RB` | 退格 / 空格·首选上屏 |
| `LT / RT` | 数字标点盘·快捷短语 / 候选翻页·英文 Shift |
| `L3 / Select` | 中 / 英切换 |
| `R3` | **Xbox ↔ Switch ABXY 标签互换** |
| `Start` | 回车提交并隐藏 |
| `Select + B` | 取消 / 隐藏 |

键盘调试：方向键/`WASD` 选花瓣、`1..8` 直选花瓣、`I J K L` = 上/左/下/右、
`Tab/Space/Backspace/Enter/Esc` = `LT/RB/LB/Start/Select+B`、`F8` 换 ABXY 布局、
`F9/F10/F11` 模拟焦点 `Show/Hide/CommitReady`。

## 4. 自动弹出（焦点进输入框）

`./juyan-ime --diagnose` 会直接告诉你当前会话是否可用：

| 会话 | 结论 |
|---|---|
| **Xorg**（登录界面选 “Ubuntu on Xorg”） | ✅ AT-SPI2 监听可用，输入框获焦即弹出 |
| **wlroots Wayland**（Sway/labwc 等） | ✅ `zwp_input_method_v2`，需把本程序当 IME 启动 |
| **GNOME Wayland**（Switch 默认） | ⚠️ 外部进程拿不到焦点事件；IBus 引擎后端在路线图中。过渡方案：常驻 + `L3+R3` 唤起 |

GNOME 下想要自动弹出，最省事的做法是登录时切到 **Ubuntu on Xorg**。

## 5. 不遮挡输入框的三种手段

1. **小窗**：`window.fit = "wheel"` —— 窗口只包住轮盘（1280×720 上约 500×560），
   贴屏幕底部居中，输入框在中上部，互不干扰；
2. **低不透明度**：`wheel.opacity = 0.50`，花瓣是深色半透明，背后文字仍可见；
3. **无边框 + 置顶 + 指针穿透**：不抢焦点、不挡点击。

> 注：`softbuffer` 的缓冲格式是 XRGB（无 alpha），所以窗口四角仍是深色底；
> 逐像素真透明需要 ARGB 后端（`wl_shm` ARGB8888 + layer-shell），已在路线图中。
> 现阶段用「小窗 + 低不透明度」达到不挡输入框的效果。

## 5.1 v0.2.1 实机修复

- **白底看不清** → 默认 `opacity` 提到 0.90，花瓣加深 + 外圈投影，方向标签加深色底片；
- **花屏** → 窗口改用物理像素创建，每帧整块刷黑，尺寸不符时最近邻贴合；
- **手柄无反应** → 放宽设备识别、启动即打印设备名/失败原因，新增 `./juyan-ime --list-inputs`；
- **无法退出** → `Select + Start` 或键盘 `Ctrl + Q`。

## 6. 排错

| 现象 | 处理 |
|---|---|
| `./juyan-ime` 报 glibc 版本错误 | 系统 glibc < 2.34，升级 Ubuntu 或自行编译 |
| 提示找不到字体 | `sudo apt install fonts-noto-cjk`，或在 `config.toml` 的 `font.path` 指定字体 |
| 手柄无反应 | `./juyan-ime --list-inputs` 看设备是否列出；确认 `/dev/input/event*` 可读（见第 2 步 udev 规则），`--grab-input` 需要写权限 |
| 画面花屏/噪点 | v0.2.1 已修（物理像素 + 整块刷黑 + 最近邻贴合）；若仍有，附上 `--diagnose` 与屏幕缩放设置 |
| 退出 | `Select + Start` 或 `Ctrl + Q` |
| 轮盘太大/太小 | 改 `wheel.outer_ratio`（0.45 ~ 0.75） |
| 想放屏幕中间 | `window.anchor = "center"`，或 `fit = "screen"` 全屏铺开 |
| 完全透明（无深色底） | 需要 ARGB 后端，暂不支持 |
