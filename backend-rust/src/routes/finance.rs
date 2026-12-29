use crate::routes::admin::DateQuery;
use crate::AppState;
use axum::extract::{ConnectInfo, Extension, Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::IntoResponse;
use axum::Json;
use axum_extra::extract::cookie::CookieJar;
use chrono::Datelike;
use std::net::SocketAddr;
use std::sync::Arc;

pub async fn handle_finance_summary(
    State(state): State<Arc<AppState>>,
    Query(query): Query<DateQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    // Default ke hari ini dalam WIB (UTC+7)
    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let today_wib = chrono::Utc::now()
        .with_timezone(&wib)
        .format("%Y-%m-%d")
        .to_string();
    let date_str = query
        .tanggal
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| today_wib.clone());
    let is_today = date_str == today_wib;

    let sum_sql = r#"
        SELECT count(*) AS issued,
               count(*) FILTER (WHERE status = 'used') AS used,
               count(*) FILTER (WHERE status = 'void') AS void,
               count(*) FILTER (WHERE status = 'expired') AS expired,
               COALESCE(sum(amount) FILTER (WHERE status = 'used'), 0) AS nominal,
               COALESCE(sum(amount), 0) AS budget_issued,
               COALESCE(sum(amount) FILTER (WHERE status = 'expired'), 0) AS budget_expired,
               COALESCE(sum(amount) FILTER (WHERE status = 'void'), 0) AS budget_void,
               COALESCE(sum(amount) FILTER (WHERE status = 'issued'), 0) AS budget_remaining
        FROM vouchers
        WHERE voucher_date = $1::date
    "#;

    use sqlx::Row;
    let row = sqlx::query(sum_sql)
        .bind(&date_str)
        .fetch_one(&state.pool)
        .await
        .map_err(internal_error)?;

    let issued: i64 = row.get("issued");
    let used: i64 = row.get("used");
    let void: i64 = row.get("void");
    let expired: i64 = row.get("expired");
    let nominal: i64 = row.get("nominal");

    let unused = issued - used - void - expired;
    let pct_used = if issued > 0 {
        (used as f64 / issued as f64 * 100.0) as i64
    } else {
        0
    };
    let pct_expired = if issued > 0 {
        (expired as f64 / issued as f64 * 100.0) as i64
    } else {
        0
    };
    let pct_void = if issued > 0 {
        (void as f64 / issued as f64 * 100.0) as i64
    } else {
        0
    };

    // Hitung nominal anggaran aktual dari kolom `vouchers.amount` (tidak lagi hardcode Rp5.000).
    let budget_issued: i64 = row.get("budget_issued");
    let budget_used = nominal;
    let budget_expired: i64 = row.get("budget_expired");
    let budget_void: i64 = row.get("budget_void");
    let budget_remaining: i64 = row.get("budget_remaining");

    let per_tenant_sql = r#"
        SELECT t.name, count(v.id) AS count, COALESCE(sum(v.amount), 0)::bigint AS amount
        FROM tenants t
        LEFT JOIN vouchers v ON v.used_by_tenant_id = t.id AND v.voucher_date = $1::date AND v.status = 'used'
        WHERE t.is_active
        GROUP BY t.id, t.name
        ORDER BY count(v.id) DESC, t.name ASC
    "#;

    let tenant_rows = sqlx::query(per_tenant_sql)
        .bind(&date_str)
        .fetch_all(&state.pool)
        .await
        .unwrap_or_default();

    let tenants: Vec<serde_json::Value> = tenant_rows
        .iter()
        .map(|r| {
            serde_json::json!({
                "Name": r.get::<String, _>("name"),
                "Count": r.get::<i64, _>("count"),
                "Amount": r.get::<i64, _>("amount"),
            })
        })
        .collect();

    // Transaksi terbaru hari ini (5 terakhir)
    let recent_sql = r#"
        SELECT s.name AS staff, s.unit, COALESCE(t.name, '-') AS kantin,
               v.amount::bigint AS amount, v.used_at
        FROM vouchers v
        JOIN staff s ON s.id = v.staff_id
        LEFT JOIN tenants t ON t.id = v.used_by_tenant_id
        WHERE v.voucher_date = $1::date AND v.status = 'used'
        ORDER BY v.used_at DESC
        LIMIT 5
    "#;

    let recent_rows = sqlx::query(recent_sql)
        .bind(&date_str)
        .fetch_all(&state.pool)
        .await
        .unwrap_or_default();

    let recent: Vec<serde_json::Value> = recent_rows
        .iter()
        .map(|r| {
            let at_utc_opt: Option<chrono::DateTime<chrono::Utc>> = r.get("used_at");
            let (at_iso, time_str) = if let Some(utc) = at_utc_opt {
                let at_wib = utc.with_timezone(&wib);
                (at_wib.to_rfc3339(), at_wib.format("%H:%M").to_string())
            } else {
                ("".to_string(), "-".to_string())
            };
            let kantin = r.get::<String, _>("kantin");
            serde_json::json!({
                "Staff": r.get::<String, _>("staff"),
                "Unit": r.get::<String, _>("unit"),
                "Kantin": kantin,
                "Tenant": kantin,
                "Amount": r.get::<i64, _>("amount"),
                "At": at_iso,
                "TimeStr": time_str,
            })
        })
        .collect();

    Ok(Json(serde_json::json!({
        "date": date_str,
        "dateLabel": date_str,
        "isToday": is_today,
        "sum": {
            "Issued": issued,
            "Used": used,
            "Nominal": nominal,
            "Void": void,
            "Expired": expired,
        },
        "unused": unused.max(0),
        "pctUsed": pct_used,
        "pctExpired": pct_expired,
        "pctVoid": pct_void,
        "budgetIssued": budget_issued,
        "budgetUsed": budget_used,
        "budgetExpired": budget_expired,
        "budgetVoid": budget_void,
        "budgetRemaining": budget_remaining,
        "tenants": tenants,
        "recent": recent,
    })))
}

/// Baris tunggakan (arrears) yang belum diambil untuk satu tanggal acuan.
/// Dipakai bersama oleh halaman pencairan dan detail stan agar perhitungannya tunggal.
#[derive(Debug, Clone)]
pub struct ArrearsRow {
    pub tenant_id: i64,
    pub business_date: chrono::NaiveDate,
    pub count: i64,
    pub amount: i64,
}

/// Ambil tunggakan: tanggal sebelum `reference_date` (maksimal 31 hari ke belakang)
/// yang memiliki voucher 'used' tetapi belum terbayar. Bila `tenant_id` diisi,
/// hasil dibatasi untuk stan tersebut.
pub async fn load_arrears_rows(
    pool: &sqlx::PgPool,
    reference_date: chrono::NaiveDate,
    tenant_id: Option<i64>,
) -> Result<Vec<ArrearsRow>, sqlx::Error> {
    use sqlx::Row;
    let arrears_sql = r#"
        SELECT v.used_by_tenant_id AS tenant_id,
               v.voucher_date AS business_date,
               count(*)::bigint AS count,
               COALESCE(sum(v.amount), 0)::bigint AS amount
        FROM vouchers v
        LEFT JOIN settlements s
            ON s.tenant_id = v.used_by_tenant_id
           AND s.business_date = v.voucher_date
        WHERE v.status = 'used'
          AND v.used_by_tenant_id IS NOT NULL
          AND v.voucher_date < $1::date
          AND v.voucher_date >= $1::date - 31
          AND ($2::bigint IS NULL OR v.used_by_tenant_id = $2)
          AND (
              s.id IS NULL
              OR (s.status = 'ready'::settlement_status AND s.payout_id IS NULL)
          )
        GROUP BY v.used_by_tenant_id, v.voucher_date
        ORDER BY v.used_by_tenant_id ASC, v.voucher_date ASC
    "#;

    let rows = sqlx::query(arrears_sql)
        .bind(reference_date)
        .bind(tenant_id)
        .fetch_all(pool)
        .await?;

    Ok(rows
        .into_iter()
        .map(|r| ArrearsRow {
            tenant_id: r.get("tenant_id"),
            business_date: r.get("business_date"),
            count: r.get("count"),
            amount: r.get("amount"),
        })
        .collect())
}

/// Baris tunggakan (belum dicairkan) untuk semua tanggal tanpa batas 31 hari.
#[derive(Debug, Clone)]
pub struct UnpaidRow {
    pub tenant_id: i64,
    pub tenant_name: String,
    pub business_date: chrono::NaiveDate,
    pub count: i64,
    pub amount: i64,
}

/// Ringkasan tunggakan lintas tanggal beserta total payout `pending` (terpisah, tidak dihitung dua kali).
#[derive(Debug, Clone)]
pub struct UnpaidSummary {
    pub total_amount: i64,
    pub total_count: i64,
    pub pending_amount: i64,
    pub pending_count: i64,
    pub items: Vec<UnpaidRow>,
}

/// Ambil seluruh voucher `used` yang belum dicairkan lintas semua tanggal (termasuk hari ini
/// dan lebih dari 31 hari lalu, tanpa memfilter `tenants.is_active`), disamakan dengan definisi
/// `ready_amount` pada `handle_finance_tenant_breakdown`:
/// - `s.id IS NULL`, atau
/// - `s.status = 'ready' AND s.payout_id IS NULL` (termasuk payout disputed/cancelled yang dilepas).
/// Payout `pending` tidak ikut ke `total_amount`/`items`, tetapi dikembalikan terpisah
/// di `pending_amount`/`pending_count` agar tidak dihitung dua kali.
pub async fn load_all_unpaid_summary(
    pool: &sqlx::PgPool,
    tenant_id: Option<i64>,
) -> Result<UnpaidSummary, sqlx::Error> {
    use sqlx::Row;

    let unpaid_sql = r#"
        SELECT v.used_by_tenant_id AS tenant_id,
               t.name AS tenant_name,
               v.voucher_date AS business_date,
               COUNT(*)::bigint AS count,
               COALESCE(SUM(v.amount), 0)::bigint AS amount
        FROM vouchers v
        JOIN tenants t ON t.id = v.used_by_tenant_id
        LEFT JOIN settlements s
            ON s.id = v.settlement_id
            OR (v.settlement_id IS NULL AND s.tenant_id = v.used_by_tenant_id AND s.business_date = v.voucher_date)
        WHERE v.status = 'used'
          AND v.used_by_tenant_id IS NOT NULL
          AND ($1::bigint IS NULL OR v.used_by_tenant_id = $1)
          AND (
              s.id IS NULL
              OR (s.status = 'ready'::settlement_status AND s.payout_id IS NULL)
          )
        GROUP BY v.used_by_tenant_id, t.name, v.voucher_date
        ORDER BY v.voucher_date ASC, t.name ASC, v.used_by_tenant_id ASC
    "#;

    let rows = sqlx::query(unpaid_sql)
        .bind(tenant_id)
        .fetch_all(pool)
        .await?;

    let mut total_amount: i64 = 0;
    let mut total_count: i64 = 0;
    let mut items = Vec::with_capacity(rows.len());
    for r in rows {
        let count: i64 = r.get("count");
        let amount: i64 = r.get("amount");
        total_count += count;
        total_amount += amount;
        items.push(UnpaidRow {
            tenant_id: r.get("tenant_id"),
            tenant_name: r.get("tenant_name"),
            business_date: r.get("business_date"),
            count,
            amount,
        });
    }

    let pending_sql = r#"
        SELECT COUNT(*)::bigint AS pending_count,
               COALESCE(SUM(v.amount), 0)::bigint AS pending_amount
        FROM vouchers v
        JOIN settlements s
            ON s.id = v.settlement_id
            OR (v.settlement_id IS NULL AND s.tenant_id = v.used_by_tenant_id AND s.business_date = v.voucher_date)
        JOIN payouts p ON p.id = s.payout_id
        WHERE v.status = 'used'
          AND v.used_by_tenant_id IS NOT NULL
          AND ($1::bigint IS NULL OR v.used_by_tenant_id = $1)
          AND p.status = 'pending'::payout_status
    "#;

    let pending_row = sqlx::query(pending_sql)
        .bind(tenant_id)
        .fetch_one(pool)
        .await?;

    Ok(UnpaidSummary {
        total_amount,
        total_count,
        pending_amount: pending_row.get("pending_amount"),
        pending_count: pending_row.get("pending_count"),
        items,
    })
}

pub async fn handle_finance_payouts(
    State(state): State<Arc<AppState>>,
    Query(query): Query<DateQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let today_wib = chrono::Utc::now()
        .with_timezone(&wib)
        .format("%Y-%m-%d")
        .to_string();
    let date_str = query
        .tanggal
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| today_wib.clone());

    let sql = r#"
        SELECT t.id, t.name, COALESCE(t.stall_location, '') AS stall,
               t.owner_name AS owner,
               COALESCE(t.bank_name, '-') AS bank_name,
               COALESCE(t.bank_account, '-') AS bank_account,
               t.is_active AS active,
               t.is_open,
               count(v.id) AS count,
               COALESCE(sum(v.amount), 0)::bigint AS amount,
               COALESCE(s.status = 'paid', false) AS transferred,
               t.bank_change_pending,
               t.bank_changed_at,
               lp.id AS payout_id,
               lp.status AS payout_status,
               lp.receipt_no AS receipt_no,
               lp.dispute_reason AS dispute_reason,
               lp.cancelled_reason AS cancelled_reason,
               COALESCE(lp.is_expired_pending, false) AS is_expired_pending,
               lp.expired_at
        FROM tenants t
        LEFT JOIN vouchers v ON v.used_by_tenant_id = t.id AND v.voucher_date = $1::date AND v.status = 'used'
        LEFT JOIN settlements s ON s.tenant_id = t.id AND s.business_date = $1::date
        LEFT JOIN LATERAL (
            SELECT p.id, p.status::text AS status, p.receipt_no, p.dispute_reason, p.cancelled_reason,
                   (p.status = 'pending' AND p.created_at <= now() - interval '15 minutes') AS is_expired_pending,
                   p.created_at + interval '15 minutes' AS expired_at
            FROM payouts p
            WHERE p.tenant_id = t.id
              AND (
                  p.id = s.payout_id
                  OR p.id IN (
                      SELECT (al.detail->>'payout_id')::bigint
                      FROM audit_log al
                      WHERE al.action = 'PAYOUT_CLAIM'
                        AND al.detail->>'business_date' = $1::date::text
                        AND al.detail->>'tenant_id' = t.id::text
                        AND al.detail->>'payout_id' ~ '^[0-9]+$'
                  )
                  OR (
                      (p.created_at AT TIME ZONE 'Asia/Jakarta')::date = $1::date
                      AND NOT EXISTS (
                          SELECT 1
                          FROM audit_log al2
                          WHERE al2.action = 'PAYOUT_CLAIM'
                            AND al2.detail->>'payout_id' = p.id::text
                      )
                  )
              )
            ORDER BY (p.id = s.payout_id) DESC NULLS LAST, p.id DESC
            LIMIT 1
        ) lp ON true
        WHERE t.is_active
        GROUP BY t.id, t.name, t.stall_location, t.owner_name, t.bank_name, t.bank_account,
                 t.is_active, t.is_open, t.bank_change_pending, t.bank_changed_at,
                 s.status, lp.id, lp.status, lp.receipt_no, lp.dispute_reason, lp.cancelled_reason,
                 lp.is_expired_pending, lp.expired_at
        ORDER BY t.name ASC
    "#;

    use sqlx::Row;
    let rows = sqlx::query(sql)
        .bind(&date_str)
        .fetch_all(&state.pool)
        .await
        .map_err(internal_error)?;

    // Tunggakan: tanggal SEBELUM tanggal yang dilihat (maksimal 31 hari ke belakang)
    // yang memiliki voucher 'used' tetapi belum terbayar. Dianggap belum terbayar bila
    // settlement belum dibuat, atau settlement masih 'ready' dan belum tertaut payout.
    let reference_date = chrono::NaiveDate::parse_from_str(&date_str, "%Y-%m-%d")
        .map_err(internal_error)?;
    let arrears_rows = load_arrears_rows(&state.pool, reference_date, None)
        .await
        .map_err(internal_error)?;

    let mut arrears_by_tenant: std::collections::HashMap<i64, Vec<(String, i64, i64)>> =
        std::collections::HashMap::new();
    for r in &arrears_rows {
        arrears_by_tenant
            .entry(r.tenant_id)
            .or_default()
            .push((
                r.business_date.format("%Y-%m-%d").to_string(),
                r.count,
                r.amount,
            ));
    }

    let mut total_count: i64 = 0;
    let mut total_amount: i64 = 0;
    let mut total_arrears_amount: i64 = 0;
    let mut pending_bank_changes_count: usize = 0;
    let mut expired_pending_count: usize = 0;

    let payouts: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
            let tenant_id: i64 = r.get("id");
            let count: i64 = r.get("count");
            let amount: i64 = r.get("amount");
            let settlement_paid: bool = r.get("transferred");
            let mut payout_status: Option<String> = r.get("payout_status");
            let transferred = settlement_paid || payout_status.as_deref() == Some("transferred");
            if payout_status.is_none() && transferred {
                payout_status = Some("transferred".to_string());
            }
            let payout_id: Option<i64> = r.get("payout_id");
            let receipt_no: Option<String> = r.get("receipt_no");
            let dispute_reason: Option<String> = r.get("dispute_reason");
            let cancelled_reason: Option<String> = r.get("cancelled_reason");
            let is_expired_pending: bool = r.get("is_expired_pending");
            let expired_at: Option<chrono::DateTime<chrono::Utc>> = r.get("expired_at");
            let bank_change_pending: bool = r.get("bank_change_pending");
            let bank_changed_at: Option<chrono::DateTime<chrono::Utc>> = r.get("bank_changed_at");
            if bank_change_pending {
                pending_bank_changes_count += 1;
            }
            if is_expired_pending {
                expired_pending_count += 1;
            }
            total_count += count;
            total_amount += amount;

            let tenant_arrears = arrears_by_tenant.remove(&tenant_id).unwrap_or_default();
            let arrears_amount: i64 = tenant_arrears.iter().map(|(_, _, a)| *a).sum();
            let total_with_arrears = amount + arrears_amount;
            total_arrears_amount += arrears_amount;
            let arrears_json: Vec<serde_json::Value> = tenant_arrears
                .into_iter()
                .map(|(date, count, amount)| {
                    serde_json::json!({
                        "date": date,
                        "count": count,
                        "amount": amount,
                    })
                })
                .collect();

            serde_json::json!({
                "id": tenant_id,
                "name": r.get::<String, _>("name"),
                "stall": r.get::<String, _>("stall"),
                "owner": r.get::<String, _>("owner"),
                "bankName": r.get::<String, _>("bank_name"),
                "bankAccount": r.get::<String, _>("bank_account"),
                "bankChangePending": bank_change_pending,
                "bankChangedAt": bank_changed_at.map(|t| t.to_rfc3339()),
                "count": count,
                "amount": amount,
                "active": r.get::<bool, _>("active"),
                "isOpen": r.get::<bool, _>("is_open"),
                "transferred": transferred,
                "payoutStatus": payout_status,
                "payoutId": payout_id,
                "receiptNo": receipt_no,
                "disputeReason": dispute_reason,
                "cancelledReason": cancelled_reason,
                "isExpiredPending": is_expired_pending,
                "expiredAt": expired_at.map(|t| t.to_rfc3339()),
                "arrears": arrears_json,
                "totalWithArrears": total_with_arrears,
            })
        })
        .collect();

    Ok(Json(serde_json::json!({
        "date": date_str,
        "dateLabel": date_str,
        "payouts": payouts,
        "totalCount": total_count,
        "totalAmount": total_amount,
        "totalWithArrears": total_amount + total_arrears_amount,
        "pendingBankChangesCount": pending_bank_changes_count,
        "expiredPendingCount": expired_pending_count,
    })))
}

