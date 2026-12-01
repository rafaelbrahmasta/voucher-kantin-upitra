use base64::engine::general_purpose::STANDARD as B64_STD;
use base64::Engine;
use qrcode::QrCode;

pub struct VoucherEmailData<'a> {
    pub staff_name: &'a str,
    pub staff_email: &'a str,
    pub date_str: &'a str,
    pub qr_payload: &'a str,
    pub short_code: &'a str,
}

/// Escape karakter HTML berbahaya untuk mencegah HTML injection pada data dinamis.
pub fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Menghasilkan gambar QR Code format PNG dalam bentuk base64 (untuk inline attachment cid:voucher-qr).
pub fn generate_qr_png_base64(payload: &str) -> Result<String, String> {
    let code = QrCode::new(payload.as_bytes())
        .map_err(|e| format!("Gagal generate QR Code: {}", e))?;

    let image = code
        .render::<image::Luma<u8>>()
        .min_dimensions(320, 320)
        .max_dimensions(640, 640)
        .build();

    let mut png_bytes = Vec::new();
    let mut cursor = std::io::Cursor::new(&mut png_bytes);
    image
        .write_to(&mut cursor, image::ImageFormat::Png)
        .map_err(|e| format!("Gagal encode QR PNG: {}", e))?;

    Ok(B64_STD.encode(png_bytes))
}

/// Template HTML bergaya SimPeg UPITRA menggunakan inline CID (`cid:voucher-qr`) + kode teks cadangan.
pub fn build_voucher_email_html(
    data: &VoucherEmailData,
    helpdesk_contact: Option<&str>,
) -> String {
    let safe_name = escape_html(data.staff_name);
    let safe_date = escape_html(data.date_str);
    let safe_code = escape_html(data.short_code);

    let helpdesk_block = match helpdesk_contact.map(str::trim).filter(|s| !s.is_empty()) {
        Some(contact) => format!(
            r#"<p style="margin: 12px 0 0 0; font-size: 12px; color: #475569; text-align: center;">
              Butuh bantuan? Hubungi: <strong>{}</strong>
            </p>"#,
            escape_html(contact)
        ),
        None => String::new(),
    };

    format!(
        r#"<!DOCTYPE html>
<html lang="id">
<head>
  <meta charset="UTF-8">
  <meta name="viewport" content="width=device-width, initial-scale=1.0">
  <title>Voucher Makan Kantin UPITRA</title>
</head>
<body style="margin: 0; padding: 20px; background-color: #f8fafc; font-family: 'Segoe UI', Roboto, Helvetica, Arial, sans-serif; color: #0f172a;">
  <table align="center" border="0" cellpadding="0" cellspacing="0" width="100%" style="max-width: 540px; background-color: #ffffff; border-radius: 16px; border: 1px solid #e2e8f0; overflow: hidden;">
    <tr>
      <td style="padding: 24px 28px; background-color: #2563eb; text-align: center;">
        <div style="display: inline-block; width: 42px; height: 42px; line-height: 42px; background-color: #ffffff; border-radius: 10px; font-weight: 800; font-size: 16px; color: #2563eb; margin-bottom: 8px;">UP</div>
        <h1 style="margin: 0; color: #ffffff; font-size: 19px; font-weight: 800;">Voucher Kantin UPITRA</h1>
        <p style="margin: 4px 0 0 0; color: #dbeafe; font-size: 12px;">Universitas Pignatelli Triputra</p>
      </td>
    </tr>

    <tr>
      <td style="padding: 24px 28px;">
        <p style="margin: 0 0 12px 0; font-size: 14px; line-height: 1.5;">Yth. Bapak/Ibu <strong>{safe_name}</strong>,</p>
        <p style="margin: 0 0 18px 0; font-size: 13px; line-height: 1.6; color: #475569;">
          Berikut adalah voucher makan siang Anda untuk tanggal <strong>{safe_date}</strong>. Tunjukkan QR Code atau sebutkan Kode Voucher kepada kasir stan kantin UPITRA saat melakukan pemesanan.
        </p>

        <table border="0" cellpadding="0" cellspacing="0" width="100%" style="background-color: #f8fafc; border: 1px solid #e2e8f0; border-radius: 12px; margin-bottom: 20px;">
          <tr>
            <td style="padding: 12px 16px; font-size: 12px; color: #64748b;">Nominal Subsidi</td>
            <td align="right" style="padding: 12px 16px; font-size: 15px; font-weight: 800; color: #2563eb;">Rp 5.000</td>
          </tr>
          <tr>
            <td style="padding: 0 16px 12px 16px; font-size: 12px; color: #64748b;">Jam Berlaku</td>
            <td align="right" style="padding: 0 16px 12px 16px; font-size: 13px; font-weight: 700; color: #0f172a;">10.00 - 16.00 WIB</td>
          </tr>
        </table>

        <div style="text-align: center; margin: 18px 0; padding: 20px 16px; background-color: #ffffff; border: 2px dashed #93c5fd; border-radius: 14px;">
          <div style="display: inline-block; padding: 10px; background-color: #ffffff; border: 1px solid #e2e8f0; border-radius: 12px;">
            <img src="cid:voucher-qr" alt="QR Code Voucher" width="220" height="220" style="display: block; margin: 0 auto;" />
          </div>
          <p style="margin: 10px 0 14px 0; font-size: 12px; color: #2563eb; font-weight: 700;">
            Pindai QR Code di kamera kasir stan
          </p>

          <div style="background-color: #ecfdf5; border: 1px solid #a7f3d0; border-radius: 10px; padding: 12px; text-align: center;">
            <span style="font-size: 11px; color: #065f46; font-weight: 700; display: block; margin-bottom: 4px; text-transform: uppercase;">
              KODE VOUCHER (CADANGAN JIKA GAMBAR DIBLOKIR):
            </span>
            <span style="font-family: Consolas, 'Courier New', monospace; font-size: 22px; font-weight: 800; letter-spacing: 3px; color: #047857; display: block;">
              {safe_code}
            </span>
          </div>
        </div>

        <p style="margin: 0; font-size: 11px; line-height: 1.5; color: #64748b; text-align: center;">
          Voucher berlaku 1 kali transaksi pada tanggal tertera dan kedaluwarsa otomatis pada pukul 16.00 WIB.
        </p>
        {helpdesk_block}
      </td>
    </tr>

    <tr>
      <td style="padding: 14px 24px; background-color: #f8fafc; border-top: 1px solid #e2e8f0; text-align: center;">
        <p style="margin: 0; font-size: 11px; color: #94a3b8;">
          &copy; 2026 Universitas Pignatelli Triputra &middot; Sistem Voucher Kantin Digital
        </p>
      </td>
    </tr>
  </table>
</body>
</html>"#
    )
}

