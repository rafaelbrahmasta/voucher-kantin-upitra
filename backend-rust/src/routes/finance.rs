use crate::routes::admin::DateQuery;
use crate::AppState;
use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::IntoResponse;
use axum::Json;
use axum_extra::extract::cookie::CookieJar;
use chrono::Datelike;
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
               COALESCE(sum(amount) FILTER (WHERE status = 'used'), 0) AS nominal
        FROM vouchers
        WHERE voucher_date = $1::date
    "#;

    use sqlx::Row;
    let row = sqlx::query(sum_sql)
        .bind(&date_str)
        .fetch_one(&state.pool)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        })?;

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

    // Budget: Rp5.000 per voucher issued (nominal subsidi per voucher)
    let budget_issued = issued * 5000_i64;
    let budget_used = nominal;
    let budget_expired = expired * 5000_i64;
    let budget_void = void * 5000_i64;
    let budget_remaining = unused.max(0) * 5000_i64;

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
               count(v.id) AS count,
               COALESCE(sum(v.amount), 0)::bigint AS amount,
               COALESCE(s.status = 'paid', false) AS transferred,
               lp.id AS payout_id,
               lp.status AS payout_status,
               lp.receipt_no AS receipt_no,
               lp.dispute_reason AS dispute_reason,
               lp.cancelled_reason AS cancelled_reason
        FROM tenants t
        LEFT JOIN vouchers v ON v.used_by_tenant_id = t.id AND v.voucher_date = $1::date AND v.status = 'used'
        LEFT JOIN settlements s ON s.tenant_id = t.id AND s.business_date = $1::date
        LEFT JOIN LATERAL (
            SELECT p.id, p.status::text AS status, p.receipt_no, p.dispute_reason, p.cancelled_reason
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
                 t.is_active, s.status, lp.id, lp.status, lp.receipt_no, lp.dispute_reason, lp.cancelled_reason
        ORDER BY t.name ASC
    "#;

    use sqlx::Row;
    let rows = sqlx::query(sql)
        .bind(&date_str)
        .fetch_all(&state.pool)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        })?;

    let mut total_count: i64 = 0;
    let mut total_amount: i64 = 0;

    let payouts: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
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
            total_count += count;
            total_amount += amount;

            serde_json::json!({
                "id": r.get::<i64, _>("id"),
                "name": r.get::<String, _>("name"),
                "stall": r.get::<String, _>("stall"),
                "owner": r.get::<String, _>("owner"),
                "bankName": r.get::<String, _>("bank_name"),
                "bankAccount": r.get::<String, _>("bank_account"),
                "count": count,
                "amount": amount,
                "active": r.get::<bool, _>("active"),
                "transferred": transferred,
                "payoutStatus": payout_status,
                "payoutId": payout_id,
                "receiptNo": receipt_no,
                "disputeReason": dispute_reason,
                "cancelledReason": cancelled_reason,
            })
        })
        .collect();

    Ok(Json(serde_json::json!({
        "date": date_str,
        "dateLabel": date_str,
        "payouts": payouts,
        "totalCount": total_count,
        "totalAmount": total_amount,
    })))
}

#[derive(serde::Deserialize)]
pub struct PayoutClaimRequest {
    #[serde(rename = "tenantId")]
    pub tenant_id: i64,
    pub date: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ClaimResult {
    pub receipt_no: String,
    pub payout_id: i64,
    pub settlement_id: i64,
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
            ClaimError::DbError(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": self.to_string() })),
            ),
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

fn internal_error(e: impl std::fmt::Display) -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(serde_json::json!({ "error": e.to_string() })),
    )
}