/// GET /api/finance/tenants/:id/detail?tanggal=YYYY-MM-DD
/// Rincian satu stan untuk Biro Keuangan/Admin (baca saja): tunggakan per tanggal
/// (memakai `load_arrears_rows`), total bulanan (memakai `get_tenant_monthly_history`),
/// payout pending beserta hitung mundur, riwayat pencairan, dan info rekening.
pub async fn handle_finance_tenant_detail(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    Path(tenant_id): Path<i64>,
    Query(query): Query<DateQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    use sqlx::Row;

    if finance_session_identity(&state, &jar).is_none() {
        return Err(unauthorized(
            "Sesi Biro Keuangan atau Admin tidak sah atau kedaluwarsa. Silakan login kembali.",
        ));
    }

    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let today_wib = chrono::Utc::now().with_timezone(&wib).date_naive();
    let reference_date = match query
        .tanggal
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => parse_strict_date(raw).map_err(|e| e.to_status_and_json())?,
        None => today_wib,
    };
    let date_str = reference_date.format("%Y-%m-%d").to_string();

    let tenant = crate::db::get_tenant(&state.pool, tenant_id)
        .await
        .map_err(internal_error)?
        .ok_or_else(|| not_found("Stan kantin tidak ditemukan."))?;

    let old_bank: Option<(Option<String>, Option<String>)> = sqlx::query_as(
        r#"
        SELECT detail->>'old_bank_name', detail->>'old_bank_account'
        FROM audit_log
        WHERE action = 'TENANT_BANK_UPDATE'
          AND detail->>'tenant_id' = $1
          AND detail->>'bank_changed' = 'true'
        ORDER BY id DESC
        LIMIT 1
        "#,
    )
    .bind(tenant_id.to_string())
    .fetch_optional(&state.pool)
    .await
    .map_err(internal_error)?;
    let (old_bank_name, old_bank_account) = match old_bank {
        Some((name, account)) => (name, account),
        None => (None, None),
    };

    // Tunggakan per tanggal (fungsi bersama, jangan menulis query tunggakan baru).
    let arrears_rows = load_arrears_rows(&state.pool, reference_date, Some(tenant_id))
        .await
        .map_err(internal_error)?;
    let arrears_total_count: i64 = arrears_rows.iter().map(|r| r.count).sum();
    let arrears_total_amount: i64 = arrears_rows.iter().map(|r| r.amount).sum();
    let arrears: Vec<serde_json::Value> = arrears_rows
        .iter()
        .map(|r| {
            serde_json::json!({
                "date": r.business_date.format("%Y-%m-%d").to_string(),
                "count": r.count,
                "amount": r.amount,
            })
        })
        .collect();

    // Total bulanan memakai fungsi riwayat bulanan yang sudah ada.
    let month_start =
        chrono::NaiveDate::from_ymd_opt(reference_date.year(), reference_date.month(), 1)
            .expect("tanggal awal bulan selalu valid");
    let history = crate::db::get_tenant_monthly_history(&state.pool, tenant_id, month_start)
        .await
        .map_err(internal_error)?;

    let today_row = sqlx::query(
        r#"
        SELECT count(*) AS count, COALESCE(sum(amount), 0)::bigint AS amount
        FROM vouchers
        WHERE used_by_tenant_id = $1
          AND voucher_date = $2
          AND status = 'used'
        "#,
    )
    .bind(tenant_id)
    .bind(reference_date)
    .fetch_one(&state.pool)
    .await
    .map_err(internal_error)?;
    let today_count: i64 = today_row.get("count");
    let today_amount: i64 = today_row.get("amount");

    // Payout pending + rincian tanggal + hitung mundur 15 menit.
    let pending_row = sqlx::query(
        r#"
        SELECT id, receipt_no, amount, created_at,
               GREATEST(
                   0,
                   EXTRACT(EPOCH FROM (created_at + interval '15 minutes' - now()))
               )::bigint AS remaining_seconds,
               (created_at <= now() - interval '15 minutes') AS is_expired,
               created_at + interval '15 minutes' AS expired_at
        FROM payouts
        WHERE tenant_id = $1 AND status = 'pending'
        ORDER BY created_at DESC, id DESC
        LIMIT 1
        "#,
    )
    .bind(tenant_id)
    .fetch_optional(&state.pool)
    .await
    .map_err(internal_error)?;

    let settlement_json_row = |r: &sqlx::postgres::PgRow| -> serde_json::Value {
        let business_date: chrono::NaiveDate = r.get("business_date");
        serde_json::json!({
            "date": business_date.format("%Y-%m-%d").to_string(),
            "voucher_count": r.get::<i32, _>("voucher_count"),
            "total_amount": r.get::<i32, _>("total_amount"),
            "status": r.get::<String, _>("status"),
        })
    };

    let pending = match pending_row {
        Some(p) => {
            let payout_id: i64 = p.get("id");
            let created_at: chrono::DateTime<chrono::Utc> = p.get("created_at");
            let settlement_rows = sqlx::query(
                r#"
                SELECT business_date, voucher_count, total_amount, status::text AS status
                FROM settlements
                WHERE payout_id = $1
                ORDER BY business_date ASC
                "#,
            )
            .bind(payout_id)
            .fetch_all(&state.pool)
            .await
            .map_err(internal_error)?;
            let dates: Vec<serde_json::Value> =
                settlement_rows.iter().map(|r| settlement_json_row(r)).collect();
            Some(serde_json::json!({
                "id": payout_id,
                "receipt_no": p.get::<Option<String>, _>("receipt_no"),
                "amount": p.get::<i32, _>("amount"),
                "created_at": created_at.with_timezone(&wib).to_rfc3339(),
                "remaining_seconds": p.get::<i64, _>("remaining_seconds"),
                "is_expired": p.get::<bool, _>("is_expired"),
                "isExpiredPending": p.get::<bool, _>("is_expired"),
                "expired_at": p
                    .get::<chrono::DateTime<chrono::Utc>, _>("expired_at")
                    .with_timezone(&wib)
                    .to_rfc3339(),
                "expiredAt": p
                    .get::<chrono::DateTime<chrono::Utc>, _>("expired_at")
                    .with_timezone(&wib)
                    .to_rfc3339(),
                "dates": dates,
            }))
        }
        None => None,
    };

    // Riwayat pencairan stan.
    let payout_rows = sqlx::query(
        r#"
        SELECT p.id, p.receipt_no, p.amount, p.adjustment_amount, p.adjustment_note,
               p.status::text AS status, p.created_at, p.confirmed_at,
               p.tenant_confirmed_at, p.dispute_reason, p.cancelled_reason,
               p.reference_no, p.transfer_date, p.proof_data, p.proof_mime,
               creator.display_name AS created_by_name,
               confirmer.display_name AS confirmed_by_name
        FROM payouts p
        LEFT JOIN users creator ON creator.id = p.created_by
        LEFT JOIN users confirmer ON confirmer.id = p.tenant_confirmed_by
        WHERE p.tenant_id = $1
        ORDER BY COALESCE(p.tenant_confirmed_at, p.confirmed_at, p.created_at) DESC, p.id DESC
        LIMIT 100
        "#,
    )
    .bind(tenant_id)
    .fetch_all(&state.pool)
    .await
    .map_err(internal_error)?;

    let payout_ids: Vec<i64> = payout_rows.iter().map(|r| r.get("id")).collect();
    let settlement_rows = if payout_ids.is_empty() {
        Vec::new()
    } else {
        sqlx::query(
            r#"
            SELECT payout_id, business_date, voucher_count, total_amount, status::text AS status
            FROM settlements
            WHERE payout_id = ANY($1)
            ORDER BY business_date ASC
            "#,
        )
        .bind(&payout_ids)
        .fetch_all(&state.pool)
        .await
        .map_err(internal_error)?
    };
    let mut dates_by_payout: std::collections::HashMap<i64, Vec<serde_json::Value>> =
        std::collections::HashMap::new();
    for r in &settlement_rows {
        let payout_id: i64 = r.get("payout_id");
        dates_by_payout
            .entry(payout_id)
            .or_default()
            .push(settlement_json_row(r));
    }

    let history_json: Vec<serde_json::Value> = payout_rows
        .iter()
        .map(|r| {
            let payout_id: i64 = r.get("id");
            let created_at: chrono::DateTime<chrono::Utc> = r.get("created_at");
            let confirmed_at: Option<chrono::DateTime<chrono::Utc>> = r.get("confirmed_at");
            let tenant_confirmed_at: Option<chrono::DateTime<chrono::Utc>> =
                r.get("tenant_confirmed_at");
            let confirmation_time = tenant_confirmed_at.or(confirmed_at);
            let dates = dates_by_payout.remove(&payout_id).unwrap_or_default();
            serde_json::json!({
                "id": payout_id,
                "receipt_no": r.get::<Option<String>, _>("receipt_no"),
                "amount": r.get::<i32, _>("amount"),
                "adjustment_amount": r.get::<i32, _>("adjustment_amount"),
                "adjustment_note": r.get::<Option<String>, _>("adjustment_note"),
                "status": r.get::<String, _>("status"),
                "created_at": created_at.with_timezone(&wib).to_rfc3339(),
                "confirmed_at": confirmation_time.map(|t| t.with_timezone(&wib).to_rfc3339()),
                "officer": r.get::<Option<String>, _>("created_by_name"),
                "created_by": r.get::<Option<String>, _>("created_by_name"),
                "confirmed_by": r.get::<Option<String>, _>("confirmed_by_name"),
                "dispute_reason": r.get::<Option<String>, _>("dispute_reason"),
                "cancelled_reason": r.get::<Option<String>, _>("cancelled_reason"),
                "reference_no": r.get::<Option<String>, _>("reference_no"),
                "transfer_date": r
                    .get::<Option<chrono::NaiveDate>, _>("transfer_date")
                    .map(|d| d.format("%Y-%m-%d").to_string()),
                "proof_url": proof_data_url(
                    r.get::<Option<String>, _>("proof_data"),
                    r.get::<Option<String>, _>("proof_mime"),
                ),
                "proofUrl": proof_data_url(
                    r.get::<Option<String>, _>("proof_data"),
                    r.get::<Option<String>, _>("proof_mime"),
                ),
                "dates": dates,
            })
        })
        .collect();

    Ok(Json(serde_json::json!({
        "date": date_str,
        "tenant": {
            "id": tenant.id,
            "name": tenant.name,
            "stall": tenant.stall_location.clone().unwrap_or_default(),
            "owner": tenant.owner_name,
            "bankName": tenant.bank_name.clone().unwrap_or_else(|| "-".to_string()),
            "bankAccount": tenant.bank_account.clone().unwrap_or_else(|| "-".to_string()),
            "oldBankName": old_bank_name,
            "oldBankAccount": old_bank_account,
            "bankChangePending": tenant.bank_change_pending,
            "bankChangedAt": tenant.bank_changed_at.map(|t| t.with_timezone(&wib).to_rfc3339()),
            "active": tenant.is_active,
            "isOpen": tenant.is_open,
        },
        "today": { "count": today_count, "amount": today_amount },
        "arrears": arrears,
        "arrearsTotalCount": arrears_total_count,
        "arrearsTotalAmount": arrears_total_amount,
        "pending": pending,
        "history": history_json,
        "month": {
            "month": history.month,
            "count": history.count,
            "total": history.total,
            "voidCount": history.void_count,
        },
    })))
}

/// Batas maksimum jumlah tanggal pada satu klaim pencairan multi-hari.
pub const MAX_CLAIM_DATES: usize = 31;

#[derive(serde::Deserialize)]
pub struct PayoutClaimRequest {
    #[serde(rename = "tenantId")]
    pub tenant_id: i64,
    pub date: String,
    /// Opsional: daftar tanggal bisnis yang akan dicairkan dalam satu payout.
    #[serde(default)]
    pub dates: Option<Vec<String>>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ClaimResult {
    /// Nomor kuitansi baru diterbitkan saat tenant mengonfirmasi payout (`transferred`),
    /// sehingga payout `pending` selalu `None` dan tidak menghabiskan nomor urut.
    pub receipt_no: Option<String>,
    pub payout_id: i64,
    /// Dipertahankan untuk kompatibilitas: berisi settlement pertama.
    pub settlement_id: i64,
    /// Seluruh settlement yang tercakup dalam payout ini (satu per tanggal bisnis).
    pub settlement_ids: Vec<i64>,
    pub count: i64,
    pub amount: i64,
}

#[derive(Debug)]
pub enum ClaimError {
    InvalidDate(String),
    FutureDate,
    BeforeCutoff,
    TenantNotFound,
    AlreadyPaid,
    NoVouchers,
    Conflict(String),
    DbError(String),
}

impl std::fmt::Display for ClaimError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClaimError::InvalidDate(msg) => write!(f, "{}", msg),
            ClaimError::FutureDate => write!(f, "Tidak dapat mencairkan dana untuk tanggal di masa depan."),
            ClaimError::BeforeCutoff => write!(f, "Pencairan dana hari ini baru dapat dilakukan setelah jam operasional voucher ditutup (pukul 16:00 WIB). Hal ini untuk memastikan seluruh staf telah selesai bertransaksi dan tidak ada voucher yang tertinggal."),
            ClaimError::TenantNotFound => write!(f, "Stan kantin tidak ditemukan."),
            ClaimError::AlreadyPaid => write!(f, "Pencairan kas untuk stan dan tanggal ini sudah selesai dilakukan (mencegah pencairan ganda)."),
            ClaimError::NoVouchers => write!(f, "Tidak ada transaksi voucher baru yang belum dicairkan pada tanggal ini"),
            ClaimError::Conflict(msg) => write!(f, "{}", msg),
            ClaimError::DbError(msg) => write!(f, "{}", msg),
        }
    }
}

impl std::error::Error for ClaimError {}

impl ClaimError {
    pub fn to_status_and_json(&self) -> (StatusCode, Json<serde_json::Value>) {
        match self {
            ClaimError::InvalidDate(_)
            | ClaimError::FutureDate
            | ClaimError::BeforeCutoff
            | ClaimError::AlreadyPaid
            | ClaimError::NoVouchers => (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": self.to_string() })),
            ),
            ClaimError::TenantNotFound => (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": self.to_string() })),
            ),
            ClaimError::Conflict(_) => (
                StatusCode::CONFLICT,
                Json(serde_json::json!({ "error": self.to_string() })),
            ),
            ClaimError::DbError(msg) => {
                tracing::error!("Database error pada proses pencairan kas: {}", msg);
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({
                        "error": "Terjadi kesalahan internal pada server saat memproses pencairan."
                    })),
                )
            }
        }
    }
}

// ── Helper endpoint payout tenant ────────────────────────────────────

const TENANT_COOKIE: &str = "tenant_sess";
const PAYOUT_CONFIRM_WINDOW_MINUTES: i64 = 15;
const MAX_REASON_CHARS: usize = 500;

#[derive(serde::Deserialize)]
pub struct PayoutDisputeRequest {
    pub reason: String,
}

#[derive(serde::Deserialize)]
pub struct PayoutCancelRequest {
    #[serde(default)]
    pub reason: String,
}

#[derive(serde::Deserialize, Default)]
pub struct PayoutConfirmRequest {
    #[serde(default)]
    pub reference_no: String,
    #[serde(default)]
    pub transfer_date: Option<String>,
    #[serde(default)]
    pub proof_data: Option<String>,
    #[serde(default)]
    pub proof_mime: Option<String>,
}

fn proof_data_url(proof_data: Option<String>, proof_mime: Option<String>) -> Option<String> {
    let data = proof_data?;
    let data = data.trim();
    if data.is_empty() {
        return None;
    }
    if data.starts_with("data:") {
        return Some(data.to_string());
    }
    let mime = proof_mime
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .unwrap_or("image/jpeg");
    Some(format!("data:{};base64,{}", mime, data))
}

fn validate_cancel_reason(raw: &str) -> Result<String, (StatusCode, Json<serde_json::Value>)> {
    let reason = raw.trim().to_string();
    if reason.is_empty() {
        return Err(bad_request("Alasan pembatalan wajib diisi."));
    }
    if reason.chars().count() > MAX_REASON_CHARS {
        return Err(bad_request("Alasan pembatalan maksimal 500 karakter."));
    }
    Ok(reason)
}

fn unauthorized(msg: &str) -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::UNAUTHORIZED,
        Json(serde_json::json!({ "error": msg })),
    )
}

fn bad_request(msg: &str) -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::BAD_REQUEST,
        Json(serde_json::json!({ "error": msg })),
    )
}

fn not_found(msg: &str) -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::NOT_FOUND,
        Json(serde_json::json!({ "error": msg })),
    )
}

fn conflict(msg: &str) -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::CONFLICT,
        Json(serde_json::json!({ "error": msg })),
    )
}

fn forbidden(msg: &str) -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::FORBIDDEN,
        Json(serde_json::json!({ "error": msg })),
    )
}

fn internal_error(e: impl std::fmt::Display) -> (StatusCode, Json<serde_json::Value>) {
    tracing::error!("Kesalahan internal server (finance): {}", e);
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(serde_json::json!({ "error": "Terjadi kesalahan internal pada server." })),
    )
}

/// Identitas tenant diambil HANYA dari cookie sesi tenant yang sah.
async fn tenant_id_from_session(state: &crate::AppState, jar: &CookieJar) -> Option<i64> {
    let now_unix = chrono::Utc::now().timestamp();
    let cookie = jar.get(TENANT_COOKIE)?;
    let sess =
        crate::crypto::decode_tenant_session(&state.config.qr_key, cookie.value(), now_unix)?;
    match crate::db::is_session_valid(&state.pool, sess.tenant_id, sess.version).await {
        Ok(true) => Some(sess.tenant_id),
        _ => None,
    }
}

/// B1 & C4.7: Validasi format tanggal persis YYYY-MM-DD
pub fn parse_strict_date(date_str: &str) -> Result<chrono::NaiveDate, ClaimError> {
    let parts: Vec<&str> = date_str.split('-').collect();
    if parts.len() != 3 || parts[0].len() != 4 || parts[1].len() != 2 || parts[2].len() != 2 {
        return Err(ClaimError::InvalidDate(
            "Format tanggal tidak valid. Gunakan format persis YYYY-MM-DD (mis. 2026-01-05)."
                .to_string(),
        ));
    }
    let d = chrono::NaiveDate::parse_from_str(date_str, "%Y-%m-%d").map_err(|_| {
        ClaimError::InvalidDate(
            "Format tanggal tidak valid. Gunakan format persis YYYY-MM-DD.".to_string(),
        )
    })?;
    if d.format("%Y-%m-%d").to_string() != date_str {
        return Err(ClaimError::InvalidDate(
            "Format tanggal tidak valid. Gunakan format persis YYYY-MM-DD.".to_string(),
        ));
    }
    Ok(d)
}

