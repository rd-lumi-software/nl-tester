//! Headless driver: transport tools never initialize a UI backend.
use super::traits::{PlatformDriver, Selector, SwipeDirection};
use anyhow::Result;
use async_trait::async_trait;
use std::path::Path;

pub struct ProtocolDriver;
#[async_trait]
impl PlatformDriver for ProtocolDriver {
    #[allow(unused_variables)]
    fn platform_name(&self) -> &str {
        "protocol"
    }
    #[allow(unused_variables)]
    fn device_serial(&self) -> Option<String> {
        None
    }
    #[allow(unused_variables)]
    async fn launch_app(&self, app_id: &str, clear_state: bool) -> Result<()> {
        anyhow::bail!("launch_app requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn stop_app(&self, app_id: &str) -> Result<()> {
        anyhow::bail!("stop_app requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn tap(&self, selector: &Selector) -> Result<()> {
        anyhow::bail!("tap requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn long_press(&self, selector: &Selector, duration_ms: u64) -> Result<()> {
        anyhow::bail!("long_press requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn double_tap(&self, selector: &Selector) -> Result<()> {
        anyhow::bail!("double_tap requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn right_click(&self, selector: &Selector) -> Result<()> {
        anyhow::bail!("right_click requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn input_text(&self, text: &str, unicode: bool) -> Result<()> {
        anyhow::bail!("input_text requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn erase_text(&self, char_count: Option<u32>) -> Result<()> {
        anyhow::bail!("erase_text requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn hide_keyboard(&self) -> Result<()> {
        anyhow::bail!("hide_keyboard requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn swipe(
        &self,
        direction: SwipeDirection,
        duration_ms: Option<u64>,
        from: Option<Selector>,
    ) -> Result<()> {
        anyhow::bail!("swipe requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn scroll_until_visible(
        &self,
        selector: &Selector,
        max_scrolls: u32,
        direction: Option<SwipeDirection>,
        from: Option<Selector>,
    ) -> Result<bool> {
        anyhow::bail!("scroll_until_visible requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn is_visible(&self, selector: &Selector) -> Result<bool> {
        anyhow::bail!("is_visible requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn wait_for_element(&self, selector: &Selector, timeout_ms: u64) -> Result<bool> {
        anyhow::bail!("wait_for_element requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn wait_for_absence(&self, selector: &Selector, timeout_ms: u64) -> Result<bool> {
        anyhow::bail!("wait_for_absence requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn get_element_text(&self, selector: &Selector) -> Result<String> {
        anyhow::bail!("get_element_text requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn open_link(&self, url: &str, app_id: Option<&str>) -> Result<()> {
        anyhow::bail!("open_link requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn compare_screenshot(
        &self,
        reference_path: &Path,
        tolerance_percent: f64,
    ) -> Result<f64> {
        anyhow::bail!("compare_screenshot requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn take_screenshot(&self, path: &str) -> Result<()> {
        anyhow::bail!("take_screenshot requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn start_recording(&self, path: &str) -> Result<()> {
        anyhow::bail!("start_recording requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn stop_recording(&self) -> Result<()> {
        anyhow::bail!("stop_recording requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn back(&self) -> Result<()> {
        anyhow::bail!("back requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn home(&self) -> Result<()> {
        anyhow::bail!("home requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn get_screen_size(&self) -> Result<(u32, u32)> {
        anyhow::bail!("get_screen_size requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn dump_ui_hierarchy(&self) -> Result<String> {
        anyhow::bail!("dump_ui_hierarchy requires a UI platform; platform protocol is headless")
    }
    #[allow(unused_variables)]
    async fn dump_logs(&self, limit: u32) -> Result<String> {
        anyhow::bail!("dump_logs requires a UI platform; platform protocol is headless")
    }
}
