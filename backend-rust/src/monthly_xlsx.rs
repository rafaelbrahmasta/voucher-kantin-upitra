//! Pembuat berkas rekap bulanan pencairan dalam format Excel (.xlsx) asli.
//!
//! Menggunakan crate pure Rust `rust_xlsxwriter` untuk menghasilkan 2 worksheet:
//! - "Rekap Payout": rincian transaksi pencairan berstatus 'confirmed'/'transferred'.
//! - "Ringkasan per Tenant": agregasi total pencairan per tenant (urut nominal DESC).

use chrono::{Datelike, NaiveDateTime, Timelike};
use rust_xlsxwriter::{ExcelDateTime, Format, FormatBorder, Workbook, XlsxError};
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct MonthlyPayoutRow {
    pub confirmed_at_wib: NaiveDateTime,
    pub receipt_no: String,
    pub tenant_id: i64,
    pub tenant_name: String,
    pub tenant_owner: String,
    pub voucher_count: i64,
    pub amount: i64,
    pub adjustment_amount: i64,
    pub total_paid: i64,
    pub officer_name: String,
}

#[derive(Debug, Clone)]
pub struct MonthlyTenantSummaryRow {
    pub tenant_id: i64,
    pub tenant_name: String,
    pub payout_count: i64,
    pub total_voucher: i64,
    pub total_paid: i64,
}

#[derive(Debug, Clone)]
pub struct MonthlyReportData {
    pub rows: Vec<MonthlyPayoutRow>,
}

impl MonthlyReportData {
    /// Mengagregasi baris payout menjadi ringkasan per tenant, diurutkan Total Dibayar DESC.
    pub fn summarize_by_tenant(&self) -> Vec<MonthlyTenantSummaryRow> {
        let mut by_tenant: BTreeMap<i64, MonthlyTenantSummaryRow> = BTreeMap::new();
        for r in &self.rows {
            let entry = by_tenant
                .entry(r.tenant_id)
                .or_insert_with(|| MonthlyTenantSummaryRow {
                    tenant_id: r.tenant_id,
                    tenant_name: r.tenant_name.clone(),
                    payout_count: 0,
                    total_voucher: 0,
                    total_paid: 0,
                });
            entry.payout_count += 1;
            entry.total_voucher += r.voucher_count;
            entry.total_paid += r.total_paid;
        }

        let mut summary: Vec<MonthlyTenantSummaryRow> = by_tenant.into_values().collect();
        summary.sort_by(|a, b| {
            b.total_paid
                .cmp(&a.total_paid)
                .then_with(|| a.tenant_name.cmp(&b.tenant_name))
                .then_with(|| a.tenant_id.cmp(&b.tenant_id))
        });
        summary
    }
}

fn to_excel_datetime(dt: NaiveDateTime) -> Result<ExcelDateTime, XlsxError> {
    ExcelDateTime::from_ymd(
        dt.year().clamp(1900, 9999) as u16,
        dt.month() as u8,
        dt.day() as u8,
    )?
    .and_hms(dt.hour() as u16, dt.minute() as u8, dt.second() as f64)
}

