//! Pembuat kuitansi PDF ringan untuk pencairan dana stan kantin.
//!
//! Memakai crate `pdf-writer` karena hanya menulis struktur PDF secara langsung
//! (tanpa dependensi sistem / font eksternal) sehingga cocok untuk server Rust.
//! Teks dirender memakai font bawaan Helvetica; seluruh teks disanitasi ke ASCII
//! agar kata berbahasa Indonesia (yang seluruhnya ASCII) tampil benar tanpa
//! perlu menyematkan berkas font.

use chrono::{Datelike, NaiveDate};
use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, Str};

#[derive(Debug, Clone)]
pub struct ReceiptSettlement {
    pub business_date: NaiveDate,
    pub voucher_count: i32,
    pub subtotal: i64,
}

#[derive(Debug, Clone)]
pub struct ReceiptData {
    pub receipt_no: String,
    pub payout_date: NaiveDate,
    pub tenant_name: String,
    pub tenant_owner: String,
    pub bank_name: String,
    pub bank_account: String,
    pub amount: i64,
    pub settlements: Vec<ReceiptSettlement>,
    pub finance_name: String,
}

const PAGE_WIDTH: f32 = 595.0;
const PAGE_HEIGHT: f32 = 842.0;
const MARGIN_LEFT: f32 = 50.0;
const MARGIN_RIGHT: f32 = 545.0;
const FONT_NAME: Name = Name(b"F1");

fn ascii_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\n' | '\r' | '\t' | '\u{00A0}' => out.push(' '),
            ' '..='~' => out.push(ch),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'É' | 'È' | 'Ê' | 'Ë' => out.push('E'),
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => out.push('a'),
            'Á' | 'À' | 'Â' | 'Ä' | 'Ã' | 'Å' => out.push('A'),
            'í' | 'ì' | 'î' | 'ï' => out.push('i'),
            'Í' | 'Ì' | 'Î' | 'Ï' => out.push('I'),
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' => out.push('o'),
            'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' | 'Ø' => out.push('O'),
            'ú' | 'ù' | 'û' | 'ü' => out.push('u'),
            'Ú' | 'Ù' | 'Û' | 'Ü' => out.push('U'),
            'ý' | 'ÿ' => out.push('y'),
            'Ý' | 'Ÿ' => out.push('Y'),
            'ç' => out.push('c'),
            'Ç' => out.push('C'),
            'ñ' => out.push('n'),
            'Ñ' => out.push('N'),
            'š' => out.push('s'),
            'Š' => out.push('S'),
            'ž' => out.push('z'),
            'Ž' => out.push('Z'),
            'ł' => out.push('l'),
            'Ł' => out.push('L'),
            'ß' => out.push_str("ss"),
            'æ' => out.push_str("ae"),
            'Æ' => out.push_str("AE"),
            'œ' => out.push_str("oe"),
            'Œ' => out.push_str("OE"),
            '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' => out.push('\''),
            '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' => out.push('"'),
            '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2015}'
            | '\u{2212}' => out.push('-'),
            _ => out.push('?'),
        }
    }
    out
}

fn format_rupiah(amount: i64) -> String {
    let negative = amount < 0;
    let digits = amount.abs().to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(ch);
    }
    if negative {
        format!("-Rp {}", grouped)
    } else {
        format!("Rp {}", grouped)
    }
}

fn format_tanggal_id(date: NaiveDate) -> String {
    const BULAN: [&str; 12] = [
        "Januari",
        "Februari",
        "Maret",
        "April",
        "Mei",
        "Juni",
        "Juli",
        "Agustus",
        "September",
        "Oktober",
        "November",
        "Desember",
    ];
    format!(
        "{:02} {} {}",
        date.day(),
        BULAN[(date.month() as usize - 1).min(11)],
        date.year()
    )
}

fn show_text(content: &mut Content, size: f32, x: f32, y: f32, value: &str) {
    let value = ascii_text(value);
    content.begin_text();
    content.set_font(FONT_NAME, size);
    content.next_line(x, y);
    content.show(Str(value.as_bytes()));
    content.end_text();
}

