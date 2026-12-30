use chrono::{DateTime, Datelike, NaiveDate, TimeZone, Utc, Weekday};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use std::sync::Arc;
use voucher_kantin_backend::config::Config;
use voucher_kantin_backend::crypto;
use voucher_kantin_backend::db;
use voucher_kantin_backend::rate_limit::RateLimiter;
use voucher_kantin_backend::routes::{admin, auth};
use voucher_kantin_backend::AppState;

static TEST_MIGRATED: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();

async fn get_test_pool_and_cfg() -> (PgPool, Config) {
    let _ = dotenvy::from_filename(".env");
    let _ = dotenvy::from_filename("../.env");
    let _ = dotenvy::dotenv();

    let test_db_url = std::env::var("TEST_DATABASE_URL")
        .expect("TEST_DATABASE_URL wajib diatur di .env (tidak boleh lulus diam-diam)");
    if !test_db_url.to_lowercase().contains("test") {
        panic!("KEAMANAN: Nama database TEST_DATABASE_URL harus mengandung kata 'test'");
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
    cfg.simpeg_enabled = false;
    cfg.simpeg_base_url = "http://127.0.0.1:5000".to_string();
    (pool, cfg)
}

fn unique_id() -> i64 {
    Utc::now().timestamp_nanos_opt().unwrap_or(0).abs()
}

fn build_app(pool: PgPool, cfg: Config) -> axum::Router {
    let state = Arc::new(AppState {
        pool,
        config: cfg,
        rate_limiter_code: RateLimiter::new(8, 60),
        rate_limiter_short_code: RateLimiter::new(10, 60),
        rate_limiter_pair: RateLimiter::new(8, 60),
        rate_limiter_login: RateLimiter::new(50, 60),
    });
    use axum::routing::get;
    use axum::{middleware, Router};
    Router::new()
        .route(
            "/api/admin/tenants/:id/overview",
            get(admin::handle_admin_tenant_overview),
        )
        .route(
            "/api/admin/tenants/:id/transactions",
            get(admin::handle_admin_tenant_transactions),
        )
        .route(
            "/api/admin/tenants/:id/payouts",
            get(admin::handle_admin_tenant_payouts),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::admin_auth_middleware,
        ))
        .with_state(state)
}

async fn insert_voucher(
    pool: &PgPool,
    staff_id: i64,
    tenant_id: i64,
    scanner_user_id: i64,
    voucher_date: NaiveDate,
    used_at: DateTime<Utc>,
    status: &str,
    amount: i32,
    void_reason: Option<&str>,
    unique_tag: &str,
) -> Result<i64, sqlx::Error> {
    let token_hash = format!("detail-token-{}-{}", unique_tag, staff_id).into_bytes();
    let short_code_hash =
        format!("detail-short-{}-{}-{}", unique_tag, voucher_date, staff_id).into_bytes();
    sqlx::query_scalar(
        r#"
        INSERT INTO vouchers (
            staff_id, voucher_date, amount, token_hash, short_code_hash,
            valid_from, valid_until, status, used_at, used_by_tenant_id,
            scanned_by_user_id, void_reason
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8::voucher_status, $9, $10, $11, $12)
        RETURNING id
        "#,
    )
    .bind(staff_id)
    .bind(voucher_date)
    .bind(amount)
    .bind(token_hash)
    .bind(short_code_hash)
    .bind(used_at - chrono::Duration::hours(2))
    .bind(used_at + chrono::Duration::hours(2))
    .bind(status)
    .bind(used_at)
    .bind(tenant_id)
    .bind(scanner_user_id)
    .bind(void_reason)
    .fetch_one(pool)
    .await
}