/// Menghasilkan byte berkas `.xlsx` rekap bulanan (2 sheet: Rekap Payout & Ringkasan per Tenant).
pub fn render_monthly_xlsx(data: &MonthlyReportData) -> Result<Vec<u8>, XlsxError> {
    let mut workbook = Workbook::new();

    let header_fmt = Format::new()
        .set_bold()
        .set_background_color(0xE5E7EB_u32)
        .set_border_bottom(FormatBorder::Thin);
    let date_fmt = Format::new().set_num_format("dd/mm/yyyy hh:mm");
    let int_fmt = Format::new().set_num_format("#,##0");
    let total_text_fmt = Format::new().set_bold().set_border_top(FormatBorder::Thin);
    let total_num_fmt = Format::new()
        .set_bold()
        .set_border_top(FormatBorder::Thin)
        .set_num_format("#,##0");

    // ── Sheet 1: Rekap Payout ─────────────────────────────────────────
    {
        let sheet = workbook.add_worksheet();
        sheet.set_name("Rekap Payout")?;
        sheet.set_freeze_panes(1, 0)?;

        let headers = [
            "No",
            "Tanggal Konfirmasi (WIB)",
            "Nomor Kuitansi",
            "Nama Tenant",
            "Pemilik Tenant",
            "Jumlah Voucher",
            "Nominal Voucher (Rp)",
            "Adjustment (Rp)",
            "Total Dibayar (Rp)",
            "Petugas Keuangan",
        ];
        for (col, title) in headers.iter().enumerate() {
            sheet.write_string_with_format(0, col as u16, *title, &header_fmt)?;
        }

        let mut sum_vouchers: i64 = 0;
        let mut sum_amount: i64 = 0;
        let mut sum_adjustment: i64 = 0;
        let mut sum_total_paid: i64 = 0;

        for (idx, item) in data.rows.iter().enumerate() {
            let row = (idx + 1) as u32;
            let excel_dt = to_excel_datetime(item.confirmed_at_wib)?;

            sheet.write_number(row, 0, (idx + 1) as f64)?;
            sheet.write_datetime_with_format(row, 1, &excel_dt, &date_fmt)?;
            sheet.write_string(row, 2, &item.receipt_no)?;
            sheet.write_string(row, 3, &item.tenant_name)?;
            sheet.write_string(row, 4, &item.tenant_owner)?;
            sheet.write_number_with_format(row, 5, item.voucher_count as f64, &int_fmt)?;
            sheet.write_number_with_format(row, 6, item.amount as f64, &int_fmt)?;
            sheet.write_number_with_format(row, 7, item.adjustment_amount as f64, &int_fmt)?;
            sheet.write_number_with_format(row, 8, item.total_paid as f64, &int_fmt)?;
            sheet.write_string(row, 9, &item.officer_name)?;

            sum_vouchers += item.voucher_count;
            sum_amount += item.amount;
            sum_adjustment += item.adjustment_amount;
            sum_total_paid += item.total_paid;
        }

        let total_row = (data.rows.len() + 1) as u32;
        sheet.write_string_with_format(total_row, 0, "TOTAL", &total_text_fmt)?;
        for col in [1u16, 2, 3, 4, 9] {
            sheet.write_string_with_format(total_row, col, "", &total_text_fmt)?;
        }
        sheet.write_number_with_format(total_row, 5, sum_vouchers as f64, &total_num_fmt)?;
        sheet.write_number_with_format(total_row, 6, sum_amount as f64, &total_num_fmt)?;
        sheet.write_number_with_format(total_row, 7, sum_adjustment as f64, &total_num_fmt)?;
        sheet.write_number_with_format(total_row, 8, sum_total_paid as f64, &total_num_fmt)?;

        sheet.autofit();
        sheet.set_column_width(0, 6.0)?;
        sheet.set_column_width(1, 24.0)?;
    }

    // ── Sheet 2: Ringkasan per Tenant ─────────────────────────────────
    {
        let sheet = workbook.add_worksheet();
        sheet.set_name("Ringkasan per Tenant")?;
        sheet.set_freeze_panes(1, 0)?;

        let headers = [
            "No",
            "Nama Tenant",
            "Jumlah Payout",
            "Total Voucher",
            "Total Dibayar (Rp)",
        ];
        for (col, title) in headers.iter().enumerate() {
            sheet.write_string_with_format(0, col as u16, *title, &header_fmt)?;
        }

        let summary_rows = data.summarize_by_tenant();
        let mut sum_payout_count: i64 = 0;
        let mut sum_total_voucher: i64 = 0;
        let mut sum_total_paid: i64 = 0;

        for (idx, item) in summary_rows.iter().enumerate() {
            let row = (idx + 1) as u32;
            sheet.write_number(row, 0, (idx + 1) as f64)?;
            sheet.write_string(row, 1, &item.tenant_name)?;
            sheet.write_number_with_format(row, 2, item.payout_count as f64, &int_fmt)?;
            sheet.write_number_with_format(row, 3, item.total_voucher as f64, &int_fmt)?;
            sheet.write_number_with_format(row, 4, item.total_paid as f64, &int_fmt)?;

            sum_payout_count += item.payout_count;
            sum_total_voucher += item.total_voucher;
            sum_total_paid += item.total_paid;
        }

        let total_row = (summary_rows.len() + 1) as u32;
        sheet.write_string_with_format(total_row, 0, "TOTAL", &total_text_fmt)?;
        sheet.write_string_with_format(total_row, 1, "", &total_text_fmt)?;
        sheet.write_number_with_format(total_row, 2, sum_payout_count as f64, &total_num_fmt)?;
        sheet.write_number_with_format(total_row, 3, sum_total_voucher as f64, &total_num_fmt)?;
        sheet.write_number_with_format(total_row, 4, sum_total_paid as f64, &total_num_fmt)?;

        sheet.autofit();
        sheet.set_column_width(0, 6.0)?;
    }

    workbook.save_to_buffer()
}

#[cfg(test)]
mod tests {
    use super::*;
    use calamine::{open_workbook_from_rs, Data, Reader, Xlsx};
    use chrono::NaiveDate;
    use std::io::Cursor;

    fn sample_dt(y: i32, m: u32, d: u32, h: u32, min: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(h, min, 0)
            .unwrap()
    }

