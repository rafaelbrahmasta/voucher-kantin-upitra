use chrono::{Datelike, FixedOffset, NaiveDate, Utc, Weekday};
use sqlx::{PgPool, Row};

use crate::config::Config;
use crate::{crypto, db, issuer};

struct DemoStallSeed {
    name: &'static str,
    stall: &'static str,
    owner: &'static str,
    bank_name: &'static str,
    bank_account: &'static str,
    menu_category: &'static str,
    description: &'static str,
    contact_phone: &'static str,
}

const DEMO_STALLS: [DemoStallSeed; 3] = [
    DemoStallSeed {
        name: "Ayam Gunting",
        stall: "Stan 01 — Pujasera Utama",
        owner: "Bu Maya Sari",
        bank_name: "BCA",
        bank_account: "8810023111",
        menu_category: "Makanan Berat",
        description: "Ayam crispy gunting bumbu tabur, rice bowl, dan paket hemat kampus.",
        contact_phone: "0812-3456-7801",
    },
    DemoStallSeed {
        name: "Es Teh Nusantara",
        stall: "Stan 02 — Pujasera Utama",
        owner: "Mas Dimas Pratama",
        bank_name: "BRI",
        bank_account: "009201044312501",
        menu_category: "Minuman & Camilan",
        description: "Aneka es teh rempah, kopi susu gula aren, dan camilan sore.",
        contact_phone: "0812-3456-7802",
    },
    DemoStallSeed {
        name: "Bakso Mas Budi",
        stall: "Stan 03 — Pujasera Utama",
        owner: "Pak Budi Santoso",
        bank_name: "Mandiri",
        bank_account: "1370019283741",
        menu_category: "Makanan Berkuah",
        description: "Bakso urat kuah kaldu, mie ayam pangsit, dan soto hangat.",
        contact_phone: "0812-3456-7803",
    },
];

fn recent_past_workdays(today: NaiveDate, holidays: &[NaiveDate], count: usize) -> Vec<NaiveDate> {
    let mut out = Vec::with_capacity(count);
    let mut cursor = today - chrono::Duration::days(1);
    let mut guard = 0;
    while out.len() < count && guard < 30 {
        guard += 1;
        let is_weekend = matches!(cursor.weekday(), Weekday::Sat | Weekday::Sun);
        if !is_weekend && !holidays.contains(&cursor) {
            out.push(cursor);
        }
        cursor -= chrono::Duration::days(1);
    }
    out
}

async fn ensure_tenant_seed(pool: &PgPool, seed: &DemoStallSeed) -> Result<i64, sqlx::Error> {
    let _ = sqlx::query(
        r#"
        INSERT INTO tenants (
            name, stall_location, owner_name, bank_name, bank_account, is_active,
            description, menu_category, open_hours, contact_phone
        )
        VALUES ($1, $2, $3, $4, $5, true, $6, $7, '10:00 – 16:00 WIB', $8)
        ON CONFLICT (name) DO NOTHING
        "#,
    )
    .bind(seed.name)
    .bind(seed.stall)
    .bind(seed.owner)
    .bind(seed.bank_name)
    .bind(seed.bank_account)
    .bind(seed.description)
    .bind(seed.menu_category)
    .bind(seed.contact_phone)
    .execute(pool)
    .await?;

    let tenant_id: i64 = sqlx::query_scalar("SELECT id FROM tenants WHERE name = $1")
        .bind(seed.name)
        .fetch_one(pool)
        .await?;

    let _ = sqlx::query(
        r#"
        INSERT INTO users (role, tenant_id, username, password_hash, display_name)
        SELECT 'tenant', $1, 'hp-tenant-' || $1, '!', $2
        WHERE NOT EXISTS (
            SELECT 1 FROM users WHERE tenant_id = $1 AND role = 'tenant'
        )
        ON CONFLICT (username) DO NOTHING
        "#,
    )
    .bind(tenant_id)
    .bind(seed.name)
    .execute(pool)
    .await?;

    Ok(tenant_id)
}

