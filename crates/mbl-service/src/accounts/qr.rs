//! QR codes as SVG, for signing in another device by scanning (Quick Connect) and for
//! adding MBL to an authenticator app.
use mbl_core::{Error, Result};
use qrcode::render::svg;
use qrcode::{EcLevel, QrCode};

/// The longest text MBL turns into a QR code.
pub const MAX_QR_TEXT: usize = 1024;

/// `text` as a black-on-white SVG QR code with a quiet zone.
pub fn svg(text: &str) -> Result<String> {
    if text.is_empty() || text.len() > MAX_QR_TEXT {
        return Err(Error::Validation(format!("QR text must be 1 to {MAX_QR_TEXT} characters")));
    }
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M)
        .map_err(|e| Error::Validation(format!("Could not make a QR code: {e}")))?;
    Ok(code
        .render::<svg::Color<'_>>()
        .min_dimensions(200, 200)
        .dark_color(svg::Color("#000000"))
        .light_color(svg::Color("#ffffff"))
        .quiet_zone(true)
        .build())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    #[test]
    fn makes_an_svg_and_refuses_empty_or_long_text() {
        let svg = super::svg("http://mbl.local:8420/connect?code=123456").unwrap();
        assert!(svg.starts_with("<?xml") && svg.contains("<svg"), "{svg}");
        assert!(super::svg("").is_err());
        assert!(super::svg(&"x".repeat(2000)).is_err());
    }
}