    #[test]
    fn monthly_xlsx_renders_two_sheets_and_tenant_totals() {
        let data = MonthlyReportData {
            rows: vec![
                MonthlyPayoutRow {
                    confirmed_at_wib: sample_dt(2026, 10, 5, 16, 20),
                    receipt_no: "KW-20261005-001".to_string(),
                    tenant_id: 1,
                    tenant_name: "Kantin Sehat".to_string(),
                    tenant_owner: "Ibu Sari".to_string(),
                    voucher_count: 10,
                    amount: 50_000,
                    adjustment_amount: -5_000,
                    total_paid: 45_000,
                    officer_name: "Petugas A".to_string(),
                },
                MonthlyPayoutRow {
                    confirmed_at_wib: sample_dt(2026, 10, 12, 16, 45),
                    receipt_no: "KW-20261012-002".to_string(),
                    tenant_id: 2,
                    tenant_name: "Kantin Barokah".to_string(),
                    tenant_owner: "Pak Budi".to_string(),
                    voucher_count: 20,
                    amount: 100_000,
                    adjustment_amount: 0,
                    total_paid: 100_000,
                    officer_name: "Petugas B".to_string(),
                },
                MonthlyPayoutRow {
                    confirmed_at_wib: sample_dt(2026, 10, 20, 17, 10),
                    receipt_no: "KW-20261020-001".to_string(),
                    tenant_id: 1,
                    tenant_name: "Kantin Sehat".to_string(),
                    tenant_owner: "Ibu Sari".to_string(),
                    voucher_count: 5,
                    amount: 25_000,
                    adjustment_amount: 2_000,
                    total_paid: 27_000,
                    officer_name: "Petugas A".to_string(),
                },
            ],
        };

        let bytes = render_monthly_xlsx(&data).expect("render xlsx berhasil");
        assert!(bytes.starts_with(b"PK"));

        let mut wb: Xlsx<_> = open_workbook_from_rs(Cursor::new(bytes)).expect("buka xlsx");
        assert_eq!(
            wb.sheet_names(),
            vec![
                "Rekap Payout".to_string(),
                "Ringkasan per Tenant".to_string()
            ]
        );

        // Sheet 1 assertions
        let s1 = wb.worksheet_range("Rekap Payout").expect("sheet 1 ada");
        assert_eq!(s1.get_value((0, 0)), Some(&Data::String("No".to_string())));
        assert_eq!(
            s1.get_value((0, 8)),
            Some(&Data::String("Total Dibayar (Rp)".to_string()))
        );
        assert_eq!(s1.get_value((4, 0)), Some(&Data::String("TOTAL".to_string())));
        assert_eq!(s1.get_value((4, 5)), Some(&Data::Float(35.0)));
        assert_eq!(s1.get_value((4, 6)), Some(&Data::Float(175_000.0)));
        assert_eq!(s1.get_value((4, 7)), Some(&Data::Float(-3_000.0)));
        assert_eq!(s1.get_value((4, 8)), Some(&Data::Float(172_000.0)));

        // Sheet 2 assertions (sorted Total Dibayar DESC: Kantin Barokah 100k > Kantin Sehat 72k)
        let s2 = wb
            .worksheet_range("Ringkasan per Tenant")
            .expect("sheet 2 ada");
        assert_eq!(
            s2.get_value((1, 1)),
            Some(&Data::String("Kantin Barokah".to_string()))
        );
        assert_eq!(s2.get_value((1, 2)), Some(&Data::Float(1.0)));
        assert_eq!(s2.get_value((1, 3)), Some(&Data::Float(20.0)));
        assert_eq!(s2.get_value((1, 4)), Some(&Data::Float(100_000.0)));

        assert_eq!(
            s2.get_value((2, 1)),
            Some(&Data::String("Kantin Sehat".to_string()))
        );
        assert_eq!(s2.get_value((2, 2)), Some(&Data::Float(2.0)));
        assert_eq!(s2.get_value((2, 3)), Some(&Data::Float(15.0)));
        assert_eq!(s2.get_value((2, 4)), Some(&Data::Float(72_000.0)));

        assert_eq!(s2.get_value((3, 0)), Some(&Data::String("TOTAL".to_string())));
        assert_eq!(s2.get_value((3, 2)), Some(&Data::Float(3.0)));
        assert_eq!(s2.get_value((3, 3)), Some(&Data::Float(35.0)));
        assert_eq!(s2.get_value((3, 4)), Some(&Data::Float(172_000.0)));
    }

    #[test]
    fn monthly_xlsx_empty_month_renders_valid_workbook_with_zero_totals() {
        let bytes = render_monthly_xlsx(&MonthlyReportData { rows: vec![] })
            .expect("render xlsx kosong berhasil");
        assert!(bytes.starts_with(b"PK"));

        let mut wb: Xlsx<_> = open_workbook_from_rs(Cursor::new(bytes)).expect("buka xlsx");
        let s1 = wb.worksheet_range("Rekap Payout").expect("sheet 1 ada");
        assert_eq!(s1.get_value((1, 0)), Some(&Data::String("TOTAL".to_string())));
        assert_eq!(s1.get_value((1, 5)), Some(&Data::Float(0.0)));
        assert_eq!(s1.get_value((1, 8)), Some(&Data::Float(0.0)));

        let s2 = wb
            .worksheet_range("Ringkasan per Tenant")
            .expect("sheet 2 ada");
        assert_eq!(s2.get_value((1, 0)), Some(&Data::String("TOTAL".to_string())));
        assert_eq!(s2.get_value((1, 2)), Some(&Data::Float(0.0)));
        assert_eq!(s2.get_value((1, 3)), Some(&Data::Float(0.0)));
        assert_eq!(s2.get_value((1, 4)), Some(&Data::Float(0.0)));
    }
}