async fn ensure_demo_staff(
    pool: &PgPool,
    nip: &str,
    name: &str,
    email: &str,
    unit: &str,
    is_active: bool,
) -> Result<i64, sqlx::Error> {
    let _ = sqlx::query(
        r#"
        INSERT INTO staff (nip, name, email, unit, is_active, auto_issue)
        VALUES ($1, $2, $3, $4, $5, $5)
        ON CONFLICT (email) DO NOTHING
        "#,
    )
    .bind(nip)
    .bind(name)
    .bind(email)
    .bind(unit)
    .bind(is_active)
    .execute(pool)
    .await?;

    sqlx::query_scalar("SELECT id FROM staff WHERE email = $1")
        .bind(email)
        .fetch_one(pool)
        .await
}

async fn ensure_ready_settlement_for_tenant(
    pool: &PgPool,
    short_key: &[u8],
    tenant_id: i64,
    business_date: NaiveDate,
    staff_ids: &[i64],
) -> Result<(), sqlx::Error> {
    let has_settlement: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM settlements WHERE tenant_id = $1 AND business_date = $2)",
    )
    .bind(tenant_id)
    .bind(business_date)
    .fetch_one(pool)
    .await?;
    if has_settlement {
        return Ok(());
    }

    let Some(tenant_user_id) = db::get_tenant_user_id(pool, tenant_id).await? else {
        return Ok(());
    };

    let (valid_from, valid_until) = issuer::calculate_voucher_validity_for_mode(business_date, true);
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let used_at = business_date
        .and_hms_opt(12, 15, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap()
        .with_timezone(&Utc);
    let date_str = business_date.format("%Y-%m-%d").to_string();

    let mut tx = pool.begin().await?;
    let mut voucher_ids = Vec::new();
    let mut total_amount: i32 = 0;

    for (idx, &sid) in staff_ids.iter().enumerate() {
        let already: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM vouchers WHERE staff_id = $1 AND voucher_date = $2",
        )
        .bind(sid)
        .bind(business_date)
        .fetch_optional(&mut *tx)
        .await?;
        if already.is_some() {
            continue;
        }

        let tok = crypto::generate_token();
        let tok_hash = crypto::hash_token(&tok);
        let sc = crypto::generate_short_code();
        let raw_sc = sc.replace('-', "");
        let sc_hash = crypto::short_code_hash(short_key, &date_str, &raw_sc);

        let vid: i64 = sqlx::query_scalar(
            r#"
            INSERT INTO vouchers (
                staff_id, voucher_date, amount, token_hash, short_code_hash,
                valid_from, valid_until, status, used_at, used_by_tenant_id, scanned_by_user_id
            )
            VALUES ($1, $2, 5000, $3, $4, $5, $6, 'used', $7, $8, $9)
            RETURNING id
            "#,
        )
        .bind(sid)
        .bind(business_date)
        .bind(&tok_hash)
        .bind(&sc_hash)
        .bind(valid_from)
        .bind(valid_until)
        .bind(used_at + chrono::Duration::minutes(idx as i64 * 3))
        .bind(tenant_id)
        .bind(tenant_user_id)
        .fetch_one(&mut *tx)
        .await?;

        voucher_ids.push(vid);
        total_amount += 5000;
    }

    if voucher_ids.is_empty() {
        tx.rollback().await?;
        return Ok(());
    }

    let settlement_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO settlements (tenant_id, business_date, voucher_count, total_amount, status, closed_at)
        VALUES ($1, $2, $3, $4, 'ready'::settlement_status, now())
        ON CONFLICT (tenant_id, business_date) DO NOTHING
        RETURNING id
        "#,
    )
    .bind(tenant_id)
    .bind(business_date)
    .bind(voucher_ids.len() as i32)
    .bind(total_amount)
    .fetch_optional(&mut *tx)
    .await?
    .unwrap_or(0);

    if settlement_id > 0 {
        sqlx::query("UPDATE vouchers SET settlement_id = $1 WHERE id = ANY($2)")
            .bind(settlement_id)
            .bind(&voucher_ids)
            .execute(&mut *tx)
            .await?;
    }

    tx.commit().await?;
    Ok(())
}