fn extract_client_ip(headers: &axum::http::HeaderMap) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "127.0.0.1".to_string())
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
            "Format tanggal tidak valid. Gunakan format persis YYYY-MM-DD (contoh: 2026-01-05)."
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
            "Format bulan tidak valid. Gunakan format persis YYYY-MM (contoh: 2026-10)."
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
    use sqlx::Row;

    let today_wib = now_wib.date_naive();
    if claim_date > today_wib {
        return Err(ClaimError::FutureDate);
    }

    let closing_time = chrono::NaiveTime::from_hms_opt(16, 0, 0).unwrap();
    if claim_date == today_wib && now_wib.time() < closing_time {
        return Err(ClaimError::BeforeCutoff);
    }

    // Seluruh proses pencairan kas dibungkus dalam SATU transaksi database dengan ROW LOCKING
    let mut tx = pool
        .begin()
        .await
        .map_err(|e| ClaimError::DbError(format!("Gagal memulai transaksi database: {}", e)))?;

    // 1. Kunci baris stan di tabel tenants agar serial (anti race condition / klik ganda)
    let lock_tenant_sql = "SELECT id FROM tenants WHERE id = $1 FOR UPDATE";
    let tenant_exists: Option<(i64,)> = sqlx::query_as(lock_tenant_sql)
        .bind(tenant_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| ClaimError::DbError(e.to_string()))?;

    if tenant_exists.is_none() {
        return Err(ClaimError::TenantNotFound);
    }

    // 2. Kunci baris settlement jika ada dan cek status klaim (paid / sudah punya payout pending)
    // B3: Penanganan eksplisit, error DB dibubbling up dan transaksi dirollback!
    let check_sql = "SELECT status::text AS status, payout_id FROM settlements WHERE tenant_id = $1 AND business_date = $2 FOR UPDATE";
    let settlement_opt: Option<(String, Option<i64>)> = sqlx::query_as(check_sql)
        .bind(tenant_id)
        .bind(claim_date)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| ClaimError::DbError(format!("Gagal memeriksa status settlement: {}", e)))?;

    if let Some((status, payout_id)) = settlement_opt {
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

    // 3. Kunci voucher yang layak diklaim:
    //    (a) belum punya settlement_id, atau
    //    (b) sudah ter-link ke settlement tenant+tanggal ini yang payout_id-nya NULL
    //        (mis. dibuat close_day, atau payout sebelumnya dibatalkan/disanggah).
    // B1: Pakai claim_date (NaiveDate) untuk bind SQL
    let lock_vouchers_sql = r#"
        SELECT v.id, v.amount
        FROM vouchers v
        LEFT JOIN settlements s ON s.id = v.settlement_id
        WHERE v.used_by_tenant_id = $1
          AND v.voucher_date = $2
          AND v.status = 'used'
          AND (
              v.settlement_id IS NULL
              OR (s.tenant_id = $1 AND s.business_date = $2 AND s.payout_id IS NULL)
          )
        FOR UPDATE OF v
    "#;
    let voucher_rows: Vec<(i64, i32)> = sqlx::query_as(lock_vouchers_sql)
        .bind(tenant_id)
        .bind(claim_date)
        .fetch_all(&mut *tx)
        .await
        .map_err(|e| ClaimError::DbError(e.to_string()))?;

    if voucher_rows.is_empty() {
        return Err(ClaimError::NoVouchers);
    }

    let count = voucher_rows.len() as i64;
    let amount: i64 = voucher_rows.iter().map(|(_, a)| *a as i64).sum();
    let voucher_ids: Vec<i64> = voucher_rows.into_iter().map(|(id, _)| id).collect();

    // 4. Buat catatan payout berstatus 'pending'.
    //    Nomor kwitansi: KW-YYYYMMDD-XXX dengan tanggal HARI INI (WIB) dan counter
    //    atomik per tanggal di dalam transaksi yang sama.
    let receipt_date = now_wib.date_naive();
    let receipt_seq: i32 = sqlx::query_scalar("SELECT next_payout_receipt_seq($1)")
        .bind(receipt_date)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| ClaimError::DbError(format!("Gagal mengambil nomor urut kwitansi: {}", e)))?;
    let receipt_no = format!("KW-{}-{:03}", receipt_date.format("%Y%m%d"), receipt_seq);

    // B2: Hapus ON CONFLICT DO UPDATE. Gunakan INSERT biasa; unique violation (23505) -> 409 Conflict.
    let ins_payout_sql = r#"
        INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by)
        VALUES ($1, $2, $3, 'pending'::payout_status, $4)
        RETURNING id
    "#;

    let payout_row = match sqlx::query(ins_payout_sql)
        .bind(&receipt_no)
        .bind(tenant_id)
        .bind(amount as i32)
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

    // 5. Upsert settlement. Status tetap 'ready' sampai payout dikonfirmasi.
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

    let settlement_row: Option<(i64,)> = sqlx::query_as(upsert_settlement_sql)
        .bind(tenant_id)
        .bind(claim_date)
        .bind(count as i32)
        .bind(amount as i32)
        .bind(payout_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| ClaimError::DbError(format!("Gagal mencatat settlement: {}", e)))?;

    let settlement_id: i64 = settlement_row.map(|(id,)| id).ok_or_else(|| {
        ClaimError::Conflict(
            "Settlement untuk stan dan tanggal ini sudah terhubung ke payout lain.".to_string(),
        )
    })?;

    // 6. Hubungkan seluruh voucher yang dikunci tadi ke settlement_id ini
    let upd_vouchers_sql = r#"
        UPDATE vouchers
        SET settlement_id = $1
        WHERE id = ANY($2)
    "#;
    sqlx::query(upd_vouchers_sql)
        .bind(settlement_id)
        .bind(&voucher_ids)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            ClaimError::DbError(format!("Gagal menghubungkan voucher ke settlement: {}", e))
        })?;

    // 7. Audit sebagai langkah TERAKHIR sebelum commit (satu transaksi atomik).
    crate::db::write_audit_log_tx(
        &mut tx,
        Some(user_id),
        "PAYOUT_CLAIM",
        None,
        serde_json::json!({
            "tenant_id": tenant_id,
            "business_date": claim_date.to_string(),
            "receipt_no": receipt_no,
            "payout_id": payout_id,
            "settlement_id": settlement_id,
            "voucher_count": count,
            "total_amount": amount,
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
        receipt_no,
        payout_id,
        settlement_id,
        count,
        amount,
    })
}