/// Validasi format bulan persis YYYY-MM (7 karakter, bulan 01-12).
pub fn parse_strict_month(month_str: &str) -> Result<chrono::NaiveDate, ClaimError> {
    let parts: Vec<&str> = month_str.split('-').collect();
    if month_str.len() != 7
        || parts.len() != 2
        || parts[0].len() != 4
        || parts[1].len() != 2
        || !parts[0].bytes().all(|b| b.is_ascii_digit())
        || !parts[1].bytes().all(|b| b.is_ascii_digit())
    {
        return Err(ClaimError::InvalidDate(
            "Format bulan tidak valid. Gunakan format persis YYYY-MM (mis. 2026-10)."
                .to_string(),
        ));
    }
    let year: i32 = parts[0].parse().map_err(|_| {
        ClaimError::InvalidDate(
            "Format bulan tidak valid. Gunakan format persis YYYY-MM.".to_string(),
        )
    })?;
    let month: u32 = parts[1].parse().map_err(|_| {
        ClaimError::InvalidDate(
            "Format bulan tidak valid. Gunakan format persis YYYY-MM.".to_string(),
        )
    })?;
    if year < 1 || !(1..=12).contains(&month) {
        return Err(ClaimError::InvalidDate(
            "Bulan tidak valid. Gunakan tahun 0001-9999 dan bulan antara 01 sampai 12.".to_string(),
        ));
    }
    let first_day = chrono::NaiveDate::from_ymd_opt(year, month, 1).ok_or_else(|| {
        ClaimError::InvalidDate(
            "Format bulan tidak valid. Gunakan format persis YYYY-MM.".to_string(),
        )
    })?;
    if first_day.format("%Y-%m").to_string() != month_str {
        return Err(ClaimError::InvalidDate(
            "Format bulan tidak valid. Gunakan format persis YYYY-MM.".to_string(),
        ));
    }
    Ok(first_day)
}

/// C1: Logika klaim pencairan diekstrak menjadi fungsi mandiri yang bisa dipanggil tes.
pub async fn claim_payout(
    pool: &sqlx::PgPool,
    tenant_id: i64,
    claim_date: chrono::NaiveDate,
    user_id: i64,
    now_wib: chrono::DateTime<chrono::FixedOffset>,
) -> Result<ClaimResult, ClaimError> {
    claim_payout_with_ip(pool, tenant_id, claim_date, user_id, now_wib, None).await
}

/// Sama seperti `claim_payout`, tetapi mencatat IP pemanggil pada audit_log.
pub async fn claim_payout_with_ip(
    pool: &sqlx::PgPool,
    tenant_id: i64,
    claim_date: chrono::NaiveDate,
    user_id: i64,
    now_wib: chrono::DateTime<chrono::FixedOffset>,
    client_ip: Option<&str>,
) -> Result<ClaimResult, ClaimError> {
    claim_payout_with_mode(pool, tenant_id, claim_date, user_id, now_wib, client_ip, false).await
}

pub async fn claim_payout_with_mode(
    pool: &sqlx::PgPool,
    tenant_id: i64,
    claim_date: chrono::NaiveDate,
    user_id: i64,
    now_wib: chrono::DateTime<chrono::FixedOffset>,
    client_ip: Option<&str>,
    bypass_cutoff: bool,
) -> Result<ClaimResult, ClaimError> {
    claim_payout_internal(
        pool,
        tenant_id,
        vec![claim_date],
        false,
        user_id,
        now_wib,
        client_ip,
        bypass_cutoff,
    )
    .await
}

/// Klaim pencairan untuk beberapa tanggal bisnis sekaligus dalam satu payout.
pub async fn claim_payout_dates(
    pool: &sqlx::PgPool,
    tenant_id: i64,
    dates: &[chrono::NaiveDate],
    user_id: i64,
    now_wib: chrono::DateTime<chrono::FixedOffset>,
) -> Result<ClaimResult, ClaimError> {
    claim_payout_dates_with_ip(pool, tenant_id, dates, user_id, now_wib, None).await
}

/// Sama seperti `claim_payout_dates`, tetapi mencatat IP pemanggil pada audit_log.
pub async fn claim_payout_dates_with_ip(
    pool: &sqlx::PgPool,
    tenant_id: i64,
    dates: &[chrono::NaiveDate],
    user_id: i64,
    now_wib: chrono::DateTime<chrono::FixedOffset>,
    client_ip: Option<&str>,
) -> Result<ClaimResult, ClaimError> {
    claim_payout_dates_with_mode(pool, tenant_id, dates, user_id, now_wib, client_ip, false).await
}

#[allow(clippy::too_many_arguments)]
pub async fn claim_payout_dates_with_mode(
    pool: &sqlx::PgPool,
    tenant_id: i64,
    dates: &[chrono::NaiveDate],
    user_id: i64,
    now_wib: chrono::DateTime<chrono::FixedOffset>,
    client_ip: Option<&str>,
    bypass_cutoff: bool,
) -> Result<ClaimResult, ClaimError> {
    if dates.is_empty() {
        return Err(ClaimError::InvalidDate(
            "Daftar tanggal pencairan wajib berisi minimal satu tanggal.".to_string(),
        ));
    }
    if dates.len() > MAX_CLAIM_DATES {
        return Err(ClaimError::InvalidDate(format!(
            "Maksimal {} tanggal dalam satu pencairan.",
            MAX_CLAIM_DATES
        )));
    }

    let mut seen = std::collections::HashSet::new();
    for d in dates {
        if !seen.insert(*d) {
            return Err(ClaimError::InvalidDate(format!(
                "Tanggal duplikat dalam daftar pencairan: {}.",
                d
            )));
        }
    }

    let mut sorted = dates.to_vec();
    sorted.sort();

    let today_wib = now_wib.date_naive();
    let closing_time = chrono::NaiveTime::from_hms_opt(16, 0, 0).unwrap();
    for d in &sorted {
        if *d > today_wib {
            return Err(ClaimError::FutureDate);
        }
        if !bypass_cutoff && *d == today_wib && now_wib.time() < closing_time {
            return Err(ClaimError::BeforeCutoff);
        }
        if !bypass_cutoff && matches!(d.weekday(), chrono::Weekday::Sat | chrono::Weekday::Sun) {
            return Err(ClaimError::InvalidDate(format!(
                "Tanggal {} bukan hari kerja (akhir pekan).",
                d
            )));
        }
    }

    if !bypass_cutoff {
        let holiday_date: Option<chrono::NaiveDate> = sqlx::query_scalar(
            "SELECT date FROM holidays WHERE date = ANY($1) ORDER BY date ASC LIMIT 1",
        )
        .bind(&sorted)
        .fetch_optional(pool)
        .await
        .map_err(|e| ClaimError::DbError(format!("Gagal memeriksa hari libur: {}", e)))?;
        if let Some(h) = holiday_date {
            return Err(ClaimError::InvalidDate(format!(
                "Tanggal {} adalah hari libur sehingga tidak dapat dicairkan.",
                h
            )));
        }
    }

    claim_payout_internal(
        pool,
        tenant_id,
        sorted,
        true,
        user_id,
        now_wib,
        client_ip,
        bypass_cutoff,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn claim_payout_internal(
    pool: &sqlx::PgPool,
    tenant_id: i64,
    dates: Vec<chrono::NaiveDate>,
    multi_day: bool,
    user_id: i64,
    now_wib: chrono::DateTime<chrono::FixedOffset>,
    client_ip: Option<&str>,
    bypass_cutoff: bool,
) -> Result<ClaimResult, ClaimError> {
    use sqlx::Row;

    let today_wib = now_wib.date_naive();
    let closing_time = chrono::NaiveTime::from_hms_opt(16, 0, 0).unwrap();
    for d in &dates {
        if *d > today_wib {
            return Err(ClaimError::FutureDate);
        }
        if !bypass_cutoff && *d == today_wib && now_wib.time() < closing_time {
            return Err(ClaimError::BeforeCutoff);
        }
    }

    // Seluruh proses pencairan kas dibungkus dalam SATU transaksi database dengan ROW LOCKING
    let mut tx = pool
        .begin()
        .await
        .map_err(|e| ClaimError::DbError(format!("Gagal memulai transaksi database: {}", e)))?;

    // 1. Kunci baris stan di tabel tenants agar serial (anti race condition / klik ganda)
    let lock_tenant_sql =
        "SELECT id, bank_change_pending FROM tenants WHERE id = $1 FOR UPDATE";
    let tenant_row: Option<(i64, bool)> = sqlx::query_as(lock_tenant_sql)
        .bind(tenant_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| ClaimError::DbError(format!("Gagal mengunci tenant id={}: {}", tenant_id, e)))?;

    match tenant_row {
        None => return Err(ClaimError::TenantNotFound),
        Some((_, true)) => {
            return Err(ClaimError::Conflict(
                "Rekening bank stan ini baru diubah oleh Admin IT dan belum diverifikasi oleh Biro Keuangan. Harap lakukan verifikasi rekening terlebih dahulu sebelum mencairkan dana."
                    .to_string(),
            ));
        }
        Some((_, false)) => {}
    }

    // 2. Kunci voucher yang layak diklaim LEBIH DULU, lalu settlement.
    //    Urutan kunci voucher -> settlement harus sama dengan void_voucher_at
    //    agar dua transaksi tidak saling menunggu (deadlock).
    //    (a) belum punya settlement_id, atau
    //    (b) sudah ter-link ke settlement tenant+tanggal yang sama
    //        (mis. dibuat close_day, atau payout sebelumnya dibatalkan/disanggah).
    //    Filter payout_id sengaja tidak dipakai di sini karena settlement dengan
    //    payout pending basi baru dilepaskan pada langkah 1b di bawah.
    let lock_vouchers_sql = r#"
        SELECT v.id, v.amount, v.voucher_date
        FROM vouchers v
        LEFT JOIN settlements s ON s.id = v.settlement_id
        WHERE v.used_by_tenant_id = $1
          AND v.voucher_date = ANY($2)
          AND v.status = 'used'
          AND (
              v.settlement_id IS NULL
              OR (s.tenant_id = $1 AND s.business_date = v.voucher_date)
          )
        ORDER BY v.voucher_date ASC, v.id ASC
        FOR UPDATE OF v
    "#;
    let voucher_rows: Vec<(i64, i32, chrono::NaiveDate)> = sqlx::query_as(lock_vouchers_sql)
        .bind(tenant_id)
        .bind(&dates)
        .fetch_all(&mut *tx)
        .await
        .map_err(|e| ClaimError::DbError(e.to_string()))?;

    let mut vouchers_by_date: std::collections::BTreeMap<
        chrono::NaiveDate,
        Vec<(i64, i32)>,
    > = std::collections::BTreeMap::new();
    for (id, amount, business_date) in voucher_rows {
        vouchers_by_date
            .entry(business_date)
            .or_default()
            .push((id, amount));
    }

    if multi_day {
        for d in &dates {
            if vouchers_by_date
                .get(d)
                .map_or(true, |vouchers| vouchers.is_empty())
            {
                return Err(ClaimError::NoVouchers);
            }
        }
    }

    // 1b. Batalkan payout pending basi milik tenant ini (created_at <= now() - 15 menit)
    //     sebelum INSERT payout baru, agar indeks unik parsial pending tidak memblokir klaim.
    //     Payout pending yang belum 15 menit tidak disentuh dan tetap memblokir klaim.
    let stale_rows = sqlx::query(
        r#"
        UPDATE payouts
        SET status = 'cancelled'::payout_status,
            cancelled_reason = 'Kedaluwarsa otomatis saat klaim baru'
        WHERE tenant_id = $1
          AND status = 'pending'
          AND created_at <= now() - interval '15 minutes'
        RETURNING id, amount, COALESCE(receipt_no, '') AS receipt_no
        "#,
    )
    .bind(tenant_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(|e| {
        ClaimError::DbError(format!(
            "Gagal membatalkan payout pending yang kedaluwarsa: {}",
            e
        ))
    })?;

    if !stale_rows.is_empty() {
        let stale_payout_ids: Vec<i64> = stale_rows.iter().map(|r| r.get("id")).collect();
        let released_rows = sqlx::query(
            r#"
            UPDATE settlements
            SET payout_id = NULL
            WHERE payout_id = ANY($1)
              AND status = 'ready'::settlement_status
            RETURNING id, business_date, voucher_count, total_amount
            "#,
        )
        .bind(&stale_payout_ids)
        .fetch_all(&mut *tx)
        .await
        .map_err(|e| {
            ClaimError::DbError(format!(
                "Gagal melepaskan settlement dari payout yang dibatalkan: {}",
                e
            ))
        })?;

        let mut released_settlement_ids = Vec::new();
        let mut released_settlement_dates = Vec::new();
        let mut released_settlements_json = Vec::new();
        for row in &released_rows {
            let sid: i64 = row.get("id");
            let business_date: chrono::NaiveDate = row.get("business_date");
            let voucher_count: i32 = row.get("voucher_count");
            let total_amount: i32 = row.get("total_amount");
            released_settlement_ids.push(sid);
            released_settlement_dates.push(business_date.to_string());
            released_settlements_json.push(serde_json::json!({
                "settlement_id": sid,
                "business_date": business_date.to_string(),
                "voucher_count": voucher_count,
                "total_amount": total_amount,
            }));
        }
        let released_settlement_count = released_rows.len() as u64;

        let mut payouts_json = Vec::new();
        for row in &stale_rows {
            let payout_id: i64 = row.get("id");
            let amount: i32 = row.get("amount");
            let receipt_no: String = row.get("receipt_no");
            payouts_json.push(serde_json::json!({
                "payout_id": payout_id,
                "tenant_id": tenant_id,
                "amount": amount,
                "receipt_no": receipt_no,
            }));
        }

        crate::db::write_audit_log_tx(
            &mut tx,
            Some(user_id),
            "PAYOUT_CANCEL_STALE",
            None,
            serde_json::json!({
                "tenant_id": tenant_id,
                "cancelled_count": stale_rows.len(),
                "released_settlement_count": released_settlement_count,
                "released_settlement_ids": released_settlement_ids,
                "released_settlement_dates": released_settlement_dates,
                "released_settlements": released_settlements_json,
                "payouts": payouts_json,
                "rule": "pending lebih dari 15 menit (now() database) dibatalkan otomatis saat klaim baru",
            }),
            Some("Kedaluwarsa otomatis saat klaim baru"),
            client_ip,
        )
        .await
        .map_err(|e| {
            ClaimError::DbError(format!(
                "Gagal mencatat audit_log cancel stale payouts: {}",
                e
            ))
        })?;
    }

    // 3. Kunci baris settlement dan cek status klaim (paid / sudah punya payout pending)
    let mut settlement_status_by_date: std::collections::HashMap<
        chrono::NaiveDate,
        (String, Option<i64>),
    > = std::collections::HashMap::new();

    if multi_day {
        let settlement_rows: Vec<(chrono::NaiveDate, String, Option<i64>)> = sqlx::query_as(
            r#"
            SELECT business_date, status::text AS status, payout_id
            FROM settlements
            WHERE tenant_id = $1 AND business_date = ANY($2)
            ORDER BY business_date ASC
            FOR UPDATE
            "#,
        )
        .bind(tenant_id)
        .bind(&dates)
        .fetch_all(&mut *tx)
        .await
        .map_err(|e| ClaimError::DbError(format!("Gagal memeriksa status settlement: {}", e)))?;
        for (business_date, status, payout_id) in settlement_rows {
            settlement_status_by_date.insert(business_date, (status, payout_id));
        }
    } else {
        let claim_date = dates[0];
        let check_sql = "SELECT status::text AS status, payout_id FROM settlements WHERE tenant_id = $1 AND business_date = $2 FOR UPDATE";
        let settlement_opt: Option<(String, Option<i64>)> = sqlx::query_as(check_sql)
            .bind(tenant_id)
            .bind(claim_date)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| ClaimError::DbError(format!("Gagal memeriksa status settlement: {}", e)))?;

        if let Some((status, payout_id)) = settlement_opt.clone() {
            if status == "paid" {
                return Err(ClaimError::AlreadyPaid);
            }
            if payout_id.is_some() {
                return Err(ClaimError::Conflict(
                    "Pencairan untuk stan dan tanggal ini sudah dibuat dan masih menunggu konfirmasi."
                        .to_string(),
                ));
            }
        }
        if let Some(value) = settlement_opt {
            settlement_status_by_date.insert(claim_date, value);
        }
    }

    let mut saw_paid = false;
    let mut saw_conflict = false;
    let mut claimable: Vec<(chrono::NaiveDate, Vec<i64>, i64, i64)> = Vec::new();
    for d in &dates {
        if let Some((status, payout_id)) = settlement_status_by_date.get(d) {
            if status == "paid" {
                saw_paid = true;
                continue;
            }
            if payout_id.is_some() {
                saw_conflict = true;
                continue;
            }
        }

        let vouchers = vouchers_by_date.get(d).cloned().unwrap_or_default();
        if vouchers.is_empty() {
            if multi_day {
                continue;
            }
            return Err(ClaimError::NoVouchers);
        }

        let count = vouchers.len() as i64;
        let amount: i64 = vouchers.iter().map(|(_, a)| *a as i64).sum();
        let voucher_ids = vouchers.into_iter().map(|(id, _)| id).collect();
        claimable.push((*d, voucher_ids, count, amount));
    }

    if claimable.is_empty() {
        if saw_paid {
            return Err(ClaimError::AlreadyPaid);
        }
        if saw_conflict {
            return Err(ClaimError::Conflict(
                "Pencairan untuk stan dan tanggal ini sudah dibuat dan masih menunggu konfirmasi."
                    .to_string(),
            ));
        }
        return Err(ClaimError::NoVouchers);
    }

    let total_count: i64 = claimable.iter().map(|(_, _, c, _)| *c).sum();
    let total_amount: i64 = claimable.iter().map(|(_, _, _, a)| *a).sum();

    // 4. Buat satu catatan payout berstatus 'pending' untuk seluruh tanggal.
    //    Nomor kwitansi (KW-YYYYMMDD-XXX) SENGAJA dibiarkan NULL saat pending dan
    //    baru diterbitkan di `handle_payout_confirm` (saat status menjadi `transferred`).
    // B2: Hapus ON CONFLICT DO UPDATE. Gunakan INSERT biasa; unique violation (23505) -> 409 Conflict.
    let ins_payout_sql = r#"
        INSERT INTO payouts (tenant_id, amount, status, created_by)
        VALUES ($1, $2, 'pending'::payout_status, $3)
        RETURNING id
    "#;

    let payout_row = match sqlx::query(ins_payout_sql)
        .bind(tenant_id)
        .bind(total_amount as i32)
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await
    {
        Ok(r) => r,
        Err(sqlx::Error::Database(db_err)) if db_err.code().as_deref() == Some("23505") => {
            let msg = if db_err.constraint() == Some("payouts_one_pending_idx") {
                "Masih ada payout pending untuk stan ini. Konfirmasi atau batalkan payout tersebut terlebih dahulu.".to_string()
            } else {
                "Pencairan untuk stan dan tanggal ini sudah tercatat.".to_string()
            };
            return Err(ClaimError::Conflict(msg));
        }
        Err(e) => {
            return Err(ClaimError::DbError(format!("Gagal mencatat payout: {}", e)));
        }
    };

    let payout_id: i64 = payout_row.get("id");

    // 5. Upsert settlement per tanggal. Status tetap 'ready' sampai payout dikonfirmasi.
    //    Update bersyarat + unique pending index mencegah dua klaim menggantung.
    let upsert_settlement_sql = r#"
        INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id, closed_at)
        VALUES ($1, $2, $3, $4, 'ready'::settlement_status, $5, now())
        ON CONFLICT (tenant_id, business_date)
        DO UPDATE SET voucher_count = EXCLUDED.voucher_count,
                      total_amount = EXCLUDED.total_amount,
                      payout_id = EXCLUDED.payout_id,
                      status = 'ready'::settlement_status,
                      closed_at = now()
        WHERE settlements.status = 'ready' AND settlements.payout_id IS NULL
        RETURNING id
    "#;
    let upd_vouchers_sql = r#"
        UPDATE vouchers
        SET settlement_id = $1
        WHERE id = ANY($2)
    "#;

    let mut settlement_ids = Vec::new();
    let mut business_dates = Vec::new();
    let mut settlements_json = Vec::new();
    for (business_date, voucher_ids, count, amount) in &claimable {
        let settlement_row: Option<(i64,)> = sqlx::query_as(upsert_settlement_sql)
            .bind(tenant_id)
            .bind(business_date)
            .bind(*count as i32)
            .bind(*amount as i32)
            .bind(payout_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| ClaimError::DbError(format!("Gagal mencatat settlement: {}", e)))?;

        let settlement_id: i64 = settlement_row.map(|(id,)| id).ok_or_else(|| {
            ClaimError::Conflict(
                "Settlement untuk stan dan tanggal ini sudah terhubung ke payout lain.".to_string(),
            )
        })?;

        // 6. Hubungkan seluruh voucher pada tanggal ini ke settlement_id-nya.
        sqlx::query(upd_vouchers_sql)
            .bind(settlement_id)
            .bind(voucher_ids)
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                ClaimError::DbError(format!("Gagal menghubungkan voucher ke settlement: {}", e))
            })?;

        settlement_ids.push(settlement_id);
        business_dates.push(business_date.to_string());
        settlements_json.push(serde_json::json!({
            "settlement_id": settlement_id,
            "business_date": business_date.to_string(),
            "voucher_count": count,
            "amount": amount,
        }));
    }

    let first_settlement_id = *settlement_ids
        .first()
        .expect("minimal satu settlement berhasil diklaim");

    // 7. Audit sebagai langkah TERAKHIR sebelum commit (satu transaksi atomik).
    crate::db::write_audit_log_tx(
        &mut tx,
        Some(user_id),
        "PAYOUT_CLAIM",
        None,
        serde_json::json!({
            "tenant_id": tenant_id,
            "business_date": business_dates[0],
            "business_dates": business_dates,
            "receipt_no": serde_json::Value::Null,
            "payout_id": payout_id,
            "settlement_id": first_settlement_id,
            "settlement_ids": settlement_ids,
            "settlements": settlements_json,
            "voucher_count": total_count,
            "total_amount": total_amount,
        }),
        Some("Pencairan dana klaim kasir stan kantin (pending)"),
        client_ip,
    )
    .await
    .map_err(|e| ClaimError::DbError(format!("Gagal mencatat audit klaim: {}", e)))?;

    // Commit transaksi
    tx.commit()
        .await
        .map_err(|e| ClaimError::DbError(format!("Gagal menyelesaikan transaksi: {}", e)))?;

    Ok(ClaimResult {
        receipt_no: None,
        payout_id,
        settlement_id: first_settlement_id,
        settlement_ids,
        count: total_count,
        amount: total_amount,
    })
}