async fn ensure_pending_payout_for_tenant(
    pool: &PgPool,
    short_key: &[u8],
    tenant_id: i64,
    business_date: NaiveDate,
    staff_ids: &[i64],
) -> Result<(), sqlx::Error> {
    let has_pending: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM payouts WHERE tenant_id = $1 AND status = 'pending')",
    )
    .bind(tenant_id)
    .fetch_one(pool)
    .await?;
    if has_pending {
        return Ok(());
    }

    let has_settlement: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM settlements WHERE tenant_id = $1 AND business_date = $2)",
    )
    .bind(tenant_id)
    .bind(business_date)
    .fetch_one(pool)
    .await?;
    if has_settlement {
        return Ok(());
    }

    let officer_id: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM users WHERE role IN ('finance', 'admin') AND is_active = true ORDER BY (role = 'finance') DESC, id ASC LIMIT 1",
    )
    .fetch_optional(pool)
    .await?;
    let Some(created_by) = officer_id else {
        return Ok(());
    };

    ensure_ready_settlement_for_tenant(pool, short_key, tenant_id, business_date, staff_ids).await?;

    let mut tx = pool.begin().await?;
    let s_row = sqlx::query(
        r#"
        SELECT id, voucher_count, total_amount
        FROM settlements
        WHERE tenant_id = $1 AND business_date = $2 AND status = 'ready' AND payout_id IS NULL
        FOR UPDATE
        "#,
    )
    .bind(tenant_id)
    .bind(business_date)
    .fetch_optional(&mut *tx)
    .await?;

    let Some(sr) = s_row else {
        tx.rollback().await?;
        return Ok(());
    };
    let settlement_id: i64 = sr.get("id");
    let count: i32 = sr.get("voucher_count");
    let total_amount: i32 = sr.get("total_amount");

    let payout_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO payouts (tenant_id, amount, status, created_by)
        VALUES ($1, $2, 'pending'::payout_status, $3)
        RETURNING id
        "#,
    )
    .bind(tenant_id)
    .bind(total_amount)
    .bind(created_by)
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query("UPDATE settlements SET payout_id = $2 WHERE id = $1")
        .bind(settlement_id)
        .bind(payout_id)
        .execute(&mut *tx)
        .await?;

    db::write_audit_log_tx(
        &mut tx,
        Some(created_by),
        "PAYOUT_CLAIM",
        None,
        serde_json::json!({
            "tenant_id": tenant_id,
            "business_date": business_date.to_string(),
            "business_dates": [business_date.to_string()],
            "payout_id": payout_id,
            "settlement_id": settlement_id,
            "voucher_count": count,
            "total_amount": total_amount,
            "demo_seed": true,
        }),
        Some("Seed simulasi pencairan menunggu konfirmasi (Mode Demo)"),
        None,
    )
    .await?;

    tx.commit().await?;
    Ok(())
}