pub async fn handle_finance_payout_claim(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: axum::http::HeaderMap,
    Json(payload): Json<PayoutClaimRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    // Dapatkan user_id dari sesi finance atau admin aktif secara ketat
    let now_unix = chrono::Utc::now().timestamp();
    let current_user_id = jar
        .get("finance_sess")
        .and_then(|c| crate::crypto::decode_admin_session(&state.config.qr_key, c.value(), now_unix))
        .filter(|s| s.role == "finance" || s.role == "admin")
        .or_else(|| {
            jar.get("admin_sess")
                .and_then(|c| crate::crypto::decode_admin_session(&state.config.qr_key, c.value(), now_unix))
                .filter(|s| s.role == "admin" || s.role == "finance")
        })
        .map(|s| s.user_id)
        .ok_or_else(|| {
            (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": "Sesi Biro Keuangan atau Admin tidak sah atau kedaluwarsa. Silakan login kembali." })),
            )
        })?;

    let client_ip = headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "127.0.0.1".to_string());

    // B1: Parse tanggal ketat
    let claim_date = parse_strict_date(&payload.date).map_err(|e| e.to_status_and_json())?;

    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let now_wib = chrono::Utc::now().with_timezone(&wib);

    // C1: Panggil fungsi inti klaim pencairan (audit ditulis di dalam transaksi yang sama)
    let res = claim_payout_with_ip(
        &state.pool,
        payload.tenant_id,
        claim_date,
        current_user_id,
        now_wib,
        Some(&client_ip),
    )
    .await
    .map_err(|e| e.to_status_and_json())?;

    Ok(Json(serde_json::json!({
        "ok": true,
        "receiptNo": res.receipt_no,
        "payoutId": res.payout_id,
        "settlementId": res.settlement_id,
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
    Path(payout_id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let Some(tenant_id) = tenant_id_from_session(&state, &jar).await else {
        return Err(unauthorized(
            "Sesi tenant tidak sah atau kedaluwarsa. Silakan login ulang.",
        ));
    };
    let client_ip = extract_client_ip(&headers);

    let mut tx = state.pool.begin().await.map_err(internal_error)?;

    let payout_row: Option<(i64, String, i32, String, bool)> = sqlx::query_as(
        r#"
        SELECT id,
               status::text AS status,
               amount,
               COALESCE(receipt_no, '') AS receipt_no,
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

    let Some((_id, status, amount, receipt_no, expired)) = payout_row else {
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

    // Update bersyarat berbasis waktu database; rows_affected wajib tepat 1.
    let upd = sqlx::query(
        r#"
        UPDATE payouts
        SET status = 'transferred'::payout_status,
            confirmed_at = now()
        WHERE id = $1
          AND tenant_id = $2
          AND status = 'pending'
          AND created_at > now() - interval '15 minutes'
        "#,
    )
    .bind(payout_id)
    .bind(tenant_id)
    .execute(&mut *tx)
    .await
    .map_err(internal_error)?;

    if upd.rows_affected() != 1 {
        return Err(conflict(
            "Payout tidak dapat dikonfirmasi (sudah diproses atau melewati batas waktu).",
        ));
    }

    let settlement_row: Option<(i64,)> = sqlx::query_as(
        r#"
        UPDATE settlements
        SET status = 'paid'::settlement_status,
            payout_id = $1,
            closed_at = now()
        WHERE payout_id = $1
        RETURNING id
        "#,
    )
    .bind(payout_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(internal_error)?;

    let Some((settlement_id,)) = settlement_row else {
        return Err(conflict(
            "Settlement terkait payout ini tidak ditemukan; konfirmasi dibatalkan.",
        ));
    };

    crate::db::write_audit_log_tx(
        &mut tx,
        None,
        "PAYOUT_CONFIRM",
        None,
        serde_json::json!({
            "tenant_id": tenant_id,
            "payout_id": payout_id,
            "settlement_id": settlement_id,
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
    Path(payout_id): Path<i64>,
    Json(payload): Json<PayoutDisputeRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let Some(tenant_id) = tenant_id_from_session(&state, &jar).await else {
        return Err(unauthorized(
            "Sesi tenant tidak sah atau kedaluwarsa. Silakan login ulang.",
        ));
    };
    let client_ip = extract_client_ip(&headers);

    let reason = payload.reason.trim().to_string();
    if reason.is_empty() {
        return Err(bad_request("Alasan dispute wajib diisi."));
    }
    if reason.chars().count() > MAX_REASON_CHARS {
        return Err(bad_request("Alasan dispute maksimal 500 karakter."));
    }

    let mut tx = state.pool.begin().await.map_err(internal_error)?;

    let payout_row: Option<(i64, String, String, i32)> = sqlx::query_as(
        r#"
        SELECT id,
               status::text AS status,
               COALESCE(receipt_no, '') AS receipt_no,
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
            dispute_reason = $3
        WHERE id = $1
          AND tenant_id = $2
          AND status = 'pending'
        "#,
    )
    .bind(payout_id)
    .bind(tenant_id)
    .bind(&reason)
    .execute(&mut *tx)
    .await
    .map_err(internal_error)?;

    if upd.rows_affected() != 1 {
        return Err(conflict("Payout tidak dapat disanggah (sudah diproses)."));
    }

    // Lepaskan settlement agar dana bisa diklaim ulang; voucher tetap ter-link.
    let settlement_row: Option<(i64,)> =
        sqlx::query_as("UPDATE settlements SET payout_id = NULL WHERE payout_id = $1 RETURNING id")
            .bind(payout_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(internal_error)?;
    let settlement_id = settlement_row.map(|(id,)| id);

    crate::db::write_audit_log_tx(
        &mut tx,
        None,
        "PAYOUT_DISPUTE",
        None,
        serde_json::json!({
            "tenant_id": tenant_id,
            "payout_id": payout_id,
            "settlement_id": settlement_id,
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

    let row: Option<(i64, String, i32, chrono::DateTime<chrono::Utc>, i64)> = sqlx::query_as(
        r#"
        SELECT id,
               COALESCE(receipt_no, '') AS receipt_no,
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

    match row {
        Some((id, receipt_no, amount, created_at, remaining_seconds)) => {
            Ok(Json(serde_json::json!({
                "pending": {
                    "id": id,
                    "receipt_no": receipt_no,
                    "amount": amount,
                    "created_at": created_at,
                    "remaining_seconds": remaining_seconds,
                }
            })))
        }
        None => Ok(Json(serde_json::json!({ "pending": null }))),
    }
}

// ── Export Rekap Voucher ke CSV/Excel ────────────────────────────────

#[derive(serde::Deserialize)]
pub struct ExportQuery {
    pub dari: Option<String>,
    pub sampai: Option<String>,
}

pub async fn handle_finance_export(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ExportQuery>,
) -> impl IntoResponse {
    let today = chrono::Utc::now()
        .with_timezone(&chrono::FixedOffset::east_opt(7 * 3600).unwrap())
        .format("%Y-%m-%d")
        .to_string();
    let dari = query.dari.clone().unwrap_or_else(|| today.clone());
    let sampai = query.sampai.clone().unwrap_or_else(|| today.clone());

    // Ambil used_at sebagai TIMESTAMPTZ (UTC), konversi ke WIB di Rust
    let sql = r#"
        SELECT
            v.id,
            v.voucher_date,
            v.used_at,
            s.name::text           AS staff_name,
            s.unit::text           AS unit,
            s.email::text          AS staff_email,
            COALESCE(t.name, '-')::text AS kantin_name,
            COALESCE(t.stall_location, '-')::text AS kantin_lokasi,
            v.amount,
            v.status::text         AS status,
            COALESCE((
                SELECT string_agg(vi.name || ' x' || vi.qty, '; ')
                FROM voucher_items vi
                WHERE vi.voucher_id = v.id
            ), '-')::text AS menu_items
        FROM vouchers v
        JOIN staff s ON s.id = v.staff_id
        LEFT JOIN tenants t ON t.id = v.used_by_tenant_id
        WHERE v.status IN ('used', 'void')
          AND v.voucher_date BETWEEN $1::date AND $2::date
        ORDER BY v.used_at ASC, v.id ASC
    "#;

    use sqlx::Row;
    let rows = match sqlx::query(sql)
        .bind(&dari)
        .bind(&sampai)
        .fetch_all(&state.pool)
        .await
    {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                [(
                    header::CONTENT_TYPE,
                    "text/plain; charset=utf-8".to_string(),
                )],
                format!("Gagal mengambil data: {}", e),
            )
                .into_response();
        }
    };

    // Nama hari dalam bahasa Indonesia
    fn hari_id(weekday: chrono::Weekday) -> &'static str {
        match weekday {
            chrono::Weekday::Mon => "Senin",
            chrono::Weekday::Tue => "Selasa",
            chrono::Weekday::Wed => "Rabu",
            chrono::Weekday::Thu => "Kamis",
            chrono::Weekday::Fri => "Jumat",
            chrono::Weekday::Sat => "Sabtu",
            chrono::Weekday::Sun => "Minggu",
        }
    }

    // Zona waktu WIB (UTC+7)
    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();

    // Buat CSV dengan BOM UTF-8 agar Excel buka dengan benar
    let mut csv = String::from("\u{FEFF}");
    csv.push_str("No,Tanggal,Hari,Jam,Nama Staf,Unit/Departemen,Email Staf,Kantin,Lokasi Stan,Menu yang Dipesan,Nominal (Rp),Status\r\n");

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

        let (tanggal, hari, jam) = if let Some(used_at_utc) = used_at_opt {
            let used_at_wib = used_at_utc.with_timezone(&wib);
            (
                used_at_wib.format("%d/%m/%Y").to_string(),
                hari_id(used_at_wib.weekday()),
                used_at_wib.format("%H:%M:%S").to_string(),
            )
        } else {
            // Fallback: gunakan voucher_date dari kolom voucher_date
            let vdate: chrono::NaiveDate = row.get("voucher_date");
            (
                vdate.format("%d/%m/%Y").to_string(),
                hari_id(vdate.weekday()),
                "-".to_string(),
            )
        };

        let staff_name: String = row.get("staff_name");
        let unit: String = row.get("unit");
        let email: String = row.get("staff_email");
        let kantin: String = row.get("kantin_name");
        let lokasi: String = row.get("kantin_lokasi");
        let menu: String = row.get("menu_items");
        let amount: i32 = row.get("amount");
        let status_raw: String = row.get("status");
        let status_label = if status_raw == "void" {
            "Dibatalkan"
        } else {
            "Terpotong"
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
            tanggal,
            hari,
            jam,
            escape_csv(&staff_name),
            escape_csv(&unit),
            escape_csv(&email),
            escape_csv(&kantin),
            escape_csv(&lokasi),
            escape_csv(&menu),
            amount,
            status_label,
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

/// Identitas pengguna Biro Keuangan/Admin dari cookie sesi yang sah.
fn finance_session_identity(
    state: &crate::AppState,
    jar: &CookieJar,
) -> Option<(i64, String)> {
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
        .map(|d| (d.session.user_id, d.session.display_name))
}

/// GET /api/finance/payouts/:id/receipt.pdf - unduh kuitansi PDF payout transferred.
pub async fn handle_finance_payout_receipt_pdf(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: axum::http::HeaderMap,
    Path(payout_id): Path<i64>,
) -> Result<axum::response::Response, (StatusCode, Json<serde_json::Value>)> {
    use sqlx::Row;

    let Some((user_id, finance_name)) = finance_session_identity(&state, &jar) else {
        return Err(unauthorized(
            "Sesi Biro Keuangan atau Admin tidak sah atau kedaluwarsa. Silakan login kembali.",
        ));
    };
    let client_ip = extract_client_ip(&headers);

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
    Query(query): Query<CashReportQuery>,
) -> Result<axum::response::Response, (StatusCode, Json<serde_json::Value>)> {
    use sqlx::Row;

    let Some((user_id, finance_name)) = finance_session_identity(&state, &jar) else {
        return Err(unauthorized(
            "Sesi Biro Keuangan atau Admin tidak sah atau kedaluwarsa. Silakan login kembali.",
        ));
    };

    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let now_wib = chrono::Utc::now().with_timezone(&wib);
    let report_date = resolve_cash_report_date(query.date.as_deref(), now_wib.date_naive())?;
    let date_str = report_date.format("%Y-%m-%d").to_string();
    let client_ip = extract_client_ip(&headers);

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
    Query(query): Query<MonthlyXlsxQuery>,
) -> Result<axum::response::Response, (StatusCode, Json<serde_json::Value>)> {
    use sqlx::Row;

    let Some((user_id, finance_name)) = finance_session_identity(&state, &jar) else {
        return Err(unauthorized(
            "Sesi Biro Keuangan atau Admin tidak sah atau kedaluwarsa. Silakan login kembali.",
        ));
    };

    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let now_wib = chrono::Utc::now().with_timezone(&wib);
    let month_start = resolve_monthly_report_month(query.month.as_deref(), now_wib.date_naive())?;
    let month_end = next_month_start(month_start);
    let month_str = month_start.format("%Y-%m").to_string();
    let client_ip = extract_client_ip(&headers);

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
    Path(payout_id): Path<i64>,
    Json(payload): Json<PayoutCancelRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    use sqlx::Row;

    let Some((user_id, _)) = finance_session_identity(&state, &jar) else {
        return Err(unauthorized(
            "Sesi Biro Keuangan atau Admin tidak sah atau kedaluwarsa. Silakan login kembali.",
        ));
    };

    let reason = validate_cancel_reason(&payload.reason)?;
    let client_ip = extract_client_ip(&headers);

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

    let released_settlement_ids: Vec<i64> = sqlx::query_scalar(
        "UPDATE settlements SET payout_id = NULL WHERE payout_id = $1 RETURNING id",
    )
    .bind(payout_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(internal_error)?;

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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{to_bytes, Body};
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
    async fn test_cancel_endpoint_rejects_empty_reason_with_400_and_requires_finance_or_admin() {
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

        let finance_routes = Router::new()
            .route("/payouts/:id/cancel", post(handle_finance_payout_cancel))
            .route_layer(from_fn_with_state(
                state.clone(),
                crate::routes::auth::finance_auth_middleware,
            ));
        let app = Router::new()
            .nest("/api/finance", finance_routes)
            .with_state(state);

        let now = chrono::Utc::now().timestamp();
        let fin_tok = crate::crypto::encode_admin_session_with_abs(
            &qr_key,
            &crate::crypto::AdminSession {
                user_id: 9,
                display_name: "Petugas Kas".to_string(),
                role: "finance".to_string(),
            },
            now + 900,
            now + 3600,
        );

        // 1. Tanpa cookie -> 401
        let res_no_auth = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/finance/payouts/1/cancel")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"reason":"Salah nominal"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res_no_auth.status(), StatusCode::UNAUTHORIZED);

        // 2. Reason kosong dengan sesi finance sah -> 400 Bad Request
        for payload in [r#"{"reason":""}"#, r#"{"reason":"   "}"#, r#"{}"#] {
            let res_bad = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(Method::POST)
                        .uri("/api/finance/payouts/1/cancel")
                        .header(header::COOKIE, format!("finance_sess={}", fin_tok))
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from(payload))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(res_bad.status(), StatusCode::BAD_REQUEST);
            let body = to_bytes(res_bad.into_body(), usize::MAX).await.unwrap();
            let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert!(!json["error"].as_str().unwrap_or("").is_empty());
        }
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
        let fin_tok = crate::crypto::encode_admin_session_with_abs(
            &qr_key,
            &crate::crypto::AdminSession {
                user_id: 11,
                display_name: "Petugas Kas Unit".to_string(),
                role: "finance".to_string(),
            },
            now + 900,
            now + 3600,
        );
        let adm_tok = crate::crypto::encode_admin_session_with_abs(
            &qr_key,
            &crate::crypto::AdminSession {
                user_id: 12,
                display_name: "Admin Unit".to_string(),
                role: "admin".to_string(),
            },
            now + 900,
            now + 3600,
        );
        let non_fin_tok = crate::crypto::encode_admin_session_with_abs(
            &qr_key,
            &crate::crypto::AdminSession {
                user_id: 13,
                display_name: "Tenant".to_string(),
                role: "tenant".to_string(),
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

        // 3. Finance & admin sesi valid dengan tanggal tidak valid -> 400 Bad Request
        for (cookie, bad_q) in [
            (format!("finance_sess={}", fin_tok), "26-10-2026"),
            (format!("finance_sess={}", fin_tok), "2026/10/26"),
            (format!("finance_sess={}", fin_tok), "2026-13-01"),
            (format!("finance_sess={}", fin_tok), ""),
            (format!("admin_sess={}", adm_tok), "invalid-date"),
        ] {
            let res_bad = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(Method::GET)
                        .uri(format!("/api/finance/cash-report.pdf?date={}", bad_q))
                        .header(header::COOKIE, cookie)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(res_bad.status(), StatusCode::BAD_REQUEST);
            let body = to_bytes(res_bad.into_body(), usize::MAX).await.unwrap();
            let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert!(!json["error"].as_str().unwrap_or("").is_empty());
        }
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
            .route("/monthly.xlsx", get(handle_finance_monthly_xlsx))
            .route_layer(from_fn_with_state(
                state.clone(),
                crate::routes::auth::finance_auth_middleware,
            ));
        let app = Router::new()
            .nest("/api/finance", finance_routes)
            .with_state(state);

        let now = chrono::Utc::now().timestamp();
        let fin_tok = crate::crypto::encode_admin_session_with_abs(
            &qr_key,
            &crate::crypto::AdminSession {
                user_id: 21,
                display_name: "Petugas Bulanan".to_string(),
                role: "finance".to_string(),
            },
            now + 900,
            now + 3600,
        );
        let adm_tok = crate::crypto::encode_admin_session_with_abs(
            &qr_key,
            &crate::crypto::AdminSession {
                user_id: 22,
                display_name: "Admin Bulanan".to_string(),
                role: "admin".to_string(),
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
                    .uri("/api/finance/monthly.xlsx?month=2026-10")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res_no_auth.status(), StatusCode::UNAUTHORIZED);

        // 2. Month invalid dengan sesi finance & admin sah -> 400 Bad Request
        for (cookie, bad_m) in [
            (format!("finance_sess={}", fin_tok), "2026-00"),
            (format!("finance_sess={}", fin_tok), "2026-13"),
            (format!("finance_sess={}", fin_tok), "2026-1"),
            (format!("finance_sess={}", fin_tok), "2026/10"),
            (format!("finance_sess={}", fin_tok), ""),
            (format!("admin_sess={}", adm_tok), "2026-10-01"),
        ] {
            let res_bad = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(Method::GET)
                        .uri(format!("/api/finance/monthly.xlsx?month={}", bad_m))
                        .header(header::COOKIE, cookie)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(res_bad.status(), StatusCode::BAD_REQUEST);
            let body = to_bytes(res_bad.into_body(), usize::MAX).await.unwrap();
            let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert!(!json["error"].as_str().unwrap_or("").is_empty());
        }
    }
}