pub async fn handle_finance_payout_claim(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: axum::http::HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Json(payload): Json<PayoutClaimRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    // Dapatkan user_id dari sesi finance atau admin aktif secara ketat
    let Some((current_user_id, _, role)) = finance_session_identity(&state, &jar) else {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Sesi Biro Keuangan atau Admin tidak sah atau kedaluwarsa. Silakan login kembali." })),
        ));
    };
    if role != "finance" {
        return Err(forbidden(
            "Akses ditolak: hanya Biro Keuangan yang dapat mencairkan dana.",
        ));
    }

    let client_ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);

    // B1: Parse tanggal ketat
    let claim_date = parse_strict_date(&payload.date).map_err(|e| e.to_status_and_json())?;

    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let now_wib = chrono::Utc::now().with_timezone(&wib);

    // C1: Panggil fungsi inti klaim pencairan (audit ditulis di dalam transaksi yang sama)
    let res = match payload.dates {
        None => {
            claim_payout_with_mode(
                &state.pool,
                payload.tenant_id,
                claim_date,
                current_user_id,
                now_wib,
                Some(&client_ip),
                state.config.demo_mode,
            )
            .await
        }
        Some(raw_dates) => {
            let mut parsed_dates = Vec::with_capacity(raw_dates.len());
            for raw in &raw_dates {
                let parsed = parse_strict_date(raw).map_err(|e| e.to_status_and_json())?;
                parsed_dates.push(parsed);
            }
            claim_payout_dates_with_mode(
                &state.pool,
                payload.tenant_id,
                &parsed_dates,
                current_user_id,
                now_wib,
                Some(&client_ip),
                state.config.demo_mode,
            )
            .await
        }
    }
    .map_err(|e| e.to_status_and_json())?;

    Ok(Json(serde_json::json!({
        "ok": true,
        "receiptNo": res.receipt_no,
        "payoutId": res.payout_id,
        "settlementId": res.settlement_id,
        "settlementIds": res.settlement_ids,
        "amount": res.amount,
        "count": res.count,
    })))
}

// ── Endpoint Payout untuk Tenant (root /api/payout) ──────────────────

/// POST /api/payout/:id/confirm — tenant pemilik mengonfirmasi penerimaan dana.
/// Hanya payout pending dan belum lewat 15 menit (waktu database) yang boleh dikonfirmasi.
pub async fn handle_payout_confirm(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: axum::http::HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(payout_id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let Some(tenant_id) = tenant_id_from_session(&state, &jar).await else {
        return Err(unauthorized(
            "Sesi tenant tidak sah atau kedaluwarsa. Silakan login ulang.",
        ));
    };

    // Bukti konfirmasi harus diatribusikan ke user kasir tenant yang sah.
    let Some(tenant_user_id) = crate::db::get_tenant_user_id(&state.pool, tenant_id)
        .await
        .map_err(internal_error)?
    else {
        return Err(unauthorized(
            "Akun kasir tenant tidak ditemukan atau tidak aktif. Silakan login ulang.",
        ));
    };

    let client_ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);

    let mut tx = state.pool.begin().await.map_err(internal_error)?;

    let payout_row: Option<(i64, String, i32, Option<String>, bool)> = sqlx::query_as(
        r#"
        SELECT id,
               status::text AS status,
               amount,
               receipt_no,
               (created_at <= now() - interval '15 minutes') AS expired
        FROM payouts
        WHERE id = $1 AND tenant_id = $2
        FOR UPDATE
        "#,
    )
    .bind(payout_id)
    .bind(tenant_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(internal_error)?;

    let Some((_id, status, amount, existing_receipt_no, expired)) = payout_row else {
        return Err(not_found("Payout tidak ditemukan untuk tenant ini."));
    };

    if status != "pending" {
        return Err(conflict(
            "Payout ini sudah diproses dan tidak dapat dikonfirmasi lagi.",
        ));
    }
    if expired {
        return Err(conflict(
            "Payout sudah melewati batas konfirmasi 15 menit dan tidak dapat dikonfirmasi.",
        ));
    }

    // Nomor kuitansi baru diterbitkan SAAT KONFIRMASI. Karena berada di transaksi
    // yang sama dengan UPDATE di bawah, kegagalan/rollback tidak menghabiskan nomor.
    // Payout pending baru selalu memiliki receipt_no NULL; bila ada data lama yang
    // sudah terlanjur punya nomor, nomor itu dipertahankan (tidak memakai nomor baru).
    let receipt_no = match existing_receipt_no {
        Some(rn) if !rn.is_empty() => rn,
        _ => {
            let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
            let receipt_date = chrono::Utc::now().with_timezone(&wib).date_naive();
            let receipt_seq: i32 = sqlx::query_scalar("SELECT next_payout_receipt_seq($1)")
                .bind(receipt_date)
                .fetch_one(&mut *tx)
                .await
                .map_err(internal_error)?;
            format!("KW-{}-{:03}", receipt_date.format("%Y%m%d"), receipt_seq)
        }
    };

    // Catatan: nama enum 'transferred' dipertahankan demi kompatibilitas data lama;
    // status ini SETARA dengan 'confirmed' pada proposal (uang sudah diterima tenant).
    // Update bersyarat berbasis waktu database; rows_affected wajib tepat 1.
    let upd = sqlx::query(
        r#"
        UPDATE payouts
        SET status = 'transferred'::payout_status,
            confirmed_at = now(),
            tenant_confirmed_by = $3,
            tenant_confirmed_at = now(),
            receipt_no = $4
        WHERE id = $1
          AND tenant_id = $2
          AND status = 'pending'
          AND created_at > now() - interval '15 minutes'
        "#,
    )
    .bind(payout_id)
    .bind(tenant_id)
    .bind(tenant_user_id)
    .bind(&receipt_no)
    .execute(&mut *tx)
    .await
    .map_err(internal_error)?;

    if upd.rows_affected() != 1 {
        return Err(conflict(
            "Payout tidak dapat dikonfirmasi (sudah diproses atau melewati batas waktu).",
        ));
    }

    let settlement_rows: Vec<(i64, chrono::NaiveDate, i32, i32)> = sqlx::query_as(
        r#"
        UPDATE settlements
        SET status = 'paid'::settlement_status,
            payout_id = $1,
            closed_at = now()
        WHERE payout_id = $1
        RETURNING id, business_date, voucher_count, total_amount
        "#,
    )
    .bind(payout_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(internal_error)?;

    if settlement_rows.is_empty() {
        return Err(conflict(
            "Settlement terkait payout ini tidak ditemukan; konfirmasi dibatalkan.",
        ));
    }

    let mut settlement_ids = Vec::new();
    let mut settlement_dates = Vec::new();
    let mut settlements_json = Vec::new();
    for (sid, business_date, voucher_count, total_amount) in &settlement_rows {
        settlement_ids.push(*sid);
        settlement_dates.push(business_date.to_string());
        settlements_json.push(serde_json::json!({
            "settlement_id": sid,
            "business_date": business_date.to_string(),
            "voucher_count": voucher_count,
            "amount": total_amount,
        }));
    }
    let settlement_id = settlement_ids[0];

    crate::db::write_audit_log_tx(
        &mut tx,
        Some(tenant_user_id),
        "PAYOUT_CONFIRM",
        None,
        serde_json::json!({
            "tenant_id": tenant_id,
            "tenant_confirmed_by": tenant_user_id,
            "payout_id": payout_id,
            "settlement_id": settlement_id,
            "settlement_ids": settlement_ids,
            "settlement_dates": settlement_dates,
            "settlements": settlements_json,
            "receipt_no": receipt_no,
            "amount": amount,
            "window_minutes": PAYOUT_CONFIRM_WINDOW_MINUTES,
        }),
        Some("Konfirmasi penerimaan dana payout oleh tenant"),
        Some(&client_ip),
    )
    .await
    .map_err(internal_error)?;

    tx.commit().await.map_err(internal_error)?;

    Ok(Json(serde_json::json!({
        "ok": true,
        "payoutId": payout_id,
        "settlementId": settlement_id,
        "settlementIds": settlement_ids,
        "status": "transferred",
        "receiptNo": receipt_no,
        "amount": amount,
    })))
}

/// POST /api/payout/:id/dispute — tenant pemilik menyanggah payout pending.
pub async fn handle_payout_dispute(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: axum::http::HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(payout_id): Path<i64>,
    Json(payload): Json<PayoutDisputeRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let Some(tenant_id) = tenant_id_from_session(&state, &jar).await else {
        return Err(unauthorized(
            "Sesi tenant tidak sah atau kedaluwarsa. Silakan login ulang.",
        ));
    };

    // Sanggahan juga diatribusikan ke user kasir tenant yang sah.
    let Some(tenant_user_id) = crate::db::get_tenant_user_id(&state.pool, tenant_id)
        .await
        .map_err(internal_error)?
    else {
        return Err(unauthorized(
            "Akun kasir tenant tidak ditemukan atau tidak aktif. Silakan login ulang.",
        ));
    };

    let client_ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);

    let reason = payload.reason.trim().to_string();
    if reason.is_empty() {
        return Err(bad_request("Alasan dispute wajib diisi."));
    }
    if reason.chars().count() > MAX_REASON_CHARS {
        return Err(bad_request("Alasan dispute maksimal 500 karakter."));
    }

    let mut tx = state.pool.begin().await.map_err(internal_error)?;

    let payout_row: Option<(i64, String, Option<String>, i32)> = sqlx::query_as(
        r#"
        SELECT id,
               status::text AS status,
               receipt_no,
               amount
        FROM payouts
        WHERE id = $1 AND tenant_id = $2
        FOR UPDATE
        "#,
    )
    .bind(payout_id)
    .bind(tenant_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(internal_error)?;

    let Some((_id, status, receipt_no, amount)) = payout_row else {
        return Err(not_found("Payout tidak ditemukan untuk tenant ini."));
    };

    if status != "pending" {
        return Err(conflict(
            "Payout ini sudah diproses dan tidak dapat disanggah.",
        ));
    }

    let upd = sqlx::query(
        r#"
        UPDATE payouts
        SET status = 'disputed'::payout_status,
            dispute_reason = $3,
            tenant_confirmed_by = $4,
            tenant_confirmed_at = now()
        WHERE id = $1
          AND tenant_id = $2
          AND status = 'pending'
        "#,
    )
    .bind(payout_id)
    .bind(tenant_id)
    .bind(&reason)
    .bind(tenant_user_id)
    .execute(&mut *tx)
    .await
    .map_err(internal_error)?;

    if upd.rows_affected() != 1 {
        return Err(conflict("Payout tidak dapat disanggah (sudah diproses)."));
    }

    // Lepaskan semua settlement agar dana bisa diklaim ulang; voucher tetap ter-link.
    let settlement_rows: Vec<(i64, chrono::NaiveDate, i32, i32)> = sqlx::query_as(
        r#"
        UPDATE settlements
        SET payout_id = NULL
        WHERE payout_id = $1
        RETURNING id, business_date, voucher_count, total_amount
        "#,
    )
    .bind(payout_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(internal_error)?;

    let mut settlement_ids = Vec::new();
    let mut settlement_dates = Vec::new();
    let mut settlements_json = Vec::new();
    for (sid, business_date, voucher_count, total_amount) in &settlement_rows {
        settlement_ids.push(*sid);
        settlement_dates.push(business_date.to_string());
        settlements_json.push(serde_json::json!({
            "settlement_id": sid,
            "business_date": business_date.to_string(),
            "voucher_count": voucher_count,
            "amount": total_amount,
        }));
    }
    let settlement_id = settlement_ids.first().copied();

    crate::db::write_audit_log_tx(
        &mut tx,
        Some(tenant_user_id),
        "PAYOUT_DISPUTE",
        None,
        serde_json::json!({
            "tenant_id": tenant_id,
            "tenant_confirmed_by": tenant_user_id,
            "payout_id": payout_id,
            "settlement_id": settlement_id,
            "settlement_ids": settlement_ids,
            "settlement_dates": settlement_dates,
            "settlements": settlements_json,
            "receipt_no": receipt_no,
            "amount": amount,
            "dispute_reason": reason,
        }),
        Some("Sanggahan payout oleh tenant"),
        Some(&client_ip),
    )
    .await
    .map_err(internal_error)?;

    tx.commit().await.map_err(internal_error)?;

    Ok(Json(serde_json::json!({
        "ok": true,
        "payoutId": payout_id,
        "settlementId": settlement_id,
        "settlementIds": settlement_ids,
        "status": "disputed",
    })))
}

/// GET /api/payout/pending — payout pending milik tenant yang login.
pub async fn handle_payout_pending(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let Some(tenant_id) = tenant_id_from_session(&state, &jar).await else {
        return Err(unauthorized(
            "Sesi tenant tidak sah atau kedaluwarsa. Silakan login ulang.",
        ));
    };

    let row: Option<(i64, Option<String>, i32, chrono::DateTime<chrono::Utc>, i64)> =
        sqlx::query_as(
        r#"
        SELECT id,
               receipt_no,
               amount,
               created_at,
               GREATEST(
                   0,
                   EXTRACT(EPOCH FROM (created_at + interval '15 minutes' - now()))
               )::bigint AS remaining_seconds
        FROM payouts
        WHERE tenant_id = $1 AND status = 'pending'
        ORDER BY created_at DESC, id DESC
        LIMIT 1
        "#,
    )
    .bind(tenant_id)
    .fetch_optional(&state.pool)
    .await
    .map_err(internal_error)?;

    let unpaid = load_all_unpaid_summary(&state.pool, Some(tenant_id))
        .await
        .map_err(internal_error)?;
    let unpaid_dates: Vec<serde_json::Value> = unpaid
        .items
        .iter()
        .map(|item| {
            serde_json::json!({
                "date": item.business_date.format("%Y-%m-%d").to_string(),
                "voucher_count": item.count,
                "total_amount": item.amount,
            })
        })
        .collect();
    let unpaid_json = serde_json::json!({
        "totalAmount": unpaid.total_amount,
        "totalCount": unpaid.total_count,
        "pendingAmount": unpaid.pending_amount,
        "pendingCount": unpaid.pending_count,
        "dates": unpaid_dates,
    });

    match row {
        Some((id, receipt_no, amount, created_at, remaining_seconds)) => {
            use sqlx::Row;
            let settlement_rows = sqlx::query(
                r#"
                SELECT business_date, voucher_count, total_amount
                FROM settlements
                WHERE payout_id = $1
                ORDER BY business_date ASC
                "#,
            )
            .bind(id)
            .fetch_all(&state.pool)
            .await
            .map_err(internal_error)?;
            let dates: Vec<serde_json::Value> = settlement_rows
                .iter()
                .map(|r| {
                    let business_date: chrono::NaiveDate = r.get("business_date");
                    serde_json::json!({
                        "date": business_date.format("%Y-%m-%d").to_string(),
                        "voucher_count": r.get::<i32, _>("voucher_count"),
                        "total_amount": r.get::<i32, _>("total_amount"),
                    })
                })
                .collect();
            Ok(Json(serde_json::json!({
                "pending": {
                    "id": id,
                    "receipt_no": receipt_no,
                    "amount": amount,
                    "created_at": created_at,
                    "remaining_seconds": remaining_seconds,
                    "dates": dates,
                },
                "unpaid": unpaid_json,
            })))
        }
        None => Ok(Json(serde_json::json!({
            "pending": null,
            "unpaid": unpaid_json,
        }))),
    }
}

// ── Export Rekap Voucher ke CSV/Excel ────────────────────────────────

#[derive(serde::Deserialize)]
pub struct ExportQuery {
    pub dari: Option<String>,
    pub sampai: Option<String>,
    pub tenant: Option<i64>,
    pub unit: Option<String>,
    pub status: Option<String>,
    pub payout: Option<String>,
    pub q: Option<String>,
}

pub async fn handle_finance_export(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: axum::http::HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Query(query): Query<ExportQuery>,
) -> impl IntoResponse {
    let user_id = finance_session_identity(&state, &jar).map(|(id, _, _)| id);
    let client_ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);

    let today = chrono::Utc::now()
        .with_timezone(&chrono::FixedOffset::east_opt(7 * 3600).unwrap())
        .format("%Y-%m-%d")
        .to_string();
    let dari = query
        .dari
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| today.clone());
    let sampai = query
        .sampai
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| today.clone());

    let unit_pat = query
        .unit
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|u| format!("%{}%", u));
    let status_filter = query
        .status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let payout_filter = query
        .payout
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let search = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{}%", s));

    // SELECT/FROM/WHERE dipakai bersama dengan daftar transaksi agar filter sama
    // persis dan ekspor memuat SELURUH hasil filter (tanpa LIMIT/OFFSET).
    let sql = format!(
        "{} {} ORDER BY COALESCE(v.used_at, v.created_at) ASC, v.id ASC",
        crate::routes::admin::TX_SELECT_SQL,
        crate::routes::admin::TX_FROM_WHERE_SQL
    );

    use sqlx::Row;
    let rows = match sqlx::query(&sql)
        .bind(&dari)
        .bind(&sampai)
        .bind(query.tenant)
        .bind(unit_pat.as_deref())
        .bind(status_filter.as_deref())
        .bind(payout_filter.as_deref())
        .bind(search.as_deref())
        .fetch_all(&state.pool)
        .await
    {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("Gagal mengekspor CSV keuangan: {}", e);
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                [(
                    header::CONTENT_TYPE,
                    "text/plain; charset=utf-8".to_string(),
                )],
                "Gagal mengambil data laporan keuangan.".to_string(),
            )
                .into_response();
        }
    };

    // Nama hari dalam bahasa Indonesia
    // (tidak lagi dipakai setelah kolom Waktu WIB menggantikan kolom Hari terpisah)
    // Zona waktu WIB (UTC+7)
    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();

    // Buat CSV dengan BOM UTF-8 agar Excel buka dengan benar
    let mut csv = String::from("\u{FEFF}");
    csv.push_str("No,Waktu (WIB),Penerima,Unit/Fakultas,Stan,Perangkat Kasir,Status,Alasan Batal,Nominal (Rp),Status Pencairan,Nomor Kuitansi,Pesanan\r\n");

    // Escape field CSV yang mengandung koma/kutip/newline
    // Juga sanitasi formula injection (Excel/LibreOffice)
    let escape_csv = |s: &str| -> String {
        let sanitized =
            if s.starts_with('=') || s.starts_with('+') || s.starts_with('-') || s.starts_with('@')
            {
                format!("'{}", s) // prefix dengan ' untuk mencegah formula injection
            } else {
                s.to_string()
            };
        if sanitized.contains(',') || sanitized.contains('"') || sanitized.contains('\n') {
            format!("\"{}\"", sanitized.replace('"', "\"\""))
        } else {
            sanitized
        }
    };

    let mut total_terpotong: i64 = 0;
    let mut jumlah_terpotong: usize = 0;
    let mut jumlah_batal: usize = 0;

    for (i, row) in rows.iter().enumerate() {
        // Decode sebagai Option<DateTime<Utc>> — voucher void bisa punya used_at NULL
        let used_at_opt: Option<chrono::DateTime<chrono::Utc>> = row.get("used_at");
        let voucher_date: chrono::NaiveDate = row.get("voucher_date");

        let (waktu, status_pencairan) = {
            let used_at_wib = used_at_opt.map(|utc| utc.with_timezone(&wib));
            let waktu = match used_at_wib {
                Some(t) => t.format("%d/%m/%Y %H:%M").to_string(),
                None => format!("{} -", voucher_date.format("%d/%m/%Y")),
            };
            let payout_raw: Option<String> = row.get("payout_status");
            let status_pencairan = match crate::routes::admin::tx_payout_state(payout_raw.as_deref()) {
                "paid" => "Lunas",
                "pending" => "Menunggu konfirmasi",
                _ => "Belum diambil",
            };
            (waktu, status_pencairan)
        };

        let staff_name: String = row.get("staff");
        let unit: String = row.get("unit");
        let kantin: String = row.get("tenant");
        let device: Option<String> = row.get("device_label");
        let items: String = row.get("items");
        let items_out = if items.trim().is_empty() {
            "-".to_string()
        } else {
            items
        };
        let amount: i32 = row.get("amount");
        let status_raw: String = row.get("status");
        let void_reason: Option<String> = row.get("void_reason");
        let receipt_no: Option<String> = row.get("receipt_no");
        let status_label = if status_raw == "void" {
            "Dibatalkan"
        } else {
            "Terpakai"
        };

        if status_raw == "void" {
            jumlah_batal += 1;
        } else {
            jumlah_terpotong += 1;
            total_terpotong += amount as i64;
        }

        csv.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{},{},{}\r\n",
            i + 1,
            escape_csv(&waktu),
            escape_csv(&staff_name),
            escape_csv(&unit),
            escape_csv(&kantin),
            escape_csv(device.as_deref().unwrap_or("-")),
            status_label,
            escape_csv(void_reason.as_deref().unwrap_or("-")),
            amount,
            status_pencairan,
            escape_csv(receipt_no.as_deref().unwrap_or("-")),
            escape_csv(&items_out),
        ));
    }

    // Baris ringkasan di akhir file
    csv.push_str("\r\n");
    csv.push_str(&format!(
        ",,,,,,,,,,TOTAL NOMINAL TERPOTONG,Rp {}\r\n",
        total_terpotong
    ));
    csv.push_str(&format!(
        ",,,,,,,,,,Jumlah Voucher Terpotong,{}\r\n",
        jumlah_terpotong
    ));
    csv.push_str(&format!(
        ",,,,,,,,,,Jumlah Voucher Dibatalkan,{}\r\n",
        jumlah_batal
    ));
    csv.push_str(&format!(
        ",,,,,,,,,,Periode Laporan,{} s/d {}\r\n",
        dari, sampai
    ));
    csv.push_str(&format!(
        ",,,,,,,,,,Dicetak pada,{}\r\n",
        chrono::Utc::now()
            .with_timezone(&wib)
            .format("%d/%m/%Y %H:%M WIB")
    ));

    let filename = format!("rekap-voucher-kantin-{}-sd-{}.csv", dari, sampai);

    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "FINANCE_CSV_EXPORT",
        None,
        serde_json::json!({
            "dari": dari,
            "sampai": sampai,
            "row_count": rows.len(),
        }),
        Some("Ekspor rekap transaksi ke file CSV oleh Biro Keuangan"),
        Some(&client_ip),
    )
    .await;

    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{}\"", filename),
            ),
        ],
        csv,
    )
        .into_response()
}

