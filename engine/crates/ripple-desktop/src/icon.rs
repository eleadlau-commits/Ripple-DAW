//! The app's icon on its windows: resource 1 of the exe (build.rs embeds
//! app/web/brand/ripple-workspace.ico), at the sizes Windows draws the title bar's and the
//! taskbar's icons at for this screen.

use tao::dpi::PhysicalSize;
use tao::platform::windows::{IconExtWindows, WindowBuilderExtWindows};
use tao::window::{Icon, WindowBuilder};

const RESOURCE: u16 = 1;
const SM_CXICON: i32 = 11;
const SM_CXSMICON: i32 = 49;

fn sized(metric: i32) -> Option<Icon> {
    #[link(name = "user32")]
    extern "system" {
        fn GetSystemMetrics(index: i32) -> i32;
    }
    // SAFETY: a plain query with no pointers.
    let px = unsafe { GetSystemMetrics(metric) }.max(16) as u32;
    Icon::from_resource(RESOURCE, Some(PhysicalSize::new(px, px))).ok()
}

/// `builder` with the app's icon in its title bar and on the taskbar.
pub fn with_icon(builder: WindowBuilder) -> WindowBuilder {
    builder
        .with_window_icon(sized(SM_CXSMICON))
        .with_taskbar_icon(sized(SM_CXICON))
}
