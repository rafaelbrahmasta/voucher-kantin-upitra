//! Facade modul mailer untuk kompatibilitas API lama (`generate_qr_png_base64`, `build_email_html`, `VoucherEmailData`)
//! sambil mendelegasikan seluruh template dan abstraksi pengirim ke `crate::mail`.

pub use crate::mail::template::{
    build_test_email_text, build_voucher_email_html, build_voucher_email_text, escape_html,
    generate_qr_png_base64, VoucherEmailData,
};

/// Wrapper kompatibilitas jika ada pemanggil template lama.
pub fn build_email_html(data: &VoucherEmailData, _unused_qr_png_b64: &str) -> String {
    build_voucher_email_html(data, None)
}