/// POST /api/finance/tenants/:id/verify-bank — Biro Keuangan menyetujui perubahan rekening bank stan.
pub async fn handle_finance_verify_bank(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: axum::http::HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(tenant_id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let Some((user_id, finance_name, _)) = finance_session_identity(&state, &jar) else {
        return Err(unauthorized(
            "Sesi Biro Keuangan atau Admin tidak sah atau kedaluwarsa. Silakan login kembali.",
        ));
    };
    let client_ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);

    let tenant = crate::db::get_tenant(&state.pool, tenant_id)
        .await
        .map_err(internal_error)?
        .ok_or_else(|| not_found("Stan kantin tidak ditemukan."))?;

    let updated = crate::db::verify_tenant_bank_change(&state.pool, tenant_id)
        .await
        .map_err(internal_error)?;

    if updated {
        let _ = crate::db::write_audit_log(
            &state.pool,
            Some(user_id),
            "TENANT_BANK_VERIFIED",
            None,
            serde_json::json!({
                "tenant_id": tenant_id,
                "tenant_name": tenant.name,
                "bank_name": tenant.bank_name,
                "bank_account": tenant.bank_account,
                "finance_name": finance_name,
            }),
            Some("Biro Keuangan memverifikasi dan menyetujui perubahan rekening bank stan"),
            Some(&client_ip),
        )
        .await;
    }

    Ok(Json(serde_json::json!({
        "ok": true,
        "tenantId": tenant_id,
        "verified": true,
    })))
}

/// POST /api/finance/tenants/:id/reject-bank — Biro Keuangan menolak perubahan rekening bank stan.
pub async fn handle_finance_reject_bank(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: axum::http::HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(tenant_id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let Some((user_id, finance_name, _)) = finance_session_identity(&state, &jar) else {
        return Err(unauthorized(
            "Sesi Biro Keuangan atau Admin tidak sah atau kedaluwarsa. Silakan login kembali.",
        ));
    };
    let client_ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);

    let tenant = crate::db::get_tenant(&state.pool, tenant_id)
        .await
        .map_err(internal_error)?
        .ok_or_else(|| not_found("Stan kantin tidak ditemukan."))?;

    let updated = crate::db::reject_tenant_bank_change(&state.pool, tenant_id)
        .await
        .map_err(internal_error)?;

    if updated {
        let _ = crate::db::write_audit_log(
            &state.pool,
            Some(user_id),
            "TENANT_BANK_REJECTED",
            None,
            serde_json::json!({
                "tenant_id": tenant_id,
                "tenant_name": tenant.name,
                "bank_name": tenant.bank_name,
                "bank_account": tenant.bank_account,
                "finance_name": finance_name,
            }),
            Some("Biro Keuangan menolak perubahan rekening bank stan"),
            Some(&client_ip),
        )
        .await;
    }

    Ok(Json(serde_json::json!({
        "ok": true,
        "rejected": true,
    })))
}

/// Identitas pengguna Biro Keuangan/Admin dari cookie sesi yang sah.
/// Mengembalikan (user_id, display_name, role).
fn finance_session_identity(
    state: &crate::AppState,
    jar: &CookieJar,
) -> Option<(i64, String, String)> {
    let now_unix = chrono::Utc::now().timestamp();
    let finance = jar
        .get("finance_sess")
        .and_then(|c| {
            crate::crypto::decode_admin_session_with_meta(&state.config.qr_key, c.value(), now_unix)
        })
        .filter(|d| d.session.role == "finance" || d.session.role == "admin");
    let admin = jar
        .get("admin_sess")
        .and_then(|c| {
            crate::crypto::decode_admin_session_with_meta(&state.config.qr_key, c.value(), now_unix)
        })
        .filter(|d| d.session.role == "admin" || d.session.role == "finance");

    finance
        .or(admin)
        .map(|d| (d.session.user_id, d.session.display_name, d.session.role))
}

/// GET /api/finance/payouts/:id/receipt.pdf - unduh kuitansi PDF payout transferred.
pub async fn handle_finance_payout_receipt_pdf(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: axum::http::HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(payout_id): Path<i64>,
) -> Result<axum::response::Response, (StatusCode, Json<serde_json::Value>)> {
    use sqlx::Row;

    let Some((user_id, finance_name, _)) = finance_session_identity(&state, &jar) else {
        return Err(unauthorized(
            "Sesi Biro Keuangan atau Admin tidak sah atau kedaluwarsa. Silakan login kembali.",
        ));
    };
    let client_ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);

    let payout = sqlx::query(
        r#"
        SELECT p.id, p.tenant_id, p.amount, p.status::text AS status,
               COALESCE(p.receipt_no, '') AS receipt_no,
               p.created_at,
               t.name AS tenant_name,
               t.owner_name,
               COALESCE(t.bank_name, '-') AS bank_name,
               COALESCE(t.bank_account, '-') AS bank_account
        FROM payouts p
        JOIN tenants t ON t.id = p.tenant_id
        WHERE p.id = $1
        "#,
    )
    .bind(payout_id)
    .fetch_optional(&state.pool)
    .await
    .map_err(internal_error)?;

    let Some(row) = payout else {
        return Err(not_found("Payout tidak ditemukan."));
    };

    let status: String = row.get("status");
    if status != "transferred" {
        return Err(conflict(&format!(
            "Kuitansi hanya tersedia untuk payout berstatus 'transferred'. Status payout ini: '{}'.",
            status
        )));
    }

    let tenant_id: i64 = row.get("tenant_id");
    let amount = row.get::<i32, _>("amount") as i64;
    let receipt_no: String = row.get("receipt_no");
    let tenant_name: String = row.get("tenant_name");
    let tenant_owner: String = row.get("owner_name");
    let bank_name: String = row.get("bank_name");
    let bank_account: String = row.get("bank_account");
    let created_at: chrono::DateTime<chrono::Utc> = row.get("created_at");

    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let payout_date = created_at.with_timezone(&wib).date_naive();

    let settlement_rows = sqlx::query(
        r#"
        SELECT business_date, voucher_count, total_amount
        FROM settlements
        WHERE payout_id = $1
        ORDER BY business_date ASC
        "#,
    )
    .bind(payout_id)
    .fetch_all(&state.pool)
    .await
    .map_err(internal_error)?;

    let settlements: Vec<crate::receipt_pdf::ReceiptSettlement> = settlement_rows
        .iter()
        .map(|r| crate::receipt_pdf::ReceiptSettlement {
            business_date: r.get("business_date"),
            voucher_count: r.get("voucher_count"),
            subtotal: r.get::<i32, _>("total_amount") as i64,
        })
        .collect();

    crate::db::write_audit_log(
        &state.pool,
        Some(user_id),
        "PAYOUT_RECEIPT_DOWNLOAD",
        None,
        serde_json::json!({
            "payout_id": payout_id,
            "tenant_id": tenant_id,
            "receipt_no": receipt_no,
            "amount": amount,
        }),
        Some("Unduh kuitansi PDF pencairan oleh petugas keuangan"),
        Some(&client_ip),
    )
    .await
    .map_err(internal_error)?;

    let data = crate::receipt_pdf::ReceiptData {
        receipt_no: receipt_no.clone(),
        payout_date,
        tenant_name,
        tenant_owner,
        bank_name,
        bank_account,
        amount,
        settlements,
        finance_name,
    };
    let bytes = crate::receipt_pdf::render_payout_receipt_pdf(&data);
    let filename = format!("kuitansi-{}.pdf", receipt_no);

    Ok(attachment_response("application/pdf", &filename, bytes))
}

fn attachment_response(
    content_type: &str,
    filename: &str,
    bytes: Vec<u8>,
) -> axum::response::Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, content_type.to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{}\"", filename),
            ),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        bytes,
    )
        .into_response()
}

#[derive(serde::Deserialize)]
pub struct CashReportQuery {
    pub date: Option<String>,
}

fn resolve_cash_report_date(
    date_param: Option<&str>,
    today_wib: chrono::NaiveDate,
) -> Result<chrono::NaiveDate, (StatusCode, Json<serde_json::Value>)> {
    match date_param {
        Some(raw) => parse_strict_date(raw).map_err(|e| e.to_status_and_json()),
        None => Ok(today_wib),
    }
}

/// GET /api/finance/cash-report.pdf?date=YYYY-MM-DD — unduh laporan kas harian PDF per petugas.
pub async fn handle_finance_cash_report_pdf(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: axum::http::HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Query(query): Query<CashReportQuery>,
) -> Result<axum::response::Response, (StatusCode, Json<serde_json::Value>)> {
    use sqlx::Row;

    let Some((user_id, finance_name, _)) = finance_session_identity(&state, &jar) else {
        return Err(unauthorized(
            "Sesi Biro Keuangan atau Admin tidak sah atau kedaluwarsa. Silakan login kembali.",
        ));
    };

    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let now_wib = chrono::Utc::now().with_timezone(&wib);
    let report_date = resolve_cash_report_date(query.date.as_deref(), now_wib.date_naive())?;
    let date_str = report_date.format("%Y-%m-%d").to_string();
    let client_ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);

    let officer_rows = sqlx::query(
        r#"
        SELECT u.display_name,
               COUNT(*)::bigint AS payout_count,
               COALESCE(SUM(p.amount::bigint + p.adjustment_amount::bigint), 0)::bigint AS total_nominal
        FROM payouts p
        JOIN users u ON u.id = p.created_by
        WHERE p.status IN ('confirmed', 'transferred')
          AND (COALESCE(p.confirmed_at, p.tenant_confirmed_at, p.created_at) AT TIME ZONE 'Asia/Jakarta')::date = $1
        GROUP BY p.created_by, u.display_name
        ORDER BY u.display_name ASC, p.created_by ASC
        "#,
    )
    .bind(report_date)
    .fetch_all(&state.pool)
    .await
    .map_err(internal_error)?;

    let rows: Vec<crate::receipt_pdf::CashReportOfficerRow> = officer_rows
        .iter()
        .map(|r| crate::receipt_pdf::CashReportOfficerRow {
            officer_name: r.get("display_name"),
            payout_count: r.get("payout_count"),
            total_nominal: r.get("total_nominal"),
        })
        .collect();

    crate::db::write_audit_log(
        &state.pool,
        Some(user_id),
        "CASH_REPORT_DOWNLOAD",
        None,
        serde_json::json!({
            "date": date_str,
            "user_id": user_id,
            "finance_name": finance_name,
        }),
        Some("Unduh laporan kas harian PDF oleh petugas keuangan"),
        Some(&client_ip),
    )
    .await
    .map_err(internal_error)?;

    let data = crate::receipt_pdf::CashReportData {
        report_date,
        printed_at_wib: now_wib.format("%d/%m/%Y %H:%M WIB").to_string(),
        printed_by: finance_name,
        rows,
    };
    let bytes = crate::receipt_pdf::render_cash_report_pdf(&data);
    let filename = format!("laporan-kas-{}.pdf", date_str);

    Ok(attachment_response("application/pdf", &filename, bytes))
}

#[derive(serde::Deserialize)]
pub struct MonthlyXlsxQuery {
    pub month: Option<String>,
}

fn resolve_monthly_report_month(
    month_param: Option<&str>,
    today_wib: chrono::NaiveDate,
) -> Result<chrono::NaiveDate, (StatusCode, Json<serde_json::Value>)> {
    match month_param {
        Some(raw) => parse_strict_month(raw).map_err(|e| e.to_status_and_json()),
        None => Ok(chrono::NaiveDate::from_ymd_opt(today_wib.year(), today_wib.month(), 1)
            .expect("tanggal awal bulan selalu valid")),
    }
}

fn next_month_start(month_start: chrono::NaiveDate) -> chrono::NaiveDate {
    if month_start.month() == 12 {
        chrono::NaiveDate::from_ymd_opt(month_start.year() + 1, 1, 1)
    } else {
        chrono::NaiveDate::from_ymd_opt(month_start.year(), month_start.month() + 1, 1)
    }
    .expect("awal bulan berikutnya selalu valid")
}