fn show_text_right(content: &mut Content, size: f32, right_x: f32, y: f32, value: &str) {
    let value = ascii_text(value);
    let approx_width = value.chars().count() as f32 * size * 0.5;
    show_text(content, size, right_x - approx_width, y, &value);
}

fn draw_line(content: &mut Content, x1: f32, y1: f32, x2: f32, y2: f32) {
    content.set_stroke_gray(0.55);
    content.move_to(x1, y1);
    content.line_to(x2, y2);
    content.stroke();
}

fn draw_header(content: &mut Content, data: &ReceiptData, page_no: usize) {
    let title = if page_no <= 1 {
        "KUITANSI PENCAIRAN DANA"
    } else {
        "KUITANSI PENCAIRAN DANA (LANJUTAN)"
    };
    show_text(content, 16.0, MARGIN_LEFT, 800.0, title);
    show_text(
        content,
        9.0,
        MARGIN_LEFT,
        782.0,
        "Sistem Voucher Kantin UPITRA",
    );
    show_text_right(
        content,
        9.0,
        MARGIN_RIGHT,
        782.0,
        &format!("No. {}", data.receipt_no),
    );
    draw_line(content, MARGIN_LEFT, 770.0, MARGIN_RIGHT, 770.0);
}

fn draw_info(content: &mut Content, data: &ReceiptData) {
    let mut y = 744.0;
    let label_x = MARGIN_LEFT;
    let value_x = 180.0;
    let rows: [(&str, String); 5] = [
        ("Nomor Kuitansi", data.receipt_no.clone()),
        (
            "Tanggal",
            format_tanggal_id(data.payout_date),
        ),
        ("Nama Tenant", data.tenant_name.clone()),
        ("Pemilik Stan", data.tenant_owner.clone()),
        (
            "Bank / No. Rekening",
            format!("{} / {}", data.bank_name, data.bank_account),
        ),
    ];

    for (label, value) in rows {
        show_text(content, 10.0, label_x, y, label);
        show_text(content, 10.0, value_x, y, &value);
        y -= 18.0;
    }

    show_text(content, 10.0, label_x, y, "Jumlah Pencairan");
    show_text(content, 11.0, value_x, y, &format_rupiah(data.amount));
    y -= 28.0;

    draw_line(content, MARGIN_LEFT, y, MARGIN_RIGHT, y);
}

fn draw_table_header(content: &mut Content, y: f32) {
    show_text(content, 9.0, MARGIN_LEFT, y, "Tanggal Bisnis");
    show_text_right(content, 9.0, 390.0, y, "Jumlah Voucher");
    show_text_right(content, 9.0, MARGIN_RIGHT, y, "Subtotal");
    draw_line(content, MARGIN_LEFT, y - 4.0, MARGIN_RIGHT, y - 4.0);
}

fn draw_settlement_row(content: &mut Content, y: f32, s: &ReceiptSettlement) {
    show_text(
        content,
        9.0,
        MARGIN_LEFT,
        y,
        &format_tanggal_id(s.business_date),
    );
    show_text_right(
        content,
        9.0,
        390.0,
        y,
        &format!("{} voucher", s.voucher_count),
    );
    show_text_right(content, 9.0, MARGIN_RIGHT, y, &format_rupiah(s.subtotal));
}

fn draw_signatures(content: &mut Content, y: f32, data: &ReceiptData) {
    let left_x = MARGIN_LEFT + 20.0;
    let right_x = 350.0;
    let line_y = y - 55.0;

    show_text(content, 10.0, left_x, y, "Tenant / Pemilik Stan");
    show_text(content, 10.0, right_x, y, "Petugas Keuangan");

    draw_line(content, left_x, line_y, left_x + 170.0, line_y);
    draw_line(content, right_x, line_y, right_x + 170.0, line_y);

    show_text(
        content,
        9.0,
        left_x,
        line_y - 14.0,
        &format!("({})", data.tenant_owner),
    );
    show_text(
        content,
        9.0,
        right_x,
        line_y - 14.0,
        &format!("({})", data.finance_name),
    );

    show_text(
        content,
        8.0,
        MARGIN_LEFT,
        45.0,
        "Dokumen ini dibuat otomatis oleh Sistem Voucher Kantin UPITRA.",
    );
    show_text(
        content,
        8.0,
        MARGIN_LEFT,
        33.0,
        "Kuitansi sah setelah dana diterima dan dikonfirmasi oleh tenant.",
    );
}