async fn insert_staff(pool: &PgPool, uid: i64, idx: usize, unit: &str) -> Result<i64, sqlx::Error> {
    let suffix = format!("{}-{}", idx, uid);
    sqlx::query_scalar(
        "INSERT INTO staff (nip, name, email, unit, is_active) VALUES ($1, $2, $3, $4, true) RETURNING id",
    )
    .bind(format!("DT-{}", suffix))
    .bind(format!("Penerima Detail {}", suffix))
    .bind(format!("detail_{}@upitra.ac.id", suffix))
    .bind(unit)
    .fetch_one(pool)
    .await
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_tenant_detail_auth_validation_and_404() -> Result<(), Box<dyn std::error::Error>> {
    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let admin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'dummy', 'Admin Detail Auth', true) RETURNING id",
    )
    .bind(format!("admin_detail_{}", uid))
    .fetch_one(&pool)
    .await?;
    let finance_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'dummy', 'Finance Detail Auth', true) RETURNING id",
    )
    .bind(format!("finance_detail_{}", uid))
    .fetch_one(&pool)
    .await?;
    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'S-AUTH', 'Owner Auth', 'BCA', '123', true) RETURNING id",
    )
    .bind(format!("Stan Auth {}", uid))
    .fetch_one(&pool)
    .await?;

    let app = build_app(pool.clone(), cfg.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let url = format!(
        "http://{}/api/admin/tenants/{}/overview?month=2099-04",
        addr, tenant_id
    );

    let anon = client.get(&url).send().await?;
    assert_eq!(anon.status(), reqwest::StatusCode::UNAUTHORIZED);

    let now = Utc::now().timestamp();
    let finance_cookie = crypto::encode_admin_session(
        &cfg.qr_key,
        &crypto::AdminSession {
            user_id: finance_id,
            display_name: "Finance Detail Auth".to_string(),
            role: "finance".to_string(),
            session_version: 1,
        },
        now + 3600,
    );
    let fin = client
        .get(&url)
        .header("Cookie", format!("finance_sess={}", finance_cookie))
        .send()
        .await?;
    assert_eq!(fin.status(), reqwest::StatusCode::UNAUTHORIZED);

    let admin_cookie = crypto::encode_admin_session(
        &cfg.qr_key,
        &crypto::AdminSession {
            user_id: admin_id,
            display_name: "Admin Detail Auth".to_string(),
            role: "admin".to_string(),
            session_version: 1,
        },
        now + 3600,
    );
    let cookie = format!("admin_sess={}", admin_cookie);

    let ok = client
        .get(&url)
        .header("Cookie", &cookie)
        .send()
        .await?;
    assert_eq!(ok.status(), reqwest::StatusCode::OK);

    let bad_month = client
        .get(format!(
            "http://{}/api/admin/tenants/{}/overview?month=2099-13",
            addr, tenant_id
        ))
        .header("Cookie", &cookie)
        .send()
        .await?;
    assert_eq!(bad_month.status(), reqwest::StatusCode::BAD_REQUEST);

    let loose_month = client
        .get(format!(
            "http://{}/api/admin/tenants/{}/transactions?month=2099-4",
            addr, tenant_id
        ))
        .header("Cookie", &cookie)
        .send()
        .await?;
    assert_eq!(loose_month.status(), reqwest::StatusCode::BAD_REQUEST);

    let missing = client
        .get(format!(
            "http://{}/api/admin/tenants/999999999999/overview?month=2099-04",
            addr
        ))
        .header("Cookie", &cookie)
        .send()
        .await?;
    assert_eq!(missing.status(), reqwest::StatusCode::NOT_FOUND);

    srv.abort();
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind(&[admin_id, finance_id])
        .execute(&pool)
        .await;
    Ok(())
}

