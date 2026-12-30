use chrono::{DateTime, FixedOffset, NaiveDate, Utc};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use voucher_kantin_backend::cancel_stale_payouts::run_cancel_stale_payouts;
use voucher_kantin_backend::close_day::{run_close_day, run_close_day_at, run_close_day_at_with_mode};
use voucher_kantin_backend::config::Config;
use voucher_kantin_backend::crypto;
use voucher_kantin_backend::db::{self, scan_by_token_hash};
use voucher_kantin_backend::issuer::{
    resend_single_voucher_at, run_auto_issue_vouchers, run_cli_issue_vouchers, run_issue_vouchers,
    run_simpeg_preview,
};
use voucher_kantin_backend::mail::{
    DryRunMailProvider, MailPayload, MailProvider, MailSendError, MailSendOutcome,
};
use voucher_kantin_backend::mail_worker::process_outbox_batch;
use voucher_kantin_backend::routes::finance::{
    claim_payout, claim_payout_dates, parse_strict_date, ClaimError,
};

static TEST_MIGRATED: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();
static OUTBOX_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct FailingMailProvider;

impl MailProvider for FailingMailProvider {
    fn provider_name(&self) -> &'static str {
        "fail_mock"
    }

    fn send<'a>(
        &'a self,
        _payload: &'a MailPayload,
    ) -> Pin<Box<dyn Future<Output = Result<MailSendOutcome, MailSendError>> + Send + 'a>> {
        Box::pin(async {
            Err(MailSendError::Permanent(
                "400 Bad Request: Simulasi pengiriman email gagal permanen".to_string(),
            ))
        })
    }
}

/// Helper inisialisasi lingkungan tes yang aman sesuai C3:
/// - Menggunakan TEST_DATABASE_URL (bukan DATABASE_URL)
/// - Menolak jalan jika nama database tidak mengandung kata "test"
async fn get_test_pool_and_cfg() -> (PgPool, Config) {
    let _ = dotenvy::from_filename(".env");
    let _ = dotenvy::from_filename("../.env");
    let _ = dotenvy::dotenv();

    let test_db_url = std::env::var("TEST_DATABASE_URL")
        .expect("TEST_DATABASE_URL wajib diatur di .env (tidak boleh lulus diam-diam)");

    if !test_db_url.to_lowercase().contains("test") {
        panic!(
            "KEAMANAN: Nama database di TEST_DATABASE_URL ('{}') harus mengandung kata 'test'!",
            test_db_url
        );
    }

    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&test_db_url)
        .await
        .expect("Gagal menghubungkan ke database TEST_DATABASE_URL");

    TEST_MIGRATED
        .get_or_init(|| async {
            db::run_auto_migrations(&pool)
                .await
                .expect("Auto-migrasi di TEST_DATABASE_URL gagal");
        })
        .await;

    let mut cfg = Config::from_env().unwrap_or_else(|_| Config {
        env: "test".to_string(),
        addr: "127.0.0.1:8080".to_string(),
        database_url: test_db_url.clone(),
        qr_key: b"01234567890123456789012345678901".to_vec(),
        short_key: b"01234567890123456789012345678901".to_vec(),
        dev_tenant_id: 1,
        dev_user_id: 1,
        cookie_samesite: "strict".to_string(),
        cookie_secure: false,
        tenant_cookie_cross_site: false,
        trust_proxy: false,
        allow_password_login: true,
        voucher_auto_issue_enabled: false,
        demo_mode: false,
        simpeg_base_url: "http://127.0.0.1:5000".to_string(),
        simpeg_api_key: String::new(),
        simpeg_enabled: false,
        simpeg_fail_open: true,
        simpeg_timeout_secs: 10,
        simpeg_retry_count: 1,
        mail_provider: "dry_run".to_string(),
        mail_sender: Some("test@upitra.ac.id".to_string()),
        mail_sender_name: "Voucher Kantin UPITRA".to_string(),
        graph_tenant_id: None,
        graph_client_id: None,
        graph_client_secret: None,
        mail_rate_per_minute: 60,
        mail_max_attempts: 5,
        mail_dry_run_log: false,
        mail_helpdesk_contact: None,
        mail_test_allowed_domains: vec![],
        mail_outbox_retention_days: 30,
        mail_save_to_sent_items: false,
        smtp_host: Some("localhost".to_string()),
        smtp_port: 1025,
        smtp_user: None,
        smtp_pass: None,
        ms_tenant_id: None,
        ms_client_id: None,
        ms_client_secret: None,
        ms_redirect_uri: None,
        ms_mail_from: None,
    });
    cfg.database_url = test_db_url;
    cfg.mail_provider = "dry_run".to_string();
    cfg.mail_dry_run_log = false;
    cfg.demo_mode = false;

    // Jangan memanggil server SIMPEG sungguhan dalam tes otomatis; tes SIMPEG khusus menyalakannya dengan server tiruan lokal.
    cfg.simpeg_enabled = false;
    cfg.simpeg_base_url = "http://127.0.0.1:5000".to_string();
    (pool, cfg)
}

fn unique_id() -> i64 {
    Utc::now().timestamp_nanos_opt().unwrap_or(0).abs()
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// C4.1: Outbox & Email gagal -> voucher tetap 'issued' dengan email_sent_at NULL
//       dan outbox berstatus 'failed'; penerbitan ulang membuat token baru;
//       saat worker berhasil ('sent'), token LAMA ditolak oleh
//       scan_by_token_hash (bukan 'ok'), token BARU diterima ('ok').
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_c4_1_email_failure_and_token_invalidation() -> Result<(), Box<dyn std::error::Error>>
{
    let _outbox_guard = OUTBOX_TEST_LOCK.lock().await;
    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let nip = format!("T1-NIP-{}", uid);
    let email = format!("test1_{}@upitra.ac.id", uid);
    let test_date = NaiveDate::from_ymd_opt(2030, 1, 1).unwrap();

    // Bersihkan sisa pending dari tes usang sebelumnya (bila ada) agar worker hanya memproses sesi ini
    let _ = sqlx::query(
        "UPDATE email_outbox SET status = 'skipped' WHERE status IN ('pending', 'sending')",
    )
    .execute(&pool)
    .await;

    // 1. Buat staf unik untuk tes ini
    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, $2, $3, 'IT-TEST', true) RETURNING id"
    )
    .bind(&nip)
    .bind(format!("Staf Tes 1 {}", uid))
    .bind(&email)
    .fetch_one(&pool)
    .await?;

    // Buat tenant & user kasir unik untuk tes scan
    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'K1', 'Owner 1', 'BCA', '111', true) RETURNING id"
    )
    .bind(format!("Stan Tes 1 {}", uid))
    .fetch_one(&pool)
    .await?;

    let cashier_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (username, display_name, password_hash, role, tenant_id) VALUES ($1, 'Kasir 1', 'dummy_hash', 'tenant', $2) RETURNING id"
    )
    .bind(format!("cashier_1_{}", uid))
    .bind(tenant_id)
    .fetch_one(&pool)
    .await?;

    // 2. Terbitkan ke outbox (worker belum jalan -> email_sent_at NULL, outbox pending, QR inline CID + kode teks ada)
    let res = run_issue_vouchers(&pool, &cfg, Some(test_date), true, false).await?;
    assert!(res.issued_count >= 1);

    let row: (i64, Vec<u8>, Option<DateTime<Utc>>, String, Option<String>) = sqlx::query_as(
        "SELECT id, token_hash, email_sent_at, status::text, short_code FROM vouchers WHERE staff_id = $1 AND voucher_date = $2"
    )
    .bind(staff_id)
    .bind(test_date)
    .fetch_one(&pool)
    .await?;

    let voucher_id = row.0;
    let old_token_hash = row.1;
    assert!(
        row.2.is_none(),
        "email_sent_at harus NULL sebelum worker mengirim"
    );
    assert_eq!(row.3, "issued");
    assert!(
        row.4.is_none(),
        "short_code polos tidak boleh disimpan di tabel vouchers"
    );

    let outbox_init: (i64, String, String, String, Option<String>) = sqlx::query_as(
        "SELECT id, status::text, body, body_text, inline_cid FROM email_outbox WHERE voucher_id = $1 ORDER BY id DESC LIMIT 1"
    )
    .bind(voucher_id)
    .fetch_one(&pool)
    .await?;
    assert_eq!(outbox_init.1, "pending");
    assert!(
        outbox_init.2.contains("src=\"cid:voucher-qr\""),
        "HTML outbox harus memakai inline CID"
    );
    assert!(
        !outbox_init.2.contains("data:image/png;base64"),
        "HTML outbox tidak boleh memakai data URI base64"
    );
    let code_line = outbox_init
        .3
        .lines()
        .find(|line| line.contains("Kode Voucher"))
        .expect("Text cadangan wajib memuat baris Kode Voucher");
    let short_code = code_line
        .split(':')
        .nth(1)
        .expect("Baris Kode Voucher harus memakai pemisah ':'")
        .trim();
    assert_eq!(
        short_code.len(),
        9,
        "Kode voucher harus 8 karakter + tanda hubung"
    );
    assert!(
        short_code
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-'),
        "Kode voucher hanya boleh alfanumerik dan tanda hubung"
    );
    assert_eq!(outbox_init.4.as_deref(), Some("voucher-qr"));

    // Simulasikan pengiriman email GAGAL permanen via worker dengan FailingMailProvider
    let fail_stats =
        process_outbox_batch(&pool, &FailingMailProvider, &cfg, 500, Some(Duration::ZERO)).await?;
    assert!(fail_stats.failed >= 1);

    let outbox_after_fail: String =
        sqlx::query_scalar("SELECT status::text FROM email_outbox WHERE id = $1")
            .bind(outbox_init.0)
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        outbox_after_fail, "failed",
        "Baris outbox harus berstatus 'failed' saat provider gagal permanen"
    );

    let email_sent_after_fail: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT email_sent_at FROM vouchers WHERE id = $1")
            .bind(voucher_id)
            .fetch_one(&pool)
            .await?;
    assert!(
        email_sent_after_fail.is_none(),
        "vouchers.email_sent_at harus tetap NULL saat pengiriman gagal"
    );

    // 3. Penerbitan ulang (retry otomatis karena email_sent_at NULL dan outbox sebelumnya failed) -> token baru di-queue
    let res_retry = run_issue_vouchers(&pool, &cfg, Some(test_date), true, false).await?;
    assert!(res_retry.issued_count >= 1);

    // Jalankan worker dengan DryRunMailProvider (simulasi sukses tanpa email sungguhan)
    let ok_stats = process_outbox_batch(
        &pool,
        &DryRunMailProvider { dry_run_log: false },
        &cfg,
        500,
        Some(Duration::ZERO),
    )
    .await?;
    assert!(ok_stats.sent >= 1);

    let row_retry: (Vec<u8>, Option<DateTime<Utc>>) =
        sqlx::query_as("SELECT token_hash, email_sent_at FROM vouchers WHERE id = $1")
            .bind(voucher_id)
            .fetch_one(&pool)
            .await?;

    let new_token_hash = row_retry.0;
    assert_ne!(
        old_token_hash, new_token_hash,
        "Token hash baru harus berbeda dari token hash lama"
    );
    assert!(
        row_retry.1.is_some(),
        "email_sent_at harus terisi setelah worker retry sukses"
    );

    let outbox_old_after_retry: String =
        sqlx::query_scalar("SELECT status::text FROM email_outbox WHERE id = $1")
            .bind(outbox_init.0)
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        outbox_old_after_retry, "skipped",
        "Antrean gagal lama harus ditandai skipped saat token baru diterbitkan"
    );

    // Sesuaikan valid_from & valid_until agar waktu sekarang berada dalam rentang berlaku untuk pengujian scan
    sqlx::query("UPDATE vouchers SET valid_from = now() - interval '5 minutes', valid_until = now() + interval '5 minutes' WHERE id = $1")
        .bind(voucher_id)
        .execute(&pool)
        .await?;

    // 4. Token LAMA harus ditolak oleh scan_by_token_hash (bukan 'ok')
    let scan_old = scan_by_token_hash(&pool, &old_token_hash, tenant_id, cashier_id, None).await?;
    assert_ne!(scan_old.result, "ok", "Token LAMA harus ditolak oleh kasir");

    // 5. Token BARU harus diterima oleh scan_by_token_hash
    let scan_new = scan_by_token_hash(&pool, &new_token_hash, tenant_id, cashier_id, None).await?;
    assert_eq!(
        scan_new.result, "ok",
        "Token BARU harus sukses diterima oleh kasir"
    );

    // Cleanup data milik tes ini & voucher lain pada test_date
    let _ = sqlx::query("DELETE FROM vouchers WHERE voucher_date = $1")
        .bind(test_date)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(cashier_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff_id)
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// C4.2: Penerbitan dengan `--force` pada voucher yang emailnya sudah terkirim
//       TIDAK mengubah token_hash & tidak menggandakan outbox;
//       dengan `--resend` token_hash berubah dan mengantrekan email baru.
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_c4_2_force_vs_resend_behavior() -> Result<(), Box<dyn std::error::Error>> {
    let _outbox_guard = OUTBOX_TEST_LOCK.lock().await;
    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let nip = format!("T2-NIP-{}", uid);
    let email = format!("test2_{}@upitra.ac.id", uid);
    // Gunakan hari Selasa (bukan akhir pekan) agar tidak terlewat oleh pengecekan libur/weekend saat resend
    let test_date = NaiveDate::from_ymd_opt(2030, 1, 15).unwrap();

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, $2, $3, 'IT-TEST', true) RETURNING id"
    )
    .bind(&nip)
    .bind(format!("Staf Tes 2 {}", uid))
    .bind(&email)
    .fetch_one(&pool)
    .await?;

    // Terbitkan awal ke outbox + jalankan worker dry_run
    run_issue_vouchers(&pool, &cfg, Some(test_date), true, false).await?;
    process_outbox_batch(
        &pool,
        &DryRunMailProvider { dry_run_log: false },
        &cfg,
        500,
        Some(Duration::ZERO),
    )
    .await?;

    let row_init: (i64, Vec<u8>, Option<DateTime<Utc>>) = sqlx::query_as(
        "SELECT id, token_hash, email_sent_at FROM vouchers WHERE staff_id = $1 AND voucher_date = $2"
    )
    .bind(staff_id)
    .bind(test_date)
    .fetch_one(&pool)
    .await?;

    let voucher_id = row_init.0;
    let hash_init = row_init.1;
    assert!(
        row_init.2.is_some(),
        "Email harus berstatus terkirim setelah worker berjalan"
    );

    // Terbitkan dengan --force (force=true, resend=false) -> Hash & jumlah outbox TIDAK BOLEH berubah
    let res_force = run_issue_vouchers(&pool, &cfg, Some(test_date), true, false).await?;
    assert_eq!(res_force.failed_count, 0);

    let row_after_force: (Vec<u8>,) =
        sqlx::query_as("SELECT token_hash FROM vouchers WHERE id = $1")
            .bind(voucher_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        row_after_force.0, hash_init,
        "Flag --force saja TIDAK BOLEH mengubah token_hash voucher yang emailnya sudah terkirim"
    );

    let outbox_cnt_force: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM email_outbox WHERE voucher_id = $1")
            .bind(voucher_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        outbox_cnt_force, 1,
        "Flag --force tidak boleh menggandakan entri email_outbox"
    );

    // Terbitkan dengan --resend (force=false, resend=true) -> Hash HARUS BERUBAH & antrean outbox baru dibuat
    let res_resend = run_issue_vouchers(&pool, &cfg, Some(test_date), false, true).await?;
    assert_eq!(res_resend.failed_count, 0);

    let row_after_resend: (Vec<u8>,) =
        sqlx::query_as("SELECT token_hash FROM vouchers WHERE id = $1")
            .bind(voucher_id)
            .fetch_one(&pool)
            .await?;
    assert_ne!(
        row_after_resend.0, hash_init,
        "Flag --resend HARUS mengubah token_hash voucher"
    );

    let outbox_cnt_resend: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM email_outbox WHERE voucher_id = $1")
            .bind(voucher_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        outbox_cnt_resend, 2,
        "Flag --resend harus membuat entri outbox pengiriman ulang"
    );

    // Cleanup
    let _ = sqlx::query("DELETE FROM vouchers WHERE voucher_date = $1")
        .bind(test_date)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff_id)
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// C4.3: Satu staf yang error saat diproses tidak menghentikan staf lain;
//       failed_count benar; transaksi rollback penuh sehingga staf error tidak meninggalkan outbox.
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_c4_3_error_isolation_and_failed_count() -> Result<(), Box<dyn std::error::Error>> {
    let _outbox_guard = OUTBOX_TEST_LOCK.lock().await;
    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let test_date = NaiveDate::from_ymd_opt(2030, 3, 3).unwrap();

    let staff_a: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, $2, $3, 'IT-TEST', true) RETURNING id"
    )
    .bind(format!("T3A-{}", uid))
    .bind(format!("Staff Gagal {}", uid))
    .bind(format!("gagal_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let staff_b: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, $2, $3, 'IT-TEST', true) RETURNING id"
    )
    .bind(format!("T3B-{}", uid))
    .bind(format!("Staff Sukses {}", uid))
    .bind(format!("sukses_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    // Pasang trigger DB simulasi error khusus pada staff_a dan test_date ini saja
    let trigger_fn = format!(
        r#"
        CREATE OR REPLACE FUNCTION trg_sim_fail_{}()
        RETURNS TRIGGER AS $$
        BEGIN
            IF NEW.staff_id = {} AND NEW.voucher_date = '{}' THEN
                RAISE EXCEPTION 'Simulasi DB error pada staf spesifik';
            END IF;
            RETURN NEW;
        END;
        $$ LANGUAGE plpgsql;
    "#,
        uid, staff_a, test_date
    );
    sqlx::query(&trigger_fn).execute(&pool).await?;

    let create_trg = format!(
        "CREATE TRIGGER trg_test_{} BEFORE INSERT ON vouchers FOR EACH ROW EXECUTE FUNCTION trg_sim_fail_{}();",
        uid, uid
    );
    sqlx::query(&create_trg).execute(&pool).await?;

    // Jalankan penerbitan batch
    let summary = run_issue_vouchers(&pool, &cfg, Some(test_date), true, false).await?;

    // Lepas trigger DB
    let _ = sqlx::query(&format!(
        "DROP TRIGGER IF EXISTS trg_test_{} ON vouchers;",
        uid
    ))
    .execute(&pool)
    .await;
    let _ = sqlx::query(&format!("DROP FUNCTION IF EXISTS trg_sim_fail_{}();", uid))
        .execute(&pool)
        .await;

    // Verifikasi: failed_count minimal 1, dan rincian details memuat info error staff_a
    assert!(
        summary.failed_count >= 1,
        "failed_count harus mencatat staf yang gagal"
    );
    let has_fail_detail = summary
        .details
        .iter()
        .any(|d| d.contains("Gagal:") && d.contains(&format!("Staff Gagal {}", uid)));
    assert!(has_fail_detail, "Details harus memuat pesan error per staf");

    let outbox_a: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM email_outbox WHERE staff_id = $1")
        .bind(staff_a)
        .fetch_one(&pool)
        .await?;
    assert_eq!(
        outbox_a, 0,
        "Staf yang gagal insert voucher tidak boleh meninggalkan outbox"
    );

    // Verifikasi staff_b berhasil mendapatkan voucher + antrean outbox
    let voucher_b: Option<i64> =
        sqlx::query_scalar("SELECT id FROM vouchers WHERE staff_id = $1 AND voucher_date = $2")
            .bind(staff_b)
            .bind(test_date)
            .fetch_optional(&pool)
            .await?;
    assert!(
        voucher_b.is_some(),
        "Staf lain (staff_b) harus tetap berhasil mendapatkan voucher"
    );

    if let Some(vid) = voucher_b {
        let outbox_b: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM email_outbox WHERE voucher_id = $1 AND status = 'pending'",
        )
        .bind(vid)
        .fetch_one(&pool)
        .await?;
        assert_eq!(
            outbox_b, 1,
            "staff_b harus memiliki tepat 1 antrean outbox pending"
        );
    }

    // Cleanup
    let _ = sqlx::query("DELETE FROM vouchers WHERE voucher_date = $1")
        .bind(test_date)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = ANY($1)")
        .bind(&[staff_a, staff_b])
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// C4.4: resend ditolak untuk staf nonaktif, voucher 'used', dan setelah 16:00 WIB.
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_c4_4_resend_validation_rules() -> Result<(), Box<dyn std::error::Error>> {
    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let today = Utc::now().date_naive();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();

    // Buat tenant & cashier untuk keperluan data valid voucher 'used'
    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'K4', 'Owner 4', 'BCA', '444', true) RETURNING id"
    )
    .bind(format!("Stan Tes 4 {}", uid))
    .fetch_one(&pool)
    .await?;

    let cashier_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (username, display_name, password_hash, role, tenant_id) VALUES ($1, 'Kasir 4', 'dummy', 'tenant', $2) RETURNING id"
    )
    .bind(format!("cashier_4_{}", uid))
    .bind(tenant_id)
    .fetch_one(&pool)
    .await?;

    // 4a. Staf nonaktif
    let staff_nonactive: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'Nonaktif', $2, 'IT', false) RETURNING id"
    )
    .bind(format!("T4A-{}", uid))
    .bind(format!("nonactive_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let hash_4a = crypto::hash_token(&format!("t4a_{}", uid));
    let short_4a = crypto::hash_token(&format!("t4a_sc_{}", uid));
    let v_na: i64 = sqlx::query_scalar(r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status)
        VALUES ($1, $2, 5000, $3, $4, now(), now() + interval '1 hour', 'issued')
        RETURNING id
    "#)
    .bind(staff_nonactive)
    .bind(today)
    .bind(&hash_4a)
    .bind(&short_4a)
    .fetch_one(&pool)
    .await?;

    let time_10_wib = today
        .and_hms_opt(10, 0, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();
    let time_17_wib = today
        .and_hms_opt(17, 0, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();

    // Nonaktif harus ditolak sebelum cek kedaluwarsa â€” simulasikan 10:00 WIB dan 17:00 WIB
    let res_na_10 = resend_single_voucher_at(&pool, &cfg, staff_nonactive, time_10_wib).await;
    assert!(
        res_na_10.is_err(),
        "Resend harus ditolak untuk staf nonaktif pada 10:00 WIB"
    );
    assert!(res_na_10.unwrap_err().contains("nonaktif"));

    let res_na_17 = resend_single_voucher_at(&pool, &cfg, staff_nonactive, time_17_wib).await;
    assert!(
        res_na_17.is_err(),
        "Resend harus ditolak untuk staf nonaktif meski sudah 17:00 WIB"
    );
    assert!(res_na_17.unwrap_err().contains("nonaktif"));

    // 4b. Voucher berstatus 'used' (harus mengisi used_at, used_by_tenant_id, scanned_by_user_id sesuai constraint)
    let staff_used: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'Used', $2, 'IT', true) RETURNING id"
    )
    .bind(format!("T4B-{}", uid))
    .bind(format!("used_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let hash_4b = crypto::hash_token(&format!("t4b_{}", uid));
    let short_4b = crypto::hash_token(&format!("t4b_sc_{}", uid));
    let v_used: i64 = sqlx::query_scalar(r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status, used_at, used_by_tenant_id, scanned_by_user_id)
        VALUES ($1, $2, 5000, $3, $4, now(), now() + interval '1 hour', 'used', now(), $5, $6)
        RETURNING id
    "#)
    .bind(staff_used)
    .bind(today)
    .bind(&hash_4b)
    .bind(&short_4b)
    .bind(tenant_id)
    .bind(cashier_id)
    .fetch_one(&pool)
    .await?;

    let res_used = resend_single_voucher_at(&pool, &cfg, staff_used, time_10_wib).await;
    assert!(
        res_used.is_err(),
        "Resend harus ditolak jika voucher sudah status 'used' pada 10:00 WIB"
    );
    assert!(res_used.unwrap_err().contains("used"));

    // 4c. Setelah 16:00 WIB
    let staff_active: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'Active', $2, 'IT', true) RETURNING id"
    )
    .bind(format!("T4C-{}", uid))
    .bind(format!("active_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let hash_4c = crypto::hash_token(&format!("t4c_{}", uid));
    let short_4c = crypto::hash_token(&format!("t4c_sc_{}", uid));
    let v_active: i64 = sqlx::query_scalar(r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status)
        VALUES ($1, $2, 5000, $3, $4, now(), now() + interval '1 hour', 'issued')
        RETURNING id
    "#)
    .bind(staff_active)
    .bind(today)
    .bind(&hash_4c)
    .bind(&short_4c)
    .fetch_one(&pool)
    .await?;

    // Simulasikan waktu saat ini adalah pukul 17:00 WIB (setelah 16:00 WIB)
    let res_after_16 = resend_single_voucher_at(&pool, &cfg, staff_active, time_17_wib).await;
    assert!(
        res_after_16.is_err(),
        "Resend harus ditolak setelah pukul 16:00 WIB"
    );
    assert!(res_after_16.unwrap_err().contains("16:00"));

    // Cleanup
    let _ = sqlx::query("DELETE FROM vouchers WHERE id = ANY($1)")
        .bind(&[v_na, v_used, v_active])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(cashier_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = ANY($1)")
        .bind(&[staff_nonactive, staff_used, staff_active])
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// C4.5: claim_payout sebelum 16:00 WIB pada hari ini -> ditolak;
//       setelah 16:00 -> berhasil; tanggal kemarin kapan saja -> berhasil;
//       tanggal masa depan -> ditolak.
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_c4_5_claim_payout_cutoff_rules() -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = Utc::now().with_timezone(&wib).date_naive();
    let yesterday = today - chrono::Duration::days(1);
    let tomorrow = today + chrono::Duration::days(1);

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'K5', 'Owner 5', 'BCA', '555', true) RETURNING id"
    )
    .bind(format!("Stan Tes 5 {}", uid))
    .fetch_one(&pool)
    .await?;

    let cashier_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (username, display_name, password_hash, role, tenant_id) VALUES ($1, 'Kasir 5', 'dummy', 'tenant', $2) RETURNING id"
    )
    .bind(format!("cashier_5_{}", uid))
    .bind(tenant_id)
    .fetch_one(&pool)
    .await?;

    let finance_user_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO users (microsoft_oid, display_name, role)
        VALUES (gen_random_uuid(), 'Finance 5', 'finance')
        RETURNING id
    "#,
    )
    .fetch_one(&pool)
    .await?;

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'Staff 5', $2, 'IT', true) RETURNING id"
    )
    .bind(format!("T5-{}", uid))
    .bind(format!("staff5_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    // Voucher digunakan kemarin (valid_until > valid_from)
    let v_yesterday: i64 = sqlx::query_scalar(r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status, used_by_tenant_id, scanned_by_user_id, used_at)
        VALUES ($1, $2, 5000, '\x11', '\x12', now() - interval '2 days', now() - interval '1 day', 'used', $3, $4, now() - interval '1 day')
        RETURNING id
    "#)
    .bind(staff_id)
    .bind(yesterday)
    .bind(tenant_id)
    .bind(cashier_id)
    .fetch_one(&pool)
    .await?;

    // Voucher digunakan hari ini (valid_until > valid_from)
    let v_today: i64 = sqlx::query_scalar(r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status, used_by_tenant_id, scanned_by_user_id, used_at)
        VALUES ($1, $2, 5000, '\x13', '\x14', now() - interval '1 hour', now() + interval '5 hours', 'used', $3, $4, now())
        RETURNING id
    "#)
    .bind(staff_id)
    .bind(today)
    .bind(tenant_id)
    .bind(cashier_id)
    .fetch_one(&pool)
    .await?;

    // 5a: Hari ini sebelum 16:00 WIB (misal 14:00) -> DITOLAK
    let now_14_00 = today
        .and_hms_opt(14, 0, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();
    let err_before = claim_payout(&pool, tenant_id, today, finance_user_id, now_14_00).await;
    match err_before {
        Err(ClaimError::BeforeCutoff) => {}
        other => panic!("Harus ditolak dengan BeforeCutoff, tapi hasil: {:?}", other),
    }

    // 5b: Tanggal masa depan -> DITOLAK
    let now_17_00 = today
        .and_hms_opt(17, 0, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();
    let err_future = claim_payout(&pool, tenant_id, tomorrow, finance_user_id, now_17_00).await;
    match err_future {
        Err(ClaimError::FutureDate) => {}
        other => panic!("Harus ditolak dengan FutureDate, tapi hasil: {:?}", other),
    }

    // 5c: Tanggal kemarin kapan saja (misal jam 10:00 pagi) -> BERHASIL
    let now_10_00 = today
        .and_hms_opt(10, 0, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();
    let ok_yesterday = claim_payout(&pool, tenant_id, yesterday, finance_user_id, now_10_00).await;
    assert!(
        ok_yesterday.is_ok(),
        "Pencairan kemarin harus berhasil: {:?}",
        ok_yesterday.err()
    );

    // Model baru: hanya boleh ada satu payout pending per tenant. Batalkan payout
    // pending kemarin agar klaim tanggal berikutnya bisa diuji.
    sqlx::query(
        "UPDATE payouts SET status = 'cancelled'::payout_status, cancelled_reason = 'uji cutoff' WHERE tenant_id = $1 AND status = 'pending'",
    )
    .bind(tenant_id)
    .execute(&pool)
    .await?;

    // 5d: Hari ini setelah 16:00 WIB (misal 17:00) -> BERHASIL
    let ok_today = claim_payout(&pool, tenant_id, today, finance_user_id, now_17_00).await;
    assert!(
        ok_today.is_ok(),
        "Pencairan hari ini setelah 16:00 harus berhasil: {:?}",
        ok_today.err()
    );

    // Cleanup
    let _ = sqlx::query("DELETE FROM vouchers WHERE id = ANY($1)")
        .bind(&[v_yesterday, v_today])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind(&[cashier_id, finance_user_id])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// C4.6: Dua claim_payout bersamaan (tokio::join!) untuk stan+tanggal yang sama
//       -> tepat satu sukses, satu ditolak; hanya ada 1 baris payouts & settlements.
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_c4_6_concurrent_claim_race_condition() -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let yesterday = Utc::now().with_timezone(&wib).date_naive() - chrono::Duration::days(1);
    let now_wib = Utc::now().with_timezone(&wib);

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'K6', 'Owner 6', 'BCA', '666', true) RETURNING id"
    )
    .bind(format!("Stan Tes 6 {}", uid))
    .fetch_one(&pool)
    .await?;

    let cashier_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (username, display_name, password_hash, role, tenant_id) VALUES ($1, 'Kasir 6', 'dummy', 'tenant', $2) RETURNING id"
    )
    .bind(format!("cashier_6_{}", uid))
    .bind(tenant_id)
    .fetch_one(&pool)
    .await?;

    let finance_user_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO users (microsoft_oid, display_name, role)
        VALUES (gen_random_uuid(), 'Finance 6', 'finance')
        RETURNING id
    "#,
    )
    .fetch_one(&pool)
    .await?;

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'Staff 6', $2, 'IT', true) RETURNING id"
    )
    .bind(format!("T6-{}", uid))
    .bind(format!("staff6_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let v_id: i64 = sqlx::query_scalar(r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status, used_by_tenant_id, scanned_by_user_id, used_at)
        VALUES ($1, $2, 5000, '\x21', '\x22', now() - interval '2 days', now() - interval '1 day', 'used', $3, $4, now() - interval '1 day')
        RETURNING id
    "#)
    .bind(staff_id)
    .bind(yesterday)
    .bind(tenant_id)
    .bind(cashier_id)
    .fetch_one(&pool)
    .await?;

    // Jalankan 2 klaim konkuren via tokio::join!
    let (res1, res2) = tokio::join!(
        claim_payout(&pool, tenant_id, yesterday, finance_user_id, now_wib),
        claim_payout(&pool, tenant_id, yesterday, finance_user_id, now_wib)
    );

    let is_one_ok = (res1.is_ok() && res2.is_err()) || (res1.is_err() && res2.is_ok());
    assert!(
        is_one_ok,
        "Tepat satu klaim harus sukses dan satu klaim harus gagal. res1: {:?}, res2: {:?}",
        res1, res2
    );

    // Pastikan hanya ada tepat 1 baris payouts dan 1 baris settlements di DB
    let count_payouts: i64 =
        sqlx::query_scalar("SELECT count(*) FROM payouts WHERE tenant_id = $1")
            .bind(tenant_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(count_payouts, 1, "Harus tepat ada 1 baris di tabel payouts");

    let count_settlements: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM settlements WHERE tenant_id = $1 AND business_date = $2",
    )
    .bind(tenant_id)
    .bind(yesterday)
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        count_settlements, 1,
        "Harus tepat ada 1 baris di tabel settlements"
    );

    // Cleanup
    let _ = sqlx::query("DELETE FROM vouchers WHERE id = $1")
        .bind(v_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind(&[cashier_id, finance_user_id])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// C4.7: receipt_no berformat KW-YYYYMMDD-XXX (tanggal hari ini WIB); input "2026-1-5" ditolak.
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_c4_7_receipt_no_format_and_strict_date_parsing(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let now_wib = Utc::now().with_timezone(&wib);

    // 1. Validasi penolakan format tidak baku (misal "2026-1-5")
    let invalid_parsed = parse_strict_date("2026-1-5");
    match invalid_parsed {
        Err(ClaimError::InvalidDate(_)) => {}
        other => panic!(
            "Input '2026-1-5' harus ditolak dengan InvalidDate, namun hasil: {:?}",
            other
        ),
    }

    // 2. Format baku YYYY-MM-DD diterima
    let valid_date_str = "2026-01-05";
    let claim_date = parse_strict_date(valid_date_str)?;
    assert_eq!(claim_date, NaiveDate::from_ymd_opt(2026, 1, 5).unwrap());

    // 3. Verifikasi receipt_no berformat KW-YYYYMMDD-XXX (tanggal hari ini WIB)
    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'K7', 'Owner 7', 'BCA', '777', true) RETURNING id"
    )
    .bind(format!("Stan Tes 7 {}", uid))
    .fetch_one(&pool)
    .await?;

    let cashier_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (username, display_name, password_hash, role, tenant_id) VALUES ($1, 'Kasir 7', 'dummy', 'tenant', $2) RETURNING id"
    )
    .bind(format!("cashier_7_{}", uid))
    .bind(tenant_id)
    .fetch_one(&pool)
    .await?;

    let finance_user_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO users (microsoft_oid, display_name, role)
        VALUES (gen_random_uuid(), 'Finance 7', 'finance')
        RETURNING id
    "#,
    )
    .fetch_one(&pool)
    .await?;

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'Staff 7', $2, 'IT', true) RETURNING id"
    )
    .bind(format!("T7-{}", uid))
    .bind(format!("staff7_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let v_id: i64 = sqlx::query_scalar(r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status, used_by_tenant_id, scanned_by_user_id, used_at)
        VALUES ($1, $2, 5000, '\x31', '\x32', now() - interval '2 days', now() + interval '5 days', 'used', $3, $4, now())
        RETURNING id
    "#)
    .bind(staff_id)
    .bind(claim_date)
    .bind(tenant_id)
    .bind(cashier_id)
    .fetch_one(&pool)
    .await?;

    let claim_res = claim_payout(&pool, tenant_id, claim_date, finance_user_id, now_wib).await?;

    // Nomor kuitansi TIDAK lagi diterbitkan saat klaim; baru terbit saat konfirmasi tenant.
    assert!(
        claim_res.receipt_no.is_none(),
        "Payout pending tidak boleh memiliki receipt_no; nomor baru terbit saat konfirmasi"
    );
    let stored_receipt: Option<String> =
        sqlx::query_scalar("SELECT receipt_no FROM payouts WHERE id = $1")
            .bind(claim_res.payout_id)
            .fetch_one(&pool)
            .await?;
    assert!(
        stored_receipt.is_none(),
        "payouts.receipt_no harus NULL selama pending"
    );

    let payout_status: String =
        sqlx::query_scalar("SELECT status::text FROM payouts WHERE id = $1")
            .bind(claim_res.payout_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        payout_status, "pending",
        "Payout hasil klaim harus berstatus pending"
    );

    let settlement_status: String =
        sqlx::query_scalar("SELECT status::text FROM settlements WHERE id = $1")
            .bind(claim_res.settlement_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        settlement_status, "ready",
        "Settlement belum boleh paid sebelum payout dikonfirmasi"
    );

    // Cleanup
    let _ = sqlx::query("DELETE FROM vouchers WHERE id = $1")
        .bind(v_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind(&[cashier_id, finance_user_id])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// C4.8: Voucher yang di-scan setelah settlement dibuat tidak ikut dihitung ulang
//       (settlement_id IS NULL).
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_c4_8_vouchers_scanned_after_settlement_excluded(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let yesterday = Utc::now().with_timezone(&wib).date_naive() - chrono::Duration::days(1);
    let now_wib = Utc::now().with_timezone(&wib);

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'K8', 'Owner 8', 'BCA', '888', true) RETURNING id"
    )
    .bind(format!("Stan Tes 8 {}", uid))
    .fetch_one(&pool)
    .await?;

    let cashier_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (username, display_name, password_hash, role, tenant_id) VALUES ($1, 'Kasir 8', 'dummy', 'tenant', $2) RETURNING id"
    )
    .bind(format!("cashier_8_{}", uid))
    .bind(tenant_id)
    .fetch_one(&pool)
    .await?;

    let finance_user_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO users (microsoft_oid, display_name, role)
        VALUES (gen_random_uuid(), 'Finance 8', 'finance')
        RETURNING id
    "#,
    )
    .fetch_one(&pool)
    .await?;

    let staff_id_1: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'Staff 8A', $2, 'IT', true) RETURNING id"
    )
    .bind(format!("T8A-{}", uid))
    .bind(format!("staff8a_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let staff_id_2: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'Staff 8B', $2, 'IT', true) RETURNING id"
    )
    .bind(format!("T8B-{}", uid))
    .bind(format!("staff8b_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let hash_8a = crypto::hash_token(&format!("t8a_{}", uid));
    let short_8a = crypto::hash_token(&format!("t8a_sc_{}", uid));
    // Voucher 1 dicairkan
    let v1: i64 = sqlx::query_scalar(r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status, used_by_tenant_id, scanned_by_user_id, used_at)
        VALUES ($1, $2, 5000, $3, $4, now() - interval '2 days', now() - interval '1 day', 'used', $5, $6, now() - interval '1 day')
        RETURNING id
    "#)
    .bind(staff_id_1)
    .bind(yesterday)
    .bind(&hash_8a)
    .bind(&short_8a)
    .bind(tenant_id)
    .bind(cashier_id)
    .fetch_one(&pool)
    .await?;

    let claim1 = claim_payout(&pool, tenant_id, yesterday, finance_user_id, now_wib).await?;
    assert_eq!(claim1.count, 1);
    assert_eq!(claim1.amount, 5000);

    let hash_8b = crypto::hash_token(&format!("t8b_{}", uid));
    let short_8b = crypto::hash_token(&format!("t8b_sc_{}", uid));
    // Voucher 2 di-scan sesudah settlement dibuat (staf berbeda pada tanggal yang sama)
    let v2: i64 = sqlx::query_scalar(r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status, used_by_tenant_id, scanned_by_user_id, used_at, settlement_id)
        VALUES ($1, $2, 5000, $3, $4, now() - interval '2 days', now() - interval '1 day', 'used', $5, $6, now() - interval '1 day', NULL)
        RETURNING id
    "#)
    .bind(staff_id_2)
    .bind(yesterday)
    .bind(&hash_8b)
    .bind(&short_8b)
    .bind(tenant_id)
    .bind(cashier_id)
    .fetch_one(&pool)
    .await?;

    // Klaim kedua pada tanggal yang sama harus ditolak dengan Conflict: settlement
    // masih 'ready' tetapi sudah terhubung ke payout pending (belum paid).
    let claim2 = claim_payout(&pool, tenant_id, yesterday, finance_user_id, now_wib).await;
    match claim2 {
        Err(ClaimError::Conflict(_)) => {}
        other => panic!(
            "Klaim susulan harus ditolak dengan Conflict, namun hasil: {:?}",
            other
        ),
    }

    // Pastikan voucher 2 tetap memiliki settlement_id NULL (tidak ikut termakan/tertimpa)
    let v2_settlement_id: Option<i64> =
        sqlx::query_scalar("SELECT settlement_id FROM vouchers WHERE id = $1")
            .bind(v2)
            .fetch_one(&pool)
            .await?;
    assert!(
        v2_settlement_id.is_none(),
        "Voucher susulan harus tetap memiliki settlement_id NULL"
    );

    // Cleanup
    let _ = sqlx::query("DELETE FROM vouchers WHERE id = ANY($1)")
        .bind(&[v1, v2])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind(&[cashier_id, finance_user_id])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = ANY($1)")
        .bind(&[staff_id_1, staff_id_2])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Tahap A Catatan 2(b) & 2(c): Penggabungan transaksional memindahkan relasi
// staff.employee_id & vouchers.employee_id, serta idempotensi import ulang.
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_employee_merge_moves_staff_and_vouchers_and_idempotent(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let keep_key = format!("NIDN-KEEP-{}", uid);
    let dup_key = format!("dup-slug-{}", uid);

    let keep_id: i64 = sqlx::query_scalar(r#"
        INSERT INTO employees (source_key, nama_lengkap, nama_ternormalisasi, kategori, fakultas, prodi, nidn)
        VALUES ($1, 'Budi Gabung, M.Kom', 'budi gabung', 'dosen_tetap', 'Fakultas Sains dan Teknologi', 'S1 Informatika', $1)
        RETURNING id
    "#)
    .bind(&keep_key)
    .fetch_one(&pool)
    .await?;

    let dup_id: i64 = sqlx::query_scalar(r#"
        INSERT INTO employees (source_key, nama_lengkap, nama_ternormalisasi, kategori, fakultas, prodi)
        VALUES ($1, 'Budi Gabung', 'budi gabung', 'dosen_tidak_tetap', 'Fakultas Sains dan Teknologi', 'S1 Informatika')
        RETURNING id
    "#)
    .bind(&dup_key)
    .fetch_one(&pool)
    .await?;

    let staff_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO staff (nip, name, email, unit, is_active, employee_id)
        VALUES ($1, 'Budi Gabung', $2, 'Informatika', true, $3)
        RETURNING id
    "#,
    )
    .bind(format!("NIP-{}", uid))
    .bind(format!("budi_merge_{}@upitra.ac.id", uid))
    .bind(dup_id)
    .fetch_one(&pool)
    .await?;

    let v_date = NaiveDate::from_ymd_opt(2031, 5, 1).unwrap();
    let voucher_id: i64 = sqlx::query_scalar(r#"
        INSERT INTO vouchers (staff_id, employee_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status)
        VALUES ($1, $2, $3, 5000, $4, $5, now(), now() + interval '6 hours', 'issued')
        RETURNING id
    "#)
    .bind(staff_id)
    .bind(dup_id)
    .bind(v_date)
    .bind(crypto::hash_token(&format!("m_tok_{}", uid)))
    .bind(crypto::hash_token(&format!("m_sc_{}", uid)))
    .fetch_one(&pool)
    .await?;

    // Jalankan penggabungan transaksional
    voucher_kantin_backend::employee_importer::merge_employee_records(&pool, keep_id, dup_id)
        .await?;

    let staff_emp: Option<i64> = sqlx::query_scalar("SELECT employee_id FROM staff WHERE id = $1")
        .bind(staff_id)
        .fetch_one(&pool)
        .await?;
    let voucher_emp: Option<i64> =
        sqlx::query_scalar("SELECT employee_id FROM vouchers WHERE id = $1")
            .bind(voucher_id)
            .fetch_one(&pool)
            .await?;
    let dup_exists: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM employees WHERE id = $1")
        .bind(dup_id)
        .fetch_one(&pool)
        .await?;

    assert_eq!(
        staff_emp,
        Some(keep_id),
        "staff.employee_id harus pindah ke keep_id"
    );
    assert_eq!(
        voucher_emp,
        Some(keep_id),
        "vouchers.employee_id harus pindah ke keep_id"
    );
    assert_eq!(
        dup_exists, 0,
        "record duplikat harus terhapus setelah relasi dipindah"
    );

    // 2(c): Uji idempotensi upsert_employees (import 2x, jumlah record tetap)
    use voucher_kantin_backend::employee_importer::{
        upsert_employees, EmployeeRecord, ImportReport,
    };
    let idem_key = format!("IDEM-{}", uid);
    let recs = vec![EmployeeRecord {
        source_key: idem_key.clone(),
        nama_lengkap: format!("Dosen Idem {}", uid),
        nama_ternormalisasi: format!("dosen idem {}", uid),
        kategori: "dosen_tetap".to_string(),
        unit_kerja: String::new(),
        fakultas: "Fakultas Sains dan Teknologi".to_string(),
        prodi: "S1 Informatika".to_string(),
        jabatan_fungsional: "Lektor".to_string(),
        jabatan_struktural: String::new(),
        nidn: Some(idem_key.clone()),
        email: None,
        is_active: true,
        nidn_pinjam: false,
        perlu_tinjauan: false,
        catatan_status: "FT".to_string(),
        sheet_sumber: "Test".to_string(),
    }];
    let mut r1 = ImportReport::default();
    upsert_employees(&pool, recs.clone(), &mut r1).await?;
    let cnt1: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM employees WHERE source_key = $1")
        .bind(&idem_key)
        .fetch_one(&pool)
        .await?;

    let mut r2 = ImportReport::default();
    upsert_employees(&pool, recs, &mut r2).await?;
    let cnt2: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM employees WHERE source_key = $1")
        .bind(&idem_key)
        .fetch_one(&pool)
        .await?;

    assert_eq!(cnt1, 1);
    assert_eq!(cnt2, 1, "Import ulang harus tetap idempotent (1 record)");

    // Cleanup
    let _ = sqlx::query("DELETE FROM employees WHERE source_key = $1")
        .bind(&idem_key)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM vouchers WHERE id = $1")
        .bind(voucher_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM employees WHERE id = $1")
        .bind(keep_id)
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Tahap B: PATCH employee (kategori, nidn_pinjam, perlu_tinjauan, catatan) + audit_log
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_employee_patch_updates_fields_and_writes_audit_log(
) -> Result<(), Box<dyn std::error::Error>> {
    use voucher_kantin_backend::models::EmployeePatchInput;

    let (pool, _cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let emp = db::create_employee(
        &pool,
        &voucher_kantin_backend::models::EmployeeCreateInput {
            nama_lengkap: format!("Uji Patch {}", uid),
            kategori: "dosen_tetap".to_string(),
            unit_kerja: String::new(),
            fakultas: "FST".to_string(),
            prodi: "S1 Informatika".to_string(),
            jabatan_fungsional: "Lektor".to_string(),
            jabatan_struktural: String::new(),
            nidn: Some(format!("99{}", uid % 10_000_000)),
            email: None,
            is_active: true,
            nidn_pinjam: false,
            perlu_tinjauan: true,
            catatan_status: "msh butuh".to_string(),
        },
    )
    .await?;

    let patch = EmployeePatchInput {
        is_active: Some(false),
        kategori: Some("dosen_tidak_tetap".to_string()),
        nidn_pinjam: Some(true),
        perlu_tinjauan: Some(false),
        catatan_status: Some("Sudah dikonfirmasi kepegawaian".to_string()),
        nama_lengkap: None,
        unit_kerja: None,
        fakultas: None,
        prodi: None,
        jabatan_fungsional: None,
        jabatan_struktural: None,
        nidn: None,
        email: None,
        reason: Some("Konfirmasi status".to_string()),
    };

    let (before, after) = db::patch_employee(&pool, emp.id, &patch)
        .await?
        .expect("pegawai harus ada");

    assert!(before.is_active);
    assert!(!after.is_active);
    assert_eq!(after.kategori, "dosen_tidak_tetap");
    assert!(after.nidn_pinjam);
    assert!(!after.perlu_tinjauan);
    assert_eq!(after.catatan_status, "Sudah dikonfirmasi kepegawaian");

    let audit_id = db::write_audit_log(
        &pool,
        None,
        "EMPLOYEE_UPDATED",
        None,
        serde_json::json!({ "employee_id": emp.id }),
        Some("Konfirmasi status"),
        Some("127.0.0.1"),
    )
    .await?;
    assert!(audit_id > 0);

    // Cleanup
    let _ = sqlx::query("DELETE FROM audit_log WHERE id = $1")
        .bind(audit_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM employees WHERE id = $1")
        .bind(emp.id)
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Tahap B HTTP End-to-End: Auth 401, POST /api/employees, PATCH /api/employees/:id
// + audit_log user_id tercatat, filter query, summary perlu_tinjauan, & validasi
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_employee_http_endpoints_and_audit() -> Result<(), Box<dyn std::error::Error>> {
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::employees::employee_router;
    use voucher_kantin_backend::AppState;

    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let admin_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'dummy', 'Admin Test HTTP', true) RETURNING id"
    )
    .bind(format!("admin_http_{}", uid))
    .fetch_one(&pool)
    .await?;

    let state = std::sync::Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(8, 60),
        rate_limiter_short_code: RateLimiter::new(10, 60),
        rate_limiter_pair: RateLimiter::new(8, 60),
        rate_limiter_login: RateLimiter::new(5, 60),
    });

    let app = employee_router(state.clone()).with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base = format!("http://{}", addr);
    let client = reqwest::Client::new();

    // 1. Tanpa cookie -> 401 Unauthorized (admin-only)
    let unauth = client.get(format!("{}/api/employees", base)).send().await?;
    assert_eq!(unauth.status(), reqwest::StatusCode::UNAUTHORIZED);

    // Buat cookie admin_sess yang sah
    let exp = Utc::now().timestamp() + 3600;
    let sess_cookie = crypto::encode_admin_session(
        &cfg.qr_key,
        &crypto::AdminSession {
            user_id: admin_user_id,
            display_name: "Admin Test HTTP".to_string(),
            role: "admin".to_string(),
            session_version: 1,
        },
        exp,
    );
    let cookie_hdr = format!("admin_sess={}", sess_cookie);

    // 2. Validasi server-side: kategori invalid -> 400 dengan pesan Indonesia
    let bad_resp = client
        .post(format!("{}/api/employees", base))
        .header("Cookie", &cookie_hdr)
        .json(&serde_json::json!({
            "nama_lengkap": "Uji Error",
            "kategori": "invalid_enum",
            "fakultas": "BAUK"
        }))
        .send()
        .await?;
    assert_eq!(bad_resp.status(), reqwest::StatusCode::BAD_REQUEST);
    let bad_json: serde_json::Value = bad_resp.json().await?;
    assert!(bad_json["error"]
        .as_str()
        .unwrap()
        .contains("Kategori tidak valid"));

    // 3. POST /api/employees -> 201 Created (tendik BAUK harus mengisi unit_kerja='BAUK' & fakultas='')
    let create_resp = client
        .post(format!("{}/api/employees", base))
        .header("Cookie", &cookie_hdr)
        .json(&serde_json::json!({
            "nama_lengkap": format!("Siti Tendik HTTP {}", uid),
            "kategori": "tendik",
            "fakultas": "BAUK",
            "jabatan_struktural": "Staf Keuangan",
            "nidn": format!("TND{}", uid % 1_000_000),
            "email": format!("siti.http.{}@upitra.ac.id", uid),
            "is_active": true,
            "perlu_tinjauan": true,
            "catatan_status": "Baru masuk"
        }))
        .send()
        .await?;
    assert_eq!(create_resp.status(), reqwest::StatusCode::CREATED);
    let create_json: serde_json::Value = create_resp.json().await?;
    assert_eq!(create_json["employee"]["unit_kerja"], "BAUK");
    assert_eq!(create_json["employee"]["fakultas"], "");
    let emp_id = create_json["employee"]["id"].as_i64().unwrap();

    // 4. PATCH /api/employees/:id -> ubah is_active, kategori, nidn_pinjam, perlu_tinjauan, catatan_status
    let patch_resp = client
        .patch(format!("{}/api/employees/{}", base, emp_id))
        .header("Cookie", &cookie_hdr)
        .json(&serde_json::json!({
            "is_active": false,
            "kategori": "dosen_tidak_tetap",
            "nidn_pinjam": true,
            "perlu_tinjauan": false,
            "catatan_status": "Dikonfirmasi oleh kepegawaian",
            "reason": "Hasil konfirmasi HR"
        }))
        .send()
        .await?;
    assert_eq!(patch_resp.status(), reqwest::StatusCode::OK);
    let patch_json: serde_json::Value = patch_resp.json().await?;
    assert_eq!(patch_json["employee"]["is_active"], false);
    assert_eq!(patch_json["employee"]["kategori"], "dosen_tidak_tetap");
    assert_eq!(patch_json["employee"]["nidn_pinjam"], true);
    assert_eq!(patch_json["employee"]["perlu_tinjauan"], false);
    assert_eq!(
        patch_json["employee"]["catatan_status"],
        "Dikonfirmasi oleh kepegawaian"
    );

    // 5. Verifikasi audit_log mencatat user_id pengubah + action EMPLOYEE_UPDATED
    let audit_row: (Option<i64>, String, Option<String>) = sqlx::query_as(
        "SELECT user_id, action, reason FROM audit_log WHERE action = 'EMPLOYEE_UPDATED' AND (detail->>'employee_id')::bigint = $1 ORDER BY id DESC LIMIT 1"
    )
    .bind(emp_id)
    .fetch_one(&pool)
    .await?;
    assert_eq!(audit_row.0, Some(admin_user_id));
    assert_eq!(audit_row.1, "EMPLOYEE_UPDATED");
    assert_eq!(audit_row.2.as_deref(), Some("Hasil konfirmasi HR"));

    // 6. GET /api/employees?nidn_pinjam=true&perlu_tinjauan=false&has_email=true & GET /api/employees/summary & /filters
    let list_resp = client
        .get(format!(
            "{}/api/employees?active_only=false&nidn_pinjam=true&perlu_tinjauan=false&has_email=true&q={}",
            base, uid
        ))
        .header("Cookie", &cookie_hdr)
        .send()
        .await?;
    assert_eq!(list_resp.status(), reqwest::StatusCode::OK);
    let list_json: serde_json::Value = list_resp.json().await?;
    assert_eq!(list_json["total"], 1);
    assert!(list_json["employees"][0].get("email").is_some());
    assert!(list_json["employees"][0]
        .get("jabatan_fungsional")
        .is_some());
    assert!(list_json["employees"][0]
        .get("jabatan_struktural")
        .is_some());

    let no_email_resp = client
        .get(format!(
            "{}/api/employees?active_only=false&has_email=false&q={}",
            base, uid
        ))
        .header("Cookie", &cookie_hdr)
        .send()
        .await?;
    assert_eq!(no_email_resp.status(), reqwest::StatusCode::OK);
    let no_email_json: serde_json::Value = no_email_resp.json().await?;
    assert_eq!(no_email_json["total"], 0);

    let sum_resp = client
        .get(format!("{}/api/employees/summary", base))
        .header("Cookie", &cookie_hdr)
        .send()
        .await?;
    assert_eq!(sum_resp.status(), reqwest::StatusCode::OK);
    let sum_json: serde_json::Value = sum_resp.json().await?;
    assert!(sum_json["perlu_tinjauan"].is_i64());
    assert!(sum_json["nidn_pinjam"].is_i64());

    let filters_resp = client
        .get(format!("{}/api/employees/filters", base))
        .header("Cookie", &cookie_hdr)
        .send()
        .await?;
    assert_eq!(filters_resp.status(), reqwest::StatusCode::OK);
    let filters_json: serde_json::Value = filters_resp.json().await?;
    assert!(filters_json["fakultas"].is_array());
    assert!(filters_json["prodi_per_fakultas"].is_object());
    assert!(filters_json["unit_kerja"].is_array());
    let jf_arr = filters_json["jabatan_fungsional"].as_array().unwrap();
    assert!(jf_arr.iter().any(|v| v == "Belum ada"));

    // 6b. Filter ?unit_kerja=BAUK & ?jabatan_fungsional=kosong
    let uk_resp = client
        .get(format!(
            "{}/api/employees?active_only=false&unit_kerja=BAUK&jabatan_fungsional=kosong&q={}",
            base, uid
        ))
        .header("Cookie", &cookie_hdr)
        .send()
        .await?;
    assert_eq!(uk_resp.status(), reqwest::StatusCode::OK);
    let uk_json: serde_json::Value = uk_resp.json().await?;
    assert_eq!(uk_json["total"], 1);
    assert_eq!(uk_json["employees"][0]["unit_kerja"], "BAUK");

    // 7. POST /api/employees/import/preview (CSV) tanpa menyimpan + konfirmasi import (pakai kolom unit_kerja)
    let preview_nidn = format!("PRV{}", uid % 1_000_000);
    let csv_body = format!(
        "nama_lengkap,unit_kerja,fakultas,jabatan,status_aktif,nip_atau_id,email\nPreview Test {},BAUK,,Staf IT,aktif,{},\n",
        uid, preview_nidn
    );
    let boundary = "----VKBoundaryTest123";
    let mp_body = format!(
        "--{b}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"preview.csv\"\r\nContent-Type: text/csv\r\n\r\n{c}\r\n--{b}--\r\n",
        b = boundary,
        c = csv_body
    );

    let prev_resp = client
        .post(format!("{}/api/employees/import/preview", base))
        .header("Cookie", &cookie_hdr)
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={}", boundary),
        )
        .body(mp_body.clone())
        .send()
        .await?;
    assert_eq!(prev_resp.status(), reqwest::StatusCode::OK);
    let prev_json: serde_json::Value = prev_resp.json().await?;
    assert_eq!(prev_json["preview"]["summary"]["will_insert"], 1);
    let exists_after_preview: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM employees WHERE source_key = $1")
            .bind(&preview_nidn)
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        exists_after_preview, 0,
        "Preview TIDAK boleh menyimpan ke database"
    );

    // POST /api/employees/import tanpa confirm -> 400
    let unconf_resp = client
        .post(format!("{}/api/employees/import", base))
        .header("Cookie", &cookie_hdr)
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={}", boundary),
        )
        .body(mp_body.clone())
        .send()
        .await?;
    assert_eq!(unconf_resp.status(), reqwest::StatusCode::BAD_REQUEST);

    // POST /api/employees/import?confirm=true -> 200 & tersimpan
    let conf_resp = client
        .post(format!("{}/api/employees/import?confirm=true", base))
        .header("Cookie", &cookie_hdr)
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={}", boundary),
        )
        .body(mp_body)
        .send()
        .await?;
    assert_eq!(conf_resp.status(), reqwest::StatusCode::OK);
    let inserted_id: i64 = sqlx::query_scalar("SELECT id FROM employees WHERE source_key = $1")
        .bind(&preview_nidn)
        .fetch_one(&pool)
        .await?;

    // 8. POST /api/employees/emails/import: valid + invalid + duplicate + ambiguous
    // Buat 2 kembar tanpa NIDN agar menguji deteksi ambigu
    let twin_name = format!("Kembar Email {}", uid);
    let twin1_id: i64 = sqlx::query_scalar(
        "INSERT INTO employees (source_key, nama_lengkap, nama_ternormalisasi, kategori, fakultas, prodi) VALUES ($1, $2, $3, 'tendik', 'BAUK', '') RETURNING id"
    )
    .bind(format!("tw1-{}", uid))
    .bind(&twin_name)
    .bind(format!("kembar email {}", uid))
    .fetch_one(&pool)
    .await?;
    let twin2_id: i64 = sqlx::query_scalar(
        "INSERT INTO employees (source_key, nama_lengkap, nama_ternormalisasi, kategori, fakultas, prodi) VALUES ($1, $2, $3, 'tendik', 'BAAK', '') RETURNING id"
    )
    .bind(format!("tw2-{}", uid))
    .bind(&twin_name)
    .bind(format!("kembar email {}", uid))
    .fetch_one(&pool)
    .await?;

    let emails_csv = format!(
        "nidn,nama_lengkap,email\n\
         {},,updated.{}@upitra.ac.id\n\
         ,,format-salah\n\
         ,Nama Fiktif {},fiktif@upitra.ac.id\n\
         ,{} ,duplikat.{}@upitra.ac.id\n\
         ,{} ,duplikat.{}@upitra.ac.id\n\
         ,{},kembar.{}@upitra.ac.id\n",
        preview_nidn, uid, uid, twin_name, uid, twin_name, uid, twin_name, uid
    );
    let mp_emails = format!(
        "--{b}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"emails.csv\"\r\nContent-Type: text/csv\r\n\r\n{c}\r\n--{b}--\r\n",
        b = boundary,
        c = emails_csv
    );
    let email_imp_resp = client
        .post(format!("{}/api/employees/emails/import", base))
        .header("Cookie", &cookie_hdr)
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={}", boundary),
        )
        .body(mp_emails)
        .send()
        .await?;
    assert_eq!(email_imp_resp.status(), reqwest::StatusCode::OK);
    let email_json: serde_json::Value = email_imp_resp.json().await?;
    assert_eq!(email_json["report"]["updated_count"], 1);
    assert_eq!(email_json["report"]["error_count"], 2);
    assert_eq!(email_json["report"]["duplicate_count"], 2);
    assert_eq!(email_json["report"]["ambiguous_count"], 1);

    // Pastikan email kembar TIDAK ter-update
    let twin_emails: (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT (SELECT email FROM employees WHERE id = $1), (SELECT email FROM employees WHERE id = $2)"
    )
    .bind(twin1_id)
    .bind(twin2_id)
    .fetch_one(&pool)
    .await?;
    assert!(twin_emails.0.is_none() && twin_emails.1.is_none());

    srv.abort();

    // Cleanup
    let _ = sqlx::query("DELETE FROM audit_log WHERE user_id = $1")
        .bind(admin_user_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM employees WHERE id = ANY($1)")
        .bind(&[emp_id, inserted_id, twin1_id, twin2_id])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(admin_user_id)
        .execute(&pool)
        .await;

    Ok(())
}

// Filter daftar pegawai: default aktif saja, toggle nonaktif, kategori dosen/tendik/staf, search email.
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_employee_list_active_only_category_and_search() -> Result<(), Box<dyn std::error::Error>>
{
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::employees::employee_router;
    use voucher_kantin_backend::AppState;

    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let admin_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'dummy', 'Admin Filter Test', true) RETURNING id"
    )
    .bind(format!("admin_filter_{}", uid))
    .fetch_one(&pool)
    .await?;

    let base_key = format!("test_emp_filter_{}", uid);
    let insert_emp = |label: &'static str,
                      kategori: &'static str,
                      nidn: String,
                      email: String,
                      active: bool| {
        let pool = pool.clone();
        let source_key = format!("{}_{}", base_key, label);
        async move {
            let id: i64 = sqlx::query_scalar(
                "INSERT INTO employees (source_key, nama_lengkap, nama_ternormalisasi, kategori, nidn, email, is_active) VALUES ($1, $2, $3, $4::employee_category, $5, $6, $7) RETURNING id"
            )
            .bind(&source_key)
            .bind(format!("Pegawai {} {}", label, uid))
            .bind(format!("pegawai {} {}", label, uid).to_lowercase())
            .bind(kategori)
            .bind(&nidn)
            .bind(&email)
            .bind(active)
            .fetch_one(&pool)
            .await?;
            Ok::<i64, sqlx::Error>(id)
        }
    };

    let dosen_tetap_id = insert_emp(
        "dosen_tetap",
        "dosen_tetap",
        format!("DSN1{}", uid),
        format!("dsn1.{}@test.local", uid),
        true,
    )
    .await?;
    let dosen_dtt_id = insert_emp(
        "dosen_dtt",
        "dosen_tidak_tetap",
        format!("DSN2{}", uid),
        format!("dsn2.{}@test.local", uid),
        true,
    )
    .await?;
    let tendik_id = insert_emp(
        "tendik",
        "tendik",
        format!("TDK1{}", uid),
        format!("tdk1.{}@test.local", uid),
        true,
    )
    .await?;
    let tendik_inactive_id = insert_emp(
        "tendik_off",
        "tendik",
        format!("TDK2{}", uid),
        format!("tdk2.{}@test.local", uid),
        false,
    )
    .await?;
    let ids = vec![
        dosen_tetap_id,
        dosen_dtt_id,
        tendik_id,
        tendik_inactive_id,
    ];

    let state = std::sync::Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(8, 60),
        rate_limiter_short_code: RateLimiter::new(10, 60),
        rate_limiter_pair: RateLimiter::new(8, 60),
        rate_limiter_login: RateLimiter::new(5, 60),
    });
    let app = employee_router(state.clone()).with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base = format!("http://{}", addr);
    let client = reqwest::Client::new();
    let exp = Utc::now().timestamp() + 3600;
    let sess_cookie = crypto::encode_admin_session(
        &cfg.qr_key,
        &crypto::AdminSession {
            user_id: admin_user_id,
            display_name: "Admin Filter Test".to_string(),
            role: "admin".to_string(),
            session_version: 1,
        },
        exp,
    );
    let cookie_hdr = format!("admin_sess={}", sess_cookie);

    async fn get_employees_json(
        client: &reqwest::Client,
        base: &str,
        cookie_hdr: &str,
        path: &str,
    ) -> Result<serde_json::Value, reqwest::Error> {
        let resp = client
            .get(format!("{}{}", base, path))
            .header("Cookie", cookie_hdr)
            .send()
            .await?;
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        resp.json().await
    }

    let active = get_employees_json(&client, &base, &cookie_hdr, &format!("/api/employees?q={}", uid)).await?;
    assert_eq!(active["total"], 3);
    assert!(active["employees"]
        .as_array()
        .unwrap()
        .iter()
        .all(|e| e["is_active"] == true));

    let all = get_employees_json(&client, &base, &cookie_hdr, &format!("/api/employees?active_only=false&q={}", uid)).await?;
    assert_eq!(all["total"], 4);

    let dosen = get_employees_json(&client, &base, &cookie_hdr, &format!("/api/employees?category=dosen&q={}", uid)).await?;
    assert_eq!(dosen["total"], 2);
    assert!(dosen["employees"].as_array().unwrap().iter().all(|e| {
        let k = e["kategori"].as_str().unwrap_or("");
        k == "dosen_tetap" || k == "dosen_tidak_tetap"
    }));

    let tendik = get_employees_json(&client, &base, &cookie_hdr, &format!("/api/employees?category=tendik&q={}", uid)).await?;
    assert_eq!(tendik["total"], 1);
    assert_eq!(tendik["employees"][0]["id"], tendik_id);

    let staf = get_employees_json(&client, &base, &cookie_hdr, &format!("/api/employees?category=staf&q={}", uid)).await?;
    assert_eq!(staf["total"], 1);
    assert_eq!(staf["employees"][0]["id"], tendik_id);

    let by_email = get_employees_json(&client, &base, &cookie_hdr, &format!("/api/employees?q=tdk1.{}%40test.local", uid)).await?;
    assert_eq!(by_email["total"], 1);
    assert_eq!(by_email["employees"][0]["id"], tendik_id);

    let by_nidn = get_employees_json(&client, &base, &cookie_hdr, &format!("/api/employees?q=DSN1{}", uid)).await?;
    assert_eq!(by_nidn["total"], 1);
    assert_eq!(by_nidn["employees"][0]["id"], dosen_tetap_id);

    let tendik_all = get_employees_json(&client, &base, &cookie_hdr, &format!(
        "/api/employees?active_only=false&category=tendik&q={}",
        uid
    )).await?;
    assert_eq!(tendik_all["total"], 2);

    let bad_category = client
        .get(format!("{}/api/employees?category=honorer", base))
        .header("Cookie", &cookie_hdr)
        .send()
        .await?;
    assert_eq!(bad_category.status(), reqwest::StatusCode::BAD_REQUEST);

    srv.abort();
    let _ = sqlx::query("DELETE FROM employees WHERE source_key LIKE $1")
        .bind(format!("{}%", base_key))
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(admin_user_id)
        .execute(&pool)
        .await;
    let _ = ids;
    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Email Guard A: Migrasi staff.auto_issue idempoten & scheduler scope terisolasi
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_auto_issue_migration_idempotent_and_scheduler_scope(
) -> Result<(), Box<dyn std::error::Error>> {
    let _outbox_guard = OUTBOX_TEST_LOCK.lock().await;
    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    // Hari Rabu bukan libur
    let test_date = NaiveDate::from_ymd_opt(2030, 5, 8).unwrap();

    // 1. Jalankan migrasi 0006 dua kali untuk menguji idempotensi
    db::ensure_outbox_and_auto_issue_migrations(&pool).await?;
    db::ensure_outbox_and_auto_issue_migrations(&pool).await?;

    // 2. Buat employee + staff tertaut employee_id (default auto_issue HARUS false)
    let emp_id: i64 = sqlx::query_scalar(
        "INSERT INTO employees (source_key, nama_lengkap, nama_ternormalisasi, kategori, fakultas, prodi, email) VALUES ($1, $2, $3, 'dosen_tetap', 'FST', 'S1 Informatika', $4) RETURNING id"
    )
    .bind(format!("AUTO-EMP-{}", uid))
    .bind(format!("Dosen Sync {}", uid))
    .bind(format!("dosen sync {}", uid))
    .bind(format!("sync_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let staff_synced: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active, employee_id) VALUES ($1, $2, $3, 'FST', true, $4) RETURNING id"
    )
    .bind(format!("SYNC-{}", uid))
    .bind(format!("Dosen Sync {}", uid))
    .bind(format!("sync_{}@upitra.ac.id", uid))
    .bind(emp_id)
    .fetch_one(&pool)
    .await?;

    // 3. Buat staff dengan auto_issue = true eksplisit (misal staff pilot / legacy)
    let staff_auto: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active, auto_issue) VALUES ($1, $2, $3, 'IT', true, true) RETURNING id"
    )
    .bind(format!("AUTO-{}", uid))
    .bind(format!("Staff Auto {}", uid))
    .bind(format!("auto_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    // 4. Jalankan migrasi ulang -> staff_synced TIDAK BOLEH berubah jadi auto_issue = true
    db::ensure_outbox_and_auto_issue_migrations(&pool).await?;
    let synced_flag: bool = sqlx::query_scalar("SELECT auto_issue FROM staff WHERE id = $1")
        .bind(staff_synced)
        .fetch_one(&pool)
        .await?;
    assert!(
        !synced_flag,
        "Re-run migrasi tidak boleh mengubah auto_issue staff tertaut employees"
    );

    // 5. Jalankan penjadwal otomatis -> hanya staff_auto yang mendapat voucher & outbox
    let summary = run_auto_issue_vouchers(&pool, &cfg, Some(test_date)).await?;
    assert!(summary.issued_count >= 1);

    let v_synced: Option<i64> =
        sqlx::query_scalar("SELECT id FROM vouchers WHERE staff_id = $1 AND voucher_date = $2")
            .bind(staff_synced)
            .bind(test_date)
            .fetch_optional(&pool)
            .await?;
    assert!(
        v_synced.is_none(),
        "Scheduler otomatis DILARANG menerbitkan voucher untuk staff auto_issue=false"
    );

    let v_auto: Option<i64> =
        sqlx::query_scalar("SELECT id FROM vouchers WHERE staff_id = $1 AND voucher_date = $2")
            .bind(staff_auto)
            .bind(test_date)
            .fetch_optional(&pool)
            .await?;
    assert!(
        v_auto.is_some(),
        "Scheduler otomatis harus menerbitkan voucher untuk staff auto_issue=true"
    );

    // Cleanup
    let _ = sqlx::query("DELETE FROM vouchers WHERE voucher_date = $1")
        .bind(test_date)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = ANY($1)")
        .bind(&[staff_synced, staff_auto])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM employees WHERE id = $1")
        .bind(emp_id)
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Email Guard B: GET /api/admin/staff & GET /api/admin/staff/:id/voucher
//                murni read-only (tidak pernah memicu penerbitan atau outbox)
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_get_staff_endpoints_are_strictly_readonly() -> Result<(), Box<dyn std::error::Error>>
{
    use axum::routing::get;
    use axum::{middleware, Router};
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::{admin, auth};
    use voucher_kantin_backend::AppState;

    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let admin_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'dummy', 'Admin RO Test', true) RETURNING id"
    )
    .bind(format!("admin_ro_{}", uid))
    .fetch_one(&pool)
    .await?;

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active, auto_issue) VALUES ($1, $2, $3, 'IT-RO', true, true) RETURNING id"
    )
    .bind(format!("RO-{}", uid))
    .bind(format!("Staff ReadOnly {}", uid))
    .bind(format!("ro_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(8, 60),
        rate_limiter_short_code: RateLimiter::new(10, 60),
        rate_limiter_pair: RateLimiter::new(8, 60),
        rate_limiter_login: RateLimiter::new(5, 60),
    });

    let app = Router::new()
        .route("/api/admin/staff", get(admin::handle_admin_staff_list))
        .route(
            "/api/admin/staff/:id/voucher",
            get(admin::handle_admin_staff_get_voucher),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::admin_auth_middleware,
        ))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let exp = Utc::now().timestamp() + 3600;
    let sess_cookie = crypto::encode_admin_session(
        &cfg.qr_key,
        &crypto::AdminSession {
            user_id: admin_user_id,
            display_name: "Admin RO Test".to_string(),
            role: "admin".to_string(),
            session_version: 1,
        },
        exp,
    );
    let cookie_hdr = format!("admin_sess={}", sess_cookie);
    let client = reqwest::Client::new();

    // Panggil kedua endpoint GET saat staf belum punya voucher hari ini
    let r_list = client
        .get(format!("http://{}/api/admin/staff?q=RO-{}", addr, uid))
        .header("Cookie", &cookie_hdr)
        .send()
        .await?;
    assert_eq!(r_list.status(), reqwest::StatusCode::OK);

    let r_vch = client
        .get(format!(
            "http://{}/api/admin/staff/{}/voucher",
            addr, staff_id
        ))
        .header("Cookie", &cookie_hdr)
        .send()
        .await?;
    assert_eq!(
        r_vch.status(),
        reqwest::StatusCode::NOT_FOUND,
        "GET voucher tidak boleh auto-issue secara diam-diam"
    );

    let voucher_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM vouchers WHERE staff_id = $1")
        .bind(staff_id)
        .fetch_one(&pool)
        .await?;
    let outbox_cnt: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM email_outbox WHERE staff_id = $1")
            .bind(staff_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(voucher_cnt, 0, "GET endpoint tidak boleh membuat voucher");
    assert_eq!(
        outbox_cnt, 0,
        "GET endpoint tidak boleh mengantrekan email_outbox"
    );

    srv.abort();
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(admin_user_id)
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Outbox Concurrency (SKIP LOCKED) & Pemulihan 'sending' yang macet (> 5 menit)
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_outbox_skip_locked_concurrent_claims_and_stale_recovery(
) -> Result<(), Box<dyn std::error::Error>> {
    let _outbox_guard = OUTBOX_TEST_LOCK.lock().await;
    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let _ = sqlx::query(
        "UPDATE email_outbox SET status = 'skipped' WHERE status IN ('pending', 'sending')",
    )
    .execute(&pool)
    .await;

    // 1. Masukkan 1 baris pending, uji klaim paralel dengan FOR UPDATE SKIP LOCKED
    let key1 = format!("skip-locked-1-{}", uid);
    let outbox_id_1: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO email_outbox (to_email, subject, body, body_text, status, provider, idempotency_key)
        VALUES ($1, 'Subjek SKIP LOCKED 1', '<p>ok</p>', 'ok', 'pending', 'dry_run', $2)
        RETURNING id
        "#,
    )
    .bind(format!("skip1_{}@upitra.ac.id", uid))
    .bind(&key1)
    .fetch_one(&pool)
    .await?;

    let (c1, c2) = tokio::join!(
        db::claim_next_outbox_item(&pool),
        db::claim_next_outbox_item(&pool)
    );
    let j1 = c1?;
    let j2 = c2?;
    assert!(
        j1.is_some() ^ j2.is_some(),
        "Tepat 1 worker harus mengklaim item pending"
    );
    let claimed = j1.or(j2).unwrap();
    assert_eq!(claimed.id, outbox_id_1);
    assert_eq!(claimed.attempts, 1);

    // 2. Simulasikan crash saat sending (> 5 menit) -> recover_stale_sending_outbox mengembalikan ke pending
    sqlx::query(
        "UPDATE email_outbox SET sending_started_at = now() - interval '6 minutes' WHERE id = $1",
    )
    .bind(outbox_id_1)
    .execute(&pool)
    .await?;
    let recovered = db::recover_stale_sending_outbox(&pool, 300).await?;
    assert!(
        recovered >= 1,
        "Worker macet > 5 menit harus dipulihkan ke pending"
    );

    // 3. Dua process_outbox_batch paralel memakai CountingProvider -> total send == 1 (anti kirim ganda)
    struct CountingDryRun(Arc<AtomicUsize>);
    impl MailProvider for CountingDryRun {
        fn provider_name(&self) -> &'static str {
            "counting_dry_run"
        }
        fn send<'a>(
            &'a self,
            _payload: &'a MailPayload,
        ) -> Pin<Box<dyn Future<Output = Result<MailSendOutcome, MailSendError>> + Send + 'a>>
        {
            let ctr = self.0.clone();
            Box::pin(async move {
                ctr.fetch_add(1, Ordering::SeqCst);
                Ok(MailSendOutcome {
                    provider: "dry_run".to_string(),
                    graph_request_id: Some("cnt-ok".to_string()),
                    accepted_note: "ok".to_string(),
                })
            })
        }
    }

    let send_counter = Arc::new(AtomicUsize::new(0));
    let p1 = CountingDryRun(send_counter.clone());
    let p2 = CountingDryRun(send_counter.clone());
    let (b1, b2) = tokio::join!(
        process_outbox_batch(&pool, &p1, &cfg, 1, Some(Duration::ZERO)),
        process_outbox_batch(&pool, &p2, &cfg, 1, Some(Duration::ZERO))
    );
    assert!(b1.is_ok() && b2.is_ok());
    assert_eq!(
        send_counter.load(Ordering::SeqCst),
        1,
        "Dua worker paralel tidak boleh mengirim item outbox yang sama lebih dari 1 kali"
    );

    let _ = sqlx::query("DELETE FROM email_outbox WHERE id = $1")
        .bind(outbox_id_1)
        .execute(&pool)
        .await;
    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Outbox Retensi (Approved E): Menghapus body & QR sensitif setelah N hari,
// menjaga metadata & tidak menyentuh email terbaru.
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_outbox_retention_purges_old_sent_bodies() -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let old_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO email_outbox (
            to_email, subject, body, body_text, inline_png_b64, inline_cid,
            status, provider, graph_request_id, idempotency_key, sent_at
        )
        VALUES ($1, 'Subjek Lama', '<p>KODE-RAHASIA-LAMA</p>', 'KODE-RAHASIA-LAMA', 'B64PNG_LAMA', 'voucher-qr',
                'sent', 'graph', 'req-old-123', $2, now() - interval '31 days')
        RETURNING id
        "#,
    )
    .bind(format!("ret_old_{}@upitra.ac.id", uid))
    .bind(format!("ret-old-{}", uid))
    .fetch_one(&pool)
    .await?;

    let fresh_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO email_outbox (
            to_email, subject, body, body_text, inline_png_b64, inline_cid,
            status, provider, graph_request_id, idempotency_key, sent_at
        )
        VALUES ($1, 'Subjek Baru', '<p>KODE-BARU</p>', 'KODE-BARU', 'B64PNG_BARU', 'voucher-qr',
                'sent', 'graph', 'req-new-456', $2, now() - interval '5 days')
        RETURNING id
        "#,
    )
    .bind(format!("ret_new_{}@upitra.ac.id", uid))
    .bind(format!("ret-new-{}", uid))
    .fetch_one(&pool)
    .await?;

    let purged = db::purge_expired_outbox_bodies(&pool, 30).await?;
    assert!(purged >= 1);

    let old_row: (String, String, Option<String>, Option<DateTime<Utc>>, Option<String>) = sqlx::query_as(
        "SELECT body, body_text, inline_png_b64, body_purged_at, graph_request_id FROM email_outbox WHERE id = $1"
    )
    .bind(old_id)
    .fetch_one(&pool)
    .await?;
    assert!(!old_row.0.contains("KODE-RAHASIA-LAMA"));
    assert!(old_row.0.contains("retensi"));
    assert!(old_row.1.contains("retensi"));
    assert!(old_row.2.is_none(), "inline_png_b64 wajib dihapus");
    assert!(old_row.3.is_some(), "body_purged_at harus terisi");
    assert_eq!(
        old_row.4.as_deref(),
        Some("req-old-123"),
        "Metadata audit harus dipertahankan"
    );

    let fresh_row: (Option<String>, Option<DateTime<Utc>>) =
        sqlx::query_as("SELECT inline_png_b64, body_purged_at FROM email_outbox WHERE id = $1")
            .bind(fresh_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(fresh_row.0.as_deref(), Some("B64PNG_BARU"));
    assert!(fresh_row.1.is_none());

    let _ = sqlx::query("DELETE FROM email_outbox WHERE id = ANY($1)")
        .bind(&[old_id, fresh_id])
        .execute(&pool)
        .await;
    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Admin Mail HTTP Endpoints (/api/admin/mail/*): status, test guards (domain,
// checkbox manual, rate limit 5/jam, audit_log), outbox tanpa body, & retry
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_mail_admin_http_endpoints_and_test_email_guards(
) -> Result<(), Box<dyn std::error::Error>> {
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::mail_admin::mail_admin_router;
    use voucher_kantin_backend::AppState;

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    cfg.graph_client_secret = Some("rahasia-super-tidak-boleh-bocor".to_string());
    cfg.mail_test_allowed_domains = vec!["upitra.ac.id".to_string()];

    // Buat admin dengan username berbentuk email agar memprioritaskan alamat admin sendiri
    let admin_email = format!("admin.mail.{}@upitra.ac.id", uid);
    let admin_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'dummy', 'Admin Mail', true) RETURNING id"
    )
    .bind(&admin_email)
    .fetch_one(&pool)
    .await?;

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(8, 60),
        rate_limiter_short_code: RateLimiter::new(10, 60),
        rate_limiter_pair: RateLimiter::new(8, 60),
        rate_limiter_login: RateLimiter::new(5, 60),
    });

    let app = mail_admin_router(state.clone()).with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base = format!("http://{}", addr);
    let client = reqwest::Client::new();

    // 1. Tanpa cookie -> 401
    let r_unauth = client
        .get(format!("{}/api/admin/mail/status", base))
        .send()
        .await?;
    assert_eq!(r_unauth.status(), reqwest::StatusCode::UNAUTHORIZED);

    let exp = Utc::now().timestamp() + 3600;
    let cookie = format!(
        "admin_sess={}",
        crypto::encode_admin_session(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: admin_user_id,
                display_name: "Admin Mail".to_string(),
                role: "admin".to_string(),
                session_version: 1,
            },
            exp,
        )
    );

    // 2. GET /api/admin/mail/status -> tidak bocor secret + memuat disclaimer 202
    let r_status = client
        .get(format!("{}/api/admin/mail/status", base))
        .header("Cookie", &cookie)
        .send()
        .await?;
    assert_eq!(r_status.status(), reqwest::StatusCode::OK);
    let status_txt = r_status.text().await?;
    assert!(!status_txt.contains("rahasia-super-tidak-boleh-bocor"));
    assert!(status_txt.contains("Diterima server email"));

    // 3. POST /api/admin/mail/test: manual ke alamat lain tanpa confirm_manual -> 400
    let r_no_chk = client
        .post(format!("{}/api/admin/mail/test", base))
        .header("Cookie", &cookie)
        .json(&serde_json::json!({
            "to_email": format!("dosen.lain.{}@upitra.ac.id", uid),
            "confirm_manual": false
        }))
        .send()
        .await?;
    assert_eq!(r_no_chk.status(), reqwest::StatusCode::BAD_REQUEST);

    // 4. Domain di luar MAIL_TEST_ALLOWED_DOMAINS -> 403
    let r_bad_dom = client
        .post(format!("{}/api/admin/mail/test", base))
        .header("Cookie", &cookie)
        .json(&serde_json::json!({
            "to_email": "someone@gmail.com",
            "confirm_manual": true
        }))
        .send()
        .await?;
    assert_eq!(r_bad_dom.status(), reqwest::StatusCode::FORBIDDEN);

    // 5. Email milik admin sendiri -> otomatis diizinkan & dicatat di audit_log (5x/jam)
    for i in 0..5 {
        let r_ok = client
            .post(format!("{}/api/admin/mail/test", base))
            .header("Cookie", &cookie)
            .json(&serde_json::json!({}))
            .send()
            .await?;
        assert_eq!(
            r_ok.status(),
            reqwest::StatusCode::OK,
            "Tes email ke-{} harus sukses",
            i + 1
        );
    }

    // Ke-6 dalam 1 jam -> 429 Too Many Requests
    let r_6th = client
        .post(format!("{}/api/admin/mail/test", base))
        .header("Cookie", &cookie)
        .json(&serde_json::json!({}))
        .send()
        .await?;
    assert_eq!(r_6th.status(), reqwest::StatusCode::TOO_MANY_REQUESTS);

    let audit_mail_test_cnt: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_log WHERE user_id = $1 AND action = 'MAIL_TEST'",
    )
    .bind(admin_user_id)
    .fetch_one(&pool)
    .await?;
    assert_eq!(audit_mail_test_cnt, 5);

    // 6. GET /api/admin/mail/outbox tidak mengekspos body/body_text/inline_png_b64 & retry item failed
    let failed_outbox_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO email_outbox (to_email, subject, body, body_text, inline_png_b64, status, provider, last_error, idempotency_key)
        VALUES ($1, 'Voucher Secret Test', '<p>TOPSECRET</p>', 'TOPSECRET', 'B64_SECRET', 'failed', 'dry_run', 'Simulasi gagal', $2)
        RETURNING id
        "#,
    )
    .bind(format!("out_meta_{}@upitra.ac.id", uid))
    .bind(format!("http-outbox-{}", uid))
    .fetch_one(&pool)
    .await?;

    let r_outbox = client
        .get(format!(
            "{}/api/admin/mail/outbox?status=failed&q={}",
            base, uid
        ))
        .header("Cookie", &cookie)
        .send()
        .await?;
    assert_eq!(r_outbox.status(), reqwest::StatusCode::OK);
    let outbox_txt = r_outbox.text().await?;
    assert!(!outbox_txt.contains("TOPSECRET"));
    assert!(!outbox_txt.contains("B64_SECRET"));

    let r_retry = client
        .post(format!(
            "{}/api/admin/mail/outbox/{}/retry",
            base, failed_outbox_id
        ))
        .header("Cookie", &cookie)
        .send()
        .await?;
    assert_eq!(r_retry.status(), reqwest::StatusCode::OK);
    let new_status: String =
        sqlx::query_scalar("SELECT status::text FROM email_outbox WHERE id = $1")
            .bind(failed_outbox_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(new_status, "pending");

    srv.abort();
    let _ = sqlx::query("DELETE FROM email_outbox WHERE id = $1")
        .bind(failed_outbox_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM audit_log WHERE user_id = $1")
        .bind(admin_user_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(admin_user_id)
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// 0008: Hash chain audit_log tetap valid setelah penulisan berurutan & paralel.
// Jalankan dengan --test-threads=1 agar cleanup audit_log pada tes lain tidak
// menghapus baris di tengah rantai selama pengujian ini berlangsung.
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_0008_audit_hash_chain_sequential_and_parallel(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    // Titik awal rantai: hash baris terakhir sebelum tes menulis.
    let start_id: Option<i64> = sqlx::query_scalar("SELECT max(id) FROM audit_log")
        .fetch_one(&pool)
        .await?;
    let start_hash: Vec<u8> = match start_id {
        Some(sid) => {
            sqlx::query_scalar("SELECT row_hash FROM audit_log WHERE id = $1")
                .bind(sid)
                .fetch_one(&pool)
                .await?
        }
        None => vec![0u8; 32],
    };

    // 5 penulisan berurutan dalam transaksi masing-masing.
    for i in 0..5 {
        let mut tx = pool.begin().await?;
        db::write_audit_log_tx(
            &mut tx,
            None,
            "TEST_0008_SEQ",
            None,
            serde_json::json!({ "tag": uid, "i": i }),
            Some("uji rantai audit berurutan"),
            None,
        )
        .await?;
        tx.commit().await?;
    }

    // 10 penulisan paralel, tiap penulis punya transaksi sendiri.
    let mut handles = Vec::new();
    for i in 0..10 {
        let pool2 = pool.clone();
        handles.push(tokio::spawn(async move {
            let mut tx = pool2.begin().await.unwrap();
            db::write_audit_log_tx(
                &mut tx,
                None,
                "TEST_0008_PAR",
                None,
                serde_json::json!({ "tag": uid, "i": i }),
                Some("uji rantai audit paralel"),
                None,
            )
            .await
            .unwrap();
            tx.commit().await.unwrap();
        }));
    }
    for h in handles {
        h.await?;
    }

    // Validasi: setiap prev_hash harus sama dengan row_hash baris sebelumnya.
    let rows: Vec<(i64, Vec<u8>, Vec<u8>)> = sqlx::query_as(
        "SELECT id, prev_hash, row_hash FROM audit_log WHERE id > $1 ORDER BY id ASC",
    )
    .bind(start_id.unwrap_or(0))
    .fetch_all(&pool)
    .await?;

    assert!(
        rows.len() >= 15,
        "Harus ada minimal 15 baris audit baru, ditemukan {}",
        rows.len()
    );

    let mut expected = start_hash;
    for (id, prev_hash, row_hash) in rows {
        assert_eq!(
            prev_hash, expected,
            "Rantai hash audit terputus pada audit_log.id={}",
            id
        );
        expected = row_hash;
    }

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// 0008: next_payout_receipt_seq menghasilkan urutan unik tanpa duplikat
// ketika dipanggil paralel untuk tanggal yang sama.
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_0008_next_payout_receipt_seq_parallel_unique(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let business_date = NaiveDate::from_ymd_opt(2099, 12, 31).unwrap();

    sqlx::query("DELETE FROM payout_receipt_counters WHERE business_date = $1")
        .bind(business_date)
        .execute(&pool)
        .await?;

    let mut handles = Vec::new();
    for _ in 0..25 {
        let pool2 = pool.clone();
        handles.push(tokio::spawn(async move {
            let seq: i32 = sqlx::query_scalar("SELECT next_payout_receipt_seq($1)")
                .bind(business_date)
                .fetch_one(&pool2)
                .await
                .unwrap();
            seq
        }));
    }

    let mut values = Vec::new();
    for h in handles {
        values.push(h.await?);
    }
    values.sort_unstable();

    let expected: Vec<i32> = (1..=25).collect();
    assert_eq!(
        values, expected,
        "Counter kwitansi harus unik dan berurutan 1..=25"
    );

    let persisted: i32 = sqlx::query_scalar(
        "SELECT last_value FROM payout_receipt_counters WHERE business_date = $1",
    )
    .bind(business_date)
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        persisted, 25,
        "last_value harus sama dengan jumlah pemanggilan"
    );

    let _ = sqlx::query("DELETE FROM payout_receipt_counters WHERE business_date = $1")
        .bind(business_date)
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// 0008: unique partial index menolak dua payout pending untuk tenant yang sama.
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_0008_unique_pending_payout_per_tenant() -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'K8U', 'Owner 8U', 'BCA', '888', true) RETURNING id",
    )
    .bind(format!("Stan Tes 8U {}", uid))
    .fetch_one(&pool)
    .await?;

    let user_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO users (microsoft_oid, display_name, role)
        VALUES (gen_random_uuid(), 'Finance 8U', 'finance')
        RETURNING id
        "#,
    )
    .fetch_one(&pool)
    .await?;

    // Payout pending pertama harus berhasil.
    sqlx::query(
        r#"
        INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by)
        VALUES (NULL, $1, 1000, 'pending'::payout_status, $2)
        "#,
    )
    .bind(tenant_id)
    .bind(user_id)
    .execute(&pool)
    .await?;

    // Payout pending kedua untuk tenant yang sama harus ditolak unique index.
    let err = sqlx::query(
        r#"
        INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by)
        VALUES (NULL, $1, 2000, 'pending'::payout_status, $2)
        "#,
    )
    .bind(tenant_id)
    .bind(user_id)
    .execute(&pool)
    .await
    .expect_err("Payout pending kedua untuk tenant yang sama harus ditolak");

    match err {
        sqlx::Error::Database(db_err) => assert_eq!(
            db_err.code().as_deref(),
            Some("23505"),
            "Pelanggaran harus berupa unique violation (23505), bukan: {}",
            db_err
        ),
        other => panic!(
            "Kesalahan harus dari database (unique violation), tapi: {:?}",
            other
        ),
    }

    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// 0008: klaim ulang setelah payout dibatalkan/disanggah.
// Voucher yang sudah ter-link ke settlement 'ready' dengan payout_id NULL harus
// bisa diklaim lagi dan menghasilkan receipt baru dengan jumlah yang sama.
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_0008_reclaim_after_payout_cancelled() -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let yesterday = Utc::now().with_timezone(&wib).date_naive() - chrono::Duration::days(1);
    let now_wib = Utc::now().with_timezone(&wib);

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'K8R', 'Owner 8R', 'BCA', '888', true) RETURNING id",
    )
    .bind(format!("Stan Tes 8R {}", uid))
    .fetch_one(&pool)
    .await?;

    let cashier_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (username, display_name, password_hash, role, tenant_id) VALUES ($1, 'Kasir 8R', 'dummy', 'tenant', $2) RETURNING id",
    )
    .bind(format!("cashier_8r_{}", uid))
    .bind(tenant_id)
    .fetch_one(&pool)
    .await?;

    let finance_user_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO users (microsoft_oid, display_name, role)
        VALUES (gen_random_uuid(), 'Finance 8R', 'finance')
        RETURNING id
        "#,
    )
    .fetch_one(&pool)
    .await?;

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'Staff 8R', $2, 'IT', true) RETURNING id",
    )
    .bind(format!("T8R-{}", uid))
    .bind(format!("staff8r_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let token_hash = crypto::hash_token(&format!("t8r_{}", uid));
    let short_hash = crypto::hash_token(&format!("t8r_sc_{}", uid));
    let voucher_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status, used_by_tenant_id, scanned_by_user_id, used_at)
        VALUES ($1, $2, 5000, $3, $4, now() - interval '2 days', now() - interval '1 day', 'used', $5, $6, now() - interval '1 day')
        RETURNING id
        "#,
    )
    .bind(staff_id)
    .bind(yesterday)
    .bind(&token_hash)
    .bind(&short_hash)
    .bind(tenant_id)
    .bind(cashier_id)
    .fetch_one(&pool)
    .await?;

    // Klaim pertama -> payout pending.
    let first = claim_payout(&pool, tenant_id, yesterday, finance_user_id, now_wib).await?;
    assert_eq!(first.count, 1);
    assert_eq!(first.amount, 5000);

    let first_status: String = sqlx::query_scalar("SELECT status::text FROM payouts WHERE id = $1")
        .bind(first.payout_id)
        .fetch_one(&pool)
        .await?;
    assert_eq!(first_status, "pending");

    // Batalkan payout dan kosongkan payout_id settlement (meniru cancel/dispute).
    sqlx::query(
        "UPDATE payouts SET status = 'cancelled'::payout_status, cancelled_reason = 'uji klaim ulang' WHERE id = $1",
    )
    .bind(first.payout_id)
    .execute(&pool)
    .await?;
    sqlx::query("UPDATE settlements SET payout_id = NULL WHERE id = $1")
        .bind(first.settlement_id)
        .execute(&pool)
        .await?;

    // Payout pending tidak boleh memegang nomor kuitansi (baru terbit saat konfirmasi),
    // sehingga payout yang dibatalkan tidak menghabiskan nomor urut.
    assert!(
        first.receipt_no.is_none(),
        "Payout pending tidak boleh memiliki receipt_no"
    );

    // Klaim ulang harus berhasil untuk voucher yang masih ter-link ke settlement ready.
    let second = claim_payout(&pool, tenant_id, yesterday, finance_user_id, now_wib).await?;
    assert!(
        second.receipt_no.is_none(),
        "Klaim ulang (pending) juga tidak boleh memiliki receipt_no"
    );
    assert_eq!(second.count, first.count, "Jumlah voucher harus sama");
    assert_eq!(second.amount, first.amount, "Nominal harus sama");
    assert_eq!(
        second.settlement_id, first.settlement_id,
        "Settlement tenant+tanggal yang sama harus dipakai ulang"
    );

    let second_status: String =
        sqlx::query_scalar("SELECT status::text FROM payouts WHERE id = $1")
            .bind(second.payout_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(second_status, "pending");

    let linked_payout: Option<i64> =
        sqlx::query_scalar("SELECT payout_id FROM settlements WHERE id = $1")
            .bind(first.settlement_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        linked_payout,
        Some(second.payout_id),
        "Settlement harus terhubung ke payout baru"
    );

    let voucher_settlement: Option<i64> =
        sqlx::query_scalar("SELECT settlement_id FROM vouchers WHERE id = $1")
            .bind(voucher_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        voucher_settlement,
        Some(first.settlement_id),
        "Voucher harus tetap ter-link ke settlement tenant+tanggal tersebut"
    );

    // Cleanup
    let _ = sqlx::query("DELETE FROM vouchers WHERE id = $1")
        .bind(voucher_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind(&[cashier_id, finance_user_id])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Endpoint tenant: confirm / dispute / pending (root /api/payout).
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_payout_confirm_dispute_pending_endpoints() -> Result<(), Box<dyn std::error::Error>> {
    use axum::routing::{get, post};
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::finance;
    use voucher_kantin_backend::AppState;

    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let yesterday = Utc::now().with_timezone(&wib).date_naive() - chrono::Duration::days(1);
    let now_wib = Utc::now().with_timezone(&wib);

    let finance_user_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO users (microsoft_oid, display_name, role)
        VALUES (gen_random_uuid(), 'Finance Payout HTTP', 'finance')
        RETURNING id
        "#,
    )
    .fetch_one(&pool)
    .await?;

    let tenant_a: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'PA', 'Owner A', 'BCA', '111', true) RETURNING id",
    )
    .bind(format!("Stan Payout A {}", uid))
    .fetch_one(&pool)
    .await?;
    let tenant_b: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'PB', 'Owner B', 'BCA', '222', true) RETURNING id",
    )
    .bind(format!("Stan Payout B {}", uid))
    .fetch_one(&pool)
    .await?;
    let tenant_c: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'PC', 'Owner C', 'BCA', '333', true) RETURNING id",
    )
    .bind(format!("Stan Payout C {}", uid))
    .fetch_one(&pool)
    .await?;
    let tenant_d: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'PD', 'Owner D', 'BCA', '444', true) RETURNING id",
    )
    .bind(format!("Stan Payout D {}", uid))
    .fetch_one(&pool)
    .await?;

    // User kasir tenant diperlukan untuk atribusi bukti konfirmasi/dispute.
    let tenant_user_a: i64 = sqlx::query_scalar(
        "INSERT INTO users (username, display_name, password_hash, role, tenant_id) VALUES ($1, 'Kasir PA', 'dummy', 'tenant', $2) RETURNING id",
    )
    .bind(format!("cashier_pa_{}", uid))
    .bind(tenant_a)
    .fetch_one(&pool)
    .await?;
    let tenant_user_b: i64 = sqlx::query_scalar(
        "INSERT INTO users (username, display_name, password_hash, role, tenant_id) VALUES ($1, 'Kasir PB', 'dummy', 'tenant', $2) RETURNING id",
    )
    .bind(format!("cashier_pb_{}", uid))
    .bind(tenant_b)
    .fetch_one(&pool)
    .await?;
    let tenant_user_c: i64 = sqlx::query_scalar(
        "INSERT INTO users (username, display_name, password_hash, role, tenant_id) VALUES ($1, 'Kasir PC', 'dummy', 'tenant', $2) RETURNING id",
    )
    .bind(format!("cashier_pc_{}", uid))
    .bind(tenant_c)
    .fetch_one(&pool)
    .await?;

    // Payout A: pending normal, terhubung ke settlement ready.
    let receipt_a = format!("KW-TEST-{}-A", uid);
    let payout_a: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by) VALUES ($1, $2, 5000, 'pending'::payout_status, $3) RETURNING id",
    )
    .bind(&receipt_a)
    .bind(tenant_a)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;
    let settlement_a: i64 = sqlx::query_scalar(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id) VALUES ($1, $2, 1, 5000, 'ready'::settlement_status, $3) RETURNING id",
    )
    .bind(tenant_a)
    .bind(yesterday)
    .bind(payout_a)
    .fetch_one(&pool)
    .await?;

    // Payout C: pending yang sudah lewat 15 menit.
    let receipt_c = format!("KW-TEST-{}-C", uid);
    let payout_c: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, created_at) VALUES ($1, $2, 5000, 'pending'::payout_status, $3, now() - interval '16 minutes') RETURNING id",
    )
    .bind(&receipt_c)
    .bind(tenant_c)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;
    let _settlement_c: i64 = sqlx::query_scalar(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id) VALUES ($1, $2, 1, 5000, 'ready'::settlement_status, $3) RETURNING id",
    )
    .bind(tenant_c)
    .bind(yesterday)
    .bind(payout_c)
    .fetch_one(&pool)
    .await?;

    // Tenant D: voucher untuk claim -> dispute -> klaim ulang.
    let cashier_d: i64 = sqlx::query_scalar(
        "INSERT INTO users (username, display_name, password_hash, role, tenant_id) VALUES ($1, 'Kasir PD', 'dummy', 'tenant', $2) RETURNING id",
    )
    .bind(format!("cashier_pd_{}", uid))
    .bind(tenant_d)
    .fetch_one(&pool)
    .await?;
    let staff_d: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'Staff PD', $2, 'IT', true) RETURNING id",
    )
    .bind(format!("PD-{}", uid))
    .bind(format!("staff_pd_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;
    let token_hash = crypto::hash_token(&format!("pd_{}", uid));
    let short_hash = crypto::hash_token(&format!("pd_sc_{}", uid));
    let voucher_d: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status, used_by_tenant_id, scanned_by_user_id, used_at)
        VALUES ($1, $2, 5000, $3, $4, now() - interval '2 days', now() - interval '1 day', 'used', $5, $6, now() - interval '1 day')
        RETURNING id
        "#,
    )
    .bind(staff_d)
    .bind(yesterday)
    .bind(&token_hash)
    .bind(&short_hash)
    .bind(tenant_d)
    .bind(cashier_d)
    .fetch_one(&pool)
    .await?;

    let claim_d = claim_payout(&pool, tenant_d, yesterday, finance_user_id, now_wib).await?;

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(8, 60),
        rate_limiter_short_code: RateLimiter::new(10, 60),
        rate_limiter_pair: RateLimiter::new(8, 60),
        rate_limiter_login: RateLimiter::new(5, 60),
    });

    let app = axum::Router::new()
        .route("/api/payout/pending", get(finance::handle_payout_pending))
        .route(
            "/api/payout/:id/confirm",
            post(finance::handle_payout_confirm),
        )
        .route(
            "/api/payout/:id/dispute",
            post(finance::handle_payout_dispute),
        )
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base = format!("http://{}", addr);
    let client = reqwest::Client::new();

    let exp = Utc::now().timestamp() + 3600;
    let cookie_for = |tenant_id: i64| -> String {
        let sess = crypto::TenantSession {
            tenant_id,
            version: 1,
        };
        format!(
            "tenant_sess={}",
            crypto::encode_tenant_session(&cfg.qr_key, &sess, exp)
        )
    };

    // Tanpa cookie -> 401.
    let r = client
        .get(format!("{}/api/payout/pending", base))
        .send()
        .await?;
    assert_eq!(r.status(), reqwest::StatusCode::UNAUTHORIZED);

    // GET pending A sebelum konfirmasi.
    let r = client
        .get(format!("{}/api/payout/pending", base))
        .header("Cookie", cookie_for(tenant_a))
        .send()
        .await?;
    assert_eq!(r.status(), reqwest::StatusCode::OK);
    let j: serde_json::Value = r.json().await?;
    assert_eq!(j["pending"]["id"].as_i64(), Some(payout_a));
    assert_eq!(
        j["pending"]["receipt_no"].as_str(),
        Some(receipt_a.as_str())
    );
    assert!(
        j["pending"]["remaining_seconds"].as_i64().unwrap_or(0) > 0,
        "Sisa waktu harus positif untuk payout yang baru dibuat"
    );

    // Confirm oleh tenant lain -> 404 (bukan 403).
    let r = client
        .post(format!("{}/api/payout/{}/confirm", base, payout_a))
        .header("Cookie", cookie_for(tenant_b))
        .send()
        .await?;
    assert_eq!(r.status(), reqwest::StatusCode::NOT_FOUND);

    // Confirm sukses oleh tenant pemilik.
    let r = client
        .post(format!("{}/api/payout/{}/confirm", base, payout_a))
        .header("Cookie", cookie_for(tenant_a))
        .send()
        .await?;
    assert_eq!(r.status(), reqwest::StatusCode::OK);
    let j: serde_json::Value = r.json().await?;
    assert_eq!(j["status"].as_str(), Some("transferred"));

    let (status_a, confirmed_at): (String, Option<DateTime<Utc>>) =
        sqlx::query_as("SELECT status::text, confirmed_at FROM payouts WHERE id = $1")
            .bind(payout_a)
            .fetch_one(&pool)
            .await?;
    assert_eq!(status_a, "transferred");
    assert!(confirmed_at.is_some(), "confirmed_at harus terisi");
    let settlement_a_status: String =
        sqlx::query_scalar("SELECT status::text FROM settlements WHERE id = $1")
            .bind(settlement_a)
            .fetch_one(&pool)
            .await?;
    assert_eq!(settlement_a_status, "paid");

    // Confirm ganda -> 409.
    let r = client
        .post(format!("{}/api/payout/{}/confirm", base, payout_a))
        .header("Cookie", cookie_for(tenant_a))
        .send()
        .await?;
    assert_eq!(r.status(), reqwest::StatusCode::CONFLICT);

    // Setelah konfirmasi, GET pending A kosong.
    let r = client
        .get(format!("{}/api/payout/pending", base))
        .header("Cookie", cookie_for(tenant_a))
        .send()
        .await?;
    assert_eq!(r.status(), reqwest::StatusCode::OK);
    let j: serde_json::Value = r.json().await?;
    assert!(j["pending"].is_null());

    // Confirm setelah 15 menit -> 409 dan status tetap pending.
    let r = client
        .post(format!("{}/api/payout/{}/confirm", base, payout_c))
        .header("Cookie", cookie_for(tenant_c))
        .send()
        .await?;
    assert_eq!(r.status(), reqwest::StatusCode::CONFLICT);
    let status_c: String = sqlx::query_scalar("SELECT status::text FROM payouts WHERE id = $1")
        .bind(payout_c)
        .fetch_one(&pool)
        .await?;
    assert_eq!(status_c, "pending");

    // Dispute D.
    let dispute_reason = "Jumlah dana tidak sesuai";
    let r = client
        .post(format!("{}/api/payout/{}/dispute", base, claim_d.payout_id))
        .header("Cookie", cookie_for(tenant_d))
        .json(&serde_json::json!({ "reason": dispute_reason }))
        .send()
        .await?;
    assert_eq!(r.status(), reqwest::StatusCode::OK);
    let j: serde_json::Value = r.json().await?;
    assert_eq!(j["status"].as_str(), Some("disputed"));
    assert_eq!(j["settlementId"].as_i64(), Some(claim_d.settlement_id));

    let (status_d, reason_d): (String, Option<String>) =
        sqlx::query_as("SELECT status::text, dispute_reason FROM payouts WHERE id = $1")
            .bind(claim_d.payout_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(status_d, "disputed");
    assert_eq!(reason_d.as_deref(), Some(dispute_reason));

    let settlement_payout_d: Option<i64> =
        sqlx::query_scalar("SELECT payout_id FROM settlements WHERE id = $1")
            .bind(claim_d.settlement_id)
            .fetch_one(&pool)
            .await?;
    assert!(
        settlement_payout_d.is_none(),
        "payout_id settlement harus dikosongkan saat dispute"
    );

    let voucher_settlement_d: Option<i64> =
        sqlx::query_scalar("SELECT settlement_id FROM vouchers WHERE id = $1")
            .bind(voucher_d)
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        voucher_settlement_d,
        Some(claim_d.settlement_id),
        "Voucher harus tetap ter-link ke settlement setelah dispute"
    );

    // Klaim ulang setelah dispute berhasil dengan jumlah sama; keduanya masih pending
    // sehingga belum memegang nomor kuitansi.
    let reclaim = claim_payout(&pool, tenant_d, yesterday, finance_user_id, now_wib).await?;
    assert!(claim_d.receipt_no.is_none());
    assert!(reclaim.receipt_no.is_none());
    assert_eq!(reclaim.amount, claim_d.amount);
    assert_eq!(reclaim.count, claim_d.count);

    let r = client
        .get(format!("{}/api/payout/pending", base))
        .header("Cookie", cookie_for(tenant_d))
        .send()
        .await?;
    assert_eq!(r.status(), reqwest::StatusCode::OK);
    let j: serde_json::Value = r.json().await?;
    assert_eq!(j["pending"]["id"].as_i64(), Some(reclaim.payout_id));

    srv.abort();

    // Cleanup
    let _ = sqlx::query("DELETE FROM vouchers WHERE id = $1")
        .bind(voucher_d)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE tenant_id = ANY($1)")
        .bind(&[tenant_a, tenant_c, tenant_d])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = ANY($1)")
        .bind(&[tenant_a, tenant_c, tenant_d])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind(&[
            cashier_d,
            finance_user_id,
            tenant_user_a,
            tenant_user_b,
            tenant_user_c,
        ])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff_d)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = ANY($1)")
        .bind(&[tenant_a, tenant_b, tenant_c, tenant_d])
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Close-day: settlement per tenant, idempotent, tidak menyentuh settlement
// paid/punya payout, serta claim_payout tetap berhasil setelah close-day.
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Nomor kuitansi hanya diterbitkan saat konfirmasi: payout batal/disanggah tidak
// menghabiskan nomor, dua konfirmasi berurutan rapat (-001, -002), dan audit
// PAYOUT_CONFIRM mencatat user kasir tenant (bukan NULL).
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_payout_receipt_sequence_only_on_confirm_and_audit_user_id(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::routing::post;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::finance;
    use voucher_kantin_backend::AppState;

    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let now_wib = Utc::now().with_timezone(&wib);
    let today_wib = now_wib.date_naive();
    let yesterday = today_wib - chrono::Duration::days(1);

    // Reset counter tanggal WIB hari ini agar urutan -001, -002, ... deterministik.
    sqlx::query("DELETE FROM payout_receipt_counters WHERE business_date = $1")
        .bind(today_wib)
        .execute(&pool)
        .await?;

    let finance_user_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO users (microsoft_oid, display_name, role)
        VALUES (gen_random_uuid(), 'Finance Receipt Seq', 'finance')
        RETURNING id
        "#,
    )
    .fetch_one(&pool)
    .await?;

    let mut tenant_ids: Vec<i64> = Vec::new();
    let mut tenant_users: Vec<i64> = Vec::new();
    let mut staff_ids: Vec<i64> = Vec::new();
    let mut voucher_ids: Vec<i64> = Vec::new();

    for i in 0..4 {
        let tenant_id: i64 = sqlx::query_scalar(
            "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'RS', 'Owner RS', 'BCA', '999', true) RETURNING id",
        )
        .bind(format!("Stan Receipt {}-{}", i, uid))
        .fetch_one(&pool)
        .await?;

        let tenant_user_id: i64 = sqlx::query_scalar(
            "INSERT INTO users (username, display_name, password_hash, role, tenant_id) VALUES ($1, 'Kasir RS', 'dummy', 'tenant', $2) RETURNING id",
        )
        .bind(format!("cashier_rs_{}_{}", i, uid))
        .bind(tenant_id)
        .fetch_one(&pool)
        .await?;

        let staff_id: i64 = sqlx::query_scalar(
            "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'Staff RS', $2, 'IT', true) RETURNING id",
        )
        .bind(format!("RS-{}-{}", i, uid))
        .bind(format!("staff_rs_{}_{}@upitra.ac.id", i, uid))
        .fetch_one(&pool)
        .await?;

        let token_hash = crypto::hash_token(&format!("rs_tok_{}_{}", i, uid));
        let short_hash = crypto::hash_token(&format!("rs_sc_{}_{}", i, uid));
        let voucher_id: i64 = sqlx::query_scalar(
            r#"
            INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status, used_by_tenant_id, scanned_by_user_id, used_at)
            VALUES ($1, $2, 5000, $3, $4, now() - interval '2 days', now() - interval '1 day', 'used', $5, $6, now() - interval '1 day')
            RETURNING id
            "#,
        )
        .bind(staff_id)
        .bind(yesterday)
        .bind(&token_hash)
        .bind(&short_hash)
        .bind(tenant_id)
        .bind(tenant_user_id)
        .fetch_one(&pool)
        .await?;

        tenant_ids.push(tenant_id);
        tenant_users.push(tenant_user_id);
        staff_ids.push(staff_id);
        voucher_ids.push(voucher_id);
    }

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(8, 60),
        rate_limiter_short_code: RateLimiter::new(10, 60),
        rate_limiter_pair: RateLimiter::new(8, 60),
        rate_limiter_login: RateLimiter::new(5, 60),
    });

    let app = axum::Router::new()
        .route(
            "/api/payout/:id/confirm",
            post(finance::handle_payout_confirm),
        )
        .route(
            "/api/payout/:id/dispute",
            post(finance::handle_payout_dispute),
        )
        .route(
            "/api/finance/payouts/:id/cancel",
            post(finance::handle_finance_payout_cancel),
        )
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base = format!("http://{}", addr);
    let client = reqwest::Client::new();

    let exp = Utc::now().timestamp() + 3600;
    let now_unix = Utc::now().timestamp();
    let tenant_cookie = |tenant_id: i64| -> String {
        format!(
            "tenant_sess={}",
            crypto::encode_tenant_session(
                &cfg.qr_key,
                &crypto::TenantSession {
                    tenant_id,
                    version: 1,
                },
                exp,
            )
        )
    };
    let finance_cookie = format!(
        "finance_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: finance_user_id,
                display_name: "Finance Receipt Seq".to_string(),
                role: "finance".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 28_800,
        )
    );

    let expected_receipt = |seq: u32| format!("KW-{}-{:03}", today_wib.format("%Y%m%d"), seq);

    async fn confirm(
        client: &reqwest::Client,
        base: &str,
        cookie: &str,
        payout_id: i64,
    ) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
        let res = client
            .post(format!("{}/api/payout/{}/confirm", base, payout_id))
            .header("Cookie", cookie)
            .send()
            .await?;
        assert_eq!(res.status(), reqwest::StatusCode::OK);
        Ok(res.json().await?)
    }

    // 1 & 2. Dua konfirmasi berurutan -> -001 lalu -002 (tanpa loncat).
    let c1 = claim_payout(&pool, tenant_ids[0], yesterday, finance_user_id, now_wib).await?;
    assert!(
        c1.receipt_no.is_none(),
        "payout pending tidak boleh memiliki receipt_no"
    );
    let j1 = confirm(&client, &base, &tenant_cookie(tenant_ids[0]), c1.payout_id).await?;
    let receipt_1 = expected_receipt(1);
    assert_eq!(j1["receiptNo"].as_str(), Some(receipt_1.as_str()));
    assert_eq!(j1["status"].as_str(), Some("transferred"));

    let c2 = claim_payout(&pool, tenant_ids[1], yesterday, finance_user_id, now_wib).await?;
    assert!(c2.receipt_no.is_none());
    let j2 = confirm(&client, &base, &tenant_cookie(tenant_ids[1]), c2.payout_id).await?;
    let receipt_2 = expected_receipt(2);
    assert_eq!(j2["receiptNo"].as_str(), Some(receipt_2.as_str()));

    // Bukti konfirmasi: tenant_confirmed_by = user kasir tenant & audit user_id terisi.
    let (stored_receipt, stored_by, stored_at): (
        Option<String>,
        Option<i64>,
        Option<DateTime<Utc>>,
    ) = sqlx::query_as(
        "SELECT receipt_no, tenant_confirmed_by, tenant_confirmed_at FROM payouts WHERE id = $1",
    )
    .bind(c1.payout_id)
    .fetch_one(&pool)
    .await?;
    assert_eq!(stored_receipt, Some(receipt_1.clone()));
    assert_eq!(stored_by, Some(tenant_users[0]));
    assert!(stored_at.is_some(), "tenant_confirmed_at harus terisi");

    let (audit_user, audit_receipt): (Option<i64>, Option<String>) = sqlx::query_as(
        "SELECT user_id, detail->>'receipt_no' FROM audit_log WHERE action = 'PAYOUT_CONFIRM' AND detail->>'payout_id' = $1 ORDER BY id DESC LIMIT 1",
    )
    .bind(c1.payout_id.to_string())
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        audit_user,
        Some(tenant_users[0]),
        "audit PayoutConfirm harus mencatat user kasir tenant, bukan NULL"
    );
    assert_eq!(audit_receipt, Some(receipt_1.clone()));

    // 3. Dispute tidak menghabiskan nomor kuitansi.
    let c3_awal = claim_payout(&pool, tenant_ids[2], yesterday, finance_user_id, now_wib).await?;
    assert!(c3_awal.receipt_no.is_none());
    let res_dispute = client
        .post(format!("{}/api/payout/{}/dispute", base, c3_awal.payout_id))
        .header("Cookie", tenant_cookie(tenant_ids[2]))
        .json(&serde_json::json!({ "reason": "uji urutan kuitansi" }))
        .send()
        .await?;
    assert_eq!(res_dispute.status(), reqwest::StatusCode::OK);
    let receipt_after_dispute: Option<String> =
        sqlx::query_scalar("SELECT receipt_no FROM payouts WHERE id = $1")
            .bind(c3_awal.payout_id)
            .fetch_one(&pool)
            .await?;
    assert!(
        receipt_after_dispute.is_none(),
        "payout disanggah tidak boleh memegang nomor kuitansi"
    );

    let c3 = claim_payout(&pool, tenant_ids[2], yesterday, finance_user_id, now_wib).await?;
    assert!(c3.receipt_no.is_none());
    let j3 = confirm(&client, &base, &tenant_cookie(tenant_ids[2]), c3.payout_id).await?;
    let receipt_3 = expected_receipt(3);
    assert_eq!(
        j3["receiptNo"].as_str(),
        Some(receipt_3.as_str()),
        "dispute tidak boleh melompati nomor (harus -003)"
    );

    // 4. Pembatalan manual juga tidak menghabiskan nomor kuitansi.
    let c4_awal = claim_payout(&pool, tenant_ids[3], yesterday, finance_user_id, now_wib).await?;
    assert!(c4_awal.receipt_no.is_none());
    let res_cancel = client
        .post(format!(
            "{}/api/finance/payouts/{}/cancel",
            base, c4_awal.payout_id
        ))
        .header("Cookie", &finance_cookie)
        .json(&serde_json::json!({ "reason": "uji urutan kuitansi" }))
        .send()
        .await?;
    assert_eq!(res_cancel.status(), reqwest::StatusCode::OK);
    let receipt_after_cancel: Option<String> =
        sqlx::query_scalar("SELECT receipt_no FROM payouts WHERE id = $1")
            .bind(c4_awal.payout_id)
            .fetch_one(&pool)
            .await?;
    assert!(
        receipt_after_cancel.is_none(),
        "payout dibatalkan tidak boleh memegang nomor kuitansi"
    );

    let c4 = claim_payout(&pool, tenant_ids[3], yesterday, finance_user_id, now_wib).await?;
    assert!(c4.receipt_no.is_none());
    let j4 = confirm(&client, &base, &tenant_cookie(tenant_ids[3]), c4.payout_id).await?;
    let receipt_4 = expected_receipt(4);
    assert_eq!(
        j4["receiptNo"].as_str(),
        Some(receipt_4.as_str()),
        "pembatalan tidak boleh melompati nomor (harus -004)"
    );

    srv.abort();

    // Cleanup
    let _ = sqlx::query("DELETE FROM vouchers WHERE id = ANY($1)")
        .bind(&voucher_ids)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE tenant_id = ANY($1)")
        .bind(&tenant_ids)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = ANY($1)")
        .bind(&tenant_ids)
        .execute(&pool)
        .await;
    let mut user_ids = tenant_users.clone();
    user_ids.push(finance_user_id);
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind(&user_ids)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = ANY($1)")
        .bind(&staff_ids)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = ANY($1)")
        .bind(&tenant_ids)
        .execute(&pool)
        .await;

    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_close_day_settlements_idempotent_protected_and_claimable(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let business_date = NaiveDate::from_ymd_opt(2019, 7, 15).unwrap();

    let finance_user_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO users (microsoft_oid, display_name, role)
        VALUES (gen_random_uuid(), 'Finance Close Day', 'finance')
        RETURNING id
        "#,
    )
    .fetch_one(&pool)
    .await?;

    let tenant_a: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'CD-A', 'Owner A', 'BCA', '111', true) RETURNING id",
    )
    .bind(format!("Stan Close Day A {}", uid))
    .fetch_one(&pool)
    .await?;
    let tenant_b: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'CD-B', 'Owner B', 'BCA', '222', true) RETURNING id",
    )
    .bind(format!("Stan Close Day B {}", uid))
    .fetch_one(&pool)
    .await?;
    let tenant_paid: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'CD-P', 'Owner P', 'BCA', '333', true) RETURNING id",
    )
    .bind(format!("Stan Close Day Paid {}", uid))
    .fetch_one(&pool)
    .await?;
    let tenant_payout: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'CD-Q', 'Owner Q', 'BCA', '444', true) RETURNING id",
    )
    .bind(format!("Stan Close Day Payout {}", uid))
    .fetch_one(&pool)
    .await?;

    let staff_a1: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'CD A1', $2, 'IT', true) RETURNING id",
    )
    .bind(format!("CD-A1-{}", uid))
    .bind(format!("cd_a1_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;
    let staff_a2: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'CD A2', $2, 'IT', true) RETURNING id",
    )
    .bind(format!("CD-A2-{}", uid))
    .bind(format!("cd_a2_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;
    let staff_a3: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'CD A3', $2, 'IT', true) RETURNING id",
    )
    .bind(format!("CD-A3-{}", uid))
    .bind(format!("cd_a3_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;
    let staff_b1: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'CD B1', $2, 'IT', true) RETURNING id",
    )
    .bind(format!("CD-B1-{}", uid))
    .bind(format!("cd_b1_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;
    let staff_paid: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'CD P1', $2, 'IT', true) RETURNING id",
    )
    .bind(format!("CD-P1-{}", uid))
    .bind(format!("cd_p1_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;
    let staff_payout: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'CD Q1', $2, 'IT', true) RETURNING id",
    )
    .bind(format!("CD-Q1-{}", uid))
    .bind(format!("cd_q1_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let insert_used = |staff_id: i64, tenant_id: i64, tag: String| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>(
                r#"
                INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status, used_by_tenant_id, scanned_by_user_id, used_at)
                VALUES ($1, $2, 5000, $3, $4, now() - interval '2 days', now() - interval '1 day', 'used', $5, $6, now() - interval '1 day')
                RETURNING id
                "#,
            )
            .bind(staff_id)
            .bind(business_date)
            .bind(crypto::hash_token(&format!("{}_token", tag)))
            .bind(crypto::hash_token(&format!("{}_short", tag)))
            .bind(tenant_id)
            .bind(finance_user_id)
            .fetch_one(&pool)
            .await
        }
    };

    let v_a1 = insert_used(staff_a1, tenant_a, format!("cd_a1_{}", uid)).await?;
    let v_a2 = insert_used(staff_a2, tenant_a, format!("cd_a2_{}", uid)).await?;
    let v_b1 = insert_used(staff_b1, tenant_b, format!("cd_b1_{}", uid)).await?;
    let v_paid = insert_used(staff_paid, tenant_paid, format!("cd_p1_{}", uid)).await?;
    let v_payout = insert_used(staff_payout, tenant_payout, format!("cd_q1_{}", uid)).await?;

    let v_issued: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status)
        VALUES ($1, $2, 5000, $3, $4, now() - interval '1 hour', now() + interval '1 hour', 'issued')
        RETURNING id
        "#,
    )
    .bind(staff_a3)
    .bind(business_date)
    .bind(crypto::hash_token(&format!("cd_a3_{}_token", uid)))
    .bind(crypto::hash_token(&format!("cd_a3_{}_short", uid)))
    .fetch_one(&pool)
    .await?;

    let payout_paid: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by) VALUES (NULL, $1, 5000, 'pending'::payout_status, $2) RETURNING id",
    )
    .bind(tenant_paid)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;
    let payout_ready: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by) VALUES (NULL, $1, 5000, 'pending'::payout_status, $2) RETURNING id",
    )
    .bind(tenant_payout)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;

    let settlement_paid: i64 = sqlx::query_scalar(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id) VALUES ($1, $2, 7, 9999, 'paid'::settlement_status, $3) RETURNING id",
    )
    .bind(tenant_paid)
    .bind(business_date)
    .bind(payout_paid)
    .fetch_one(&pool)
    .await?;
    let settlement_ready_payout: i64 = sqlx::query_scalar(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id) VALUES ($1, $2, 3, 1500, 'ready'::settlement_status, $3) RETURNING id",
    )
    .bind(tenant_payout)
    .bind(business_date)
    .bind(payout_ready)
    .fetch_one(&pool)
    .await?;

    sqlx::query("UPDATE vouchers SET settlement_id = $1 WHERE id = $2")
        .bind(settlement_paid)
        .bind(v_paid)
        .execute(&pool)
        .await?;
    sqlx::query("UPDATE vouchers SET settlement_id = $1 WHERE id = $2")
        .bind(settlement_ready_payout)
        .bind(v_payout)
        .execute(&pool)
        .await?;

    let first = run_close_day(&pool, Some(business_date)).await?;
    assert_eq!(first.closed.len(), 1);
    assert!(
        first.closed[0].expired_count >= 1,
        "Voucher issued harus menjadi expired"
    );
    assert!(
        first.closed[0].settlement_count >= 2,
        "Harus ada settlement untuk tenant A dan B"
    );

    let issued_status: String =
        sqlx::query_scalar("SELECT status::text FROM vouchers WHERE id = $1")
            .bind(v_issued)
            .fetch_one(&pool)
            .await?;
    assert_eq!(issued_status, "expired");

    let settlement_a: i64 = sqlx::query_scalar(
        "SELECT id FROM settlements WHERE tenant_id = $1 AND business_date = $2",
    )
    .bind(tenant_a)
    .bind(business_date)
    .fetch_one(&pool)
    .await?;
    let (status_a, payout_a, count_a, amount_a): (String, Option<i64>, i32, i32) =
        sqlx::query_as("SELECT status::text, payout_id, voucher_count, total_amount FROM settlements WHERE id = $1")
            .bind(settlement_a)
            .fetch_one(&pool)
            .await?;
    assert_eq!(status_a, "ready");
    assert!(
        payout_a.is_none(),
        "Settlement hasil close-day belum punya payout"
    );
    assert_eq!(count_a, 2, "Tenant A punya 2 voucher used");
    assert_eq!(amount_a, 10000);

    let settlement_b: i64 = sqlx::query_scalar(
        "SELECT id FROM settlements WHERE tenant_id = $1 AND business_date = $2",
    )
    .bind(tenant_b)
    .bind(business_date)
    .fetch_one(&pool)
    .await?;
    let (status_b, count_b, amount_b): (String, i32, i32) = sqlx::query_as(
        "SELECT status::text, voucher_count, total_amount FROM settlements WHERE id = $1",
    )
    .bind(settlement_b)
    .fetch_one(&pool)
    .await?;
    assert_eq!(status_b, "ready");
    assert_eq!(count_b, 1);
    assert_eq!(amount_b, 5000);

    let linked_a: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM vouchers WHERE id = ANY($1) AND settlement_id = $2",
    )
    .bind(&[v_a1, v_a2])
    .bind(settlement_a)
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        linked_a, 2,
        "Semua voucher used tenant A harus ter-link ke settlement A"
    );
    let linked_b: Option<i64> =
        sqlx::query_scalar("SELECT settlement_id FROM vouchers WHERE id = $1")
            .bind(v_b1)
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        linked_b,
        Some(settlement_b),
        "Voucher tenant B harus ter-link ke settlement B"
    );

    let (paid_status, paid_payout, paid_count, paid_amount): (String, Option<i64>, i32, i32) =
        sqlx::query_as("SELECT status::text, payout_id, voucher_count, total_amount FROM settlements WHERE id = $1")
            .bind(settlement_paid)
            .fetch_one(&pool)
            .await?;
    assert_eq!(paid_status, "paid");
    assert_eq!(paid_payout, Some(payout_paid));
    assert_eq!(paid_count, 7, "Settlement paid tidak boleh diubah");
    assert_eq!(paid_amount, 9999, "Settlement paid tidak boleh diubah");
    let paid_voucher_settlement: Option<i64> =
        sqlx::query_scalar("SELECT settlement_id FROM vouchers WHERE id = $1")
            .bind(v_paid)
            .fetch_one(&pool)
            .await?;
    assert_eq!(paid_voucher_settlement, Some(settlement_paid));

    let (ready_status, ready_payout, ready_count, ready_amount): (String, Option<i64>, i32, i32) =
        sqlx::query_as("SELECT status::text, payout_id, voucher_count, total_amount FROM settlements WHERE id = $1")
            .bind(settlement_ready_payout)
            .fetch_one(&pool)
            .await?;
    assert_eq!(ready_status, "ready");
    assert_eq!(ready_payout, Some(payout_ready));
    assert_eq!(
        ready_count, 3,
        "Settlement yang sudah punya payout tidak boleh diubah"
    );
    assert_eq!(
        ready_amount, 1500,
        "Settlement yang sudah punya payout tidak boleh diubah"
    );
    let payout_voucher_settlement: Option<i64> =
        sqlx::query_scalar("SELECT settlement_id FROM vouchers WHERE id = $1")
            .bind(v_payout)
            .fetch_one(&pool)
            .await?;
    assert_eq!(payout_voucher_settlement, Some(settlement_ready_payout));

    // Idempotent: jalankan ulang pada tanggal yang sama.
    let second = run_close_day(&pool, Some(business_date)).await?;
    assert!(
        second.closed[0].expired_count == 0,
        "Tidak ada lagi voucher issued untuk di-expire"
    );

    let count_settlement_a: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM settlements WHERE tenant_id = $1 AND business_date = $2",
    )
    .bind(tenant_a)
    .bind(business_date)
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        count_settlement_a, 1,
        "Close-day ulang tidak boleh menggandakan settlement"
    );

    let (status_a2, payout_a2, count_a2, amount_a2): (String, Option<i64>, i32, i32) =
        sqlx::query_as("SELECT status::text, payout_id, voucher_count, total_amount FROM settlements WHERE id = $1")
            .bind(settlement_a)
            .fetch_one(&pool)
            .await?;
    assert_eq!(status_a2, "ready");
    assert!(payout_a2.is_none());
    assert_eq!(count_a2, 2);
    assert_eq!(amount_a2, 10000);

    let (paid_status2, paid_payout2, paid_count2, paid_amount2): (String, Option<i64>, i32, i32) =
        sqlx::query_as("SELECT status::text, payout_id, voucher_count, total_amount FROM settlements WHERE id = $1")
            .bind(settlement_paid)
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        (
            paid_status2.as_str(),
            paid_payout2,
            paid_count2,
            paid_amount2
        ),
        ("paid", Some(payout_paid), 7, 9999)
    );

    let (ready_status2, ready_payout2, ready_count2, ready_amount2): (String, Option<i64>, i32, i32) =
        sqlx::query_as("SELECT status::text, payout_id, voucher_count, total_amount FROM settlements WHERE id = $1")
            .bind(settlement_ready_payout)
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        (
            ready_status2.as_str(),
            ready_payout2,
            ready_count2,
            ready_amount2
        ),
        ("ready", Some(payout_ready), 3, 1500)
    );

    // claim_payout harus menerima voucher yang sudah ter-link ke settlement ready tanpa payout.
    let claim = claim_payout(
        &pool,
        tenant_a,
        business_date,
        finance_user_id,
        chrono::Utc::now().with_timezone(&wib),
    )
    .await?;
    assert_eq!(claim.settlement_id, settlement_a);
    assert_eq!(claim.count, 2);
    assert_eq!(claim.amount, 10000);

    let (claimed_settlement_payout, claimed_settlement_status): (Option<i64>, String) =
        sqlx::query_as("SELECT payout_id, status::text FROM settlements WHERE id = $1")
            .bind(settlement_a)
            .fetch_one(&pool)
            .await?;
    assert_eq!(claimed_settlement_payout, Some(claim.payout_id));
    assert_eq!(claimed_settlement_status, "ready");

    // Cleanup
    let all_vouchers = [v_a1, v_a2, v_issued, v_b1, v_paid, v_payout];
    let all_staff = [
        staff_a1,
        staff_a2,
        staff_a3,
        staff_b1,
        staff_paid,
        staff_payout,
    ];
    let all_tenants = [tenant_a, tenant_b, tenant_paid, tenant_payout];

    let _ = sqlx::query("DELETE FROM vouchers WHERE id = ANY($1)")
        .bind(&all_vouchers)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE tenant_id = ANY($1)")
        .bind(&all_tenants)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = ANY($1)")
        .bind(&all_tenants)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(finance_user_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = ANY($1)")
        .bind(&all_staff)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = ANY($1)")
        .bind(&all_tenants)
        .execute(&pool)
        .await;

    Ok(())
}

async fn cleanup_close_day_audit_window(
    pool: &PgPool,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "DELETE FROM audit_log WHERE action = 'CLOSE_DAY' AND detail->>'business_date' BETWEEN $1 AND $2",
    )
    .bind(from.to_string())
    .bind(to.to_string())
    .execute(pool)
    .await?;
    Ok(())
}

// Close-day catch-up: data kemarin (issued + used tanpa settlement) harus
// tertutup saat job dijalankan sesudah 16:05 hari ini.
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_close_day_catch_up_closes_yesterday_after_cutoff(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = NaiveDate::from_ymd_opt(2032, 3, 10).unwrap();
    let yesterday = NaiveDate::from_ymd_opt(2032, 3, 9).unwrap();
    let now = today
        .and_hms_opt(17, 5, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();
    let window_start = today - chrono::Duration::days(7);
    cleanup_close_day_audit_window(&pool, window_start, today).await?;

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'CU-A', 'Owner CU', 'BCA', '111', true) RETURNING id",
    )
    .bind(format!("Stan Catch Up A {}", uid))
    .fetch_one(&pool)
    .await?;

    let cashier_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (username, display_name, password_hash, role, tenant_id) VALUES ($1, 'Kasir CU', 'dummy', 'tenant', $2) RETURNING id",
    )
    .bind(format!("cashier_cu_{}", uid))
    .bind(tenant_id)
    .fetch_one(&pool)
    .await?;

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'Staff CU', $2, 'IT', true) RETURNING id",
    )
    .bind(format!("CU-{}", uid))
    .bind(format!("staff_cu_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let staff_issued_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'Staff CU Issued', $2, 'IT', true) RETURNING id",
    )
    .bind(format!("CU-ISS-{}", uid))
    .bind(format!("staff_cu_iss_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let v_used: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status, used_by_tenant_id, scanned_by_user_id, used_at)
        VALUES ($1, $2, 5000, $3, $4, now() - interval '2 days', now() - interval '1 day', 'used', $5, $6, now() - interval '1 day')
        RETURNING id
        "#,
    )
    .bind(staff_id)
    .bind(yesterday)
    .bind(crypto::hash_token(&format!("cu_used_tok_{}", uid)))
    .bind(crypto::hash_token(&format!("cu_used_sc_{}", uid)))
    .bind(tenant_id)
    .bind(cashier_id)
    .fetch_one(&pool)
    .await?;

    let v_issued: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status)
        VALUES ($1, $2, 5000, $3, $4, now() - interval '1 hour', now() + interval '1 hour', 'issued')
        RETURNING id
        "#,
    )
    .bind(staff_issued_id)
    .bind(yesterday)
    .bind(crypto::hash_token(&format!("cu_issued_tok_{}", uid)))
    .bind(crypto::hash_token(&format!("cu_issued_sc_{}", uid)))
    .fetch_one(&pool)
    .await?;

    let result = run_close_day_at(&pool, None, now).await?;
    assert!(
        result.failures.is_empty(),
        "Close-day catch-up tidak boleh gagal: {:?}",
        result.failures
    );
    assert!(
        result
            .closed
            .iter()
            .any(|s| s.business_date == yesterday.to_string()),
        "Kemarin harus tertutup dalam catch-up"
    );

    let used_status: String =
        sqlx::query_scalar("SELECT status::text FROM vouchers WHERE id = $1")
            .bind(v_used)
            .fetch_one(&pool)
            .await?;
    assert_eq!(used_status, "used");
    let issued_status: String =
        sqlx::query_scalar("SELECT status::text FROM vouchers WHERE id = $1")
            .bind(v_issued)
            .fetch_one(&pool)
            .await?;
    assert_eq!(issued_status, "expired");

    let settlement: Option<(String, i32, i32)> = sqlx::query_as(
        "SELECT status::text, voucher_count, total_amount FROM settlements WHERE tenant_id = $1 AND business_date = $2",
    )
    .bind(tenant_id)
    .bind(yesterday)
    .fetch_optional(&pool)
    .await?;
    let (status, count, amount) = settlement.expect("Settlement kemarin harus terbentuk");
    assert_eq!(status, "ready");
    assert_eq!(count, 1);
    assert_eq!(amount, 5000);

    let claimed_settlement_id: Option<i64> =
        sqlx::query_scalar("SELECT settlement_id FROM vouchers WHERE id = $1")
            .bind(v_used)
            .fetch_one(&pool)
            .await?;
    assert!(
        claimed_settlement_id.is_some(),
        "Voucher used harus terhubung ke settlement"
    );

    let _ = sqlx::query("DELETE FROM vouchers WHERE id = ANY($1)")
        .bind(&[v_used, v_issued])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(cashier_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = ANY($1)")
        .bind(&[staff_id, staff_issued_id])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = cleanup_close_day_audit_window(&pool, window_start, today).await;

    Ok(())
}

// Close-day catch-up: hari ini sebelum 16:05 WIB tidak boleh disentuh.
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_close_day_catch_up_skips_today_before_cutoff(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = NaiveDate::from_ymd_opt(2032, 4, 14).unwrap();
    let now = today
        .and_hms_opt(10, 0, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();
    let window_start = today - chrono::Duration::days(7);
    cleanup_close_day_audit_window(&pool, window_start, today).await?;

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'Staff CU Cutoff', $2, 'IT', true) RETURNING id",
    )
    .bind(format!("CU-CUT-{}", uid))
    .bind(format!("staff_cu_cut_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let v_today: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status)
        VALUES ($1, $2, 5000, $3, $4, now() - interval '1 hour', now() + interval '1 hour', 'issued')
        RETURNING id
        "#,
    )
    .bind(staff_id)
    .bind(today)
    .bind(crypto::hash_token(&format!("cu_cut_tok_{}", uid)))
    .bind(crypto::hash_token(&format!("cu_cut_sc_{}", uid)))
    .fetch_one(&pool)
    .await?;

    let result = run_close_day_at(&pool, None, now).await?;
    assert!(
        result.failures.is_empty(),
        "Close-day sebelum cutoff tidak boleh gagal: {:?}",
        result.failures
    );
    assert!(
        !result
            .closed
            .iter()
            .any(|s| s.business_date == today.to_string()),
        "Hari ini sebelum 16:05 tidak boleh ditutup"
    );

    let audit_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'CLOSE_DAY' AND detail->>'business_date' = $1",
    )
    .bind(today.to_string())
    .fetch_one(&pool)
    .await?;
    assert_eq!(audit_count, 0, "Tidak boleh ada audit CLOSE_DAY untuk hari ini");

    let status: String = sqlx::query_scalar("SELECT status::text FROM vouchers WHERE id = $1")
        .bind(v_today)
        .fetch_one(&pool)
        .await?;
    assert_eq!(
        status, "issued",
        "Voucher issued hari ini tidak boleh di-expire sebelum 16:05"
    );

    let _ = sqlx::query("DELETE FROM vouchers WHERE id = $1")
        .bind(v_today)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff_id)
        .execute(&pool)
        .await;
    let _ = cleanup_close_day_audit_window(&pool, window_start, today).await;

    Ok(())
}

// Close-day catch-up: akhir pekan dan hari libur dilewati.
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_close_day_catch_up_skips_weekend_and_holiday(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let monday = NaiveDate::from_ymd_opt(2033, 6, 13).unwrap();
    let friday_holiday = NaiveDate::from_ymd_opt(2033, 6, 10).unwrap();
    let saturday = NaiveDate::from_ymd_opt(2033, 6, 11).unwrap();
    let sunday = NaiveDate::from_ymd_opt(2033, 6, 12).unwrap();
    let now = monday
        .and_hms_opt(17, 5, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();
    let window_start = monday - chrono::Duration::days(7);
    cleanup_close_day_audit_window(&pool, window_start, monday).await?;

    sqlx::query(
        "INSERT INTO holidays (date, description) VALUES ($1, $2) ON CONFLICT (date) DO UPDATE SET description = EXCLUDED.description",
    )
    .bind(friday_holiday)
    .bind(format!("Libur Uji Catch Up {}", uid))
    .execute(&pool)
    .await?;

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'Staff CU Weekend', $2, 'IT', true) RETURNING id",
    )
    .bind(format!("CU-WK-{}", uid))
    .bind(format!("staff_cu_wk_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let mut skipped_vouchers = Vec::new();
    for (idx, date) in [friday_holiday, saturday, sunday].iter().enumerate() {
        let vid: i64 = sqlx::query_scalar(
            r#"
            INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status)
            VALUES ($1, $2, 5000, $3, $4, now() - interval '1 hour', now() + interval '1 hour', 'issued')
            RETURNING id
            "#,
        )
        .bind(staff_id)
        .bind(*date)
        .bind(crypto::hash_token(&format!("cu_wk_tok_{}_{}", idx, uid)))
        .bind(crypto::hash_token(&format!("cu_wk_sc_{}_{}", idx, uid)))
        .fetch_one(&pool)
        .await?;
        skipped_vouchers.push(vid);
    }

    let result = run_close_day_at(&pool, None, now).await?;
    assert!(
        result.failures.is_empty(),
        "Close-day catch-up tidak boleh gagal: {:?}",
        result.failures
    );
    assert!(
        result
            .closed
            .iter()
            .any(|s| s.business_date == monday.to_string()),
        "Hari kerja (Senin) harus ditutup"
    );

    for date in [friday_holiday, saturday, sunday].iter() {
        assert!(
            !result
                .closed
                .iter()
                .any(|s| s.business_date == date.to_string()),
            "Tanggal {} tidak boleh ditutup",
            date
        );
        let audit_count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM audit_log WHERE action = 'CLOSE_DAY' AND detail->>'business_date' = $1",
        )
        .bind(date.to_string())
        .fetch_one(&pool)
        .await?;
        assert_eq!(audit_count, 0, "Tidak boleh ada audit CLOSE_DAY untuk {}", date);
    }

    for vid in &skipped_vouchers {
        let status: String = sqlx::query_scalar("SELECT status::text FROM vouchers WHERE id = $1")
            .bind(*vid)
            .fetch_one(&pool)
            .await?;
        assert_eq!(
            status, "issued",
            "Voucher pada akhir pekan/hari libur tidak boleh di-expire"
        );
    }

    let _ = sqlx::query("DELETE FROM vouchers WHERE id = ANY($1)")
        .bind(&skipped_vouchers)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM holidays WHERE date = $1")
        .bind(friday_holiday)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff_id)
        .execute(&pool)
        .await;
    let _ = cleanup_close_day_audit_window(&pool, window_start, monday).await;

    Ok(())
}

// Close-day catch-up idempotent: dijalankan dua kali tidak menggandakan settlement.
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_close_day_catch_up_idempotent_no_duplicate_settlements(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = NaiveDate::from_ymd_opt(2034, 5, 10).unwrap();
    let yesterday = NaiveDate::from_ymd_opt(2034, 5, 9).unwrap();
    let now = today
        .and_hms_opt(17, 5, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();
    let window_start = today - chrono::Duration::days(7);
    cleanup_close_day_audit_window(&pool, window_start, today).await?;

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'CU-I', 'Owner CI', 'BCA', '222', true) RETURNING id",
    )
    .bind(format!("Stan Catch Up Idem {}", uid))
    .fetch_one(&pool)
    .await?;

    let cashier_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (username, display_name, password_hash, role, tenant_id) VALUES ($1, 'Kasir CI', 'dummy', 'tenant', $2) RETURNING id",
    )
    .bind(format!("cashier_ci_{}", uid))
    .bind(tenant_id)
    .fetch_one(&pool)
    .await?;

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'Staff CI', $2, 'IT', true) RETURNING id",
    )
    .bind(format!("CI-{}", uid))
    .bind(format!("staff_ci_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let v_used: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status, used_by_tenant_id, scanned_by_user_id, used_at)
        VALUES ($1, $2, 5000, $3, $4, now() - interval '2 days', now() - interval '1 day', 'used', $5, $6, now() - interval '1 day')
        RETURNING id
        "#,
    )
    .bind(staff_id)
    .bind(yesterday)
    .bind(crypto::hash_token(&format!("ci_used_tok_{}", uid)))
    .bind(crypto::hash_token(&format!("ci_used_sc_{}", uid)))
    .bind(tenant_id)
    .bind(cashier_id)
    .fetch_one(&pool)
    .await?;

    let first = run_close_day_at(&pool, None, now).await?;
    assert!(
        first.failures.is_empty(),
        "Close-day catch-up pertama tidak boleh gagal: {:?}",
        first.failures
    );

    let count_after_first: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM settlements WHERE tenant_id = $1 AND business_date = $2",
    )
    .bind(tenant_id)
    .bind(yesterday)
    .fetch_one(&pool)
    .await?;
    assert_eq!(count_after_first, 1, "Settlement kemarin harus terbentuk satu kali");

    let audit_after_first: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'CLOSE_DAY' AND detail->>'business_date' = $1",
    )
    .bind(yesterday.to_string())
    .fetch_one(&pool)
    .await?;
    assert_eq!(audit_after_first, 1);

    let second = run_close_day_at(&pool, None, now).await?;
    assert!(
        second.failures.is_empty(),
        "Close-day catch-up kedua tidak boleh gagal: {:?}",
        second.failures
    );

    let count_after_second: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM settlements WHERE tenant_id = $1 AND business_date = $2",
    )
    .bind(tenant_id)
    .bind(yesterday)
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        count_after_second, 1,
        "Close-day ulang tidak boleh menggandakan settlement"
    );

    let audit_after_second: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'CLOSE_DAY' AND detail->>'business_date' = $1",
    )
    .bind(yesterday.to_string())
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        audit_after_second, 1,
        "Tanggal yang sudah tertutup tidak perlu ditulis ulang"
    );

    let _ = sqlx::query("DELETE FROM vouchers WHERE id = $1")
        .bind(v_used)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(cashier_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = cleanup_close_day_audit_window(&pool, window_start, today).await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Cancel stale payouts: pending >15 menit dibatalkan & settlement bisa diklaim
// ulang; pending <15 menit dan transferred tidak berubah; idempoten.
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_cancel_stale_payouts_idempotent_and_reclaimable(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let business_date = NaiveDate::from_ymd_opt(2019, 7, 16).unwrap();

    let finance_user_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO users (microsoft_oid, display_name, role)
        VALUES (gen_random_uuid(), 'Finance Cancel Stale', 'finance')
        RETURNING id
        "#,
    )
    .fetch_one(&pool)
    .await?;

    let tenant_stale: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'CS-S', 'Owner S', 'BCA', '111', true) RETURNING id",
    )
    .bind(format!("Stan Cancel Stale {}", uid))
    .fetch_one(&pool)
    .await?;
    let tenant_fresh: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'CS-F', 'Owner F', 'BCA', '222', true) RETURNING id",
    )
    .bind(format!("Stan Cancel Fresh {}", uid))
    .fetch_one(&pool)
    .await?;
    let tenant_transferred: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'CS-T', 'Owner T', 'BCA', '333', true) RETURNING id",
    )
    .bind(format!("Stan Cancel Transferred {}", uid))
    .fetch_one(&pool)
    .await?;

    let staff_stale: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'CS Stale', $2, 'IT', true) RETURNING id",
    )
    .bind(format!("CS-S-{}", uid))
    .bind(format!("cs_stale_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let payout_stale: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, created_at) VALUES (NULL, $1, 5000, 'pending'::payout_status, $2, now() - interval '16 minutes') RETURNING id",
    )
    .bind(tenant_stale)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;
    let payout_fresh: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, created_at) VALUES (NULL, $1, 5000, 'pending'::payout_status, $2, now() - interval '5 minutes') RETURNING id",
    )
    .bind(tenant_fresh)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;
    let payout_transferred: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, created_at) VALUES (NULL, $1, 5000, 'transferred'::payout_status, $2, now() - interval '60 minutes') RETURNING id",
    )
    .bind(tenant_transferred)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;

    let settlement_stale: i64 = sqlx::query_scalar(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id) VALUES ($1, $2, 1, 5000, 'ready'::settlement_status, $3) RETURNING id",
    )
    .bind(tenant_stale)
    .bind(business_date)
    .bind(payout_stale)
    .fetch_one(&pool)
    .await?;
    let settlement_fresh: i64 = sqlx::query_scalar(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id) VALUES ($1, $2, 1, 5000, 'ready'::settlement_status, $3) RETURNING id",
    )
    .bind(tenant_fresh)
    .bind(business_date)
    .bind(payout_fresh)
    .fetch_one(&pool)
    .await?;
    let settlement_transferred: i64 = sqlx::query_scalar(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id) VALUES ($1, $2, 1, 5000, 'paid'::settlement_status, $3) RETURNING id",
    )
    .bind(tenant_transferred)
    .bind(business_date)
    .bind(payout_transferred)
    .fetch_one(&pool)
    .await?;

    let voucher_stale: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status, used_by_tenant_id, scanned_by_user_id, used_at, settlement_id)
        VALUES ($1, $2, 5000, $3, $4, now() - interval '2 days', now() - interval '1 day', 'used', $5, $6, now() - interval '1 day', $7)
        RETURNING id
        "#,
    )
    .bind(staff_stale)
    .bind(business_date)
    .bind(crypto::hash_token(&format!("cs_stale_{}_token", uid)))
    .bind(crypto::hash_token(&format!("cs_stale_{}_short", uid)))
    .bind(tenant_stale)
    .bind(finance_user_id)
    .bind(settlement_stale)
    .fetch_one(&pool)
    .await?;

    let first = run_cancel_stale_payouts(&pool).await?;
    assert!(first.cancelled_count >= 1, "Payout stale harus dibatalkan");

    let stale_status: String = sqlx::query_scalar("SELECT status::text FROM payouts WHERE id = $1")
        .bind(payout_stale)
        .fetch_one(&pool)
        .await?;
    assert_eq!(stale_status, "cancelled");
    let stale_reason: Option<String> =
        sqlx::query_scalar("SELECT cancelled_reason FROM payouts WHERE id = $1")
            .bind(payout_stale)
            .fetch_one(&pool)
            .await?;
    assert!(stale_reason.is_some(), "Alasan pembatalan harus tercatat");

    let (stale_settlement_status, stale_settlement_payout): (String, Option<i64>) =
        sqlx::query_as("SELECT status::text, payout_id FROM settlements WHERE id = $1")
            .bind(settlement_stale)
            .fetch_one(&pool)
            .await?;
    assert_eq!(stale_settlement_status, "ready");
    assert!(
        stale_settlement_payout.is_none(),
        "payout_id settlement harus dikosongkan"
    );
    let stale_voucher_settlement: Option<i64> =
        sqlx::query_scalar("SELECT settlement_id FROM vouchers WHERE id = $1")
            .bind(voucher_stale)
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        stale_voucher_settlement,
        Some(settlement_stale),
        "Voucher harus tetap ter-link ke settlement"
    );

    let fresh_status: String = sqlx::query_scalar("SELECT status::text FROM payouts WHERE id = $1")
        .bind(payout_fresh)
        .fetch_one(&pool)
        .await?;
    assert_eq!(
        fresh_status, "pending",
        "Payout <15 menit tidak boleh diubah"
    );
    let fresh_settlement_payout: Option<i64> =
        sqlx::query_scalar("SELECT payout_id FROM settlements WHERE id = $1")
            .bind(settlement_fresh)
            .fetch_one(&pool)
            .await?;
    assert_eq!(fresh_settlement_payout, Some(payout_fresh));

    let transferred_status: String =
        sqlx::query_scalar("SELECT status::text FROM payouts WHERE id = $1")
            .bind(payout_transferred)
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        transferred_status, "transferred",
        "Payout transferred tidak boleh diubah"
    );
    let (transferred_settlement_status, transferred_settlement_payout): (String, Option<i64>) =
        sqlx::query_as("SELECT status::text, payout_id FROM settlements WHERE id = $1")
            .bind(settlement_transferred)
            .fetch_one(&pool)
            .await?;
    assert_eq!(transferred_settlement_status, "paid");
    assert_eq!(transferred_settlement_payout, Some(payout_transferred));

    let second = run_cancel_stale_payouts(&pool).await?;
    assert_eq!(second.cancelled_count, 0, "Jalan kedua harus idempoten");

    let stale_status2: String =
        sqlx::query_scalar("SELECT status::text FROM payouts WHERE id = $1")
            .bind(payout_stale)
            .fetch_one(&pool)
            .await?;
    let fresh_status2: String =
        sqlx::query_scalar("SELECT status::text FROM payouts WHERE id = $1")
            .bind(payout_fresh)
            .fetch_one(&pool)
            .await?;
    let transferred_status2: String =
        sqlx::query_scalar("SELECT status::text FROM payouts WHERE id = $1")
            .bind(payout_transferred)
            .fetch_one(&pool)
            .await?;
    assert_eq!(stale_status2, "cancelled");
    assert_eq!(fresh_status2, "pending");
    assert_eq!(transferred_status2, "transferred");

    // Settlement yang dilepas harus bisa diklaim ulang, voucher tetap ter-link.
    let claim = claim_payout(
        &pool,
        tenant_stale,
        business_date,
        finance_user_id,
        Utc::now().with_timezone(&wib),
    )
    .await?;
    assert_eq!(claim.settlement_id, settlement_stale);
    assert_eq!(claim.count, 1);
    assert_eq!(claim.amount, 5000);

    let (reclaimed_status, reclaimed_payout): (String, Option<i64>) =
        sqlx::query_as("SELECT status::text, payout_id FROM settlements WHERE id = $1")
            .bind(settlement_stale)
            .fetch_one(&pool)
            .await?;
    assert_eq!(reclaimed_status, "ready");
    assert_eq!(reclaimed_payout, Some(claim.payout_id));

    // Cleanup
    let all_tenants = [tenant_stale, tenant_fresh, tenant_transferred];
    let _ = sqlx::query("DELETE FROM vouchers WHERE id = $1")
        .bind(voucher_stale)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE tenant_id = ANY($1)")
        .bind(&all_tenants)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = ANY($1)")
        .bind(&all_tenants)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(finance_user_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff_stale)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = ANY($1)")
        .bind(&all_tenants)
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Cancel stale payouts vs konfirmasi: hanya satu pemenang, status payout dan
// settlement harus tetap konsisten (tidak ada status ganda/tercampur).
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_cancel_stale_payouts_race_with_confirm_single_winner(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let business_date = NaiveDate::from_ymd_opt(2019, 7, 17).unwrap();

    let finance_user_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO users (microsoft_oid, display_name, role)
        VALUES (gen_random_uuid(), 'Finance Cancel Race', 'finance')
        RETURNING id
        "#,
    )
    .fetch_one(&pool)
    .await?;

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'CS-R', 'Owner R', 'BCA', '444', true) RETURNING id",
    )
    .bind(format!("Stan Cancel Race {}", uid))
    .fetch_one(&pool)
    .await?;

    let payout_id: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, created_at) VALUES (NULL, $1, 5000, 'pending'::payout_status, $2, now() - interval '16 minutes') RETURNING id",
    )
    .bind(tenant_id)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;

    let settlement_id: i64 = sqlx::query_scalar(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id) VALUES ($1, $2, 1, 5000, 'ready'::settlement_status, $3) RETURNING id",
    )
    .bind(tenant_id)
    .bind(business_date)
    .bind(payout_id)
    .fetch_one(&pool)
    .await?;

    // Transaksi mirip handler confirm: lock payout, update bersyarat status pending,
    // lalu tandai settlement paid hanya jika payout berhasil diubah.
    let confirm_like = async {
        let mut tx = pool.begin().await?;
        let status: Option<String> =
            sqlx::query_scalar("SELECT status::text FROM payouts WHERE id = $1 FOR UPDATE")
                .bind(payout_id)
                .fetch_optional(&mut *tx)
                .await?;

        if status.as_deref() == Some("pending") {
            let upd = sqlx::query(
                "UPDATE payouts SET status = 'transferred'::payout_status, confirmed_at = now() WHERE id = $1 AND status = 'pending'",
            )
            .bind(payout_id)
            .execute(&mut *tx)
            .await?;

            if upd.rows_affected() == 1 {
                sqlx::query(
                    "UPDATE settlements SET status = 'paid'::settlement_status, payout_id = $1 WHERE payout_id = $1",
                )
                .bind(payout_id)
                .execute(&mut *tx)
                .await?;
            }
        }

        tx.commit().await?;
        Ok::<(), sqlx::Error>(())
    };

    let (cancel_res, confirm_res) = tokio::join!(run_cancel_stale_payouts(&pool), confirm_like);
    cancel_res.expect("Job cancel stale payouts harus selesai tanpa error");
    confirm_res.expect("Transaksi confirm-like harus selesai tanpa error");

    let final_status: String = sqlx::query_scalar("SELECT status::text FROM payouts WHERE id = $1")
        .bind(payout_id)
        .fetch_one(&pool)
        .await?;
    let (settlement_status, settlement_payout): (String, Option<i64>) =
        sqlx::query_as("SELECT status::text, payout_id FROM settlements WHERE id = $1")
            .bind(settlement_id)
            .fetch_one(&pool)
            .await?;

    match final_status.as_str() {
        "cancelled" => {
            assert_eq!(settlement_status, "ready");
            assert!(
                settlement_payout.is_none(),
                "Jika payout cancelled, settlement tidak boleh masih menunjuk payout"
            );
        }
        "transferred" => {
            assert_eq!(settlement_status, "paid");
            assert_eq!(
                settlement_payout,
                Some(payout_id),
                "Jika confirm menang, settlement harus paid dan tetap menunjuk payout"
            );
        }
        other => panic!("Status akhir tidak valid: {}", other),
    }

    // Cleanup
    let _ = sqlx::query("DELETE FROM settlements WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(finance_user_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

// ---------------------------------------------------------------------------
// Claim baru otomatis membatalkan payout pending basi (>15 menit) milik tenant
// yang sama, melepaskan settlement, dan menulis audit PAYOUT_CANCEL_STALE.
// ---------------------------------------------------------------------------
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_claim_payout_cancels_stale_pending_and_logs_audit(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let business_date = NaiveDate::from_ymd_opt(2019, 8, 1).unwrap();

    let finance_user_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO users (microsoft_oid, display_name, role)
        VALUES (gen_random_uuid(), 'Finance Stale Claim', 'finance')
        RETURNING id
        "#,
    )
    .fetch_one(&pool)
    .await?;

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'SC-S', 'Owner SC', 'BCA', '111', true) RETURNING id",
    )
    .bind(format!("Stan Stale Claim {}", uid))
    .fetch_one(&pool)
    .await?;

    let cashier_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, tenant_id, username, password_hash, display_name, is_active) VALUES ('tenant'::user_role, $1, $2, 'x', 'Kasir SC', true) RETURNING id",
    )
    .bind(tenant_id)
    .bind(format!("kasir_sc_{}", uid))
    .fetch_one(&pool)
    .await?;

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'Staff SC', $2, 'IT', true) RETURNING id",
    )
    .bind(format!("SC-{}", uid))
    .bind(format!("sc_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let stale_payout_id: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, created_at) VALUES (NULL, $1, 5000, 'pending'::payout_status, $2, now() - interval '20 minutes') RETURNING id",
    )
    .bind(tenant_id)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;

    let settlement_id: i64 = sqlx::query_scalar(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id) VALUES ($1, $2, 1, 5000, 'ready'::settlement_status, $3) RETURNING id",
    )
    .bind(tenant_id)
    .bind(business_date)
    .bind(stale_payout_id)
    .fetch_one(&pool)
    .await?;

    let voucher_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status, used_by_tenant_id, scanned_by_user_id, used_at, settlement_id)
        VALUES ($1, $2, 5000, $3, $4, now() - interval '2 days', now() - interval '1 day', 'used', $5, $6, now() - interval '1 day', $7)
        RETURNING id
        "#,
    )
    .bind(staff_id)
    .bind(business_date)
    .bind(crypto::hash_token(&format!("sc_stale_{}_token", uid)))
    .bind(crypto::hash_token(&format!("sc_stale_{}_short", uid)))
    .bind(tenant_id)
    .bind(cashier_id)
    .bind(settlement_id)
    .fetch_one(&pool)
    .await?;

    let claim = claim_payout(
        &pool,
        tenant_id,
        business_date,
        finance_user_id,
        Utc::now().with_timezone(&wib),
    )
    .await?;

    assert_eq!(claim.settlement_id, settlement_id);
    assert_eq!(claim.count, 1);
    assert_eq!(claim.amount, 5000);
    assert_ne!(claim.payout_id, stale_payout_id);

    let (old_status, old_reason): (String, Option<String>) =
        sqlx::query_as("SELECT status::text, cancelled_reason FROM payouts WHERE id = $1")
            .bind(stale_payout_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(old_status, "cancelled");
    assert_eq!(
        old_reason.as_deref(),
        Some("Kedaluwarsa otomatis saat klaim baru")
    );

    let new_status: String = sqlx::query_scalar("SELECT status::text FROM payouts WHERE id = $1")
        .bind(claim.payout_id)
        .fetch_one(&pool)
        .await?;
    assert_eq!(new_status, "pending");

    let (settlement_status, settlement_payout): (String, Option<i64>) =
        sqlx::query_as("SELECT status::text, payout_id FROM settlements WHERE id = $1")
            .bind(settlement_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(settlement_status, "ready");
    assert_eq!(settlement_payout, Some(claim.payout_id));

    let voucher_settlement: Option<i64> =
        sqlx::query_scalar("SELECT settlement_id FROM vouchers WHERE id = $1")
            .bind(voucher_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(voucher_settlement, Some(settlement_id));

    let audit_payout_id: Option<String> = sqlx::query_scalar(
        "SELECT detail->'payouts'->0->>'payout_id' FROM audit_log WHERE action = 'PAYOUT_CANCEL_STALE' AND user_id = $1 AND detail->>'tenant_id' = $2 ORDER BY id DESC LIMIT 1",
    )
    .bind(finance_user_id)
    .bind(tenant_id.to_string())
    .fetch_optional(&pool)
    .await?;
    assert_eq!(
        audit_payout_id,
        Some(stale_payout_id.to_string()),
        "Audit PAYOUT_CANCEL_STALE harus mencatat payout basi yang dibatalkan"
    );

    let _ = sqlx::query(
        "DELETE FROM audit_log WHERE action = 'PAYOUT_CANCEL_STALE' AND user_id = $1",
    )
    .bind(finance_user_id)
    .execute(&pool)
    .await;
    let _ = sqlx::query("DELETE FROM vouchers WHERE id = $1")
        .bind(voucher_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind(&[finance_user_id, cashier_id])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

// ---------------------------------------------------------------------------
// Payout pending segar (<15 menit) tetap memblokir klaim baru dengan 409.
// ---------------------------------------------------------------------------
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_claim_payout_fresh_pending_still_blocks_409(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let business_date = NaiveDate::from_ymd_opt(2019, 8, 2).unwrap();

    let finance_user_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO users (microsoft_oid, display_name, role)
        VALUES (gen_random_uuid(), 'Finance Fresh Claim', 'finance')
        RETURNING id
        "#,
    )
    .fetch_one(&pool)
    .await?;

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'SC-F', 'Owner FC', 'BCA', '222', true) RETURNING id",
    )
    .bind(format!("Stan Fresh Claim {}", uid))
    .fetch_one(&pool)
    .await?;

    let cashier_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, tenant_id, username, password_hash, display_name, is_active) VALUES ('tenant'::user_role, $1, $2, 'x', 'Kasir FC', true) RETURNING id",
    )
    .bind(tenant_id)
    .bind(format!("kasir_fc_{}", uid))
    .fetch_one(&pool)
    .await?;

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'Staff FC', $2, 'IT', true) RETURNING id",
    )
    .bind(format!("FC-{}", uid))
    .bind(format!("fc_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let fresh_payout_id: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, created_at) VALUES (NULL, $1, 5000, 'pending'::payout_status, $2, now() - interval '5 minutes') RETURNING id",
    )
    .bind(tenant_id)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;

    let settlement_id: i64 = sqlx::query_scalar(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id) VALUES ($1, $2, 1, 5000, 'ready'::settlement_status, $3) RETURNING id",
    )
    .bind(tenant_id)
    .bind(business_date)
    .bind(fresh_payout_id)
    .fetch_one(&pool)
    .await?;

    let voucher_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status, used_by_tenant_id, scanned_by_user_id, used_at, settlement_id)
        VALUES ($1, $2, 5000, $3, $4, now() - interval '2 days', now() - interval '1 day', 'used', $5, $6, now() - interval '1 day', $7)
        RETURNING id
        "#,
    )
    .bind(staff_id)
    .bind(business_date)
    .bind(crypto::hash_token(&format!("sc_fresh_{}_token", uid)))
    .bind(crypto::hash_token(&format!("sc_fresh_{}_short", uid)))
    .bind(tenant_id)
    .bind(cashier_id)
    .bind(settlement_id)
    .fetch_one(&pool)
    .await?;

    let res = claim_payout(
        &pool,
        tenant_id,
        business_date,
        finance_user_id,
        Utc::now().with_timezone(&wib),
    )
    .await;
    match res {
        Err(ClaimError::Conflict(_)) => {}
        other => panic!("Klaim harus ditolak 409 Conflict, tapi hasil: {:?}", other),
    }

    let (fresh_status, fresh_reason): (String, Option<String>) =
        sqlx::query_as("SELECT status::text, cancelled_reason FROM payouts WHERE id = $1")
            .bind(fresh_payout_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(fresh_status, "pending");
    assert!(fresh_reason.is_none());

    let payout_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM payouts WHERE tenant_id = $1")
            .bind(tenant_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(payout_count, 1, "Tidak boleh ada payout baru saat diblokir");

    let settlement_payout: Option<i64> =
        sqlx::query_scalar("SELECT payout_id FROM settlements WHERE id = $1")
            .bind(settlement_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(settlement_payout, Some(fresh_payout_id));

    let stale_audit_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'PAYOUT_CANCEL_STALE' AND detail->>'tenant_id' = $1",
    )
    .bind(tenant_id.to_string())
    .fetch_one(&pool)
    .await?;
    assert_eq!(stale_audit_count, 0);

    let _ = sqlx::query("DELETE FROM vouchers WHERE id = $1")
        .bind(voucher_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind(&[finance_user_id, cashier_id])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

// ---------------------------------------------------------------------------
// Pemisahan tugas: admin mendapat 403 pada claim & cancel, finance berhasil.
// ---------------------------------------------------------------------------
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_finance_payout_endpoints_reject_admin_403_and_allow_finance(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::middleware::from_fn_with_state;
    use axum::routing::post;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::{auth, finance};
    use voucher_kantin_backend::AppState;

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    let uid = unique_id();
    let business_date = NaiveDate::from_ymd_opt(2019, 8, 3).unwrap();
    let business_date_str = business_date.format("%Y-%m-%d").to_string();

    let finance_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', 'Finance SoD', true) RETURNING id",
    )
    .bind(format!("fin_sod_{}", uid))
    .fetch_one(&pool)
    .await?;

    let admin_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', 'Admin SoD', true) RETURNING id",
    )
    .bind(format!("adm_sod_{}", uid))
    .fetch_one(&pool)
    .await?;

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'SOD', 'Owner SoD', 'BCA', '333', true) RETURNING id",
    )
    .bind(format!("Stan SoD {}", uid))
    .fetch_one(&pool)
    .await?;

    let cashier_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, tenant_id, username, password_hash, display_name, is_active) VALUES ('tenant'::user_role, $1, $2, 'x', 'Kasir SoD', true) RETURNING id",
    )
    .bind(tenant_id)
    .bind(format!("kasir_sod_{}", uid))
    .fetch_one(&pool)
    .await?;

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'Staff SoD', $2, 'IT', true) RETURNING id",
    )
    .bind(format!("SOD-{}", uid))
    .bind(format!("sod_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let pending_payout_id: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, created_at) VALUES (NULL, $1, 5000, 'pending'::payout_status, $2, now()) RETURNING id",
    )
    .bind(tenant_id)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;

    let settlement_id: i64 = sqlx::query_scalar(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id) VALUES ($1, $2, 1, 5000, 'ready'::settlement_status, $3) RETURNING id",
    )
    .bind(tenant_id)
    .bind(business_date)
    .bind(pending_payout_id)
    .fetch_one(&pool)
    .await?;

    let voucher_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status, used_by_tenant_id, scanned_by_user_id, used_at, settlement_id)
        VALUES ($1, $2, 5000, $3, $4, now() - interval '2 days', now() - interval '1 day', 'used', $5, $6, now() - interval '1 day', $7)
        RETURNING id
        "#,
    )
    .bind(staff_id)
    .bind(business_date)
    .bind(crypto::hash_token(&format!("sod_{}_token", uid)))
    .bind(crypto::hash_token(&format!("sod_{}_short", uid)))
    .bind(tenant_id)
    .bind(cashier_id)
    .bind(settlement_id)
    .fetch_one(&pool)
    .await?;

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(30, 60),
        rate_limiter_short_code: RateLimiter::new(30, 60),
        rate_limiter_pair: RateLimiter::new(30, 60),
        rate_limiter_login: RateLimiter::new(30, 60),
    });

    let finance_routes = axum::Router::new()
        .route("/payouts/claim", post(finance::handle_finance_payout_claim))
        .route(
            "/payouts/:id/cancel",
            post(finance::handle_finance_payout_cancel),
        )
        .route_layer(from_fn_with_state(
            state.clone(),
            auth::finance_auth_middleware,
        ));
    let app = axum::Router::new()
        .nest("/api/finance", finance_routes)
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let now_unix = Utc::now().timestamp();
    let finance_cookie = format!(
        "finance_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: finance_user_id,
                display_name: "Finance SoD".to_string(),
                role: "finance".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 3600,
        )
    );
    let admin_cookie = format!(
        "admin_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: admin_user_id,
                display_name: "Admin SoD".to_string(),
                role: "admin".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 3600,
        )
    );

    let client = reqwest::Client::new();

    // Admin: cancel -> 403
    let r_admin_cancel = client
        .post(format!(
            "http://{}/api/finance/payouts/{}/cancel",
            addr, pending_payout_id
        ))
        .header(reqwest::header::COOKIE, &admin_cookie)
        .json(&serde_json::json!({ "reason": "Admin tidak berwenang" }))
        .send()
        .await?;
    assert_eq!(r_admin_cancel.status(), reqwest::StatusCode::FORBIDDEN);

    // Admin: claim -> 403
    let r_admin_claim = client
        .post(format!("http://{}/api/finance/payouts/claim", addr))
        .header(reqwest::header::COOKIE, &admin_cookie)
        .json(&serde_json::json!({ "tenantId": tenant_id, "date": business_date_str }))
        .send()
        .await?;
    assert_eq!(r_admin_claim.status(), reqwest::StatusCode::FORBIDDEN);

    let still_pending: String =
        sqlx::query_scalar("SELECT status::text FROM payouts WHERE id = $1")
            .bind(pending_payout_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(still_pending, "pending");

    // Finance: cancel -> 200
    let r_fin_cancel = client
        .post(format!(
            "http://{}/api/finance/payouts/{}/cancel",
            addr, pending_payout_id
        ))
        .header(reqwest::header::COOKIE, &finance_cookie)
        .json(&serde_json::json!({ "reason": "Dibatalkan Biro Keuangan" }))
        .send()
        .await?;
    assert_eq!(r_fin_cancel.status(), reqwest::StatusCode::OK);

    // Finance: claim -> 200 (settlement yang dilepas dapat diklaim ulang)
    let r_fin_claim = client
        .post(format!("http://{}/api/finance/payouts/claim", addr))
        .header(reqwest::header::COOKIE, &finance_cookie)
        .json(&serde_json::json!({ "tenantId": tenant_id, "date": business_date_str }))
        .send()
        .await?;
    assert_eq!(r_fin_claim.status(), reqwest::StatusCode::OK);
    let claim_json: serde_json::Value = r_fin_claim.json().await?;
    assert_eq!(claim_json["ok"], true);
    assert!(claim_json["payoutId"].as_i64().is_some());

    let (settlement_payout, payout_status): (Option<i64>, String) = sqlx::query_as(
        "SELECT s.payout_id, p.status::text FROM settlements s JOIN payouts p ON p.id = s.payout_id WHERE s.id = $1",
    )
    .bind(settlement_id)
    .fetch_one(&pool)
    .await?;
    assert_eq!(settlement_payout, claim_json["payoutId"].as_i64());
    assert_eq!(payout_status, "pending");

    srv.abort();

    let _ = sqlx::query("DELETE FROM audit_log WHERE user_id = ANY($1)")
        .bind(&[finance_user_id, admin_user_id])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM vouchers WHERE id = $1")
        .bind(voucher_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind(&[finance_user_id, admin_user_id, cashier_id])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Fase 2 - Item 1: Lockout akun login (5 gagal -> kunci 15 menit, reset saat
// sukses, pesan tetap generik, counter tidak bertambah saat terkunci, reset ke
// 1 saat salah setelah locked_until lewat).
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_user_login_lockout_rules() -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    db::ensure_user_lockout_migrations(&pool).await?;

    let uid = unique_id();
    let username = format!("lockout_admin_{}", uid);
    let password_ok = "SandiBenar#2026";
    let password_hash = crypto::hash_password(password_ok)?;

    let user_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO users (role, username, password_hash, display_name, is_active)
        VALUES ('admin'::user_role, $1, $2, $3, true)
        RETURNING id
        "#,
    )
    .bind(&username)
    .bind(&password_hash)
    .bind(format!("Lockout Admin {}", uid))
    .fetch_one(&pool)
    .await?;

    // Pesan error user tidak ada vs password salah harus sama-sama generik
    let missing_err = db::verify_user_login(&pool, "admin", &format!("tidak_ada_{}", uid), "x")
        .await
        .unwrap_err();
    assert_eq!(missing_err, "Username atau password salah");

    // 1. Gagal 3x -> counter naik 1..3, belum terkunci -> login sukses mereset ke 0
    for expected_fail in 1_i16..=3 {
        let err = db::verify_user_login(&pool, "admin", &username, "salah")
            .await
            .unwrap_err();
        assert_eq!(err, "Username atau password salah");

        let (fails, locked_until): (i16, Option<DateTime<Utc>>) =
            sqlx::query_as("SELECT failed_logins, locked_until FROM users WHERE id = $1")
                .bind(user_id)
                .fetch_one(&pool)
                .await?;
        assert_eq!(fails, expected_fail);
        assert!(locked_until.is_none());
    }

    let ok_user = db::verify_user_login(&pool, "admin", &username, password_ok)
        .await
        .expect("Login sukses sebelum 5x gagal harus diizinkan");
    assert_eq!(ok_user.id, user_id);

    let (fails_after_ok, locked_after_ok): (i16, Option<DateTime<Utc>>) =
        sqlx::query_as("SELECT failed_logins, locked_until FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(fails_after_ok, 0);
    assert!(locked_after_ok.is_none());

    // 2. Gagal 5x berturut-turut -> pada ke-5 locked_until terisi ~15 menit ke depan
    for expected_fail in 1_i16..=5 {
        let err = db::verify_user_login(&pool, "admin", &username, "salah-lagi")
            .await
            .unwrap_err();
        assert_eq!(err, "Username atau password salah");

        let (fails, locked_until): (i16, Option<DateTime<Utc>>) =
            sqlx::query_as("SELECT failed_logins, locked_until FROM users WHERE id = $1")
                .bind(user_id)
                .fetch_one(&pool)
                .await?;
        assert_eq!(fails, expected_fail);
        if expected_fail < 5 {
            assert!(locked_until.is_none());
        } else {
            let lu = locked_until.expect("Gagal ke-5 wajib mengisi locked_until");
            let diff_secs = (lu - Utc::now()).num_seconds();
            assert!(
                (14 * 60..=16 * 60).contains(&diff_secs),
                "locked_until harus sekitar 15 menit dari sekarang, dapat {} detik",
                diff_secs
            );
        }
    }

    let (_, locked_at_5): (i16, Option<DateTime<Utc>>) =
        sqlx::query_as("SELECT failed_logins, locked_until FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_one(&pool)
            .await?;

    // 3. Saat terkunci: password salah maupun BENAR ditolak generik, counter dan locked_until tidak berubah
    let err_locked_wrong = db::verify_user_login(&pool, "admin", &username, "masih-salah")
        .await
        .unwrap_err();
    assert_eq!(err_locked_wrong, "Username atau password salah");

    let err_locked_right = db::verify_user_login(&pool, "admin", &username, password_ok)
        .await
        .unwrap_err();
    assert_eq!(err_locked_right, "Username atau password salah");

    let (fails_while_locked, locked_while_locked): (i16, Option<DateTime<Utc>>) =
        sqlx::query_as("SELECT failed_logins, locked_until FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        fails_while_locked, 5,
        "Counter tidak boleh bertambah saat akun terkunci"
    );
    assert_eq!(
        locked_while_locked, locked_at_5,
        "locked_until tidak boleh bergeser saat akun masih terkunci"
    );

    // 4. Setelah locked_until lewat: percobaan salah pertama mereset failed_logins ke 1 & locked_until NULL
    sqlx::query("UPDATE users SET locked_until = now() - interval '1 second' WHERE id = $1")
        .bind(user_id)
        .execute(&pool)
        .await?;

    let err_after_expiry = db::verify_user_login(&pool, "admin", &username, "salah-setelah-lewat")
        .await
        .unwrap_err();
    assert_eq!(err_after_expiry, "Username atau password salah");

    let (fails_reset_1, locked_reset_1): (i16, Option<DateTime<Utc>>) =
        sqlx::query_as("SELECT failed_logins, locked_until FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        fails_reset_1, 1,
        "Setelah locked_until lewat, gagal berikutnya harus reset failed_logins ke 1"
    );
    assert!(locked_reset_1.is_none());

    // Percobaan salah biasa berikutnya menaikkan hitungan ke 2..4, lalu login sukses mereset ke 0
    for expected_fail in 2_i16..=4 {
        let _ = db::verify_user_login(&pool, "admin", &username, "salah-biasa")
            .await
            .unwrap_err();
        let (fails, locked_until): (i16, Option<DateTime<Utc>>) =
            sqlx::query_as("SELECT failed_logins, locked_until FROM users WHERE id = $1")
                .bind(user_id)
                .fetch_one(&pool)
                .await?;
        assert_eq!(fails, expected_fail);
        assert!(locked_until.is_none());
    }

    // Uji atomisitas di batas ke-5: beberapa request gagal paralel saat failed_logins=4 tidak boleh melampaui 5
    let (r1, r2, r3) = tokio::join!(
        db::verify_user_login(&pool, "admin", &username, "salah-paralel-1"),
        db::verify_user_login(&pool, "admin", &username, "salah-paralel-2"),
        db::verify_user_login(&pool, "admin", &username, "salah-paralel-3"),
    );
    assert!(r1.is_err() && r2.is_err() && r3.is_err());

    let (fails_concurrent, locked_concurrent): (i16, Option<DateTime<Utc>>) =
        sqlx::query_as("SELECT failed_logins, locked_until FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        fails_concurrent, 5,
        "Update atomik paralel tidak boleh membuat failed_logins > 5"
    );
    assert!(locked_concurrent.is_some());

    // 5. Setelah locked_until lewat, login dengan password benar sukses & reset ke 0 / NULL
    sqlx::query("UPDATE users SET locked_until = now() - interval '1 second' WHERE id = $1")
        .bind(user_id)
        .execute(&pool)
        .await?;

    let recovered = db::verify_user_login(&pool, "admin", &username, password_ok)
        .await
        .expect("Setelah locked_until lewat, password benar harus diizinkan");
    assert_eq!(recovered.id, user_id);

    let (fails_final, locked_final): (i16, Option<DateTime<Utc>>) =
        sqlx::query_as("SELECT failed_logins, locked_until FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(fails_final, 0);
    assert!(locked_final.is_none());

    // Cleanup
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&pool)
        .await;

    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_login_lockout_audit_once_and_generic_errors() -> Result<(), Box<dyn std::error::Error>>
{
    use axum::routing::post;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::auth;
    use voucher_kantin_backend::AppState;

    let (pool, mut base_cfg) = get_test_pool_and_cfg().await;
    db::ensure_user_lockout_migrations(&pool).await?;
    base_cfg.trust_proxy = true;

    let uid = unique_id();
    let username = format!("audit_lockout_{}", uid);
    let password_ok = "AuditLockout#2026";
    let password_hash = crypto::hash_password(password_ok)?;

    let user_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO users (role, username, password_hash, display_name, is_active)
        VALUES ('admin'::user_role, $1, $2, 'Audit Lockout', true)
        RETURNING id
        "#,
    )
    .bind(&username)
    .bind(&password_hash)
    .fetch_one(&pool)
    .await?;

    let _ = sqlx::query("DELETE FROM audit_log WHERE user_id = $1 AND action = 'LOGIN_LOCKED'")
        .bind(user_id)
        .execute(&pool)
        .await;

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: base_cfg,
        rate_limiter_code: RateLimiter::new(8, 60),
        rate_limiter_short_code: RateLimiter::new(10, 60),
        rate_limiter_pair: RateLimiter::new(8, 60),
        rate_limiter_login: RateLimiter::new(50, 60),
    });
    let app = axum::Router::new()
        .route("/api/auth/login", post(auth::handle_auth_login))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = reqwest::Client::new();
    let login = |identifier: String, password: String| {
        let client = client.clone();
        async move {
            let res = client
                .post(format!("http://{}/api/auth/login", addr))
                .header("x-real-ip", "203.0.113.77")
                .json(&serde_json::json!({
                    "role": "admin",
                    "email": identifier,
                    "password": password,
                }))
                .send()
                .await
                .unwrap();
            let status = res.status();
            let body: serde_json::Value = res.json().await.unwrap();
            (status, body)
        }
    };

    let generic = "Username atau password salah";

    let (s_missing, b_missing) = login(format!("tidak_ada_{}", uid), "x".to_string()).await;
    assert_eq!(s_missing, reqwest::StatusCode::UNAUTHORIZED);
    assert_eq!(b_missing["error"], generic);

    let (s_wrong, b_wrong) = login(username.clone(), "salah".to_string()).await;
    assert_eq!(s_wrong, reqwest::StatusCode::UNAUTHORIZED);
    assert_eq!(b_wrong["error"], generic);

    for _ in 2_i16..=5 {
        let (s, b) = login(username.clone(), "salah".to_string()).await;
        assert_eq!(s, reqwest::StatusCode::UNAUTHORIZED);
        assert_eq!(b["error"], generic);
    }

    let audit_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_log WHERE user_id = $1 AND action = 'LOGIN_LOCKED'",
    )
    .bind(user_id)
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        audit_count, 1,
        "audit LOGIN_LOCKED harus tepat satu setelah kegagalan ke-5"
    );

    let audit_ip: String = sqlx::query_scalar(
        "SELECT host(ip) FROM audit_log WHERE user_id = $1 AND action = 'LOGIN_LOCKED' ORDER BY id DESC LIMIT 1",
    )
    .bind(user_id)
    .fetch_one(&pool)
    .await?;
    assert_eq!(audit_ip, "203.0.113.77");

    let (s_locked, b_locked) = login(username.clone(), password_ok.to_string()).await;
    assert_eq!(s_locked, reqwest::StatusCode::UNAUTHORIZED);
    assert_eq!(b_locked["error"], generic);

    let audit_count_locked: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_log WHERE user_id = $1 AND action = 'LOGIN_LOCKED'",
    )
    .bind(user_id)
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        audit_count_locked, 1,
        "percobaan selagi terkunci tidak boleh menambah audit LOGIN_LOCKED"
    );

    let detail: String = sqlx::query_scalar(
        "SELECT detail::text FROM audit_log WHERE user_id = $1 AND action = 'LOGIN_LOCKED' ORDER BY id DESC LIMIT 1",
    )
    .bind(user_id)
    .fetch_one(&pool)
    .await?;
    assert!(
        !detail.contains(&username),
        "detail audit tidak boleh memuat identifier mentah"
    );
    assert!(
        !detail.contains("salah"),
        "detail audit tidak boleh memuat password"
    );
    assert!(
        !detail.contains(password_ok),
        "detail audit tidak boleh memuat password"
    );

    srv.abort();
    let _ = sqlx::query("DELETE FROM audit_log WHERE user_id = $1")
        .bind(user_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Fase 2 - Item 2: Atribut cookie sesi admin/finance (COOKIE_SAMESITE=strict|lax,
// default strict), clear-cookie-nya, oauth_state tetap Lax, Secure hanya non-dev.
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_auth_cookie_samesite_and_secure_attributes() -> Result<(), Box<dyn std::error::Error>>
{
    use axum::routing::{get, post};
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::auth;
    use voucher_kantin_backend::AppState;

    let (pool, base_cfg) = get_test_pool_and_cfg().await;
    db::ensure_user_lockout_migrations(&pool).await?;

    let uid = unique_id();
    let admin_username = format!("cookie_admin_{}", uid);
    let finance_username = format!("cookie_finance_{}", uid);
    let password_ok = "CookieTest#2026";
    let password_hash = crypto::hash_password(password_ok)?;

    let admin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, $2, 'Cookie Admin', true) RETURNING id",
    )
    .bind(&admin_username)
    .bind(&password_hash)
    .fetch_one(&pool)
    .await?;

    let finance_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, $2, 'Cookie Finance', true) RETURNING id",
    )
    .bind(&finance_username)
    .bind(&password_hash)
    .fetch_one(&pool)
    .await?;

    let spawn_app = |env: &str, samesite: &str| {
        let mut cfg = base_cfg.clone();
        cfg.env = env.to_string();
        cfg.cookie_samesite = samesite.to_string();
        cfg.cookie_secure = env != "dev";
        cfg.ms_client_id = Some("test-ms-client-id".to_string());
        cfg.ms_tenant_id = Some("11111111-1111-1111-1111-111111111111".into());
        cfg.ms_client_secret = Some("test-secret".into());
        cfg.ms_redirect_uri = Some("http://localhost:8080/auth/microsoft/callback".into());
        let state = Arc::new(AppState {
            pool: pool.clone(),
            config: cfg,
            rate_limiter_code: RateLimiter::new(8, 60),
            rate_limiter_short_code: RateLimiter::new(10, 60),
            rate_limiter_pair: RateLimiter::new(8, 60),
            rate_limiter_login: RateLimiter::new(50, 60),
        });
        axum::Router::new()
            .route("/api/auth/login", post(auth::handle_auth_login))
            .route("/api/auth/logout", post(auth::handle_auth_logout))
            .route("/auth/microsoft", get(auth::handle_microsoft_login))
            .with_state(state)
    };

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()?;

    let find_cookie = |headers: &reqwest::header::HeaderMap, name: &str| -> String {
        headers
            .get_all(reqwest::header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find(|s| s.starts_with(&format!("{}=", name)))
            .unwrap_or_else(|| panic!("Set-Cookie '{}' tidak ditemukan di {:?}", name, headers))
            .to_string()
    };

    // 1. Default strict + dev (HTTP): SameSite=Strict, HttpOnly, TIDAK ada Secure; oauth_state tetap Lax
    {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let app = spawn_app("dev", "strict");
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let res_login = client
            .post(format!("http://{}/api/auth/login", addr))
            .json(&serde_json::json!({
                "role": "admin",
                "email": admin_username,
                "password": password_ok,
            }))
            .send()
            .await?;
        assert_eq!(res_login.status(), reqwest::StatusCode::OK);
        let admin_c = find_cookie(res_login.headers(), "admin_sess");
        let fin_clear = find_cookie(res_login.headers(), "finance_sess");
        assert!(admin_c.contains("HttpOnly"));
        assert!(admin_c.contains("SameSite=Strict"));
        assert!(!admin_c.contains("Secure"));
        assert!(fin_clear.contains("HttpOnly"));
        assert!(fin_clear.contains("SameSite=Strict"));
        assert!(fin_clear.contains("Max-Age=-1"));
        assert!(!fin_clear.contains("Secure"));

        let res_logout = client
            .post(format!("http://{}/api/auth/logout", addr))
            .send()
            .await?;
        assert_eq!(res_logout.status(), reqwest::StatusCode::OK);
        let adm_out = find_cookie(res_logout.headers(), "admin_sess");
        let fin_out = find_cookie(res_logout.headers(), "finance_sess");
        assert!(
            adm_out.contains("SameSite=Strict")
                && adm_out.contains("Max-Age=-1")
                && !adm_out.contains("Secure")
        );
        assert!(
            fin_out.contains("SameSite=Strict")
                && fin_out.contains("Max-Age=-1")
                && !fin_out.contains("Secure")
        );

        let res_ms = client
            .get(format!("http://{}/auth/microsoft?role=admin", addr))
            .send()
            .await?;
        assert_eq!(res_ms.status(), reqwest::StatusCode::TEMPORARY_REDIRECT);
        let oauth_c = find_cookie(res_ms.headers(), "oauth_state");
        assert!(oauth_c.contains("HttpOnly"));
        assert!(oauth_c.contains("SameSite=Lax"));
        assert!(!oauth_c.contains("SameSite=Strict"));
        assert!(!oauth_c.contains("Secure"));

        srv.abort();
    }

    // 2. Non-dev (prod) + strict: SameSite=Strict + Secure untuk sesi & clear-cookie; oauth_state tetap Lax + Secure
    {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let app = spawn_app("prod", "strict");
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let res_login = client
            .post(format!("http://{}/api/auth/login", addr))
            .json(&serde_json::json!({
                "role": "finance",
                "email": finance_username,
                "password": password_ok,
            }))
            .send()
            .await?;
        assert_eq!(res_login.status(), reqwest::StatusCode::OK);
        let fin_c = find_cookie(res_login.headers(), "finance_sess");
        let adm_clear = find_cookie(res_login.headers(), "admin_sess");
        assert!(
            fin_c.contains("HttpOnly")
                && fin_c.contains("SameSite=Strict")
                && fin_c.contains("Secure")
        );
        assert!(
            adm_clear.contains("HttpOnly")
                && adm_clear.contains("SameSite=Strict")
                && adm_clear.contains("Secure")
                && adm_clear.contains("Max-Age=-1")
        );

        let res_logout = client
            .post(format!("http://{}/api/auth/logout", addr))
            .send()
            .await?;
        let adm_out = find_cookie(res_logout.headers(), "admin_sess");
        let fin_out = find_cookie(res_logout.headers(), "finance_sess");
        assert!(
            adm_out.contains("SameSite=Strict")
                && adm_out.contains("Secure")
                && adm_out.contains("Max-Age=-1")
        );
        assert!(
            fin_out.contains("SameSite=Strict")
                && fin_out.contains("Secure")
                && fin_out.contains("Max-Age=-1")
        );

        let res_ms = client
            .get(format!("http://{}/auth/microsoft?role=finance", addr))
            .send()
            .await?;
        assert_eq!(res_ms.status(), reqwest::StatusCode::TEMPORARY_REDIRECT);
        let oauth_c = find_cookie(res_ms.headers(), "oauth_state");
        assert!(oauth_c.contains("HttpOnly"));
        assert!(oauth_c.contains("SameSite=Lax"));
        assert!(!oauth_c.contains("SameSite=Strict"));
        assert!(oauth_c.contains("Secure"));

        srv.abort();
    }

    // 3. COOKIE_SAMESITE=lax + prod: cookie sesi & clear-cookie menjadi SameSite=Lax + Secure
    {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let app = spawn_app("prod", "lax");
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let res_login = client
            .post(format!("http://{}/api/auth/login", addr))
            .json(&serde_json::json!({
                "role": "admin",
                "email": admin_username,
                "password": password_ok,
            }))
            .send()
            .await?;
        assert_eq!(res_login.status(), reqwest::StatusCode::OK);
        let admin_c = find_cookie(res_login.headers(), "admin_sess");
        let fin_clear = find_cookie(res_login.headers(), "finance_sess");
        assert!(
            admin_c.contains("HttpOnly")
                && admin_c.contains("SameSite=Lax")
                && admin_c.contains("Secure")
        );
        assert!(
            fin_clear.contains("HttpOnly")
                && fin_clear.contains("SameSite=Lax")
                && fin_clear.contains("Secure")
                && fin_clear.contains("Max-Age=-1")
        );

        srv.abort();
    }

    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind(&[admin_id, finance_id])
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Item 4: ALLOW_PASSWORD_LOGIN=false menolak login password lebih awal tanpa
// verifikasi kredensial; saat true login normal tetap berfungsi.
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_allow_password_login_disabled_rejects_without_verification(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::routing::post;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::auth;
    use voucher_kantin_backend::AppState;

    let (pool, base_cfg) = get_test_pool_and_cfg().await;
    db::ensure_user_lockout_migrations(&pool).await?;

    let uid = unique_id();
    let username = format!("pwgate_admin_{}", uid);
    let password_ok = "PwGate#2026";
    let password_hash = crypto::hash_password(password_ok)?;

    let user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) \
         VALUES ('admin'::user_role, $1, $2, 'PwGate Admin', true) RETURNING id",
    )
    .bind(&username)
    .bind(&password_hash)
    .fetch_one(&pool)
    .await?;

    fn make_app(pool: PgPool, mut cfg: Config, allow_password_login: bool) -> axum::Router {
        cfg.env = "dev".to_string();
        cfg.allow_password_login = allow_password_login;
        let state = Arc::new(AppState {
            pool,
            config: cfg,
            rate_limiter_code: RateLimiter::new(8, 60),
            rate_limiter_short_code: RateLimiter::new(10, 60),
            rate_limiter_pair: RateLimiter::new(8, 60),
            rate_limiter_login: RateLimiter::new(50, 60),
        });
        axum::Router::new()
            .route("/api/auth/login", post(auth::handle_auth_login))
            .with_state(state)
    }

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()?;

    // 1. Dinonaktifkan: password benar sekalipun ditolak 403 tanpa Set-Cookie.
    {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let app = make_app(pool.clone(), base_cfg.clone(), false);
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let res = client
            .post(format!("http://{}/api/auth/login", addr))
            .json(&serde_json::json!({
                "role": "admin",
                "email": username,
                "password": password_ok,
            }))
            .send()
            .await?;
        assert_eq!(res.status(), reqwest::StatusCode::FORBIDDEN);
        assert_eq!(
            res.headers()
                .get_all(reqwest::header::SET_COOKIE)
                .iter()
                .count(),
            0,
            "login yang dinonaktifkan tidak boleh menerbitkan cookie sesi"
        );
        let body: serde_json::Value = res.json().await?;
        assert!(
            body["error"]
                .as_str()
                .unwrap_or_default()
                .to_lowercase()
                .contains("dinonaktifkan"),
            "pesan harus menjelaskan fitur dinonaktifkan: {}",
            body["error"]
        );

        srv.abort();
    }

    // 2. Diaktifkan kembali: password benar diterima dan cookie diterbitkan.
    {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let app = make_app(pool.clone(), base_cfg.clone(), true);
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let res = client
            .post(format!("http://{}/api/auth/login", addr))
            .json(&serde_json::json!({
                "role": "admin",
                "email": username,
                "password": password_ok,
            }))
            .send()
            .await?;
        assert_eq!(res.status(), reqwest::StatusCode::OK);
        let has_admin_cookie = res
            .headers()
            .get_all(reqwest::header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .any(|v| v.starts_with("admin_sess="));
        assert!(has_admin_cookie, "login aktif harus menerbitkan admin_sess");

        srv.abort();
    }

    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Fase 2 - Item 3: Sliding expiry (15 menit idle, batas absolut 8 jam),
// pengecualian endpoint polling GET & /api/auth/me, dan kompatibilitas token 4 bagian.
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_sliding_session_expiry_and_polling_exclusions(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::middleware::from_fn_with_state;
    use axum::routing::{get, post};
    use axum::Json;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
    use base64::Engine;
    use hmac::{Hmac, Mac};
    use sha2::Sha256;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::auth;
    use voucher_kantin_backend::AppState;

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    db::ensure_user_lockout_migrations(&pool).await?;
    cfg.env = "dev".to_string();
    cfg.cookie_samesite = "strict".to_string();

    let uid = unique_id();
    let admin_username = format!("slide_admin_{}", uid);
    let finance_username = format!("slide_finance_{}", uid);
    let password_ok = "SlidingPass#2026";
    let password_hash = crypto::hash_password(password_ok)?;

    let admin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, $2, 'Sliding Admin', true) RETURNING id",
    )
    .bind(&admin_username)
    .bind(&password_hash)
    .fetch_one(&pool)
    .await?;

    let finance_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, $2, 'Sliding Finance', true) RETURNING id",
    )
    .bind(&finance_username)
    .bind(&password_hash)
    .fetch_one(&pool)
    .await?;

    let qr_key = cfg.qr_key.clone();
    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg,
        rate_limiter_code: RateLimiter::new(8, 60),
        rate_limiter_short_code: RateLimiter::new(10, 60),
        rate_limiter_pair: RateLimiter::new(8, 60),
        rate_limiter_login: RateLimiter::new(50, 60),
    });

    async fn ok_json() -> Json<serde_json::Value> {
        Json(serde_json::json!({ "ok": true }))
    }

    let admin_routes = axum::Router::new()
        .route("/summary", get(ok_json))
        .route("/staff", get(ok_json).post(ok_json))
        .route("/tenants", get(ok_json))
        .route_layer(from_fn_with_state(
            state.clone(),
            auth::admin_auth_middleware,
        ));

    let employee_routes = axum::Router::new()
        .route("/api/employees/summary", get(ok_json))
        .route_layer(from_fn_with_state(
            state.clone(),
            auth::admin_auth_middleware,
        ));

    let finance_routes = axum::Router::new()
        .route("/summary", get(ok_json))
        .route("/payouts", get(ok_json))
        .route("/transactions", get(ok_json))
        .route_layer(from_fn_with_state(
            state.clone(),
            auth::finance_auth_middleware,
        ));

    let app = axum::Router::new()
        .route("/api/auth/login", post(auth::handle_auth_login))
        .route("/api/auth/me", get(auth::handle_auth_me))
        .nest("/api/admin", admin_routes)
        .merge(employee_routes)
        .nest("/api/finance", finance_routes)
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()?;

    let extract_set_cookies = |headers: &reqwest::header::HeaderMap| -> Vec<String> {
        headers
            .get_all(reqwest::header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok().map(|s| s.to_string()))
            .collect()
    };

    let parse_cookie_val = |set_cookie: &str, name: &str| -> String {
        let prefix = format!("{}=", name);
        set_cookie
            .strip_prefix(&prefix)
            .and_then(|rest| rest.split(';').next())
            .unwrap_or_else(|| panic!("Cookie '{}' tidak valid: {}", name, set_cookie))
            .to_string()
    };

    let parse_max_age = |set_cookie: &str| -> i64 {
        set_cookie
            .split(';')
            .map(str::trim)
            .find_map(|part| part.strip_prefix("Max-Age="))
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or_else(|| panic!("Max-Age tidak ditemukan di '{}'", set_cookie))
    };

    // 1. Login awal menerbitkan exp ~15 menit (Max-Age <= 900) dan abs_exp ~8 jam
    let res_login = client
        .post(format!("http://{}/api/auth/login", addr))
        .json(&serde_json::json!({
            "role": "admin",
            "email": admin_username,
            "password": password_ok,
        }))
        .send()
        .await?;
    assert_eq!(res_login.status(), reqwest::StatusCode::OK);
    let login_cookies = extract_set_cookies(res_login.headers());
    let login_admin_sc = login_cookies
        .iter()
        .find(|s| s.starts_with("admin_sess="))
        .expect("admin_sess harus diterbitkan saat login");
    assert!(login_admin_sc.contains("HttpOnly"));
    assert!(login_admin_sc.contains("SameSite=Strict"));
    assert!(!login_admin_sc.contains("Secure"));
    let login_max_age = parse_max_age(login_admin_sc);
    assert!(
        (890..=900).contains(&login_max_age),
        "Max-Age login={}",
        login_max_age
    );

    let login_token = parse_cookie_val(login_admin_sc, "admin_sess");
    let now_check = Utc::now().timestamp();
    let decoded_login = crypto::decode_admin_session_with_meta(&qr_key, &login_token, now_check)
        .expect("Token login harus valid");
    assert!((890..=905).contains(&(decoded_login.exp_unix - now_check)));
    assert!((28_790..=28_805).contains(&(decoded_login.abs_exp_unix - now_check)));

    let admin_sess = crypto::AdminSession {
        user_id: admin_id,
        display_name: "Sliding Admin".to_string(),
        role: "admin".to_string(),
        session_version: 1,
    };
    let finance_sess = crypto::AdminSession {
        user_id: finance_id,
        display_name: "Sliding Finance".to_string(),
        role: "finance".to_string(),
        session_version: 1,
    };

    // 2. Idle > 15 menit ditolak (401) pada endpoint admin, finance, dan auth/me=false
    let now = Utc::now().timestamp();
    let idle_expired_admin =
        crypto::encode_admin_session_with_abs(&qr_key, &admin_sess, now - 60, now + 7 * 3600);
    let idle_expired_finance =
        crypto::encode_admin_session_with_abs(&qr_key, &finance_sess, now - 60, now + 7 * 3600);

    let res_idle_admin = client
        .get(format!("http://{}/api/admin/tenants", addr))
        .header(
            reqwest::header::COOKIE,
            format!("admin_sess={}", idle_expired_admin),
        )
        .send()
        .await?;
    assert_eq!(res_idle_admin.status(), reqwest::StatusCode::UNAUTHORIZED);

    let res_idle_finance = client
        .get(format!("http://{}/api/finance/transactions", addr))
        .header(
            reqwest::header::COOKIE,
            format!("finance_sess={}", idle_expired_finance),
        )
        .send()
        .await?;
    assert_eq!(res_idle_finance.status(), reqwest::StatusCode::UNAUTHORIZED);

    let res_idle_me = client
        .get(format!("http://{}/api/auth/me", addr))
        .header(
            reqwest::header::COOKIE,
            format!("admin_sess={}", idle_expired_admin),
        )
        .send()
        .await?;
    assert_eq!(res_idle_me.status(), reqwest::StatusCode::OK);
    assert!(extract_set_cookies(res_idle_me.headers()).is_empty());
    let me_body: serde_json::Value = res_idle_me.json().await?;
    assert_eq!(me_body["authenticated"], serde_json::json!(false));

    // 3. Request biasa memperpanjang idle exp_unix (~15 menit) tanpa mengubah abs_exp_unix
    let now = Utc::now().timestamp();
    let fixed_abs_exp = now + 7 * 3600;
    let short_idle_exp = now + 120;
    let active_admin =
        crypto::encode_admin_session_with_abs(&qr_key, &admin_sess, short_idle_exp, fixed_abs_exp);

    let res_active = client
        .get(format!("http://{}/api/admin/tenants", addr))
        .header(
            reqwest::header::COOKIE,
            format!("admin_sess={}", active_admin),
        )
        .send()
        .await?;
    assert_eq!(res_active.status(), reqwest::StatusCode::OK);
    let active_cookies = extract_set_cookies(res_active.headers());
    let renewed_sc = active_cookies
        .iter()
        .find(|s| s.starts_with("admin_sess="))
        .expect("Request biasa harus memperpanjang admin_sess");
    assert!(renewed_sc.contains("HttpOnly"));
    assert!(renewed_sc.contains("SameSite=Strict"));
    assert!(!renewed_sc.contains("Secure"));
    let renewed_max_age = parse_max_age(renewed_sc);
    assert!(
        (890..=900).contains(&renewed_max_age),
        "Renewed Max-Age={}",
        renewed_max_age
    );

    let renewed_tok = parse_cookie_val(renewed_sc, "admin_sess");
    let decoded_renewed =
        crypto::decode_admin_session_with_meta(&qr_key, &renewed_tok, now).expect("Harus decode");
    assert!(decoded_renewed.exp_unix > short_idle_exp + 700);
    assert_eq!(decoded_renewed.abs_exp_unix, fixed_abs_exp);

    // 4. Finance endpoint memperpanjang cookie yang benar-benar dipakai (finance_sess vs admin_sess)
    let active_finance =
        crypto::encode_admin_session_with_abs(&qr_key, &finance_sess, now + 120, now + 6 * 3600);
    let res_fin = client
        .get(format!("http://{}/api/finance/transactions", addr))
        .header(
            reqwest::header::COOKIE,
            format!("finance_sess={}", active_finance),
        )
        .send()
        .await?;
    assert_eq!(res_fin.status(), reqwest::StatusCode::OK);
    let fin_cookies = extract_set_cookies(res_fin.headers());
    assert!(fin_cookies.iter().any(|s| s.starts_with("finance_sess=")));
    assert!(!fin_cookies.iter().any(|s| s.starts_with("admin_sess=")));

    let res_adm_on_fin = client
        .get(format!("http://{}/api/finance/transactions", addr))
        .header(
            reqwest::header::COOKIE,
            format!("admin_sess={}", active_admin),
        )
        .send()
        .await?;
    assert_eq!(res_adm_on_fin.status(), reqwest::StatusCode::OK);
    let adm_on_fin_cookies = extract_set_cookies(res_adm_on_fin.headers());
    assert!(adm_on_fin_cookies
        .iter()
        .any(|s| s.starts_with("admin_sess=")));
    assert!(!adm_on_fin_cookies
        .iter()
        .any(|s| s.starts_with("finance_sess=")));

    // 5. Kelima endpoint polling GET dan GET /api/auth/me TIDAK memperpanjang sesi; POST /api/admin/staff memperpanjang
    for path in [
        "/api/admin/summary",
        "/api/employees/summary",
        "/api/admin/staff",
    ] {
        let res_poll = client
            .get(format!("http://{}{}", addr, path))
            .header(
                reqwest::header::COOKIE,
                format!("admin_sess={}", active_admin),
            )
            .send()
            .await?;
        assert_eq!(res_poll.status(), reqwest::StatusCode::OK, "GET {}", path);
        assert!(
            extract_set_cookies(res_poll.headers()).is_empty(),
            "Polling GET {} tidak boleh menerbitkan Set-Cookie",
            path
        );
    }

    for path in ["/api/finance/summary", "/api/finance/payouts"] {
        let res_poll = client
            .get(format!("http://{}{}", addr, path))
            .header(
                reqwest::header::COOKIE,
                format!("finance_sess={}", active_finance),
            )
            .send()
            .await?;
        assert_eq!(res_poll.status(), reqwest::StatusCode::OK, "GET {}", path);
        assert!(
            extract_set_cookies(res_poll.headers()).is_empty(),
            "Polling GET {} tidak boleh menerbitkan Set-Cookie",
            path
        );
    }

    let res_me_ok = client
        .get(format!("http://{}/api/auth/me", addr))
        .header(
            reqwest::header::COOKIE,
            format!("admin_sess={}", active_admin),
        )
        .send()
        .await?;
    assert_eq!(res_me_ok.status(), reqwest::StatusCode::OK);
    assert!(extract_set_cookies(res_me_ok.headers()).is_empty());

    let res_post_staff = client
        .post(format!("http://{}/api/admin/staff", addr))
        .header(
            reqwest::header::COOKIE,
            format!("admin_sess={}", active_admin),
        )
        .send()
        .await?;
    assert_eq!(res_post_staff.status(), reqwest::StatusCode::OK);
    assert!(
        extract_set_cookies(res_post_staff.headers())
            .iter()
            .any(|s| s.starts_with("admin_sess=")),
        "POST /api/admin/staff (non-GET) tetap harus memperpanjang sesi"
    );

    // 6. Mendekati batas 8 jam: renewal dibatasi abs_exp_unix; lewat 8 jam ditolak (401)
    let now = Utc::now().timestamp();
    let cap_soon = now + 300;
    let near_cap_token =
        crypto::encode_admin_session_with_abs(&qr_key, &admin_sess, now + 120, cap_soon);
    let res_near_cap = client
        .get(format!("http://{}/api/admin/tenants", addr))
        .header(
            reqwest::header::COOKIE,
            format!("admin_sess={}", near_cap_token),
        )
        .send()
        .await?;
    assert_eq!(res_near_cap.status(), reqwest::StatusCode::OK);
    let near_cap_sc = extract_set_cookies(res_near_cap.headers())
        .into_iter()
        .find(|s| s.starts_with("admin_sess="))
        .expect("Harus memperpanjang sampai batas abs_exp_unix");
    let near_cap_max_age = parse_max_age(&near_cap_sc);
    assert!(
        (290..=300).contains(&near_cap_max_age),
        "Max-Age near cap={}",
        near_cap_max_age
    );
    let decoded_near_cap = crypto::decode_admin_session_with_meta(
        &qr_key,
        &parse_cookie_val(&near_cap_sc, "admin_sess"),
        now,
    )
    .expect("Harus decode");
    assert_eq!(decoded_near_cap.exp_unix, cap_soon);
    assert_eq!(decoded_near_cap.abs_exp_unix, cap_soon);

    let past_abs_cap =
        crypto::encode_admin_session_with_abs(&qr_key, &admin_sess, now + 600, now - 1);
    let res_past_cap = client
        .get(format!("http://{}/api/admin/tenants", addr))
        .header(
            reqwest::header::COOKIE,
            format!("admin_sess={}", past_abs_cap),
        )
        .send()
        .await?;
    assert_eq!(res_past_cap.status(), reqwest::StatusCode::UNAUTHORIZED);

    // 7. Token 4 bagian lama tanpa session_version wajib ditolak (401) setelah hardening
    let now = Utc::now().timestamp();
    let legacy_exp = now + 240;
    let legacy_payload = format!("{}|Sliding Admin|admin|{}", admin_id, legacy_exp);
    let mut mac =
        Hmac::<Sha256>::new_from_slice(&crypto::admin_session_key(&qr_key)).expect("HMAC");
    mac.update(legacy_payload.as_bytes());
    let legacy_sig = mac.finalize().into_bytes();
    let legacy_token = format!("{}.{}", B64.encode(&legacy_payload), B64.encode(legacy_sig));

    let res_legacy = client
        .get(format!("http://{}/api/admin/tenants", addr))
        .header(
            reqwest::header::COOKIE,
            format!("admin_sess={}", legacy_token),
        )
        .send()
        .await?;
    assert_eq!(res_legacy.status(), reqwest::StatusCode::UNAUTHORIZED);

    // 8. Token dengan abs_exp_unix dimodifikasi klien ditolak (401)
    let dot = near_cap_token.find('.').unwrap();
    let tampered_payload = format!(
        "{}|Sliding Admin|admin|{}|{}",
        admin_id,
        now + 900,
        now + 99_999
    );
    let tampered_token = format!(
        "{}.{}",
        B64.encode(tampered_payload),
        &near_cap_token[dot + 1..]
    );
    let res_tampered = client
        .get(format!("http://{}/api/admin/tenants", addr))
        .header(
            reqwest::header::COOKIE,
            format!("admin_sess={}", tampered_token),
        )
        .send()
        .await?;
    assert_eq!(res_tampered.status(), reqwest::StatusCode::UNAUTHORIZED);

    srv.abort();

    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind(&[admin_id, finance_id])
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Poin 1: Scheduler 09:55 WIB, pengecekan holidays, dan anti-terbit ganda
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_scheduler_0955_window_holidays_and_no_double_issue(
) -> Result<(), Box<dyn std::error::Error>> {
    use chrono::Timelike;
    use voucher_kantin_backend::issuer::{calculate_voucher_validity, is_auto_issue_window_wib};

    let _outbox_guard = OUTBOX_TEST_LOCK.lock().await;
    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    // 1. Batas waktu jendela WIB: 09:54 tidak jalan, 09:55 jalan, 15:59 jalan, 16:00 berhenti
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let weekday = NaiveDate::from_ymd_opt(2030, 3, 7).unwrap(); // Kamis
    let make_wib = |d: NaiveDate, h: u32, m: u32, s: u32| {
        d.and_hms_opt(h, m, s)
            .unwrap()
            .and_local_timezone(wib)
            .unwrap()
    };

    assert!(!is_auto_issue_window_wib(make_wib(weekday, 9, 54, 59)));
    assert!(is_auto_issue_window_wib(make_wib(weekday, 9, 55, 0)));
    assert!(is_auto_issue_window_wib(make_wib(weekday, 15, 59, 59)));
    assert!(!is_auto_issue_window_wib(make_wib(weekday, 16, 0, 0)));
    let saturday = NaiveDate::from_ymd_opt(2030, 3, 9).unwrap();
    assert!(!is_auto_issue_window_wib(make_wib(saturday, 10, 0, 0)));

    // Masa berlaku voucher tetap 10:00 - 16:00 WIB
    let (valid_from, valid_until) = calculate_voucher_validity(weekday);
    assert_eq!(valid_from.with_timezone(&wib).hour(), 10);
    assert_eq!(valid_from.with_timezone(&wib).minute(), 0);
    assert_eq!(valid_until.with_timezone(&wib).hour(), 16);
    assert_eq!(valid_until.with_timezone(&wib).minute(), 0);

    // 2. Pengecekan holidays + tidak terbit ganda jika dijalankan berulang (systemd + scheduler)
    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active, auto_issue) VALUES ($1, $2, $3, 'IT-TEST', true, true) RETURNING id",
    )
    .bind(format!("SCH-{}", uid))
    .bind(format!("Staf Scheduler {}", uid))
    .bind(format!("sched_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let holiday_date = NaiveDate::from_ymd_opt(2030, 3, 8).unwrap(); // Jumat
    sqlx::query("INSERT INTO holidays (date, description) VALUES ($1, 'Libur Uji') ON CONFLICT (date) DO NOTHING")
        .bind(holiday_date)
        .execute(&pool)
        .await?;

    let holiday_summary = run_auto_issue_vouchers(&pool, &cfg, Some(holiday_date)).await?;
    assert!(holiday_summary.skipped_holiday_or_weekend);
    assert_eq!(holiday_summary.issued_count, 0);

    let _ = sqlx::query("DELETE FROM vouchers WHERE voucher_date = $1")
        .bind(weekday)
        .execute(&pool)
        .await;
    let first = run_auto_issue_vouchers(&pool, &cfg, Some(weekday)).await?;
    assert!(first.issued_count >= 1);

    let second = run_auto_issue_vouchers(&pool, &cfg, Some(weekday)).await?;
    assert_eq!(
        second.issued_count, 0,
        "Pemanggilan ganda pada tanggal sama tidak boleh menerbitkan voucher ulang"
    );

    let count_for_staff: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM vouchers WHERE staff_id = $1 AND voucher_date = $2",
    )
    .bind(staff_id)
    .bind(weekday)
    .fetch_one(&pool)
    .await?;
    assert_eq!(count_for_staff, 1);

    // Cleanup
    let _ = sqlx::query("DELETE FROM email_outbox WHERE staff_id = $1")
        .bind(staff_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM vouchers WHERE voucher_date = ANY($1)")
        .bind(&[weekday, holiday_date])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM holidays WHERE date = $1")
        .bind(holiday_date)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff_id)
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Poin 2: todayCount di /api/scan & /api/scan/code (hanya untuk result "ok")
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_scan_today_count_on_ok_and_omitted_otherwise(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::routing::{get, post};
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::scan;
    use voucher_kantin_backend::AppState;

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    let uid = unique_id();

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, is_active) VALUES ($1, 'Stan TodayCount', 'Owner TC', true) RETURNING id",
    )
    .bind(format!("Kantin TodayCount {}", uid))
    .fetch_one(&pool)
    .await?;

    let cashier_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, tenant_id, username, password_hash, display_name, is_active) VALUES ('tenant'::user_role, $1, $2, '!', 'Kasir TC', true) RETURNING id",
    )
    .bind(tenant_id)
    .bind(format!("kasir_tc_{}", uid))
    .fetch_one(&pool)
    .await?;

    let mut staff_ids = Vec::new();
    for i in 1..=3 {
        let sid: i64 = sqlx::query_scalar(
            "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, $2, $3, 'FT-TC', true) RETURNING id",
        )
        .bind(format!("TC-{}-{}", uid, i))
        .bind(format!("Staf TC {} #{}", uid, i))
        .bind(format!("tc_{}_{}@upitra.ac.id", uid, i))
        .fetch_one(&pool)
        .await?;
        staff_ids.push(sid);
    }

    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today_wib = Utc::now().with_timezone(&wib).date_naive();
    let today_str = today_wib.format("%Y-%m-%d").to_string();

    // Voucher 1: QR aktif
    let tok1 = crypto::generate_token();
    let qr1 = crypto::create_qr_payload(&cfg.qr_key, &tok1);
    let th1 = crypto::hash_token(&tok1);
    let sc1 = format!("TC1{}", (uid % 100000).abs());
    let sch1 = crypto::short_code_hash(&cfg.short_key, &today_str, &sc1);

    // Voucher 2: Short code aktif (pakai voucher_date hari ini WIB untuk endpoint /api/scan/code)
    let tok2 = crypto::generate_token();
    let th2 = crypto::hash_token(&tok2);
    let sc2 = crypto::generate_short_code();
    let sc2_norm = crypto::normalize_short_code(&sc2).unwrap();
    let sch2 = crypto::short_code_hash(&cfg.short_key, &today_str, &sc2_norm);

    // Voucher 3: Expired
    let tok3 = crypto::generate_token();
    let qr3 = crypto::create_qr_payload(&cfg.qr_key, &tok3);
    let th3 = crypto::hash_token(&tok3);
    let sc3 = format!("TC3{}", (uid % 100000).abs());
    let sch3 = crypto::short_code_hash(&cfg.short_key, &today_str, &sc3);

    // Bersihkan kemungkinan bentrok UNIQUE (staff_id, voucher_date) tidak mungkin karena staff_id baru
    let v1: i64 = sqlx::query_scalar(
        "INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, short_code, valid_from, valid_until, status) VALUES ($1, $2, 5000, $3, $4, $5, now() - interval '10 minutes', now() + interval '2 hours', 'issued') RETURNING id",
    )
    .bind(staff_ids[0])
    .bind(today_wib)
    .bind(&th1)
    .bind(&sch1)
    .bind(&sc1)
    .fetch_one(&pool)
    .await?;

    let v2: i64 = sqlx::query_scalar(
        "INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, short_code, valid_from, valid_until, status) VALUES ($1, $2, 5000, $3, $4, $5, now() - interval '10 minutes', now() + interval '2 hours', 'issued') RETURNING id",
    )
    .bind(staff_ids[1])
    .bind(today_wib)
    .bind(&th2)
    .bind(&sch2)
    .bind(&sc2)
    .fetch_one(&pool)
    .await?;

    let v3: i64 = sqlx::query_scalar(
        "INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, short_code, valid_from, valid_until, status) VALUES ($1, $2, 5000, $3, $4, $5, now() - interval '4 hours', now() - interval '1 minute', 'issued') RETURNING id",
    )
    .bind(staff_ids[2])
    .bind(today_wib)
    .bind(&th3)
    .bind(&sch3)
    .bind(&sc3)
    .fetch_one(&pool)
    .await?;

    let tenant_cookie = crypto::encode_tenant_session(
        &cfg.qr_key,
        &crypto::TenantSession {
            tenant_id,
            version: 1,
        },
        Utc::now().timestamp() + 3600,
    );

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg,
        rate_limiter_code: RateLimiter::new(20, 60),
        rate_limiter_short_code: RateLimiter::new(20, 60),
        rate_limiter_pair: RateLimiter::new(20, 60),
        rate_limiter_login: RateLimiter::new(20, 60),
    });

    let app = axum::Router::new()
        .route("/api/scan", post(scan::handle_scan_qr))
        .route("/api/scan/code", post(scan::handle_scan_code))
        .route("/api/today", get(scan::handle_today))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = reqwest::Client::new();
    let cookie_header = format!("tenant_sess={}", tenant_cookie);

    // 1. Scan QR sukses -> todayCount = 1
    let r1 = client
        .post(format!("http://{}/api/scan", addr))
        .header(reqwest::header::COOKIE, &cookie_header)
        .json(&serde_json::json!({ "qr": qr1 }))
        .send()
        .await?;
    assert_eq!(r1.status(), reqwest::StatusCode::OK);
    let j1: serde_json::Value = r1.json().await?;
    assert_eq!(j1["result"], "ok");
    assert_eq!(j1["todayCount"], 1);

    // 2. Scan short code sukses -> todayCount = 2
    let r2 = client
        .post(format!("http://{}/api/scan/code", addr))
        .header(reqwest::header::COOKIE, &cookie_header)
        .json(&serde_json::json!({ "code": sc2 }))
        .send()
        .await?;
    assert_eq!(r2.status(), reqwest::StatusCode::OK);
    let j2: serde_json::Value = r2.json().await?;
    assert_eq!(j2["result"], "ok");
    assert_eq!(j2["todayCount"], 2);

    // 3. GET /api/today harus sinkron dengan todayCount
    let r_today = client
        .get(format!("http://{}/api/today", addr))
        .header(reqwest::header::COOKIE, &cookie_header)
        .send()
        .await?;
    let j_today: serde_json::Value = r_today.json().await?;
    assert_eq!(j_today["count"], 2);

    // 4. Scan ulang (result = "used") tidak boleh mengirim field todayCount
    let r_used = client
        .post(format!("http://{}/api/scan", addr))
        .header(reqwest::header::COOKIE, &cookie_header)
        .json(&serde_json::json!({ "qr": qr1 }))
        .send()
        .await?;
    let j_used: serde_json::Value = r_used.json().await?;
    assert_eq!(j_used["result"], "used");
    assert!(j_used.get("todayCount").is_none());

    // 5. Voucher expired (result = "expired") tidak boleh mengirim field todayCount
    let r_exp = client
        .post(format!("http://{}/api/scan", addr))
        .header(reqwest::header::COOKIE, &cookie_header)
        .json(&serde_json::json!({ "qr": qr3 }))
        .send()
        .await?;
    let j_exp: serde_json::Value = r_exp.json().await?;
    assert_eq!(j_exp["result"], "expired");
    assert!(j_exp.get("todayCount").is_none());

    // 6. Voucher tidak valid (result = "invalid") tidak boleh mengirim field todayCount
    let r_inv = client
        .post(format!("http://{}/api/scan/code", addr))
        .header(reqwest::header::COOKIE, &cookie_header)
        .json(&serde_json::json!({ "code": "ZZZZZZZZ" }))
        .send()
        .await?;
    let j_inv: serde_json::Value = r_inv.json().await?;
    assert_eq!(j_inv["result"], "invalid");
    assert!(j_inv.get("todayCount").is_none());

    srv.abort();

    // Cleanup
    let _ = sqlx::query("DELETE FROM vouchers WHERE id = ANY($1)")
        .bind(&[v1, v2, v3])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(cashier_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = ANY($1)")
        .bind(&staff_ids)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Poin 3: GET /api/finance/payouts melaporkan status payout terbaru per tenant/hari
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_finance_payouts_reports_latest_server_status(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::routing::{get, post};
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::finance;
    use voucher_kantin_backend::AppState;

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    let uid = unique_id();

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, is_active) VALUES ($1, 'Stan Payout UI', 'Owner UI', true) RETURNING id",
    )
    .bind(format!("Kantin PayoutStatus {}", uid))
    .fetch_one(&pool)
    .await?;

    let finance_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', 'Finance UI', true) RETURNING id",
    )
    .bind(format!("fin_ui_{}", uid))
    .fetch_one(&pool)
    .await?;

    let cashier_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, tenant_id, username, password_hash, display_name, is_active) VALUES ('tenant'::user_role, $1, $2, '!', 'Kasir UI', true) RETURNING id",
    )
    .bind(tenant_id)
    .bind(format!("kasir_ui_{}", uid))
    .fetch_one(&pool)
    .await?;

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, $2, $3, 'FT-UI', true) RETURNING id",
    )
    .bind(format!("UI-{}", uid))
    .bind(format!("Staf UI {}", uid))
    .bind(format!("ui_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let yesterday = Utc::now().with_timezone(&wib).date_naive() - chrono::Duration::days(1);
    let yesterday_str = yesterday.format("%Y-%m-%d").to_string();

    let tok = crypto::generate_token();
    let th = crypto::hash_token(&tok);
    let sc = format!("UI{}", (uid % 100000).abs());
    let sch = crypto::short_code_hash(&cfg.short_key, &yesterday_str, &sc);

    let voucher_id: i64 = sqlx::query_scalar(
        "INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, short_code, valid_from, valid_until, status, used_at, used_by_tenant_id, scanned_by_user_id) VALUES ($1, $2, 5000, $3, $4, $5, now() - interval '28 hours', now() - interval '22 hours', 'used', now() - interval '25 hours', $6, $7) RETURNING id",
    )
    .bind(staff_id)
    .bind(yesterday)
    .bind(&th)
    .bind(&sch)
    .bind(&sc)
    .bind(tenant_id)
    .bind(cashier_id)
    .fetch_one(&pool)
    .await?;

    let now_unix = Utc::now().timestamp();
    let fin_cookie = format!(
        "finance_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: finance_user_id,
                display_name: "Finance UI".to_string(),
                role: "finance".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 28_800,
        )
    );
    let ten_cookie = format!(
        "tenant_sess={}",
        crypto::encode_tenant_session(
            &cfg.qr_key,
            &crypto::TenantSession {
                tenant_id,
                version: 1,
            },
            now_unix + 3600,
        )
    );

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg,
        rate_limiter_code: RateLimiter::new(20, 60),
        rate_limiter_short_code: RateLimiter::new(20, 60),
        rate_limiter_pair: RateLimiter::new(20, 60),
        rate_limiter_login: RateLimiter::new(20, 60),
    });

    let app = axum::Router::new()
        .route("/api/finance/payouts", get(finance::handle_finance_payouts))
        .route(
            "/api/finance/payouts/claim",
            post(finance::handle_finance_payout_claim),
        )
        .route(
            "/api/payout/:id/confirm",
            post(finance::handle_payout_confirm),
        )
        .route(
            "/api/payout/:id/dispute",
            post(finance::handle_payout_dispute),
        )
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = reqwest::Client::new();
    let find_tenant_row = |body: &serde_json::Value| -> serde_json::Value {
        body["payouts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"].as_i64() == Some(tenant_id))
            .cloned()
            .expect("Row tenant harus ditemukan")
    };

    // 1. Belum diklaim -> payoutStatus = null, transferred = false
    let res0: serde_json::Value = client
        .get(format!(
            "http://{}/api/finance/payouts?tanggal={}",
            addr, yesterday_str
        ))
        .send()
        .await?
        .json()
        .await?;
    let row0 = find_tenant_row(&res0);
    assert!(row0["payoutStatus"].is_null());
    assert_eq!(row0["transferred"], false);

    // 2. Claim pertama -> payoutStatus = "pending", transferred = false
    let c1: serde_json::Value = client
        .post(format!("http://{}/api/finance/payouts/claim", addr))
        .header(reqwest::header::COOKIE, &fin_cookie)
        .json(&serde_json::json!({ "tenantId": tenant_id, "date": yesterday_str }))
        .send()
        .await?
        .json()
        .await?;
    let p1 = c1["payoutId"].as_i64().unwrap();
    let res1: serde_json::Value = client
        .get(format!(
            "http://{}/api/finance/payouts?tanggal={}",
            addr, yesterday_str
        ))
        .send()
        .await?
        .json()
        .await?;
    let row1 = find_tenant_row(&res1);
    assert_eq!(row1["payoutStatus"], "pending");
    assert_eq!(row1["transferred"], false);
    assert!(
        row1["receiptNo"].is_null(),
        "Payout pending tidak boleh memiliki nomor kuitansi (baru terbit saat konfirmasi)"
    );

    // 3. Tenant dispute -> payoutStatus = "disputed", disputeReason terisi
    client
        .post(format!("http://{}/api/payout/{}/dispute", addr, p1))
        .header(reqwest::header::COOKIE, &ten_cookie)
        .json(&serde_json::json!({ "reason": "Jumlah tunai kurang" }))
        .send()
        .await?;
    let res2: serde_json::Value = client
        .get(format!(
            "http://{}/api/finance/payouts?tanggal={}",
            addr, yesterday_str
        ))
        .send()
        .await?
        .json()
        .await?;
    let row2 = find_tenant_row(&res2);
    assert_eq!(row2["payoutStatus"], "disputed");
    assert_eq!(row2["disputeReason"], "Jumlah tunai kurang");
    assert_eq!(row2["transferred"], false);

    // 4. Re-claim -> kembali "pending", lalu stale cancel -> "cancelled"
    let c2: serde_json::Value = client
        .post(format!("http://{}/api/finance/payouts/claim", addr))
        .header(reqwest::header::COOKIE, &fin_cookie)
        .json(&serde_json::json!({ "tenantId": tenant_id, "date": yesterday_str }))
        .send()
        .await?
        .json()
        .await?;
    let p2 = c2["payoutId"].as_i64().unwrap();
    sqlx::query("UPDATE payouts SET created_at = now() - interval '20 minutes' WHERE id = $1")
        .bind(p2)
        .execute(&pool)
        .await?;
    run_cancel_stale_payouts(&pool).await?;
    let res3: serde_json::Value = client
        .get(format!(
            "http://{}/api/finance/payouts?tanggal={}",
            addr, yesterday_str
        ))
        .send()
        .await?
        .json()
        .await?;
    let row3 = find_tenant_row(&res3);
    assert_eq!(row3["payoutStatus"], "cancelled");
    assert_eq!(row3["transferred"], false);

    // 5. Re-claim + confirm -> "transferred", transferred = true
    let c3: serde_json::Value = client
        .post(format!("http://{}/api/finance/payouts/claim", addr))
        .header(reqwest::header::COOKIE, &fin_cookie)
        .json(&serde_json::json!({ "tenantId": tenant_id, "date": yesterday_str }))
        .send()
        .await?
        .json()
        .await?;
    let p3 = c3["payoutId"].as_i64().unwrap();
    client
        .post(format!("http://{}/api/payout/{}/confirm", addr, p3))
        .header(reqwest::header::COOKIE, &ten_cookie)
        .send()
        .await?;
    let res4: serde_json::Value = client
        .get(format!(
            "http://{}/api/finance/payouts?tanggal={}",
            addr, yesterday_str
        ))
        .send()
        .await?
        .json()
        .await?;
    let row4 = find_tenant_row(&res4);
    assert_eq!(row4["payoutStatus"], "transferred");
    assert_eq!(row4["transferred"], true);
    assert!(
        row4["receiptNo"].as_str().unwrap_or("").starts_with("KW-"),
        "Nomor kuitansi harus terbit setelah konfirmasi tenant"
    );

    srv.abort();

    // Cleanup
    let _ = sqlx::query("DELETE FROM vouchers WHERE id = $1")
        .bind(voucher_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind(&[finance_user_id, cashier_id])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

// ---------------------------------------------------------------------------
// Verifikasi audit_log: rantai valid dengan detail campuran, dan deteksi
// baris rusak dengan id yang benar.
// ---------------------------------------------------------------------------
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_verify_audit_chain_valid_with_mixed_detail() -> Result<(), Box<dyn std::error::Error>>
{
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let audit_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', 'Audit Verify Test', true) RETURNING id",
    )
    .bind(format!("audit_verify_{}", uid))
    .fetch_one(&pool)
    .await?;

    let start_id: Option<i64> = sqlx::query_scalar("SELECT max(id) FROM audit_log")
        .fetch_one(&pool)
        .await?;
    let start_hash: Vec<u8> = match start_id {
        Some(sid) => {
            sqlx::query_scalar("SELECT row_hash FROM audit_log WHERE id = $1")
                .bind(sid)
                .fetch_one(&pool)
                .await?
        }
        None => vec![0u8; 32],
    };

    let mut ids = Vec::new();
    ids.push(
        db::write_audit_log(
            &pool,
            Some(audit_user_id),
            "TEST_VERIFY_NESTED",
            None,
            serde_json::json!({
                "tag": uid,
                "nested": { "a": [1, 2, 3], "b": { "c": "nilai" } },
                "amount": 1250
            }),
            Some("uji detail bersarang"),
            None,
        )
        .await?,
    );
    ids.push(
        db::write_audit_log(
            &pool,
            None,
            "TEST_VERIFY_UNICODE",
            None,
            serde_json::json!({
                "tag": uid,
                "text": "Kantin cafe Nandu - \u{65e5}\u{672c}\u{8a9e} - \u{1f35c}"
            }),
            Some("uji string unicode"),
            None,
        )
        .await?,
    );
    ids.push(
        db::write_audit_log(
            &pool,
            Some(audit_user_id),
            "TEST_VERIFY_NUMBER",
            None,
            serde_json::json!({ "tag": uid, "n": 42, "big": 9_007_199_254_740_991i64 }),
            None,
            None,
        )
        .await?,
    );
    ids.push(
        db::write_audit_log(
            &pool,
            None,
            "TEST_VERIFY_NULL_USER",
            None,
            serde_json::json!({ "tag": uid, "empty": {}, "null": null, "bool": true }),
            None,
            None,
        )
        .await?,
    );

    let report =
        voucher_kantin_backend::verify_audit::verify_audit_chain_from_checkpoint(
            &pool,
            start_id.unwrap_or(0),
            &start_hash,
            2,
        )
        .await
        .expect("verifier audit harus berjalan");

    assert!(report.valid, "rantai audit harus valid: {:?}", report);
    assert_eq!(report.checked_rows, ids.len() as i64);
    assert!(report.first_broken_id.is_none());

    let _ = sqlx::query("DELETE FROM audit_log WHERE id = ANY($1)")
        .bind(ids)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(audit_user_id)
        .execute(&pool)
        .await;

    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_verify_audit_chain_reports_first_corrupted_row_id(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let audit_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', 'Audit Corrupt Test', true) RETURNING id",
    )
    .bind(format!("audit_corrupt_{}", uid))
    .fetch_one(&pool)
    .await?;

    let start_id: Option<i64> = sqlx::query_scalar("SELECT max(id) FROM audit_log")
        .fetch_one(&pool)
        .await?;
    let start_hash: Vec<u8> = match start_id {
        Some(sid) => {
            sqlx::query_scalar("SELECT row_hash FROM audit_log WHERE id = $1")
                .bind(sid)
                .fetch_one(&pool)
                .await?
        }
        None => vec![0u8; 32],
    };

    let mut ids = Vec::new();
    for i in 0..4 {
        ids.push(
            db::write_audit_log(
                &pool,
                Some(audit_user_id),
                "TEST_VERIFY_CORRUPT",
                None,
                serde_json::json!({ "tag": uid, "i": i }),
                Some("uji deteksi baris rusak"),
                None,
            )
            .await?,
        );
    }

    let corrupted_id = ids[2];
    sqlx::query("UPDATE audit_log SET row_hash = row_hash || decode('00', 'hex') WHERE id = $1")
        .bind(corrupted_id)
        .execute(&pool)
        .await?;

    let report =
        voucher_kantin_backend::verify_audit::verify_audit_chain_from_checkpoint(
            &pool,
            start_id.unwrap_or(0),
            &start_hash,
            2,
        )
        .await
        .expect("verifier audit harus berjalan");

    assert!(!report.valid, "rantai rusak harus dilaporkan tidak valid");
    assert_eq!(
        report.first_broken_id,
        Some(corrupted_id),
        "verifier harus melaporkan id baris rusak yang benar"
    );

    let _ = sqlx::query("DELETE FROM audit_log WHERE id = ANY($1)")
        .bind(ids)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(audit_user_id)
        .execute(&pool)
        .await;

    Ok(())
}

// ---------------------------------------------------------------------------
// Kuitansi PDF: hanya payout 'transferred' dan wajib sesi finance.
// ---------------------------------------------------------------------------
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_payout_receipt_pdf_status_and_auth_rules(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::middleware::from_fn_with_state;
    use axum::routing::get;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::{auth, finance};
    use voucher_kantin_backend::AppState;

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    let uid = unique_id();

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'Stan PDF', 'Pemilik PDF', 'BCA', '1234567890', true) RETURNING id",
    )
    .bind(format!("Kantin PDF {}", uid))
    .fetch_one(&pool)
    .await?;

    let finance_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', 'Petugas PDF', true) RETURNING id",
    )
    .bind(format!("fin_pdf_{}", uid))
    .fetch_one(&pool)
    .await?;

    let pending_id: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by) VALUES ($1, $2, 5000, 'pending'::payout_status, $3) RETURNING id",
    )
    .bind(format!("KW-PDF-P-{}", uid))
    .bind(tenant_id)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;

    let transferred_id: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, confirmed_at) VALUES ($1, $2, 5000, 'transferred'::payout_status, $3, now()) RETURNING id",
    )
    .bind(format!("KW-PDF-T-{}", uid))
    .bind(tenant_id)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(20, 60),
        rate_limiter_short_code: RateLimiter::new(20, 60),
        rate_limiter_pair: RateLimiter::new(20, 60),
        rate_limiter_login: RateLimiter::new(20, 60),
    });

    let finance_routes = axum::Router::new()
        .route(
            "/payouts/:id/receipt.pdf",
            get(finance::handle_finance_payout_receipt_pdf),
        )
        .route_layer(from_fn_with_state(
            state.clone(),
            auth::finance_auth_middleware,
        ));

    let app = axum::Router::new()
        .nest("/api/finance", finance_routes)
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = reqwest::Client::new();
    let now_unix = Utc::now().timestamp();
    let finance_cookie = format!(
        "finance_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: finance_user_id,
                display_name: "Petugas PDF".to_string(),
                role: "finance".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 28_800,
        )
    );

    // 1. Tanpa sesi finance -> 401.
    let no_session = client
        .get(format!(
            "http://{}/api/finance/payouts/{}/receipt.pdf",
            addr, transferred_id
        ))
        .send()
        .await?;
    assert_eq!(no_session.status(), reqwest::StatusCode::UNAUTHORIZED);

    // 2. Sesi finance, payout pending -> 409 dengan pesan jelas.
    let pending_res = client
        .get(format!(
            "http://{}/api/finance/payouts/{}/receipt.pdf",
            addr, pending_id
        ))
        .header(reqwest::header::COOKIE, &finance_cookie)
        .send()
        .await?;
    assert_eq!(pending_res.status(), reqwest::StatusCode::CONFLICT);
    let pending_body: serde_json::Value = pending_res.json().await?;
    assert!(
        pending_body["error"]
            .as_str()
            .unwrap_or("")
            .contains("transferred"),
        "pesan penolakan harus menyebut status transferred: {}",
        pending_body
    );

    // 3. Sesi finance, payout transferred -> 200 PDF.
    let ok_res = client
        .get(format!(
            "http://{}/api/finance/payouts/{}/receipt.pdf",
            addr, transferred_id
        ))
        .header(reqwest::header::COOKIE, &finance_cookie)
        .send()
        .await?;
    assert_eq!(ok_res.status(), reqwest::StatusCode::OK);
    let content_type = ok_res
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(
        content_type.starts_with("application/pdf"),
        "content-type PDF tidak sesuai: {}",
        content_type
    );
    let pdf_bytes = ok_res.bytes().await?;
    assert!(
        pdf_bytes.starts_with(b"%PDF-"),
        "isi respons bukan berkas PDF"
    );

    let audit_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'PAYOUT_RECEIPT_DOWNLOAD' AND detail->>'payout_id' = $1",
    )
    .bind(transferred_id.to_string())
    .fetch_one(&pool)
    .await?;
    assert!(audit_count >= 1, "unduhan kuitansi harus tercatat di audit_log");

    srv.abort();

    let _ = sqlx::query(
        "DELETE FROM audit_log WHERE user_id = $1 AND action = 'PAYOUT_RECEIPT_DOWNLOAD'",
    )
    .bind(finance_user_id)
    .execute(&pool)
    .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(finance_user_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_healthz_endpoint_connected_and_disconnected_without_auth(
) -> Result<(), Box<dyn std::error::Error>> {
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::healthz;
    use voucher_kantin_backend::AppState;

    let (pool, cfg) = get_test_pool_and_cfg().await;

    // 1. Database terhubung -> HTTP 200 tanpa cookie/autentikasi
    let state_ok = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(8, 60),
        rate_limiter_short_code: RateLimiter::new(10, 60),
        rate_limiter_pair: RateLimiter::new(8, 60),
        rate_limiter_login: RateLimiter::new(5, 60),
    });
    let app_ok = axum::Router::new()
        .route("/healthz", axum::routing::get(healthz::handle_healthz))
        .with_state(state_ok);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr_ok = listener.local_addr()?;
    let srv_ok = tokio::spawn(async move {
        let _ = axum::serve(listener, app_ok).await;
    });

    let client = reqwest::Client::new();
    let res_ok = client
        .get(format!("http://{}/healthz", addr_ok))
        .send()
        .await?;
    assert_eq!(res_ok.status(), reqwest::StatusCode::OK);
    let body_ok: serde_json::Value = res_ok.json().await?;
    assert_eq!(body_ok["status"], "ok");
    assert_eq!(body_ok["database"], "connected");
    let ts = body_ok["timestamp"]
        .as_str()
        .expect("timestamp harus string RFC3339");
    chrono::DateTime::parse_from_rfc3339(ts).expect("timestamp harus format RFC3339 valid");
    srv_ok.abort();

    // 2. Pool database terputus -> HTTP 503
    let closed_pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect_lazy(&cfg.database_url)?;
    closed_pool.close().await;

    let state_err = Arc::new(AppState {
        pool: closed_pool,
        config: cfg,
        rate_limiter_code: RateLimiter::new(8, 60),
        rate_limiter_short_code: RateLimiter::new(10, 60),
        rate_limiter_pair: RateLimiter::new(8, 60),
        rate_limiter_login: RateLimiter::new(5, 60),
    });
    let app_err = axum::Router::new()
        .route("/healthz", axum::routing::get(healthz::handle_healthz))
        .with_state(state_err);

    let listener_err = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr_err = listener_err.local_addr()?;
    let srv_err = tokio::spawn(async move {
        let _ = axum::serve(listener_err, app_err).await;
    });

    let res_err = client
        .get(format!("http://{}/healthz", addr_err))
        .send()
        .await?;
    assert_eq!(res_err.status(), reqwest::StatusCode::SERVICE_UNAVAILABLE);
    let body_err: serde_json::Value = res_err.json().await?;
    assert_eq!(body_err["status"], "error");
    assert_eq!(body_err["database"], "disconnected");
    assert!(!body_err["error"].as_str().unwrap_or("").is_empty());
    srv_err.abort();

    Ok(())
}

// ---------------------------------------------------------------------------
// Pembatalan manual payout pending oleh finance/admin:
// POST /api/finance/payouts/:id/cancel
// ---------------------------------------------------------------------------
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_finance_payout_cancel_manual_rules() -> Result<(), Box<dyn std::error::Error>> {
    use axum::middleware::from_fn_with_state;
    use axum::routing::post;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::{auth, finance};
    use voucher_kantin_backend::AppState;

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    let uid = unique_id();

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'Stan Cancel', 'Pemilik Cancel', 'BRI', '99887766', true) RETURNING id",
    )
    .bind(format!("Kantin Cancel {}", uid))
    .fetch_one(&pool)
    .await?;

    let finance_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', 'Petugas Cancel', true) RETURNING id",
    )
    .bind(format!("fin_cancel_{}", uid))
    .fetch_one(&pool)
    .await?;

    let admin_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', 'Admin Cancel', true) RETURNING id",
    )
    .bind(format!("adm_cancel_{}", uid))
    .fetch_one(&pool)
    .await?;

    let cashier_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, tenant_id, username, password_hash, display_name, is_active) VALUES ('tenant'::user_role, $1, $2, 'x', 'Kasir Cancel', true) RETURNING id",
    )
    .bind(tenant_id)
    .bind(format!("kasir_cancel_{}", uid))
    .fetch_one(&pool)
    .await?;

    let device_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenant_devices (user_id, device_key_hash, label, approved_by) VALUES ($1, $2, 'HP Uji Cancel', $3) RETURNING id",
    )
    .bind(cashier_user_id)
    .bind(format!("dev_cancel_{}", uid).as_bytes().to_vec())
    .bind(admin_user_id)
    .fetch_one(&pool)
    .await?;

    let pending_payout_id: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by) VALUES ($1, $2, 15000, 'pending'::payout_status, $3) RETURNING id",
    )
    .bind(format!("KW-CNL-P1-{}", uid))
    .bind(tenant_id)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;

    let biz_date = NaiveDate::from_ymd_opt(2026, 10, 26).unwrap();
    let settlement_id: i64 = sqlx::query_scalar(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id) VALUES ($1, $2, 3, 15000, 'ready'::settlement_status, $3) RETURNING id",
    )
    .bind(tenant_id)
    .bind(biz_date)
    .bind(pending_payout_id)
    .fetch_one(&pool)
    .await?;

    let confirmed_payout_id: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, tenant_confirmed_by, tenant_device_id, tenant_confirmed_at) VALUES ($1, $2, 10000, 'confirmed'::payout_status, $3, $4, $5, now()) RETURNING id",
    )
    .bind(format!("KW-CNL-C-{}", uid))
    .bind(tenant_id)
    .bind(finance_user_id)
    .bind(cashier_user_id)
    .bind(device_id)
    .fetch_one(&pool)
    .await?;

    let transferred_payout_id: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, confirmed_at) VALUES ($1, $2, 5000, 'transferred'::payout_status, $3, now()) RETURNING id",
    )
    .bind(format!("KW-CNL-T-{}", uid))
    .bind(tenant_id)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(20, 60),
        rate_limiter_short_code: RateLimiter::new(20, 60),
        rate_limiter_pair: RateLimiter::new(20, 60),
        rate_limiter_login: RateLimiter::new(20, 60),
    });

    let finance_routes = axum::Router::new()
        .route(
            "/payouts/:id/cancel",
            post(finance::handle_finance_payout_cancel),
        )
        .route_layer(from_fn_with_state(
            state.clone(),
            auth::finance_auth_middleware,
        ));
    let app = axum::Router::new()
        .nest("/api/finance", finance_routes)
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = reqwest::Client::new();
    let now_unix = Utc::now().timestamp();
    let finance_cookie = format!(
        "finance_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: finance_user_id,
                display_name: "Petugas Cancel".to_string(),
                role: "finance".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 3600,
        )
    );
    let admin_cookie = format!(
        "admin_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: admin_user_id,
                display_name: "Admin Cancel".to_string(),
                role: "admin".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 3600,
        )
    );
    let tenant_cookie = format!(
        "tenant_sess={}",
        crypto::encode_tenant_session(
            &cfg.qr_key,
            &crypto::TenantSession {
                tenant_id,
                version: 1,
            },
            now_unix + 3600,
        )
    );

    // 1. Tanpa sesi / sesi tenant -> 401
    let r_unauth = client
        .post(format!(
            "http://{}/api/finance/payouts/{}/cancel",
            addr, pending_payout_id
        ))
        .header(reqwest::header::COOKIE, &tenant_cookie)
        .json(&serde_json::json!({ "reason": "Tidak boleh" }))
        .send()
        .await?;
    assert_eq!(r_unauth.status(), reqwest::StatusCode::UNAUTHORIZED);

    // 2. Reason kosong / >500 karakter -> 400
    let r_empty = client
        .post(format!(
            "http://{}/api/finance/payouts/{}/cancel",
            addr, pending_payout_id
        ))
        .header(reqwest::header::COOKIE, &finance_cookie)
        .json(&serde_json::json!({ "reason": "   " }))
        .send()
        .await?;
    assert_eq!(r_empty.status(), reqwest::StatusCode::BAD_REQUEST);

    let r_long = client
        .post(format!(
            "http://{}/api/finance/payouts/{}/cancel",
            addr, pending_payout_id
        ))
        .header(reqwest::header::COOKIE, &finance_cookie)
        .json(&serde_json::json!({ "reason": "x".repeat(501) }))
        .send()
        .await?;
    assert_eq!(r_long.status(), reqwest::StatusCode::BAD_REQUEST);

    // 3. Payout confirmed dan transferred tidak bisa dibatalkan -> 409
    for settled_id in [confirmed_payout_id, transferred_payout_id] {
        let r_conflict = client
            .post(format!(
                "http://{}/api/finance/payouts/{}/cancel",
                addr, settled_id
            ))
            .header(reqwest::header::COOKIE, &finance_cookie)
            .json(&serde_json::json!({ "reason": "Salah transfer" }))
            .send()
            .await?;
        assert_eq!(r_conflict.status(), reqwest::StatusCode::CONFLICT);
    }

    // 4. Payout pending berhasil dibatalkan oleh finance -> status='cancelled', settlement lepas, audit_log tercatat
    let r_ok = client
        .post(format!(
            "http://{}/api/finance/payouts/{}/cancel",
            addr, pending_payout_id
        ))
        .header(reqwest::header::COOKIE, &finance_cookie)
        .json(&serde_json::json!({ "reason": "Salah nominal rekening" }))
        .send()
        .await?;
    assert_eq!(r_ok.status(), reqwest::StatusCode::OK);
    let ok_json: serde_json::Value = r_ok.json().await?;
    assert_eq!(ok_json["ok"], true);
    assert_eq!(ok_json["status"], "cancelled");
    assert_eq!(ok_json["releasedSettlements"], 1);

    let (db_status, db_reason): (String, Option<String>) =
        sqlx::query_as("SELECT status::text, cancelled_reason FROM payouts WHERE id = $1")
            .bind(pending_payout_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(db_status, "cancelled");
    assert_eq!(db_reason.as_deref(), Some("Salah nominal rekening"));

    let linked_payout: Option<i64> =
        sqlx::query_scalar("SELECT payout_id FROM settlements WHERE id = $1")
            .bind(settlement_id)
            .fetch_one(&pool)
            .await?;
    assert!(linked_payout.is_none(), "settlement harus dilepas (NULL)");

    let audit_cnt: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'PAYOUT_CANCEL_MANUAL' AND user_id = $1 AND detail->>'payout_id' = $2",
    )
    .bind(finance_user_id)
    .bind(pending_payout_id.to_string())
    .fetch_one(&pool)
    .await?;
    assert_eq!(audit_cnt, 1);

    // 5. Payout yang sudah cancelled ditolak 409 jika dibatalkan lagi
    let r_already_cancelled = client
        .post(format!(
            "http://{}/api/finance/payouts/{}/cancel",
            addr, pending_payout_id
        ))
        .header(reqwest::header::COOKIE, &finance_cookie)
        .json(&serde_json::json!({ "reason": "Ulang batal" }))
        .send()
        .await?;
    assert_eq!(r_already_cancelled.status(), reqwest::StatusCode::CONFLICT);

    // 6. Admin tidak boleh membatalkan payout (hanya Biro Keuangan) -> 403;
    //    finance tetap dapat membatalkan payout pending lain.
    let pending_payout_id_2: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by) VALUES ($1, $2, 15000, 'pending'::payout_status, $3) RETURNING id",
    )
    .bind(format!("KW-CNL-P2-{}", uid))
    .bind(tenant_id)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;

    let r_adm_forbidden = client
        .post(format!(
            "http://{}/api/finance/payouts/{}/cancel",
            addr, pending_payout_id_2
        ))
        .header(reqwest::header::COOKIE, &admin_cookie)
        .json(&serde_json::json!({ "reason": "Dibatalkan oleh admin" }))
        .send()
        .await?;
    assert_eq!(r_adm_forbidden.status(), reqwest::StatusCode::FORBIDDEN);

    let r_fin_ok = client
        .post(format!(
            "http://{}/api/finance/payouts/{}/cancel",
            addr, pending_payout_id_2
        ))
        .header(reqwest::header::COOKIE, &finance_cookie)
        .json(&serde_json::json!({ "reason": "Dibatalkan Biro Keuangan" }))
        .send()
        .await?;
    assert_eq!(r_fin_ok.status(), reqwest::StatusCode::OK);

    // 7. ID tidak ada -> 404
    let r_missing = client
        .post(format!("http://{}/api/finance/payouts/999999999/cancel", addr))
        .header(reqwest::header::COOKIE, &finance_cookie)
        .json(&serde_json::json!({ "reason": "Tidak ada" }))
        .send()
        .await?;
    assert_eq!(r_missing.status(), reqwest::StatusCode::NOT_FOUND);

    srv.abort();

    // Cleanup
    let _ = sqlx::query(
        "DELETE FROM audit_log WHERE action = 'PAYOUT_CANCEL_MANUAL' AND user_id = ANY($1)",
    )
    .bind([finance_user_id, admin_user_id])
    .execute(&pool)
    .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE id = $1")
        .bind(settlement_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenant_devices WHERE id = $1")
        .bind(device_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind([finance_user_id, admin_user_id, cashier_user_id])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

// ---------------------------------------------------------------------------
// Koreksi setelah pencairan oleh Admin Super IT:
// POST /api/admin/payouts/:id/adjust
// ---------------------------------------------------------------------------
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_admin_payout_adjust_rules() -> Result<(), Box<dyn std::error::Error>> {
    use axum::middleware::from_fn_with_state;
    use axum::routing::post;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::{admin, auth};
    use voucher_kantin_backend::AppState;

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    let uid = unique_id();

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'Stan Adjust', 'Pemilik Adjust', 'Mandiri', '11223344', true) RETURNING id",
    )
    .bind(format!("Kantin Adjust {}", uid))
    .fetch_one(&pool)
    .await?;

    let finance_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', 'Finance Adjust', true) RETURNING id",
    )
    .bind(format!("fin_adj_{}", uid))
    .fetch_one(&pool)
    .await?;

    let admin_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', 'Admin Adjust', true) RETURNING id",
    )
    .bind(format!("adm_adj_{}", uid))
    .fetch_one(&pool)
    .await?;

    let cashier_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, tenant_id, username, password_hash, display_name, is_active) VALUES ('tenant'::user_role, $1, $2, 'x', 'Kasir Adjust', true) RETURNING id",
    )
    .bind(tenant_id)
    .bind(format!("kasir_adj_{}", uid))
    .fetch_one(&pool)
    .await?;

    let device_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenant_devices (user_id, device_key_hash, label, approved_by) VALUES ($1, $2, 'HP Uji Adjust', $3) RETURNING id",
    )
    .bind(cashier_user_id)
    .bind(format!("dev_adj_{}", uid).as_bytes().to_vec())
    .bind(admin_user_id)
    .fetch_one(&pool)
    .await?;

    let confirmed_id: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, tenant_confirmed_by, tenant_device_id, tenant_confirmed_at) VALUES ($1, $2, 20000, 'confirmed'::payout_status, $3, $4, $5, now()) RETURNING id",
    )
    .bind(format!("KW-ADJ-C-{}", uid))
    .bind(tenant_id)
    .bind(finance_user_id)
    .bind(cashier_user_id)
    .bind(device_id)
    .fetch_one(&pool)
    .await?;

    let transferred_id: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by) VALUES ($1, $2, 15000, 'transferred'::payout_status, $3) RETURNING id",
    )
    .bind(format!("KW-ADJ-T-{}", uid))
    .bind(tenant_id)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;

    let pending_id: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by) VALUES ($1, $2, 10000, 'pending'::payout_status, $3) RETURNING id",
    )
    .bind(format!("KW-ADJ-P-{}", uid))
    .bind(tenant_id)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;

    let cancelled_with_adj_id: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, adjustment_amount, adjustment_note, status, created_by, cancelled_reason) VALUES ($1, $2, 10000, 1000, 'Adjustment lama', 'cancelled'::payout_status, $3, 'Batal uji') RETURNING id",
    )
    .bind(format!("KW-ADJ-X-{}", uid))
    .bind(tenant_id)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(20, 60),
        rate_limiter_short_code: RateLimiter::new(20, 60),
        rate_limiter_pair: RateLimiter::new(20, 60),
        rate_limiter_login: RateLimiter::new(20, 60),
    });

    let admin_routes = axum::Router::new()
        .route(
            "/payouts/:id/adjust",
            post(admin::handle_admin_payout_adjust),
        )
        .route_layer(from_fn_with_state(
            state.clone(),
            auth::admin_auth_middleware,
        ));
    let app = axum::Router::new()
        .nest("/api/admin", admin_routes)
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = reqwest::Client::new();
    let now_unix = Utc::now().timestamp();
    let admin_cookie = format!(
        "admin_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: admin_user_id,
                display_name: "Admin Adjust".to_string(),
                role: "admin".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 3600,
        )
    );
    let finance_cookie = format!(
        "finance_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: finance_user_id,
                display_name: "Finance Adjust".to_string(),
                role: "finance".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 3600,
        )
    );

    // 1. Finance tidak boleh memanggil adjust -> 401
    let r_fin = client
        .post(format!(
            "http://{}/api/admin/payouts/{}/adjust",
            addr, confirmed_id
        ))
        .header(reqwest::header::COOKIE, &finance_cookie)
        .json(&serde_json::json!({
            "adjustment_amount": -5000,
            "adjustment_note": "Coba finance"
        }))
        .send()
        .await?;
    assert_eq!(r_fin.status(), reqwest::StatusCode::UNAUTHORIZED);

    // 2. adjustment_amount = 0 dan adjustment_note kosong -> 400
    let r_zero = client
        .post(format!(
            "http://{}/api/admin/payouts/{}/adjust",
            addr, confirmed_id
        ))
        .header(reqwest::header::COOKIE, &admin_cookie)
        .json(&serde_json::json!({
            "adjustment_amount": 0,
            "adjustment_note": "Nol"
        }))
        .send()
        .await?;
    assert_eq!(r_zero.status(), reqwest::StatusCode::BAD_REQUEST);

    let r_empty_note = client
        .post(format!(
            "http://{}/api/admin/payouts/{}/adjust",
            addr, confirmed_id
        ))
        .header(reqwest::header::COOKIE, &admin_cookie)
        .json(&serde_json::json!({
            "adjustment_amount": -5000,
            "adjustment_note": "   "
        }))
        .send()
        .await?;
    assert_eq!(r_empty_note.status(), reqwest::StatusCode::BAD_REQUEST);

    // 3. Payout pending & cancelled (termasuk yang sudah punya adjustment sebelumnya) ditolak -> 409
    for (bad_id, expected_status) in [(pending_id, "pending"), (cancelled_with_adj_id, "cancelled")] {
        let r_conf = client
            .post(format!(
                "http://{}/api/admin/payouts/{}/adjust",
                addr, bad_id
            ))
            .header(reqwest::header::COOKIE, &admin_cookie)
            .json(&serde_json::json!({
                "adjustment_amount": 2500,
                "adjustment_note": "Koreksi status non-confirmed"
            }))
            .send()
            .await?;
        assert_eq!(r_conf.status(), reqwest::StatusCode::CONFLICT);
        let conf_json: serde_json::Value = r_conf.json().await?;
        let err_msg = conf_json["error"].as_str().unwrap_or("");
        assert!(
            err_msg.contains("Koreksi hanya dapat dilakukan pada payout yang sudah dikonfirmasi/dicairkan")
                && err_msg.contains(expected_status),
            "pesan 409 tidak sesuai untuk {}: {}",
            expected_status,
            err_msg
        );
    }

    // 4. Adjustment positif pertama pada payout confirmed -> 200
    let r_pos = client
        .post(format!(
            "http://{}/api/admin/payouts/{}/adjust",
            addr, confirmed_id
        ))
        .header(reqwest::header::COOKIE, &admin_cookie)
        .json(&serde_json::json!({
            "adjustment_amount": 5000,
            "adjustment_note": "Kurang transfer 1 voucher"
        }))
        .send()
        .await?;
    assert_eq!(r_pos.status(), reqwest::StatusCode::OK);
    let pos_json: serde_json::Value = r_pos.json().await?;
    assert_eq!(pos_json["adjustmentAmount"], 5000);
    assert_eq!(pos_json["adjustmentAmountDelta"], 5000);
    assert_eq!(pos_json["adjustmentNote"], "Kurang transfer 1 voucher");

    // 5. Multiple adjustment: adjustment negatif kedua -> terakumulasi & separator '; '
    let r_neg = client
        .post(format!(
            "http://{}/api/admin/payouts/{}/adjust",
            addr, confirmed_id
        ))
        .header(reqwest::header::COOKIE, &admin_cookie)
        .json(&serde_json::json!({
            "adjustment_amount": -2000,
            "adjustment_note": "Koreksi scan ganda tanggal 26 Okt"
        }))
        .send()
        .await?;
    assert_eq!(r_neg.status(), reqwest::StatusCode::OK);
    let neg_json: serde_json::Value = r_neg.json().await?;
    assert_eq!(neg_json["adjustmentAmount"], 3000);
    assert_eq!(neg_json["adjustmentAmountDelta"], -2000);
    assert_eq!(
        neg_json["adjustmentNote"],
        "Kurang transfer 1 voucher; Koreksi scan ganda tanggal 26 Okt"
    );

    let (db_adj, db_note): (i32, Option<String>) =
        sqlx::query_as("SELECT adjustment_amount, adjustment_note FROM payouts WHERE id = $1")
            .bind(confirmed_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(db_adj, 3000);
    assert_eq!(
        db_note.as_deref(),
        Some("Kurang transfer 1 voucher; Koreksi scan ganda tanggal 26 Okt")
    );

    let audit_rows: Vec<(serde_json::Value,)> = sqlx::query_as(
        "SELECT detail FROM audit_log WHERE action = 'PAYOUT_ADJUST' AND user_id = $1 AND detail->>'payout_id' = $2 ORDER BY id ASC",
    )
    .bind(admin_user_id)
    .bind(confirmed_id.to_string())
    .fetch_all(&pool)
    .await?;
    assert_eq!(audit_rows.len(), 2);
    assert_eq!(audit_rows[0].0["adjustment_amount_delta"], 5000);
    assert_eq!(audit_rows[0].0["new_total_adjustment"], 5000);
    assert_eq!(audit_rows[1].0["adjustment_amount_delta"], -2000);
    assert_eq!(audit_rows[1].0["new_total_adjustment"], 3000);

    // 5b. Payout berstatus 'transferred' (hasil konfirmasi tenant) harus berhasil di-adjust -> 200
    let r_trans = client
        .post(format!(
            "http://{}/api/admin/payouts/{}/adjust",
            addr, transferred_id
        ))
        .header(reqwest::header::COOKIE, &admin_cookie)
        .json(&serde_json::json!({
            "adjustment_amount": -5000,
            "adjustment_note": "Koreksi pasca pencairan transferred"
        }))
        .send()
        .await?;
    assert_eq!(r_trans.status(), reqwest::StatusCode::OK);
    let trans_json: serde_json::Value = r_trans.json().await?;
    assert_eq!(trans_json["payoutId"], transferred_id);
    assert_eq!(trans_json["adjustmentAmount"], -5000);
    assert_eq!(trans_json["adjustmentAmountDelta"], -5000);
    assert_eq!(
        trans_json["adjustmentNote"],
        "Koreksi pasca pencairan transferred"
    );

    let (trans_db_adj, trans_db_note): (i32, Option<String>) =
        sqlx::query_as("SELECT adjustment_amount, adjustment_note FROM payouts WHERE id = $1")
            .bind(transferred_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(trans_db_adj, -5000);
    assert_eq!(
        trans_db_note.as_deref(),
        Some("Koreksi pasca pencairan transferred")
    );

    let trans_audit_rows: Vec<(serde_json::Value,)> = sqlx::query_as(
        "SELECT detail FROM audit_log WHERE action = 'PAYOUT_ADJUST' AND user_id = $1 AND detail->>'payout_id' = $2",
    )
    .bind(admin_user_id)
    .bind(transferred_id.to_string())
    .fetch_all(&pool)
    .await?;
    assert_eq!(trans_audit_rows.len(), 1);
    assert_eq!(trans_audit_rows[0].0["adjustment_amount_delta"], -5000);
    assert_eq!(trans_audit_rows[0].0["new_total_adjustment"], -5000);

    // 6. ID tidak ditemukan -> 404
    let r_missing = client
        .post(format!("http://{}/api/admin/payouts/999999999/adjust", addr))
        .header(reqwest::header::COOKIE, &admin_cookie)
        .json(&serde_json::json!({
            "adjustment_amount": -1000,
            "adjustment_note": "Tidak ada"
        }))
        .send()
        .await?;
    assert_eq!(r_missing.status(), reqwest::StatusCode::NOT_FOUND);

    srv.abort();

    // Cleanup
    let _ = sqlx::query(
        "DELETE FROM audit_log WHERE action = 'PAYOUT_ADJUST' AND user_id = $1",
    )
    .bind(admin_user_id)
    .execute(&pool)
    .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenant_devices WHERE id = $1")
        .bind(device_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind([finance_user_id, admin_user_id, cashier_user_id])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

// ---------------------------------------------------------------------------
// Uji integrasi GET /api/finance/cash-report.pdf (laporan kas harian PDF)
// ---------------------------------------------------------------------------
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_finance_cash_report_pdf_rules() -> Result<(), Box<dyn std::error::Error>> {
    use axum::middleware::from_fn_with_state;
    use axum::routing::get;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::{auth, finance};
    use voucher_kantin_backend::AppState;

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    let uid = unique_id();

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'Stan Kas', 'Pemilik Kas', 'BRI', '9876543210', true) RETURNING id",
    )
    .bind(format!("Kantin Kas {}", uid))
    .fetch_one(&pool)
    .await?;

    let officer_a_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', $2, true) RETURNING id",
    )
    .bind(format!("fin_kas_a_{}", uid))
    .bind(format!("Petugas Kas A {}", uid))
    .fetch_one(&pool)
    .await?;

    let officer_b_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', $2, true) RETURNING id",
    )
    .bind(format!("fin_kas_b_{}", uid))
    .bind(format!("Petugas Kas B {}", uid))
    .fetch_one(&pool)
    .await?;

    let admin_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', $2, true) RETURNING id",
    )
    .bind(format!("adm_kas_{}", uid))
    .bind(format!("Admin Kas {}", uid))
    .fetch_one(&pool)
    .await?;

    let cashier_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, tenant_id, username, password_hash, display_name, is_active) VALUES ('tenant'::user_role, $1, $2, 'x', 'Kasir Kas', true) RETURNING id",
    )
    .bind(tenant_id)
    .bind(format!("kasir_kas_{}", uid))
    .fetch_one(&pool)
    .await?;

    let device_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenant_devices (user_id, device_key_hash, label, approved_by) VALUES ($1, $2, 'HP Uji Kas', $3) RETURNING id",
    )
    .bind(cashier_user_id)
    .bind(format!("dev_kas_{}", uid).as_bytes().to_vec())
    .bind(admin_user_id)
    .fetch_one(&pool)
    .await?;

    // Target tanggal uji terisolasi: 2026-10-26 WIB.
    // Petugas A:
    //  1) confirmed pada 2026-10-26 17:00 WIB: amount=20000, adjustment=-5000 => 15000
    //  2) transferred pada 2026-10-26 23:30 WIB (16:30 UTC di hari yg sama): amount=15000, adjustment=2000 => 17000
    //  Total Petugas A: count=2, nominal=32000.
    sqlx::query(
        r#"
        INSERT INTO payouts (
            receipt_no, tenant_id, amount, adjustment_amount, adjustment_note,
            status, created_by, tenant_confirmed_by, tenant_device_id, tenant_confirmed_at
        )
        VALUES ($1, $2, 20000, -5000, 'Koreksi uji A', 'confirmed'::payout_status, $3, $4, $5, '2026-10-26 17:00:00+07'::timestamptz)
        "#,
    )
    .bind(format!("KW-KAS-A1-{}", uid))
    .bind(tenant_id)
    .bind(officer_a_id)
    .bind(cashier_user_id)
    .bind(device_id)
    .execute(&pool)
    .await?;

    sqlx::query(
        r#"
        INSERT INTO payouts (
            receipt_no, tenant_id, amount, adjustment_amount, adjustment_note,
            status, created_by, confirmed_at
        )
        VALUES ($1, $2, 15000, 2000, 'Kurang bayar uji A', 'transferred'::payout_status, $3, '2026-10-26 23:30:00+07'::timestamptz)
        "#,
    )
    .bind(format!("KW-KAS-A2-{}", uid))
    .bind(tenant_id)
    .bind(officer_a_id)
    .execute(&pool)
    .await?;

    // Petugas B:
    //  1) transferred pada 2026-10-26 00:30 WIB (2026-10-25 17:30 UTC -> tetap 2026-10-26 WIB): amount=10000 => 10000
    sqlx::query(
        r#"
        INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, confirmed_at)
        VALUES ($1, $2, 10000, 'transferred'::payout_status, $3, '2026-10-26 00:30:00+07'::timestamptz)
        "#,
    )
    .bind(format!("KW-KAS-B1-{}", uid))
    .bind(tenant_id)
    .bind(officer_b_id)
    .execute(&pool)
    .await?;

    // Payout yang TIDAK boleh ikut terhitung:
    // - status 'pending' pada 2026-10-26
    // - status 'cancelled' pada 2026-10-26
    // - status 'disputed' pada 2026-10-26
    // - status 'transferred' pada tanggal berbeda (2026-10-25 WIB)
    sqlx::query(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, created_at) VALUES ($1, $2, 50000, 'pending'::payout_status, $3, '2026-10-26 12:00:00+07'::timestamptz)",
    )
    .bind(format!("KW-KAS-P-{}", uid))
    .bind(tenant_id)
    .bind(officer_a_id)
    .execute(&pool)
    .await?;

    sqlx::query(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, created_at, cancelled_reason) VALUES ($1, $2, 60000, 'cancelled'::payout_status, $3, '2026-10-26 13:00:00+07'::timestamptz, 'Batal uji')",
    )
    .bind(format!("KW-KAS-C-{}", uid))
    .bind(tenant_id)
    .bind(officer_b_id)
    .execute(&pool)
    .await?;

    sqlx::query(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, created_at, dispute_reason) VALUES ($1, $2, 70000, 'disputed'::payout_status, $3, '2026-10-26 14:00:00+07'::timestamptz, 'Sengketa uji')",
    )
    .bind(format!("KW-KAS-D-{}", uid))
    .bind(tenant_id)
    .bind(officer_b_id)
    .execute(&pool)
    .await?;

    sqlx::query(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, confirmed_at) VALUES ($1, $2, 80000, 'transferred'::payout_status, $3, '2026-10-25 18:00:00+07'::timestamptz)",
    )
    .bind(format!("KW-KAS-OLD-{}", uid))
    .bind(tenant_id)
    .bind(officer_a_id)
    .execute(&pool)
    .await?;

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(20, 60),
        rate_limiter_short_code: RateLimiter::new(20, 60),
        rate_limiter_pair: RateLimiter::new(20, 60),
        rate_limiter_login: RateLimiter::new(20, 60),
    });

    let finance_routes = axum::Router::new()
        .route("/cash-report.pdf", get(finance::handle_finance_cash_report_pdf))
        .route_layer(from_fn_with_state(
            state.clone(),
            auth::finance_auth_middleware,
        ));

    let app = axum::Router::new()
        .nest("/api/finance", finance_routes)
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = reqwest::Client::new();
    let now_unix = Utc::now().timestamp();
    let finance_name = format!("Petugas Kas A {}", uid);
    let finance_cookie = format!(
        "finance_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: officer_a_id,
                display_name: finance_name.clone(),
                role: "finance".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 28_800,
        )
    );
    let admin_cookie = format!(
        "admin_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: admin_user_id,
                display_name: format!("Admin Kas {}", uid),
                role: "admin".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 28_800,
        )
    );

    // 1. Tanpa sesi -> 401 Unauthorized
    let no_auth = client
        .get(format!("http://{}/api/finance/cash-report.pdf?date=2026-10-26", addr))
        .send()
        .await?;
    assert_eq!(no_auth.status(), reqwest::StatusCode::UNAUTHORIZED);

    // 2. Format tanggal tidak valid -> 400 Bad Request
    let bad_date = client
        .get(format!("http://{}/api/finance/cash-report.pdf?date=26-10-2026", addr))
        .header(reqwest::header::COOKIE, &finance_cookie)
        .send()
        .await?;
    assert_eq!(bad_date.status(), reqwest::StatusCode::BAD_REQUEST);

    // 3. Unduh laporan 2026-10-26 -> 200 PDF dengan agregasi confirmed + transferred + adjustment
    let ok_res = client
        .get(format!("http://{}/api/finance/cash-report.pdf?date=2026-10-26", addr))
        .header(reqwest::header::COOKIE, &finance_cookie)
        .send()
        .await?;
    assert_eq!(ok_res.status(), reqwest::StatusCode::OK);
    assert_eq!(
        ok_res
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("application/pdf")
    );
    assert_eq!(
        ok_res
            .headers()
            .get(reqwest::header::CONTENT_DISPOSITION)
            .and_then(|v| v.to_str().ok()),
        Some("attachment; filename=\"laporan-kas-2026-10-26.pdf\"")
    );
    assert_eq!(
        ok_res
            .headers()
            .get(reqwest::header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    let ok_bytes = ok_res.bytes().await?;
    assert!(ok_bytes.starts_with(b"%PDF-"));
    let ok_text = String::from_utf8_lossy(&ok_bytes);
    assert!(ok_text.contains("Laporan Kas Harian - 26/10/2026"));
    assert!(ok_text.contains(&format!("oleh {}", finance_name)));
    assert!(ok_text.contains(&format!("Petugas Kas A {}", uid)));
    assert!(ok_text.contains("Rp 32.000"));
    assert!(ok_text.contains(&format!("Petugas Kas B {}", uid)));
    assert!(ok_text.contains("Rp 10.000"));
    assert!(ok_text.contains("TOTAL"));
    assert!(ok_text.contains("Rp 42.000"));
    assert!(ok_text.contains("Laporan ini dicocokkan dengan uang di kas kecil. Tanda tangan: ____________"));

    // 4. Tanggal kosong payout (2026-10-24) memakai admin_sess -> tetap 200 PDF dengan total 0
    let empty_res = client
        .get(format!("http://{}/api/finance/cash-report.pdf?date=2026-10-24", addr))
        .header(reqwest::header::COOKIE, &admin_cookie)
        .send()
        .await?;
    assert_eq!(empty_res.status(), reqwest::StatusCode::OK);
    assert_eq!(
        empty_res
            .headers()
            .get(reqwest::header::CONTENT_DISPOSITION)
            .and_then(|v| v.to_str().ok()),
        Some("attachment; filename=\"laporan-kas-2026-10-24.pdf\"")
    );
    let empty_bytes = empty_res.bytes().await?;
    assert!(empty_bytes.starts_with(b"%PDF-"));
    let empty_text = String::from_utf8_lossy(&empty_bytes);
    assert!(empty_text.contains("Laporan Kas Harian - 24/10/2026"));
    assert!(empty_text.contains("TOTAL"));
    assert!(empty_text.contains("Rp 0"));

    // 5. Tanpa parameter date -> default hari ini WIB
    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let today_wib = Utc::now().with_timezone(&wib).date_naive();
    let today_iso = today_wib.format("%Y-%m-%d").to_string();
    let today_dmy = today_wib.format("%d/%m/%Y").to_string();
    let default_res = client
        .get(format!("http://{}/api/finance/cash-report.pdf", addr))
        .header(reqwest::header::COOKIE, &finance_cookie)
        .send()
        .await?;
    assert_eq!(default_res.status(), reqwest::StatusCode::OK);
    assert_eq!(
        default_res
            .headers()
            .get(reqwest::header::CONTENT_DISPOSITION)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string),
        Some(format!("attachment; filename=\"laporan-kas-{}.pdf\"", today_iso))
    );
    let default_bytes = default_res.bytes().await?;
    assert!(default_bytes.starts_with(b"%PDF-"));
    assert!(String::from_utf8_lossy(&default_bytes)
        .contains(&format!("Laporan Kas Harian - {}", today_dmy)));

    // 6. Audit log CASH_REPORT_DOWNLOAD tercatat lengkap
    let audit_rows: Vec<(serde_json::Value,)> = sqlx::query_as(
        "SELECT detail FROM audit_log WHERE action = 'CASH_REPORT_DOWNLOAD' AND user_id = $1 AND detail->>'date' = '2026-10-26'",
    )
    .bind(officer_a_id)
    .fetch_all(&pool)
    .await?;
    assert_eq!(audit_rows.len(), 1);
    assert_eq!(audit_rows[0].0["user_id"], officer_a_id);
    assert_eq!(audit_rows[0].0["finance_name"], finance_name);

    let audit_admin_rows: Vec<(serde_json::Value,)> = sqlx::query_as(
        "SELECT detail FROM audit_log WHERE action = 'CASH_REPORT_DOWNLOAD' AND user_id = $1 AND detail->>'date' = '2026-10-24'",
    )
    .bind(admin_user_id)
    .fetch_all(&pool)
    .await?;
    assert_eq!(audit_admin_rows.len(), 1);
    assert_eq!(audit_admin_rows[0].0["user_id"], admin_user_id);

    srv.abort();

    // Cleanup
    let _ = sqlx::query(
        "DELETE FROM audit_log WHERE action = 'CASH_REPORT_DOWNLOAD' AND user_id = ANY($1)",
    )
    .bind([officer_a_id, admin_user_id])
    .execute(&pool)
    .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenant_devices WHERE id = $1")
        .bind(device_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind([officer_a_id, officer_b_id, admin_user_id, cashier_user_id])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

// ---------------------------------------------------------------------------
// Uji integrasi GET /api/finance/monthly.xlsx (rekap bulanan Excel akuntansi)
// ---------------------------------------------------------------------------
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_finance_monthly_xlsx_rules() -> Result<(), Box<dyn std::error::Error>> {
    use axum::middleware::from_fn_with_state;
    use axum::routing::get;
    use calamine::{open_workbook_from_rs, Data, Reader, Xlsx};
    use chrono::Datelike;
    use std::io::Cursor;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::{auth, finance};
    use voucher_kantin_backend::AppState;

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    let uid = unique_id();

    let stale_tenant_ids: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM tenants WHERE name LIKE 'Kantin Bulanan %'",
    )
    .fetch_all(&pool)
    .await?;
    if !stale_tenant_ids.is_empty() {
        let _ = sqlx::query("DELETE FROM settlements WHERE tenant_id = ANY($1)")
            .bind(stale_tenant_ids.as_slice())
            .execute(&pool)
            .await;
        let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = ANY($1)")
            .bind(stale_tenant_ids.as_slice())
            .execute(&pool)
            .await;
        let stale_user_ids: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM users WHERE username LIKE 'fin_xlsx_%' OR username LIKE 'adm_xlsx_%' OR username LIKE 'kasir_xlsx_%'",
        )
        .fetch_all(&pool)
        .await?;
        let _ = sqlx::query("DELETE FROM tenant_devices WHERE user_id = ANY($1) OR approved_by = ANY($1)")
            .bind(stale_user_ids.as_slice())
            .execute(&pool)
            .await;
        let _ = sqlx::query("DELETE FROM audit_log WHERE action = 'MONTHLY_REPORT_DOWNLOAD' AND user_id = ANY($1)")
            .bind(stale_user_ids.as_slice())
            .execute(&pool)
            .await;
        let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
            .bind(stale_user_ids.as_slice())
            .execute(&pool)
            .await;
        let _ = sqlx::query("DELETE FROM tenants WHERE id = ANY($1)")
            .bind(stale_tenant_ids.as_slice())
            .execute(&pool)
            .await;
    }

    let tenant_a_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'Stan Xlsx A', 'Ibu Xlsx A', 'BCA', '111000111', true) RETURNING id",
    )
    .bind(format!("Kantin Bulanan A {}", uid))
    .fetch_one(&pool)
    .await?;

    let tenant_b_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'Stan Xlsx B', 'Pak Xlsx B', 'Mandiri', '222000222', true) RETURNING id",
    )
    .bind(format!("Kantin Bulanan B {}", uid))
    .fetch_one(&pool)
    .await?;

    let officer_a_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', $2, true) RETURNING id",
    )
    .bind(format!("fin_xlsx_a_{}", uid))
    .bind(format!("Petugas Xlsx A {}", uid))
    .fetch_one(&pool)
    .await?;

    let officer_b_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', $2, true) RETURNING id",
    )
    .bind(format!("fin_xlsx_b_{}", uid))
    .bind(format!("Petugas Xlsx B {}", uid))
    .fetch_one(&pool)
    .await?;

    let admin_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', $2, true) RETURNING id",
    )
    .bind(format!("adm_xlsx_{}", uid))
    .bind(format!("Admin Xlsx {}", uid))
    .fetch_one(&pool)
    .await?;

    let cashier_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, tenant_id, username, password_hash, display_name, is_active) VALUES ('tenant'::user_role, $1, $2, 'x', 'Kasir Xlsx', true) RETURNING id",
    )
    .bind(tenant_a_id)
    .bind(format!("kasir_xlsx_{}", uid))
    .fetch_one(&pool)
    .await?;

    let device_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenant_devices (user_id, device_key_hash, label, approved_by) VALUES ($1, $2, 'HP Uji Xlsx', $3) RETURNING id",
    )
    .bind(cashier_user_id)
    .bind(format!("dev_xlsx_{}", uid).as_bytes().to_vec())
    .bind(admin_user_id)
    .fetch_one(&pool)
    .await?;

    // Target bulan terisolasi: 2021-05 WIB (kosong: 2021-03 WIB)
    // Payout 1 (Tenant A): confirmed pada 2021-05-01 00:30 WIB (UTC = 2021-04-30 17:30Z -> wajib masuk 2021-05 WIB!)
    //   amount = 50000, adjustment = -5000 => Total Dibayar = 45000, 2 settlement (6 + 4 = 10 voucher)
    let p1_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO payouts (
            receipt_no, tenant_id, amount, adjustment_amount, adjustment_note,
            status, created_by, tenant_confirmed_by, tenant_device_id, tenant_confirmed_at
        )
        VALUES ($1, $2, 50000, -5000, 'Koreksi scan ganda', 'confirmed'::payout_status, $3, $4, $5, '2021-05-01 00:30:00+07'::timestamptz)
        RETURNING id
        "#,
    )
    .bind(format!("X1-{}", uid))
    .bind(tenant_a_id)
    .bind(officer_a_id)
    .bind(cashier_user_id)
    .bind(device_id)
    .fetch_one(&pool)
    .await?;

    sqlx::query(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id) VALUES ($1, '2021-04-29'::date, 6, 30000, 'paid'::settlement_status, $2), ($1, '2021-04-30'::date, 4, 20000, 'paid'::settlement_status, $2)",
    )
    .bind(tenant_a_id)
    .bind(p1_id)
    .execute(&pool)
    .await?;

    // Payout 2 (Tenant B): transferred pada 2021-05-15 16:30 WIB, amount = 100000, 1 settlement (20 voucher)
    let p2_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO payouts (
            receipt_no, tenant_id, amount, status, created_by, confirmed_at
        )
        VALUES ($1, $2, 100000, 'transferred'::payout_status, $3, '2021-05-15 16:30:00+07'::timestamptz)
        RETURNING id
        "#,
    )
    .bind(format!("X2-{}", uid))
    .bind(tenant_b_id)
    .bind(officer_b_id)
    .fetch_one(&pool)
    .await?;

    sqlx::query(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id) VALUES ($1, '2021-05-15'::date, 20, 100000, 'paid'::settlement_status, $2)",
    )
    .bind(tenant_b_id)
    .bind(p2_id)
    .execute(&pool)
    .await?;

    // Payout 3 (Tenant A): transferred pada 2021-05-31 23:45 WIB, amount = 25000, adjustment = 2000 => 27000, 5 voucher
    let p3_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO payouts (
            receipt_no, tenant_id, amount, adjustment_amount, adjustment_note,
            status, created_by, confirmed_at
        )
        VALUES ($1, $2, 25000, 2000, 'Tambahan koreksi', 'transferred'::payout_status, $3, '2021-05-31 23:45:00+07'::timestamptz)
        RETURNING id
        "#,
    )
    .bind(format!("X3-{}", uid))
    .bind(tenant_a_id)
    .bind(officer_a_id)
    .fetch_one(&pool)
    .await?;

    sqlx::query(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id) VALUES ($1, '2021-05-31'::date, 5, 25000, 'paid'::settlement_status, $2)",
    )
    .bind(tenant_a_id)
    .bind(p3_id)
    .execute(&pool)
    .await?;

    // Payout yang TIDAK boleh masuk rekap 2021-05:
    // - pending / cancelled / disputed pada 2021-05
    // - transferred pada bulan sebelumnya (2021-04-30 23:59 WIB) & bulan sesudahnya (2021-06-01 00:05 WIB)
    sqlx::query(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, created_at) VALUES ($1, $2, 99000, 'pending'::payout_status, $3, '2021-05-10 12:00:00+07'::timestamptz)",
    )
    .bind(format!("XP-{}", uid))
    .bind(tenant_a_id)
    .bind(officer_a_id)
    .execute(&pool)
    .await?;

    sqlx::query(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, created_at, cancelled_reason) VALUES ($1, $2, 88000, 'cancelled'::payout_status, $3, '2021-05-11 12:00:00+07'::timestamptz, 'Batal')",
    )
    .bind(format!("XC-{}", uid))
    .bind(tenant_b_id)
    .bind(officer_b_id)
    .execute(&pool)
    .await?;

    sqlx::query(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, created_at, dispute_reason) VALUES ($1, $2, 77000, 'disputed'::payout_status, $3, '2021-05-12 12:00:00+07'::timestamptz, 'Sengketa')",
    )
    .bind(format!("XD-{}", uid))
    .bind(tenant_b_id)
    .bind(officer_b_id)
    .execute(&pool)
    .await?;

    sqlx::query(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, confirmed_at) VALUES ($1, $2, 66000, 'transferred'::payout_status, $3, '2021-04-30 23:59:00+07'::timestamptz)",
    )
    .bind(format!("X0-{}", uid))
    .bind(tenant_a_id)
    .bind(officer_a_id)
    .execute(&pool)
    .await?;

    sqlx::query(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, confirmed_at) VALUES ($1, $2, 55000, 'transferred'::payout_status, $3, '2021-06-01 00:05:00+07'::timestamptz)",
    )
    .bind(format!("XN-{}", uid))
    .bind(tenant_b_id)
    .bind(officer_b_id)
    .execute(&pool)
    .await?;

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(20, 60),
        rate_limiter_short_code: RateLimiter::new(20, 60),
        rate_limiter_pair: RateLimiter::new(20, 60),
        rate_limiter_login: RateLimiter::new(20, 60),
    });

    let finance_routes = axum::Router::new()
        .route("/monthly.xlsx", get(finance::handle_finance_monthly_xlsx))
        .route_layer(from_fn_with_state(
            state.clone(),
            auth::finance_auth_middleware,
        ));

    let app = axum::Router::new()
        .nest("/api/finance", finance_routes)
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = reqwest::Client::new();
    let now_unix = Utc::now().timestamp();
    let finance_name = format!("Petugas Xlsx A {}", uid);
    let finance_cookie = format!(
        "finance_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: officer_a_id,
                display_name: finance_name.clone(),
                role: "finance".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 28_800,
        )
    );
    let admin_cookie = format!(
        "admin_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: admin_user_id,
                display_name: format!("Admin Xlsx {}", uid),
                role: "admin".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 28_800,
        )
    );

    // 1. Tanpa sesi -> 401 Unauthorized
    let no_auth = client
        .get(format!("http://{}/api/finance/monthly.xlsx?month=2021-05", addr))
        .send()
        .await?;
    assert_eq!(no_auth.status(), reqwest::StatusCode::UNAUTHORIZED);

    // 2. Bulan tidak valid -> 400 Bad Request
    let bad_month = client
        .get(format!("http://{}/api/finance/monthly.xlsx?month=2021-13", addr))
        .header(reqwest::header::COOKIE, &finance_cookie)
        .send()
        .await?;
    assert_eq!(bad_month.status(), reqwest::StatusCode::BAD_REQUEST);

    // 3. Unduh rekap 2021-05 -> 200 XLSX dengan 2 sheet & perhitungan akurat
    let ok_res = client
        .get(format!("http://{}/api/finance/monthly.xlsx?month=2021-05", addr))
        .header(reqwest::header::COOKIE, &finance_cookie)
        .send()
        .await?;
    assert_eq!(ok_res.status(), reqwest::StatusCode::OK);
    assert_eq!(
        ok_res
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet")
    );
    assert_eq!(
        ok_res
            .headers()
            .get(reqwest::header::CONTENT_DISPOSITION)
            .and_then(|v| v.to_str().ok()),
        Some("attachment; filename=\"rekap-bulanan-2021-05.xlsx\"")
    );
    assert_eq!(
        ok_res
            .headers()
            .get(reqwest::header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    let ok_bytes = ok_res.bytes().await?;
    assert!(ok_bytes.starts_with(b"PK"));

    let mut wb: Xlsx<_> = open_workbook_from_rs(Cursor::new(ok_bytes.to_vec()))?;
    assert_eq!(
        wb.sheet_names(),
        vec![
            "Rekap Payout".to_string(),
            "Ringkasan per Tenant".to_string()
        ]
    );

    let s1 = wb.worksheet_range("Rekap Payout")?;
    assert_eq!(s1.rows().count(), 5); // 1 header + 3 payout + 1 TOTAL
    assert_eq!(
        s1.get_value((1, 2)),
        Some(&Data::String(format!("X1-{}", uid)))
    );
    assert_eq!(s1.get_value((1, 5)), Some(&Data::Float(10.0)));
    assert_eq!(s1.get_value((1, 6)), Some(&Data::Float(50_000.0)));
    assert_eq!(s1.get_value((1, 7)), Some(&Data::Float(-5_000.0)));
    assert_eq!(s1.get_value((1, 8)), Some(&Data::Float(45_000.0)));
    assert_eq!(s1.get_value((4, 0)), Some(&Data::String("TOTAL".to_string())));
    assert_eq!(s1.get_value((4, 5)), Some(&Data::Float(35.0)));
    assert_eq!(s1.get_value((4, 6)), Some(&Data::Float(175_000.0)));
    assert_eq!(s1.get_value((4, 7)), Some(&Data::Float(-3_000.0)));
    assert_eq!(s1.get_value((4, 8)), Some(&Data::Float(172_000.0)));

    let s2 = wb.worksheet_range("Ringkasan per Tenant")?;
    assert_eq!(s2.rows().count(), 4); // 1 header + 2 tenant + 1 TOTAL
    assert_eq!(
        s2.get_value((1, 1)),
        Some(&Data::String(format!("Kantin Bulanan B {}", uid)))
    );
    assert_eq!(s2.get_value((1, 2)), Some(&Data::Float(1.0)));
    assert_eq!(s2.get_value((1, 3)), Some(&Data::Float(20.0)));
    assert_eq!(s2.get_value((1, 4)), Some(&Data::Float(100_000.0)));
    assert_eq!(
        s2.get_value((2, 1)),
        Some(&Data::String(format!("Kantin Bulanan A {}", uid)))
    );
    assert_eq!(s2.get_value((2, 2)), Some(&Data::Float(2.0)));
    assert_eq!(s2.get_value((2, 3)), Some(&Data::Float(15.0)));
    assert_eq!(s2.get_value((2, 4)), Some(&Data::Float(72_000.0)));
    assert_eq!(s2.get_value((3, 0)), Some(&Data::String("TOTAL".to_string())));
    assert_eq!(s2.get_value((3, 2)), Some(&Data::Float(3.0)));
    assert_eq!(s2.get_value((3, 3)), Some(&Data::Float(35.0)));
    assert_eq!(s2.get_value((3, 4)), Some(&Data::Float(172_000.0)));

    // 4. Bulan kosong (2021-03) memakai admin_sess -> tetap 200 XLSX valid & TOTAL 0
    let empty_res = client
        .get(format!("http://{}/api/finance/monthly.xlsx?month=2021-03", addr))
        .header(reqwest::header::COOKIE, &admin_cookie)
        .send()
        .await?;
    assert_eq!(empty_res.status(), reqwest::StatusCode::OK);
    let empty_bytes = empty_res.bytes().await?;
    assert!(empty_bytes.starts_with(b"PK"));
    let mut empty_wb: Xlsx<_> = open_workbook_from_rs(Cursor::new(empty_bytes.to_vec()))?;
    let es1 = empty_wb.worksheet_range("Rekap Payout")?;
    assert_eq!(es1.get_value((1, 0)), Some(&Data::String("TOTAL".to_string())));
    assert_eq!(es1.get_value((1, 8)), Some(&Data::Float(0.0)));
    let es2 = empty_wb.worksheet_range("Ringkasan per Tenant")?;
    assert_eq!(es2.get_value((1, 0)), Some(&Data::String("TOTAL".to_string())));
    assert_eq!(es2.get_value((1, 4)), Some(&Data::Float(0.0)));

    // 5. Tanpa parameter month -> default bulan berjalan WIB
    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let today_wib = Utc::now().with_timezone(&wib).date_naive();
    let expected_ym = format!("{:04}-{:02}", today_wib.year(), today_wib.month());
    let def_res = client
        .get(format!("http://{}/api/finance/monthly.xlsx", addr))
        .header(reqwest::header::COOKIE, &finance_cookie)
        .send()
        .await?;
    assert_eq!(def_res.status(), reqwest::StatusCode::OK);
    assert_eq!(
        def_res
            .headers()
            .get(reqwest::header::CONTENT_DISPOSITION)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string),
        Some(format!("attachment; filename=\"rekap-bulanan-{}.xlsx\"", expected_ym))
    );
    let def_bytes = def_res.bytes().await?;
    assert!(def_bytes.starts_with(b"PK"));

    // 6. Audit log MONTHLY_REPORT_DOWNLOAD tercatat lengkap
    let audit_fin: Vec<(serde_json::Value,)> = sqlx::query_as(
        "SELECT detail FROM audit_log WHERE action = 'MONTHLY_REPORT_DOWNLOAD' AND user_id = $1 AND detail->>'month' = '2021-05'",
    )
    .bind(officer_a_id)
    .fetch_all(&pool)
    .await?;
    assert_eq!(audit_fin.len(), 1);
    assert_eq!(audit_fin[0].0["user_id"], officer_a_id);
    assert_eq!(audit_fin[0].0["finance_name"], finance_name);
    assert_eq!(audit_fin[0].0["row_count"], 3);

    let audit_adm: Vec<(serde_json::Value,)> = sqlx::query_as(
        "SELECT detail FROM audit_log WHERE action = 'MONTHLY_REPORT_DOWNLOAD' AND user_id = $1 AND detail->>'month' = '2021-03'",
    )
    .bind(admin_user_id)
    .fetch_all(&pool)
    .await?;
    assert_eq!(audit_adm.len(), 1);
    assert_eq!(audit_adm[0].0["row_count"], 0);

    srv.abort();

    // Cleanup (FK-safe order)
    let _ = sqlx::query(
        "DELETE FROM audit_log WHERE action = 'MONTHLY_REPORT_DOWNLOAD' AND user_id = ANY($1)",
    )
    .bind([officer_a_id, admin_user_id])
    .execute(&pool)
    .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE tenant_id = ANY($1)")
        .bind([tenant_a_id, tenant_b_id])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = ANY($1)")
        .bind([tenant_a_id, tenant_b_id])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenant_devices WHERE id = $1")
        .bind(device_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind([officer_a_id, officer_b_id, admin_user_id, cashier_user_id])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = ANY($1)")
        .bind([tenant_a_id, tenant_b_id])
        .execute(&pool)
        .await;

    Ok(())
}

// ---------------------------------------------------------------------------
// Uji integrasi GET /api/admin/audit (pagination, filter, auth, hash chain)
// ---------------------------------------------------------------------------
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_admin_audit_endpoint_rules() -> Result<(), Box<dyn std::error::Error>> {
    use axum::middleware::from_fn_with_state;
    use axum::routing::get;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::{admin, auth};
    use voucher_kantin_backend::AppState;

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    let uid = unique_id();

    let admin_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', $2, true) RETURNING id",
    )
    .bind(format!("adm_audit_{}", uid))
    .bind(format!("Admin Audit {}", uid))
    .fetch_one(&pool)
    .await?;

    let target_user_a: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', $2, true) RETURNING id",
    )
    .bind(format!("fin_audit_a_{}", uid))
    .bind(format!("Petugas Audit A {}", uid))
    .fetch_one(&pool)
    .await?;

    let target_user_b: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', $2, true) RETURNING id",
    )
    .bind(format!("fin_audit_b_{}", uid))
    .bind(format!("Petugas Audit B {}", uid))
    .fetch_one(&pool)
    .await?;

    let act_login = format!("AUDIT_TEST_LOGIN_{}", uid);
    let act_void = format!("AUDIT_TEST_VOID_{}", uid);
    let act_adjust = format!("AUDIT_TEST_ADJUST_{}", uid);

    let mut created_ids = Vec::new();
    for (u_id, action, reason, seq) in [
        (target_user_a, act_login.as_str(), "Login A1", 1),
        (target_user_a, act_void.as_str(), "Void A2", 2),
        (target_user_a, act_login.as_str(), "Login A3", 3),
        (target_user_a, act_adjust.as_str(), "Adjust A4", 4),
        (target_user_b, act_void.as_str(), "Void B5", 5),
    ] {
        let audit_id = db::write_audit_log(
            &pool,
            Some(u_id),
            action,
            None,
            serde_json::json!({ "uid": uid, "seq": seq }),
            Some(reason),
            Some("192.168.10.25"),
        )
        .await?;
        created_ids.push(audit_id);
    }

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(20, 60),
        rate_limiter_short_code: RateLimiter::new(20, 60),
        rate_limiter_pair: RateLimiter::new(20, 60),
        rate_limiter_login: RateLimiter::new(20, 60),
    });

    let admin_routes = axum::Router::new()
        .route("/audit", get(admin::handle_admin_audit))
        .route_layer(from_fn_with_state(
            state.clone(),
            auth::admin_auth_middleware,
        ));
    let app = axum::Router::new()
        .nest("/api/admin", admin_routes)
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = reqwest::Client::new();
    let now_unix = Utc::now().timestamp();
    let admin_cookie = format!(
        "admin_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: admin_user_id,
                display_name: format!("Admin Audit {}", uid),
                role: "admin".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 28_800,
        )
    );
    let finance_cookie = format!(
        "finance_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: target_user_a,
                display_name: format!("Petugas Audit A {}", uid),
                role: "finance".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 28_800,
        )
    );
    let finance_in_admin_cookie = format!(
        "admin_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: target_user_a,
                display_name: format!("Petugas Audit A {}", uid),
                role: "finance".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 28_800,
        )
    );

    // 1. Tanpa sesi & role finance -> 401
    let no_auth = client
        .get(format!("http://{}/api/admin/audit", addr))
        .send()
        .await?;
    assert_eq!(no_auth.status(), reqwest::StatusCode::UNAUTHORIZED);

    for bad_cookie in [&finance_cookie, &finance_in_admin_cookie] {
        let fin_res = client
            .get(format!("http://{}/api/admin/audit", addr))
            .header(reqwest::header::COOKIE, bad_cookie)
            .send()
            .await?;
        assert_eq!(fin_res.status(), reqwest::StatusCode::UNAUTHORIZED);
    }

    // 2. Validasi query parameter -> 400 Bad Request
    for bad_query in [
        "limit=101",
        "limit=0",
        "page=0",
        "page=abc",
        "from=26-10-2026",
        "from=2026-10-28&to=2026-10-26",
        "user_id=bukan_angka",
    ] {
        let r_bad = client
            .get(format!("http://{}/api/admin/audit?{}", addr, bad_query))
            .header(reqwest::header::COOKIE, &admin_cookie)
            .send()
            .await?;
        assert_eq!(
            r_bad.status(),
            reqwest::StatusCode::BAD_REQUEST,
            "query {}",
            bad_query
        );
    }

    // 3. Filter user_id + pagination (4 baris milik target_user_a -> page 1 & page 2 masing-masing 2)
    let r_p1 = client
        .get(format!(
            "http://{}/api/admin/audit?user_id={}&page=1&limit=2",
            addr, target_user_a
        ))
        .header(reqwest::header::COOKIE, &admin_cookie)
        .send()
        .await?;
    assert_eq!(r_p1.status(), reqwest::StatusCode::OK);
    let p1_json: serde_json::Value = r_p1.json().await?;
    assert_eq!(p1_json["total"], 4);
    assert_eq!(p1_json["page"], 1);
    assert_eq!(p1_json["limit"], 2);
    assert_eq!(p1_json["chain_status"], "valid");
    let p1_items = p1_json["items"].as_array().unwrap();
    assert_eq!(p1_items.len(), 2);
    assert_eq!(p1_items[0]["id"], created_ids[0]);
    assert_eq!(p1_items[1]["id"], created_ids[1]);

    // Verifikasi format field item: hex lowercase, ip bersih, display_name, chain_valid
    for item in p1_items {
        assert_eq!(item["chain_valid"], true);
        assert_eq!(item["ip"], "192.168.10.25");
        assert_eq!(
            item["display_name"],
            format!("Petugas Audit A {}", uid)
        );
        for hash_field in ["prev_hash", "row_hash"] {
            let h = item[hash_field].as_str().unwrap();
            assert_eq!(h.len(), 64);
            assert!(h.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')));
        }
    }

    let r_p2 = client
        .get(format!(
            "http://{}/api/admin/audit?user_id={}&page=2&limit=2",
            addr, target_user_a
        ))
        .header(reqwest::header::COOKIE, &admin_cookie)
        .send()
        .await?;
    assert_eq!(r_p2.status(), reqwest::StatusCode::OK);
    let p2_json: serde_json::Value = r_p2.json().await?;
    assert_eq!(p2_json["total"], 4);
    assert_eq!(p2_json["page"], 2);
    assert_eq!(p2_json["limit"], 2);
    assert_eq!(p2_json["chain_status"], "valid");
    let p2_items = p2_json["items"].as_array().unwrap();
    assert_eq!(p2_items.len(), 2);
    assert_eq!(p2_items[0]["id"], created_ids[2]);
    assert_eq!(p2_items[1]["id"], created_ids[3]);
    assert!(p2_items[0]["id"].as_i64().unwrap() > p1_items[1]["id"].as_i64().unwrap());

    // 4. Filter action
    let r_act = client
        .get(format!(
            "http://{}/api/admin/audit?action={}",
            addr, act_void
        ))
        .header(reqwest::header::COOKIE, &admin_cookie)
        .send()
        .await?;
    assert_eq!(r_act.status(), reqwest::StatusCode::OK);
    let act_json: serde_json::Value = r_act.json().await?;
    assert_eq!(act_json["total"], 2);
    assert_eq!(act_json["chain_status"], "valid");
    let act_items = act_json["items"].as_array().unwrap();
    assert_eq!(act_items.len(), 2);
    assert_eq!(act_items[0]["id"], created_ids[1]);
    assert_eq!(act_items[1]["id"], created_ids[4]);

    // 5. Filter rentang tanggal from/to dalam WIB (diturunkan dari created_at baris pertama)
    let first_ts = DateTime::parse_from_rfc3339(p1_items[0]["created_at"].as_str().unwrap())?;
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let row_date_wib = first_ts.with_timezone(&wib).date_naive();
    let prev_date_wib = row_date_wib.pred_opt().unwrap();

    let r_date_hit = client
        .get(format!(
            "http://{}/api/admin/audit?user_id={}&from={}&to={}",
            addr,
            target_user_a,
            row_date_wib.format("%Y-%m-%d"),
            row_date_wib.format("%Y-%m-%d"),
        ))
        .header(reqwest::header::COOKIE, &admin_cookie)
        .send()
        .await?;
    assert_eq!(r_date_hit.status(), reqwest::StatusCode::OK);
    let date_hit_json: serde_json::Value = r_date_hit.json().await?;
    assert_eq!(date_hit_json["total"], 4);
    assert_eq!(date_hit_json["items"].as_array().unwrap().len(), 4);

    let r_date_miss = client
        .get(format!(
            "http://{}/api/admin/audit?user_id={}&from={}&to={}",
            addr,
            target_user_a,
            prev_date_wib.format("%Y-%m-%d"),
            prev_date_wib.format("%Y-%m-%d"),
        ))
        .header(reqwest::header::COOKIE, &admin_cookie)
        .send()
        .await?;
    assert_eq!(r_date_miss.status(), reqwest::StatusCode::OK);
    let date_miss_json: serde_json::Value = r_date_miss.json().await?;
    assert_eq!(date_miss_json["total"], 0);
    assert_eq!(date_miss_json["items"].as_array().unwrap().len(), 0);
    assert_eq!(date_miss_json["chain_status"], "valid");

    // 6. Tampering row_hash di DB -> chain_status = "broken" & chain_valid = false
    let mut corrupted_hash = vec![0u8; 32];
    corrupted_hash[..8].copy_from_slice(&uid.to_le_bytes());
    sqlx::query("UPDATE audit_log SET row_hash = $1 WHERE id = $2")
        .bind(corrupted_hash)
        .bind(created_ids[1])
        .execute(&pool)
        .await?;

    let r_broken = client
        .get(format!(
            "http://{}/api/admin/audit?user_id={}&page=1&limit=10",
            addr, target_user_a
        ))
        .header(reqwest::header::COOKIE, &admin_cookie)
        .send()
        .await?;
    assert_eq!(r_broken.status(), reqwest::StatusCode::OK);
    let broken_json: serde_json::Value = r_broken.json().await?;
    assert_eq!(broken_json["chain_status"], "broken");
    let broken_items = broken_json["items"].as_array().unwrap();
    assert_eq!(broken_items.len(), 4);
    assert_eq!(broken_items[0]["chain_valid"], true);
    assert_eq!(broken_items[1]["chain_valid"], false);
    assert_eq!(broken_items[2]["chain_valid"], false);
    assert_eq!(broken_items[3]["chain_valid"], true);

    srv.abort();

    // Cleanup
    let _ = sqlx::query("DELETE FROM audit_log WHERE id = ANY($1)")
        .bind(created_ids.as_slice())
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind([admin_user_id, target_user_a, target_user_b])
        .execute(&pool)
        .await;

    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────
// A2: Admin yang dinonaktifkan langsung ditolak pada request berikutnya.
// ─────────────────────────────────────────────────────────────────────────────
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_admin_deactivated_session_rejected_on_next_request(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::middleware::from_fn_with_state;
    use axum::routing::get;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::{admin, auth};
    use voucher_kantin_backend::AppState;

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    let uid = unique_id();

    let admin_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', $2, true) RETURNING id",
    )
    .bind(format!("adm_deact_{}", uid))
    .bind(format!("Admin Deact {}", uid))
    .fetch_one(&pool)
    .await?;

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(20, 60),
        rate_limiter_short_code: RateLimiter::new(20, 60),
        rate_limiter_pair: RateLimiter::new(20, 60),
        rate_limiter_login: RateLimiter::new(20, 60),
    });

    let app = axum::Router::new()
        .nest(
            "/api/admin",
            axum::Router::new()
                .route("/staff", get(admin::handle_admin_staff_list))
                .route_layer(from_fn_with_state(
                    state.clone(),
                    auth::admin_auth_middleware,
                )),
        )
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = reqwest::Client::new();
    let now_unix = Utc::now().timestamp();
    let cookie = format!(
        "admin_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: admin_user_id,
                display_name: format!("Admin Deact {}", uid),
                role: "admin".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 28_800,
        )
    );

    let first = client
        .get(format!("http://{}/api/admin/staff", addr))
        .header(reqwest::header::COOKIE, &cookie)
        .send()
        .await?;
    assert_eq!(first.status(), reqwest::StatusCode::OK);

    sqlx::query("UPDATE users SET is_active = false WHERE id = $1")
        .bind(admin_user_id)
        .execute(&pool)
        .await?;

    let second = client
        .get(format!("http://{}/api/admin/staff", addr))
        .header(reqwest::header::COOKIE, &cookie)
        .send()
        .await?;
    assert_eq!(
        second.status(),
        reqwest::StatusCode::UNAUTHORIZED,
        "sesi admin yang dinonaktifkan harus langsung ditolak"
    );

    srv.abort();
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(admin_user_id)
        .execute(&pool)
        .await;

    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────
// A4: Pencocokan akun SSO memakai email LENGKAP, bukan prefix sebelum '@'.
// ─────────────────────────────────────────────────────────────────────────────
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_ms_login_matches_full_email_not_prefix() -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let full_email = format!("prefix{}@upitra.ac.id", uid);
    let same_prefix_student = format!("prefix{}@student.upitra.ac.id", uid);

    let admin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', $2, true) RETURNING id",
    )
    .bind(&full_email)
    .bind(format!("Prefix Admin {}", uid))
    .fetch_one(&pool)
    .await?;

    let exact = db::find_portal_user_by_ms(&pool, None, &full_email, "admin").await?;
    let exact = exact.expect("email lengkap yang terdaftar harus cocok");
    assert_eq!(exact.0, admin_id);
    assert_eq!(exact.1, "admin");

    let prefix_only =
        db::find_portal_user_by_ms(&pool, None, &same_prefix_student, "admin").await?;
    assert!(
        prefix_only.is_none(),
        "akun dengan prefix sama namun domain berbeda tidak boleh ikut cocok"
    );

    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(admin_id)
        .execute(&pool)
        .await;

    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────
// A6: Admin hanya melihat status voucher; short_code/qr_payload tidak pernah dikirim.
// ─────────────────────────────────────────────────────────────────────────────
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_admin_cannot_read_voucher_short_code_or_qr_payload(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::middleware::from_fn_with_state;
    use axum::routing::get;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::{admin, auth};
    use voucher_kantin_backend::AppState;

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    let uid = unique_id();

    let admin_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', $2, true) RETURNING id",
    )
    .bind(format!("adm_code_{}", uid))
    .bind(format!("Admin Code {}", uid))
    .fetch_one(&pool)
    .await?;

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (name, email, unit) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(format!("Staf Code {}", uid))
    .bind(format!("staf_code_{}@upitra.ac.id", uid))
    .bind("Unit Keamanan")
    .fetch_one(&pool)
    .await?;

    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = Utc::now().with_timezone(&wib).date_naive();

    let mut token_hash = vec![0u8; 32];
    token_hash[..8].copy_from_slice(&uid.to_le_bytes());
    let mut code_hash = vec![9u8; 32];
    code_hash[..8].copy_from_slice(&uid.to_le_bytes());
    code_hash[8] = 7;

    let valid_from = Utc::now() - chrono::Duration::hours(1);
    let valid_until = Utc::now() + chrono::Duration::hours(6);

    let voucher_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO vouchers
            (staff_id, voucher_date, amount, token_hash, short_code_hash,
             short_code, qr_payload, valid_from, valid_until, status)
        VALUES ($1, $2, 5000, $3, $4, $5, $6, $7, $8, 'issued')
        RETURNING id
        "#,
    )
    .bind(staff_id)
    .bind(today)
    .bind(&token_hash)
    .bind(&code_hash)
    .bind("RAHASIA-CODE")
    .bind("UPITRA:SECRET:PAYLOAD")
    .bind(valid_from)
    .bind(valid_until)
    .fetch_one(&pool)
    .await?;

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(20, 60),
        rate_limiter_short_code: RateLimiter::new(20, 60),
        rate_limiter_pair: RateLimiter::new(20, 60),
        rate_limiter_login: RateLimiter::new(20, 60),
    });

    let app = axum::Router::new()
        .nest(
            "/api/admin",
            axum::Router::new()
                .route(
                    "/staff/:id/voucher",
                    get(admin::handle_admin_staff_get_voucher),
                )
                .route_layer(from_fn_with_state(
                    state.clone(),
                    auth::admin_auth_middleware,
                )),
        )
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = reqwest::Client::new();
    let now_unix = Utc::now().timestamp();
    let cookie = format!(
        "admin_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: admin_user_id,
                display_name: format!("Admin Code {}", uid),
                role: "admin".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 28_800,
        )
    );

    let res = client
        .get(format!("http://{}/api/admin/staff/{}/voucher", addr, staff_id))
        .header(reqwest::header::COOKIE, &cookie)
        .send()
        .await?;
    assert_eq!(res.status(), reqwest::StatusCode::OK);

    let raw = res.text().await?;
    assert!(
        !raw.contains("RAHASIA-CODE") && !raw.contains("UPITRA:SECRET:PAYLOAD"),
        "respons admin tidak boleh memuat kode pairing/QR asli: {}",
        raw
    );
    let body: serde_json::Value = serde_json::from_str(&raw)?;
    assert_eq!(body["code_hidden"], true);
    assert_eq!(body["voucher_id"], voucher_id);
    assert!(body.get("short_code").is_none());
    assert!(body.get("qr_payload").is_none());
    assert!(body.get("qr_png_base64").is_none());

    srv.abort();
    let _ = sqlx::query("DELETE FROM vouchers WHERE id = $1")
        .bind(voucher_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(admin_user_id)
        .execute(&pool)
        .await;

    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────
// Integrasi SIMPEG: preview tidak menulis DB, run_issue_vouchers memfilter
// staff berdasarkan HashSet NIK eligible, memakai email/nominal SIMPEG,
// serta menghormati simpeg_fail_open=true vs false.
// ─────────────────────────────────────────────────────────────────────────────
#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_simpeg_issuance_filtering_preview_and_fail_modes(
) -> Result<(), Box<dyn std::error::Error>> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let _guard = OUTBOX_TEST_LOCK.lock().await;
    let (pool, base_cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id() % 1_000_000_000_000;

    // Bersihkan sisa baris uji SIMPEG jika test sebelumnya gagal di tengah jalan
    let _ = sqlx::query(
        "DELETE FROM staff WHERE (nip LIKE 'SIMPEG-OK-%' OR nip LIKE 'SOK-%' OR nip LIKE 'SLAT-%' OR nip LIKE 'SABS-%') AND name IN ('Dosen Tepat SIMPEG', 'Tendik Telat SIMPEG', 'Staf Tanpa Presensi')",
    )
    .execute(&pool)
    .await;

    let nip_ok = format!("SOK-{}", uid);
    let nip_late = format!("SLAT-{}", uid);
    let nip_absent = format!("SABS-{}", uid);
    let email_override = format!("simpeg.override.{}@upitra.ac.id", uid);

    let staff_ok: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active, auto_issue) VALUES ($1, 'Dosen Tepat SIMPEG', $2, 'FTI', true, true) RETURNING id",
    )
    .bind(&nip_ok)
    .bind(format!("lokal.ok.{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let staff_late: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active, auto_issue) VALUES ($1, 'Tendik Telat SIMPEG', $2, 'BAAK', true, true) RETURNING id",
    )
    .bind(&nip_late)
    .bind(format!("lokal.late.{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let staff_absent: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active, auto_issue) VALUES ($1, 'Staf Tanpa Presensi', $2, 'Umum', true, true) RETURNING id",
    )
    .bind(&nip_absent)
    .bind(format!("lokal.absent.{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    // Senin 2024-01-15 agar dijamin hari kerja dan terpisah dari tanggal tes lain
    let test_date = NaiveDate::from_ymd_opt(2024, 1, 15).unwrap();
    let test_date_fallback = NaiveDate::from_ymd_opt(2024, 1, 16).unwrap();
    let _ = sqlx::query("DELETE FROM vouchers WHERE staff_id = ANY($1)")
        .bind([staff_ok, staff_late, staff_absent])
        .execute(&pool)
        .await;

    // Server mock SIMPEG lokal untuk menangani 2 request:
    // 1) preview (/api/integration/canteen/voucher-harian)
    // 2) issue (?only_eligible=true)
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let payload_body = serde_json::json!({
        "success": true,
        "data": {
            "config": {
                "aktif": true,
                "nominal_per_hari": 5000,
                "jam_batas_masuk": "08:00:00"
            },
            "summary": {
                "total_pegawai": 3,
                "eligible_voucher": 1,
                "terlambat": 1,
                "belum_hadir_atau_izin": 1
            },
            "items": [
                {
                    "karyawan_id": 1,
                    "nama_lengkap": "Dosen Tepat SIMPEG",
                    "email": email_override,
                    "nik": nip_ok,
                    "dapat_voucher": true,
                    "nominal_voucher": 7500,
                    "status_presensi": "HADIR",
                    "alasan": "Hadir tepat waktu"
                },
                {
                    "karyawan_id": 2,
                    "nama_lengkap": "Tendik Telat SIMPEG",
                    "email": format!("lokal.late.{}@upitra.ac.id", uid),
                    "nik": nip_late,
                    "dapat_voucher": false,
                    "nominal_voucher": 0,
                    "status_presensi": "TERLAMBAT",
                    "alasan": "Terlambat (+25 menit lewat 08:00 WIB)"
                }
            ]
        }
    })
    .to_string();

    let body_clone = payload_body.clone();
    let mock_srv = tokio::spawn(async move {
        for expected_idx in 0..2 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let n = sock.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            assert!(
                req.to_ascii_lowercase()
                    .contains("x-api-key: simpeg-canteen-upitra-2026"),
                "Header X-API-Key wajib dikirim"
            );
            if expected_idx == 0 {
                assert!(req.starts_with("GET /api/integration/canteen/voucher-harian "));
            } else {
                assert!(req.starts_with("GET /api/integration/canteen/voucher-harian?only_eligible=true "));
            }
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body_clone.len(),
                body_clone
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        }
    });

    let mut cfg = base_cfg.clone();
    cfg.simpeg_enabled = true;
    cfg.simpeg_base_url = format!("http://{}", addr);
    cfg.simpeg_api_key = "simpeg-canteen-upitra-2026".to_string();
    cfg.simpeg_fail_open = false;
    cfg.simpeg_retry_count = 0;

    // 1. Preview tidak menulis voucher sama sekali & menampilkan status skip
    let preview = run_simpeg_preview(&pool, &cfg, Some(test_date), false).await?;
    assert!(preview.message.contains("PREVIEW"));
    assert!(preview.details.iter().any(|d| d.contains(&nip_ok) && d.contains("7.500")));
    assert!(preview.details.iter().any(|d| d.contains(&nip_late) && d.contains("Terlambat")));
    assert!(preview.details.iter().any(|d| d.contains(&nip_absent)));

    let preview_db_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM vouchers WHERE staff_id = ANY($1) AND voucher_date = $2",
    )
    .bind([staff_ok, staff_late, staff_absent])
    .bind(test_date)
    .fetch_one(&pool)
    .await?;
    assert_eq!(preview_db_count, 0, "Preview tidak boleh menulis voucher ke DB");

    // 2. Terbit dengan SIMPEG aktif: hanya staff_ok terbit, pakai email & nominal SIMPEG
    let issued_summary = run_issue_vouchers(&pool, &cfg, Some(test_date), true, false).await?;
    assert!(issued_summary.issued_count >= 1);

    let ok_voucher: (i32, String) = sqlx::query_as(
        r#"
        SELECT v.amount, eo.to_email
        FROM vouchers v
        JOIN email_outbox eo ON eo.voucher_id = v.id
        WHERE v.staff_id = $1 AND v.voucher_date = $2
        ORDER BY eo.id DESC LIMIT 1
        "#,
    )
    .bind(staff_ok)
    .bind(test_date)
    .fetch_one(&pool)
    .await?;
    assert_eq!(ok_voucher.0, 7500);
    assert_eq!(ok_voucher.1, email_override);

    let skipped_vouchers: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM vouchers WHERE staff_id = ANY($1) AND voucher_date = $2",
    )
    .bind([staff_late, staff_absent])
    .bind(test_date)
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        skipped_vouchers, 0,
        "Staf terlambat/absen tidak boleh diterbitkan voucher saat SIMPEG sukses"
    );

    mock_srv.await?;

    // 3. Jika SIMPEG unreachable dan fail_open=false -> gagal keras & 0 voucher terbit
    cfg.simpeg_base_url = "http://127.0.0.1:1".to_string();
    cfg.simpeg_fail_open = false;
    assert!(
        run_issue_vouchers(&pool, &cfg, Some(test_date_fallback), true, false)
            .await
            .is_err()
    );

    // 4. Jika fail_open=true -> log warning dan fallback ke staf aktif lokal
    cfg.simpeg_fail_open = true;
    let fallback_summary =
        run_issue_vouchers(&pool, &cfg, Some(test_date_fallback), true, false).await?;
    assert!(
        fallback_summary.message.contains("Fallback fail-open"),
        "Ringkasan fallback harus transparan: {}",
        fallback_summary.message
    );
    let fallback_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM vouchers WHERE staff_id = ANY($1) AND voucher_date = $2",
    )
    .bind([staff_ok, staff_late, staff_absent])
    .bind(test_date_fallback)
    .fetch_one(&pool)
    .await?;
    assert_eq!(fallback_count, 3);

    // Cleanup
    let _ = sqlx::query("DELETE FROM vouchers WHERE staff_id = ANY($1)")
        .bind([staff_ok, staff_late, staff_absent])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = ANY($1)")
        .bind([staff_ok, staff_late, staff_absent])
        .execute(&pool)
        .await;

    Ok(())
}

// ---------------------------------------------------------------------------
// Void voucher oleh Admin IT
// ---------------------------------------------------------------------------

async fn setup_void_fixture(
    pool: &PgPool,
    uid: i64,
) -> Result<(i64, i64, i64, i64, i64), sqlx::Error> {
    let admin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', 'Admin Void', true) RETURNING id",
    )
    .bind(format!("admin_void_{}", uid))
    .fetch_one(pool)
    .await?;
    let finance_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', 'Finance Void', true) RETURNING id",
    )
    .bind(format!("finance_void_{}", uid))
    .fetch_one(pool)
    .await?;
    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'V1', 'Owner Void', 'BCA', '555', true) RETURNING id",
    )
    .bind(format!("Stan Void {}", uid))
    .fetch_one(pool)
    .await?;
    let cashier_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, tenant_id, username, password_hash, display_name, is_active) VALUES ('tenant'::user_role, $1, $2, 'x', 'Kasir Void', true) RETURNING id",
    )
    .bind(tenant_id)
    .bind(format!("kasir_void_{}", uid))
    .fetch_one(pool)
    .await?;
    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'Staff Void', $2, 'IT', true) RETURNING id",
    )
    .bind(format!("VOID-{}", uid))
    .bind(format!("void_{}@upitra.ac.id", uid))
    .fetch_one(pool)
    .await?;
    Ok((admin_id, finance_id, staff_id, tenant_id, cashier_id))
}

async fn cleanup_void_fixture(
    pool: &PgPool,
    admin_id: i64,
    finance_id: i64,
    staff_id: i64,
    tenant_id: i64,
    cashier_id: i64,
) {
    let _ = sqlx::query("DELETE FROM audit_log WHERE user_id = ANY($1)")
        .bind(&[admin_id, finance_id])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM vouchers WHERE staff_id = $1")
        .bind(staff_id)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind(&[admin_id, finance_id, cashier_id])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff_id)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(pool)
        .await;
}

fn wib_at(date: NaiveDate, hour: u32, minute: u32) -> DateTime<FixedOffset> {
    use chrono::TimeZone;
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    wib.from_local_datetime(&date.and_hms_opt(hour, minute, 0).unwrap())
        .unwrap()
}

fn today_wib_date() -> NaiveDate {
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    Utc::now().with_timezone(&wib).date_naive()
}

async fn insert_used_voucher(
    pool: &PgPool,
    staff_id: i64,
    tenant_id: i64,
    cashier_id: i64,
    voucher_date: NaiveDate,
    tag: String,
    amount: i32,
) -> Result<(i64, Vec<u8>), sqlx::Error> {
    let token_hash = crypto::hash_token(&format!("{}_token", tag));
    let short_hash = crypto::hash_token(&format!("{}_short", tag));
    let id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status, used_by_tenant_id, scanned_by_user_id, used_at)
        VALUES ($1, $2, $3, $4, $5, now() - interval '2 days', now() + interval '1 day', 'used', $6, $7, now())
        RETURNING id
        "#,
    )
    .bind(staff_id)
    .bind(voucher_date)
    .bind(amount)
    .bind(&token_hash)
    .bind(&short_hash)
    .bind(tenant_id)
    .bind(cashier_id)
    .fetch_one(pool)
    .await?;
    Ok((id, token_hash))
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_voucher_void_success_writes_audit_before_cutoff(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let (admin_id, finance_id, staff_id, tenant_id, cashier_id) =
        setup_void_fixture(&pool, uid).await?;
    let date = today_wib_date();
    let (voucher_id, _) = insert_used_voucher(
        &pool,
        staff_id,
        tenant_id,
        cashier_id,
        date,
        format!("void_ok_{}", uid),
        5000,
    )
    .await?;

    let res = voucher_kantin_backend::routes::admin::void_voucher_at(
        &pool,
        voucher_id,
        admin_id,
        Some("127.0.0.1"),
        "Salah input transaksi kasir",
        wib_at(date, 10, 0),
    )
    .await
    .expect("void sebelum 16:05 WIB dengan alasan valid harus berhasil");
    assert_eq!(res["ok"], true);

    let (status, reason): (String, Option<String>) = sqlx::query_as(
        "SELECT status::text, void_reason FROM vouchers WHERE id = $1",
    )
    .bind(voucher_id)
    .fetch_one(&pool)
    .await?;
    assert_eq!(status, "void");
    assert_eq!(reason.as_deref(), Some("Salah input transaksi kasir"));

    let audit: Option<(String, Option<i64>, Option<String>, Option<String>, Option<String>)> =
        sqlx::query_as(
            "SELECT action, voucher_id, reason, user_id::text, host(ip) FROM audit_log WHERE voucher_id = $1 AND action = 'VOUCHER_VOID' ORDER BY id DESC LIMIT 1",
        )
        .bind(voucher_id)
        .fetch_optional(&pool)
        .await?;
    let audit = audit.expect("audit_log VOUCHER_VOID wajib ada");
    assert_eq!(audit.0, "VOUCHER_VOID");
    assert_eq!(audit.1, Some(voucher_id));
    assert_eq!(audit.2.as_deref(), Some("Salah input transaksi kasir"));
    assert_eq!(audit.3.as_deref(), Some(admin_id.to_string().as_str()));
    assert_eq!(audit.4.as_deref(), Some("127.0.0.1"));

    cleanup_void_fixture(&pool, admin_id, finance_id, staff_id, tenant_id, cashier_id).await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_voucher_void_rejected_after_cutoff() -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let (admin_id, finance_id, staff_id, tenant_id, cashier_id) =
        setup_void_fixture(&pool, uid).await?;
    let date = today_wib_date();
    let (voucher_id, _) = insert_used_voucher(
        &pool,
        staff_id,
        tenant_id,
        cashier_id,
        date,
        format!("void_late_{}", uid),
        5000,
    )
    .await?;

    let err = voucher_kantin_backend::routes::admin::void_voucher_at(
        &pool,
        voucher_id,
        admin_id,
        Some("127.0.0.1"),
        "Salah input transaksi kasir",
        wib_at(date, 16, 6),
    )
    .await
    .expect_err("void sesudah 16:05 WIB harus ditolak");
    assert_eq!(err.0, axum::http::StatusCode::CONFLICT);
    assert!(err.1 .0["error"]
        .as_str()
        .unwrap_or("")
        .to_lowercase()
        .contains("16:05"));

    let status: String = sqlx::query_scalar("SELECT status::text FROM vouchers WHERE id = $1")
        .bind(voucher_id)
        .fetch_one(&pool)
        .await?;
    assert_eq!(status, "used");

    cleanup_void_fixture(&pool, admin_id, finance_id, staff_id, tenant_id, cashier_id).await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_voucher_void_rejects_missing_or_short_reason(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let (admin_id, finance_id, staff_id, tenant_id, cashier_id) =
        setup_void_fixture(&pool, uid).await?;
    let date = today_wib_date();
    let (voucher_id, _) = insert_used_voucher(
        &pool,
        staff_id,
        tenant_id,
        cashier_id,
        date,
        format!("void_reason_{}", uid),
        5000,
    )
    .await?;

    for bad_reason in ["", "   ", "abcd", "  abc  "] {
        let err = voucher_kantin_backend::routes::admin::void_voucher_at(
            &pool,
            voucher_id,
            admin_id,
            Some("127.0.0.1"),
            bad_reason,
            wib_at(date, 10, 0),
        )
        .await
        .expect_err("alasan kosong/terlalu pendek harus ditolak");
        assert_eq!(err.0, axum::http::StatusCode::BAD_REQUEST);
    }

    let status: String = sqlx::query_scalar("SELECT status::text FROM vouchers WHERE id = $1")
        .bind(voucher_id)
        .fetch_one(&pool)
        .await?;
    assert_eq!(status, "used");

    cleanup_void_fixture(&pool, admin_id, finance_id, staff_id, tenant_id, cashier_id).await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_voucher_void_http_rejects_finance_and_anonymous(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::middleware::from_fn_with_state;
    use axum::routing::post;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::{admin, auth};
    use voucher_kantin_backend::AppState;

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    let uid = unique_id();
    let (admin_id, finance_id, staff_id, tenant_id, cashier_id) =
        setup_void_fixture(&pool, uid).await?;
    let date = today_wib_date();
    let (voucher_id, _) = insert_used_voucher(
        &pool,
        staff_id,
        tenant_id,
        cashier_id,
        date,
        format!("void_http_{}", uid),
        5000,
    )
    .await?;

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(30, 60),
        rate_limiter_short_code: RateLimiter::new(30, 60),
        rate_limiter_pair: RateLimiter::new(30, 60),
        rate_limiter_login: RateLimiter::new(30, 60),
    });
    let routes = axum::Router::new()
        .route("/vouchers/:id/void", post(admin::handle_admin_voucher_void))
        .route_layer(from_fn_with_state(state.clone(), auth::admin_auth_middleware));
    let app = axum::Router::new()
        .nest("/api/admin", routes)
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let now_unix = Utc::now().timestamp();
    let finance_cookie = format!(
        "finance_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: finance_id,
                display_name: "Finance Void".to_string(),
                role: "finance".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 3600,
        )
    );
    let client = reqwest::Client::new();
    let body = serde_json::json!({ "reason": "Alasan void valid" });

    let anon = client
        .post(format!("http://{}/api/admin/vouchers/{}/void", addr, voucher_id))
        .json(&body)
        .send()
        .await?;
    assert_eq!(anon.status(), reqwest::StatusCode::UNAUTHORIZED);

    let finance = client
        .post(format!("http://{}/api/admin/vouchers/{}/void", addr, voucher_id))
        .header(reqwest::header::COOKIE, &finance_cookie)
        .json(&body)
        .send()
        .await?;
    assert_eq!(finance.status(), reqwest::StatusCode::UNAUTHORIZED);

    srv.abort();

    let status: String = sqlx::query_scalar("SELECT status::text FROM vouchers WHERE id = $1")
        .bind(voucher_id)
        .fetch_one(&pool)
        .await?;
    assert_eq!(status, "used");

    cleanup_void_fixture(&pool, admin_id, finance_id, staff_id, tenant_id, cashier_id).await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_voucher_void_rejected_when_settlement_has_payout(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let (admin_id, finance_id, staff_id, tenant_id, cashier_id) =
        setup_void_fixture(&pool, uid).await?;
    let date = today_wib_date();
    let (voucher_id, _) = insert_used_voucher(
        &pool,
        staff_id,
        tenant_id,
        cashier_id,
        date,
        format!("void_payout_{}", uid),
        5000,
    )
    .await?;

    let payout_id: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, created_at) VALUES (NULL, $1, 5000, 'pending'::payout_status, $2, now()) RETURNING id",
    )
    .bind(tenant_id)
    .bind(finance_id)
    .fetch_one(&pool)
    .await?;
    let settlement_id: i64 = sqlx::query_scalar(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id) VALUES ($1, $2, 1, 5000, 'ready'::settlement_status, $3) RETURNING id",
    )
    .bind(tenant_id)
    .bind(date)
    .bind(payout_id)
    .fetch_one(&pool)
    .await?;
    sqlx::query("UPDATE vouchers SET settlement_id = $1 WHERE id = $2")
        .bind(settlement_id)
        .bind(voucher_id)
        .execute(&pool)
        .await?;

    let err = voucher_kantin_backend::routes::admin::void_voucher_at(
        &pool,
        voucher_id,
        admin_id,
        Some("127.0.0.1"),
        "Salah input transaksi kasir",
        wib_at(date, 10, 0),
    )
    .await
    .expect_err("voucher yang sudah punya payout tidak boleh di-void");
    assert_eq!(err.0, axum::http::StatusCode::CONFLICT);
    assert!(err.1 .0["error"]
        .as_str()
        .unwrap_or("")
        .to_lowercase()
        .contains("payout"));

    let status: String = sqlx::query_scalar("SELECT status::text FROM vouchers WHERE id = $1")
        .bind(voucher_id)
        .fetch_one(&pool)
        .await?;
    assert_eq!(status, "used");

    cleanup_void_fixture(&pool, admin_id, finance_id, staff_id, tenant_id, cashier_id).await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_voucher_void_rescan_result_void_and_excluded_from_today_total(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let (admin_id, finance_id, staff_id, tenant_id, cashier_id) =
        setup_void_fixture(&pool, uid).await?;
    let date = today_wib_date();
    let staff_id_2: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, 'Staff Void 2', $2, 'IT', true) RETURNING id",
    )
    .bind(format!("VOID2-{}", uid))
    .bind(format!("void2_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;
    let (voucher_used_id, _) = insert_used_voucher(
        &pool,
        staff_id,
        tenant_id,
        cashier_id,
        date,
        format!("void_today_ok_{}", uid),
        5000,
    )
    .await?;
    let (voucher_void_id, token_hash_void) = insert_used_voucher(
        &pool,
        staff_id_2,
        tenant_id,
        cashier_id,
        date,
        format!("void_today_void_{}", uid),
        7500,
    )
    .await?;

    voucher_kantin_backend::routes::admin::void_voucher_at(
        &pool,
        voucher_void_id,
        admin_id,
        Some("127.0.0.1"),
        "Salah input transaksi kasir",
        wib_at(date, 10, 0),
    )
    .await
    .expect("void harus berhasil sebelum cutoff");

    let rescan = scan_by_token_hash(&pool, &token_hash_void, tenant_id, cashier_id, None).await?;
    assert_eq!(rescan.result, "void");
    assert!(!rescan.success);

    let stats = db::get_tenant_today_stats(&pool, tenant_id).await?;
    assert_eq!(stats.count, 1, "hitung hanya voucher used, bukan void");
    assert_eq!(stats.total, 5000, "total uang tidak boleh menghitung voucher void");
    assert_eq!(stats.recent.len(), 2);
    let void_row = stats
        .recent
        .iter()
        .find(|r| r.amount == 7500)
        .expect("baris void harus tampil di riwayat hari ini");
    assert!(void_row.voided, "baris void harus ditandai voided");
    let used_row = stats
        .recent
        .iter()
        .find(|r| r.amount == 7500 && !r.voided);
    assert!(used_row.is_none());
    assert!(stats.recent.iter().any(|r| r.amount == 5000 && !r.voided));

    let _ = voucher_used_id;
    let _ = sqlx::query("DELETE FROM vouchers WHERE staff_id = $1")
        .bind(staff_id_2)
        .execute(&pool)
        .await;
    cleanup_void_fixture(&pool, admin_id, finance_id, staff_id, tenant_id, cashier_id).await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff_id_2)
        .execute(&pool)
        .await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_voucher_void_and_claim_payout_race_window(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let date = today_wib_date();

    for minute in 1..=4 {
        let uid = unique_id();
        let (admin_id, finance_id, staff_id, tenant_id, cashier_id) =
            setup_void_fixture(&pool, uid).await?;
        let (voucher_id, _) = insert_used_voucher(
            &pool,
            staff_id,
            tenant_id,
            cashier_id,
            date,
            format!("void_race_{}_{}", uid, minute),
            5000,
        )
        .await?;

        let now = wib_at(date, 16, minute);
        let (void_res, claim_res) = tokio::join!(
            voucher_kantin_backend::routes::admin::void_voucher_at(
                &pool,
                voucher_id,
                admin_id,
                Some("127.0.0.1"),
                "Salah input transaksi kasir",
                now,
            ),
            claim_payout(&pool, tenant_id, date, finance_id, now),
        );

        let exactly_one_ok = void_res.is_ok() ^ claim_res.is_ok();
        assert!(
            exactly_one_ok,
            "Pada {} WIB harus tepat satu operasi menang. void={:?}, claim={:?}",
            now.time(),
            void_res,
            claim_res
        );

        let (voucher_status, voucher_settlement_id): (String, Option<i64>) = sqlx::query_as(
            "SELECT status::text, settlement_id FROM vouchers WHERE id = $1",
        )
        .bind(voucher_id)
        .fetch_one(&pool)
        .await?;

        let settlements: Vec<(i64, i32, i32, Option<i64>)> = sqlx::query_as(
            "SELECT id, voucher_count, total_amount, payout_id FROM settlements WHERE tenant_id = $1 AND business_date = $2",
        )
        .bind(tenant_id)
        .bind(date)
        .fetch_all(&pool)
        .await?;
        let payouts: Vec<(i64, i32)> =
            sqlx::query_as("SELECT id, amount FROM payouts WHERE tenant_id = $1")
                .bind(tenant_id)
                .fetch_all(&pool)
                .await?;

        for (settlement_id, voucher_count, total_amount, payout_id) in &settlements {
            let (used_count, used_sum): (i64, i64) = sqlx::query_as(
                "SELECT count(*), COALESCE(sum(amount), 0) FROM vouchers WHERE settlement_id = $1 AND status = 'used'",
            )
            .bind(settlement_id)
            .fetch_one(&pool)
            .await?;
            assert_eq!(
                used_count, *voucher_count as i64,
                "voucher_count settlement harus sama dengan jumlah voucher used yang masuk settlement"
            );
            assert_eq!(
                used_sum, *total_amount as i64,
                "total_amount settlement harus sama dengan jumlah nominal voucher used"
            );
            assert!(
                payout_id.is_some(),
                "settlement yang tersimpan harus tertaut ke payout"
            );
        }

        for (payout_id, payout_amount) in &payouts {
            let (linked_count, linked_sum): (i64, i64) = sqlx::query_as(
                "SELECT count(*), COALESCE(sum(total_amount), 0) FROM settlements WHERE payout_id = $1",
            )
            .bind(payout_id)
            .fetch_one(&pool)
            .await?;
            assert_eq!(linked_count, 1);
            assert_eq!(linked_sum, *payout_amount as i64);
        }
        assert_eq!(
            payouts.len(),
            settlements.iter().filter(|s| s.3.is_some()).count(),
            "jumlah payout harus sama dengan jumlah settlement yang memiliki payout"
        );

        if void_res.is_ok() {
            assert_eq!(voucher_status, "void");
            assert!(voucher_settlement_id.is_none());
            assert!(payouts.is_empty());
            assert!(settlements.is_empty());
        } else {
            let claim = claim_res.expect("klaim harus menang saat void gagal");
            assert_eq!(voucher_status, "used");
            assert_eq!(voucher_settlement_id, Some(claim.settlement_id));
            assert_eq!(payouts, vec![(claim.payout_id, 5000)]);
            assert_eq!(settlements.len(), 1);
            assert_eq!(settlements[0], (claim.settlement_id, 1, 5000, Some(claim.payout_id)));
        }

        cleanup_void_fixture(&pool, admin_id, finance_id, staff_id, tenant_id, cashier_id).await;
    }

    Ok(())
}

// ── Multi-day payout tests ───────────────────────────────────────────

static MD_SEQ: AtomicUsize = AtomicUsize::new(0);

async fn md_seed_actor(
    pool: &PgPool,
    tag: &str,
) -> Result<(i64, i64, i64, i64), Box<dyn std::error::Error>> {
    let uid = unique_id() + MD_SEQ.fetch_add(1, Ordering::SeqCst) as i64;
    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, $2, 'Owner MD', 'BCA', '123', true) RETURNING id",
    )
    .bind(format!("Kantin MD {} {}", tag, uid))
    .bind(format!("MD-{}", tag))
    .fetch_one(pool)
    .await?;

    let finance_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', 'Finance MD', true) RETURNING id",
    )
    .bind(format!("fin_md_{}_{}", tag, uid))
    .fetch_one(pool)
    .await?;

    let cashier_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, tenant_id, username, password_hash, display_name, is_active) VALUES ('tenant'::user_role, $1, $2, '!', 'Kasir MD', true) RETURNING id",
    )
    .bind(tenant_id)
    .bind(format!("kasir_md_{}_{}", tag, uid))
    .fetch_one(pool)
    .await?;

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, $2, $3, 'MD', true) RETURNING id",
    )
    .bind(format!("MD-{}-{}", tag, uid))
    .bind(format!("Staf MD {} {}", tag, uid))
    .bind(format!("md_{}_{}@upitra.ac.id", tag, uid))
    .fetch_one(pool)
    .await?;

    Ok((tenant_id, cashier_id, finance_user_id, staff_id))
}

async fn md_insert_used_voucher(
    pool: &PgPool,
    staff_id: i64,
    tenant_id: i64,
    cashier_id: i64,
    date: NaiveDate,
    amount: i32,
    tag: &str,
) -> Result<i64, Box<dyn std::error::Error>> {
    let uid = unique_id() + MD_SEQ.fetch_add(1, Ordering::SeqCst) as i64;
    let token_hash = crypto::hash_token(&format!("md_tok_{}_{}_{}", tag, date, uid));
    let short_hash = crypto::hash_token(&format!("md_short_{}_{}_{}", tag, date, uid));
    let id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status, used_by_tenant_id, scanned_by_user_id, used_at)
        VALUES ($1, $2, $3, $4, $5, now() - interval '2 days', now() - interval '1 day', 'used', $6, $7, now() - interval '1 day')
        RETURNING id
        "#,
    )
    .bind(staff_id)
    .bind(date)
    .bind(amount)
    .bind(&token_hash)
    .bind(&short_hash)
    .bind(tenant_id)
    .bind(cashier_id)
    .fetch_one(pool)
    .await?;
    Ok(id)
}

async fn md_recent_open_weekdays(
    pool: &PgPool,
    before: NaiveDate,
    count: usize,
) -> Result<Vec<NaiveDate>, Box<dyn std::error::Error>> {
    let mut out = Vec::new();
    let mut cursor = before - chrono::Duration::days(1);
    while out.len() < count {
        let weekday = chrono::Datelike::weekday(&cursor);
        if !matches!(weekday, chrono::Weekday::Sat | chrono::Weekday::Sun) {
            let is_holiday: bool =
                sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM holidays WHERE date = $1)")
                    .bind(cursor)
                    .fetch_one(pool)
                    .await?;
            if !is_holiday {
                out.push(cursor);
            }
        }
        cursor -= chrono::Duration::days(1);
    }
    Ok(out)
}

async fn md_cleanup(
    pool: &PgPool,
    tenant_id: i64,
    staff_id: i64,
    user_ids: &[i64],
) {
    let _ = sqlx::query("DELETE FROM vouchers WHERE used_by_tenant_id = $1 OR staff_id = $2")
        .bind(tenant_id)
        .bind(staff_id)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind(user_ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff_id)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(pool)
        .await;
}

async fn md_claim_audit_detail(
    pool: &PgPool,
    action: &str,
    payout_id: i64,
) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let detail: serde_json::Value = sqlx::query_scalar(
        r#"
        SELECT detail
        FROM audit_log
        WHERE action = $1
          AND (
              detail->>'payout_id' = $2
              OR EXISTS (
                  SELECT 1
                  FROM jsonb_array_elements(COALESCE(detail->'payouts', '[]'::jsonb)) AS p
                  WHERE p->>'payout_id' = $2
              )
          )
        ORDER BY id DESC
        LIMIT 1
        "#,
    )
    .bind(action)
    .bind(payout_id.to_string())
    .fetch_one(pool)
    .await?;
    Ok(detail)
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_multiday_a_arrears_list_and_total_with_arrears(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::routing::get;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::finance;

    let (pool, cfg) = get_test_pool_and_cfg().await;
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = Utc::now().with_timezone(&wib).date_naive();
    let dates = md_recent_open_weekdays(&pool, today, 4).await?;
    let view_date = dates[0];
    let d_arrears_1 = dates[1];
    let d_arrears_2 = dates[2];
    let d_paid = dates[3];

    let (tenant_id, cashier_id, finance_user_id, staff_id) =
        md_seed_actor(&pool, "A").await?;

    let _v_view =
        md_insert_used_voucher(&pool, staff_id, tenant_id, cashier_id, view_date, 5000, "A").await?;
    let _v_ar1 = md_insert_used_voucher(
        &pool,
        staff_id,
        tenant_id,
        cashier_id,
        d_arrears_1,
        7000,
        "A",
    )
    .await?;
    let _v_ar2 = md_insert_used_voucher(
        &pool,
        staff_id,
        tenant_id,
        cashier_id,
        d_arrears_2,
        3000,
        "A",
    )
    .await?;
    let _v_paid = md_insert_used_voucher(
        &pool,
        staff_id,
        tenant_id,
        cashier_id,
        d_paid,
        9000,
        "A",
    )
    .await?;

    let paid_claim = claim_payout(
        &pool,
        tenant_id,
        d_paid,
        finance_user_id,
        today.and_hms_opt(10, 0, 0).unwrap().and_local_timezone(wib).unwrap(),
    )
    .await?;
    sqlx::query("UPDATE payouts SET status = 'transferred'::payout_status, confirmed_at = now(), receipt_no = 'KW-TEST-A' WHERE id = $1")
        .bind(paid_claim.payout_id)
        .execute(&pool)
        .await?;
    sqlx::query("UPDATE settlements SET status = 'paid'::settlement_status WHERE payout_id = $1")
        .bind(paid_claim.payout_id)
        .execute(&pool)
        .await?;

    let now_unix = Utc::now().timestamp();
    let fin_cookie = format!(
        "finance_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: finance_user_id,
                display_name: "Finance MD".to_string(),
                role: "finance".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 28_800,
        )
    );

    let state = Arc::new(voucher_kantin_backend::AppState {
        pool: pool.clone(),
        config: cfg,
        rate_limiter_code: RateLimiter::new(20, 60),
        rate_limiter_short_code: RateLimiter::new(20, 60),
        rate_limiter_pair: RateLimiter::new(20, 60),
        rate_limiter_login: RateLimiter::new(20, 60),
    });
    let app = axum::Router::new()
        .route("/api/finance/payouts", get(finance::handle_finance_payouts))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let body: serde_json::Value = reqwest::Client::new()
        .get(format!(
            "http://{}/api/finance/payouts?tanggal={}",
            addr,
            view_date.format("%Y-%m-%d")
        ))
        .header(reqwest::header::COOKIE, &fin_cookie)
        .send()
        .await?
        .json()
        .await?;
    srv.abort();

    let row = body["payouts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"].as_i64() == Some(tenant_id))
        .expect("row tenant harus ada");
    assert_eq!(row["count"].as_i64(), Some(1));
    assert_eq!(row["amount"].as_i64(), Some(5000));
    assert_eq!(row["totalWithArrears"].as_i64(), Some(5000 + 7000 + 3000));
    let arrears = row["arrears"].as_array().expect("arrears harus array");
    assert_eq!(arrears.len(), 2, "hanya tunggakan belum dibayar yang masuk");
    assert_eq!(arrears[0]["date"], d_arrears_2.format("%Y-%m-%d").to_string());
    assert_eq!(arrears[0]["amount"].as_i64(), Some(3000));
    assert_eq!(arrears[1]["date"], d_arrears_1.format("%Y-%m-%d").to_string());
    assert_eq!(arrears[1]["amount"].as_i64(), Some(7000));
    assert_eq!(
        body["totalWithArrears"].as_i64(),
        Some(5000 + 7000 + 3000),
        "totalWithArrears top-level menjumlahkan seluruh tenant (tenant lain 0 pada tanggal uji)"
    );

    md_cleanup(&pool, tenant_id, staff_id, &[cashier_id, finance_user_id]).await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_multiday_b_claim_single_payout_many_settlements(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = Utc::now().with_timezone(&wib).date_naive();
    let mut dates = md_recent_open_weekdays(&pool, today, 3).await?;
    dates.sort();
    let (tenant_id, cashier_id, finance_user_id, staff_id) =
        md_seed_actor(&pool, "B").await?;

    let staff2_suffix = unique_id();
    let staff2_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, $2, $3, 'MD', true) RETURNING id",
    )
    .bind(format!("MD-B2-{}", staff2_suffix))
    .bind(format!("Staf MD B2 {}", staff2_suffix))
    .bind(format!("md_b2_{}@upitra.ac.id", staff2_suffix))
    .fetch_one(&pool)
    .await?;

    let v1 = md_insert_used_voucher(&pool, staff_id, tenant_id, cashier_id, dates[0], 5000, "B").await?;
    let v2 = md_insert_used_voucher(&pool, staff2_id, tenant_id, cashier_id, dates[0], 7000, "B").await?;
    let v3 = md_insert_used_voucher(&pool, staff_id, tenant_id, cashier_id, dates[1], 10000, "B").await?;
    let v4 = md_insert_used_voucher(&pool, staff_id, tenant_id, cashier_id, dates[2], 4000, "B").await?;

    let now_wib = today.and_hms_opt(10, 0, 0).unwrap().and_local_timezone(wib).unwrap();
    let res = claim_payout_dates(&pool, tenant_id, &dates, finance_user_id, now_wib).await?;
    assert_eq!(res.count, 4);
    assert_eq!(res.amount, 26000);
    assert_eq!(res.settlement_ids.len(), 3);
    assert_eq!(res.settlement_id, res.settlement_ids[0]);
    assert!(res.receipt_no.is_none());

    let payout_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM payouts WHERE tenant_id = $1 AND status = 'pending'")
            .bind(tenant_id)
            .fetch_one(&pool)
            .await?;
    let payout_total: i64 =
        sqlx::query_scalar("SELECT amount::bigint FROM payouts WHERE id = $1")
            .bind(res.payout_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(payout_count, 1);
    assert_eq!(payout_total, 26000);

    let settlements: Vec<(i64, NaiveDate, i32, i32, String, Option<i64>)> = sqlx::query_as(
        "SELECT id, business_date, voucher_count, total_amount, status::text, payout_id FROM settlements WHERE tenant_id = $1 ORDER BY business_date ASC",
    )
    .bind(tenant_id)
    .fetch_all(&pool)
    .await?;
    assert_eq!(settlements.len(), 3);
    let mut sorted_dates = dates.clone();
    sorted_dates.sort();
    for (i, (sid, bdate, count, amount, status, payout_id)) in settlements.iter().enumerate() {
        assert_eq!(*bdate, sorted_dates[i]);
        assert_eq!(*payout_id, Some(res.payout_id));
        assert_eq!(status, "ready");
        assert_eq!(*sid, res.settlement_ids[i]);
        assert_eq!(*count, if i == 0 { 2 } else { 1 });
        assert_eq!(*amount, if i == 0 { 12000 } else if i == 1 { 10000 } else { 4000 });
    }

    let linked: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM vouchers WHERE id = ANY($1) AND settlement_id IS NOT NULL",
    )
    .bind(&[v1, v2, v3, v4])
    .fetch_one(&pool)
    .await?;
    assert_eq!(linked, 4);

    let audit = md_claim_audit_detail(&pool, "PAYOUT_CLAIM", res.payout_id).await?;
    assert_eq!(audit["settlement_ids"].as_array().unwrap().len(), 3);
    assert_eq!(audit["business_dates"].as_array().unwrap().len(), 3);
    assert_eq!(audit["total_amount"].as_i64(), Some(26000));

    md_cleanup(&pool, tenant_id, staff_id, &[cashier_id, finance_user_id]).await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(staff2_id)
        .execute(&pool)
        .await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_multiday_c_claim_validation_rules() -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = Utc::now().with_timezone(&wib).date_naive();
    let dates = md_recent_open_weekdays(&pool, today, 4).await?;
    let (tenant_id, cashier_id, finance_user_id, staff_id) =
        md_seed_actor(&pool, "C").await?;
    for d in &dates {
        md_insert_used_voucher(&pool, staff_id, tenant_id, cashier_id, *d, 5000, "C").await?;
    }
    let now_wib = today.and_hms_opt(10, 0, 0).unwrap().and_local_timezone(wib).unwrap();

    let empty = claim_payout_dates(&pool, tenant_id, &[], finance_user_id, now_wib).await;
    assert!(matches!(empty, Err(ClaimError::InvalidDate(_))), "empty harus InvalidDate: {:?}", empty);

    let dup = claim_payout_dates(
        &pool,
        tenant_id,
        &[dates[0], dates[0]],
        finance_user_id,
        now_wib,
    )
    .await;
    assert!(matches!(dup, Err(ClaimError::InvalidDate(_))), "duplikat harus InvalidDate: {:?}", dup);

    let too_many = claim_payout_dates(
        &pool,
        tenant_id,
        &vec![dates[0]; 32],
        finance_user_id,
        now_wib,
    )
    .await;
    assert!(matches!(too_many, Err(ClaimError::InvalidDate(_))), ">31 harus InvalidDate: {:?}", too_many);

    let mut saturday = today - chrono::Duration::days(1);
    while !matches!(
        chrono::Datelike::weekday(&saturday),
        chrono::Weekday::Sat
    ) {
        saturday -= chrono::Duration::days(1);
    }
    let weekend = claim_payout_dates(&pool, tenant_id, &[saturday], finance_user_id, now_wib).await;
    assert!(matches!(weekend, Err(ClaimError::InvalidDate(_))), "akhir pekan harus InvalidDate: {:?}", weekend);

    let holiday_date = dates[3];
    sqlx::query("INSERT INTO holidays (date, description) VALUES ($1, 'Libur Uji MD')")
        .bind(holiday_date)
        .execute(&pool)
        .await?;
    let holiday = claim_payout_dates(
        &pool,
        tenant_id,
        &[holiday_date],
        finance_user_id,
        now_wib,
    )
    .await;
    let _ = sqlx::query("DELETE FROM holidays WHERE date = $1 AND description = 'Libur Uji MD'")
        .bind(holiday_date)
        .execute(&pool)
        .await;
    assert!(matches!(holiday, Err(ClaimError::InvalidDate(_))), "hari libur harus InvalidDate: {:?}", holiday);

    let no_voucher_date = dates[0] - chrono::Duration::days(14);
    let no_voucher =
        claim_payout_dates(&pool, tenant_id, &[no_voucher_date], finance_user_id, now_wib).await;
    assert!(
        matches!(no_voucher, Err(ClaimError::NoVouchers)),
        "tanggal tanpa voucher harus NoVouchers: {:?}",
        no_voucher
    );

    let payout_count: i64 = sqlx::query_scalar("SELECT count(*) FROM payouts WHERE tenant_id = $1")
        .bind(tenant_id)
        .fetch_one(&pool)
        .await?;
    let settlement_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM settlements WHERE tenant_id = $1")
            .bind(tenant_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(payout_count, 0, "validasi gagal tidak boleh membuat payout");
    assert_eq!(settlement_count, 0, "validasi gagal tidak boleh membuat settlement");

    md_cleanup(&pool, tenant_id, staff_id, &[cashier_id, finance_user_id]).await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_multiday_d_multi_settlement_confirm_dispute_cancel_stale(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::routing::post;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::finance;

    let (pool, cfg) = get_test_pool_and_cfg().await;
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = Utc::now().with_timezone(&wib).date_naive();
    let dates = md_recent_open_weekdays(&pool, today, 4).await?;
    let (tenant_id, cashier_id, finance_user_id, staff_id) =
        md_seed_actor(&pool, "D").await?;
    for d in &dates {
        md_insert_used_voucher(&pool, staff_id, tenant_id, cashier_id, *d, 5000, "D").await?;
    }

    let now_unix = Utc::now().timestamp();
    let fin_cookie = format!(
        "finance_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: finance_user_id,
                display_name: "Finance MD".to_string(),
                role: "finance".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 28_800,
        )
    );
    let ten_cookie = format!(
        "tenant_sess={}",
        crypto::encode_tenant_session(
            &cfg.qr_key,
            &crypto::TenantSession { tenant_id, version: 1 },
            now_unix + 3600,
        )
    );
    let state = Arc::new(voucher_kantin_backend::AppState {
        pool: pool.clone(),
        config: cfg,
        rate_limiter_code: RateLimiter::new(20, 60),
        rate_limiter_short_code: RateLimiter::new(20, 60),
        rate_limiter_pair: RateLimiter::new(20, 60),
        rate_limiter_login: RateLimiter::new(20, 60),
    });
    let app = axum::Router::new()
        .route("/api/payout/:id/confirm", post(finance::handle_payout_confirm))
        .route("/api/payout/:id/dispute", post(finance::handle_payout_dispute))
        .route(
            "/api/finance/payouts/:id/cancel",
            post(finance::handle_finance_payout_cancel),
        )
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = reqwest::Client::new();
    let now_wib = today.and_hms_opt(10, 0, 0).unwrap().and_local_timezone(wib).unwrap();

    // Confirm multi-settlement.
    let claim1 = claim_payout_dates(
        &pool,
        tenant_id,
        &[dates[0], dates[1]],
        finance_user_id,
        now_wib,
    )
    .await?;
    let confirm_res: serde_json::Value = client
        .post(format!("http://{}/api/payout/{}/confirm", addr, claim1.payout_id))
        .header(reqwest::header::COOKIE, &ten_cookie)
        .send()
        .await?
        .json()
        .await?;
    assert_eq!(confirm_res["settlementIds"].as_array().unwrap().len(), 2);
    let paid_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM settlements WHERE payout_id = $1 AND status = 'paid'",
    )
    .bind(claim1.payout_id)
    .fetch_one(&pool)
    .await?;
    assert_eq!(paid_count, 2);
    let confirm_audit = md_claim_audit_detail(&pool, "PAYOUT_CONFIRM", claim1.payout_id).await?;
    assert_eq!(confirm_audit["settlement_ids"].as_array().unwrap().len(), 2);

    // Dispute multi-settlement.
    let claim2 = claim_payout_dates(
        &pool,
        tenant_id,
        &[dates[2], dates[3]],
        finance_user_id,
        now_wib,
    )
    .await?;
    let _: serde_json::Value = client
        .post(format!("http://{}/api/payout/{}/dispute", addr, claim2.payout_id))
        .header(reqwest::header::COOKIE, &ten_cookie)
        .json(&serde_json::json!({ "reason": "Nominal multi-hari salah" }))
        .send()
        .await?
        .json()
        .await?;
    let released_after_dispute: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM settlements WHERE id = ANY($1) AND payout_id IS NULL AND status = 'ready'",
    )
    .bind(&claim2.settlement_ids)
    .fetch_one(&pool)
    .await?;
    assert_eq!(released_after_dispute, 2);
    let dispute_audit = md_claim_audit_detail(&pool, "PAYOUT_DISPUTE", claim2.payout_id).await?;
    assert_eq!(dispute_audit["settlement_ids"].as_array().unwrap().len(), 2);

    // Re-claim lalu cancel manual; semua settlement harus dilepas.
    let claim3 = claim_payout_dates(
        &pool,
        tenant_id,
        &[dates[2], dates[3]],
        finance_user_id,
        now_wib,
    )
    .await?;
    let cancel_res: serde_json::Value = client
        .post(format!("http://{}/api/finance/payouts/{}/cancel", addr, claim3.payout_id))
        .header(reqwest::header::COOKIE, &fin_cookie)
        .json(&serde_json::json!({ "reason": "Salah data uji multi-hari" }))
        .send()
        .await?
        .json()
        .await?;
    assert_eq!(cancel_res["releasedSettlements"].as_u64(), Some(2));
    let released_after_cancel: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM settlements WHERE id = ANY($1) AND payout_id IS NULL",
    )
    .bind(&claim3.settlement_ids)
    .fetch_one(&pool)
    .await?;
    assert_eq!(released_after_cancel, 2);
    let cancel_audit =
        md_claim_audit_detail(&pool, "PAYOUT_CANCEL_MANUAL", claim3.payout_id).await?;
    assert_eq!(cancel_audit["released_settlement_ids"].as_array().unwrap().len(), 2);
    assert_eq!(cancel_audit["released_settlement_dates"].as_array().unwrap().len(), 2);

    // Re-claim lalu stale cancel job; semua settlement dilepas dan audit lengkap.
    let claim4 = claim_payout_dates(
        &pool,
        tenant_id,
        &[dates[2], dates[3]],
        finance_user_id,
        now_wib,
    )
    .await?;
    sqlx::query("UPDATE payouts SET created_at = now() - interval '20 minutes' WHERE id = $1")
        .bind(claim4.payout_id)
        .execute(&pool)
        .await?;
    run_cancel_stale_payouts(&pool).await?;
    let released_after_stale: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM settlements WHERE id = ANY($1) AND payout_id IS NULL AND status = 'ready'",
    )
    .bind(&claim4.settlement_ids)
    .fetch_one(&pool)
    .await?;
    assert_eq!(released_after_stale, 2);
    let stale_audit =
        md_claim_audit_detail(&pool, "PAYOUT_CANCEL_STALE", claim4.payout_id).await?;
    assert_eq!(stale_audit["released_settlement_ids"].as_array().unwrap().len(), 2);
    assert_eq!(stale_audit["released_settlements"].as_array().unwrap().len(), 2);

    srv.abort();
    md_cleanup(&pool, tenant_id, staff_id, &[cashier_id, finance_user_id]).await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_multiday_e_single_date_without_dates_backward_compat(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::routing::post;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::finance;

    let (pool, cfg) = get_test_pool_and_cfg().await;
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = Utc::now().with_timezone(&wib).date_naive();
    let dates = md_recent_open_weekdays(&pool, today, 1).await?;
    let claim_date = dates[0];
    let (tenant_id, cashier_id, finance_user_id, staff_id) =
        md_seed_actor(&pool, "E").await?;
    let _v = md_insert_used_voucher(
        &pool,
        staff_id,
        tenant_id,
        cashier_id,
        claim_date,
        5000,
        "E",
    )
    .await?;

    let now_unix = Utc::now().timestamp();
    let fin_cookie = format!(
        "finance_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: finance_user_id,
                display_name: "Finance MD".to_string(),
                role: "finance".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 28_800,
        )
    );
    let state = Arc::new(voucher_kantin_backend::AppState {
        pool: pool.clone(),
        config: cfg,
        rate_limiter_code: RateLimiter::new(20, 60),
        rate_limiter_short_code: RateLimiter::new(20, 60),
        rate_limiter_pair: RateLimiter::new(20, 60),
        rate_limiter_login: RateLimiter::new(20, 60),
    });
    let app = axum::Router::new()
        .route(
            "/api/finance/payouts/claim",
            post(finance::handle_finance_payout_claim),
        )
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let res: serde_json::Value = reqwest::Client::new()
        .post(format!("http://{}/api/finance/payouts/claim", addr))
        .header(reqwest::header::COOKIE, &fin_cookie)
        .json(&serde_json::json!({
            "tenantId": tenant_id,
            "date": claim_date.format("%Y-%m-%d").to_string(),
        }))
        .send()
        .await?
        .json()
        .await?;
    srv.abort();

    assert_eq!(res["ok"], true);
    let single_id = res["settlementId"].as_i64().expect("settlementId harus ada");
    let ids = res["settlementIds"].as_array().expect("settlementIds harus ada");
    assert_eq!(ids.len(), 1);
    assert_eq!(ids[0].as_i64(), Some(single_id));

    let direct = claim_payout_dates(&pool, tenant_id, &[claim_date], finance_user_id, {
        today.and_hms_opt(10, 0, 0).unwrap().and_local_timezone(wib).unwrap()
    })
    .await;
    assert!(
        matches!(direct, Err(ClaimError::Conflict(_))),
        "klaim ulang tanggal yang sama saat payout pending harus Conflict: {:?}",
        direct
    );

    md_cleanup(&pool, tenant_id, staff_id, &[cashier_id, finance_user_id]).await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_cashier_monthly_history_rules() -> Result<(), Box<dyn std::error::Error>> {
    use axum::routing::get;
    use chrono::Datelike;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::scan;

    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today_wib = Utc::now().with_timezone(&wib).date_naive();
    let current_month = NaiveDate::from_ymd_opt(today_wib.year(), today_wib.month(), 1).unwrap();
    let target_month = if current_month.month() == 1 {
        NaiveDate::from_ymd_opt(current_month.year() - 1, 12, 1).unwrap()
    } else {
        NaiveDate::from_ymd_opt(current_month.year(), current_month.month() - 1, 1).unwrap()
    };
    let too_old_month = {
        let m_idx = (current_month.year() * 12 + current_month.month() as i32 - 1) - 13;
        NaiveDate::from_ymd_opt(m_idx.div_euclid(12), (m_idx.rem_euclid(12) + 1) as u32, 1)
            .unwrap()
    };
    let limit_12_month = {
        let m_idx = (current_month.year() * 12 + current_month.month() as i32 - 1) - 12;
        NaiveDate::from_ymd_opt(m_idx.div_euclid(12), (m_idx.rem_euclid(12) + 1) as u32, 1)
            .unwrap()
    };
    let future_month = if current_month.month() == 12 {
        NaiveDate::from_ymd_opt(current_month.year() + 1, 1, 1).unwrap()
    } else {
        NaiveDate::from_ymd_opt(current_month.year(), current_month.month() + 1, 1).unwrap()
    };

    let target_month_str = target_month.format("%Y-%m").to_string();
    let current_month_str = current_month.format("%Y-%m").to_string();

    let tenant_a: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'Hist-A', 'Owner A', 'BCA', '111', true) RETURNING id",
    )
    .bind(format!("Kantin Hist A {}", uid))
    .fetch_one(&pool)
    .await?;

    let tenant_b: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'Hist-B', 'Owner B', 'BCA', '222', true) RETURNING id",
    )
    .bind(format!("Kantin Hist B {}", uid))
    .fetch_one(&pool)
    .await?;

    let cashier_a: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, tenant_id, username, password_hash, display_name, is_active) VALUES ('tenant'::user_role, $1, $2, '!', 'Kasir Hist A', true) RETURNING id",
    )
    .bind(tenant_a)
    .bind(format!("kasir_ha_{}", uid))
    .fetch_one(&pool)
    .await?;

    let cashier_b: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, tenant_id, username, password_hash, display_name, is_active) VALUES ('tenant'::user_role, $1, $2, '!', 'Kasir Hist B', true) RETURNING id",
    )
    .bind(tenant_b)
    .bind(format!("kasir_hb_{}", uid))
    .fetch_one(&pool)
    .await?;

    let mut staff_ids = Vec::new();
    for i in 1..=6 {
        let sid: i64 = sqlx::query_scalar(
            "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, $2, $3, $4, true) RETURNING id",
        )
        .bind(format!("HIST-{}-{}", uid, i))
        .bind(format!("Pegawai Hist {} #{}", i, uid))
        .bind(format!("hist_{}_{}@upitra.ac.id", i, uid))
        .bind(format!("Unit Hist {}", i))
        .fetch_one(&pool)
        .await?;
        staff_ids.push(sid);
    }

    let insert_hist_voucher = |staff_id: i64,
                               vdate: NaiveDate,
                               used_at_wib: chrono::DateTime<FixedOffset>,
                               tenant_id: i64,
                               cashier_id: i64,
                               amount: i32,
                               status: &str,
                               salt: i32| {
        let pool = pool.clone();
        let status_owned = status.to_string();
        async move {
            let tok = crypto::hash_token(&format!("ht_{}_{}", uid, salt));
            let sc = crypto::hash_token(&format!("hs_{}_{}", uid, salt));
            let used_utc = used_at_wib.with_timezone(&Utc);
            sqlx::query(
                r#"
                INSERT INTO vouchers (
                    staff_id, voucher_date, amount, token_hash, short_code_hash,
                    valid_from, valid_until, status, used_by_tenant_id, scanned_by_user_id, used_at
                )
                VALUES ($1, $2, $3, $4, $5, $6 - interval '1 day', $6 + interval '1 day', $7::voucher_status, $8, $9, $6)
                "#,
            )
            .bind(staff_id)
            .bind(vdate)
            .bind(amount)
            .bind(&tok)
            .bind(&sc)
            .bind(used_utc)
            .bind(&status_owned)
            .bind(tenant_id)
            .bind(cashier_id)
            .execute(&pool)
            .await
        }
    };

    let day_10 = target_month.with_day(10).unwrap();
    let day_12 = target_month.with_day(12).unwrap();
    let target_last_day = current_month - chrono::Duration::days(1);
    let prev_month_last_day = target_month - chrono::Duration::days(1);

    // 1. Scan pukul 23:30 WIB pada tanggal 10 target_month (harus tetap di tanggal 10 WIB walau UTC 16:30)
    let ts_2330_day10 = day_10
        .and_hms_opt(23, 30, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();
    insert_hist_voucher(staff_ids[0], day_10, ts_2330_day10, tenant_a, cashier_a, 5000, "used", 1).await?;

    // 2. Scan pukul 23:30 WIB pada hari terakhir target_month (masih di target_month dalam WIB)
    let ts_2330_last = target_last_day
        .and_hms_opt(23, 30, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();
    insert_hist_voucher(staff_ids[1], target_last_day, ts_2330_last, tenant_a, cashier_a, 7000, "used", 2).await?;

    // 3. Scan void pada tanggal 12 target_month pukul 11:15 WIB (harus tampil, TIDAK masuk total)
    let ts_void_day12 = day_12
        .and_hms_opt(11, 15, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();
    insert_hist_voucher(staff_ids[2], day_12, ts_void_day12, tenant_a, cashier_a, 6000, "void", 3).await?;

    // 4. Scan sebelum awal target_month (23:30 WIB di akhir bulan sebelumnya -> tidak masuk target_month)
    let ts_before = prev_month_last_day
        .and_hms_opt(23, 30, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();
    insert_hist_voucher(staff_ids[3], prev_month_last_day, ts_before, tenant_a, cashier_a, 5000, "used", 4).await?;

    // 5. Scan pukul 00:15 WIB pada tanggal 1 current_month (= 17:15 UTC hari terakhir target_month!)
    // Harus masuk current_month (YYYY-MM-01 WIB), BUKAN target_month.
    let ts_after_midnight = current_month
        .and_hms_opt(0, 15, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();
    insert_hist_voucher(staff_ids[4], current_month, ts_after_midnight, tenant_a, cashier_a, 8000, "used", 5).await?;

    // 6. Scan milik Tenant B di target_month (TIDAK boleh muncul untuk Tenant A)
    let ts_tenant_b = day_10
        .and_hms_opt(12, 0, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();
    insert_hist_voucher(staff_ids[5], day_10, ts_tenant_b, tenant_b, cashier_b, 15000, "used", 6).await?;

    let now_unix = Utc::now().timestamp();
    let cookie_a = format!(
        "tenant_sess={}",
        crypto::encode_tenant_session(
            &cfg.qr_key,
            &crypto::TenantSession {
                tenant_id: tenant_a,
                version: 1,
            },
            now_unix + 3600,
        )
    );
    let cookie_b = format!(
        "tenant_sess={}",
        crypto::encode_tenant_session(
            &cfg.qr_key,
            &crypto::TenantSession {
                tenant_id: tenant_b,
                version: 1,
            },
            now_unix + 3600,
        )
    );

    let state = Arc::new(voucher_kantin_backend::AppState {
        pool: pool.clone(),
        config: cfg,
        rate_limiter_code: RateLimiter::new(20, 60),
        rate_limiter_short_code: RateLimiter::new(20, 60),
        rate_limiter_pair: RateLimiter::new(20, 60),
        rate_limiter_login: RateLimiter::new(20, 60),
    });
    let app = axum::Router::new()
        .route("/api/history", get(scan::handle_history))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = reqwest::Client::new();

    // (d) Tanpa sesi / cookie palsu -> 401
    let r_unauth = client
        .get(format!("http://{}/api/history?month={}", addr, target_month_str))
        .send()
        .await?;
    assert_eq!(r_unauth.status(), reqwest::StatusCode::UNAUTHORIZED);

    let r_forged = client
        .get(format!("http://{}/api/history?month={}", addr, target_month_str))
        .header(reqwest::header::COOKIE, "tenant_sess=palsu")
        .send()
        .await?;
    assert_eq!(r_forged.status(), reqwest::StatusCode::UNAUTHORIZED);

    // (e) Format bulan tidak valid / masa depan / >12 bulan ke belakang -> 400
    let future_str = future_month.format("%Y-%m").to_string();
    let too_old_str = too_old_month.format("%Y-%m").to_string();
    let limit_12_str = limit_12_month.format("%Y-%m").to_string();
    for bad_month in [
        "",
        "2026-1",
        "2026-13",
        "2026-00",
        "2026/12",
        "2026-12-01",
        "invalid",
        future_str.as_str(),
        too_old_str.as_str(),
    ] {
        let r_bad = client
            .get(format!(
                "http://{}/api/history?month={}",
                addr,
                bad_month
            ))
            .header(reqwest::header::COOKIE, &cookie_a)
            .send()
            .await?;
        assert_eq!(
            r_bad.status(),
            reqwest::StatusCode::BAD_REQUEST,
            "month '{}' wajib mengembalikan 400",
            bad_month
        );
    }

    // Mundur tepat 12 bulan masih diperbolehkan (200 OK)
    let r_limit_12 = client
        .get(format!("http://{}/api/history?month={}", addr, limit_12_str))
        .header(reqwest::header::COOKIE, &cookie_a)
        .send()
        .await?;
    assert_eq!(r_limit_12.status(), reqwest::StatusCode::OK);

    // (a)(b)(c) Tenant A membaca target_month
    let r_a = client
        .get(format!("http://{}/api/history?month={}", addr, target_month_str))
        .header(reqwest::header::COOKIE, &cookie_a)
        .send()
        .await?;
    assert_eq!(r_a.status(), reqwest::StatusCode::OK);
    let body_a: serde_json::Value = r_a.json().await?;
    assert_eq!(body_a["month"], target_month_str);
    assert_eq!(body_a["count"].as_i64(), Some(2), "hanya 2 scan used milik Tenant A");
    assert_eq!(body_a["total"].as_i64(), Some(12000), "total 5000+7000, abaikan void & Tenant B");
    assert_eq!(body_a["void_count"].as_i64(), Some(1), "1 scan void tercatat");

    let days_a = body_a["days"].as_array().expect("days harus array");
    assert_eq!(days_a.len(), 3, "harus terkelompok ke 3 tanggal (last, 12, 10)");
    // Urutan DESC: hari terakhir, tgl 12 (hanya void), tgl 10 (23:30 WIB)
    assert_eq!(days_a[0]["date"], target_last_day.format("%Y-%m-%d").to_string());
    assert_eq!(days_a[0]["count"].as_i64(), Some(1));
    assert_eq!(days_a[0]["total"].as_i64(), Some(7000));
    assert_eq!(days_a[0]["items"][0]["time_wib"], "23:30");

    assert_eq!(days_a[1]["date"], day_12.format("%Y-%m-%d").to_string());
    assert_eq!(days_a[1]["count"].as_i64(), Some(0));
    assert_eq!(days_a[1]["total"].as_i64(), Some(0));
    assert_eq!(days_a[1]["void_count"].as_i64(), Some(1));
    assert_eq!(days_a[1]["items"][0]["voided"].as_bool(), Some(true));
    assert_eq!(days_a[1]["items"][0]["amount"].as_i64(), Some(6000));

    assert_eq!(days_a[2]["date"], day_10.format("%Y-%m-%d").to_string());
    assert_eq!(days_a[2]["count"].as_i64(), Some(1));
    assert_eq!(days_a[2]["total"].as_i64(), Some(5000));
    assert_eq!(days_a[2]["items"][0]["time_wib"], "23:30");
    assert_eq!(days_a[2]["items"].as_array().unwrap().len(), 1, "data Tenant B tidak boleh bocor ke Tenant A");

    // Default tanpa query ?month -> bulan berjalan WIB (current_month), memuat scan 00:15 WIB tgl 1
    let r_a_cur = client
        .get(format!("http://{}/api/history", addr))
        .header(reqwest::header::COOKIE, &cookie_a)
        .send()
        .await?;
    assert_eq!(r_a_cur.status(), reqwest::StatusCode::OK);
    let body_a_cur: serde_json::Value = r_a_cur.json().await?;
    assert_eq!(body_a_cur["month"], current_month_str);
    assert_eq!(body_a_cur["count"].as_i64(), Some(1));
    assert_eq!(body_a_cur["total"].as_i64(), Some(8000));
    assert_eq!(body_a_cur["days"][0]["date"], current_month.format("%Y-%m-%d").to_string());
    assert_eq!(body_a_cur["days"][0]["items"][0]["time_wib"], "00:15");

    // (a) Tenant B hanya melihat datanya sendiri
    let r_b = client
        .get(format!("http://{}/api/history?month={}", addr, target_month_str))
        .header(reqwest::header::COOKIE, &cookie_b)
        .send()
        .await?;
    assert_eq!(r_b.status(), reqwest::StatusCode::OK);
    let body_b: serde_json::Value = r_b.json().await?;
    assert_eq!(body_b["count"].as_i64(), Some(1));
    assert_eq!(body_b["total"].as_i64(), Some(15000));
    assert_eq!(body_b["void_count"].as_i64(), Some(0));

    // Verifikasi fungsi db.rs langsung (untuk dipakai ulang Admin)
    let direct_a = db::get_tenant_monthly_history(&pool, tenant_a, day_10).await?;
    assert_eq!(direct_a.count, 2);
    assert_eq!(direct_a.total, 12000);
    assert_eq!(direct_a.void_count, 1);

    srv.abort();

    let _ = sqlx::query("DELETE FROM vouchers WHERE staff_id = ANY($1)")
        .bind(&staff_ids)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind(&[cashier_a, cashier_b])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = ANY($1)")
        .bind(&staff_ids)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = ANY($1)")
        .bind(&[tenant_a, tenant_b])
        .execute(&pool)
        .await;

    Ok(())
}

fn test_app_state(pool: PgPool, cfg: Config) -> Arc<voucher_kantin_backend::AppState> {
    use voucher_kantin_backend::rate_limit::RateLimiter;
    Arc::new(voucher_kantin_backend::AppState {
        pool,
        config: cfg,
        rate_limiter_code: RateLimiter::new(60, 60),
        rate_limiter_short_code: RateLimiter::new(60, 60),
        rate_limiter_pair: RateLimiter::new(60, 60),
        rate_limiter_login: RateLimiter::new(60, 60),
    })
}

fn finance_test_router(state: Arc<voucher_kantin_backend::AppState>) -> axum::Router {
    use axum::middleware::from_fn_with_state;
    use axum::routing::get;
    use voucher_kantin_backend::routes::{admin, auth, finance};

    let routes = axum::Router::new()
        .route("/transactions", get(admin::handle_transactions))
        .route("/export", get(finance::handle_finance_export))
        .route(
            "/tenants/:id/detail",
            get(finance::handle_finance_tenant_detail),
        )
        .route_layer(from_fn_with_state(
            state.clone(),
            auth::finance_auth_middleware,
        ));
    axum::Router::new()
        .nest("/api/finance", routes)
        .with_state(state)
}

fn test_session_cookie(
    cfg: &Config,
    cookie_name: &str,
    user_id: i64,
    display_name: &str,
    role: &str,
) -> String {
    let now_unix = Utc::now().timestamp();
    let token = crypto::encode_admin_session_with_abs(
        &cfg.qr_key,
        &crypto::AdminSession {
            user_id,
            display_name: display_name.to_string(),
            role: role.to_string(),
            session_version: 1,
        },
        now_unix + 900,
        now_unix + 3600,
    );
    format!("{}={}", cookie_name, token)
}

async fn insert_tx_voucher(
    pool: &PgPool,
    staff_id: i64,
    tenant_id: i64,
    cashier_id: i64,
    voucher_date: NaiveDate,
    tag: &str,
    amount: i32,
    used_at_wib: DateTime<FixedOffset>,
    status: &str,
    void_reason: Option<&str>,
) -> Result<i64, sqlx::Error> {
    let token_hash = crypto::hash_token(&format!("{}_token", tag));
    let short_hash = crypto::hash_token(&format!("{}_short", tag));
    let used_at_utc: DateTime<Utc> = used_at_wib.with_timezone(&Utc);
    sqlx::query_scalar(
        r#"
        INSERT INTO vouchers (
            staff_id, voucher_date, amount, token_hash, short_code_hash,
            valid_from, valid_until, status, used_by_tenant_id,
            scanned_by_user_id, used_at, void_reason
        )
        VALUES (
            $1, $2, $3, $4, $5,
            now() - interval '2 days', now() + interval '1 day', $6::voucher_status, $7,
            $8, $9, $10
        )
        RETURNING id
        "#,
    )
    .bind(staff_id)
    .bind(voucher_date)
    .bind(amount)
    .bind(&token_hash)
    .bind(&short_hash)
    .bind(status)
    .bind(tenant_id)
    .bind(cashier_id)
    .bind(used_at_utc)
    .bind(void_reason)
    .fetch_one(pool)
    .await
}

async fn seed_bulk_used_vouchers(
    pool: &PgPool,
    tenant_id: i64,
    cashier_id: i64,
    date: NaiveDate,
    count: i32,
    tag: &str,
) -> Result<(), sqlx::Error> {
    let nip_prefix = format!("BULK-{}-", tag);
    let email_prefix = format!("bulk_{}", tag);
    let tok_prefix = format!("bulk_tok_{}_", tag);
    let sc_prefix = format!("bulk_sc_{}_", tag);
    let base_utc = wib_at(date, 9, 0).with_timezone(&Utc);

    sqlx::query(
        r#"
        INSERT INTO staff (nip, name, email, unit, is_active)
        SELECT $1 || g::text, 'Staff Bulk ' || g::text, $2 || '_' || g::text || '@upitra.ac.id', 'IT', true
        FROM generate_series(1, $3) AS g
        "#,
    )
    .bind(&nip_prefix)
    .bind(&email_prefix)
    .bind(count)
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        INSERT INTO vouchers (
            staff_id, voucher_date, amount, token_hash, short_code_hash,
            valid_from, valid_until, status, used_by_tenant_id,
            scanned_by_user_id, used_at
        )
        SELECT s.id, $1, 5000,
               decode(md5($2 || s.id::text), 'hex'),
               decode(md5($3 || s.id::text), 'hex'),
               now() - interval '2 days', now() + interval '1 day', 'used',
               $4, $5, $6::timestamptz + ((s.id % 1000) || ' seconds')::interval
        FROM staff s
        WHERE s.nip LIKE $7 || '%'
        "#,
    )
    .bind(date)
    .bind(&tok_prefix)
    .bind(&sc_prefix)
    .bind(tenant_id)
    .bind(cashier_id)
    .bind(base_utc)
    .bind(&nip_prefix)
    .execute(pool)
    .await?;
    Ok(())
}

async fn cleanup_bulk_staff(pool: &PgPool, tag: &str) {
    let nip_prefix = format!("BULK-{}-", tag);
    let _ = sqlx::query(
        "DELETE FROM vouchers WHERE staff_id IN (SELECT id FROM staff WHERE nip LIKE $1 || '%')",
    )
    .bind(&nip_prefix)
    .execute(pool)
    .await;
    let _ = sqlx::query("DELETE FROM staff WHERE nip LIKE $1 || '%'")
        .bind(&nip_prefix)
        .execute(pool)
        .await;
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_transactions_wib_midnight_boundary_and_fields(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::extract::{Query, State};
    use voucher_kantin_backend::routes::admin;

    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let (admin_id, finance_id, staff_id, tenant_id, cashier_id) =
        setup_void_fixture(&pool, uid).await?;
    let date = NaiveDate::from_ymd_opt(2026, 12, 17).unwrap();

    // 00:30 WIB tanggal 17 = 17:30 UTC tanggal 16 (voucher_date sengaja beda hari).
    let v_early = insert_tx_voucher(
        &pool,
        staff_id,
        tenant_id,
        cashier_id,
        date - chrono::Duration::days(1),
        &format!("wib_early_{}", uid),
        5000,
        wib_at(date, 0, 30),
        "used",
        None,
    )
    .await?;
    // 23:30 WIB tanggal 17 = 16:30 UTC tanggal 17 (voucher_date sengaja besok).
    let v_late = insert_tx_voucher(
        &pool,
        staff_id,
        tenant_id,
        cashier_id,
        date + chrono::Duration::days(1),
        &format!("wib_late_{}", uid),
        7000,
        wib_at(date, 23, 30),
        "used",
        None,
    )
    .await?;
    // 00:15 WIB tanggal 18 -> harus di luar rentang tanggal 17.
    let v_next = insert_tx_voucher(
        &pool,
        staff_id,
        tenant_id,
        cashier_id,
        date,
        &format!("wib_next_{}", uid),
        5000,
        wib_at(date + chrono::Duration::days(1), 0, 15),
        "used",
        None,
    )
    .await?;

    let state = test_app_state(pool.clone(), cfg);
    let json = admin::handle_transactions(
        State(state),
        Query(admin::TxQuery {
            dari: Some(date.format("%Y-%m-%d").to_string()),
            sampai: Some(date.format("%Y-%m-%d").to_string()),
            tenant: Some(tenant_id),
            unit: None,
            halaman: None,
            status: None,
            payout: None,
            q: None,
        }),
    )
    .await
    .expect("handle_transactions harus sukses")
    .0;

    assert_eq!(json["total"].as_i64(), Some(2));
    let txs = json["transactions"].as_array().expect("transactions array");
    assert_eq!(txs.len(), 2);
    let ids: Vec<i64> = txs
        .iter()
        .filter_map(|t| t["ID"].as_i64())
        .collect();
    assert!(ids.contains(&v_early), "voucher 00:30 WIB harus masuk");
    assert!(ids.contains(&v_late), "voucher 23:30 WIB harus masuk");
    assert!(!ids.contains(&v_next), "voucher 00:15 WIB hari berikutnya tidak boleh masuk");

    for t in txs {
        assert_eq!(t["DateWib"].as_str(), Some(date.format("%Y-%m-%d").to_string().as_str()));
        assert_eq!(t["Status"].as_str(), Some("used"));
        assert_eq!(t["PayoutStatus"].as_str(), Some("unpaid"));
        assert_eq!(t["Voided"].as_bool(), Some(false));
        assert!(t.get("Staff").is_some());
        assert!(t.get("Unit").is_some());
        assert!(t.get("Tenant").is_some());
        assert!(t.get("At").is_some());
        assert!(t.get("Amount").is_some());
        assert!(t.get("Items").is_some());
        assert!(t.get("Device").is_some());
        assert!(t.get("ReceiptNo").is_some());
        assert!(t.get("VoidReason").is_some());
        assert!(t.get("TenantId").is_some());
        assert!(t.get("TimeWib").is_some());
        assert!(t.get("short_code").is_none());
        assert!(t.get("qr_payload").is_none());
    }
    let early_tx = txs
        .iter()
        .find(|t| t["ID"].as_i64() == Some(v_early))
        .unwrap();
    assert_eq!(early_tx["TimeWib"].as_str(), Some("00:30"));
    let late_tx = txs
        .iter()
        .find(|t| t["ID"].as_i64() == Some(v_late))
        .unwrap();
    assert_eq!(late_tx["TimeWib"].as_str(), Some("23:30"));

    assert_eq!(json["summary"]["total"].as_i64(), Some(2));
    assert_eq!(json["summary"]["totalAmount"].as_i64(), Some(12000));
    assert_eq!(json["summary"]["voidCount"].as_i64(), Some(0));

    cleanup_void_fixture(&pool, admin_id, finance_id, staff_id, tenant_id, cashier_id).await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_transactions_filters_apply_and_summary_uses_filtered_rows(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::extract::{Query, State};
    use voucher_kantin_backend::routes::admin;

    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let (admin_id, finance_id, staff_id, tenant_id, cashier_id) =
        setup_void_fixture(&pool, uid).await?;
    let date = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();

    // Voucher terpakai dengan settlement + payout transferred -> payout=paid.
    let v_paid = insert_tx_voucher(
        &pool,
        staff_id,
        tenant_id,
        cashier_id,
        date,
        &format!("f_paid_{}", uid),
        9000,
        wib_at(date, 10, 0),
        "used",
        None,
    )
    .await?;
    let receipt = format!("KW-FLT-{}", uid);
    let payout_paid: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, confirmed_at) VALUES ($1, $2, 9000, 'transferred'::payout_status, $3, now()) RETURNING id",
    )
    .bind(&receipt)
    .bind(tenant_id)
    .bind(finance_id)
    .fetch_one(&pool)
    .await?;
    let settlement_paid: i64 = sqlx::query_scalar(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id) VALUES ($1, $2, 1, 9000, 'paid'::settlement_status, $3) RETURNING id",
    )
    .bind(tenant_id)
    .bind(date)
    .bind(payout_paid)
    .fetch_one(&pool)
    .await?;
    sqlx::query("UPDATE vouchers SET settlement_id = $1 WHERE id = $2")
        .bind(settlement_paid)
        .bind(v_paid)
        .execute(&pool)
        .await?;

    // Voucher void: tanggal voucher beda dari used_at agar tidak ikut settlement lewat fallback tanggal.
    let v_void = insert_tx_voucher(
        &pool,
        staff_id,
        tenant_id,
        cashier_id,
        date - chrono::Duration::days(1),
        &format!("f_void_{}", uid),
        6000,
        wib_at(date, 11, 0),
        "void",
        Some("Salah input transaksi"),
    )
    .await?;

    let state = test_app_state(pool.clone(), cfg);
    let query_base = admin::TxQuery {
        dari: Some(date.format("%Y-%m-%d").to_string()),
        sampai: Some(date.format("%Y-%m-%d").to_string()),
        tenant: Some(tenant_id),
        unit: None,
        halaman: None,
        status: None,
        payout: None,
        q: None,
    };

    let all = admin::handle_transactions(State(state.clone()), Query(query_base))
        .await
        .expect("semua transaksi")
        .0;
    assert_eq!(all["total"].as_i64(), Some(2));
    assert_eq!(all["summary"]["total"].as_i64(), Some(2));
    assert_eq!(all["summary"]["totalAmount"].as_i64(), Some(9000));
    assert_eq!(all["summary"]["voidCount"].as_i64(), Some(1));
    assert_eq!(
        all["summary"]["perTenant"].as_array().map(|a| a.len()),
        Some(1)
    );
    assert_eq!(all["summary"]["perTenant"][0]["count"].as_i64(), Some(1));
    assert_eq!(all["summary"]["perTenant"][0]["amount"].as_i64(), Some(9000));
    assert_eq!(
        all["summary"]["perTenant"][0]["voidCount"].as_i64(),
        Some(1)
    );

    let void_only = admin::handle_transactions(
        State(state.clone()),
        Query(admin::TxQuery {
            dari: Some(date.format("%Y-%m-%d").to_string()),
            sampai: Some(date.format("%Y-%m-%d").to_string()),
            tenant: Some(tenant_id),
            unit: None,
            halaman: None,
            status: Some("void".to_string()),
            payout: None,
            q: None,
        }),
    )
    .await
    .expect("filter void")
    .0;
    assert_eq!(void_only["total"].as_i64(), Some(1));
    let void_tx = &void_only["transactions"][0];
    assert_eq!(void_tx["ID"].as_i64(), Some(v_void));
    assert_eq!(void_tx["Status"].as_str(), Some("void"));
    assert_eq!(void_tx["Voided"].as_bool(), Some(true));
    assert_eq!(
        void_tx["VoidReason"].as_str(),
        Some("Salah input transaksi")
    );
    assert_eq!(void_only["summary"]["total"].as_i64(), Some(1));
    assert_eq!(void_only["summary"]["totalAmount"].as_i64(), Some(0));
    assert_eq!(void_only["summary"]["voidCount"].as_i64(), Some(1));

    let paid_only = admin::handle_transactions(
        State(state.clone()),
        Query(admin::TxQuery {
            dari: Some(date.format("%Y-%m-%d").to_string()),
            sampai: Some(date.format("%Y-%m-%d").to_string()),
            tenant: Some(tenant_id),
            unit: None,
            halaman: None,
            status: None,
            payout: Some("paid".to_string()),
            q: None,
        }),
    )
    .await
    .expect("filter paid")
    .0;
    assert_eq!(paid_only["total"].as_i64(), Some(1));
    assert_eq!(
        paid_only["transactions"][0]["ID"].as_i64(),
        Some(v_paid)
    );
    assert_eq!(
        paid_only["transactions"][0]["PayoutStatus"].as_str(),
        Some("paid")
    );
    assert_eq!(
        paid_only["transactions"][0]["ReceiptNo"].as_str(),
        Some(receipt.as_str())
    );

    let unpaid_only = admin::handle_transactions(
        State(state.clone()),
        Query(admin::TxQuery {
            dari: Some(date.format("%Y-%m-%d").to_string()),
            sampai: Some(date.format("%Y-%m-%d").to_string()),
            tenant: Some(tenant_id),
            unit: None,
            halaman: None,
            status: None,
            payout: Some("unpaid".to_string()),
            q: None,
        }),
    )
    .await
    .expect("filter unpaid")
    .0;
    assert_eq!(unpaid_only["total"].as_i64(), Some(1));
    assert_eq!(
        unpaid_only["transactions"][0]["ID"].as_i64(),
        Some(v_void)
    );

    let search = admin::handle_transactions(
        State(state.clone()),
        Query(admin::TxQuery {
            dari: Some(date.format("%Y-%m-%d").to_string()),
            sampai: Some(date.format("%Y-%m-%d").to_string()),
            tenant: Some(tenant_id),
            unit: Some("IT".to_string()),
            halaman: None,
            status: None,
            payout: None,
            q: Some("Staff Void".to_string()),
        }),
    )
    .await
    .expect("filter cari")
    .0;
    assert_eq!(search["total"].as_i64(), Some(2));

    let no_match = admin::handle_transactions(
        State(state.clone()),
        Query(admin::TxQuery {
            dari: Some(date.format("%Y-%m-%d").to_string()),
            sampai: Some(date.format("%Y-%m-%d").to_string()),
            tenant: Some(tenant_id),
            unit: None,
            halaman: None,
            status: None,
            payout: None,
            q: Some("Nama Tidak Ada".to_string()),
        }),
    )
    .await
    .expect("filter tanpa hasil")
    .0;
    assert_eq!(no_match["total"].as_i64(), Some(0));
    assert_eq!(no_match["transactions"].as_array().map(|a| a.len()), Some(0));

    cleanup_void_fixture(&pool, admin_id, finance_id, staff_id, tenant_id, cashier_id).await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_transactions_pagination_50_per_page() -> Result<(), Box<dyn std::error::Error>> {
    use axum::extract::{Query, State};
    use voucher_kantin_backend::routes::admin;

    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let (admin_id, finance_id, staff_id, tenant_id, cashier_id) =
        setup_void_fixture(&pool, uid).await?;
    let date = NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
    let bulk_tag = format!("{:x}", uid);
    seed_bulk_used_vouchers(&pool, tenant_id, cashier_id, date, 55, &bulk_tag).await?;

    let state = test_app_state(pool.clone(), cfg);
    let make_query = |halaman: i64| admin::TxQuery {
        dari: Some(date.format("%Y-%m-%d").to_string()),
        sampai: Some(date.format("%Y-%m-%d").to_string()),
        tenant: Some(tenant_id),
        unit: None,
        halaman: Some(halaman),
        status: None,
        payout: None,
        q: None,
    };

    let page1 = admin::handle_transactions(State(state.clone()), Query(make_query(1)))
        .await
        .expect("halaman 1")
        .0;
    assert_eq!(page1["total"].as_i64(), Some(55));
    assert_eq!(page1["page"].as_i64(), Some(1));
    assert_eq!(page1["pages"].as_i64(), Some(2));
    assert_eq!(page1["perPage"].as_i64(), Some(50));
    assert_eq!(
        page1["transactions"].as_array().map(|a| a.len()),
        Some(50)
    );
    assert_eq!(page1["summary"]["total"].as_i64(), Some(55));
    assert_eq!(page1["summary"]["totalAmount"].as_i64(), Some(275000));

    let page2 = admin::handle_transactions(State(state.clone()), Query(make_query(2)))
        .await
        .expect("halaman 2")
        .0;
    assert_eq!(page2["page"].as_i64(), Some(2));
    assert_eq!(page2["transactions"].as_array().map(|a| a.len()), Some(5));
    assert_eq!(page2["summary"]["total"].as_i64(), Some(55));

    cleanup_bulk_staff(&pool, &bulk_tag).await;
    cleanup_void_fixture(&pool, admin_id, finance_id, staff_id, tenant_id, cashier_id).await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_finance_export_includes_all_filtered_rows_and_columns(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let (admin_id, finance_id, staff_id, tenant_id, cashier_id) =
        setup_void_fixture(&pool, uid).await?;
    let date = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
    let bulk_tag = format!("{:x}", uid);
    seed_bulk_used_vouchers(&pool, tenant_id, cashier_id, date, 55, &bulk_tag).await?;

    let state = test_app_state(pool.clone(), cfg.clone());
    let app = finance_test_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let cookie = test_session_cookie(&cfg, "finance_sess", finance_id, "Finance Void", "finance");
    let url = format!(
        "http://{}/api/finance/export?dari={}&sampai={}&tenant={}&status=used",
        addr,
        date.format("%Y-%m-%d"),
        date.format("%Y-%m-%d"),
        tenant_id
    );
    let res = reqwest::Client::new()
        .get(&url)
        .header(reqwest::header::COOKIE, &cookie)
        .send()
        .await?;
    assert_eq!(res.status(), reqwest::StatusCode::OK);
    let body = res.text().await?;
    let header = body.lines().next().unwrap_or("");
    for col in [
        "No",
        "Waktu (WIB)",
        "Penerima",
        "Unit/Fakultas",
        "Stan",
        "Perangkat Kasir",
        "Status",
        "Alasan Batal",
        "Nominal (Rp)",
        "Status Pencairan",
        "Nomor Kuitansi",
        "Pesanan",
    ] {
        assert!(header.contains(col), "kolom '{}' hilang dari header CSV", col);
    }
    assert!(!body.contains("short_code"));
    assert!(!body.contains("qr_payload"));
    assert!(!body.contains("token_hash"));
    let data_rows = body
        .lines()
        .filter(|l| l.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false))
        .count();
    assert_eq!(data_rows, 55, "ekspor harus memuat seluruh hasil filter (55 baris)");
    assert!(body.contains("TOTAL NOMINAL TERPOTONG"));

    srv.abort();
    cleanup_bulk_staff(&pool, &bulk_tag).await;
    cleanup_void_fixture(&pool, admin_id, finance_id, staff_id, tenant_id, cashier_id).await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_finance_tenant_detail_returns_arrears_pending_history(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let (admin_id, finance_id, staff_id, tenant_id, cashier_id) =
        setup_void_fixture(&pool, uid).await?;
    let ref_date = NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();

    // Tunggakan (belum ada settlement) -> harus muncul di arrears.
    insert_tx_voucher(
        &pool,
        staff_id,
        tenant_id,
        cashier_id,
        ref_date - chrono::Duration::days(2),
        &format!("detail_old_{}", uid),
        4000,
        wib_at(ref_date - chrono::Duration::days(2), 10, 0),
        "used",
        None,
    )
    .await?;
    // Transaksi hari ini.
    insert_tx_voucher(
        &pool,
        staff_id,
        tenant_id,
        cashier_id,
        ref_date,
        &format!("detail_today_{}", uid),
        5000,
        wib_at(ref_date, 10, 0),
        "used",
        None,
    )
    .await?;

    let pending_id: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, created_at) VALUES (NULL, $1, 7000, 'pending'::payout_status, $2, now()) RETURNING id",
    )
    .bind(tenant_id)
    .bind(finance_id)
    .fetch_one(&pool)
    .await?;
    sqlx::query(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id) VALUES ($1, $2, 2, 7000, 'ready'::settlement_status, $3)",
    )
    .bind(tenant_id)
    .bind(ref_date - chrono::Duration::days(1))
    .bind(pending_id)
    .execute(&pool)
    .await?;

    let history_receipt = format!("KW-HIST-{}", uid);
    let history_payout: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, created_at, confirmed_at) VALUES ($1, $2, 6000, 'transferred'::payout_status, $3, now() - interval '3 hours', now() - interval '2 hours') RETURNING id",
    )
    .bind(&history_receipt)
    .bind(tenant_id)
    .bind(finance_id)
    .fetch_one(&pool)
    .await?;
    sqlx::query(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id) VALUES ($1, $2, 2, 6000, 'paid'::settlement_status, $3)",
    )
    .bind(tenant_id)
    .bind(ref_date - chrono::Duration::days(3))
    .bind(history_payout)
    .execute(&pool)
    .await?;

    let state = test_app_state(pool.clone(), cfg.clone());
    let app = finance_test_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let cookie = test_session_cookie(&cfg, "finance_sess", finance_id, "Finance Void", "finance");
    let res = reqwest::Client::new()
        .get(format!(
            "http://{}/api/finance/tenants/{}/detail?tanggal={}",
            addr,
            tenant_id,
            ref_date.format("%Y-%m-%d")
        ))
        .header(reqwest::header::COOKIE, &cookie)
        .send()
        .await?;
    assert_eq!(res.status(), reqwest::StatusCode::OK);
    let body: serde_json::Value = res.json().await?;

    assert_eq!(body["date"].as_str(), Some("2026-12-23"));
    assert_eq!(body["tenant"]["id"].as_i64(), Some(tenant_id));
    assert_eq!(body["tenant"]["bankName"].as_str(), Some("BCA"));
    assert_eq!(body["tenant"]["bankAccount"].as_str(), Some("555"));
    assert_eq!(body["today"]["count"].as_i64(), Some(1));
    assert_eq!(body["today"]["amount"].as_i64(), Some(5000));
    assert_eq!(body["arrearsTotalCount"].as_i64(), Some(1));
    assert_eq!(body["arrearsTotalAmount"].as_i64(), Some(4000));
    let arrears = body["arrears"].as_array().expect("arrears array");
    assert_eq!(arrears.len(), 1);
    assert_eq!(arrears[0]["date"].as_str(), Some("2026-12-21"));
    assert_eq!(arrears[0]["count"].as_i64(), Some(1));
    assert_eq!(arrears[0]["amount"].as_i64(), Some(4000));

    assert_eq!(body["pending"]["id"].as_i64(), Some(pending_id));
    assert!(body["pending"]["remaining_seconds"].as_i64().unwrap_or(-1) >= 0);
    let pending_dates = body["pending"]["dates"].as_array().expect("pending dates");
    assert_eq!(pending_dates.len(), 1);
    assert_eq!(pending_dates[0]["date"].as_str(), Some("2026-12-22"));
    assert_eq!(pending_dates[0]["voucher_count"].as_i64(), Some(2));
    assert_eq!(pending_dates[0]["total_amount"].as_i64(), Some(7000));

    let history = body["history"].as_array().expect("history array");
    let hist_item = history
        .iter()
        .find(|h| h["id"].as_i64() == Some(history_payout))
        .expect("payout riwayat harus ada");
    assert_eq!(hist_item["status"].as_str(), Some("transferred"));
    assert_eq!(hist_item["receipt_no"].as_str(), Some(history_receipt.as_str()));
    assert_eq!(hist_item["amount"].as_i64(), Some(6000));
    assert_eq!(hist_item["officer"].as_str(), Some("Finance Void"));
    assert_eq!(hist_item["confirmed_at"].is_string(), true);
    assert!(hist_item.get("dispute_reason").is_some());
    assert!(hist_item.get("cancelled_reason").is_some());
    let hist_dates = hist_item["dates"].as_array().expect("history dates");
    assert_eq!(hist_dates.len(), 1);
    assert_eq!(hist_dates[0]["date"].as_str(), Some("2026-12-20"));
    assert_eq!(hist_dates[0]["status"].as_str(), Some("paid"));

    assert_eq!(body["month"]["month"].as_str(), Some("2026-12"));
    assert!(body["month"]["count"].as_i64().unwrap_or(0) >= 2);
    assert!(body["month"]["total"].as_i64().unwrap_or(0) >= 9000);
    assert_eq!(body["month"]["voidCount"].as_i64(), Some(0));
    assert!(body.get("short_code").is_none());
    assert!(body.get("qr_payload").is_none());

    srv.abort();
    cleanup_void_fixture(&pool, admin_id, finance_id, staff_id, tenant_id, cashier_id).await;
    Ok(())
}

#[tokio::test]
#[ignore]
async fn test_admin_dashboard_stats_returns_real_db_data() -> Result<(), Box<dyn std::error::Error>>
{
    use axum::body::Body;
    use axum::http::{header, Request, StatusCode};
    use axum::middleware::from_fn_with_state;
    use axum::routing::get;
    use axum::Router;
    use tower::ServiceExt;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::{admin, auth};
    use voucher_kantin_backend::AppState;

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    let uid = unique_id();

    let admin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', 'Admin Dash', true) RETURNING id",
    )
    .bind(format!("adm_dash_{}", uid))
    .fetch_one(&pool)
    .await?;

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (name, email, unit) VALUES ($1, $2, 'Unit Dash') RETURNING id",
    )
    .bind(format!("Staf Dash {}", uid))
    .bind(format!("staf_dash_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, owner_name, is_active) VALUES ($1, 'Owner Dash', true) RETURNING id",
    )
    .bind(format!("Stan Dash {}", uid))
    .fetch_one(&pool)
    .await?;

    let cashier_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, tenant_id, username, password_hash, display_name, is_active) VALUES ('tenant'::user_role, $1, $2, 'x', 'Kasir Dash', true) RETURNING id",
    )
    .bind(tenant_id)
    .bind(format!("kasir_dash_{}", uid))
    .fetch_one(&pool)
    .await?;

    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = Utc::now().with_timezone(&wib).date_naive();
    let mut tok = vec![1u8; 32];
    tok[..8].copy_from_slice(&uid.to_le_bytes());
    let mut sc = vec![2u8; 32];
    sc[..8].copy_from_slice(&uid.to_le_bytes());
    let now = Utc::now();
    let voucher_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO vouchers (
            staff_id, voucher_date, amount, token_hash, short_code_hash,
            valid_from, valid_until, status, used_at, used_by_tenant_id, scanned_by_user_id
        )
        VALUES ($1, $2, 5000, $3, $4, $5, $6, 'used', $7, $8, $9)
        RETURNING id
        "#,
    )
    .bind(staff_id)
    .bind(today)
    .bind(&tok)
    .bind(&sc)
    .bind(now - chrono::Duration::hours(1))
    .bind(now + chrono::Duration::hours(5))
    .bind(now)
    .bind(tenant_id)
    .bind(cashier_id)
    .fetch_one(&pool)
    .await?;

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(8, 60),
        rate_limiter_short_code: RateLimiter::new(10, 60),
        rate_limiter_pair: RateLimiter::new(8, 60),
        rate_limiter_login: RateLimiter::new(5, 60),
    });
    let app = Router::new()
        .route("/api/admin/dashboard/stats", get(admin::handle_admin_dashboard_stats))
        .route_layer(from_fn_with_state(state.clone(), auth::admin_auth_middleware))
        .with_state(state);

    let tok_adm = crypto::encode_admin_session(
        &cfg.qr_key,
        &crypto::AdminSession {
            user_id: admin_id,
            role: "admin".to_string(),
            display_name: "Admin Dash".to_string(),
            session_version: 1,
        },
        Utc::now().timestamp() + 900,
    );

    let res = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/admin/dashboard/stats?tanggal={}", today))
                .header(header::COOKIE, format!("admin_sess={}", tok_adm))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(res.status(), StatusCode::OK);
    let body: serde_json::Value = serde_json::from_slice(&axum::body::to_bytes(res.into_body(), usize::MAX).await?)?;
    assert!(body["issuedToday"].as_i64().unwrap_or(0) >= 1);
    assert!(body["usedToday"].as_i64().unwrap_or(0) >= 1);
    assert_eq!(body["trend30d"].as_array().map(|a| a.len()), Some(30));
    assert!(body["busiestDays"].as_array().map(|a| a.len()).unwrap_or(0) >= 1);
    assert!(body["topTenants"].as_array().map(|a| !a.is_empty()).unwrap_or(false));

    let _ = sqlx::query("DELETE FROM vouchers WHERE id = $1").bind(voucher_id).execute(&pool).await;
    let _ = sqlx::query("DELETE FROM users WHERE id IN ($1, $2)").bind(admin_id).bind(cashier_id).execute(&pool).await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1").bind(staff_id).execute(&pool).await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1").bind(tenant_id).execute(&pool).await;
    Ok(())
}

#[tokio::test]
#[ignore]
async fn test_admin_voucher_reveal_qr_regenerates_without_plaintext_in_db(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::body::Body;
    use axum::http::{header, Method, Request, StatusCode};
    use axum::middleware::from_fn_with_state;
    use axum::routing::post;
    use axum::Router;
    use tower::ServiceExt;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::{admin, auth};
    use voucher_kantin_backend::AppState;

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    cfg.demo_mode = true;
    let uid = unique_id();

    let admin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', 'Admin Reveal', true) RETURNING id",
    )
    .bind(format!("adm_rev_{}", uid))
    .fetch_one(&pool)
    .await?;

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (name, email, unit, is_active) VALUES ($1, $2, 'Unit Reveal', true) RETURNING id",
    )
    .bind(format!("Staf Reveal {}", uid))
    .bind(format!("staf_rev_{}@upitra.ac.id", uid))
    .fetch_one(&pool)
    .await?;

    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = Utc::now().with_timezone(&wib).date_naive();
    let mut old_tok = vec![3u8; 32];
    old_tok[..8].copy_from_slice(&uid.to_le_bytes());
    let mut old_sc = vec![4u8; 32];
    old_sc[..8].copy_from_slice(&uid.to_le_bytes());

    let voucher_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status)
        VALUES ($1, $2, 5000, $3, $4, $5, $6, 'issued')
        RETURNING id
        "#,
    )
    .bind(staff_id)
    .bind(today)
    .bind(&old_tok)
    .bind(&old_sc)
    .bind(Utc::now() - chrono::Duration::hours(1))
    .bind(Utc::now() + chrono::Duration::hours(6))
    .fetch_one(&pool)
    .await?;

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(8, 60),
        rate_limiter_short_code: RateLimiter::new(10, 60),
        rate_limiter_pair: RateLimiter::new(8, 60),
        rate_limiter_login: RateLimiter::new(5, 60),
    });
    let app = Router::new()
        .route("/api/admin/vouchers/:id/reveal-qr", post(admin::handle_admin_voucher_reveal_qr))
        .route_layer(from_fn_with_state(state.clone(), auth::admin_auth_middleware))
        .with_state(state);

    let tok_adm = crypto::encode_admin_session(
        &cfg.qr_key,
        &crypto::AdminSession {
            user_id: admin_id,
            role: "admin".to_string(),
            display_name: "Admin Reveal".to_string(),
            session_version: 1,
        },
        Utc::now().timestamp() + 900,
    );

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/admin/vouchers/{}/reveal-qr", voucher_id))
                .header(header::COOKIE, format!("admin_sess={}", tok_adm))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(res.status(), StatusCode::OK);
    let body: serde_json::Value = serde_json::from_slice(&axum::body::to_bytes(res.into_body(), usize::MAX).await?)?;
    assert_eq!(body["ok"].as_bool(), Some(true));
    let qr_plain = body["qrPayload"].as_str().unwrap_or("");
    let sc_plain = body["shortCode"].as_str().unwrap_or("");
    assert!(!qr_plain.is_empty() && !sc_plain.is_empty());

    // Hash harus berubah dan DB tidak boleh menyimpan plaintext short_code / qr_payload.
    let (new_tok, stored_sc, stored_qr): (Vec<u8>, Option<String>, Option<String>) =
        sqlx::query_as("SELECT token_hash, short_code, qr_payload FROM vouchers WHERE id = $1")
            .bind(voucher_id)
            .fetch_one(&pool)
            .await?;
    assert_ne!(new_tok, old_tok);
    assert!(stored_sc.is_none());
    assert!(stored_qr.is_none());

    // Audit log tercatat tanpa membocorkan plaintext QR / short code.
    let detail: serde_json::Value = sqlx::query_scalar(
        "SELECT detail FROM audit_log WHERE action = 'VOUCHER_QR_REVEALED' AND voucher_id = $1 ORDER BY id DESC LIMIT 1",
    )
    .bind(voucher_id)
    .fetch_one(&pool)
    .await?;
    let detail_str = detail.to_string();
    assert!(!detail_str.contains(qr_plain));
    assert!(!detail_str.contains(sc_plain));

    // Voucher yang sudah dibatalkan/void tidak boleh di-reveal (409).
    sqlx::query("UPDATE vouchers SET status = 'void', void_reason = 'uji reveal' WHERE id = $1")
        .bind(voucher_id)
        .execute(&pool)
        .await?;
    let res_void = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/admin/vouchers/{}/reveal-qr", voucher_id))
                .header(header::COOKIE, format!("admin_sess={}", tok_adm))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(res_void.status(), StatusCode::CONFLICT);

    let _ = sqlx::query("DELETE FROM email_outbox WHERE voucher_id = $1").bind(voucher_id).execute(&pool).await;
    let _ = sqlx::query("DELETE FROM audit_log WHERE voucher_id = $1").bind(voucher_id).execute(&pool).await;
    let _ = sqlx::query("DELETE FROM vouchers WHERE id = $1").bind(voucher_id).execute(&pool).await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1").bind(admin_id).execute(&pool).await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1").bind(staff_id).execute(&pool).await;
    Ok(())
}

#[tokio::test]
#[ignore]
async fn test_admin_and_finance_accounts_crud_and_role_guards(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::body::Body;
    use axum::http::{header, Method, Request, StatusCode};
    use axum::middleware::from_fn_with_state;
    use axum::routing::{get, put};
    use axum::Router;
    use tower::ServiceExt;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::{admin, auth, finance};
    use voucher_kantin_backend::AppState;

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    let uid = unique_id();

    let admin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', 'Admin Acc', true) RETURNING id",
    )
    .bind(format!("adm_acc_{}", uid))
    .fetch_one(&pool)
    .await?;
    let fin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', 'Finance Acc', true) RETURNING id",
    )
    .bind(format!("fin_acc_{}", uid))
    .fetch_one(&pool)
    .await?;

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(8, 60),
        rate_limiter_short_code: RateLimiter::new(10, 60),
        rate_limiter_pair: RateLimiter::new(8, 60),
        rate_limiter_login: RateLimiter::new(5, 60),
    });
    let admin_app = Router::new()
        .route(
            "/api/admin/accounts",
            get(admin::handle_admin_accounts_list).post(admin::handle_admin_account_create),
        )
        .route(
            "/api/admin/accounts/:id",
            put(admin::handle_admin_account_update).delete(admin::handle_admin_account_delete),
        )
        .route_layer(from_fn_with_state(state.clone(), auth::admin_auth_middleware))
        .with_state(state.clone());

    let fin_app = Router::new()
        .route(
            "/api/finance/accounts",
            get(finance::handle_finance_accounts_list).post(finance::handle_finance_account_create),
        )
        .route(
            "/api/finance/accounts/:id",
            put(finance::handle_finance_account_update)
                .delete(finance::handle_finance_account_delete),
        )
        .route_layer(from_fn_with_state(
            state.clone(),
            auth::strict_finance_auth_middleware,
        ))
        .with_state(state);

    let tok_adm = crypto::encode_admin_session(
        &cfg.qr_key,
        &crypto::AdminSession {
            user_id: admin_id,
            role: "admin".to_string(),
            display_name: "Admin Acc".to_string(),
            session_version: 1,
        },
        Utc::now().timestamp() + 900,
    );
    let tok_fin = crypto::encode_admin_session(
        &cfg.qr_key,
        &crypto::AdminSession {
            user_id: fin_id,
            role: "finance".to_string(),
            display_name: "Finance Acc".to_string(),
            session_version: 1,
        },
        Utc::now().timestamp() + 900,
    );

    // 1. Finance ditolak pada endpoint Admin IT accounts
    let r_fin_on_adm = admin_app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/admin/accounts")
                .header(header::COOKIE, format!("finance_sess={}", tok_fin))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(r_fin_on_adm.status(), StatusCode::UNAUTHORIZED);

    // 2. Admin IT ditolak 403 pada endpoint Finance accounts (strict role)
    let r_adm_on_fin = fin_app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/finance/accounts")
                .header(header::COOKIE, format!("admin_sess={}", tok_adm))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(r_adm_on_fin.status(), StatusCode::FORBIDDEN);

    // 3. Finance bisa membuat akun finance baru dan password tersimpan ter-hash (Argon2id)
    let new_fin_user = format!("fin_new_{}", uid);
    let r_create = fin_app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/finance/accounts")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, format!("finance_sess={}", tok_fin))
                .body(Body::from(
                    serde_json::json!({
                        "username": new_fin_user,
                        "display_name": "Petugas Baru",
                        "password": "PasswordKuat#123",
                        "is_active": true
                    })
                    .to_string(),
                ))?,
        )
        .await?;
    assert_eq!(r_create.status(), StatusCode::CREATED);
    let created_body: serde_json::Value =
        serde_json::from_slice(&axum::body::to_bytes(r_create.into_body(), usize::MAX).await?)?;
    let created_id = created_body["account"]["id"].as_i64().unwrap();
    let stored_hash: String = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1")
        .bind(created_id)
        .fetch_one(&pool)
        .await?;
    assert!(stored_hash.starts_with("$argon2"));

    // 4. Finance tidak boleh menonaktifkan akun Admin IT (403)
    let r_fin_del_adm = fin_app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/finance/accounts/{}", admin_id))
                .header(header::COOKIE, format!("finance_sess={}", tok_fin))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(r_fin_del_adm.status(), StatusCode::FORBIDDEN);

    // 5. Akun tidak boleh menonaktifkan dirinya sendiri (400)
    let r_self_del = fin_app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/finance/accounts/{}", fin_id))
                .header(header::COOKIE, format!("finance_sess={}", tok_fin))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(r_self_del.status(), StatusCode::BAD_REQUEST);

    // 6. Soft-disable akun finance lain berhasil -> is_active = false
    let r_soft_del = fin_app
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/finance/accounts/{}", created_id))
                .header(header::COOKIE, format!("finance_sess={}", tok_fin))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(r_soft_del.status(), StatusCode::OK);
    let active_after: bool = sqlx::query_scalar("SELECT is_active FROM users WHERE id = $1")
        .bind(created_id)
        .fetch_one(&pool)
        .await?;
    assert!(!active_after);

    let _ = sqlx::query("DELETE FROM audit_log WHERE user_id IN ($1, $2)")
        .bind(admin_id)
        .bind(fin_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id IN ($1, $2, $3)")
        .bind(admin_id)
        .bind(fin_id)
        .bind(created_id)
        .execute(&pool)
        .await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_tenant_open_status_toggle_persists_and_audits(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'Stan Open', 'Pemilik Open', 'BRI', '11223344', true) RETURNING id",
    )
    .bind(format!("Kantin Open {}", uid))
    .fetch_one(&pool)
    .await?;

    let actor_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, tenant_id, username, password_hash, display_name, is_active) VALUES ('tenant'::user_role, $1, $2, 'x', 'Kasir Open', true) RETURNING id",
    )
    .bind(tenant_id)
    .bind(format!("kasir_open_{}", uid))
    .fetch_one(&pool)
    .await?;

    assert!(db::get_tenant(&pool, tenant_id).await?.expect("tenant ada").is_open);

    let closed = db::set_tenant_open_status(&pool, tenant_id, false, Some(actor_id), Some("127.0.0.1")).await?;
    assert_eq!(closed, Some(false));
    assert!(!db::get_tenant(&pool, tenant_id).await?.expect("tenant ada").is_open);

    let reopened = db::set_tenant_open_status(&pool, tenant_id, true, Some(actor_id), Some("127.0.0.1")).await?;
    assert_eq!(reopened, Some(true));
    assert!(db::get_tenant(&pool, tenant_id).await?.expect("tenant ada").is_open);

    let audit_cnt: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'TENANT_OPEN_STATUS' AND user_id = $1 AND detail->>'tenant_id' = $2",
    )
    .bind(actor_id)
    .bind(tenant_id.to_string())
    .fetch_one(&pool)
    .await?;
    assert_eq!(audit_cnt, 2);

    let _ = sqlx::query("DELETE FROM audit_log WHERE user_id = $1")
        .bind(actor_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(actor_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_tenant_profile_owner_update_persists_and_audits(
) -> Result<(), Box<dyn std::error::Error>> {
    use voucher_kantin_backend::models::TenantCashierProfileInput;

    let (pool, _cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'Stan Owner', 'Pemilik Lama', 'BRI', '11223344', true) RETURNING id",
    )
    .bind(format!("Kantin Owner {}", uid))
    .fetch_one(&pool)
    .await?;

    let actor_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, tenant_id, username, password_hash, display_name, is_active) VALUES ('tenant'::user_role, $1, $2, 'x', 'Kasir Owner', true) RETURNING id",
    )
    .bind(tenant_id)
    .bind(format!("kasir_owner_{}", uid))
    .fetch_one(&pool)
    .await?;

    let input = TenantCashierProfileInput {
        name: format!("Kantin Owner Baru {}", uid),
        owner: Some("  Pemilik Baru  ".to_string()),
        description: "Deskripsi".to_string(),
        menu_category: "Makanan".to_string(),
        open_hours: "08:00 - 16:00".to_string(),
        contact_phone: "08123456789".to_string(),
        bank_name: Some("BRI".to_string()),
        bank_account: Some("11223344".to_string()),
    };

    let updated = db::update_tenant_profile_and_bank_by_cashier(
        &pool,
        tenant_id,
        &input,
        Some("127.0.0.1"),
    )
    .await?
    .expect("tenant ada");
    assert_eq!(updated.0.owner_name, "Pemilik Baru");

    let audit_detail: Option<String> = sqlx::query_scalar(
        "SELECT detail::text FROM audit_log WHERE action = 'TENANT_PROFILE_UPDATE' AND user_id = $1 AND detail->>'tenant_id' = $2 ORDER BY id DESC LIMIT 1",
    )
    .bind(actor_id)
    .bind(tenant_id.to_string())
    .fetch_optional(&pool)
    .await?;
    let audit_detail = audit_detail.expect("audit profil tercatat");
    assert!(audit_detail.contains("Pemilik Lama"));
    assert!(audit_detail.contains("Pemilik Baru"));

    let _ = sqlx::query("DELETE FROM audit_log WHERE user_id = $1")
        .bind(actor_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(actor_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_tenant_profile_blank_owner_preserves_existing(
) -> Result<(), Box<dyn std::error::Error>> {
    use voucher_kantin_backend::models::TenantCashierProfileInput;

    let (pool, _cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'Stan Owner Tetap', 'Pemilik Tetap', 'BRI', '55667788', true) RETURNING id",
    )
    .bind(format!("Kantin Owner Tetap {}", uid))
    .fetch_one(&pool)
    .await?;

    let input = TenantCashierProfileInput {
        name: format!("Kantin Owner Tetap {}", uid),
        owner: Some("   ".to_string()),
        description: String::new(),
        menu_category: String::new(),
        open_hours: String::new(),
        contact_phone: String::new(),
        bank_name: Some("BRI".to_string()),
        bank_account: Some("55667788".to_string()),
    };

    let updated = db::update_tenant_profile_and_bank_by_cashier(
        &pool,
        tenant_id,
        &input,
        Some("127.0.0.1"),
    )
    .await?
    .expect("tenant ada");
    assert_eq!(updated.0.owner_name, "Pemilik Tetap");

    let _ = sqlx::query("DELETE FROM audit_log WHERE detail->>'tenant_id' = $1")
        .bind(tenant_id.to_string())
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_admin_clear_revoked_master_devices_deletes_only_revoked_and_audits(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let admin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', 'Admin Clear Devices', true) RETURNING id",
    )
    .bind(format!("adm_clear_dev_{}", uid))
    .fetch_one(&pool)
    .await?;

    let active_id: i64 = sqlx::query_scalar(
        "INSERT INTO master_devices (device_token_hash, label, revoked_at) VALUES ($1, 'Kasir Aktif', NULL) RETURNING id",
    )
    .bind(format!("active-device-{}", uid).into_bytes())
    .fetch_one(&pool)
    .await?;

    let revoked_id: i64 = sqlx::query_scalar(
        "INSERT INTO master_devices (device_token_hash, label, revoked_at) VALUES ($1, 'Kasir Dicabut', now()) RETURNING id",
    )
    .bind(format!("revoked-device-{}", uid).into_bytes())
    .fetch_one(&pool)
    .await?;

    let deleted = db::delete_revoked_master_devices(&pool, Some(admin_id), Some("127.0.0.1")).await?;
    assert!(deleted >= 1);

    let revoked_left: i64 =
        sqlx::query_scalar("SELECT count(*) FROM master_devices WHERE id = $1")
            .bind(revoked_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(revoked_left, 0);

    let active_left: i64 =
        sqlx::query_scalar("SELECT count(*) FROM master_devices WHERE id = $1")
            .bind(active_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(active_left, 1);

    let audit_reason: Option<String> = sqlx::query_scalar(
        "SELECT reason FROM audit_log WHERE action = 'MASTER_REVOKED_DEVICES_CLEARED' AND user_id = $1 ORDER BY id DESC LIMIT 1",
    )
    .bind(admin_id)
    .fetch_optional(&pool)
    .await?;
    let expected_reason = format!("Admin membersihkan {} perangkat revoked", deleted);
    assert_eq!(audit_reason.as_deref(), Some(expected_reason.as_str()));

    let _ = sqlx::query("DELETE FROM master_devices WHERE id = $1")
        .bind(active_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM audit_log WHERE user_id = $1")
        .bind(admin_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(admin_id)
        .execute(&pool)
        .await;

    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_finance_payout_reset_timer_rules() -> Result<(), Box<dyn std::error::Error>> {
    use axum::middleware::from_fn_with_state;
    use axum::routing::post;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::{auth, finance};
    use voucher_kantin_backend::AppState;

    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'Stan Reset', 'Pemilik Reset', 'BRI', '55667788', true) RETURNING id",
    )
    .bind(format!("Kantin Reset {}", uid))
    .fetch_one(&pool)
    .await?;

    let finance_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', 'Petugas Reset', true) RETURNING id",
    )
    .bind(format!("fin_reset_{}", uid))
    .fetch_one(&pool)
    .await?;

    let admin_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', 'Admin Reset', true) RETURNING id",
    )
    .bind(format!("adm_reset_{}", uid))
    .fetch_one(&pool)
    .await?;

    let pending_payout_id: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, created_at) VALUES ($1, $2, 15000, 'pending'::payout_status, $3, now() - interval '20 minutes') RETURNING id",
    )
    .bind(format!("KW-RST-P-{}", uid))
    .bind(tenant_id)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;

    let confirmed_payout_id: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, confirmed_at) VALUES ($1, $2, 10000, 'transferred'::payout_status, $3, now()) RETURNING id",
    )
    .bind(format!("KW-RST-C-{}", uid))
    .bind(tenant_id)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(20, 60),
        rate_limiter_short_code: RateLimiter::new(20, 60),
        rate_limiter_pair: RateLimiter::new(20, 60),
        rate_limiter_login: RateLimiter::new(20, 60),
    });

    let finance_routes = axum::Router::new()
        .route(
            "/payouts/:id/reset-timer",
            post(finance::handle_finance_payout_reset_timer),
        )
        .route_layer(from_fn_with_state(
            state.clone(),
            auth::finance_auth_middleware,
        ));
    let app = axum::Router::new()
        .nest("/api/finance", finance_routes)
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = reqwest::Client::new();
    let now_unix = Utc::now().timestamp();
    let finance_cookie = format!(
        "finance_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: finance_user_id,
                display_name: "Petugas Reset".to_string(),
                role: "finance".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 3600,
        )
    );
    let admin_cookie = format!(
        "admin_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: admin_user_id,
                display_name: "Admin Reset".to_string(),
                role: "admin".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 3600,
        )
    );

    // Admin ditolak 403, finance diizinkan.
    let r_admin = client
        .post(format!("http://{}/api/finance/payouts/{}/reset-timer", addr, pending_payout_id))
        .header(reqwest::header::COOKIE, &admin_cookie)
        .send()
        .await?;
    assert_eq!(r_admin.status(), reqwest::StatusCode::FORBIDDEN);

    let r_ok = client
        .post(format!("http://{}/api/finance/payouts/{}/reset-timer", addr, pending_payout_id))
        .header(reqwest::header::COOKIE, &finance_cookie)
        .send()
        .await?;
    assert_eq!(r_ok.status(), reqwest::StatusCode::OK);
    let ok_json: serde_json::Value = r_ok.json().await?;
    assert_eq!(ok_json["ok"], true);
    assert_eq!(ok_json["remainingSeconds"], 900);

    let (status_after, is_recent): (String, bool) = sqlx::query_as(
        "SELECT status::text, created_at > now() - interval '1 minute' FROM payouts WHERE id = $1",
    )
    .bind(pending_payout_id)
    .fetch_one(&pool)
    .await?;
    assert_eq!(status_after, "pending");
    assert!(is_recent, "created_at harus di-reset ke waktu sekarang");

    let audit_cnt: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'PAYOUT_TIMER_RESET' AND user_id = $1 AND detail->>'payout_id' = $2",
    )
    .bind(finance_user_id)
    .bind(pending_payout_id.to_string())
    .fetch_one(&pool)
    .await?;
    assert_eq!(audit_cnt, 1);

    // Payout non-pending -> 409; tidak ada -> 404.
    let r_conflict = client
        .post(format!("http://{}/api/finance/payouts/{}/reset-timer", addr, confirmed_payout_id))
        .header(reqwest::header::COOKIE, &finance_cookie)
        .send()
        .await?;
    assert_eq!(r_conflict.status(), reqwest::StatusCode::CONFLICT);

    let r_missing = client
        .post(format!("http://{}/api/finance/payouts/999999999/reset-timer", addr))
        .header(reqwest::header::COOKIE, &finance_cookie)
        .send()
        .await?;
    assert_eq!(r_missing.status(), reqwest::StatusCode::NOT_FOUND);

    srv.abort();

    let _ = sqlx::query("DELETE FROM audit_log WHERE user_id = ANY($1)")
        .bind([finance_user_id, admin_user_id])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind([finance_user_id, admin_user_id])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

fn multipart_profile_image_body(kind: &str, bytes: &[u8]) -> (String, Vec<u8>) {
    const BOUNDARY: &str = "----VKProfileImageBoundary";
    let mut body = Vec::with_capacity(bytes.len() + 256);
    body.extend_from_slice(
        format!(
            "--{b}\r\nContent-Disposition: form-data; name=\"kind\"\r\n\r\n{k}\r\n--{b}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"logo.png\"\r\nContent-Type: image/png\r\n\r\n",
            b = BOUNDARY,
            k = kind
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{b}--\r\n", b = BOUNDARY).as_bytes());
    (
        format!("multipart/form-data; boundary={}", BOUNDARY),
        body,
    )
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_profile_image_upload_accepts_5mb_limit_between_1mb_and_5mb(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::body::Body;
    use axum::http::{header, Method, Request, StatusCode};
    use axum::routing::post;
    use axum::Router;
    use tower::ServiceExt;
    use voucher_kantin_backend::routes::scan;

    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'Stan Media', 'Pemilik Media', 'BRI', '11223344', true) RETURNING id",
    )
    .bind(format!("Kantin Media {}", uid))
    .fetch_one(&pool)
    .await?;

    let actor_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, tenant_id, username, password_hash, display_name, is_active) VALUES ('tenant'::user_role, $1, $2, 'x', 'Kasir Media', true) RETURNING id",
    )
    .bind(tenant_id)
    .bind(format!("kasir_media_{}", uid))
    .fetch_one(&pool)
    .await?;

    let state = test_app_state(pool.clone(), cfg.clone());
    let app = Router::new()
        .route(
            "/api/scan/profile/image",
            post(scan::handle_scan_profile_image_upload),
        )
        .layer(axum::extract::DefaultBodyLimit::max(6 * 1024 * 1024))
        .with_state(state);

    let cookie = crypto::encode_tenant_session(
        &cfg.qr_key,
        &crypto::TenantSession {
            tenant_id,
            version: 1,
        },
        Utc::now().timestamp() + 3600,
    );

    // 3 MB (> limit lama 1 MB dan > default body Axum 2 MB) harus diterima.
    let mut image = vec![0u8; 3 * 1024 * 1024];
    image[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
    let (content_type, body) = multipart_profile_image_body("logo", &image);
    let res = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/scan/profile/image")
                .header(header::COOKIE, format!("tenant_sess={}", cookie))
                .header(header::CONTENT_TYPE, content_type)
                .body(Body::from(body))?,
        )
        .await?;
    assert_eq!(res.status(), StatusCode::OK);
    let json: serde_json::Value =
        serde_json::from_slice(&axum::body::to_bytes(res.into_body(), usize::MAX).await?)?;
    assert_eq!(json["ok"], true);
    assert_eq!(json["sizeBytes"].as_u64(), Some(image.len() as u64));

    let stored = db::get_tenant_media(&pool, tenant_id, "logo")
        .await?
        .expect("logo tersimpan");
    assert_eq!(stored.0.len(), image.len());
    assert_eq!(stored.1, "image/png");

    let audit_cnt: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'TENANT_PROFILE_MEDIA_UPDATE' AND user_id = $1 AND detail->>'tenant_id' = $2",
    )
    .bind(actor_id)
    .bind(tenant_id.to_string())
    .fetch_one(&pool)
    .await?;
    assert_eq!(audit_cnt, 1);

    let _ = sqlx::query("DELETE FROM audit_log WHERE user_id = $1")
        .bind(actor_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(actor_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_profile_image_upload_rejects_over_5mb(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::body::Body;
    use axum::http::{header, Method, Request, StatusCode};
    use axum::routing::post;
    use axum::Router;
    use tower::ServiceExt;
    use voucher_kantin_backend::routes::scan;

    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'Stan Media Besar', 'Pemilik Media', 'BRI', '11223344', true) RETURNING id",
    )
    .bind(format!("Kantin Media Besar {}", uid))
    .fetch_one(&pool)
    .await?;

    let actor_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, tenant_id, username, password_hash, display_name, is_active) VALUES ('tenant'::user_role, $1, $2, 'x', 'Kasir Media Besar', true) RETURNING id",
    )
    .bind(tenant_id)
    .bind(format!("kasir_media_besar_{}", uid))
    .fetch_one(&pool)
    .await?;

    let state = test_app_state(pool.clone(), cfg.clone());
    let app = Router::new()
        .route(
            "/api/scan/profile/image",
            post(scan::handle_scan_profile_image_upload),
        )
        .layer(axum::extract::DefaultBodyLimit::max(6 * 1024 * 1024))
        .with_state(state);

    let cookie = crypto::encode_tenant_session(
        &cfg.qr_key,
        &crypto::TenantSession {
            tenant_id,
            version: 1,
        },
        Utc::now().timestamp() + 3600,
    );

    let mut image = vec![0u8; 5 * 1024 * 1024 + 1];
    image[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
    let (content_type, body) = multipart_profile_image_body("cover", &image);
    let res = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/scan/profile/image")
                .header(header::COOKIE, format!("tenant_sess={}", cookie))
                .header(header::CONTENT_TYPE, content_type)
                .body(Body::from(body))?,
        )
        .await?;
    assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let json: serde_json::Value =
        serde_json::from_slice(&axum::body::to_bytes(res.into_body(), usize::MAX).await?)?;
    assert_eq!(json["error"], "Ukuran file terlalu besar. Maksimal 5 MB.");

    let stored = db::get_tenant_media(&pool, tenant_id, "cover").await?;
    assert!(stored.is_none());

    let _ = sqlx::query("DELETE FROM audit_log WHERE user_id = $1")
        .bind(actor_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(actor_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_finance_manual_approve_expired_pending_succeeds_and_audits(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::middleware::from_fn_with_state;
    use axum::routing::post;
    use voucher_kantin_backend::routes::{auth, finance};

    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let business_date = NaiveDate::from_ymd_opt(2019, 8, 5).unwrap();

    let finance_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', 'Admin Finance Manual', true) RETURNING id",
    )
    .bind(format!("fin_manual_{}", uid))
    .fetch_one(&pool)
    .await?;

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'Manual', 'Owner Manual', 'BCA', '444', true) RETURNING id",
    )
    .bind(format!("Stan Manual {}", uid))
    .fetch_one(&pool)
    .await?;

    let payout_id: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by, created_at) VALUES (NULL, $1, 15000, 'pending'::payout_status, $2, now() - interval '20 minutes') RETURNING id",
    )
    .bind(tenant_id)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;

    let settlement_id: i64 = sqlx::query_scalar(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id) VALUES ($1, $2, 3, 15000, 'ready'::settlement_status, $3) RETURNING id",
    )
    .bind(tenant_id)
    .bind(business_date)
    .bind(payout_id)
    .fetch_one(&pool)
    .await?;

    let state = test_app_state(pool.clone(), cfg.clone());

    let app = axum::Router::new()
        .nest(
            "/api/finance",
            axum::Router::new()
                .route(
                    "/payouts/:id/approve-manual",
                    post(finance::handle_finance_payout_approve_manual),
                )
                .route_layer(from_fn_with_state(
                    state.clone(),
                    auth::finance_auth_middleware,
                )),
        )
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let now_unix = Utc::now().timestamp();
    let finance_cookie = format!(
        "finance_sess={}",
        crypto::encode_admin_session_with_abs(
            &cfg.qr_key,
            &crypto::AdminSession {
                user_id: finance_user_id,
                display_name: "Admin Finance Manual".to_string(),
                role: "finance".to_string(),
                session_version: 1,
            },
            now_unix + 900,
            now_unix + 3600,
        )
    );

    let res = reqwest::Client::new()
        .post(format!(
            "http://{}/api/finance/payouts/{}/approve-manual",
            addr, payout_id
        ))
        .header(reqwest::header::COOKIE, &finance_cookie)
        .json(&serde_json::json!({
            "reference_no": "TRX-TEST-001",
            "transfer_date": "2026-12-23",
            "proof_data": "data:image/png;base64,AAAA",
            "proof_mime": "image/png",
        }))
        .send()
        .await?;
    assert_eq!(res.status(), reqwest::StatusCode::OK);
    let json: serde_json::Value = res.json().await?;
    assert_eq!(json["ok"], true);
    assert_eq!(json["payoutId"], payout_id);
    assert_eq!(json["manualApproved"], true);

    let (status, receipt_no, manual, ref_no, transfer_date, proof_data): (
        String,
        Option<String>,
        bool,
        Option<String>,
        Option<chrono::NaiveDate>,
        Option<String>,
    ) = sqlx::query_as(
        "SELECT status::text, receipt_no, approved_by_finance_manual, reference_no, transfer_date, proof_data FROM payouts WHERE id = $1",
    )
    .bind(payout_id)
    .fetch_one(&pool)
    .await?;
    assert_eq!(status, "transferred");
    assert!(receipt_no.unwrap_or_default().starts_with("KW-"));
    assert!(manual);
    assert_eq!(ref_no.as_deref(), Some("TRX-TEST-001"));
    assert_eq!(transfer_date.unwrap().to_string(), "2026-12-23");
    assert_eq!(proof_data.as_deref(), Some("data:image/png;base64,AAAA"));

    let settlement_status: String =
        sqlx::query_scalar("SELECT status::text FROM settlements WHERE id = $1")
            .bind(settlement_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(settlement_status, "paid");

    let audit_message: String = sqlx::query_scalar(
        "SELECT COALESCE(detail->>'message', '') FROM audit_log WHERE action = 'TENANT_PAYOUT_CONFIRMED' AND user_id = $1 ORDER BY id DESC LIMIT 1",
    )
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;
    assert!(audit_message.contains("Admin Finance Manual konfirmasi pencairan"));
    assert!(audit_message.contains("TRX-TEST-001"));

    srv.abort();

    let _ = sqlx::query("DELETE FROM audit_log WHERE user_id = $1")
        .bind(finance_user_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(finance_user_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_scan_pending_count_and_ack_bank_rejection() -> Result<(), Box<dyn std::error::Error>>
{
    use axum::routing::{get, post};
    use voucher_kantin_backend::routes::scan;

    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let finance_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', 'Finance Pending Count', true) RETURNING id",
    )
    .bind(format!("fin_pending_count_{}", uid))
    .fetch_one(&pool)
    .await?;

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active, bank_change_rejected_at) VALUES ($1, 'Pending', 'Owner', 'BCA', '777', true, now()) RETURNING id",
    )
    .bind(format!("Stan Pending Count {}", uid))
    .fetch_one(&pool)
    .await?;

    let payout_id: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (receipt_no, tenant_id, amount, status, created_by) VALUES (NULL, $1, 12500, 'pending'::payout_status, $2) RETURNING id",
    )
    .bind(tenant_id)
    .bind(finance_user_id)
    .fetch_one(&pool)
    .await?;

    let state = test_app_state(pool.clone(), cfg.clone());
    let app = axum::Router::new()
        .route("/api/scan/pending-count", get(scan::handle_scan_pending_count))
        .route(
            "/api/scan/pending-count/ack-bank-reject",
            post(scan::handle_scan_ack_bank_reject),
        )
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let cookie = format!(
        "tenant_sess={}",
        crypto::encode_tenant_session(
            &cfg.qr_key,
            &crypto::TenantSession {
                tenant_id,
                version: 1,
            },
            Utc::now().timestamp() + 3600,
        )
    );
    let client = reqwest::Client::new();

    let before: serde_json::Value = client
        .get(format!("http://{}/api/scan/pending-count", addr))
        .header(reqwest::header::COOKIE, &cookie)
        .send()
        .await?
        .json()
        .await?;
    assert_eq!(before["payouts_awaiting_confirm"], 1);
    assert_eq!(before["bank_change_rejected"], 1);

    let ack = client
        .post(format!(
            "http://{}/api/scan/pending-count/ack-bank-reject",
            addr
        ))
        .header(reqwest::header::COOKIE, &cookie)
        .send()
        .await?;
    assert_eq!(ack.status(), reqwest::StatusCode::OK);
    let ack_json: serde_json::Value = ack.json().await?;
    assert_eq!(ack_json["ok"], true);
    assert_eq!(ack_json["acknowledged"], true);

    let after: serde_json::Value = client
        .get(format!("http://{}/api/scan/pending-count", addr))
        .header(reqwest::header::COOKIE, &cookie)
        .send()
        .await?
        .json()
        .await?;
    assert_eq!(after["payouts_awaiting_confirm"], 1);
    assert_eq!(after["bank_change_rejected"], 0);

    let rejected_at: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT bank_change_rejected_at FROM tenants WHERE id = $1")
            .bind(tenant_id)
            .fetch_one(&pool)
            .await?;
    assert!(rejected_at.is_none());

    srv.abort();
    let _ = sqlx::query("DELETE FROM payouts WHERE id = $1")
        .bind(payout_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(finance_user_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_admin_pending_count_increments_for_today_items(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::routing::get;
    use voucher_kantin_backend::routes::admin;

    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let state = test_app_state(pool.clone(), cfg);
    let app = axum::Router::new()
        .route(
            "/api/admin/pending-count",
            get(admin::handle_admin_pending_count),
        )
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = reqwest::Client::new();

    let before: serde_json::Value = client
        .get(format!("http://{}/api/admin/pending-count", addr))
        .send()
        .await?
        .json()
        .await?;
    let before_bank = before["tenants_with_pending_bank"].as_i64().unwrap_or(-1);
    let before_devices = before["new_master_devices"].as_i64().unwrap_or(-1);
    let before_tenants = before["new_tenants_today"].as_i64().unwrap_or(-1);
    assert!(before_bank >= 0 && before_devices >= 0 && before_tenants >= 0);

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active, bank_change_pending) VALUES ($1, 'Admin Notif', 'Owner', 'BCA', '888', true, true) RETURNING id",
    )
    .bind(format!("Stan Admin Notif {}", uid))
    .fetch_one(&pool)
    .await?;
    let device_hash = format!("admin-pending-device-{}", uid).into_bytes();
    let device_id: i64 = sqlx::query_scalar(
        "INSERT INTO master_devices (device_token_hash, label, approved_at, revoked_at) VALUES ($1, 'Perangkat Baru', now(), NULL) RETURNING id",
    )
    .bind(&device_hash)
    .fetch_one(&pool)
    .await?;

    let after: serde_json::Value = client
        .get(format!("http://{}/api/admin/pending-count", addr))
        .send()
        .await?
        .json()
        .await?;
    assert_eq!(
        after["tenants_with_pending_bank"].as_i64().unwrap(),
        before_bank + 1
    );
    assert_eq!(
        after["new_master_devices"].as_i64().unwrap(),
        before_devices + 1
    );
    assert_eq!(
        after["new_tenants_today"].as_i64().unwrap(),
        before_tenants + 1
    );

    srv.abort();
    let _ = sqlx::query("DELETE FROM master_devices WHERE id = $1")
        .bind(device_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;

    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_notification_ack_excludes_unread_and_keeps_history(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::body::Body;
    use axum::http::{header, Method, Request, StatusCode};
    use axum::middleware::from_fn_with_state;
    use axum::routing::{get, post};
    use axum::Router;
    use tower::ServiceExt;
    use voucher_kantin_backend::db;
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::routes::{admin, auth, scan};
    use voucher_kantin_backend::AppState;

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    db::ensure_notification_ack_migrations(&pool).await?;
    let uid = unique_id();

    let admin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', 'Admin Ack', true) RETURNING id",
    )
    .bind(format!("adm_ack_{}", uid))
    .fetch_one(&pool)
    .await?;

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, owner_name, is_active, bank_change_pending, bank_changed_at, bank_change_rejected_at) VALUES ($1, 'Owner Ack', true, true, now(), now()) RETURNING id",
    )
    .bind(format!("Stan Ack {}", uid))
    .fetch_one(&pool)
    .await?;

    let dev_hash = format!("ack-device-{}", uid).into_bytes();
    let device_id: i64 = sqlx::query_scalar(
        "INSERT INTO master_devices (device_token_hash, label, approved_at, revoked_at) VALUES ($1, 'HP Uji Ack', now(), NULL) RETURNING id",
    )
    .bind(&dev_hash)
    .fetch_one(&pool)
    .await?;

    let other_tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, owner_name, is_active) VALUES ($1, 'Other', true) RETURNING id",
    )
    .bind(format!("Stan Lain {}", uid))
    .fetch_one(&pool)
    .await?;

    let state = Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(8, 60),
        rate_limiter_short_code: RateLimiter::new(10, 60),
        rate_limiter_pair: RateLimiter::new(8, 60),
        rate_limiter_login: RateLimiter::new(5, 60),
    });

    let app = Router::new()
        .nest(
            "/api/admin",
            Router::new()
                .route("/pending-count", get(admin::handle_admin_pending_count))
                .route("/notifications/ack", post(admin::handle_admin_notifications_ack))
                .route_layer(from_fn_with_state(state.clone(), auth::admin_auth_middleware)),
        )
        .route("/api/scan/pending-count", get(scan::handle_scan_pending_count))
        .route("/api/scan/notifications/ack", post(scan::handle_scan_notifications_ack))
        .with_state(state);

    let admin_tok = crypto::encode_admin_session(
        &cfg.qr_key,
        &crypto::AdminSession {
            user_id: admin_id,
            role: "admin".to_string(),
            display_name: "Admin Ack".to_string(),
            session_version: 1,
        },
        Utc::now().timestamp() + 900,
    );

    // Admin: sebelum ack perangkat baru -> unread mengandung device_id
    let res_before = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/admin/pending-count")
                .header(header::COOKIE, format!("admin_sess={}", admin_tok))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(res_before.status(), StatusCode::OK);
    let body_before: serde_json::Value =
        serde_json::from_slice(&axum::body::to_bytes(res_before.into_body(), usize::MAX).await?)?;
    let before_devs = body_before["new_master_devices"].as_i64().unwrap();
    assert!(before_devs >= 1);

    // Admin: ack perangkat baru (idempoten 2x)
    let dev_ref = device_id.to_string();
    for _ in 0..2 {
        let r = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/admin/notifications/ack")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::COOKIE, format!("admin_sess={}", admin_tok))
                    .body(Body::from(
                        serde_json::json!({ "notifType": "new_device", "refId": dev_ref }).to_string(),
                    ))?,
            )
            .await?;
        assert_eq!(r.status(), StatusCode::OK);
    }
    assert!(db::is_acknowledged(&pool, "admin_it", "new_device", &dev_ref).await?);

    // Admin: setelah ack -> count berkurang 1, item TETAP ada dengan acked=true
    let res_after = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/admin/pending-count")
                .header(header::COOKIE, format!("admin_sess={}", admin_tok))
                .body(Body::empty())?,
        )
        .await?;
    let body_after: serde_json::Value =
        serde_json::from_slice(&axum::body::to_bytes(res_after.into_body(), usize::MAX).await?)?;
    assert_eq!(body_after["new_master_devices"].as_i64().unwrap(), before_devs - 1);
    let dev_item = body_after["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["notifType"] == "new_device" && i["refId"] == dev_ref)
        .expect("item perangkat baru harus tetap tampil di riwayat");
    assert_eq!(dev_item["acked"].as_bool(), Some(true));

    // Kasir: tidak boleh ack bank_rejected milik stan lain (403)
    let tenant_tok = crypto::encode_tenant_session(
        &cfg.qr_key,
        &crypto::TenantSession {
            tenant_id,
            version: 1,
        },
        Utc::now().timestamp() + 900,
    );
    let r_forbid = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/scan/notifications/ack")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, format!("tenant_sess={}", tenant_tok))
                .body(Body::from(
                    serde_json::json!({
                        "notifType": "bank_rejected",
                        "refId": format!("{}:12345", other_tenant_id),
                    })
                    .to_string(),
                ))?,
        )
        .await?;
    assert_eq!(r_forbid.status(), StatusCode::FORBIDDEN);

    // Kasir: ack bank_rejected milik sendiri -> unread jadi 0, riwayat tetap ada dengan acked=true
    let r_k_before = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/scan/pending-count")
                .header(header::COOKIE, format!("tenant_sess={}", tenant_tok))
                .body(Body::empty())?,
        )
        .await?;
    let kb: serde_json::Value =
        serde_json::from_slice(&axum::body::to_bytes(r_k_before.into_body(), usize::MAX).await?)?;
    assert_eq!(kb["bank_change_rejected"].as_i64(), Some(1));
    let bank_ref = kb["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["notifType"] == "bank_rejected")
        .unwrap()["refId"]
        .as_str()
        .unwrap()
        .to_string();

    let r_k_ack = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/scan/notifications/ack")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, format!("tenant_sess={}", tenant_tok))
                .body(Body::from(
                    serde_json::json!({ "notifType": "bank_rejected", "refId": bank_ref }).to_string(),
                ))?,
        )
        .await?;
    assert_eq!(r_k_ack.status(), StatusCode::OK);

    let r_k_after = app
        .oneshot(
            Request::builder()
                .uri("/api/scan/pending-count")
                .header(header::COOKIE, format!("tenant_sess={}", tenant_tok))
                .body(Body::empty())?,
        )
        .await?;
    let ka: serde_json::Value =
        serde_json::from_slice(&axum::body::to_bytes(r_k_after.into_body(), usize::MAX).await?)?;
    assert_eq!(ka["bank_change_rejected"].as_i64(), Some(0));
    let bank_item = ka["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["notifType"] == "bank_rejected" && i["refId"] == bank_ref)
        .expect("item bank_rejected harus tetap tampil di riwayat");
    assert_eq!(bank_item["acked"].as_bool(), Some(true));

    let _ = sqlx::query("DELETE FROM notification_ack WHERE ref_id IN ($1, $2)")
        .bind(&dev_ref)
        .bind(&bank_ref)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM master_devices WHERE id = $1").bind(device_id).execute(&pool).await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id IN ($1, $2)")
        .bind(tenant_id)
        .bind(other_tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1").bind(admin_id).execute(&pool).await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_finance_pending_count_splits_pending_and_expired(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::routing::get;
    use voucher_kantin_backend::routes::finance;

    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let state = test_app_state(pool.clone(), cfg);
    let app = axum::Router::new()
        .route(
            "/api/finance/pending-count",
            get(finance::handle_finance_pending_count),
        )
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = reqwest::Client::new();

    let before: serde_json::Value = client
        .get(format!("http://{}/api/finance/pending-count", addr))
        .send()
        .await?
        .json()
        .await?;
    let b_bank = before["tenants_with_pending_bank"].as_i64().unwrap_or(-1);
    let b_pending = before["payouts_pending"].as_i64().unwrap_or(-1);
    let b_expired = before["payouts_expired_pending"].as_i64().unwrap_or(-1);
    assert!(b_bank >= 0 && b_pending >= 0 && b_expired >= 0);

    let fin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', 'Fin Pending Test', true) RETURNING id",
    )
    .bind(format!("fin_pc_{}", uid))
    .fetch_one(&pool)
    .await?;
    let t1: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, owner_name, is_active, bank_change_pending) VALUES ($1, 'O1', true, true) RETURNING id",
    )
    .bind(format!("Stan Fin Fresh {}", uid))
    .fetch_one(&pool)
    .await?;
    let t2: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, owner_name, is_active, bank_change_pending) VALUES ($1, 'O2', true, false) RETURNING id",
    )
    .bind(format!("Stan Fin Expired {}", uid))
    .fetch_one(&pool)
    .await?;
    let p_fresh: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (tenant_id, amount, status, created_by, created_at) VALUES ($1, 10000, 'pending'::payout_status, $2, now()) RETURNING id",
    )
    .bind(t1)
    .bind(fin_id)
    .fetch_one(&pool)
    .await?;
    let p_exp: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (tenant_id, amount, status, created_by, created_at) VALUES ($1, 15000, 'pending'::payout_status, $2, now() - interval '20 minutes') RETURNING id",
    )
    .bind(t2)
    .bind(fin_id)
    .fetch_one(&pool)
    .await?;

    let after: serde_json::Value = client
        .get(format!("http://{}/api/finance/pending-count", addr))
        .send()
        .await?
        .json()
        .await?;
    assert_eq!(after["tenants_with_pending_bank"].as_i64().unwrap(), b_bank + 1);
    assert_eq!(after["payouts_pending"].as_i64().unwrap(), b_pending + 1);
    assert_eq!(after["payouts_expired_pending"].as_i64().unwrap(), b_expired + 1);

    srv.abort();
    let _ = sqlx::query("DELETE FROM payouts WHERE id IN ($1, $2)")
        .bind(p_fresh)
        .bind(p_exp)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id IN ($1, $2)")
        .bind(t1)
        .bind(t2)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1").bind(fin_id).execute(&pool).await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_cleanup_demo_names_migration_replaces_and_is_idempotent(
) -> Result<(), Box<dyn std::error::Error>> {
    use voucher_kantin_backend::db;

    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let s1: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active, auto_issue) VALUES ($1, 'Peserta Riwayat Demo 1', $2, 'Unit Demo UPITRA', false, false) RETURNING id",
    )
    .bind(format!("CLN-1-{}", uid))
    .bind(format!("cln1.{}@upitra.test", uid))
    .fetch_one(&pool)
    .await?;
    let s2: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active, auto_issue) VALUES ($1, 'Peserta Riwayat Demo 2', $2, 'Unit Demo UPITRA', false, false) RETURNING id",
    )
    .bind(format!("CLN-2-{}", uid))
    .bind(format!("cln2.{}@upitra.test", uid))
    .fetch_one(&pool)
    .await?;

    // Jalankan 2x untuk verifikasi idempotent
    db::ensure_cleanup_demo_names_migration(&pool).await?;
    db::ensure_cleanup_demo_names_migration(&pool).await?;

    let (n1, u1): (String, String) =
        sqlx::query_as("SELECT name, unit FROM staff WHERE id = $1")
            .bind(s1)
            .fetch_one(&pool)
            .await?;
    let (n2, u2): (String, String) =
        sqlx::query_as("SELECT name, unit FROM staff WHERE id = $1")
            .bind(s2)
            .fetch_one(&pool)
            .await?;

    assert_eq!(n1, "Ahmad Rizki");
    assert_eq!(u1, "Fakultas Teknik");
    assert_eq!(n2, "Siti Nurhaliza");
    assert_eq!(u2, "Fakultas Ekonomi");

    let _ = sqlx::query("DELETE FROM staff WHERE id IN ($1, $2)")
        .bind(s1)
        .bind(s2)
        .execute(&pool)
        .await;
    Ok(())
}

/// Helper kecil untuk menyisipkan voucher uji pada tanggal bisnis tertentu.
async fn insert_test_voucher(
    pool: &PgPool,
    staff_id: i64,
    tenant_id: Option<i64>,
    scanned_by_user_id: Option<i64>,
    voucher_date: NaiveDate,
    amount: i32,
    status: &str,
    settlement_id: Option<i64>,
    tag: &str,
) -> Result<i64, sqlx::Error> {
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let valid_from = voucher_date
        .and_hms_opt(10, 0, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap()
        .with_timezone(&Utc);
    let valid_until = voucher_date
        .and_hms_opt(16, 0, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap()
        .with_timezone(&Utc);
    let used_at = if status == "used" {
        Some(valid_from + chrono::Duration::minutes(30))
    } else {
        None
    };

    let token_hash = format!("TH-{}", tag).into_bytes();
    let short_code_hash = format!("SH-{}", tag).into_bytes();

    sqlx::query_scalar(
        r#"
        INSERT INTO vouchers (
            staff_id, voucher_date, amount, token_hash, short_code_hash,
            short_code, qr_payload, valid_from, valid_until, status,
            used_at, used_by_tenant_id, scanned_by_user_id, settlement_id
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10::voucher_status, $11, $12, $13, $14)
        RETURNING id
        "#,
    )
    .bind(staff_id)
    .bind(voucher_date)
    .bind(amount)
    .bind(token_hash)
    .bind(short_code_hash)
    .bind(format!("U{}", tag))
    .bind(format!("QR-{}", tag))
    .bind(valid_from)
    .bind(valid_until)
    .bind(status)
    .bind(used_at)
    .bind(tenant_id)
    .bind(scanned_by_user_id)
    .bind(settlement_id)
    .fetch_one(pool)
    .await
}

async fn insert_test_finance_user(pool: &PgPool, tag: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO users (username, password_hash, role, display_name, is_active) VALUES ($1, 'dummy-hash', 'finance'::user_role, 'Finance Uji', true) RETURNING id",
    )
    .bind(format!("fin.unpaid.{}", tag))
    .fetch_one(pool)
    .await
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_unpaid_summary_includes_today_older_than_31_days_and_sorts_oldest_first(
) -> Result<(), Box<dyn std::error::Error>> {
    use voucher_kantin_backend::routes::finance::load_all_unpaid_summary;

    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = Utc::now().with_timezone(&wib).date_naive();
    let d_old = today - chrono::Duration::days(40);
    let d_ready = today - chrono::Duration::days(5);

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, is_active) VALUES ($1, 'Lt 1', 'Owner', true) RETURNING id",
    )
    .bind(format!("T-Unpaid-Sort-{}", uid))
    .fetch_one(&pool)
    .await?;

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active, auto_issue) VALUES ($1, 'Staf Unpaid', $2, 'Unit Uji', true, false) RETURNING id",
    )
    .bind(format!("US-{}", uid))
    .bind(format!("us.{}@upitra.test", uid))
    .fetch_one(&pool)
    .await?;

    let s_ready_id: i64 = sqlx::query_scalar(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id, closed_at) VALUES ($1, $2, 1, 7000, 'ready'::settlement_status, NULL, now()) RETURNING id",
    )
    .bind(tenant_id)
    .bind(d_ready)
    .fetch_one(&pool)
    .await?;

    let scanner_id = insert_test_finance_user(&pool, &format!("sort-{}", uid)).await?;

    let v_old = insert_test_voucher(&pool, staff_id, Some(tenant_id), Some(scanner_id), d_old, 5000, "used", None, &format!("A{}", uid)).await?;
    let v_ready = insert_test_voucher(&pool, staff_id, Some(tenant_id), Some(scanner_id), d_ready, 7000, "used", Some(s_ready_id), &format!("B{}", uid)).await?;
    let v_today = insert_test_voucher(&pool, staff_id, Some(tenant_id), Some(scanner_id), today, 6000, "used", None, &format!("C{}", uid)).await?;
    // Voucher non-used tidak boleh ikut
    let v_void = insert_test_voucher(&pool, staff_id, Some(tenant_id), Some(scanner_id), today - chrono::Duration::days(1), 5000, "void", None, &format!("D{}", uid)).await?;
    let v_exp = insert_test_voucher(&pool, staff_id, None, None, today - chrono::Duration::days(2), 5000, "expired", None, &format!("E{}", uid)).await?;
    let v_iss = insert_test_voucher(&pool, staff_id, None, None, today - chrono::Duration::days(3), 5000, "issued", None, &format!("F{}", uid)).await?;

    let res = load_all_unpaid_summary(&pool, Some(tenant_id)).await?;
    assert_eq!(res.total_amount, 18000);
    assert_eq!(res.total_count, 3);
    assert_eq!(res.pending_amount, 0);
    assert_eq!(res.pending_count, 0);
    let dates: Vec<NaiveDate> = res.items.iter().map(|i| i.business_date).collect();
    assert_eq!(dates, vec![d_old, d_ready, today]);

    let _ = sqlx::query("DELETE FROM vouchers WHERE id = ANY($1)")
        .bind(vec![v_old, v_ready, v_today, v_void, v_exp, v_iss])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE id = $1").bind(s_ready_id).execute(&pool).await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1").bind(scanner_id).execute(&pool).await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1").bind(staff_id).execute(&pool).await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1").bind(tenant_id).execute(&pool).await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_unpaid_summary_excludes_pending_and_paid_with_adjustment_no_double_count(
) -> Result<(), Box<dyn std::error::Error>> {
    use voucher_kantin_backend::routes::finance::load_all_unpaid_summary;

    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = Utc::now().with_timezone(&wib).date_naive();
    let d_unpaid = today - chrono::Duration::days(3);
    let d_pending = today - chrono::Duration::days(2);
    let d_paid = today - chrono::Duration::days(1);

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, is_active) VALUES ($1, 'Lt 1', 'Owner', true) RETURNING id",
    )
    .bind(format!("T-Unpaid-Pend-{}", uid))
    .fetch_one(&pool)
    .await?;

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active, auto_issue) VALUES ($1, 'Staf Pend', $2, 'Unit Uji', true, false) RETURNING id",
    )
    .bind(format!("UP-{}", uid))
    .bind(format!("up.{}@upitra.test", uid))
    .fetch_one(&pool)
    .await?;

    let fin_id = insert_test_finance_user(&pool, &format!("pend-{}", uid)).await?;

    let p_pending: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (tenant_id, amount, status, created_by) VALUES ($1, 8000, 'pending'::payout_status, $2) RETURNING id",
    )
    .bind(tenant_id)
    .bind(fin_id)
    .fetch_one(&pool)
    .await?;
    let p_paid: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (tenant_id, amount, adjustment_amount, adjustment_note, status, receipt_no, confirmed_at, created_by) VALUES ($1, 10000, -2000, 'Potongan uji', 'transferred'::payout_status, $2, now(), $3) RETURNING id",
    )
    .bind(tenant_id)
    .bind(format!("KW-TEST-{}", uid))
    .bind(fin_id)
    .fetch_one(&pool)
    .await?;

    let s_pending: i64 = sqlx::query_scalar(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id, closed_at) VALUES ($1, $2, 1, 8000, 'ready'::settlement_status, $3, now()) RETURNING id",
    )
    .bind(tenant_id)
    .bind(d_pending)
    .bind(p_pending)
    .fetch_one(&pool)
    .await?;
    let s_paid: i64 = sqlx::query_scalar(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id, closed_at) VALUES ($1, $2, 1, 10000, 'paid'::settlement_status, $3, now()) RETURNING id",
    )
    .bind(tenant_id)
    .bind(d_paid)
    .bind(p_paid)
    .fetch_one(&pool)
    .await?;

    let v_unpaid = insert_test_voucher(&pool, staff_id, Some(tenant_id), Some(fin_id), d_unpaid, 5000, "used", None, &format!("PA{}", uid)).await?;
    let v_pending = insert_test_voucher(&pool, staff_id, Some(tenant_id), Some(fin_id), d_pending, 8000, "used", Some(s_pending), &format!("PB{}", uid)).await?;
    let v_paid = insert_test_voucher(&pool, staff_id, Some(tenant_id), Some(fin_id), d_paid, 10000, "used", Some(s_paid), &format!("PC{}", uid)).await?;

    let res = load_all_unpaid_summary(&pool, Some(tenant_id)).await?;
    assert_eq!(res.total_amount, 5000);
    assert_eq!(res.total_count, 1);
    assert_eq!(res.items.len(), 1);
    assert_eq!(res.items[0].business_date, d_unpaid);
    assert_eq!(res.pending_amount, 8000);
    assert_eq!(res.pending_count, 1);

    let _ = sqlx::query("DELETE FROM vouchers WHERE id = ANY($1)")
        .bind(vec![v_unpaid, v_pending, v_paid])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE id = ANY($1)")
        .bind(vec![s_pending, s_paid])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE id = ANY($1)")
        .bind(vec![p_pending, p_paid])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1").bind(fin_id).execute(&pool).await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1").bind(staff_id).execute(&pool).await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1").bind(tenant_id).execute(&pool).await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_unpaid_summary_includes_disputed_and_cancelled_released_settlements(
) -> Result<(), Box<dyn std::error::Error>> {
    use voucher_kantin_backend::routes::finance::load_all_unpaid_summary;

    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = Utc::now().with_timezone(&wib).date_naive();
    let d_disp = today - chrono::Duration::days(4);
    let d_canc = today - chrono::Duration::days(2);

    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, is_active) VALUES ($1, 'Lt 1', 'Owner', true) RETURNING id",
    )
    .bind(format!("T-Unpaid-Disp-{}", uid))
    .fetch_one(&pool)
    .await?;

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active, auto_issue) VALUES ($1, 'Staf Disp', $2, 'Unit Uji', true, false) RETURNING id",
    )
    .bind(format!("UD-{}", uid))
    .bind(format!("ud.{}@upitra.test", uid))
    .fetch_one(&pool)
    .await?;

    let fin_id = insert_test_finance_user(&pool, &format!("disp-{}", uid)).await?;

    // Payout disputed & cancelled: settlement dilepas (payout_id = NULL, status = 'ready')
    let p_disp: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (tenant_id, amount, status, dispute_reason, created_by) VALUES ($1, 5000, 'disputed'::payout_status, 'Nominal beda', $2) RETURNING id",
    )
    .bind(tenant_id)
    .bind(fin_id)
    .fetch_one(&pool)
    .await?;
    let p_canc: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (tenant_id, amount, status, cancelled_reason, created_by) VALUES ($1, 6000, 'cancelled'::payout_status, 'Dibatalkan', $2) RETURNING id",
    )
    .bind(tenant_id)
    .bind(fin_id)
    .fetch_one(&pool)
    .await?;

    let s_disp: i64 = sqlx::query_scalar(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id, closed_at) VALUES ($1, $2, 1, 5000, 'ready'::settlement_status, NULL, now()) RETURNING id",
    )
    .bind(tenant_id)
    .bind(d_disp)
    .fetch_one(&pool)
    .await?;
    let s_canc: i64 = sqlx::query_scalar(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id, closed_at) VALUES ($1, $2, 1, 6000, 'ready'::settlement_status, NULL, now()) RETURNING id",
    )
    .bind(tenant_id)
    .bind(d_canc)
    .fetch_one(&pool)
    .await?;

    let v_disp = insert_test_voucher(&pool, staff_id, Some(tenant_id), Some(fin_id), d_disp, 5000, "used", Some(s_disp), &format!("DA{}", uid)).await?;
    let v_canc = insert_test_voucher(&pool, staff_id, Some(tenant_id), Some(fin_id), d_canc, 6000, "used", Some(s_canc), &format!("DB{}", uid)).await?;

    let res = load_all_unpaid_summary(&pool, Some(tenant_id)).await?;
    assert_eq!(res.total_amount, 11000);
    assert_eq!(res.total_count, 2);
    assert_eq!(res.pending_amount, 0);
    let dates: Vec<NaiveDate> = res.items.iter().map(|i| i.business_date).collect();
    assert_eq!(dates, vec![d_disp, d_canc]);

    let _ = sqlx::query("DELETE FROM vouchers WHERE id = ANY($1)")
        .bind(vec![v_disp, v_canc])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE id = ANY($1)")
        .bind(vec![s_disp, s_canc])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE id = ANY($1)")
        .bind(vec![p_disp, p_canc])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1").bind(fin_id).execute(&pool).await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = $1").bind(staff_id).execute(&pool).await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1").bind(tenant_id).execute(&pool).await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_unpaid_summary_tenant_isolation_and_matches_breakdown_per_date(
) -> Result<(), Box<dyn std::error::Error>> {
    use voucher_kantin_backend::routes::finance::load_all_unpaid_summary;

    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = Utc::now().with_timezone(&wib).date_naive();
    let d1 = today - chrono::Duration::days(10);
    let d2 = today - chrono::Duration::days(1);

    let t1: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, is_active) VALUES ($1, 'Lt 1', 'Owner 1', true) RETURNING id",
    )
    .bind(format!("T-Iso-1-{}", uid))
    .fetch_one(&pool)
    .await?;
    let t2: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, is_active) VALUES ($1, 'Lt 1', 'Owner 2', false) RETURNING id",
    )
    .bind(format!("T-Iso-2-{}", uid))
    .fetch_one(&pool)
    .await?;

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active, auto_issue) VALUES ($1, 'Staf Iso 1', $2, 'Unit Uji', true, false) RETURNING id",
    )
    .bind(format!("UI1-{}", uid))
    .bind(format!("ui1.{}@upitra.test", uid))
    .fetch_one(&pool)
    .await?;
    let staff_id_2: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active, auto_issue) VALUES ($1, 'Staf Iso 2', $2, 'Unit Uji', true, false) RETURNING id",
    )
    .bind(format!("UI2-{}", uid))
    .bind(format!("ui2.{}@upitra.test", uid))
    .fetch_one(&pool)
    .await?;

    let fin_id = insert_test_finance_user(&pool, &format!("iso-{}", uid)).await?;

    // t1: d1 unpaid (5000), d2 pending (7000)
    let p_t1_pend: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (tenant_id, amount, status, created_by) VALUES ($1, 7000, 'pending'::payout_status, $2) RETURNING id",
    )
    .bind(t1)
    .bind(fin_id)
    .fetch_one(&pool)
    .await?;
    let s_t1_d2: i64 = sqlx::query_scalar(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id, closed_at) VALUES ($1, $2, 1, 7000, 'ready'::settlement_status, $3, now()) RETURNING id",
    )
    .bind(t1)
    .bind(d2)
    .bind(p_t1_pend)
    .fetch_one(&pool)
    .await?;

    // t2 (nonaktif): d1 paid (10000), d2 unpaid (9000)
    let p_t2_paid: i64 = sqlx::query_scalar(
        "INSERT INTO payouts (tenant_id, amount, status, receipt_no, confirmed_at, created_by) VALUES ($1, 10000, 'transferred'::payout_status, $2, now(), $3) RETURNING id",
    )
    .bind(t2)
    .bind(format!("KW-ISO-{}", uid))
    .bind(fin_id)
    .fetch_one(&pool)
    .await?;
    let s_t2_d1: i64 = sqlx::query_scalar(
        "INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id, closed_at) VALUES ($1, $2, 1, 10000, 'paid'::settlement_status, $3, now()) RETURNING id",
    )
    .bind(t2)
    .bind(d1)
    .bind(p_t2_paid)
    .fetch_one(&pool)
    .await?;

    let v1 = insert_test_voucher(&pool, staff_id, Some(t1), Some(fin_id), d1, 5000, "used", None, &format!("IA{}", uid)).await?;
    let v2 = insert_test_voucher(&pool, staff_id, Some(t1), Some(fin_id), d2, 7000, "used", Some(s_t1_d2), &format!("IB{}", uid)).await?;
    let v3 = insert_test_voucher(&pool, staff_id_2, Some(t2), Some(fin_id), d1, 10000, "used", Some(s_t2_d1), &format!("IC{}", uid)).await?;
    let v4 = insert_test_voucher(&pool, staff_id_2, Some(t2), Some(fin_id), d2, 9000, "used", None, &format!("ID{}", uid)).await?;

    // Isolasi per stan: t1 hanya melihat milik t1 (bukan t2)
    let t1_res = load_all_unpaid_summary(&pool, Some(t1)).await?;
    assert_eq!(t1_res.total_amount, 5000);
    assert_eq!(t1_res.total_count, 1);
    assert_eq!(t1_res.pending_amount, 7000);
    assert_eq!(t1_res.pending_count, 1);
    assert!(t1_res.items.iter().all(|i| i.tenant_id == t1));

    // Stan nonaktif (t2) tetap tercatat tunggakannya
    let t2_res = load_all_unpaid_summary(&pool, Some(t2)).await?;
    assert_eq!(t2_res.total_amount, 9000);
    assert_eq!(t2_res.total_count, 1);
    assert_eq!(t2_res.pending_amount, 0);

    // Cocokkan dengan definisi ready_amount / unclaimed per tanggal di tenant-breakdown
    let all_res = load_all_unpaid_summary(&pool, None).await?;
    let breakdown_sum: i64 = sqlx::query_scalar(
        r#"
        SELECT COALESCE(SUM(v.amount), 0)::bigint
        FROM vouchers v
        LEFT JOIN settlements s
            ON s.id = v.settlement_id
            OR (v.settlement_id IS NULL AND s.tenant_id = v.used_by_tenant_id AND s.business_date = v.voucher_date)
        WHERE v.status = 'used'
          AND v.used_by_tenant_id IS NOT NULL
          AND (
              s.id IS NULL
              OR (s.status = 'ready'::settlement_status AND s.payout_id IS NULL)
          )
        "#,
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(all_res.total_amount, breakdown_sum);

    let _ = sqlx::query("DELETE FROM vouchers WHERE id = ANY($1)")
        .bind(vec![v1, v2, v3, v4])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM settlements WHERE id = ANY($1)")
        .bind(vec![s_t1_d2, s_t2_d1])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM payouts WHERE id = ANY($1)")
        .bind(vec![p_t1_pend, p_t2_paid])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1").bind(fin_id).execute(&pool).await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = ANY($1)").bind(vec![staff_id, staff_id_2]).execute(&pool).await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = ANY($1)")
        .bind(vec![t1, t2])
        .execute(&pool)
        .await;
    Ok(())
}

async fn role_sep_test_state(
    pool: &PgPool,
    cfg: &Config,
) -> Arc<voucher_kantin_backend::AppState> {
    use voucher_kantin_backend::rate_limit::RateLimiter;
    use voucher_kantin_backend::AppState;

    Arc::new(AppState {
        pool: pool.clone(),
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(8, 60),
        rate_limiter_short_code: RateLimiter::new(10, 60),
        rate_limiter_pair: RateLimiter::new(8, 60),
        rate_limiter_login: RateLimiter::new(5, 60),
    })
}

fn role_sep_session_token(cfg: &Config, user_id: i64, role: &str, name: &str) -> String {
    crypto::encode_admin_session(
        &cfg.qr_key,
        &crypto::AdminSession {
            user_id,
            role: role.to_string(),
            display_name: name.to_string(),
            session_version: 1,
        },
        Utc::now().timestamp() + 900,
    )
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_verify_bank_rejects_admin_and_allows_finance_with_audit(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::body::Body;
    use axum::extract::{Path, State};
    use axum::http::{header, Method, Request, StatusCode};
    use axum::middleware::from_fn_with_state;
    use axum::routing::post;
    use axum::Router;
    use axum_extra::extract::cookie::{Cookie, CookieJar};
    use tower::ServiceExt;
    use voucher_kantin_backend::routes::{auth, finance};

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    let uid = unique_id();

    let admin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', 'Admin Bank Ver', true) RETURNING id",
    )
    .bind(format!("adm_vbank_{}", uid))
    .fetch_one(&pool)
    .await?;
    let fin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', 'Finance Bank Ver', true) RETURNING id",
    )
    .bind(format!("fin_vbank_{}", uid))
    .fetch_one(&pool)
    .await?;
    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active, bank_change_pending) VALUES ($1, 'Stan V', 'Pemilik V', 'BNI', '99887766', true, true) RETURNING id",
    )
    .bind(format!("Stan Verify {}", uid))
    .fetch_one(&pool)
    .await?;

    let state = role_sep_test_state(&pool, &cfg).await;
    let app = Router::new()
        .route(
            "/api/finance/tenants/:id/verify-bank",
            post(finance::handle_finance_verify_bank),
        )
        .route_layer(from_fn_with_state(
            state.clone(),
            auth::strict_finance_auth_middleware,
        ))
        .with_state(state.clone());

    let tok_adm = role_sep_session_token(&cfg, admin_id, "admin", "Admin Bank Ver");
    let tok_fin = role_sep_session_token(&cfg, fin_id, "finance", "Finance Bank Ver");

    // 1. Tanpa sesi -> 401
    let r_unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/finance/tenants/{}/verify-bank", tenant_id))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(r_unauth.status(), StatusCode::UNAUTHORIZED);

    // 2. Admin melalui middleware -> 403
    let r_adm = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/finance/tenants/{}/verify-bank", tenant_id))
                .header(header::COOKIE, format!("admin_sess={}", tok_adm))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(r_adm.status(), StatusCode::FORBIDDEN);

    // 3. Admin memanggil handler langsung (defense-in-depth) -> 403
    let direct_jar = CookieJar::new().add(Cookie::new("admin_sess", tok_adm));
    let direct_res = finance::handle_finance_verify_bank(
        State(state),
        direct_jar,
        axum::http::HeaderMap::new(),
        None,
        Path(tenant_id),
    )
    .await;
    assert_eq!(direct_res.unwrap_err().0, StatusCode::FORBIDDEN);

    let still_pending: bool =
        sqlx::query_scalar("SELECT bank_change_pending FROM tenants WHERE id = $1")
            .bind(tenant_id)
            .fetch_one(&pool)
            .await?;
    assert!(still_pending);

    // 4. Finance berhasil -> 200, status berubah, audit tercatat
    let r_fin = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/finance/tenants/{}/verify-bank", tenant_id))
                .header(header::COOKIE, format!("finance_sess={}", tok_fin))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(r_fin.status(), StatusCode::OK);
    let body: serde_json::Value =
        serde_json::from_slice(&axum::body::to_bytes(r_fin.into_body(), usize::MAX).await?)?;
    assert_eq!(body["ok"], true);
    assert_eq!(body["tenantId"], tenant_id);
    assert_eq!(body["verified"], true);

    let pending_after: bool =
        sqlx::query_scalar("SELECT bank_change_pending FROM tenants WHERE id = $1")
            .bind(tenant_id)
            .fetch_one(&pool)
            .await?;
    assert!(!pending_after);

    let audit_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE user_id = $1 AND action = 'TENANT_BANK_VERIFIED' AND (detail->>'tenant_id')::bigint = $2",
    )
    .bind(fin_id)
    .bind(tenant_id)
    .fetch_one(&pool)
    .await?;
    assert_eq!(audit_count, 1);

    let _ = sqlx::query("DELETE FROM audit_log WHERE user_id IN ($1, $2)")
        .bind(admin_id)
        .bind(fin_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id IN ($1, $2)")
        .bind(admin_id)
        .bind(fin_id)
        .execute(&pool)
        .await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_reject_bank_rejects_admin_and_allows_finance_with_audit(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::body::Body;
    use axum::extract::{Path, State};
    use axum::http::{header, Method, Request, StatusCode};
    use axum::middleware::from_fn_with_state;
    use axum::routing::post;
    use axum::Router;
    use axum_extra::extract::cookie::{Cookie, CookieJar};
    use tower::ServiceExt;
    use voucher_kantin_backend::routes::{auth, finance};

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    let uid = unique_id();

    let admin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', 'Admin Bank Rej', true) RETURNING id",
    )
    .bind(format!("adm_rbank_{}", uid))
    .fetch_one(&pool)
    .await?;
    let fin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', 'Finance Bank Rej', true) RETURNING id",
    )
    .bind(format!("fin_rbank_{}", uid))
    .fetch_one(&pool)
    .await?;
    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active, bank_change_pending) VALUES ($1, 'Stan R', 'Pemilik R', 'BRI', '11220099', true, true) RETURNING id",
    )
    .bind(format!("Stan Reject {}", uid))
    .fetch_one(&pool)
    .await?;

    let state = role_sep_test_state(&pool, &cfg).await;
    let app = Router::new()
        .route(
            "/api/finance/tenants/:id/reject-bank",
            post(finance::handle_finance_reject_bank),
        )
        .route_layer(from_fn_with_state(
            state.clone(),
            auth::strict_finance_auth_middleware,
        ))
        .with_state(state.clone());

    let tok_adm = role_sep_session_token(&cfg, admin_id, "admin", "Admin Bank Rej");
    let tok_fin = role_sep_session_token(&cfg, fin_id, "finance", "Finance Bank Rej");

    // 1. Tanpa sesi -> 401
    let r_unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/finance/tenants/{}/reject-bank", tenant_id))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(r_unauth.status(), StatusCode::UNAUTHORIZED);

    // 2. Admin melalui middleware -> 403
    let r_adm = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/finance/tenants/{}/reject-bank", tenant_id))
                .header(header::COOKIE, format!("admin_sess={}", tok_adm))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(r_adm.status(), StatusCode::FORBIDDEN);

    // 3. Admin memanggil handler langsung -> 403
    let direct_jar = CookieJar::new().add(Cookie::new("admin_sess", tok_adm));
    let direct_res = finance::handle_finance_reject_bank(
        State(state),
        direct_jar,
        axum::http::HeaderMap::new(),
        None,
        Path(tenant_id),
    )
    .await;
    assert_eq!(direct_res.unwrap_err().0, StatusCode::FORBIDDEN);

    let still_pending: bool =
        sqlx::query_scalar("SELECT bank_change_pending FROM tenants WHERE id = $1")
            .bind(tenant_id)
            .fetch_one(&pool)
            .await?;
    assert!(still_pending);

    // 4. Finance berhasil -> 200, status berubah, rejected_at terisi, audit tercatat
    let r_fin = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/finance/tenants/{}/reject-bank", tenant_id))
                .header(header::COOKIE, format!("finance_sess={}", tok_fin))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(r_fin.status(), StatusCode::OK);
    let body: serde_json::Value =
        serde_json::from_slice(&axum::body::to_bytes(r_fin.into_body(), usize::MAX).await?)?;
    assert_eq!(body["ok"], true);
    assert_eq!(body["rejected"], true);

    let (pending_after, rejected_set): (bool, bool) = sqlx::query_as(
        "SELECT bank_change_pending, (bank_change_rejected_at IS NOT NULL) FROM tenants WHERE id = $1",
    )
    .bind(tenant_id)
    .fetch_one(&pool)
    .await?;
    assert!(!pending_after);
    assert!(rejected_set);

    let audit_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE user_id = $1 AND action = 'TENANT_BANK_REJECTED' AND (detail->>'tenant_id')::bigint = $2",
    )
    .bind(fin_id)
    .bind(tenant_id)
    .fetch_one(&pool)
    .await?;
    assert_eq!(audit_count, 1);

    let _ = sqlx::query("DELETE FROM audit_log WHERE user_id IN ($1, $2)")
        .bind(admin_id)
        .bind(fin_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id IN ($1, $2)")
        .bind(admin_id)
        .bind(fin_id)
        .execute(&pool)
        .await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_verify_and_reject_bank_rollback_when_audit_log_fails(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let suffix = uid.unsigned_abs();
    let fn_name = format!("tmp_fail_bank_audit_{}", suffix);
    let trg_name = format!("tmp_trg_fail_bank_audit_{}", suffix);

    let fin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', 'Finance Rollback', true) RETURNING id",
    )
    .bind(format!("fin_rb_{}", uid))
    .fetch_one(&pool)
    .await?;
    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active, bank_change_pending) VALUES ($1, 'Stan RB', 'Pemilik RB', 'BCA', '55443322', true, true) RETURNING id",
    )
    .bind(format!("Stan Rollback {}", uid))
    .fetch_one(&pool)
    .await?;

    let create_fn_sql = format!(
        "CREATE OR REPLACE FUNCTION {}() RETURNS trigger AS $$ BEGIN IF NEW.user_id = {} AND NEW.action IN ('TENANT_BANK_VERIFIED', 'TENANT_BANK_REJECTED') THEN RAISE EXCEPTION 'simulated audit failure'; END IF; RETURN NEW; END; $$ LANGUAGE plpgsql;",
        fn_name, fin_id
    );
    let create_trg_sql = format!(
        "CREATE TRIGGER {} BEFORE INSERT ON audit_log FOR EACH ROW EXECUTE FUNCTION {}();",
        trg_name, fn_name
    );

    let inner_res: Result<(), Box<dyn std::error::Error>> = async {
        sqlx::query(&create_fn_sql).execute(&pool).await?;
        sqlx::query(&create_trg_sql).execute(&pool).await?;

        let verify_res = db::verify_tenant_bank_change_with_audit(
            &pool,
            tenant_id,
            fin_id,
            "Finance Rollback",
            "127.0.0.1",
        )
        .await;
        if verify_res.is_ok() {
            return Err("verify_tenant_bank_change_with_audit harus gagal saat audit gagal".into());
        }

        let (pending_after_v, rej_after_v): (bool, bool) = sqlx::query_as(
            "SELECT bank_change_pending, (bank_change_rejected_at IS NOT NULL) FROM tenants WHERE id = $1",
        )
        .bind(tenant_id)
        .fetch_one(&pool)
        .await?;
        if !pending_after_v || rej_after_v {
            return Err("Perubahan verify-bank tidak ter-rollback saat audit gagal".into());
        }

        let reject_res = db::reject_tenant_bank_change_with_audit(
            &pool,
            tenant_id,
            fin_id,
            "Finance Rollback",
            "127.0.0.1",
        )
        .await;
        if reject_res.is_ok() {
            return Err("reject_tenant_bank_change_with_audit harus gagal saat audit gagal".into());
        }

        let (pending_after_r, rej_after_r): (bool, bool) = sqlx::query_as(
            "SELECT bank_change_pending, (bank_change_rejected_at IS NOT NULL) FROM tenants WHERE id = $1",
        )
        .bind(tenant_id)
        .fetch_one(&pool)
        .await?;
        if !pending_after_r || rej_after_r {
            return Err("Perubahan reject-bank tidak ter-rollback saat audit gagal".into());
        }

        let audit_cnt: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM audit_log WHERE user_id = $1",
        )
        .bind(fin_id)
        .fetch_one(&pool)
        .await?;
        if audit_cnt != 0 {
            return Err(format!("Seharusnya 0 baris audit_log, ditemukan {}", audit_cnt).into());
        }

        Ok(())
    }
    .await;

    // Bersihkan trigger & fungsi sementara secara mutlak walaupun tes gagal.
    let drop_trg_sql = format!("DROP TRIGGER IF EXISTS {} ON audit_log;", trg_name);
    let drop_fn_sql = format!("DROP FUNCTION IF EXISTS {}();", fn_name);
    let _ = sqlx::query(&drop_trg_sql).execute(&pool).await;
    let _ = sqlx::query(&drop_fn_sql).execute(&pool).await;
    let _ = sqlx::query("DELETE FROM audit_log WHERE user_id = $1")
        .bind(fin_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(fin_id)
        .execute(&pool)
        .await;

    inner_res
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_admin_cannot_create_finance_account() -> Result<(), Box<dyn std::error::Error>> {
    use axum::body::Body;
    use axum::http::{header, Method, Request, StatusCode};
    use axum::middleware::from_fn_with_state;
    use axum::routing::get;
    use axum::Router;
    use tower::ServiceExt;
    use voucher_kantin_backend::routes::{admin, auth};

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    let uid = unique_id();

    let admin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', 'Admin NoFin', true) RETURNING id",
    )
    .bind(format!("adm_cf_{}", uid))
    .fetch_one(&pool)
    .await?;
    let target_username = format!("fin_blocked_{}", uid);

    let state = role_sep_test_state(&pool, &cfg).await;
    let app = Router::new()
        .route(
            "/api/admin/accounts",
            get(admin::handle_admin_accounts_list).post(admin::handle_admin_account_create),
        )
        .route_layer(from_fn_with_state(state.clone(), auth::admin_auth_middleware))
        .with_state(state);

    let tok_adm = role_sep_session_token(&cfg, admin_id, "admin", "Admin NoFin");
    let res = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/admin/accounts")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, format!("admin_sess={}", tok_adm))
                .body(Body::from(
                    serde_json::json!({
                        "username": target_username,
                        "display_name": "Finance Blocked",
                        "password": "PasswordKuat#123",
                        "role": "finance",
                        "is_active": true
                    })
                    .to_string(),
                ))?,
        )
        .await?;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE username = $1)")
            .bind(&target_username)
            .fetch_one(&pool)
            .await?;
    assert!(!exists);

    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(admin_id)
        .execute(&pool)
        .await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_admin_cannot_change_role_to_finance() -> Result<(), Box<dyn std::error::Error>> {
    use axum::body::Body;
    use axum::http::{header, Method, Request, StatusCode};
    use axum::middleware::from_fn_with_state;
    use axum::routing::put;
    use axum::Router;
    use tower::ServiceExt;
    use voucher_kantin_backend::routes::{admin, auth};

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    let uid = unique_id();

    let admin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', 'Admin Actor', true) RETURNING id",
    )
    .bind(format!("adm_rf1_{}", uid))
    .fetch_one(&pool)
    .await?;
    let target_admin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', 'Admin Target', true) RETURNING id",
    )
    .bind(format!("adm_rf2_{}", uid))
    .fetch_one(&pool)
    .await?;

    let state = role_sep_test_state(&pool, &cfg).await;
    let app = Router::new()
        .route(
            "/api/admin/accounts/:id",
            put(admin::handle_admin_account_update).delete(admin::handle_admin_account_delete),
        )
        .route_layer(from_fn_with_state(state.clone(), auth::admin_auth_middleware))
        .with_state(state);

    let tok_adm = role_sep_session_token(&cfg, admin_id, "admin", "Admin Actor");
    let res = app
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri(format!("/api/admin/accounts/{}", target_admin_id))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, format!("admin_sess={}", tok_adm))
                .body(Body::from(
                    serde_json::json!({
                        "display_name": "Admin Escalate",
                        "role": "finance",
                        "is_active": true
                    })
                    .to_string(),
                ))?,
        )
        .await?;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let role_after: String =
        sqlx::query_scalar("SELECT role::text FROM users WHERE id = $1")
            .bind(target_admin_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(role_after, "admin");

    let _ = sqlx::query("DELETE FROM users WHERE id IN ($1, $2)")
        .bind(admin_id)
        .bind(target_admin_id)
        .execute(&pool)
        .await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_admin_cannot_modify_or_reset_password_of_finance_account(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::body::Body;
    use axum::http::{header, Method, Request, StatusCode};
    use axum::middleware::from_fn_with_state;
    use axum::routing::put;
    use axum::Router;
    use tower::ServiceExt;
    use voucher_kantin_backend::routes::{admin, auth};

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    let uid = unique_id();

    let admin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', 'Admin Reset', true) RETURNING id",
    )
    .bind(format!("adm_rst_{}", uid))
    .fetch_one(&pool)
    .await?;
    let fin_hash = crypto::hash_password("FinanceAsli#123")?;
    let fin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, $2, 'Finance Asli', true) RETURNING id",
    )
    .bind(format!("fin_rst_{}", uid))
    .bind(&fin_hash)
    .fetch_one(&pool)
    .await?;

    let state = role_sep_test_state(&pool, &cfg).await;
    let app = Router::new()
        .route(
            "/api/admin/accounts/:id",
            put(admin::handle_admin_account_update).delete(admin::handle_admin_account_delete),
        )
        .route_layer(from_fn_with_state(state.clone(), auth::admin_auth_middleware))
        .with_state(state);

    let tok_adm = role_sep_session_token(&cfg, admin_id, "admin", "Admin Reset");
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri(format!("/api/admin/accounts/{}", fin_id))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, format!("admin_sess={}", tok_adm))
                .body(Body::from(
                    serde_json::json!({
                        "display_name": "Finance Diubah Admin",
                        "password": "PasswordAdmin#999",
                        "is_active": true
                    })
                    .to_string(),
                ))?,
        )
        .await?;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let (hash_after, name_after): (String, String) =
        sqlx::query_as("SELECT password_hash, display_name FROM users WHERE id = $1")
            .bind(fin_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(hash_after, fin_hash);
    assert_eq!(name_after, "Finance Asli");

    // Admin juga ditolak 403 saat mencoba menonaktifkan akun finance.
    let del_res = app
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/admin/accounts/{}", fin_id))
                .header(header::COOKIE, format!("admin_sess={}", tok_adm))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(del_res.status(), StatusCode::FORBIDDEN);

    let is_active_after: bool = sqlx::query_scalar("SELECT is_active FROM users WHERE id = $1")
        .bind(fin_id)
        .fetch_one(&pool)
        .await?;
    assert!(is_active_after);

    let _ = sqlx::query("DELETE FROM users WHERE id IN ($1, $2)")
        .bind(admin_id)
        .bind(fin_id)
        .execute(&pool)
        .await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_admin_accounts_list_keeps_admin_and_finance_readonly(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::body::Body;
    use axum::http::{header, Request, StatusCode};
    use axum::middleware::from_fn_with_state;
    use axum::routing::get;
    use axum::Router;
    use tower::ServiceExt;
    use voucher_kantin_backend::routes::{admin, auth};

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    let uid = unique_id();

    let admin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', 'Admin List', true) RETURNING id",
    )
    .bind(format!("adm_lst_{}", uid))
    .fetch_one(&pool)
    .await?;
    let fin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', 'Finance List', true) RETURNING id",
    )
    .bind(format!("fin_lst_{}", uid))
    .fetch_one(&pool)
    .await?;

    let state = role_sep_test_state(&pool, &cfg).await;
    let app = Router::new()
        .route("/api/admin/accounts", get(admin::handle_admin_accounts_list))
        .route_layer(from_fn_with_state(state.clone(), auth::admin_auth_middleware))
        .with_state(state);

    let tok_adm = role_sep_session_token(&cfg, admin_id, "admin", "Admin List");
    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/admin/accounts")
                .header(header::COOKIE, format!("admin_sess={}", tok_adm))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(res.status(), StatusCode::OK);
    let body: serde_json::Value =
        serde_json::from_slice(&axum::body::to_bytes(res.into_body(), usize::MAX).await?)?;
    let ids: Vec<i64> = body["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["id"].as_i64())
        .collect();
    assert!(ids.contains(&admin_id));
    assert!(ids.contains(&fin_id));

    let _ = sqlx::query("DELETE FROM users WHERE id IN ($1, $2)")
        .bind(admin_id)
        .bind(fin_id)
        .execute(&pool)
        .await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_finance_can_reset_password_and_update_finance_account(
) -> Result<(), Box<dyn std::error::Error>> {
    use axum::body::Body;
    use axum::http::{header, Method, Request, StatusCode};
    use axum::middleware::from_fn_with_state;
    use axum::routing::put;
    use axum::Router;
    use tower::ServiceExt;
    use voucher_kantin_backend::routes::{auth, finance};

    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.env = "dev".to_string();
    let uid = unique_id();

    let actor_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', 'Finance Actor', true) RETURNING id",
    )
    .bind(format!("fin_act_{}", uid))
    .fetch_one(&pool)
    .await?;
    let old_hash = crypto::hash_password("FinanceLama#123")?;
    let target_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, $2, 'Finance Target', true) RETURNING id",
    )
    .bind(format!("fin_tgt_{}", uid))
    .bind(&old_hash)
    .fetch_one(&pool)
    .await?;

    let state = role_sep_test_state(&pool, &cfg).await;
    let app = Router::new()
        .route(
            "/api/finance/accounts/:id",
            put(finance::handle_finance_account_update)
                .delete(finance::handle_finance_account_delete),
        )
        .route_layer(from_fn_with_state(
            state.clone(),
            auth::strict_finance_auth_middleware,
        ))
        .with_state(state);

    let tok_fin = role_sep_session_token(&cfg, actor_id, "finance", "Finance Actor");
    let res = app
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri(format!("/api/finance/accounts/{}", target_id))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, format!("finance_sess={}", tok_fin))
                .body(Body::from(
                    serde_json::json!({
                        "display_name": "Finance Target Updated",
                        "password": "FinanceBaru#456",
                        "is_active": true
                    })
                    .to_string(),
                ))?,
        )
        .await?;
    assert_eq!(res.status(), StatusCode::OK);

    let (new_hash, new_name): (String, String) =
        sqlx::query_as("SELECT password_hash, display_name FROM users WHERE id = $1")
            .bind(target_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(new_name, "Finance Target Updated");
    assert_ne!(new_hash, old_hash);
    assert!(crypto::verify_password("FinanceBaru#456", &new_hash));

    let _ = sqlx::query("DELETE FROM audit_log WHERE user_id = $1")
        .bind(actor_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id IN ($1, $2)")
        .bind(actor_id)
        .bind(target_id)
        .execute(&pool)
        .await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_list_portal_accounts_handles_null_username_without_panic(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let normal_user = format!("adm_nonnull_{}", uid);
    let normal_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'x', 'Admin NonNull', true) RETURNING id",
    )
    .bind(&normal_user)
    .fetch_one(&pool)
    .await?;

    let sso_oid = format!("00000000-0000-0000-0000-{:012x}", uid.unsigned_abs() & 0xffff_ffff_ffff);
    let null_fin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, microsoft_oid, display_name, is_active) VALUES ('finance'::user_role, NULL, $1::uuid, 'Finance SSO Null Username', true) RETURNING id",
    )
    .bind(&sso_oid)
    .fetch_one(&pool)
    .await?;

    let inner_res: Result<(), Box<dyn std::error::Error>> = async {
        let accounts = db::list_portal_accounts(&pool, &["admin", "finance"]).await?;
        let found_null = accounts
            .iter()
            .find(|a| a.id == null_fin_id)
            .ok_or("Akun finance dengan username NULL tidak ditemukan di list_portal_accounts")?;
        if !found_null.username.is_empty() {
            return Err(format!(
                "Seharusnya username kosong untuk NULL, didapat '{}'",
                found_null.username
            )
            .into());
        }
        let found_normal = accounts
            .iter()
            .find(|a| a.id == normal_id)
            .ok_or("Akun admin normal tidak ditemukan di list_portal_accounts")?;
        if found_normal.username != normal_user {
            return Err(format!(
                "Username normal berubah: '{}' != '{}'",
                found_normal.username, normal_user
            )
            .into());
        }
        let serialized = serde_json::to_value(found_null)?;
        if !serialized["username"].is_string() || serialized["username"].as_str() != Some("") {
            return Err("Format JSON field 'username' harus string kosong untuk nilai NULL".into());
        }
        Ok(())
    }
    .await;

    let _ = sqlx::query("DELETE FROM users WHERE id IN ($1, $2)")
        .bind(normal_id)
        .bind(null_fin_id)
        .execute(&pool)
        .await;

    inner_res
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_update_portal_account_handles_null_username_without_panic(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let actor_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', 'Finance Actor NullUpd', true) RETURNING id",
    )
    .bind(format!("fin_act_nu_{}", uid))
    .fetch_one(&pool)
    .await?;

    let sso_oid = format!("00000000-0000-0000-0001-{:012x}", uid.unsigned_abs() & 0xffff_ffff_ffff);
    let target_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, microsoft_oid, display_name, is_active) VALUES ('finance'::user_role, NULL, $1::uuid, 'Finance Null Old', true) RETURNING id",
    )
    .bind(&sso_oid)
    .fetch_one(&pool)
    .await?;

    let inner_res: Result<(), Box<dyn std::error::Error>> = async {
        let updated = db::update_portal_account(
            &pool,
            target_id,
            &["finance"],
            "Finance Null New",
            Some("finance"),
            None,
            Some(true),
            actor_id,
            Some("127.0.0.1"),
        )
        .await
        .map_err(|(code, msg)| format!("update gagal ({}): {}", code, msg))?;

        if updated.username != "" || updated.display_name != "Finance Null New" {
            return Err("Hasil update akun username NULL tidak sesuai".into());
        }

        let audit_username: String = sqlx::query_scalar(
            "SELECT detail->>'username' FROM audit_log WHERE user_id = $1 AND action = 'ACCOUNT_UPDATE' AND (detail->>'target_user_id')::bigint = $2",
        )
        .bind(actor_id)
        .bind(target_id)
        .fetch_one(&pool)
        .await?;
        if audit_username != "" {
            return Err(format!(
                "Field audit username seharusnya string kosong, didapat '{}'",
                audit_username
            )
            .into());
        }
        Ok(())
    }
    .await;

    let _ = sqlx::query("DELETE FROM audit_log WHERE user_id = $1")
        .bind(actor_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id IN ($1, $2)")
        .bind(actor_id)
        .bind(target_id)
        .execute(&pool)
        .await;

    inner_res
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_deactivate_portal_account_handles_null_username_without_panic(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let actor_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'x', 'Finance Actor NullDel', true) RETURNING id",
    )
    .bind(format!("fin_act_nd_{}", uid))
    .fetch_one(&pool)
    .await?;

    let sso_oid = format!("00000000-0000-0000-0002-{:012x}", uid.unsigned_abs() & 0xffff_ffff_ffff);
    let target_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, microsoft_oid, display_name, is_active) VALUES ('finance'::user_role, NULL, $1::uuid, 'Finance Null Del', true) RETURNING id",
    )
    .bind(&sso_oid)
    .fetch_one(&pool)
    .await?;

    let inner_res: Result<(), Box<dyn std::error::Error>> = async {
        let deactivated = db::deactivate_portal_account(
            &pool,
            target_id,
            &["finance"],
            actor_id,
            Some("127.0.0.1"),
        )
        .await
        .map_err(|(code, msg)| format!("deactivate gagal ({}): {}", code, msg))?;

        if deactivated.username != "" || deactivated.is_active {
            return Err("Hasil deactivate akun username NULL tidak sesuai".into());
        }

        let audit_username: String = sqlx::query_scalar(
            "SELECT detail->>'username' FROM audit_log WHERE user_id = $1 AND action = 'ACCOUNT_DEACTIVATE' AND (detail->>'target_user_id')::bigint = $2",
        )
        .bind(actor_id)
        .bind(target_id)
        .fetch_one(&pool)
        .await?;
        if audit_username != "" {
            return Err(format!(
                "Field audit username seharusnya string kosong, didapat '{}'",
                audit_username
            )
            .into());
        }
        Ok(())
    }
    .await;

    let _ = sqlx::query("DELETE FROM audit_log WHERE user_id = $1")
        .bind(actor_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id IN ($1, $2)")
        .bind(actor_id)
        .bind(target_id)
        .execute(&pool)
        .await;

    inner_res
}

async fn insert_test_staff_pair(
    pool: &PgPool,
    prefix: &str,
    uid: i64,
) -> Result<(i64, i64), sqlx::Error> {
    let auto_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active, auto_issue) VALUES ($1, $2, $3, 'IT-TEST', true, true) RETURNING id",
    )
    .bind(format!("{}-A-{}", prefix, uid))
    .bind(format!("Staff Auto {}", uid))
    .bind(format!("{}_a_{}@upitra.ac.id", prefix.to_lowercase(), uid))
    .fetch_one(pool)
    .await?;

    let manual_only_id: i64 = sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active, auto_issue) VALUES ($1, $2, $3, 'IT-TEST', true, false) RETURNING id",
    )
    .bind(format!("{}-M-{}", prefix, uid))
    .bind(format!("Staff Manual {}", uid))
    .bind(format!("{}_m_{}@upitra.ac.id", prefix.to_lowercase(), uid))
    .fetch_one(pool)
    .await?;

    Ok((auto_id, manual_only_id))
}

async fn insert_issued_voucher_for_close_day(
    pool: &PgPool,
    staff_id: i64,
    voucher_date: NaiveDate,
    tag: &str,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        r#"
        INSERT INTO vouchers (staff_id, voucher_date, amount, token_hash, short_code_hash, valid_from, valid_until, status)
        VALUES ($1, $2, 5000, $3, $4, now() - interval '1 hour', now() + interval '1 hour', 'issued')
        RETURNING id
        "#,
    )
    .bind(staff_id)
    .bind(voucher_date)
    .bind(crypto::hash_token(&format!("{}_tok", tag)))
    .bind(crypto::hash_token(&format!("{}_sc", tag)))
    .fetch_one(pool)
    .await
}

async fn cleanup_staff_and_vouchers(pool: &PgPool, staff_ids: &[i64], date: NaiveDate) {
    let _ = sqlx::query("DELETE FROM email_outbox WHERE staff_id = ANY($1)")
        .bind(staff_ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM vouchers WHERE staff_id = ANY($1) OR voucher_date = $2")
        .bind(staff_ids)
        .bind(date)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = ANY($1)")
        .bind(staff_ids)
        .execute(pool)
        .await;
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_cli_issue_vouchers_auto_disabled_skips_all_staff(
) -> Result<(), Box<dyn std::error::Error>> {
    let _outbox_guard = OUTBOX_TEST_LOCK.lock().await;
    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.voucher_auto_issue_enabled = false;
    cfg.mail_provider = "dry_run".to_string();
    let uid = unique_id();
    let test_date = NaiveDate::from_ymd_opt(2033, 5, 10).unwrap();
    let (staff_auto, staff_manual) = insert_test_staff_pair(&pool, "CLIDIS", uid).await?;

    let res = run_cli_issue_vouchers(&pool, &cfg, Some(test_date), false, false).await?;
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM vouchers WHERE staff_id = ANY($1) AND voucher_date = $2",
    )
    .bind(&[staff_auto, staff_manual])
    .bind(test_date)
    .fetch_one(&pool)
    .await?;

    cleanup_staff_and_vouchers(&pool, &[staff_auto, staff_manual], test_date).await;

    assert!(res.is_none(), "Harus dilewati saat VOUCHER_AUTO_ISSUE_ENABLED=false");
    assert_eq!(count, 0, "Tidak boleh ada voucher terbit saat auto-issue nonaktif");
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_cli_issue_vouchers_auto_enabled_only_issues_auto_staff(
) -> Result<(), Box<dyn std::error::Error>> {
    let _outbox_guard = OUTBOX_TEST_LOCK.lock().await;
    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.voucher_auto_issue_enabled = true;
    cfg.mail_provider = "dry_run".to_string();
    let uid = unique_id();
    let test_date = NaiveDate::from_ymd_opt(2033, 5, 11).unwrap();
    let (staff_auto, staff_manual) = insert_test_staff_pair(&pool, "CLIAUTO", uid).await?;

    let res = run_cli_issue_vouchers(&pool, &cfg, Some(test_date), false, false).await?;
    let v_auto: Option<i64> =
        sqlx::query_scalar("SELECT id FROM vouchers WHERE staff_id = $1 AND voucher_date = $2")
            .bind(staff_auto)
            .bind(test_date)
            .fetch_optional(&pool)
            .await?;
    let v_manual: Option<i64> =
        sqlx::query_scalar("SELECT id FROM vouchers WHERE staff_id = $1 AND voucher_date = $2")
            .bind(staff_manual)
            .bind(test_date)
            .fetch_optional(&pool)
            .await?;

    cleanup_staff_and_vouchers(&pool, &[staff_auto, staff_manual], test_date).await;

    assert!(res.is_some(), "Harus menjalankan penerbitan otomatis saat enabled");
    assert!(v_auto.is_some(), "Staf auto_issue=true harus diterbitkan");
    assert!(
        v_manual.is_none(),
        "Staf auto_issue=false tidak boleh diterbitkan pada mode otomatis (termasuk hanya --date)"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_cli_issue_vouchers_manual_force_issues_all_active_even_when_auto_disabled(
) -> Result<(), Box<dyn std::error::Error>> {
    let _outbox_guard = OUTBOX_TEST_LOCK.lock().await;
    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.voucher_auto_issue_enabled = false;
    cfg.mail_provider = "dry_run".to_string();
    let uid = unique_id();
    let test_date = NaiveDate::from_ymd_opt(2033, 5, 12).unwrap();
    let (staff_auto, staff_manual) = insert_test_staff_pair(&pool, "CLIFRC", uid).await?;

    let res = run_cli_issue_vouchers(&pool, &cfg, Some(test_date), true, false).await?;
    let v_auto: Option<i64> =
        sqlx::query_scalar("SELECT id FROM vouchers WHERE staff_id = $1 AND voucher_date = $2")
            .bind(staff_auto)
            .bind(test_date)
            .fetch_optional(&pool)
            .await?;
    let v_manual: Option<i64> =
        sqlx::query_scalar("SELECT id FROM vouchers WHERE staff_id = $1 AND voucher_date = $2")
            .bind(staff_manual)
            .bind(test_date)
            .fetch_optional(&pool)
            .await?;

    cleanup_staff_and_vouchers(&pool, &[staff_auto, staff_manual], test_date).await;

    assert!(res.is_some(), "Mode --force harus tetap berjalan walau auto-issue false");
    assert!(v_auto.is_some(), "Staf auto_issue=true harus diterbitkan pada --force");
    assert!(v_manual.is_some(), "Staf auto_issue=false harus tetap diterbitkan pada --force");
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_cli_issue_vouchers_manual_resend_issues_all_active_even_when_auto_disabled(
) -> Result<(), Box<dyn std::error::Error>> {
    let _outbox_guard = OUTBOX_TEST_LOCK.lock().await;
    let (pool, mut cfg) = get_test_pool_and_cfg().await;
    cfg.voucher_auto_issue_enabled = false;
    cfg.mail_provider = "dry_run".to_string();
    let uid = unique_id();
    let test_date = NaiveDate::from_ymd_opt(2033, 6, 7).unwrap();
    let (staff_auto, staff_manual) = insert_test_staff_pair(&pool, "CLIRSD", uid).await?;

    let res = run_cli_issue_vouchers(&pool, &cfg, Some(test_date), false, true).await?;
    let v_auto: Option<i64> =
        sqlx::query_scalar("SELECT id FROM vouchers WHERE staff_id = $1 AND voucher_date = $2")
            .bind(staff_auto)
            .bind(test_date)
            .fetch_optional(&pool)
            .await?;
    let v_manual: Option<i64> =
        sqlx::query_scalar("SELECT id FROM vouchers WHERE staff_id = $1 AND voucher_date = $2")
            .bind(staff_manual)
            .bind(test_date)
            .fetch_optional(&pool)
            .await?;

    cleanup_staff_and_vouchers(&pool, &[staff_auto, staff_manual], test_date).await;

    assert!(res.is_some(), "Mode --resend harus tetap berjalan walau auto-issue false");
    assert!(v_auto.is_some(), "Staf auto_issue=true harus diterbitkan pada --resend");
    assert!(v_manual.is_some(), "Staf auto_issue=false harus tetap diterbitkan pada --resend");
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_close_day_explicit_date_rejects_future_date_without_side_effects(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = NaiveDate::from_ymd_opt(2033, 6, 8).unwrap();
    let tomorrow = NaiveDate::from_ymd_opt(2033, 6, 9).unwrap();
    let now = today
        .and_hms_opt(17, 0, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();
    cleanup_close_day_audit_window(&pool, tomorrow, tomorrow).await?;

    let (staff_id, other_id) = insert_test_staff_pair(&pool, "CDFUT", uid).await?;
    let v_id = insert_issued_voucher_for_close_day(
        &pool,
        staff_id,
        tomorrow,
        &format!("cdfut_{}", uid),
    )
    .await?;

    let res = run_close_day_at_with_mode(&pool, Some(tomorrow), now, false).await;
    let status: String = sqlx::query_scalar("SELECT status::text FROM vouchers WHERE id = $1")
        .bind(v_id)
        .fetch_one(&pool)
        .await?;
    let audit_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'CLOSE_DAY' AND detail->>'business_date' = $1",
    )
    .bind(tomorrow.to_string())
    .fetch_one(&pool)
    .await?;

    cleanup_staff_and_vouchers(&pool, &[staff_id, other_id], tomorrow).await;
    let _ = cleanup_close_day_audit_window(&pool, tomorrow, tomorrow).await;

    assert!(res.is_err(), "Tanggal masa depan harus ditolak");
    assert_eq!(status, "issued", "Voucher masa depan tidak boleh berubah status");
    assert_eq!(audit_count, 0, "Tidak boleh ada audit CLOSE_DAY untuk tanggal masa depan");
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_close_day_explicit_date_rejects_today_before_cutoff_without_side_effects(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = NaiveDate::from_ymd_opt(2033, 6, 8).unwrap();
    let now = today
        .and_hms_opt(16, 4, 59)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();
    cleanup_close_day_audit_window(&pool, today, today).await?;

    let (staff_id, other_id) = insert_test_staff_pair(&pool, "CDBEF", uid).await?;
    let v_id = insert_issued_voucher_for_close_day(
        &pool,
        staff_id,
        today,
        &format!("cdbef_{}", uid),
    )
    .await?;

    let res = run_close_day_at_with_mode(&pool, Some(today), now, false).await;
    let status: String = sqlx::query_scalar("SELECT status::text FROM vouchers WHERE id = $1")
        .bind(v_id)
        .fetch_one(&pool)
        .await?;
    let audit_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'CLOSE_DAY' AND detail->>'business_date' = $1",
    )
    .bind(today.to_string())
    .fetch_one(&pool)
    .await?;

    cleanup_staff_and_vouchers(&pool, &[staff_id, other_id], today).await;
    let _ = cleanup_close_day_audit_window(&pool, today, today).await;

    assert!(res.is_err(), "Hari ini sebelum 16:05 WIB harus ditolak");
    assert_eq!(status, "issued", "Voucher hari ini tidak boleh expired sebelum 16:05 WIB");
    assert_eq!(audit_count, 0, "Tidak boleh ada audit CLOSE_DAY sebelum 16:05 WIB");
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_close_day_explicit_date_allows_today_at_cutoff(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = NaiveDate::from_ymd_opt(2033, 6, 8).unwrap();
    let now = today
        .and_hms_opt(16, 5, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();
    cleanup_close_day_audit_window(&pool, today, today).await?;

    let (staff_id, other_id) = insert_test_staff_pair(&pool, "CDAFT", uid).await?;
    let v_id = insert_issued_voucher_for_close_day(
        &pool,
        staff_id,
        today,
        &format!("cdaft_{}", uid),
    )
    .await?;

    let res = run_close_day_at_with_mode(&pool, Some(today), now, false).await;
    let status: String = sqlx::query_scalar("SELECT status::text FROM vouchers WHERE id = $1")
        .bind(v_id)
        .fetch_one(&pool)
        .await?;
    let audit_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'CLOSE_DAY' AND detail->>'business_date' = $1",
    )
    .bind(today.to_string())
    .fetch_one(&pool)
    .await?;

    cleanup_staff_and_vouchers(&pool, &[staff_id, other_id], today).await;
    let _ = cleanup_close_day_audit_window(&pool, today, today).await;

    assert!(res.is_ok(), "Hari ini tepat 16:05 WIB harus diperbolehkan: {:?}", res.err());
    assert_eq!(status, "expired", "Voucher issued hari ini harus berubah expired");
    assert_eq!(audit_count, 1, "Audit CLOSE_DAY harus tercatat");
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_close_day_explicit_date_allows_past_date_before_cutoff(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = NaiveDate::from_ymd_opt(2033, 6, 8).unwrap();
    let yesterday = NaiveDate::from_ymd_opt(2033, 6, 7).unwrap();
    let now = today
        .and_hms_opt(9, 0, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();
    cleanup_close_day_audit_window(&pool, yesterday, yesterday).await?;

    let (staff_id, other_id) = insert_test_staff_pair(&pool, "CDPST", uid).await?;
    let v_id = insert_issued_voucher_for_close_day(
        &pool,
        staff_id,
        yesterday,
        &format!("cdpst_{}", uid),
    )
    .await?;

    let res = run_close_day_at_with_mode(&pool, Some(yesterday), now, false).await;
    let status: String = sqlx::query_scalar("SELECT status::text FROM vouchers WHERE id = $1")
        .bind(v_id)
        .fetch_one(&pool)
        .await?;
    let audit_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'CLOSE_DAY' AND detail->>'business_date' = $1",
    )
    .bind(yesterday.to_string())
    .fetch_one(&pool)
    .await?;

    cleanup_staff_and_vouchers(&pool, &[staff_id, other_id], yesterday).await;
    let _ = cleanup_close_day_audit_window(&pool, yesterday, yesterday).await;

    assert!(res.is_ok(), "Tanggal lampau sebelum 16:05 WIB harus tetap bisa ditutup");
    assert_eq!(status, "expired", "Voucher issued tanggal lampau harus expired");
    assert_eq!(audit_count, 1, "Audit CLOSE_DAY tanggal lampau harus tercatat");
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_close_day_demo_mode_rejects_today_explicit_date_even_after_cutoff(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = NaiveDate::from_ymd_opt(2033, 6, 8).unwrap();
    let now = today
        .and_hms_opt(17, 0, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();
    cleanup_close_day_audit_window(&pool, today, today).await?;

    let (staff_id, other_id) = insert_test_staff_pair(&pool, "CDDMT", uid).await?;
    let v_id = insert_issued_voucher_for_close_day(
        &pool,
        staff_id,
        today,
        &format!("cddmt_{}", uid),
    )
    .await?;

    let res = run_close_day_at_with_mode(&pool, Some(today), now, true).await;
    let status: String = sqlx::query_scalar("SELECT status::text FROM vouchers WHERE id = $1")
        .bind(v_id)
        .fetch_one(&pool)
        .await?;
    let audit_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'CLOSE_DAY' AND detail->>'business_date' = $1",
    )
    .bind(today.to_string())
    .fetch_one(&pool)
    .await?;

    cleanup_staff_and_vouchers(&pool, &[staff_id, other_id], today).await;
    let _ = cleanup_close_day_audit_window(&pool, today, today).await;

    assert!(res.is_err(), "DEMO_MODE wajib menolak penutupan hari ini walau sesudah 16:05 WIB");
    assert_eq!(status, "issued", "Voucher demo hari ini tidak boleh expired oleh close_day");
    assert_eq!(audit_count, 0, "Tidak boleh ada audit CLOSE_DAY hari ini saat DEMO_MODE");
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_close_day_demo_mode_auto_skips_today_and_closes_yesterday(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = NaiveDate::from_ymd_opt(2033, 6, 8).unwrap();
    let yesterday = NaiveDate::from_ymd_opt(2033, 6, 7).unwrap();
    let window_start = today - chrono::Duration::days(7);
    let now = today
        .and_hms_opt(17, 0, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();
    cleanup_close_day_audit_window(&pool, window_start, today).await?;

    let (staff_yesterday, staff_today) = insert_test_staff_pair(&pool, "CDDMA", uid).await?;
    let v_yesterday = insert_issued_voucher_for_close_day(
        &pool,
        staff_yesterday,
        yesterday,
        &format!("cddma_y_{}", uid),
    )
    .await?;
    let v_today = insert_issued_voucher_for_close_day(
        &pool,
        staff_today,
        today,
        &format!("cddma_t_{}", uid),
    )
    .await?;

    let res = run_close_day_at_with_mode(&pool, None, now, true).await?;
    let status_yesterday: String =
        sqlx::query_scalar("SELECT status::text FROM vouchers WHERE id = $1")
            .bind(v_yesterday)
            .fetch_one(&pool)
            .await?;
    let status_today: String =
        sqlx::query_scalar("SELECT status::text FROM vouchers WHERE id = $1")
            .bind(v_today)
            .fetch_one(&pool)
            .await?;
    let audit_today: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'CLOSE_DAY' AND detail->>'business_date' = $1",
    )
    .bind(today.to_string())
    .fetch_one(&pool)
    .await?;

    let _ = sqlx::query("DELETE FROM vouchers WHERE id = ANY($1)")
        .bind(&[v_yesterday, v_today])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = ANY($1)")
        .bind(&[staff_yesterday, staff_today])
        .execute(&pool)
        .await;
    let _ = cleanup_close_day_audit_window(&pool, window_start, today).await;

    assert!(res.failures.is_empty(), "Tidak boleh ada error: {:?}", res.failures);
    assert!(
        res.closed.iter().any(|s| s.business_date == yesterday.to_string()),
        "Tanggal lampau harus tetap ditutup otomatis saat DEMO_MODE"
    );
    assert!(
        !res.closed.iter().any(|s| s.business_date == today.to_string()),
        "Hari ini tidak boleh ditutup otomatis saat DEMO_MODE"
    );
    assert!(
        res.skipped_dates.iter().any(|d| d.contains(&today.to_string()) && d.contains("DEMO_MODE")),
        "Harus mencatat alasan DEMO_MODE di skipped_dates"
    );
    assert_eq!(status_yesterday, "expired");
    assert_eq!(status_today, "issued");
    assert_eq!(audit_today, 0);
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_close_day_demo_mode_allows_explicit_past_date(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = NaiveDate::from_ymd_opt(2033, 6, 8).unwrap();
    let yesterday = NaiveDate::from_ymd_opt(2033, 6, 7).unwrap();
    let now = today
        .and_hms_opt(17, 0, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();
    cleanup_close_day_audit_window(&pool, yesterday, yesterday).await?;

    let (staff_id, other_id) = insert_test_staff_pair(&pool, "CDDMP", uid).await?;
    let v_id = insert_issued_voucher_for_close_day(
        &pool,
        staff_id,
        yesterday,
        &format!("cddmp_{}", uid),
    )
    .await?;

    let res = run_close_day_at_with_mode(&pool, Some(yesterday), now, true).await;
    let status: String = sqlx::query_scalar("SELECT status::text FROM vouchers WHERE id = $1")
        .bind(v_id)
        .fetch_one(&pool)
        .await?;

    cleanup_staff_and_vouchers(&pool, &[staff_id, other_id], yesterday).await;
    let _ = cleanup_close_day_audit_window(&pool, yesterday, yesterday).await;

    assert!(res.is_ok(), "DEMO_MODE harus tetap mengizinkan penutupan tanggal lampau");
    assert_eq!(status, "expired");
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_close_day_demo_mode_rejects_future_date(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, _) = get_test_pool_and_cfg().await;
    let uid = unique_id();
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = NaiveDate::from_ymd_opt(2033, 6, 8).unwrap();
    let tomorrow = NaiveDate::from_ymd_opt(2033, 6, 9).unwrap();
    let now = today
        .and_hms_opt(17, 0, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap();
    cleanup_close_day_audit_window(&pool, tomorrow, tomorrow).await?;

    let (staff_id, other_id) = insert_test_staff_pair(&pool, "CDDMF", uid).await?;
    let v_id = insert_issued_voucher_for_close_day(
        &pool,
        staff_id,
        tomorrow,
        &format!("cddmf_{}", uid),
    )
    .await?;

    let res = run_close_day_at_with_mode(&pool, Some(tomorrow), now, true).await;
    let status: String = sqlx::query_scalar("SELECT status::text FROM vouchers WHERE id = $1")
        .bind(v_id)
        .fetch_one(&pool)
        .await?;

    cleanup_staff_and_vouchers(&pool, &[staff_id, other_id], tomorrow).await;
    let _ = cleanup_close_day_audit_window(&pool, tomorrow, tomorrow).await;

    assert!(res.is_err(), "DEMO_MODE tetap wajib menolak tanggal masa depan");
    assert_eq!(status, "issued");
    Ok(())
}