/// Template teks biasa (plaintext fallback) untuk email voucher.
pub fn build_voucher_email_text(
    data: &VoucherEmailData,
    helpdesk_contact: Option<&str>,
) -> String {
    let mut txt = format!(
        "Voucher Kantin UPITRA\n\
         =====================\n\n\
         Yth. Bapak/Ibu {nama},\n\n\
         Berikut informasi voucher makan siang Anda:\n\
         - Tanggal berlaku : {tgl}\n\
         - Nominal subsidi : Rp 5.000\n\
         - Jam berlaku     : 10.00 - 16.00 WIB\n\
         - Kode Voucher    : {kode}\n\n\
         Cara pakai:\n\
         Tunjukkan gambar QR Code pada email ini atau sebutkan Kode Voucher di atas ke kasir stan kantin UPITRA (berlaku 1x transaksi sebelum pukul 16.00 WIB).\n",
        nama = data.staff_name,
        tgl = data.date_str,
        kode = data.short_code,
    );

    if let Some(contact) = helpdesk_contact.map(str::trim).filter(|s| !s.is_empty()) {
        txt.push_str(&format!("\nButuh bantuan? Hubungi: {}\n", contact));
    }

    txt.push_str("\n--\nUniversitas Pignatelli Triputra\n");
    txt
}

/// Isi email uji tetap (plaintext) tanpa data/kode voucher apa pun.
pub fn build_test_email_text(admin_display: &str, provider: &str) -> String {
    format!(
        "Email Uji Sistem - Voucher Kantin UPITRA\n\n\
         Halo {admin},\n\
         Ini adalah email uji untuk memverifikasi integrasi pengiriman email sistem Voucher Kantin UPITRA.\n\
         Provider aktif : {provider}\n\
         Catatan        : Pesan uji ini tidak berisi kode atau token voucher.\n\n\
         Universitas Pignatelli Triputra\n",
        admin = admin_display,
        provider = provider,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_template_escapes_html_and_uses_cid_inline() {
        let data = VoucherEmailData {
            staff_name: "<script>alert('xss')</script> & Budi",
            staff_email: "budi@upitra.ac.id",
            date_str: "2026-11-27",
            qr_payload: "TOKEN123",
            short_code: "ABCD1234",
        };
        let html = build_voucher_email_html(&data, None);

        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;script&gt;alert(&#x27;xss&#x27;)&lt;/script&gt; &amp; Budi"));
        assert!(html.contains("src=\"cid:voucher-qr\""));
        assert!(!html.contains("data:image/png;base64"));
        assert!(html.contains("ABCD1234"));
        assert!(!html.contains("Butuh bantuan?"));
    }

    #[test]
    fn test_template_optional_helpdesk_rendered_only_when_present() {
        let data = VoucherEmailData {
            staff_name: "Budi",
            staff_email: "budi@upitra.ac.id",
            date_str: "2026-11-27",
            qr_payload: "TOKEN123",
            short_code: "XYZ98765",
        };
        let html_with = build_voucher_email_html(&data, Some("helpdesk@upitra.ac.id"));
        let txt_with = build_voucher_email_text(&data, Some("helpdesk@upitra.ac.id"));
        assert!(html_with.contains("helpdesk@upitra.ac.id"));
        assert!(txt_with.contains("helpdesk@upitra.ac.id"));
        assert!(txt_with.contains("XYZ98765"));

        let txt_without = build_voucher_email_text(&data, Some("   "));
        assert!(!txt_without.contains("Butuh bantuan?"));
    }
}
