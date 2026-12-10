//! Linux `EVIOCGRAB` 独占输入的 RAII 守卫。
//!
//! 轮盘激活期间独占手柄，按键不会“穿透”到下层应用；隐藏或退出时 `Drop` 立即 `ungrab`。
//! 这是掌机上避免“轮盘里按 A，游戏里也跳一下”的唯一可靠办法。

#[cfg(target_os = "linux")]
mod inner {
    use std::path::{Path, PathBuf};

    use anyhow::{Context, Result};
    use evdev::Device;

    /// `EVIOCGRAB` RAII 守卫：构造即独占，`Drop` 即释放。
    pub struct GrabGuard {
        device: Option<Device>,
        path: PathBuf,
    }

    impl GrabGuard {
        /// 打开并独占设备。
        pub fn acquire(path: &Path) -> Result<Self> {
            let mut device = Device::open(path)
                .with_context(|| format!("打开 evdev 设备失败: {}", path.display()))?;
            device
                .grab()
                .with_context(|| format!("EVIOCGRAB 独占失败: {}", path.display()))?;
            Ok(GrabGuard {
                device: Some(device),
                path: path.to_path_buf(),
            })
        }

        pub fn path(&self) -> &Path {
            &self.path
        }

        pub fn is_grabbed(&self) -> bool {
            self.device.is_some()
        }

        /// 显式释放（等价于 `drop`，但可以先做日志）。
        pub fn release(&mut self) {
            if let Some(mut device) = self.device.take() {
                let _ = device.ungrab();
            }
        }

        /// 取出内部设备（例如继续读事件）。
        pub fn device_mut(&mut self) -> Option<&mut Device> {
            self.device.as_mut()
        }
    }

    impl Drop for GrabGuard {
        fn drop(&mut self) {
            // 隐藏 / 退出 / panic 任何路径都必须释放
            self.release();
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn guard_reports_state_and_drops_cleanly() {
            // 无可用设备时 acquire 报错而不 panic（容器/无手柄环境）
            let g = GrabGuard::acquire(Path::new("/dev/input/event-does-not-exist"));
            assert!(g.is_err());
            let err = g.err().unwrap();
            assert!(format!("{err:#}").contains("evdev"));
        }
    }
}

#[cfg(target_os = "linux")]
pub use inner::GrabGuard;

/// 非 Linux 平台占位（本项目面向 Linux 掌机，仅保证 `cargo check` 可用）。
#[cfg(not(target_os = "linux"))]
pub struct GrabGuard;

#[cfg(not(target_os = "linux"))]
impl GrabGuard {
    pub fn acquire(path: &std::path::Path) -> anyhow::Result<Self> {
        anyhow::bail!("EVIOCGRAB 仅支持 Linux（请求路径：{}）", path.display())
    }
    pub fn is_grabbed(&self) -> bool {
        false
    }
    pub fn release(&mut self) {}
}