/// GET /api/finance/monthly.xlsx?month=YYYY-MM — unduh rekap bulanan akuntansi format Excel (.xlsx).
pub async fn handle_finance_monthly_xlsx(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: axum::http::HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Query(query): Query<MonthlyXlsxQuery>,
) -> Result<axum::response::Response, (StatusCode, Json<serde_json::Value>)> {
    use sqlx::Row;

    let Some((user_id, finance_name, _)) = finance_session_identity(&state, &jar) else {
        return Err(unauthorized(
            "Sesi Biro Keuangan atau Admin tidak sah atau kedaluwarsa. Silakan login kembali.",
        ));
    };

    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let now_wib = chrono::Utc::now().with_timezone(&wib);
    let month_start = resolve_monthly_report_month(query.month.as_deref(), now_wib.date_naive())?;
    let month_end = next_month_start(month_start);
    let month_str = month_start.format("%Y-%m").to_string();
    let client_ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);

    let start_ts = month_start.and_hms_opt(0, 0, 0).expect("awal hari valid");
    let end_ts = month_end.and_hms_opt(0, 0, 0).expect("awal hari valid");

    let payout_rows = sqlx::query(
        r#"
        SELECT p.id,
               COALESCE(p.confirmed_at, p.tenant_confirmed_at, p.created_at) AS confirmed_at_utc,
               COALESCE(p.receipt_no, '-') AS receipt_no,
               t.id AS tenant_id,
               t.name AS tenant_name,
               t.owner_name AS tenant_owner,
               COALESCE(sv.voucher_count, 0)::bigint AS voucher_count,
               p.amount::bigint AS amount,
               p.adjustment_amount::bigint AS adjustment_amount,
               (p.amount::bigint + p.adjustment_amount::bigint) AS total_paid,
               u.display_name AS officer_name
        FROM payouts p
        JOIN tenants t ON t.id = p.tenant_id
        JOIN users u ON u.id = p.created_by
        LEFT JOIN (
            SELECT payout_id, COALESCE(SUM(voucher_count), 0)::bigint AS voucher_count
            FROM settlements
            WHERE payout_id IS NOT NULL
            GROUP BY payout_id
        ) sv ON sv.payout_id = p.id
        WHERE p.status IN ('confirmed', 'transferred')
          AND (COALESCE(p.confirmed_at, p.tenant_confirmed_at, p.created_at) AT TIME ZONE 'Asia/Jakarta') >= $1
          AND (COALESCE(p.confirmed_at, p.tenant_confirmed_at, p.created_at) AT TIME ZONE 'Asia/Jakarta') < $2
        ORDER BY COALESCE(p.confirmed_at, p.tenant_confirmed_at, p.created_at) ASC, p.id ASC
        "#,
    )
    .bind(start_ts)
    .bind(end_ts)
    .fetch_all(&state.pool)
    .await
    .map_err(internal_error)?;

    let rows: Vec<crate::monthly_xlsx::MonthlyPayoutRow> = payout_rows
        .iter()
        .map(|r| {
            let confirmed_utc: chrono::DateTime<chrono::Utc> = r.get("confirmed_at_utc");
            crate::monthly_xlsx::MonthlyPayoutRow {
                confirmed_at_wib: confirmed_utc.with_timezone(&wib).naive_local(),
                receipt_no: r.get("receipt_no"),
                tenant_id: r.get("tenant_id"),
                tenant_name: r.get("tenant_name"),
                tenant_owner: r.get("tenant_owner"),
                voucher_count: r.get("voucher_count"),
                amount: r.get("amount"),
                adjustment_amount: r.get("adjustment_amount"),
                total_paid: r.get("total_paid"),
                officer_name: r.get("officer_name"),
            }
        })
        .collect();

    let row_count = rows.len();

    crate::db::write_audit_log(
        &state.pool,
        Some(user_id),
        "MONTHLY_REPORT_DOWNLOAD",
        None,
        serde_json::json!({
            "month": month_str,
            "user_id": user_id,
            "finance_name": finance_name,
            "row_count": row_count,
        }),
        Some("Unduh rekap bulanan Excel (.xlsx) oleh petugas keuangan"),
        Some(&client_ip),
    )
    .await
    .map_err(internal_error)?;

    let bytes =
        crate::monthly_xlsx::render_monthly_xlsx(&crate::monthly_xlsx::MonthlyReportData { rows })
            .map_err(internal_error)?;
    let filename = format!("rekap-bulanan-{}.xlsx", month_str);

    Ok(attachment_response(
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        &filename,
        bytes,
    ))
}

/// POST /api/finance/payouts/:id/cancel — membatalkan payout pending secara manual dengan alasan.
pub async fn handle_finance_payout_cancel(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: axum::http::HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(payout_id): Path<i64>,
    Json(payload): Json<PayoutCancelRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    use sqlx::Row;

    let Some((user_id, _, role)) = finance_session_identity(&state, &jar) else {
        return Err(unauthorized(
            "Sesi Biro Keuangan atau Admin tidak sah atau kedaluwarsa. Silakan login kembali.",
        ));
    };
    if role != "finance" {
        return Err(forbidden(
            "Akses ditolak: hanya Biro Keuangan yang dapat membatalkan payout.",
        ));
    }

    let reason = validate_cancel_reason(&payload.reason)?;
    let client_ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);

    let mut tx = state.pool.begin().await.map_err(internal_error)?;

    let payout_row = sqlx::query(
        r#"
        SELECT id, tenant_id, amount,
               status::text AS status,
               COALESCE(receipt_no, '') AS receipt_no
        FROM payouts
        WHERE id = $1
        FOR UPDATE
        "#,
    )
    .bind(payout_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(internal_error)?;

    let Some(row) = payout_row else {
        return Err(not_found("Payout tidak ditemukan."));
    };

    let status: String = row.get("status");
    if status != "pending" {
        return Err(conflict(&format!(
            "Hanya payout berstatus 'pending' yang dapat dibatalkan. Status payout ini: '{}'.",
            status
        )));
    }

    let tenant_id: i64 = row.get("tenant_id");
    let amount: i32 = row.get("amount");
    let receipt_no: String = row.get("receipt_no");

    let upd = sqlx::query(
        r#"
        UPDATE payouts
        SET status = 'cancelled'::payout_status,
            cancelled_reason = $2
        WHERE id = $1
          AND status = 'pending'
        "#,
    )
    .bind(payout_id)
    .bind(&reason)
    .execute(&mut *tx)
    .await
    .map_err(internal_error)?;

    if upd.rows_affected() != 1 {
        return Err(conflict(
            "Payout tidak dapat dibatalkan karena statusnya sudah berubah.",
        ));
    }

    let released_settlement_rows: Vec<(i64, chrono::NaiveDate, i32, i32)> = sqlx::query_as(
        r#"
        UPDATE settlements
        SET payout_id = NULL
        WHERE payout_id = $1
        RETURNING id, business_date, voucher_count, total_amount
        "#,
    )
    .bind(payout_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(internal_error)?;

    let released_settlement_ids: Vec<i64> =
        released_settlement_rows.iter().map(|(id, ..)| *id).collect();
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

    crate::db::write_audit_log_tx(
        &mut tx,
        Some(user_id),
        "PAYOUT_CANCEL_MANUAL",
        None,
        serde_json::json!({
            "payout_id": payout_id,
            "tenant_id": tenant_id,
            "receipt_no": receipt_no,
            "amount": amount,
            "cancelled_reason": reason,
            "released_settlement_ids": released_settlement_ids,
            "released_settlement_dates": released_settlement_dates,
            "released_settlements": released_settlements,
        }),
        Some(&reason),
        Some(&client_ip),
    )
    .await
    .map_err(internal_error)?;

    tx.commit().await.map_err(internal_error)?;

    Ok(Json(serde_json::json!({
        "ok": true,
        "payoutId": payout_id,
        "status": "cancelled",
        "cancelledReason": reason,
        "releasedSettlements": released_settlement_ids.len(),
    })))
}

/// POST /api/finance/payouts/:id/approve-manual
/// Menyetujui payout pending setelah konfirmasi transfer + bukti oleh Biro Keuangan.
pub async fn handle_finance_payout_approve_manual(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: axum::http::HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(payout_id): Path<i64>,
    payload: Option<Json<PayoutConfirmRequest>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    use sqlx::Row;

    let Some((user_id, finance_name, role)) = finance_session_identity(&state, &jar) else {
        return Err(unauthorized(
            "Sesi Biro Keuangan atau Admin tidak sah atau kedaluwarsa. Silakan login kembali.",
        ));
    };
    if role != "finance" {
        return Err(forbidden(
            "Akses ditolak: hanya Biro Keuangan yang dapat menyetujui payout manual.",
        ));
    }

    let payload = payload.map(|j| j.0).unwrap_or_default();
    let reference_no = payload.reference_no.trim().to_string();
    if reference_no.is_empty() {
        return Err(bad_request("Nomor referensi transfer wajib diisi."));
    }
    if reference_no.chars().count() > 120 {
        return Err(bad_request("Nomor referensi transfer maksimal 120 karakter."));
    }

    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let today_wib = chrono::Utc::now().with_timezone(&wib).date_naive();
    let transfer_date = match payload
        .transfer_date
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => parse_strict_date(raw).map_err(|e| {
            bad_request(&format!(
                "Tanggal transfer tidak valid ({}). Gunakan format YYYY-MM-DD.",
                e
            ))
        })?,
        None => today_wib,
    };

    let proof_data = payload
        .proof_data
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if let Some(ref p) = proof_data {
        if p.len() > 4_000_000 {
            return Err(bad_request("Bukti transfer terlalu besar. Gunakan gambar maksimal 2 MB."));
        }
    }
    let proof_mime = if proof_data.is_some() {
        let explicit = payload
            .proof_mime
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(|m| m.to_string());
        let inferred = proof_data.as_deref().and_then(|d| {
            d.strip_prefix("data:image/png")
                .map(|_| "image/png".to_string())
                .or_else(|| {
                    d.strip_prefix("data:image/jpeg")
                        .map(|_| "image/jpeg".to_string())
                })
                .or_else(|| {
                    d.strip_prefix("data:image/webp")
                        .map(|_| "image/webp".to_string())
                })
        });
        let mime = explicit.or(inferred).unwrap_or_else(|| "image/jpeg".to_string());
        if !matches!(mime.as_str(), "image/png" | "image/jpeg" | "image/webp") {
            return Err(bad_request(
                "Format bukti transfer harus PNG, JPG/JPEG, atau WebP.",
            ));
        }
        Some(mime)
    } else {
        None
    };

    let client_ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);

    let mut tx = state.pool.begin().await.map_err(internal_error)?;

    let payout_row = sqlx::query(
        r#"
        SELECT p.id, p.tenant_id, p.amount,
               p.status::text AS status,
               COALESCE(p.receipt_no, '') AS receipt_no,
               (p.created_at <= now() - interval '15 minutes') AS expired,
               t.name AS tenant_name,
               COALESCE(t.bank_name, '-') AS bank_name,
               COALESCE(t.bank_account, '-') AS bank_account
        FROM payouts p
        JOIN tenants t ON t.id = p.tenant_id
        WHERE p.id = $1
        FOR UPDATE OF p
        "#,
    )
    .bind(payout_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(internal_error)?;

    let Some(row) = payout_row else {
        return Err(not_found("Payout tidak ditemukan."));
    };

    let status: String = row.get("status");
    if status != "pending" {
        return Err(conflict(&format!(
            "Hanya payout berstatus 'pending' yang dapat disetujui manual. Status payout ini: '{}'.",
            status
        )));
    }

    let tenant_id: i64 = row.get("tenant_id");
    let tenant_name: String = row.get("tenant_name");
    let bank_name: String = row.get("bank_name");
    let bank_account: String = row.get("bank_account");
    let amount: i32 = row.get("amount");
    let existing_receipt_no: String = row.get("receipt_no");

    let receipt_no = if !existing_receipt_no.is_empty() {
        existing_receipt_no
    } else {
        let receipt_date = today_wib;
        let receipt_seq: i32 = sqlx::query_scalar("SELECT next_payout_receipt_seq($1)")
            .bind(receipt_date)
            .fetch_one(&mut *tx)
            .await
            .map_err(internal_error)?;
        format!("KW-{}-{:03}", receipt_date.format("%Y%m%d"), receipt_seq)
    };

    let upd = sqlx::query(
        r#"
        UPDATE payouts
        SET status = 'transferred'::payout_status,
            confirmed_at = now(),
            receipt_no = $2,
            approved_by_finance_manual = true,
            reference_no = $3,
            transfer_date = $4,
            proof_data = $5,
            proof_mime = $6
        WHERE id = $1
          AND status = 'pending'
        "#,
    )
    .bind(payout_id)
    .bind(&receipt_no)
    .bind(&reference_no)
    .bind(transfer_date)
    .bind(&proof_data)
    .bind(&proof_mime)
    .execute(&mut *tx)
    .await
    .map_err(internal_error)?;

    if upd.rows_affected() != 1 {
        return Err(conflict(
            "Payout tidak dapat disetujui manual karena statusnya sudah berubah.",
        ));
    }

    let settlement_rows: Vec<(i64, chrono::NaiveDate, i32, i32)> = sqlx::query_as(
        r#"
        UPDATE settlements
        SET status = 'paid'::settlement_status,
            closed_at = now()
        WHERE payout_id = $1
          AND status = 'ready'::settlement_status
        RETURNING id, business_date, voucher_count, total_amount
        "#,
    )
    .bind(payout_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(internal_error)?;

    if settlement_rows.is_empty() {
        return Err(conflict(
            "Settlement terkait payout ini tidak ditemukan atau sudah dibayar; persetujuan manual dibatalkan.",
        ));
    }

    let settlement_ids: Vec<i64> = settlement_rows.iter().map(|(id, ..)| *id).collect();
    let settlement_dates: Vec<String> = settlement_rows
        .iter()
        .map(|(_, d, ..)| d.to_string())
        .collect();
    let settlements_json: Vec<serde_json::Value> = settlement_rows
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

    let transfer_date_str = transfer_date.format("%Y-%m-%d").to_string();
    let audit_message = format!(
        "Admin Finance {} konfirmasi pencairan {} Rp {} ke {} {} · Ref: {} · Tanggal: {}",
        finance_name,
        receipt_no,
        amount,
        bank_name,
        bank_account,
        reference_no,
        transfer_date_str
    );

    crate::db::write_audit_log_tx(
        &mut tx,
        Some(user_id),
        "TENANT_PAYOUT_CONFIRMED",
        None,
        serde_json::json!({
            "payout_id": payout_id,
            "tenant_id": tenant_id,
            "tenant_name": tenant_name.clone(),
            "receipt_no": receipt_no.clone(),
            "amount": amount,
            "finance_name": finance_name.clone(),
            "bank_name": bank_name,
            "bank_account": bank_account,
            "reference_no": reference_no.clone(),
            "transfer_date": transfer_date_str.clone(),
            "proof_mime": proof_mime,
            "has_proof": proof_data.is_some(),
            "manual_approved": true,
            "settlement_ids": settlement_ids,
            "settlement_dates": settlement_dates,
            "settlements": settlements_json,
            "message": audit_message,
            "window_minutes": PAYOUT_CONFIRM_WINDOW_MINUTES,
        }),
        Some(&audit_message),
        Some(&client_ip),
    )
    .await
    .map_err(internal_error)?;

    tx.commit().await.map_err(internal_error)?;

    Ok(Json(serde_json::json!({
        "ok": true,
        "payoutId": payout_id,
        "receiptNo": receipt_no,
        "manualApproved": true,
        "referenceNo": reference_no,
        "transferDate": transfer_date_str,
    })))
}

pub async fn handle_finance_payout_reset_timer(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: axum::http::HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(payout_id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    use sqlx::Row;

    let Some((user_id, _, role)) = finance_session_identity(&state, &jar) else {
        return Err(unauthorized(
            "Sesi Biro Keuangan atau Admin tidak sah atau kedaluwarsa. Silakan login kembali.",
        ));
    };
    if role != "finance" {
        return Err(forbidden(
            "Akses ditolak: hanya Biro Keuangan yang dapat mengatur ulang waktu payout.",
        ));
    }

    let client_ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);

    let mut tx = state.pool.begin().await.map_err(internal_error)?;
    let row = sqlx::query(
        r#"
        SELECT id, tenant_id, amount, status::text AS status, COALESCE(receipt_no, '') AS receipt_no
        FROM payouts
        WHERE id = $1
        FOR UPDATE
        "#,
    )
    .bind(payout_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(internal_error)?;

    let Some(row) = row else {
        return Err(not_found("Payout tidak ditemukan."));
    };
    let status: String = row.get("status");
    if status != "pending" {
        return Err(conflict(&format!(
            "Hanya payout berstatus 'pending' yang dapat diatur ulang waktunya. Status: '{}'.",
            status
        )));
    }
    let tenant_id: i64 = row.get("tenant_id");
    let amount: i32 = row.get("amount");
    let receipt_no: String = row.get("receipt_no");

    let updated = sqlx::query(
        r#"
        UPDATE payouts
        SET created_at = now()
        WHERE id = $1 AND status = 'pending'
        "#,
    )
    .bind(payout_id)
    .execute(&mut *tx)
    .await
    .map_err(internal_error)?;
    if updated.rows_affected() != 1 {
        return Err(conflict("Payout tidak dapat diatur ulang karena statusnya sudah berubah."));
    }

    crate::db::write_audit_log_tx(
        &mut tx,
        Some(user_id),
        "PAYOUT_TIMER_RESET",
        None,
        serde_json::json!({
            "payout_id": payout_id,
            "tenant_id": tenant_id,
            "receipt_no": receipt_no,
            "amount": amount,
        }),
        Some("Waktu konfirmasi payout pending diatur ulang 15 menit"),
        Some(&client_ip),
    )
    .await
    .map_err(internal_error)?;

    tx.commit().await.map_err(internal_error)?;

    Ok(Json(serde_json::json!({
        "ok": true,
        "payoutId": payout_id,
        "remainingSeconds": 900,
    })))
}

// ── Rincian Transaksi per Stan & Buku Besar Keuangan ──────────────

#[derive(serde::Deserialize)]
pub struct FinancePeriodQuery {
    pub mode: Option<String>,
    pub dari: Option<String>,
    pub sampai: Option<String>,
    pub tanggal: Option<String>,
    pub tenant: Option<i64>,
    pub limit: Option<i64>,
}

fn resolve_finance_period(
    query: &FinancePeriodQuery,
    today_wib: chrono::NaiveDate,
) -> Result<(String, chrono::NaiveDate, chrono::NaiveDate), (StatusCode, Json<serde_json::Value>)> {
    let mode = query
        .mode
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "day".to_string());

    let anchor = match query
        .tanggal
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => parse_strict_date(raw).map_err(|e| e.to_status_and_json())?,
        None => today_wib,
    };

    match mode.as_str() {
        "day" => Ok(("day".to_string(), anchor, anchor)),
        "week" => {
            let days_from_mon = anchor.weekday().num_days_from_monday() as i64;
            let start = anchor - chrono::Duration::days(days_from_mon);
            let end = start + chrono::Duration::days(6);
            Ok(("week".to_string(), start, end))
        }
        "month" => {
            let start = chrono::NaiveDate::from_ymd_opt(anchor.year(), anchor.month(), 1)
                .expect("awal bulan valid");
            let next = next_month_start(start);
            let end = next.pred_opt().expect("akhir bulan valid");
            Ok(("month".to_string(), start, end))
        }
        "range" => {
            let start = match query
                .dari
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(raw) => parse_strict_date(raw).map_err(|e| e.to_status_and_json())?,
                None => anchor,
            };
            let end = match query
                .sampai
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(raw) => parse_strict_date(raw).map_err(|e| e.to_status_and_json())?,
                None => start,
            };
            if start > end {
                return Err(bad_request(
                    "Tanggal 'dari' tidak boleh lebih besar dari tanggal 'sampai'.",
                ));
            }
            Ok(("range".to_string(), start, end))
        }
        _ => Err(bad_request(
            "Parameter 'mode' tidak valid. Pilihan: day, week, month, atau range.",
        )),
    }
}

