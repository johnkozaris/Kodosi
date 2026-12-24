//! A text as a QR code, in rows of dots.

use qrcodegen::{QrCode, QrCodeEcc};

/// A square of `1` and `0`. Text that is too long for a code gives none.
pub(crate) fn rows(text: &str) -> Vec<String> {
    let Ok(code) = QrCode::encode_text(text, QrCodeEcc::Medium) else {
        return Vec::new();
    };
    let row = |y| {
        (0..code.size())
            .map(|x| if code.get_module(x, y) { '1' } else { '0' })
            .collect()
    };
    (0..code.size()).map(row).collect()
}