fn draw_cash_report_header(content: &mut Content, data: &CashReportData, page_no: usize) {
    let title = if page_no <= 1 {
        format!("Laporan Kas Harian - {}", data.report_date.format("%d/%m/%Y"))
    } else {
        format!(
            "Laporan Kas Harian - {} (Lanjutan)",
            data.report_date.format("%d/%m/%Y")
        )
    };
    show_text(content, 15.0, MARGIN_LEFT, 800.0, &title);
    show_text(
        content,
        9.0,
        MARGIN_LEFT,
        782.0,
        &format!("Dicetak pada {} oleh {}", data.printed_at_wib, data.printed_by),
    );
    draw_line(content, MARGIN_LEFT, 770.0, MARGIN_RIGHT, 770.0);
}

fn draw_cash_report_table_header(content: &mut Content, y: f32) {
    show_text(content, 9.0, MARGIN_LEFT, y, "No");
    show_text(content, 9.0, 90.0, y, "Nama Petugas");
    show_text_right(content, 9.0, 415.0, y, "Jumlah Payout");
    show_text_right(content, 9.0, MARGIN_RIGHT, y, "Total Nominal");
    draw_line(content, MARGIN_LEFT, y - 4.0, MARGIN_RIGHT, y - 4.0);
}

fn draw_cash_report_footer(content: &mut Content) {
    show_text(
        content,
        9.0,
        MARGIN_LEFT,
        65.0,
        "Laporan ini dicocokkan dengan uang di kas kecil. Tanda tangan: ____________",
    );
    show_text(
        content,
        8.0,
        MARGIN_LEFT,
        45.0,
        "Dokumen ini dibuat otomatis oleh Sistem Voucher Kantin UPITRA.",
    );
}

fn build_pdf_document(pages: Vec<Vec<u8>>) -> Vec<u8> {
    let catalog_id = Ref::new(1);
    let pages_id = Ref::new(2);
    let font_id = Ref::new(3);

    let mut pdf = Pdf::new();
    pdf.catalog(catalog_id).pages(pages_id);
    pdf.type1_font(font_id)
        .base_font(Name(b"Helvetica"))
        .encoding_predefined(Name(b"WinAnsiEncoding"));

    let mut page_refs = Vec::with_capacity(pages.len());
    let mut next_ref = 4i32;
    for _ in &pages {
        page_refs.push((Ref::new(next_ref), Ref::new(next_ref + 1)));
        next_ref += 2;
    }

    pdf.pages(pages_id)
        .kids(page_refs.iter().map(|(page_id, _)| *page_id))
        .count(page_refs.len() as i32);

    for ((page_id, content_id), stream) in page_refs.iter().zip(pages.iter()) {
        let mut page = pdf.page(*page_id);
        page.parent(pages_id);
        page.media_box(Rect::new(0.0, 0.0, PAGE_WIDTH, PAGE_HEIGHT));
        page.contents(*content_id);
        page.resources().fonts().pair(FONT_NAME, font_id);
        page.finish();
        pdf.stream(*content_id, stream);
    }

    pdf.finish()
}

#[derive(Debug, Clone)]
pub struct CashReportOfficerRow {
    pub officer_name: String,
    pub payout_count: i64,
    pub total_nominal: i64,
}

#[derive(Debug, Clone)]
pub struct CashReportData {
    pub report_date: NaiveDate,
    pub printed_at_wib: String,
    pub printed_by: String,
    pub rows: Vec<CashReportOfficerRow>,
}