/// Mengisi data simulasi Mode Demo secara idempoten (HANYA berjalan jika `DEMO_MODE=true && APP_ENV=dev`).
pub async fn ensure_demo_seed(pool: &PgPool, cfg: &Config) -> Result<(), String> {
    if !cfg.demo_mode || cfg.env != "dev" {
        return Ok(());
    }

    // 1. Pastikan Master Pairing Code tersedia
    if db::get_master_pairing(pool, &cfg.qr_key)
        .await
        .map_err(|e| format!("Gagal cek master pairing: {}", e))?
        .is_none()
    {
        db::generate_master_pairing(pool, &cfg.qr_key, None)
            .await
            .map_err(|e| format!("Gagal membuat master pairing awal: {}", e))?;
    }

    // 2. Seed 3 stan kantin aktif
    let mut tenant_ids = Vec::with_capacity(DEMO_STALLS.len());
    for s in &DEMO_STALLS {
        let tid = ensure_tenant_seed(pool, s)
            .await
            .map_err(|e| format!("Gagal seed stan demo '{}': {}", s.name, e))?;
        tenant_ids.push(tid);
    }

    // 3. Seed 4 staf aktif + voucher siap scan hari ini
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = Utc::now().with_timezone(&wib).date_naive();
    let date_str = today.format("%Y-%m-%d").to_string();
    let (valid_from, valid_until) = issuer::calculate_voucher_validity_for_mode(today, true);

    let active_staff_specs = [
        ("DEMO-D01", "Dr. Nadia Kartika", "demo.dosen1@upitra.ac.id", "Fakultas Teknik"),
        ("DEMO-D02", "Ir. Hendra Wijaya", "demo.dosen2@upitra.ac.id", "Sistem Informasi"),
        ("DEMO-T01", "Sari Rahmawati", "demo.tendik1@upitra.ac.id", "Biro Akademik"),
        ("DEMO-T02", "Bambang Nugroho", "demo.tendik2@upitra.ac.id", "Biro Umum"),
    ];

    for (nip, name, email, unit) in active_staff_specs {
        let sid = ensure_demo_staff(pool, nip, name, email, unit, true)
            .await
            .map_err(|e| format!("Gagal seed staf demo: {}", e))?;
        let exists_today: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM vouchers WHERE staff_id = $1 AND voucher_date = $2)",
        )
        .bind(sid)
        .bind(today)
        .fetch_one(pool)
        .await
        .map_err(|e| format!("Gagal cek voucher hari ini: {}", e))?;

        if !exists_today {
            let tok = crypto::generate_token();
            let tok_hash = crypto::hash_token(&tok);
            let sc = crypto::generate_short_code();
            let sc_hash = crypto::short_code_hash(&cfg.short_key, &date_str, &sc.replace('-', ""));
            let _ = sqlx::query(
                r#"
                INSERT INTO vouchers (
                    staff_id, voucher_date, amount, token_hash, short_code_hash,
                    valid_from, valid_until, status
                )
                VALUES ($1, $2, 5000, $3, $4, $5, $6, 'issued')
                ON CONFLICT (staff_id, voucher_date) DO NOTHING
                "#,
            )
            .bind(sid)
            .bind(today)
            .bind(&tok_hash)
            .bind(&sc_hash)
            .bind(valid_from)
            .bind(valid_until)
            .execute(pool)
            .await;
        }
    }

    // 4. Staf riwayat khusus untuk simulasi tagihan "Siap cair" & "Menunggu konfirmasi"
    let hist_staff_specs: [(&str, &str); 10] = [
        ("Ahmad Rizki", "Fakultas Teknik"),
        ("Siti Nurhaliza", "Fakultas Ekonomi"),
        ("Bambang Wijaya", "Fakultas Hukum"),
        ("Dewi Lestari", "Fakultas Kedokteran"),
        ("Eko Prasetyo", "Fakultas MIPA"),
        ("Fitriani", "Fakultas Teknik"),
        ("Gunawan Hidayat", "Fakultas Ekonomi"),
        ("Hesti Purnama", "Fakultas Hukum"),
        ("Irfan Maulana", "Fakultas MIPA"),
        ("Kartika Sari", "Fakultas Kedokteran"),
    ];
    let mut hist_staff_a = Vec::new();
    let mut hist_staff_b = Vec::new();
    let mut hist_staff_c = Vec::new();
    for (idx, (hist_name, hist_unit)) in hist_staff_specs.iter().enumerate() {
        let i = idx + 1;
        let sid = ensure_demo_staff(
            pool,
            &format!("DEMO-HIST-{:02}", i),
            hist_name,
            &format!("demo.hist{}@upitra.ac.id", i),
            hist_unit,
            false,
        )
        .await
        .map_err(|e| format!("Gagal seed staf riwayat: {}", e))?;
        if i <= 4 {
            hist_staff_a.push(sid);
        } else if i <= 7 {
            hist_staff_b.push(sid);
        } else {
            hist_staff_c.push(sid);
        }
    }

    let holidays: Vec<NaiveDate> =
        sqlx::query_scalar("SELECT date FROM holidays WHERE date >= $1 - 35 AND date <= $1")
            .bind(today)
            .fetch_all(pool)
            .await
            .unwrap_or_default();
    let workdays = recent_past_workdays(today, &holidays, 2);

    if let Some(&d_ready) = workdays.first() {
        let _ = ensure_ready_settlement_for_tenant(pool, &cfg.short_key, tenant_ids[0], d_ready, &hist_staff_a).await;
        let _ = ensure_ready_settlement_for_tenant(pool, &cfg.short_key, tenant_ids[2], d_ready, &hist_staff_b).await;
    }
    if let Some(&d_pending) = workdays.get(1).or_else(|| workdays.first()) {
        let _ =
            ensure_pending_payout_for_tenant(pool, &cfg.short_key, tenant_ids[1], d_pending, &hist_staff_c).await;
    }

    Ok(())
}
