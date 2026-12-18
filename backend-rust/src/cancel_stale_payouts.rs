use sqlx::{PgPool, Row};

#[derive(Clone, Debug, serde::Serialize)]
pub struct CancelStalePayoutsSummary {
    pub cancelled_count: usize,
    pub released_settlement_count: u64,
    pub details: Vec<String>,
}

/// Membatalkan payout `pending` yang umurnya sudah lebih dari 15 menit menurut
/// jam database, lalu melepaskan settlement terkait agar bisa diklaim ulang.
///
/// Semua langkah berada dalam satu transaksi atomik. Perubahan payout memakai
/// kondisi `WHERE status = 'pending'`, sehingga jika tenant lebih dulu
/// mengonfirmasi (status menjadi `transferred`), job ini tidak menimpa hasilnya.
/// Voucher TIDAK dilepas dari settlement; settlement tetap berstatus `ready`.
pub async fn run_cancel_stale_payouts(pool: &PgPool) -> Result<CancelStalePayoutsSummary, String> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|e| format!("Gagal memulai transaksi cancel stale payouts: {}", e))?;

    let rows = sqlx::query(
        r#"
        UPDATE payouts
        SET status = 'cancelled'::payout_status,
            cancelled_reason = 'Dibatalkan otomatis: batas konfirmasi 15 menit terlewati'
        WHERE status = 'pending'
          AND created_at <= now() - interval '15 minutes'
        RETURNING id, tenant_id, amount, COALESCE(receipt_no, '') AS receipt_no
        "#,
    )
    .fetch_all(&mut *tx)
    .await
    .map_err(|e| format!("Gagal membatalkan payout pending yang kedaluwarsa: {}", e))?;

    let payout_ids: Vec<i64> = rows.iter().map(|r| r.get("id")).collect();

    let released_settlement_rows: Vec<(i64, chrono::NaiveDate, i32, i32)> =
        if payout_ids.is_empty() {
            Vec::new()
        } else {
            sqlx::query_as(
                r#"
                UPDATE settlements
                SET payout_id = NULL
                WHERE payout_id = ANY($1)
                  AND status = 'ready'::settlement_status
                RETURNING id, business_date, voucher_count, total_amount
                "#,
            )
            .bind(&payout_ids)
            .fetch_all(&mut *tx)
            .await
            .map_err(|e| {
                format!(
                    "Gagal melepaskan settlement dari payout yang dibatalkan: {}",
                    e
                )
            })?
        };

    let released_settlement_count = released_settlement_rows.len() as u64;
    let released_settlement_ids: Vec<i64> = released_settlement_rows
        .iter()
        .map(|(id, ..)| *id)
        .collect();
    let released_settlement_dates: Vec<String> = released_settlement_rows
        .iter()
        .map(|(_, d, ..)| d.to_string())
        .collect();
    let released_settlements: Vec<serde_json::Value> = released_settlement_rows
        .iter()
        .map(|(id, business_date, voucher_count, total_amount)| {
            serde_json::json!({
                "settlement_id": id,
                "business_date": business_date.to_string(),
                "voucher_count": voucher_count,
                "amount": total_amount,
            })
        })
        .collect();

    let mut details = Vec::new();
    let mut payouts_json = Vec::new();
    for row in &rows {
        let payout_id: i64 = row.get("id");
        let tenant_id: i64 = row.get("tenant_id");
        let amount: i32 = row.get("amount");
        let receipt_no: String = row.get("receipt_no");

        details.push(format!(
            "Payout #{} tenant #{} ({}) Rp{} -> cancelled",
            payout_id, tenant_id, receipt_no, amount
        ));
        payouts_json.push(serde_json::json!({
            "payout_id": payout_id,
            "tenant_id": tenant_id,
            "amount": amount,
            "receipt_no": receipt_no,
        }));
    }

    crate::db::write_audit_log_tx(
        &mut tx,
        None,
        "PAYOUT_CANCEL_STALE",
        None,
        serde_json::json!({
            "cancelled_count": rows.len(),
            "released_settlement_count": released_settlement_count,
            "released_settlement_ids": released_settlement_ids,
            "released_settlement_dates": released_settlement_dates,
            "released_settlements": released_settlements,
            "payouts": payouts_json,
            "rule": "pending lebih dari 15 menit (now() database) dibatalkan otomatis",
        }),
        Some("Payout pending melewati batas konfirmasi 15 menit; dibatalkan oleh job dan settlement dilepas untuk klaim ulang"),
        None,
    )
    .await
    .map_err(|e| format!("Gagal mencatat audit_log cancel stale payouts: {}", e))?;

    tx.commit()
        .await
        .map_err(|e| format!("Gagal commit transaksi cancel stale payouts: {}", e))?;

    Ok(CancelStalePayoutsSummary {
        cancelled_count: rows.len(),
        released_settlement_count,
        details,
    })
}
