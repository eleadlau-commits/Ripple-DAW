//! The app's icon for its window and taskbar button: the largest image of
//! app/web/brand/ripple-workspace.ico (made by scripts/make-icon.mjs; build.rs also embeds the
//! .ico as the exe's icon on Windows).

use std::sync::Arc;

const ICO: &[u8] = include_bytes!("../../../../app/web/brand/ripple-workspace.ico");

/// The PNG of the largest image in an .ico whose images are PNGs (as make-icon.mjs writes).
pub fn largest_png(ico: &[u8]) -> Option<&[u8]> {
    let u16_at = |i: usize| Some(u16::from_le_bytes(ico.get(i..i + 2)?.try_into().ok()?));
    let u32_at = |i: usize| Some(u32::from_le_bytes(ico.get(i..i + 4)?.try_into().ok()?) as usize);
    if u16_at(2)? != 1 {
        return None;
    }
    let mut best: Option<(u32, &[u8])> = None;
    for k in 0..u16_at(4)? as usize {
        let e = 6 + 16 * k;
        // 0 means 256.
        let size = match *ico.get(e)? {
            0 => 256,
            n => n as u32,
        };
        let (len, at) = (u32_at(e + 8)?, u32_at(e + 12)?);
        let data = ico.get(at..at + len)?;
        if data.starts_with(b"\x89PNG") && best.is_none_or(|(s, _)| size > s) {
            best = Some((size, data));
        }
    }
    best.map(|(_, d)| d)
}

/// The icon for the window (eframe's own egui logo otherwise).
#[cfg(not(target_arch = "wasm32"))]
pub fn icon() -> Arc<egui::IconData> {
    let icon = largest_png(ICO).and_then(|png| eframe::icon_data::from_png_bytes(png).ok());
    Arc::new(icon.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_is_256_px() {
        let png = largest_png(ICO).expect("a PNG in the .ico");
        let icon = eframe::icon_data::from_png_bytes(png).unwrap();
        assert_eq!((icon.width, icon.height), (256, 256));
    }

    #[test]
    fn a_broken_ico_has_no_icon() {
        assert!(largest_png(b"").is_none());
        assert!(largest_png(&ICO[..20]).is_none());
    }
}
