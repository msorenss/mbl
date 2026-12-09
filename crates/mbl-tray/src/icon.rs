//! MBL's app icon (the web app's `icon-192.png`) at the sizes a tray asks for.

use image::imageops::FilterType;
use image::{ImageFormat, RgbaImage};

const ICON_PNG: &[u8] = include_bytes!("../../../web/public/icon-192.png");

/// The icon as RGBA at `size`×`size`, grey and faded when the server does not answer.
pub fn rgba(size: u32, down: bool) -> RgbaImage {
    let source = image::load_from_memory_with_format(ICON_PNG, ImageFormat::Png)
        .map(|i| i.to_rgba8())
        .unwrap_or_else(|_| RgbaImage::from_pixel(1, 1, image::Rgba([245, 158, 11, 255])));
    let mut icon = image::imageops::resize(&source, size, size, FilterType::Lanczos3);
    if down {
        for p in icon.pixels_mut() {
            let [r, g, b, a] = p.0;
            let grey = ((u32::from(r) * 30 + u32::from(g) * 59 + u32::from(b) * 11) / 100) as u8;
            p.0 = [grey, grey, grey, (u32::from(a) * 3 / 5) as u8];
        }
    }
    icon
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_scales_and_greys_out() {
        let icon = rgba(32, false);
        assert_eq!(icon.dimensions(), (32, 32));
        // The middle of MBL's icon is coloured (the amber play mark or the dark tile).
        let coloured = icon.pixels().any(|p| p.0[0] != p.0[1] || p.0[1] != p.0[2]);
        assert!(coloured);
        let grey = rgba(32, true);
        assert!(grey.pixels().all(|p| p.0[0] == p.0[1] && p.0[1] == p.0[2]));
        assert!(grey.pixels().all(|p| p.0[3] <= 153));
    }
}