/// GET /api/finance/tenant-breakdown?mode=day|week|month|range&tanggal=...&dari=...&sampai=...
pub async fn handle_finance_tenant_breakdown(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    Query(query): Query<FinancePeriodQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    use sqlx::Row;

    if finance_session_identity(&state, &jar).is_none() {
        return Err(unauthorized(
            "Sesi Biro Keuangan atau Admin tidak sah atau kedaluwarsa.",
        ));
    }

    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let today_wib = chrono::Utc::now().with_timezone(&wib).date_naive();
    let (mode, start_date, end_date) = resolve_finance_period(&query, today_wib)?;

    let sql = r#"
        WITH v_agg AS (
            SELECT v.used_by_tenant_id AS tenant_id,
                   COUNT(*) FILTER (WHERE v.status = 'used')::bigint AS voucher_count,
                   COALESCE(SUM(v.amount) FILTER (WHERE v.status = 'used'), 0)::bigint AS gross_amount,
                   COALESCE(SUM(v.amount) FILTER (
                       WHERE v.status = 'used' AND p.status IN ('confirmed', 'transferred')
                   ), 0)::bigint AS paid_amount,
                   COALESCE(SUM(v.amount) FILTER (
                       WHERE v.status = 'used' AND p.status = 'pending'
                   ), 0)::bigint AS pending_amount,
                   COALESCE(SUM(v.amount) FILTER (
                       WHERE v.status = 'used'
                         AND (s.id IS NULL OR (s.status = 'ready' AND s.payout_id IS NULL))
                   ), 0)::bigint AS ready_amount
            FROM vouchers v
            LEFT JOIN settlements s
                ON s.id = v.settlement_id
                OR (v.settlement_id IS NULL AND s.tenant_id = v.used_by_tenant_id AND s.business_date = v.voucher_date)
            LEFT JOIN payouts p ON p.id = s.payout_id
            WHERE v.used_by_tenant_id IS NOT NULL
              AND v.voucher_date BETWEEN $1 AND $2
              AND v.status = 'used'
            GROUP BY v.used_by_tenant_id
        ),
        adj_agg AS (
            SELECT p.tenant_id,
                   COALESCE(SUM(p.adjustment_amount), 0)::bigint AS adjustment_amount
            FROM payouts p
            WHERE p.status IN ('confirmed', 'transferred')
              AND EXISTS (
                  SELECT 1 FROM settlements s
                  WHERE s.payout_id = p.id
                    AND s.business_date BETWEEN $1 AND $2
              )
            GROUP BY p.tenant_id
        )
        SELECT t.id,
               t.name,
               COALESCE(t.stall_location, '') AS stall,
               t.is_active,
               t.is_open,
               t.bank_change_pending,
               COALESCE(va.voucher_count, 0)::bigint AS voucher_count,
               COALESCE(va.gross_amount, 0)::bigint AS gross_amount,
               COALESCE(aa.adjustment_amount, 0)::bigint AS adjustment_amount,
               COALESCE(va.paid_amount, 0)::bigint AS paid_amount,
               COALESCE(va.pending_amount, 0)::bigint AS pending_amount,
               COALESCE(va.ready_amount, 0)::bigint AS ready_amount
        FROM tenants t
        LEFT JOIN v_agg va ON va.tenant_id = t.id
        LEFT JOIN adj_agg aa ON aa.tenant_id = t.id
        WHERE ($3::bigint IS NULL OR t.id = $3)
        ORDER BY COALESCE(va.gross_amount, 0) DESC, t.name ASC
    "#;

    let rows = sqlx::query(sql)
        .bind(start_date)
        .bind(end_date)
        .bind(query.tenant)
        .fetch_all(&state.pool)
        .await
        .map_err(internal_error)?;

    let mut tot_vouchers = 0i64;
    let mut tot_gross = 0i64;
    let mut tot_adj = 0i64;
    let mut tot_ready = 0i64;
    let mut tot_paid = 0i64;
    let mut tot_pending = 0i64;

    let tenants: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
            let voucher_count: i64 = r.get("voucher_count");
            let gross_amount: i64 = r.get("gross_amount");
            let adjustment_amount: i64 = r.get("adjustment_amount");
            let paid_amount: i64 = r.get("paid_amount");
            let pending_amount: i64 = r.get("pending_amount");
            let ready_amount: i64 = r.get("ready_amount");
            let unclaimed_amount = (gross_amount - paid_amount - pending_amount).max(0);
            let net_amount = gross_amount + adjustment_amount;

            tot_vouchers += voucher_count;
            tot_gross += gross_amount;
            tot_adj += adjustment_amount;
            tot_ready += ready_amount;
            tot_paid += paid_amount;
            tot_pending += pending_amount;

            serde_json::json!({
                "id": r.get::<i64, _>("id"),
                "name": r.get::<String, _>("name"),
                "stall": r.get::<String, _>("stall"),
                "active": r.get::<bool, _>("is_active"),
                "isOpen": r.get::<bool, _>("is_open"),
                "bankChangePending": r.get::<bool, _>("bank_change_pending"),
                "voucherCount": voucher_count,
                "grossAmount": gross_amount,
                "adjustmentAmount": adjustment_amount,
                "netAmount": net_amount,
                "readyAmount": ready_amount,
                "paidAmount": paid_amount,
                "pendingAmount": pending_amount,
                "unclaimedAmount": unclaimed_amount,
            })
        })
        .collect();

    Ok(Json(serde_json::json!({
        "mode": mode,
        "dari": start_date.format("%Y-%m-%d").to_string(),
        "sampai": end_date.format("%Y-%m-%d").to_string(),
        "totals": {
            "voucherCount": tot_vouchers,
            "grossAmount": tot_gross,
            "adjustmentAmount": tot_adj,
            "netAmount": tot_gross + tot_adj,
            "readyAmount": tot_ready,
            "paidAmount": tot_paid,
            "pendingAmount": tot_pending,
            "unclaimedAmount": (tot_gross - tot_paid - tot_pending).max(0),
        },
        "tenants": tenants,
    })))
}

fn ledger_action_label(action: &str) -> &'static str {
    match action {
        "PAYOUT_CLAIM" => "Pengajuan pencairan",
        "PAYOUT_CONFIRM" => "Konfirmasi diterima",
        "TENANT_PAYOUT_MANUAL_APPROVED" => "Persetujuan manual",
        "TENANT_PAYOUT_CONFIRMED" => "Konfirmasi pencairan",
        "PAYOUT_DISPUTE" => "Sanggahan pencairan",
        "PAYOUT_CANCEL_MANUAL" => "Batal manual",
        "PAYOUT_CANCEL_STALE" => "Batal otomatis (15 mnt)",
        "PAYOUT_ADJUST" => "Koreksi / potongan",
        "TENANT_BANK_VERIFIED" => "Verifikasi rekening",
        "TENANT_BANK_UPDATE" => "Ubah rekening",
        "FINANCE_CSV_EXPORT" => "Ekspor CSV",
        "CASH_REPORT_DOWNLOAD" => "Unduh laporan kas PDF",
        "MONTHLY_REPORT_DOWNLOAD" => "Unduh rekap XLSX",
        _ => "Aktivitas keuangan",
    }
}

/// GET /api/finance/ledger?mode=day|week|month|range&tanggal=...&dari=...&sampai=...&tenant=...
pub async fn handle_finance_ledger(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    Query(query): Query<FinancePeriodQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    use sqlx::Row;

    if finance_session_identity(&state, &jar).is_none() {
        return Err(unauthorized(
            "Sesi Biro Keuangan atau Admin tidak sah atau kedaluwarsa.",
        ));
    }

    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let today_wib = chrono::Utc::now().with_timezone(&wib).date_naive();
    let (mode, start_date, end_date) = resolve_finance_period(&query, today_wib)?;
    let limit = query.limit.unwrap_or(200).clamp(1, 500);

    let sql = r#"
        SELECT a.id,
               a.created_at,
               a.action,
               a.detail,
               a.reason,
               u.display_name AS officer_name,
               t.name AS tenant_name
        FROM audit_log a
        LEFT JOIN users u ON u.id = a.user_id
        LEFT JOIN tenants t
            ON a.detail ? 'tenant_id'
           AND (a.detail->>'tenant_id') ~ '^[0-9]+$'
           AND t.id = (a.detail->>'tenant_id')::bigint
        WHERE a.action IN (
            'PAYOUT_CLAIM', 'PAYOUT_CONFIRM', 'PAYOUT_DISPUTE',
            'TENANT_PAYOUT_MANUAL_APPROVED', 'TENANT_PAYOUT_CONFIRMED',
            'PAYOUT_CANCEL_MANUAL', 'PAYOUT_CANCEL_STALE', 'PAYOUT_ADJUST',
            'TENANT_BANK_VERIFIED', 'TENANT_BANK_UPDATE',
            'FINANCE_CSV_EXPORT', 'CASH_REPORT_DOWNLOAD', 'MONTHLY_REPORT_DOWNLOAD'
        )
          AND (a.created_at AT TIME ZONE 'Asia/Jakarta')::date BETWEEN $1 AND $2
          AND (
              $3::bigint IS NULL
              OR (a.detail ? 'tenant_id' AND (a.detail->>'tenant_id') ~ '^[0-9]+$' AND (a.detail->>'tenant_id')::bigint = $3)
          )
        ORDER BY a.created_at DESC, a.id DESC
        LIMIT $4
    "#;

    let rows = sqlx::query(sql)
        .bind(start_date)
        .bind(end_date)
        .bind(query.tenant)
        .bind(limit)
        .fetch_all(&state.pool)
        .await
        .map_err(internal_error)?;

    let entries: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
            let created_at: chrono::DateTime<chrono::Utc> = r.get("created_at");
            let action: String = r.get("action");
            let detail: serde_json::Value = r.get("detail");
            let reason: Option<String> = r.get("reason");
            let officer: Option<String> = r.get("officer_name");
            let tenant_name: Option<String> = r.get("tenant_name");
            let receipt_no = detail
                .get("receipt_no")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty());
            let amount = detail
                .get("total_amount")
                .or_else(|| detail.get("amount"))
                .or_else(|| detail.get("adjustment_amount_delta"))
                .and_then(|v| v.as_i64());

            serde_json::json!({
                "id": r.get::<i64, _>("id"),
                "timestamp": created_at.with_timezone(&wib).to_rfc3339(),
                "action": action,
                "label": ledger_action_label(&action),
                "receiptNo": receipt_no,
                "tenantName": tenant_name,
                "amount": amount,
                "officer": officer.unwrap_or_else(|| "Sistem".to_string()),
                "note": reason.unwrap_or_default(),
            })
        })
        .collect();

    Ok(Json(serde_json::json!({
        "mode": mode,
        "dari": start_date.format("%Y-%m-%d").to_string(),
        "sampai": end_date.format("%Y-%m-%d").to_string(),
        "total": entries.len(),
        "entries": entries,
    })))
}

// ── Dashboard Stats Real Biro Keuangan (Bagian 1) ─────────────────

fn fin_pct_change(current: i64, previous: i64) -> Option<f64> {
    if previous <= 0 {
        return None;
    }
    let pct = ((current - previous) as f64 / previous as f64) * 100.0;
    Some((pct * 10.0).round() / 10.0)
}

fn fin_weekday_short(wd: chrono::Weekday) -> &'static str {
    use chrono::Weekday::*;
    match wd {
        Mon => "Sen",
        Tue => "Sel",
        Wed => "Rab",
        Thu => "Kam",
        Fri => "Jum",
        Sat => "Sab",
        Sun => "Min",
    }
}

/// GET /api/finance/dashboard/stats?tanggal=YYYY-MM-DD
/// Menyediakan grafik 7 hari kerja terakhir, riwayat pencairan terbaru, dan delta persen REAL dari database.
pub async fn handle_finance_dashboard_stats(
    State(state): State<Arc<AppState>>,
    Query(query): Query<DateQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    use sqlx::Row;

    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let today_wib = chrono::Utc::now().with_timezone(&wib).date_naive();
    let target_date = match query
        .tanggal
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => parse_strict_date(raw).map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Format tanggal harus YYYY-MM-DD." })),
            )
        })?,
        None => today_wib,
    };

    let earliest_scan = target_date - chrono::Duration::days(45);
    let holidays: Vec<chrono::NaiveDate> =
        sqlx::query_scalar("SELECT date FROM holidays WHERE date >= $1 AND date <= $2")
            .bind(earliest_scan)
            .bind(target_date)
            .fetch_all(&state.pool)
            .await
            .unwrap_or_default();

    // Kumpulkan 7 hari kerja terakhir sampai target_date
    let mut workdays_7 = Vec::with_capacity(7);
    let mut cursor = target_date;
    let mut guard = 0;
    while workdays_7.len() < 7 && guard < 40 {
        guard += 1;
        let is_weekend = matches!(
            cursor.weekday(),
            chrono::Weekday::Sat | chrono::Weekday::Sun
        );
        if !is_weekend && !holidays.contains(&cursor) {
            workdays_7.push(cursor);
        }
        cursor -= chrono::Duration::days(1);
    }
    workdays_7.reverse();

    let min_day = workdays_7.first().copied().unwrap_or(target_date);

    // Ambil total paid per tanggal bisnis (payout confirmed/transferred)
    let paid_rows = sqlx::query(
        r#"
        SELECT s.business_date, COALESCE(SUM(s.total_amount), 0)::bigint AS paid_amount
        FROM settlements s
        JOIN payouts p ON p.id = s.payout_id
        WHERE p.status IN ('confirmed', 'transferred')
          AND s.business_date >= $1
          AND s.business_date <= $2
        GROUP BY s.business_date
        "#,
    )
    .bind(min_day)
    .bind(target_date)
    .fetch_all(&state.pool)
    .await
    .map_err(internal_error)?;
    let mut paid_map: std::collections::HashMap<chrono::NaiveDate, i64> =
        std::collections::HashMap::new();
    for r in &paid_rows {
        paid_map.insert(r.get("business_date"), r.get("paid_amount"));
    }

    // Ambil total belum diambil per tanggal bisnis (settlement ready tanpa payout, atau voucher used belum disettle)
    let unclaimed_rows = sqlx::query(
        r#"
        SELECT d, COALESCE(SUM(amt), 0)::bigint AS unclaimed_amount
        FROM (
            SELECT s.business_date AS d, s.total_amount::bigint AS amt
            FROM settlements s
            WHERE s.status = 'ready'
              AND s.payout_id IS NULL
              AND s.business_date >= $1
              AND s.business_date <= $2
            UNION ALL
            SELECT v.voucher_date AS d, v.amount::bigint AS amt
            FROM vouchers v
            WHERE v.status = 'used'
              AND v.settlement_id IS NULL
              AND v.voucher_date >= $1
              AND v.voucher_date <= $2
        ) x
        GROUP BY d
        "#,
    )
    .bind(min_day)
    .bind(target_date)
    .fetch_all(&state.pool)
    .await
    .map_err(internal_error)?;
    let mut unclaimed_map: std::collections::HashMap<chrono::NaiveDate, i64> =
        std::collections::HashMap::new();
    for r in &unclaimed_rows {
        unclaimed_map.insert(r.get("d"), r.get("unclaimed_amount"));
    }

    let payouts_7d: Vec<serde_json::Value> = workdays_7
        .iter()
        .map(|d| {
            let label = format!("{} {}", fin_weekday_short(d.weekday()), d.day());
            serde_json::json!({
                "date": d.format("%Y-%m-%d").to_string(),
                "label": label,
                "seriesA": paid_map.get(d).copied().unwrap_or(0),
                "seriesB": unclaimed_map.get(d).copied().unwrap_or(0),
            })
        })
        .collect();

    // Perbandingan 7 hari terakhir vs 7 hari sebelumnya
    let d_curr_start = target_date - chrono::Duration::days(6);
    let d_prev_end = d_curr_start - chrono::Duration::days(1);
    let d_prev_start = d_prev_end - chrono::Duration::days(6);

    let delta_row = sqlx::query(
        r#"
        SELECT
            COALESCE(SUM(CASE WHEN (COALESCE(p.confirmed_at, p.tenant_confirmed_at, p.created_at) AT TIME ZONE 'Asia/Jakarta')::date BETWEEN $1 AND $2 AND p.status IN ('confirmed', 'transferred') THEN (p.amount + p.adjustment_amount)::bigint ELSE 0 END), 0)::bigint AS paid_curr,
            COALESCE(SUM(CASE WHEN (COALESCE(p.confirmed_at, p.tenant_confirmed_at, p.created_at) AT TIME ZONE 'Asia/Jakarta')::date BETWEEN $3 AND $4 AND p.status IN ('confirmed', 'transferred') THEN (p.amount + p.adjustment_amount)::bigint ELSE 0 END), 0)::bigint AS paid_prev,
            COALESCE(SUM(CASE WHEN (p.created_at AT TIME ZONE 'Asia/Jakarta')::date BETWEEN $1 AND $2 AND p.status = 'pending' THEN p.amount::bigint ELSE 0 END), 0)::bigint AS pend_curr,
            COALESCE(SUM(CASE WHEN (p.created_at AT TIME ZONE 'Asia/Jakarta')::date BETWEEN $3 AND $4 AND p.status = 'pending' THEN p.amount::bigint ELSE 0 END), 0)::bigint AS pend_prev
        FROM payouts p
        "#,
    )
    .bind(d_curr_start)
    .bind(target_date)
    .bind(d_prev_start)
    .bind(d_prev_end)
    .fetch_one(&state.pool)
    .await
    .map_err(internal_error)?;

    let v_delta_row = sqlx::query(
        r#"
        SELECT
            COUNT(*) FILTER (WHERE voucher_date BETWEEN $1 AND $2 AND status = 'used')::bigint AS used_curr,
            COUNT(*) FILTER (WHERE voucher_date BETWEEN $3 AND $4 AND status = 'used')::bigint AS used_prev
        FROM vouchers
        "#,
    )
    .bind(d_curr_start)
    .bind(target_date)
    .bind(d_prev_start)
    .bind(d_prev_end)
    .fetch_one(&state.pool)
    .await
    .map_err(internal_error)?;

    let u_delta_row = sqlx::query(
        r#"
        SELECT
            COALESCE(SUM(CASE WHEN business_date BETWEEN $1 AND $2 THEN total_amount::bigint ELSE 0 END), 0)::bigint AS unc_curr,
            COALESCE(SUM(CASE WHEN business_date BETWEEN $3 AND $4 THEN total_amount::bigint ELSE 0 END), 0)::bigint AS unc_prev
        FROM settlements
        WHERE status = 'ready' AND payout_id IS NULL
        "#,
    )
    .bind(d_curr_start)
    .bind(target_date)
    .bind(d_prev_start)
    .bind(d_prev_end)
    .fetch_one(&state.pool)
    .await
    .map_err(internal_error)?;

    // Pencairan terbaru (6 baris nyata terakhir dari tabel payouts)
    let recent_rows = sqlx::query(
        r#"
        SELECT
            p.id,
            p.receipt_no,
            t.name AS tenant_name,
            p.status::text AS status,
            (p.amount + p.adjustment_amount)::bigint AS total,
            COALESCE(u.display_name, 'Biro Keuangan') AS officer,
            (SELECT MIN(s.business_date)::text FROM settlements s WHERE s.payout_id = p.id) AS min_date,
            (SELECT MAX(s.business_date)::text FROM settlements s WHERE s.payout_id = p.id) AS max_date
        FROM payouts p
        JOIN tenants t ON t.id = p.tenant_id
        LEFT JOIN users u ON u.id = p.created_by
        ORDER BY p.created_at DESC, p.id DESC
        LIMIT 6
        "#,
    )
    .fetch_all(&state.pool)
    .await
    .map_err(internal_error)?;

    let recent_payouts: Vec<serde_json::Value> = recent_rows
        .iter()
        .map(|r| {
            let min_d: Option<String> = r.get("min_date");
            let max_d: Option<String> = r.get("max_date");
            let covered = match (min_d, max_d) {
                (Some(a), Some(b)) if a == b => a,
                (Some(a), Some(b)) => format!("{} – {}", a, b),
                _ => "—".to_string(),
            };
            let receipt: Option<String> = r.get("receipt_no");
            serde_json::json!({
                "id": r.get::<i64, _>("id"),
                "receiptNo": receipt.unwrap_or_else(|| "—".to_string()),
                "tenantName": r.get::<String, _>("tenant_name"),
                "coveredDates": covered,
                "officer": r.get::<String, _>("officer"),
                "status": r.get::<String, _>("status"),
                "total": r.get::<i64, _>("total"),
            })
        })
        .collect();

    let unpaid_summary = load_all_unpaid_summary(&state.pool, None)
        .await
        .map_err(internal_error)?;
    let unpaid_all_dates = serde_json::json!({
        "totalAmount": unpaid_summary.total_amount,
        "totalCount": unpaid_summary.total_count,
        "pendingAmount": unpaid_summary.pending_amount,
        "pendingCount": unpaid_summary.pending_count,
        "items": unpaid_summary
            .items
            .iter()
            .map(|item| {
                serde_json::json!({
                    "tenantId": item.tenant_id,
                    "tenantName": item.tenant_name,
                    "date": item.business_date.format("%Y-%m-%d").to_string(),
                    "count": item.count,
                    "amount": item.amount,
                })
            })
            .collect::<Vec<_>>(),
    });

    Ok(Json(serde_json::json!({
        "date": target_date.format("%Y-%m-%d").to_string(),
        "payouts7d": payouts_7d,
        "deltas": {
            "outToday": fin_pct_change(delta_row.get("paid_curr"), delta_row.get("paid_prev")),
            "pendingConfirm": fin_pct_change(delta_row.get("pend_curr"), delta_row.get("pend_prev")),
            "unclaimed": fin_pct_change(u_delta_row.get("unc_curr"), u_delta_row.get("unc_prev")),
            "usedToday": fin_pct_change(v_delta_row.get("used_curr"), v_delta_row.get("used_prev")),
        },
        "recentPayouts": recent_payouts,
        "unpaidAllDates": unpaid_all_dates,
    })))
}