/// Merender PDF Laporan Kas Harian per petugas untuk dicocokkan dengan kas kecil.
pub fn render_cash_report_pdf(data: &CashReportData) -> Vec<u8> {
    let mut pages: Vec<Vec<u8>> = Vec::new();
    let mut content = Content::new();
    let mut page_no = 1usize;

    draw_cash_report_header(&mut content, data, page_no);

    let mut y = 744.0;
    draw_cash_report_table_header(&mut content, y);
    y -= 20.0;

    let mut sum_count: i64 = 0;
    let mut sum_nominal: i64 = 0;

    for (idx, row) in data.rows.iter().enumerate() {
        if y < 140.0 {
            pages.push(content.finish());
            page_no += 1;
            content = Content::new();
            draw_cash_report_header(&mut content, data, page_no);
            y = 744.0;
            draw_cash_report_table_header(&mut content, y);
            y -= 20.0;
        }
        show_text(&mut content, 9.0, MARGIN_LEFT, y, &(idx + 1).to_string());
        show_text(&mut content, 9.0, 90.0, y, &row.officer_name);
        show_text_right(&mut content, 9.0, 415.0, y, &row.payout_count.to_string());
        show_text_right(
            &mut content,
            9.0,
            MARGIN_RIGHT,
            y,
            &format_rupiah(row.total_nominal),
        );
        sum_count += row.payout_count;
        sum_nominal += row.total_nominal;
        y -= 20.0;
    }

    if data.rows.is_empty() {
        show_text(
            &mut content,
            9.0,
            MARGIN_LEFT,
            y,
            "Tidak ada payout terkonfirmasi pada tanggal ini.",
        );
        y -= 20.0;
    }

    if y < 120.0 {
        pages.push(content.finish());
        page_no += 1;
        content = Content::new();
        draw_cash_report_header(&mut content, data, page_no);
        y = 744.0;
    }

    draw_line(&mut content, MARGIN_LEFT, y + 10.0, MARGIN_RIGHT, y + 10.0);
    show_text(&mut content, 10.0, MARGIN_LEFT, y - 4.0, "TOTAL");
    show_text_right(&mut content, 10.0, 415.0, y - 4.0, &sum_count.to_string());
    show_text_right(
        &mut content,
        10.0,
        MARGIN_RIGHT,
        y - 4.0,
        &format_rupiah(sum_nominal),
    );
    draw_line(&mut content, MARGIN_LEFT, y - 10.0, MARGIN_RIGHT, y - 10.0);

    draw_cash_report_footer(&mut content);
    pages.push(content.finish());

    build_pdf_document(pages)
}