#[tokio::test]
#[ignore = "butuh TEST_DATABASE_URL"]
async fn test_tenant_detail_overview_daily_log_void_midnight_and_pagination(
) -> Result<(), Box<dyn std::error::Error>> {
    let (pool, cfg) = get_test_pool_and_cfg().await;
    let uid = unique_id();

    let admin_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('admin'::user_role, $1, 'dummy', 'Admin Detail Full', true) RETURNING id",
    )
    .bind(format!("admin_detail_full_{}", uid))
    .fetch_one(&pool)
    .await?;
    let finance_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, username, password_hash, display_name, is_active) VALUES ('finance'::user_role, $1, 'dummy', 'Petugas Finance', true) RETURNING id",
    )
    .bind(format!("finance_detail_full_{}", uid))
    .fetch_one(&pool)
    .await?;
    let tenant_id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (name, stall_location, owner_name, bank_name, bank_account, is_active) VALUES ($1, 'S-DETAIL', 'Owner Detail', 'BCA', '987654', true) RETURNING id",
    )
    .bind(format!("Stan Detail {}", uid))
    .fetch_one(&pool)
    .await?;
    let cashier_user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (role, tenant_id, username, password_hash, display_name) VALUES ('tenant'::user_role, $1, $2, 'dummy', 'Kasir Detail') RETURNING id",
    )
    .bind(tenant_id)
    .bind(format!("kasir_detail_{}", uid))
    .fetch_one(&pool)
    .await?;

    let device_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO tenant_devices (user_id, device_key_hash, label, approved_by, approved_at, last_seen_at)
        VALUES ($1, $2, 'HP Kasir Utama', $3, now(), now())
        RETURNING id
        "#,
    )
    .bind(cashier_user_id)
    .bind(format!("device-detail-{}", uid).into_bytes())
    .bind(admin_id)
    .fetch_one(&pool)
    .await?;

    let mut staff_ids = Vec::new();
    let staff_a = insert_staff(&pool, uid, 1, "Unit A").await?;
    staff_ids.push(staff_a);
    let staff_b = insert_staff(&pool, uid, 2, "Unit B").await?;
    staff_ids.push(staff_b);
    let staff_c = insert_staff(&pool, uid, 3, "Unit C").await?;
    staff_ids.push(staff_c);
    let staff_d = insert_staff(&pool, uid, 4, "Unit D").await?;
    staff_ids.push(staff_d);
    let staff_e = insert_staff(&pool, uid, 5, "Unit E").await?;
    staff_ids.push(staff_e);

    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let at = |y: i32, m: u32, d: u32, h: u32, mi: u32, s: u32| {
        let local = NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(h, mi, s)
            .unwrap();
        local.and_local_timezone(wib).unwrap().with_timezone(&Utc)
    };

    insert_voucher(
        &pool,
        staff_a,
        tenant_id,
        cashier_user_id,
        NaiveDate::from_ymd_opt(2099, 4, 10).unwrap(),
        at(2099, 4, 10, 10, 0, 0),
        "used",
        5000,
        None,
        &format!("u{}", uid),
    )
    .await?;
    insert_voucher(
        &pool,
        staff_b,
        tenant_id,
        cashier_user_id,
        NaiveDate::from_ymd_opt(2099, 4, 10).unwrap(),
        at(2099, 4, 10, 11, 0, 0),
        "void",
        5000,
        Some("Scan ganda"),
        &format!("u{}", uid),
    )
    .await?;
    insert_voucher(
        &pool,
        staff_e,
        tenant_id,
        cashier_user_id,
        NaiveDate::from_ymd_opt(2099, 4, 12).unwrap(),
        at(2099, 4, 12, 9, 0, 0),
        "used",
        5000,
        None,
        &format!("u{}", uid),
    )
    .await?;
    insert_voucher(
        &pool,
        staff_c,
        tenant_id,
        cashier_user_id,
        NaiveDate::from_ymd_opt(2099, 4, 30).unwrap(),
        at(2099, 4, 30, 23, 59, 59),
        "used",
        5000,
        None,
        &format!("u{}", uid),
    )
    .await?;
    insert_voucher(
        &pool,
        staff_d,
        tenant_id,
        cashier_user_id,
        NaiveDate::from_ymd_opt(2099, 5, 1).unwrap(),
        at(2099, 5, 1, 0, 0, 0),
        "used",
        5000,
        None,
        &format!("u{}", uid),
    )
    .await?;

    let mut june_staff_ids = Vec::new();
    for i in 0..55 {
        let sid = insert_staff(&pool, uid, 100 + i, "Unit Paging").await?;
        june_staff_ids.push(sid);
        let used_at = Utc
            .with_ymd_and_hms(2099, 6, 15, 2, 0, 0)
            .unwrap()
            + chrono::Duration::minutes(i as i64);
        insert_voucher(
            &pool,
            sid,
            tenant_id,
            cashier_user_id,
            NaiveDate::from_ymd_opt(2099, 6, 15).unwrap(),
            used_at,
            "used",
            5000,
            None,
            &format!("u{}", uid),
        )
        .await?;
    }
    staff_ids.extend(june_staff_ids);

    let payout_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO payouts (
            receipt_no, tenant_id, amount, status, created_by, created_at,
            confirmed_at, tenant_confirmed_by, tenant_device_id, tenant_confirmed_at
        )
        VALUES ($1, $2, 275000, 'confirmed'::payout_status, $3, now(), now(), $4, $5, now())
        RETURNING id
        "#,
    )
    .bind(format!("KW-DETAIL-{}", uid))
    .bind(tenant_id)
    .bind(finance_id)
    .bind(cashier_user_id)
    .bind(device_id)
    .fetch_one(&pool)
    .await?;
    let settlement_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, payout_id)
        VALUES ($1, $2, 55, 275000, 'paid'::settlement_status, $3)
        RETURNING id
        "#,
    )
    .bind(tenant_id)
    .bind(NaiveDate::from_ymd_opt(2099, 6, 15).unwrap())
    .bind(payout_id)
    .fetch_one(&pool)
    .await?;
    sqlx::query(
        "UPDATE vouchers SET settlement_id = $1 WHERE used_by_tenant_id = $2 AND voucher_date = $3",
    )
    .bind(settlement_id)
    .bind(tenant_id)
    .bind(NaiveDate::from_ymd_opt(2099, 6, 15).unwrap())
    .execute(&pool)
    .await?;

    let app = build_app(pool.clone(), cfg.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let admin_cookie = crypto::encode_admin_session(
        &cfg.qr_key,
        &crypto::AdminSession {
            user_id: admin_id,
            display_name: "Admin Detail Full".to_string(),
            role: "admin".to_string(),
            session_version: 1,
        },
        Utc::now().timestamp() + 3600,
    );
    let cookie = format!("admin_sess={}", admin_cookie);
    let client = reqwest::Client::new();

    let overview_res = client
        .get(format!(
            "http://{}/api/admin/tenants/{}/overview?month=2099-04",
            addr, tenant_id
        ))
        .header("Cookie", &cookie)
        .send()
        .await?;
    assert_eq!(overview_res.status(), reqwest::StatusCode::OK);
    let overview_text = overview_res.text().await?;
    assert!(!overview_text.contains("short_code"));
    assert!(!overview_text.contains("qr_payload"));
    let overview: serde_json::Value = serde_json::from_str(&overview_text)?;

    assert_eq!(overview["kpi"]["scan_count"], 3);
    assert_eq!(overview["kpi"]["total_amount"], 15000);
    assert_eq!(overview["kpi"]["void_count"], 1);
    assert_eq!(overview["finance"]["arrears_total_amount"], 15000);

    let daily_log = overview["daily_log"].as_array().unwrap();
    let expected_weekdays = {
        let mut count = 0;
        let mut d = NaiveDate::from_ymd_opt(2099, 4, 1).unwrap();
        while d.month() == 4 {
            if !matches!(d.weekday(), Weekday::Sat | Weekday::Sun) {
                count += 1;
            }
            d += chrono::Duration::days(1);
        }
        count
    };
    assert!(daily_log.len() <= expected_weekdays && daily_log.len() >= expected_weekdays - 5);
    assert!(daily_log.iter().any(|row| {
        row["scan_count"] == 0 && row["amount"] == 0 && row["void_count"] == 0
    }));
    let april_10 = daily_log
        .iter()
        .find(|row| row["date"] == "2099-04-10")
        .expect("tanggal 10 April harus ada di log harian");
    assert_eq!(april_10["scan_count"], 1);
    assert_eq!(april_10["amount"], 5000);
    assert_eq!(april_10["void_count"], 1);
    assert_eq!(april_10["items"].as_array().unwrap().len(), 2);

    let may_res = client
        .get(format!(
            "http://{}/api/admin/tenants/{}/overview?month=2099-05",
            addr, tenant_id
        ))
        .header("Cookie", &cookie)
        .send()
        .await?;
    assert_eq!(may_res.status(), reqwest::StatusCode::OK);
    let may: serde_json::Value = may_res.json().await?;
    assert_eq!(may["kpi"]["scan_count"], 1);
    assert_eq!(may["kpi"]["total_amount"], 5000);

    let tx_res = client
        .get(format!(
            "http://{}/api/admin/tenants/{}/transactions?month=2099-04",
            addr, tenant_id
        ))
        .header("Cookie", &cookie)
        .send()
        .await?;
    assert_eq!(tx_res.status(), reqwest::StatusCode::OK);
    let tx_text = tx_res.text().await?;
    assert!(!tx_text.contains("short_code"));
    assert!(!tx_text.contains("qr_payload"));
    let tx: serde_json::Value = serde_json::from_str(&tx_text)?;
    assert_eq!(tx["total"], 4);
    let tx_list = tx["transactions"].as_array().unwrap();
    let void_tx = tx_list
        .iter()
        .find(|t| t["voided"] == true)
        .expect("transaksi void harus tampil");
    assert_eq!(void_tx["status"], "void");
    assert_eq!(void_tx["void_reason"], "Scan ganda");
    assert!(void_tx["used_at"].as_str().unwrap().contains("+07:00"));
    assert!(!tx_list.iter().any(|t| {
        t["staff_name"].as_str().unwrap_or("") == format!("Penerima Detail 4-{}", uid)
    }));

    let search_res = client
        .get(format!(
            "http://{}/api/admin/tenants/{}/transactions?month=2099-04&q=Penerima%20Detail%201-{}",
            addr, tenant_id, uid
        ))
        .header("Cookie", &cookie)
        .send()
        .await?;
    let search: serde_json::Value = search_res.json().await?;
    assert_eq!(search["total"], 1);

    let page1_res = client
        .get(format!(
            "http://{}/api/admin/tenants/{}/transactions?month=2099-06&page=1",
            addr, tenant_id
        ))
        .header("Cookie", &cookie)
        .send()
        .await?;
    let page1: serde_json::Value = page1_res.json().await?;
    assert_eq!(page1["total"], 55);
    assert_eq!(page1["pages"], 2);
    assert_eq!(page1["transactions"].as_array().unwrap().len(), 50);
    let first_tx = &page1["transactions"][0];
    assert_eq!(first_tx["device_label"], "HP Kasir Utama");
    assert_eq!(first_tx["receipt_no"], format!("KW-DETAIL-{}", uid));

    let page2_res = client
        .get(format!(
            "http://{}/api/admin/tenants/{}/transactions?month=2099-06&page=2",
            addr, tenant_id
        ))
        .header("Cookie", &cookie)
        .send()
        .await?;
    let page2: serde_json::Value = page2_res.json().await?;
    assert_eq!(page2["transactions"].as_array().unwrap().len(), 5);

    let payout_res = client
        .get(format!(
            "http://{}/api/admin/tenants/{}/payouts?month=2099-06",
            addr, tenant_id
        ))
        .header("Cookie", &cookie)
        .send()
        .await?;
    assert_eq!(payout_res.status(), reqwest::StatusCode::OK);
    let payout_text = payout_res.text().await?;
    assert!(!payout_text.contains("short_code"));
    assert!(!payout_text.contains("qr_payload"));
    let payout_json: serde_json::Value = serde_json::from_str(&payout_text)?;
    assert_eq!(payout_json["total"], 1);
    let payout = &payout_json["payouts"][0];
    assert_eq!(payout["receipt_no"], format!("KW-DETAIL-{}", uid));
    assert_eq!(payout["officer"], "Petugas Finance");
    assert_eq!(payout["dates"][0]["date"], "2099-06-15");
    assert!(payout["confirmed_at"].is_string());

    srv.abort();
    let _ = sqlx::query("DELETE FROM vouchers WHERE used_by_tenant_id = $1")
        .bind(tenant_id)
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
    let _ = sqlx::query("DELETE FROM tenant_devices WHERE user_id = $1")
        .bind(cashier_user_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE tenant_id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM staff WHERE id = ANY($1)")
        .bind(&staff_ids)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind(&[admin_id, finance_id])
        .execute(&pool)
        .await;
    Ok(())
}