// ── Manajemen Akun Finance (Bagian 6 — HANYA role 'finance') ──────

#[derive(serde::Deserialize)]
pub struct FinanceAccountCreateRequest {
    pub username: String,
    pub display_name: String,
    pub password: String,
    #[serde(default = "default_true_fin_acc")]
    pub is_active: bool,
}

fn default_true_fin_acc() -> bool {
    true
}

#[derive(serde::Deserialize)]
pub struct FinanceAccountUpdateRequest {
    pub display_name: String,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub is_active: Option<bool>,
}

fn validate_fin_username(raw: &str) -> Result<String, (StatusCode, Json<serde_json::Value>)> {
    let trimmed = raw.trim().to_lowercase();
    if trimmed.len() < 3 || trimmed.len() > 64 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Username harus 3–64 karakter." })),
        ));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' || c == '@')
    {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "Username hanya boleh berisi huruf, angka, titik, garis bawah, strip, atau '@'."
            })),
        ));
    }
    Ok(trimmed)
}

pub async fn handle_finance_accounts_list(
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let accounts = crate::db::list_portal_accounts(&state.pool, &["finance"])
        .await
        .map_err(internal_error)?;
    Ok(Json(serde_json::json!({ "accounts": accounts })))
}

pub async fn handle_finance_account_create(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: axum::http::HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Json(payload): Json<FinanceAccountCreateRequest>,
) -> Result<(StatusCode, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    let Some(actor_id) =
        crate::routes::auth::get_strict_finance_user_id(&jar, &state.config.qr_key)
    else {
        return Err((
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Hanya akun Biro Keuangan yang dapat mengelola akun ini." })),
        ));
    };

    let username = validate_fin_username(&payload.username)?;
    let display_name = payload.display_name.trim();
    if display_name.is_empty() || display_name.chars().count() > 150 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Nama tampilan wajib diisi (maks 150 karakter)." })),
        ));
    }
    if payload.password.chars().count() < 8 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Password minimal 8 karakter." })),
        ));
    }

    let password_hash = crate::crypto::hash_password(&payload.password).map_err(|e| {
        tracing::error!("Gagal hash password akun finance baru: {}", e);
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "Gagal memproses kata sandi." })),
        )
    })?;

    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let account = crate::db::create_portal_account(
        &state.pool,
        "finance",
        &username,
        display_name,
        &password_hash,
        payload.is_active,
        actor_id,
        Some(&ip),
    )
    .await
    .map_err(|(code, msg)| {
        let st = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        (st, Json(serde_json::json!({ "error": msg })))
    })?;

    Ok((
        StatusCode::CREATED,
        Json(serde_json::json!({ "ok": true, "account": account })),
    ))
}

pub async fn handle_finance_account_update(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: axum::http::HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(id): Path<i64>,
    Json(payload): Json<FinanceAccountUpdateRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let Some(actor_id) =
        crate::routes::auth::get_strict_finance_user_id(&jar, &state.config.qr_key)
    else {
        return Err((
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Hanya akun Biro Keuangan yang dapat mengelola akun ini." })),
        ));
    };

    let display_name = payload.display_name.trim();
    if display_name.is_empty() || display_name.chars().count() > 150 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Nama tampilan wajib diisi (maks 150 karakter)." })),
        ));
    }

    let pw_hash = match payload.password.as_deref().filter(|s| !s.is_empty()) {
        Some(pw) if pw.chars().count() < 8 => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Password baru minimal 8 karakter." })),
            ));
        }
        Some(pw) => Some(crate::crypto::hash_password(pw).map_err(|e| {
            tracing::error!("Gagal hash password reset akun finance id={}: {}", id, e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": "Gagal memproses kata sandi." })),
            )
        })?),
        None => None,
    };

    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let account = crate::db::update_portal_account(
        &state.pool,
        id,
        &["finance"],
        display_name,
        Some("finance"),
        pw_hash.as_deref(),
        payload.is_active,
        actor_id,
        Some(&ip),
    )
    .await
    .map_err(|(code, msg)| {
        let st = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        (st, Json(serde_json::json!({ "error": msg })))
    })?;

    Ok(Json(serde_json::json!({ "ok": true, "account": account })))
}

pub async fn handle_finance_account_delete(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: axum::http::HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let Some(actor_id) =
        crate::routes::auth::get_strict_finance_user_id(&jar, &state.config.qr_key)
    else {
        return Err((
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Hanya akun Biro Keuangan yang dapat mengelola akun ini." })),
        ));
    };

    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let account = crate::db::deactivate_portal_account(
        &state.pool,
        id,
        &["finance"],
        actor_id,
        Some(&ip),
    )
    .await
    .map_err(|(code, msg)| {
        let st = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        (st, Json(serde_json::json!({ "error": msg })))
    })?;

    Ok(Json(serde_json::json!({ "ok": true, "account": account })))
}

/// GET /api/finance/pending-count — ringkasan notifikasi untuk header Biro Keuangan.
pub async fn handle_finance_pending_count(
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let row: (i64, i64, i64) = sqlx::query_as(
        r#"
        SELECT
            (SELECT count(*) FROM tenants WHERE is_active AND bank_change_pending = true) AS tenants_with_pending_bank,
            (SELECT count(*) FROM payouts WHERE status = 'pending' AND created_at > now() - interval '15 minutes') AS payouts_pending,
            (SELECT count(*) FROM payouts WHERE status = 'pending' AND created_at <= now() - interval '15 minutes') AS payouts_expired_pending
        "#,
    )
    .fetch_one(&state.pool)
    .await
    .map_err(|e| {
        tracing::error!("Gagal memuat pending-count finance: {}", e);
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "Gagal memuat ringkasan notifikasi." })),
        )
    })?;

    Ok(Json(serde_json::json!({
        "tenants_with_pending_bank": row.0,
        "payouts_pending": row.1,
        "payouts_expired_pending": row.2,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{header, Method, Request};
    use axum::middleware::from_fn_with_state;
    use axum::routing::post;
    use axum::Router;
    use sqlx::postgres::PgPoolOptions;
    use tower::ServiceExt;

    #[test]
    fn test_validate_cancel_reason_rules() {
        assert!(validate_cancel_reason("").is_err());
        assert!(validate_cancel_reason("   \t\n  ").is_err());
        let too_long = "x".repeat(MAX_REASON_CHARS + 1);
        assert!(validate_cancel_reason(&too_long).is_err());

        let exact_max = "a".repeat(MAX_REASON_CHARS);
        assert_eq!(validate_cancel_reason(&exact_max).unwrap(), exact_max);
        assert_eq!(
            validate_cancel_reason("  Nominal salah input  ").unwrap(),
            "Nominal salah input"
        );
    }

    #[tokio::test]
    async fn test_cancel_endpoint_requires_finance_session_only() {
        let mut cfg = crate::config::test_config_for_env("dev");
        cfg.qr_key = b"finance-cancel-unit-test-key-32b!".to_vec();
        let qr_key = cfg.qr_key.clone();

        let pool = PgPoolOptions::new()
            .connect_lazy("postgres://postgres:postgres@127.0.0.1:1/dummy")
            .expect("lazy pool gagal dibuat");
        let state = Arc::new(crate::AppState {
            pool,
            config: cfg,
            rate_limiter_code: crate::rate_limit::RateLimiter::new(8, 60),
            rate_limiter_short_code: crate::rate_limit::RateLimiter::new(10, 60),
            rate_limiter_pair: crate::rate_limit::RateLimiter::new(8, 60),
            rate_limiter_login: crate::rate_limit::RateLimiter::new(5, 60),
        });

        // Handler diuji langsung agar aturan peran (admin 403) terlihat tanpa
        // bergantung pada database; verifikasi sesi DB diuji di tes integrasi.
        let app = Router::new()
            .route("/api/finance/payouts/:id/cancel", post(handle_finance_payout_cancel))
            .with_state(state);

        let now = chrono::Utc::now().timestamp();
        let admin_tok = crate::crypto::encode_admin_session_with_abs(
            &qr_key,
            &crate::crypto::AdminSession {
                user_id: 11,
                display_name: "Admin Uji".to_string(),
                role: "admin".to_string(),
                session_version: 1,
            },
            now + 900,
            now + 3600,
        );
        let finance_tok = crate::crypto::encode_admin_session_with_abs(
            &qr_key,
            &crate::crypto::AdminSession {
                user_id: 12,
                display_name: "Finance Uji".to_string(),
                role: "finance".to_string(),
                session_version: 1,
            },
            now + 900,
            now + 3600,
        );

        // Tanpa sesi / token palsu -> 401
        for cookie in [None, Some("finance_sess=token-palsu")] {
            let mut builder = Request::builder()
                .method(Method::POST)
                .uri("/api/finance/payouts/1/cancel")
                .header(header::CONTENT_TYPE, "application/json");
            if let Some(c) = cookie {
                builder = builder.header(header::COOKIE, c);
            }
            let res = app
                .clone()
                .oneshot(builder.body(Body::from(r#"{"reason":"Salah nominal"}"#)).unwrap())
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        }

        // Admin tidak boleh membatalkan payout (hanya Biro Keuangan) -> 403
        let res_admin = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/finance/payouts/1/cancel")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::COOKIE, format!("admin_sess={}", admin_tok))
                    .body(Body::from(r#"{"reason":"Dibatalkan admin"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res_admin.status(), StatusCode::FORBIDDEN);

        // Finance lolos pemeriksaan peran; reason kosong ditolak 400 sebelum menyentuh DB.
        let res_finance = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/finance/payouts/1/cancel")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::COOKIE, format!("finance_sess={}", finance_tok))
                    .body(Body::from(r#"{"reason":"   "}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res_finance.status(), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn test_resolve_cash_report_date_defaults_and_strict_validation() {
        let today_wib = chrono::NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        assert_eq!(resolve_cash_report_date(None, today_wib).unwrap(), today_wib);
        assert_eq!(
            resolve_cash_report_date(Some("2026-10-26"), today_wib).unwrap(),
            chrono::NaiveDate::from_ymd_opt(2026, 10, 26).unwrap()
        );
        for bad in ["", "26-10-2026", "2026/10/26", "2026-13-01", "2026-1-5", "abc"] {
            let (status, _) = resolve_cash_report_date(Some(bad), today_wib)
                .expect_err("tanggal tidak valid wajib ditolak 400");
            assert_eq!(status, StatusCode::BAD_REQUEST);
        }
    }

    #[tokio::test]
    async fn test_cash_report_endpoint_auth_and_strict_date_validation() {
        use axum::routing::get;

        let mut cfg = crate::config::test_config_for_env("dev");
        cfg.qr_key = b"cash-report-unit-test-key-32byte".to_vec();
        let qr_key = cfg.qr_key.clone();

        let pool = PgPoolOptions::new()
            .connect_lazy("postgres://postgres:postgres@127.0.0.1:1/dummy")
            .expect("lazy pool gagal dibuat");
        let state = Arc::new(crate::AppState {
            pool,
            config: cfg,
            rate_limiter_code: crate::rate_limit::RateLimiter::new(8, 60),
            rate_limiter_short_code: crate::rate_limit::RateLimiter::new(10, 60),
            rate_limiter_pair: crate::rate_limit::RateLimiter::new(8, 60),
            rate_limiter_login: crate::rate_limit::RateLimiter::new(5, 60),
        });

        let finance_routes = Router::new()
            .route("/cash-report.pdf", get(handle_finance_cash_report_pdf))
            .route_layer(from_fn_with_state(
                state.clone(),
                crate::routes::auth::finance_auth_middleware,
            ));
        let app = Router::new()
            .nest("/api/finance", finance_routes)
            .with_state(state);

        let now = chrono::Utc::now().timestamp();
        let non_fin_tok = crate::crypto::encode_admin_session_with_abs(
            &qr_key,
            &crate::crypto::AdminSession {
                user_id: 13,
                display_name: "Tenant".to_string(),
                role: "tenant".to_string(),
                session_version: 1,
            },
            now + 900,
            now + 3600,
        );

        // 1. Tanpa sesi -> 401
        let res_no_auth = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/api/finance/cash-report.pdf?date=2026-10-26")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res_no_auth.status(), StatusCode::UNAUTHORIZED);

        // 2. Role non-finance/non-admin -> 401
        let res_tenant = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/api/finance/cash-report.pdf?date=2026-10-26")
                    .header(header::COOKIE, format!("finance_sess={}", non_fin_tok))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res_tenant.status(), StatusCode::UNAUTHORIZED);
        // Validasi tanggal ketat diuji murni di `test_resolve_cash_report_date_defaults_and_strict_validation`.
    }

    #[test]
    fn test_parse_strict_month_and_default_wib_resolution() {
        let oct = parse_strict_month("2026-10").unwrap();
        assert_eq!(oct, chrono::NaiveDate::from_ymd_opt(2026, 10, 1).unwrap());
        let jan = parse_strict_month("2026-01").unwrap();
        assert_eq!(jan, chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap());
        let dec = parse_strict_month("2026-12").unwrap();
        assert_eq!(dec, chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap());

        let today_wib = chrono::NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        assert_eq!(
            resolve_monthly_report_month(None, today_wib).unwrap(),
            chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()
        );
        assert_eq!(
            resolve_monthly_report_month(Some("2026-10"), today_wib).unwrap(),
            oct
        );

        for bad in [
            "",
            "2026-00",
            "2026-13",
            "0000-01",
            "2026-1",
            "26-10",
            "2026/10",
            "2026-10-01",
            "+026-10",
            "2026-1a",
            "invalid",
        ] {
            assert!(
                parse_strict_month(bad).is_err(),
                "input '{}' wajib ditolak",
                bad
            );
            let (status, _) = resolve_monthly_report_month(Some(bad), today_wib)
                .expect_err("bulan invalid wajib menghasilkan 400");
            assert_eq!(status, StatusCode::BAD_REQUEST);
        }
    }

    #[tokio::test]
    async fn test_monthly_xlsx_endpoint_auth_and_strict_month_validation() {
        use axum::routing::get;

        let mut cfg = crate::config::test_config_for_env("dev");
        cfg.qr_key = b"monthly-xlsx-unit-test-key-32byt".to_vec();

        let pool = PgPoolOptions::new()
            .connect_lazy("postgres://postgres:postgres@127.0.0.1:1/dummy")
            .expect("lazy pool gagal dibuat");
        let state = Arc::new(crate::AppState {
            pool,
            config: cfg,
            rate_limiter_code: crate::rate_limit::RateLimiter::new(8, 60),
            rate_limiter_short_code: crate::rate_limit::RateLimiter::new(10, 60),
            rate_limiter_pair: crate::rate_limit::RateLimiter::new(8, 60),
            rate_limiter_login: crate::rate_limit::RateLimiter::new(5, 60),
        });

        let finance_routes = Router::new()
            .route("/monthly.xlsx", get(handle_finance_monthly_xlsx))
            .route_layer(from_fn_with_state(
                state.clone(),
                crate::routes::auth::finance_auth_middleware,
            ));
        let app = Router::new()
            .nest("/api/finance", finance_routes)
            .with_state(state);

        // A2: sesi diverifikasi ke database (fail-closed), termasuk untuk laporan bulanan.
        // Validasi bulan ketat diuji murni di `test_parse_strict_month_and_default_wib_resolution`.
        let res_no_auth = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/api/finance/monthly.xlsx?month=2026-10")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res_no_auth.status(), StatusCode::UNAUTHORIZED);
    }
}