pub fn render_payout_receipt_pdf(data: &ReceiptData) -> Vec<u8> {
    let mut pages: Vec<Vec<u8>> = Vec::new();
    let mut content = Content::new();
    let mut page_no = 1usize;

    draw_header(&mut content, data, page_no);
    draw_info(&mut content, data);

    let mut y = 610.0;
    draw_table_header(&mut content, y);
    y -= 20.0;

    for settlement in &data.settlements {
        if y < 180.0 {
            pages.push(content.finish());
            page_no += 1;
            content = Content::new();
            draw_header(&mut content, data, page_no);
            y = 760.0;
            draw_table_header(&mut content, y);
            y -= 20.0;
        }
        draw_settlement_row(&mut content, y, settlement);
        y -= 20.0;
    }

    if data.settlements.is_empty() {
        show_text(
            &mut content,
            9.0,
            MARGIN_LEFT,
            y,
            "Tidak ada settlement terkait pada payout ini.",
        );
        y -= 20.0;
    }

    show_text(&mut content, 10.0, MARGIN_LEFT, y, "TOTAL PENCAIRAN");
    show_text_right(&mut content, 11.0, MARGIN_RIGHT, y, &format_rupiah(data.amount));
    draw_line(&mut content, MARGIN_LEFT, y - 4.0, MARGIN_RIGHT, y - 4.0);
    y -= 30.0;

    if y < 240.0 {
        pages.push(content.finish());
        page_no += 1;
        content = Content::new();
        draw_header(&mut content, data, page_no);
        y = 700.0;
    }

    draw_signatures(&mut content, y - 10.0, data);
    pages.push(content.finish());

    build_pdf_document(pages)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_data() -> ReceiptData {
        ReceiptData {
            receipt_no: "KW-20261203-001".to_string(),
            payout_date: NaiveDate::from_ymd_opt(2026, 12, 3).unwrap(),
            tenant_name: "Kantin Sehat UPITRA".to_string(),
            tenant_owner: "Ibu Siti".to_string(),
            bank_name: "BCA".to_string(),
            bank_account: "1234567890".to_string(),
            amount: 1_250_000,
            settlements: vec![ReceiptSettlement {
                business_date: NaiveDate::from_ymd_opt(2026, 12, 2).unwrap(),
                voucher_count: 250,
                subtotal: 1_250_000,
            }],
            finance_name: "Biro Keuangan".to_string(),
        }
    }

    #[test]
    fn pdf_header_and_indonesian_labels_are_rendered() {
        let bytes = render_payout_receipt_pdf(&sample_data());
        assert!(bytes.starts_with(b"%PDF-"));
        assert!(bytes.ends_with(b"%%EOF\n") || bytes.ends_with(b"%%EOF"));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("KUITANSI PENCAIRAN DANA"));
        assert!(text.contains("Kantin Sehat UPITRA"));
        assert!(text.contains("KW-20261203-001"));
    }

    #[test]
    fn non_ascii_characters_are_sanitized() {
        assert_eq!(ascii_text("Café Ñandú"), "Cafe Nandu");
        assert_eq!(ascii_text("日本語"), "???");
        assert_eq!(format_rupiah(1_250_000), "Rp 1.250.000");
        assert_eq!(format_rupiah(0), "Rp 0");
    }

    #[test]
    fn ascii_text_menjaga_makna_karakter_umum() {
        assert_eq!(
            ascii_text("Kantin Café “Bu Sri” – Stan 1"),
            "Kantin Cafe \"Bu Sri\" - Stan 1"
        );
        assert_eq!(
            ascii_text("Kuitansi pembayaran sewa kantin"),
            "Kuitansi pembayaran sewa kantin"
        );
        assert_eq!(ascii_text("Ünïversité Ñandú"), "Universite Nandu");
    }

    #[test]
    fn cash_report_pdf_renders_rows_totals_and_footer() {
        let data = CashReportData {
            report_date: NaiveDate::from_ymd_opt(2026, 10, 26).unwrap(),
            printed_at_wib: "26/10/2026 16:30 WIB".to_string(),
            printed_by: "Petugas Café – Rina".to_string(),
            rows: vec![
                CashReportOfficerRow {
                    officer_name: "Budi Santoso".to_string(),
                    payout_count: 3,
                    total_nominal: 1_500_000,
                },
                CashReportOfficerRow {
                    officer_name: "Siti Aminah".to_string(),
                    payout_count: 2,
                    total_nominal: 745_000,
                },
            ],
        };

        let bytes = render_cash_report_pdf(&data);
        assert!(bytes.starts_with(b"%PDF-"));
        assert!(bytes.ends_with(b"%%EOF\n") || bytes.ends_with(b"%%EOF"));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("Laporan Kas Harian - 26/10/2026"));
        assert!(text.contains("Dicetak pada 26/10/2026 16:30 WIB oleh Petugas Cafe - Rina"));
        assert!(text.contains("Nama Petugas"));
        assert!(text.contains("Jumlah Payout"));
        assert!(text.contains("Total Nominal"));
        assert!(text.contains("Budi Santoso"));
        assert!(text.contains("Rp 1.500.000"));
        assert!(text.contains("Siti Aminah"));
        assert!(text.contains("Rp 745.000"));
        assert!(text.contains("TOTAL"));
        assert!(text.contains("Rp 2.245.000"));
        assert!(text.contains(
            "Laporan ini dicocokkan dengan uang di kas kecil. Tanda tangan: ____________"
        ));
    }

    #[test]
    fn cash_report_pdf_renders_empty_table_with_zero_total() {
        let data = CashReportData {
            report_date: NaiveDate::from_ymd_opt(2026, 10, 27).unwrap(),
            printed_at_wib: "27/10/2026 17:00 WIB".to_string(),
            printed_by: "Admin Kas".to_string(),
            rows: vec![],
        };

        let bytes = render_cash_report_pdf(&data);
        assert!(bytes.starts_with(b"%PDF-"));
        assert!(bytes.ends_with(b"%%EOF\n") || bytes.ends_with(b"%%EOF"));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("Laporan Kas Harian - 27/10/2026"));
        assert!(text.contains("TOTAL"));
        assert!(text.contains("Rp 0"));
        assert!(text.contains(
            "Laporan ini dicocokkan dengan uang di kas kecil. Tanda tangan: ____________"
        ));
    }
}
