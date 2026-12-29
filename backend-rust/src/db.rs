use crate::crypto::{self, generate_pairing_code, hash_pairing_code};
use crate::models::*;
use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, Utc};
use sqlx::{PgPool, Row};

pub async fn create_pool(database_url: &str) -> Result<PgPool, sqlx::Error> {
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(20)
        .connect(database_url)
        .await?;

    // Pastikan skema migrasi tabel & kolom pendukung sudah terpasang
    run_auto_migrations(&pool).await?;

    Ok(pool)
}

pub async fn run_auto_migrations(pool: &PgPool) -> Result<(), sqlx::Error> {
    // 0002_admin_master DDL
    sqlx::query("ALTER TABLE tenants ADD COLUMN IF NOT EXISTS access_hash bytea;")
        .execute(pool)
        .await?;
    sqlx::query(
        "ALTER TABLE tenants ADD COLUMN IF NOT EXISTS session_version integer NOT NULL DEFAULT 1;",
    )
    .execute(pool)
    .await?;
    sqlx::query("ALTER TABLE tenants ADD COLUMN IF NOT EXISTS updated_at timestamptz NOT NULL DEFAULT now();").execute(pool).await?;
    sqlx::query("CREATE UNIQUE INDEX IF NOT EXISTS tenants_access_hash_uq ON tenants (access_hash) WHERE access_hash IS NOT NULL;").execute(pool).await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS menu_items (
            id           bigserial PRIMARY KEY,
            tenant_id    bigint      NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
            name         text        NOT NULL CHECK (length(name) BETWEEN 1 AND 80),
            price        integer     NOT NULL CHECK (price >= 0),
            is_available boolean     NOT NULL DEFAULT true,
            sort_order   integer     NOT NULL DEFAULT 0,
            created_at   timestamptz NOT NULL DEFAULT now(),
            updated_at   timestamptz NOT NULL DEFAULT now()
        );
    "#,
    )
    .execute(pool)
    .await?;

    let _ = sqlx::query("CREATE INDEX IF NOT EXISTS menu_items_tenant_idx ON menu_items (tenant_id, sort_order, name);").execute(pool).await;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS voucher_items (
            id           bigserial PRIMARY KEY,
            voucher_id   bigint  NOT NULL REFERENCES vouchers(id) ON DELETE CASCADE,
            menu_item_id bigint  REFERENCES menu_items(id) ON DELETE SET NULL,
            name         text    NOT NULL,
            price        integer NOT NULL CHECK (price >= 0),
            qty          integer NOT NULL CHECK (qty BETWEEN 1 AND 20)
        );
    "#,
    )
    .execute(pool)
    .await?;

    let _ = sqlx::query(
        "CREATE INDEX IF NOT EXISTS voucher_items_voucher_idx ON voucher_items (voucher_id);",
    )
    .execute(pool)
    .await;

    // Kolom short_code dan qr_payload untuk pengecekan serial number & QR di portal admin
    let _ = sqlx::query("ALTER TABLE vouchers ADD COLUMN IF NOT EXISTS short_code varchar(30);")
        .execute(pool)
        .await;
    let _ = sqlx::query("ALTER TABLE vouchers ADD COLUMN IF NOT EXISTS qr_payload text;")
        .execute(pool)
        .await;

    // T-1: Tambah 'transferred' ke tipe enum payout_status.
    // Catatan: 'transferred' adalah nama enum historis yang setara dengan 'confirmed'
    // pada proposal. Nilainya sengaja TIDAK di-rename agar kompatibel dengan data lama.
    let _ = sqlx::query("ALTER TYPE payout_status ADD VALUE IF NOT EXISTS 'transferred';")
        .execute(pool)
        .await;

    // K-1: Hapus akun legacy dengan format password plain:
    let _ = sqlx::query("DELETE FROM users WHERE password_hash LIKE 'plain:%';")
        .execute(pool)
        .await;

    // 0003_admin_login DDL (Constraint users fleksibel)
    let _ = sqlx::query("ALTER TABLE users DROP CONSTRAINT IF EXISTS users_check;")
        .execute(pool)
        .await;
    let _ = sqlx::query(
        r#"
        ALTER TABLE users ADD CONSTRAINT users_check CHECK (
          (role = 'tenant'
             AND tenant_id     IS NOT NULL
             AND username      IS NOT NULL
             AND password_hash IS NOT NULL
             AND microsoft_oid IS NULL)
          OR
          (role <> 'tenant'
             AND tenant_id IS NULL
             AND (password_hash IS NOT NULL OR microsoft_oid IS NOT NULL))
        );
    "#,
    )
    .execute(pool)
    .await;

    // K-1: Buat admin awal HANYA jika dispesifikasikan via ENV (INIT_ADMIN_PASSWORD) dan belum ada admin
    if let Ok(init_pass) = std::env::var("INIT_ADMIN_PASSWORD") {
        let admin_count: (i64,) = sqlx::query_as("SELECT count(*) FROM users WHERE role = 'admin'")
            .fetch_one(pool)
            .await
            .unwrap_or((0,));
        if admin_count.0 == 0 && init_pass.len() >= 8 {
            if let Ok(hash) = crate::crypto::hash_password(&init_pass) {
                let _ = sqlx::query(
                    r#"
                    INSERT INTO users (role, username, password_hash, display_name, is_active)
                    VALUES ('admin'::user_role, 'admin.it', $1, 'Admin Super IT', true)
                    ON CONFLICT (username) DO NOTHING;
                "#,
                )
                .bind(hash)
                .execute(pool)
                .await;
                tracing::info!("Akun Admin Super IT awal berhasil diinisialisasi secara aman via INIT_ADMIN_PASSWORD.");
            }
        }
    }

    // 0005_employees DDL (Tabel employees & relasi opsional di staff / vouchers)
    let _ = sqlx::query(
        r#"
        DO $$ BEGIN
          IF NOT EXISTS (SELECT 1 FROM pg_type WHERE typname = 'employee_category') THEN
            CREATE TYPE employee_category AS ENUM ('dosen_tetap', 'dosen_tidak_tetap', 'tendik');
          END IF;
        END $$;
    "#,
    )
    .execute(pool)
    .await;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS employees (
            id                   bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
            source_key           varchar(180) NOT NULL,
            nama_lengkap         varchar(200) NOT NULL,
            nama_ternormalisasi  varchar(200) NOT NULL DEFAULT '',
            kategori             employee_category NOT NULL,
            unit_kerja           varchar(150) NOT NULL DEFAULT '',
            fakultas             varchar(150) NOT NULL DEFAULT '',
            prodi                varchar(150) NOT NULL DEFAULT '',
            jabatan_fungsional   varchar(100) NOT NULL DEFAULT '',
            jabatan_struktural   varchar(150) NOT NULL DEFAULT '',
            nidn                 varchar(30),
            email                varchar(255),
            is_active            boolean NOT NULL DEFAULT true,
            nidn_pinjam          boolean NOT NULL DEFAULT false,
            perlu_tinjauan       boolean NOT NULL DEFAULT false,
            catatan_status       text NOT NULL DEFAULT '',
            created_at           timestamptz NOT NULL DEFAULT now(),
            updated_at           timestamptz NOT NULL DEFAULT now()
        );
    "#,
    )
    .execute(pool)
    .await?;

    // Tambah kolom baru jika tabel employees sudah ada dari run sebelumnya
    let _ = sqlx::query("ALTER TABLE employees ADD COLUMN IF NOT EXISTS nama_ternormalisasi varchar(200) NOT NULL DEFAULT '';").execute(pool).await;
    let _ = sqlx::query("ALTER TABLE employees ADD COLUMN IF NOT EXISTS unit_kerja varchar(150) NOT NULL DEFAULT '';").execute(pool).await;
    let _ = sqlx::query("ALTER TABLE employees ADD COLUMN IF NOT EXISTS nidn_pinjam boolean NOT NULL DEFAULT false;").execute(pool).await;
    let _ = sqlx::query("ALTER TABLE employees ADD COLUMN IF NOT EXISTS perlu_tinjauan boolean NOT NULL DEFAULT false;").execute(pool).await;
    let _ = sqlx::query(
        "ALTER TABLE employees ADD COLUMN IF NOT EXISTS catatan_status text NOT NULL DEFAULT '';",
    )
    .execute(pool)
    .await;

    let _ = sqlx::query(
        "CREATE UNIQUE INDEX IF NOT EXISTS employees_source_key_uq ON employees (source_key);",
    )
    .execute(pool)
    .await;
    // Catatan 2: Hapus UNIQUE global pada nama_ternormalisasi jika sempat terbuat, ganti index biasa
    let _ = sqlx::query("DROP INDEX IF EXISTS employees_nama_ternormalisasi_uq;")
        .execute(pool)
        .await;
    let _ = sqlx::query("CREATE INDEX IF NOT EXISTS employees_nama_ternormalisasi_idx ON employees (nama_ternormalisasi);").execute(pool).await;
    let _ =
        sqlx::query("CREATE INDEX IF NOT EXISTS employees_kategori_idx ON employees (kategori);")
            .execute(pool)
            .await;
    let _ = sqlx::query(
        "CREATE INDEX IF NOT EXISTS employees_unit_kerja_idx ON employees (unit_kerja);",
    )
    .execute(pool)
    .await;
    let _ =
        sqlx::query("CREATE INDEX IF NOT EXISTS employees_fakultas_idx ON employees (fakultas);")
            .execute(pool)
            .await;
    let _ = sqlx::query("CREATE INDEX IF NOT EXISTS employees_prodi_idx ON employees (prodi);")
        .execute(pool)
        .await;
    let _ =
        sqlx::query("CREATE INDEX IF NOT EXISTS employees_is_active_idx ON employees (is_active);")
            .execute(pool)
            .await;
    let _ = sqlx::query(
        "CREATE INDEX IF NOT EXISTS employees_nidn_pinjam_idx ON employees (nidn_pinjam);",
    )
    .execute(pool)
    .await;
    let _ = sqlx::query(
        "CREATE INDEX IF NOT EXISTS employees_perlu_tinjauan_idx ON employees (perlu_tinjauan);",
    )
    .execute(pool)
    .await;
    let _ = sqlx::query(
        "CREATE INDEX IF NOT EXISTS employees_nama_lower_idx ON employees (LOWER(nama_lengkap));",
    )
    .execute(pool)
    .await;

    let _ = sqlx::query("ALTER TABLE staff ADD COLUMN IF NOT EXISTS employee_id bigint REFERENCES employees(id) ON DELETE SET NULL;").execute(pool).await;
    let _ = sqlx::query("ALTER TABLE vouchers ADD COLUMN IF NOT EXISTS employee_id bigint REFERENCES employees(id) ON DELETE SET NULL;").execute(pool).await;

    ensure_outbox_and_auto_issue_migrations(pool).await?;
    ensure_payout_workflow_migrations(pool).await?;
    ensure_user_lockout_migrations(pool).await?;
    ensure_security_hardening_migrations(pool).await?;
    ensure_demo_and_profile_migrations(pool).await?;
    ensure_manual_approval_migrations(pool).await?;
    ensure_payout_confirmation_migrations(pool).await?;
    ensure_bank_change_rejection_migration(pool).await?;
    ensure_notification_ack_migrations(pool).await?;
    ensure_cleanup_demo_names_migration(pool).await?;

    Ok(())
}

/// 0015: bersihkan nama & unit "Demo" pada tabel `staff` agar riwayat terlihat realistis (idempoten).
pub async fn ensure_cleanup_demo_names_migration(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
        UPDATE staff
        SET name = CASE
            WHEN name = 'Peserta Riwayat Demo 1'  THEN 'Ahmad Rizki'
            WHEN name = 'Peserta Riwayat Demo 2'  THEN 'Siti Nurhaliza'
            WHEN name = 'Peserta Riwayat Demo 3'  THEN 'Bambang Wijaya'
            WHEN name = 'Peserta Riwayat Demo 4'  THEN 'Dewi Lestari'
            WHEN name = 'Peserta Riwayat Demo 5'  THEN 'Eko Prasetyo'
            WHEN name = 'Peserta Riwayat Demo 6'  THEN 'Fitriani'
            WHEN name = 'Peserta Riwayat Demo 7'  THEN 'Gunawan Hidayat'
            WHEN name = 'Peserta Riwayat Demo 8'  THEN 'Hesti Purnama'
            WHEN name = 'Peserta Riwayat Demo 9'  THEN 'Irfan Maulana'
            WHEN name = 'Peserta Riwayat Demo 10' THEN 'Kartika Sari'
            ELSE name
          END,
          unit = CASE
            WHEN name = 'Peserta Riwayat Demo 1'  THEN 'Fakultas Teknik'
            WHEN name = 'Peserta Riwayat Demo 2'  THEN 'Fakultas Ekonomi'
            WHEN name = 'Peserta Riwayat Demo 3'  THEN 'Fakultas Hukum'
            WHEN name = 'Peserta Riwayat Demo 4'  THEN 'Fakultas Kedokteran'
            WHEN name = 'Peserta Riwayat Demo 5'  THEN 'Fakultas MIPA'
            WHEN name = 'Peserta Riwayat Demo 6'  THEN 'Fakultas Teknik'
            WHEN name = 'Peserta Riwayat Demo 7'  THEN 'Fakultas Ekonomi'
            WHEN name = 'Peserta Riwayat Demo 8'  THEN 'Fakultas Hukum'
            WHEN name = 'Peserta Riwayat Demo 9'  THEN 'Fakultas MIPA'
            WHEN name = 'Peserta Riwayat Demo 10' THEN 'Fakultas Kedokteran'
            WHEN unit = 'Unit Demo UPITRA'        THEN 'Fakultas Teknik'
            ELSE unit
          END
        WHERE name LIKE 'Peserta Riwayat Demo %'
           OR unit = 'Unit Demo UPITRA';
        "#,
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// 0014: tabel status acknowledge notifikasi (Admin IT & Kasir).
pub async fn ensure_notification_ack_migrations(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS notification_ack (
            id         SERIAL PRIMARY KEY,
            role       TEXT NOT NULL,
            notif_type TEXT NOT NULL,
            ref_id     TEXT NOT NULL DEFAULT '',
            acked_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
            UNIQUE(role, notif_type, ref_id)
        );
        "#,
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS notification_ack_lookup_idx ON notification_ack (role, notif_type, ref_id);",
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// 0013: penanda notifikasi penolakan perubahan rekening bank untuk kasir.
pub async fn ensure_bank_change_rejection_migration(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query("ALTER TABLE tenants ADD COLUMN IF NOT EXISTS bank_change_rejected_at timestamptz;")
        .execute(pool)
        .await?;
    Ok(())
}

/// 0012: kolom bukti konfirmasi transfer payout (referensi, tanggal, bukti gambar).
pub async fn ensure_payout_confirmation_migrations(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
        ALTER TABLE payouts
            ADD COLUMN IF NOT EXISTS reference_no text,
            ADD COLUMN IF NOT EXISTS transfer_date date,
            ADD COLUMN IF NOT EXISTS proof_data text,
            ADD COLUMN IF NOT EXISTS proof_mime varchar(64);
        "#,
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// 0011: penanda persetujuan manual payout pending oleh Biro Keuangan.
pub async fn ensure_manual_approval_migrations(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "ALTER TABLE payouts ADD COLUMN IF NOT EXISTS approved_by_finance_manual boolean NOT NULL DEFAULT false;",
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// 0010: Master pairing global, master_devices, dan profil lengkap stan kantin.
pub async fn ensure_demo_and_profile_migrations(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS master_pairing_config (
            id             integer PRIMARY KEY DEFAULT 1 CHECK (id = 1),
            code_hash      bytea NOT NULL,
            code_encrypted text NOT NULL,
            code_version   integer NOT NULL DEFAULT 1,
            created_by     bigint REFERENCES users(id) ON DELETE SET NULL,
            created_at     timestamptz NOT NULL DEFAULT now(),
            updated_at     timestamptz NOT NULL DEFAULT now()
        );
        "#,
    )
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS master_devices (
            id                bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
            device_token_hash bytea NOT NULL UNIQUE,
            label             varchar(100) NOT NULL DEFAULT 'Perangkat Kasir',
            current_tenant_id bigint REFERENCES tenants(id) ON DELETE SET NULL,
            session_version   integer NOT NULL DEFAULT 1,
            approved_by       bigint REFERENCES users(id) ON DELETE SET NULL,
            approved_at       timestamptz NOT NULL DEFAULT now(),
            last_seen_at      timestamptz NOT NULL DEFAULT now(),
            revoked_at        timestamptz,
            user_agent        text NOT NULL DEFAULT '',
            ip                inet
        );
        "#,
    )
    .execute(pool)
    .await?;

    let _ = sqlx::query(
        "CREATE INDEX IF NOT EXISTS master_devices_active_idx ON master_devices (last_seen_at DESC) WHERE revoked_at IS NULL;",
    )
    .execute(pool)
    .await;

    sqlx::query("ALTER TABLE tenants ADD COLUMN IF NOT EXISTS description text NOT NULL DEFAULT '';")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE tenants ADD COLUMN IF NOT EXISTS menu_category varchar(80) NOT NULL DEFAULT '';")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE tenants ADD COLUMN IF NOT EXISTS open_hours varchar(60) NOT NULL DEFAULT '10:00 – 16:00 WIB';")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE tenants ADD COLUMN IF NOT EXISTS contact_phone varchar(40) NOT NULL DEFAULT '';")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE tenants ADD COLUMN IF NOT EXISTS logo_data bytea;")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE tenants ADD COLUMN IF NOT EXISTS logo_mime varchar(32);")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE tenants ADD COLUMN IF NOT EXISTS cover_data bytea;")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE tenants ADD COLUMN IF NOT EXISTS cover_mime varchar(32);")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE tenants ADD COLUMN IF NOT EXISTS is_open boolean NOT NULL DEFAULT true;")
        .execute(pool)
        .await?;
    sqlx::query("CREATE INDEX IF NOT EXISTS tenants_is_open_idx ON tenants (is_open)")
        .execute(pool)
        .await?;

    Ok(())
}

/// 0009: penguatan keamanan (masa berlaku pairing, versi sesi user, penanda ubah rekening, bersihkan kode polos).
pub async fn ensure_security_hardening_migrations(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query("ALTER TABLE tenants ADD COLUMN IF NOT EXISTS pairing_expires_at timestamptz;")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE tenants ADD COLUMN IF NOT EXISTS bank_change_pending boolean NOT NULL DEFAULT false;")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE tenants ADD COLUMN IF NOT EXISTS bank_changed_at timestamptz;")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE tenants ADD COLUMN IF NOT EXISTS bank_changed_by bigint REFERENCES users(id);")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE users ADD COLUMN IF NOT EXISTS session_version integer NOT NULL DEFAULT 1;")
        .execute(pool)
        .await?;
    // A6: bersihkan short_code dan qr_payload polos historis di tabel vouchers.
    let _ = sqlx::query(
        "UPDATE vouchers SET short_code = NULL, qr_payload = NULL WHERE short_code IS NOT NULL OR qr_payload IS NOT NULL;",
    )
    .execute(pool)
    .await;
    Ok(())
}

/// Pastikan kolom lockout akun pengguna (`failed_logins`, `locked_until`) tersedia.
/// Idempotent; aman dijalankan berulang pada database berisi data.
pub async fn ensure_user_lockout_migrations(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "ALTER TABLE users ADD COLUMN IF NOT EXISTS failed_logins smallint NOT NULL DEFAULT 0;",
    )
    .execute(pool)
    .await?;
    sqlx::query("ALTER TABLE users ADD COLUMN IF NOT EXISTS locked_until timestamptz;")
        .execute(pool)
        .await?;
    Ok(())
}

/// 0008: alur payout pending -> confirmed / disputed / cancelled + counter kwitansi.
/// Idempotent; aman dijalankan berulang pada database berisi data.
pub async fn ensure_payout_workflow_migrations(pool: &PgPool) -> Result<(), sqlx::Error> {
    // Nilai enum tambahan. ALTER TYPE ADD VALUE harus dijalankan di luar blok transaksi.
    if let Err(e) = sqlx::query("ALTER TYPE payout_status ADD VALUE IF NOT EXISTS 'cancelled';")
        .execute(pool)
        .await
    {
        tracing::warn!("Gagal menambah nilai enum payout_status 'cancelled': {}", e);
    }
    if let Err(e) = sqlx::query("ALTER TYPE payout_status ADD VALUE IF NOT EXISTS 'disputed';")
        .execute(pool)
        .await
    {
        tracing::warn!("Gagal menambah nilai enum payout_status 'disputed': {}", e);
    }

    sqlx::query(
        "CREATE UNIQUE INDEX IF NOT EXISTS payouts_one_pending_idx ON payouts (tenant_id) WHERE status = 'pending';",
    )
    .execute(pool)
    .await?;

    sqlx::query("ALTER TABLE payouts ADD COLUMN IF NOT EXISTS dispute_reason text;")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE payouts ADD COLUMN IF NOT EXISTS confirmed_at timestamptz;")
        .execute(pool)
        .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS payout_receipt_counters (
            business_date date PRIMARY KEY,
            last_value    integer NOT NULL DEFAULT 0 CHECK (last_value >= 0)
        );
        "#,
    )
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        CREATE OR REPLACE FUNCTION next_payout_receipt_seq(p_date date)
        RETURNS integer
        LANGUAGE plpgsql
        AS $$
        DECLARE
            v integer;
        BEGIN
            INSERT INTO payout_receipt_counters (business_date, last_value)
            VALUES (p_date, 1)
            ON CONFLICT (business_date)
            DO UPDATE SET last_value = payout_receipt_counters.last_value + 1
            RETURNING last_value INTO v;
            RETURN v;
        END;
        $$;
        "#,
    )
    .execute(pool)
    .await?;

    Ok(())
}

/// Menjalankan migrasi 0006 (kolom staff.auto_issue backfill 1x untuk staff lama + tabel email_outbox)
/// di schema PostgreSQL aktif saat ini. Idempotent & aman dipanggil berulang kali.
pub async fn ensure_outbox_and_auto_issue_migrations(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
        DO $$
        BEGIN
          IF NOT EXISTS (
            SELECT 1 FROM information_schema.columns
            WHERE table_schema = current_schema()
              AND table_name = 'staff'
              AND column_name = 'auto_issue'
          ) THEN
            ALTER TABLE staff ADD COLUMN auto_issue boolean NOT NULL DEFAULT false;
            UPDATE staff SET auto_issue = true WHERE employee_id IS NULL;
          END IF;
        END $$;
        "#,
    )
    .execute(pool)
    .await?;

    let _ = sqlx::query(
        "CREATE INDEX IF NOT EXISTS staff_active_auto_issue_idx ON staff (id) WHERE is_active = true AND auto_issue = true;",
    )
    .execute(pool)
    .await;

    let _ = sqlx::query(
        r#"
        DO $$ BEGIN
          IF NOT EXISTS (
            SELECT 1
            FROM pg_type t
            JOIN pg_namespace n ON n.oid = t.typnamespace
            WHERE t.typname = 'email_outbox_status'
              AND n.nspname = current_schema()
          ) THEN
            CREATE TYPE email_outbox_status AS ENUM ('pending', 'sending', 'sent', 'failed', 'skipped');
          END IF;
        END $$;
        "#,
    )
    .execute(pool)
    .await;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS email_outbox (
          id                 bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
          employee_id        bigint REFERENCES employees(id) ON DELETE SET NULL,
          staff_id           bigint REFERENCES staff(id) ON DELETE SET NULL,
          voucher_id         bigint REFERENCES vouchers(id) ON DELETE CASCADE,
          to_email           varchar(255) NOT NULL,
          subject            varchar(255) NOT NULL,
          body               text NOT NULL DEFAULT '',
          body_text          text NOT NULL DEFAULT '',
          inline_png_b64     text,
          inline_cid         varchar(100),
          status             email_outbox_status NOT NULL DEFAULT 'pending',
          attempts           integer NOT NULL DEFAULT 0,
          last_error         text NOT NULL DEFAULT '',
          provider           varchar(30) NOT NULL DEFAULT 'dry_run',
          graph_request_id   varchar(128),
          idempotency_key    varchar(220) NOT NULL UNIQUE,
          created_at         timestamptz NOT NULL DEFAULT now(),
          sent_at            timestamptz,
          next_attempt_at    timestamptz NOT NULL DEFAULT now(),
          sending_started_at timestamptz,
          body_purged_at     timestamptz
        );
        "#,
    )
    .execute(pool)
    .await?;

    let _ = sqlx::query("CREATE INDEX IF NOT EXISTS email_outbox_worker_idx ON email_outbox (status, next_attempt_at, id);").execute(pool).await;
    let _ = sqlx::query(
        "CREATE INDEX IF NOT EXISTS email_outbox_created_idx ON email_outbox (created_at DESC);",
    )
    .execute(pool)
    .await;
    let _ = sqlx::query(
        "CREATE INDEX IF NOT EXISTS email_outbox_voucher_idx ON email_outbox (voucher_id);",
    )
    .execute(pool)
    .await;
    let _ = sqlx::query("CREATE INDEX IF NOT EXISTS email_outbox_retention_idx ON email_outbox (sent_at) WHERE status = 'sent' AND body_purged_at IS NULL;").execute(pool).await;

    Ok(())
}

// ── Staff Queries ─────────────────────────────────────────────────

pub async fn list_staff(pool: &PgPool, q: Option<&str>) -> Result<Vec<Staff>, sqlx::Error> {
    let q_trimmed = q.unwrap_or("").trim();
    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let today = chrono::Utc::now().with_timezone(&wib).date_naive();

    if !q_trimmed.is_empty() {
        let pattern = format!("%{}%", q_trimmed.to_lowercase());
        let sql = r#"
            SELECT s.id, s.nip, s.name, s.email, s.unit, s.is_active, s.auto_issue, s.created_at,
                   v.id AS today_voucher_id,
                   v.status::text AS today_voucher_status,
                   (v.email_sent_at IS NOT NULL) AS today_voucher_email_sent,
                   v.used_at AS today_voucher_used_at,
                   t.name AS today_tenant_name
            FROM staff s
            LEFT JOIN vouchers v ON v.staff_id = s.id AND v.voucher_date = $2
            LEFT JOIN tenants t ON t.id = v.used_by_tenant_id
            WHERE LOWER(s.name) LIKE $1
               OR LOWER(COALESCE(s.nip, '')) LIKE $1
               OR LOWER(s.email) LIKE $1
               OR LOWER(s.unit) LIKE $1
            ORDER BY s.is_active DESC, s.name ASC
        "#;
        sqlx::query_as::<_, Staff>(sql)
            .bind(pattern)
            .bind(today)
            .fetch_all(pool)
            .await
    } else {
        let sql = r#"
            SELECT s.id, s.nip, s.name, s.email, s.unit, s.is_active, s.auto_issue, s.created_at,
                   v.id AS today_voucher_id,
                   v.status::text AS today_voucher_status,
                   (v.email_sent_at IS NOT NULL) AS today_voucher_email_sent,
                   v.used_at AS today_voucher_used_at,
                   t.name AS today_tenant_name
            FROM staff s
            LEFT JOIN vouchers v ON v.staff_id = s.id AND v.voucher_date = $1
            LEFT JOIN tenants t ON t.id = v.used_by_tenant_id
            ORDER BY s.is_active DESC, s.name ASC
        "#;
        sqlx::query_as::<_, Staff>(sql)
            .bind(today)
            .fetch_all(pool)
            .await
    }
}

pub async fn get_staff(pool: &PgPool, id: i64) -> Result<Option<Staff>, sqlx::Error> {
    let sql = r#"
        SELECT id, nip, name, email, unit, is_active, auto_issue, created_at,
               NULL::bigint AS today_voucher_id,
               NULL::text AS today_voucher_status,
               NULL::boolean AS today_voucher_email_sent,
               NULL::timestamptz AS today_voucher_used_at,
               NULL::text AS today_tenant_name
        FROM staff
        WHERE id = $1
    "#;
    sqlx::query_as::<_, Staff>(sql)
        .bind(id)
        .fetch_optional(pool)
        .await
}

pub async fn create_staff(pool: &PgPool, in_data: &StaffInput) -> Result<i64, sqlx::Error> {
    let nip_val = in_data
        .nip
        .as_ref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    let sql = r#"
        INSERT INTO staff (nip, name, email, unit, is_active, auto_issue)
        VALUES ($1, $2, $3, $4, $5, $6)
        RETURNING id
    "#;
    let row = sqlx::query(sql)
        .bind(nip_val)
        .bind(in_data.name.trim())
        .bind(in_data.email.trim().to_lowercase())
        .bind(in_data.unit.trim())
        .bind(in_data.is_active)
        .bind(in_data.auto_issue.unwrap_or(false))
        .fetch_one(pool)
        .await?;

    Ok(row.get("id"))
}

pub async fn update_staff(pool: &PgPool, id: i64, in_data: &StaffInput) -> Result<(), sqlx::Error> {
    let nip_val = in_data
        .nip
        .as_ref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    let sql = r#"
        UPDATE staff
        SET nip = $2, name = $3, email = $4, unit = $5, is_active = $6,
            auto_issue = COALESCE($7, auto_issue), updated_at = now()
        WHERE id = $1
    "#;
    sqlx::query(sql)
        .bind(id)
        .bind(nip_val)
        .bind(in_data.name.trim())
        .bind(in_data.email.trim().to_lowercase())
        .bind(in_data.unit.trim())
        .bind(in_data.is_active)
        .bind(in_data.auto_issue)
        .execute(pool)
        .await?;

    Ok(())
}

pub async fn toggle_staff(pool: &PgPool, id: i64) -> Result<bool, sqlx::Error> {
    let sql = r#"
        UPDATE staff
        SET is_active = NOT is_active, updated_at = now()
        WHERE id = $1
        RETURNING is_active
    "#;
    let row = sqlx::query(sql).bind(id).fetch_one(pool).await?;
    Ok(row.get("is_active"))
}

pub async fn delete_staff(pool: &PgPool, id: i64) -> Result<(), String> {
    // Cek apakah staf memiliki riwayat voucher di database
    let count: (i64,) = sqlx::query_as("SELECT count(*) FROM vouchers WHERE staff_id = $1")
        .bind(id)
        .fetch_one(pool)
        .await
        .map_err(|e| {
            tracing::error!("Gagal memeriksa riwayat voucher staf id={}: {}", id, e);
            "Gagal memeriksa riwayat transaksi staf di database.".to_string()
        })?;

    if count.0 > 0 {
        return Err(format!(
            "Dosen / Staf ini sudah memiliki {} riwayat voucher di sistem. Data tidak dapat dihapus permanen demi menjaga integritas laporan keuangan & audit transaksi kampus. Silakan gunakan tombol 'Nonaktifkan' (staf berstatus Nonaktif tidak akan menerima jatah voucher lagi).",
            count.0
        ));
    }

    sqlx::query("DELETE FROM staff WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| {
            tracing::error!("Gagal menghapus staf id={}: {}", id, e);
            "Gagal menghapus data staf dari database.".to_string()
        })?;

    Ok(())
}

// ── Tenants Queries ───────────────────────────────────────────────

pub async fn list_tenants(pool: &PgPool) -> Result<Vec<Tenant>, sqlx::Error> {
    let sql = r#"
        SELECT t.id, t.name, COALESCE(t.stall_location, '') AS stall_location,
               t.owner_name, t.bank_name, t.bank_account,
               t.is_active,
               t.is_open,
               (
                   (t.access_hash IS NOT NULL)
                   OR EXISTS (
                       SELECT 1 FROM tenant_devices d
                       JOIN users u ON u.id = d.user_id
                       WHERE u.tenant_id = t.id AND d.revoked_at IS NULL
                   )
                   OR EXISTS (
                       SELECT 1 FROM master_devices md
                       WHERE md.current_tenant_id = t.id AND md.revoked_at IS NULL
                   )
               ) AS has_device,
               COALESCE((SELECT count(*) FROM menu_items m WHERE m.tenant_id = t.id), 0) AS menu_count,
               t.bank_change_pending,
               t.bank_changed_at,
               t.description,
               t.menu_category,
               t.open_hours,
               t.contact_phone,
               (t.logo_data IS NOT NULL) AS has_logo,
               (t.cover_data IS NOT NULL) AS has_cover
        FROM tenants t
        ORDER BY t.is_active DESC, t.name ASC
    "#;
    sqlx::query_as::<_, Tenant>(sql).fetch_all(pool).await
}

pub async fn get_tenant(pool: &PgPool, id: i64) -> Result<Option<Tenant>, sqlx::Error> {
    let sql = r#"
        SELECT t.id, t.name, COALESCE(t.stall_location, '') AS stall_location,
               t.owner_name, t.bank_name, t.bank_account,
               t.is_active,
               t.is_open,
               (
                   (t.access_hash IS NOT NULL)
                   OR EXISTS (
                       SELECT 1 FROM tenant_devices d
                       JOIN users u ON u.id = d.user_id
                       WHERE u.tenant_id = t.id AND d.revoked_at IS NULL
                   )
                   OR EXISTS (
                       SELECT 1 FROM master_devices md
                       WHERE md.current_tenant_id = t.id AND md.revoked_at IS NULL
                   )
               ) AS has_device,
               COALESCE((SELECT count(*) FROM menu_items m WHERE m.tenant_id = t.id), 0) AS menu_count,
               t.bank_change_pending,
               t.bank_changed_at,
               t.description,
               t.menu_category,
               t.open_hours,
               t.contact_phone,
               (t.logo_data IS NOT NULL) AS has_logo,
               (t.cover_data IS NOT NULL) AS has_cover
        FROM tenants t
        WHERE t.id = $1
    "#;
    sqlx::query_as::<_, Tenant>(sql)
        .bind(id)
        .fetch_optional(pool)
        .await
}

pub async fn create_tenant(pool: &PgPool, in_data: &TenantInput) -> Result<i64, sqlx::Error> {
    let stall_val = in_data
        .stall
        .as_deref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    let bank_name_val = in_data
        .bank_name
        .as_deref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    let bank_account_val = in_data
        .bank_account
        .as_deref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    let desc_val = in_data.description.as_deref().map(str::trim).unwrap_or("");
    let cat_val = in_data.menu_category.as_deref().map(str::trim).unwrap_or("");
    let open_val = in_data
        .open_hours
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("10:00 – 16:00 WIB");
    let phone_val = in_data.contact_phone.as_deref().map(str::trim).unwrap_or("");

    let sql = r#"
        WITH t AS (
            INSERT INTO tenants (
                name, stall_location, owner_name, bank_name, bank_account, is_active,
                description, menu_category, open_hours, contact_phone
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            RETURNING id, name
        )
        INSERT INTO users (role, tenant_id, username, password_hash, display_name)
        SELECT 'tenant', t.id, 'hp-tenant-' || t.id, '!', t.name FROM t
        RETURNING tenant_id
    "#;

    let row = sqlx::query(sql)
        .bind(in_data.name.trim())
        .bind(stall_val)
        .bind(in_data.owner.trim())
        .bind(bank_name_val)
        .bind(bank_account_val)
        .bind(in_data.active)
        .bind(desc_val)
        .bind(cat_val)
        .bind(open_val)
        .bind(phone_val)
        .fetch_one(pool)
        .await?;

    Ok(row.get("tenant_id"))
}

#[derive(Clone, Debug)]
pub struct TenantBankDiff {
    pub old_bank_name: Option<String>,
    pub old_bank_account: Option<String>,
    pub new_bank_name: Option<String>,
    pub new_bank_account: Option<String>,
    pub bank_changed: bool,
}

pub async fn update_tenant_with_diff(
    pool: &PgPool,
    id: i64,
    in_data: &TenantInput,
    changed_by: Option<i64>,
) -> Result<Option<TenantBankDiff>, sqlx::Error> {
    let stall_val = in_data
        .stall
        .as_deref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    let bank_name_val = in_data
        .bank_name
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let bank_account_val = in_data
        .bank_account
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let mut tx = pool.begin().await?;
    let prev: Option<(Option<String>, Option<String>)> =
        sqlx::query_as("SELECT bank_name, bank_account FROM tenants WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;

    let Some((old_bank_name, old_bank_account)) = prev else {
        tx.rollback().await?;
        return Ok(None);
    };

    let norm = |s: &Option<String>| s.as_deref().unwrap_or("").trim().to_string();
    let bank_changed =
        norm(&old_bank_name) != norm(&bank_name_val) || norm(&old_bank_account) != norm(&bank_account_val);

    let desc_val = in_data.description.as_deref().map(str::trim);
    let cat_val = in_data.menu_category.as_deref().map(str::trim);
    let open_val = in_data
        .open_hours
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let phone_val = in_data.contact_phone.as_deref().map(str::trim);

    let sql = r#"
        UPDATE tenants
        SET name = $2, stall_location = $3, owner_name = $4,
            bank_name = $5, bank_account = $6, is_active = $7,
            description = COALESCE($10, description),
            menu_category = COALESCE($11, menu_category),
            open_hours = COALESCE($12, open_hours),
            contact_phone = COALESCE($13, contact_phone),
            updated_at = now(),
            session_version = session_version + CASE WHEN is_active AND NOT $7 THEN 1 ELSE 0 END,
            bank_change_pending = CASE WHEN $8 THEN true ELSE bank_change_pending END,
            bank_changed_at = CASE WHEN $8 THEN now() ELSE bank_changed_at END,
            bank_changed_by = CASE WHEN $8 THEN $9 ELSE bank_changed_by END,
            bank_change_rejected_at = CASE WHEN $8 THEN NULL ELSE bank_change_rejected_at END
        WHERE id = $1
    "#;
    sqlx::query(sql)
        .bind(id)
        .bind(in_data.name.trim())
        .bind(stall_val)
        .bind(in_data.owner.trim())
        .bind(bank_name_val.as_deref())
        .bind(bank_account_val.as_deref())
        .bind(in_data.active)
        .bind(bank_changed)
        .bind(changed_by)
        .bind(desc_val)
        .bind(cat_val)
        .bind(open_val)
        .bind(phone_val)
        .execute(&mut *tx)
        .await?;

    tx.commit().await?;

    Ok(Some(TenantBankDiff {
        old_bank_name,
        old_bank_account,
        new_bank_name: bank_name_val,
        new_bank_account: bank_account_val,
        bank_changed,
    }))
}

/// Aktifkan / tangguhkan stan kantin (putus sesi aktif jika ditangguhkan).
pub async fn toggle_tenant(pool: &PgPool, id: i64) -> Result<Option<(bool, String)>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let row: Option<(bool, String)> = sqlx::query_as(
        r#"
        UPDATE tenants
        SET is_active = NOT is_active,
            session_version = session_version + CASE WHEN is_active THEN 1 ELSE 0 END,
            updated_at = now()
        WHERE id = $1
        RETURNING is_active, name
        "#,
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;

    if let Some((false, _)) = row {
        let _ = sqlx::query(
            "UPDATE master_devices SET current_tenant_id = NULL WHERE current_tenant_id = $1",
        )
        .bind(id)
        .execute(&mut *tx)
        .await;
    }

    tx.commit().await?;
    Ok(row)
}

/// Ubah status operasi stan (buka/tutup) oleh kasir, tercatat di audit_log.
pub async fn set_tenant_open_status(
    pool: &PgPool,
    tenant_id: i64,
    is_open: bool,
    actor_user_id: Option<i64>,
    client_ip: Option<&str>,
) -> Result<Option<bool>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let row: Option<(bool, String)> = sqlx::query_as(
        r#"
        UPDATE tenants
        SET is_open = $2, updated_at = now()
        WHERE id = $1
        RETURNING is_open, name
        "#,
    )
    .bind(tenant_id)
    .bind(is_open)
    .fetch_optional(&mut *tx)
    .await?;

    let Some((new_open, name)) = row else {
        tx.rollback().await?;
        return Ok(None);
    };

    write_audit_log_tx(
        &mut tx,
        actor_user_id,
        "TENANT_OPEN_STATUS",
        None,
        serde_json::json!({
            "tenant_id": tenant_id,
            "tenant_name": name,
            "is_open": new_open,
        }),
        Some(if new_open {
            "Stan dibuka kembali untuk pemindaian voucher"
        } else {
            "Stan ditutup sementara; pemindaian voucher dinonaktifkan"
        }),
        client_ip,
    )
    .await?;

    tx.commit().await?;
    Ok(Some(new_open))
}

fn proof_data_url_from_cols(
    proof_data: Option<String>,
    proof_mime: Option<String>,
) -> Option<String> {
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

/// Riwayat pencairan milik satu stan untuk log kasir (filter opsional rentang tanggal WIB).
pub async fn get_tenant_payout_history(
    pool: &PgPool,
    tenant_id: i64,
    from_date: Option<NaiveDate>,
    to_date: Option<NaiveDate>,
) -> Result<Vec<serde_json::Value>, sqlx::Error> {
    let wib = FixedOffset::east_opt(7 * 3600).expect("offset WIB selalu valid");
    let rows = sqlx::query(
        r#"
        SELECT p.id, p.receipt_no, p.amount, p.adjustment_amount,
               p.status::text AS status, p.created_at, p.confirmed_at,
               p.tenant_confirmed_at, p.dispute_reason, p.cancelled_reason,
               p.reference_no, p.transfer_date, p.proof_data, p.proof_mime
        FROM payouts p
        WHERE p.tenant_id = $1
          AND ($2::date IS NULL OR (COALESCE(p.tenant_confirmed_at, p.confirmed_at, p.created_at) AT TIME ZONE 'Asia/Jakarta')::date >= $2)
          AND ($3::date IS NULL OR (COALESCE(p.tenant_confirmed_at, p.confirmed_at, p.created_at) AT TIME ZONE 'Asia/Jakarta')::date <= $3)
        ORDER BY COALESCE(p.tenant_confirmed_at, p.confirmed_at, p.created_at) DESC, p.id DESC
        LIMIT 200
        "#,
    )
    .bind(tenant_id)
    .bind(from_date)
    .bind(to_date)
    .fetch_all(pool)
    .await?;

    let payout_ids: Vec<i64> = rows.iter().map(|r| r.get("id")).collect();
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
        .fetch_all(pool)
        .await?
    };
    let mut dates_by_payout: std::collections::HashMap<i64, Vec<serde_json::Value>> =
        std::collections::HashMap::new();
    for r in &settlement_rows {
        let payout_id: i64 = r.get("payout_id");
        let business_date: NaiveDate = r.get("business_date");
        dates_by_payout
            .entry(payout_id)
            .or_default()
            .push(serde_json::json!({
                "date": business_date.format("%Y-%m-%d").to_string(),
                "voucher_count": r.get::<i32, _>("voucher_count"),
                "total_amount": r.get::<i32, _>("total_amount"),
                "status": r.get::<String, _>("status"),
            }));
    }

    let history = rows
        .iter()
        .map(|r| {
            let payout_id: i64 = r.get("id");
            let created_at: DateTime<Utc> = r.get("created_at");
            let confirmed_at: Option<DateTime<Utc>> = r.get("confirmed_at");
            let tenant_confirmed_at: Option<DateTime<Utc>> = r.get("tenant_confirmed_at");
            let confirmation_time = tenant_confirmed_at.or(confirmed_at);
            serde_json::json!({
                "id": payout_id,
                "receipt_no": r.get::<Option<String>, _>("receipt_no"),
                "amount": r.get::<i32, _>("amount"),
                "adjustment_amount": r.get::<i32, _>("adjustment_amount"),
                "status": r.get::<String, _>("status"),
                "created_at": created_at.with_timezone(&wib).to_rfc3339(),
                "confirmed_at": confirmation_time.map(|t| t.with_timezone(&wib).to_rfc3339()),
                "dispute_reason": r.get::<Option<String>, _>("dispute_reason"),
                "cancelled_reason": r.get::<Option<String>, _>("cancelled_reason"),
                "reference_no": r.get::<Option<String>, _>("reference_no"),
                "transfer_date": r
                    .get::<Option<NaiveDate>, _>("transfer_date")
                    .map(|d| d.format("%Y-%m-%d").to_string()),
                "proof_url": proof_data_url_from_cols(
                    r.get::<Option<String>, _>("proof_data"),
                    r.get::<Option<String>, _>("proof_mime"),
                ),
                "proofUrl": proof_data_url_from_cols(
                    r.get::<Option<String>, _>("proof_data"),
                    r.get::<Option<String>, _>("proof_mime"),
                ),
                "dates": dates_by_payout.remove(&payout_id).unwrap_or_default(),
            })
        })
        .collect();

    Ok(history)
}

/// Pembaruan profil stan oleh kasir (termasuk penandaan verifikasi Biro Keuangan bila rekening berubah).
pub async fn update_tenant_profile_and_bank_by_cashier(
    pool: &PgPool,
    id: i64,
    in_data: &TenantCashierProfileInput,
    client_ip: Option<&str>,
) -> Result<Option<(Tenant, TenantBankDiff)>, sqlx::Error> {
    let bank_name_val = in_data
        .bank_name
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let bank_account_val = in_data
        .bank_account
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let owner_val = in_data
        .owner
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let open_val = if in_data.open_hours.trim().is_empty() {
        "10:00 – 16:00 WIB".to_string()
    } else {
        in_data.open_hours.trim().to_string()
    };

    let mut tx = pool.begin().await?;
    let prev: Option<(Option<String>, Option<String>, String, String)> = sqlx::query_as(
        "SELECT bank_name, bank_account, name, owner_name FROM tenants WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;

    let Some((old_bank_name, old_bank_account, old_name, old_owner)) = prev else {
        tx.rollback().await?;
        return Ok(None);
    };

    let norm = |s: &Option<String>| s.as_deref().unwrap_or("").trim().to_string();
    let bank_changed =
        norm(&old_bank_name) != norm(&bank_name_val) || norm(&old_bank_account) != norm(&bank_account_val);

    let tenant_user_id: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM users WHERE tenant_id = $1 AND role = 'tenant' ORDER BY id ASC LIMIT 1",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;

    sqlx::query(
        r#"
        UPDATE tenants
        SET name = $2,
            description = $3,
            menu_category = $4,
            open_hours = $5,
            contact_phone = $6,
            bank_name = $7,
            bank_account = $8,
            updated_at = now(),
            bank_change_pending = CASE WHEN $9 THEN true ELSE bank_change_pending END,
            bank_changed_at = CASE WHEN $9 THEN now() ELSE bank_changed_at END,
            bank_changed_by = CASE WHEN $9 THEN $10 ELSE bank_changed_by END,
            bank_change_rejected_at = CASE WHEN $9 THEN NULL ELSE bank_change_rejected_at END,
            owner_name = COALESCE($11, owner_name)
        WHERE id = $1
        "#,
    )
    .bind(id)
    .bind(in_data.name.trim())
    .bind(in_data.description.trim())
    .bind(in_data.menu_category.trim())
    .bind(&open_val)
    .bind(in_data.contact_phone.trim())
    .bind(bank_name_val.as_deref())
    .bind(bank_account_val.as_deref())
    .bind(bank_changed)
    .bind(tenant_user_id)
    .bind(owner_val.as_deref())
    .execute(&mut *tx)
    .await?;

    let action = if bank_changed {
        "TENANT_BANK_UPDATE"
    } else {
        "TENANT_PROFILE_UPDATE"
    };
    let reason = if bank_changed {
        "Perubahan profil dan rekening pencairan oleh kasir stan (memerlukan verifikasi Biro Keuangan)"
    } else {
        "Pembaruan profil identitas stan oleh kasir"
    };
    write_audit_log_tx(
        &mut tx,
        tenant_user_id,
        action,
        None,
        serde_json::json!({
            "tenant_id": id,
            "old_name": old_name,
            "new_name": in_data.name.trim(),
            "old_owner": old_owner,
            "new_owner": owner_val.as_deref().unwrap_or(old_owner.as_str()),
            "bank_changed": bank_changed,
            "old_bank_name": old_bank_name,
            "old_bank_account": old_bank_account,
            "new_bank_name": bank_name_val,
            "new_bank_account": bank_account_val,
            "open_hours": open_val,
            "menu_category": in_data.menu_category.trim(),
            "contact_phone": in_data.contact_phone.trim(),
        }),
        Some(reason),
        client_ip,
    )
    .await?;

    tx.commit().await?;

    let updated = get_tenant(pool, id)
        .await?
        .expect("tenant baru diupdate harus ditemukan");

    Ok(Some((
        updated,
        TenantBankDiff {
            old_bank_name,
            old_bank_account,
            new_bank_name: bank_name_val,
            new_bank_account: bank_account_val,
            bank_changed,
        },
    )))
}

pub async fn update_tenant_media(
    pool: &PgPool,
    tenant_id: i64,
    kind: &str,
    data: &[u8],
    mime: &str,
) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let res = match kind {
        "logo" => {
            sqlx::query(
                "UPDATE tenants SET logo_data = $2, logo_mime = $3, updated_at = now() WHERE id = $1",
            )
            .bind(tenant_id)
            .bind(data)
            .bind(mime)
            .execute(&mut *tx)
            .await?
        }
        "cover" => {
            sqlx::query(
                "UPDATE tenants SET cover_data = $2, cover_mime = $3, updated_at = now() WHERE id = $1",
            )
            .bind(tenant_id)
            .bind(data)
            .bind(mime)
            .execute(&mut *tx)
            .await?
        }
        _ => {
            tx.rollback().await?;
            return Ok(false);
        }
    };
    if res.rows_affected() == 0 {
        tx.rollback().await?;
        return Ok(false);
    }

    let tenant_user_id: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM users WHERE tenant_id = $1 AND role = 'tenant' ORDER BY id ASC LIMIT 1",
    )
    .bind(tenant_id)
    .fetch_optional(&mut *tx)
    .await?;

    let _ = write_audit_log_tx(
        &mut tx,
        tenant_user_id,
        "TENANT_PROFILE_MEDIA_UPDATE",
        None,
        serde_json::json!({
            "tenant_id": tenant_id,
            "media_kind": kind,
            "mime": mime,
            "bytes": data.len(),
        }),
        Some("Pembaruan foto profil/sampul stan kantin"),
        None,
    )
    .await;

    tx.commit().await?;
    Ok(true)
}

pub async fn get_tenant_media(
    pool: &PgPool,
    tenant_id: i64,
    kind: &str,
) -> Result<Option<(Vec<u8>, String)>, sqlx::Error> {
    let row: Option<(Option<Vec<u8>>, Option<String>)> = match kind {
        "logo" => {
            sqlx::query_as("SELECT logo_data, logo_mime FROM tenants WHERE id = $1")
                .bind(tenant_id)
                .fetch_optional(pool)
                .await?
        }
        "cover" => {
            sqlx::query_as("SELECT cover_data, cover_mime FROM tenants WHERE id = $1")
                .bind(tenant_id)
                .fetch_optional(pool)
                .await?
        }
        _ => None,
    };
    Ok(row.and_then(|(data, mime)| Some((data?, mime?))))
}

pub async fn update_tenant(
    pool: &PgPool,
    id: i64,
    in_data: &TenantInput,
) -> Result<(), sqlx::Error> {
    let _ = update_tenant_with_diff(pool, id, in_data, None).await?;
    Ok(())
}

pub async fn verify_tenant_bank_change(pool: &PgPool, tenant_id: i64) -> Result<bool, sqlx::Error> {
    let res = sqlx::query(
        r#"
        UPDATE tenants
        SET bank_change_pending = false,
            bank_change_rejected_at = NULL,
            updated_at = now()
        WHERE id = $1 AND bank_change_pending = true
        "#,
    )
    .bind(tenant_id)
    .execute(pool)
    .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn reject_tenant_bank_change(pool: &PgPool, tenant_id: i64) -> Result<bool, sqlx::Error> {
    let res = sqlx::query(
        r#"
        UPDATE tenants
        SET bank_change_pending = false,
            bank_change_rejected_at = now(),
            updated_at = now()
        WHERE id = $1 AND bank_change_pending = true
        "#,
    )
    .bind(tenant_id)
    .execute(pool)
    .await?;
    Ok(res.rows_affected() > 0)
}

async fn apply_tenant_bank_decision_with_audit(
    pool: &PgPool,
    tenant_id: i64,
    verify: bool,
    actor_user_id: i64,
    finance_name: &str,
    client_ip: &str,
) -> Result<Option<bool>, sqlx::Error> {
    let mut tx = pool.begin().await?;

    let row = sqlx::query(
        r#"
        SELECT name, bank_name, bank_account, bank_change_pending
        FROM tenants
        WHERE id = $1
        FOR UPDATE
        "#,
    )
    .bind(tenant_id)
    .fetch_optional(&mut *tx)
    .await?;

    let Some(tenant_row) = row else {
        return Ok(None);
    };

    let tenant_name: String = tenant_row.get("name");
    let bank_name: Option<String> = tenant_row.get("bank_name");
    let bank_account: Option<String> = tenant_row.get("bank_account");
    let bank_change_pending: bool = tenant_row.get("bank_change_pending");

    if !bank_change_pending {
        tx.commit().await?;
        return Ok(Some(false));
    }

    let (update_sql, action, reason) = if verify {
        (
            r#"
            UPDATE tenants
            SET bank_change_pending = false,
                bank_change_rejected_at = NULL,
                updated_at = now()
            WHERE id = $1 AND bank_change_pending = true
            "#,
            "TENANT_BANK_VERIFIED",
            "Biro Keuangan memverifikasi dan menyetujui perubahan rekening bank stan",
        )
    } else {
        (
            r#"
            UPDATE tenants
            SET bank_change_pending = false,
                bank_change_rejected_at = now(),
                updated_at = now()
            WHERE id = $1 AND bank_change_pending = true
            "#,
            "TENANT_BANK_REJECTED",
            "Biro Keuangan menolak perubahan rekening bank stan",
        )
    };

    let res = sqlx::query(update_sql)
        .bind(tenant_id)
        .execute(&mut *tx)
        .await?;

    let updated = res.rows_affected() > 0;
    if updated {
        write_audit_log_tx(
            &mut tx,
            Some(actor_user_id),
            action,
            None,
            serde_json::json!({
                "tenant_id": tenant_id,
                "tenant_name": tenant_name,
                "bank_name": bank_name,
                "bank_account": bank_account,
                "finance_name": finance_name,
            }),
            Some(reason),
            Some(client_ip),
        )
        .await?;
    }

    tx.commit().await?;
    Ok(Some(updated))
}

/// Menyetujui perubahan rekening bank stan beserta pencatatan `audit_log` dalam satu transaksi.
/// Mengembalikan `Ok(None)` jika stan tidak ditemukan, `Ok(Some(true))` jika berubah dan diaudit,
/// atau `Ok(Some(false))` jika stan tidak memiliki perubahan rekening pending.
pub async fn verify_tenant_bank_change_with_audit(
    pool: &PgPool,
    tenant_id: i64,
    actor_user_id: i64,
    finance_name: &str,
    client_ip: &str,
) -> Result<Option<bool>, sqlx::Error> {
    apply_tenant_bank_decision_with_audit(
        pool,
        tenant_id,
        true,
        actor_user_id,
        finance_name,
        client_ip,
    )
    .await
}

/// Menolak perubahan rekening bank stan beserta pencatatan `audit_log` dalam satu transaksi.
/// Mengembalikan `Ok(None)` jika stan tidak ditemukan, `Ok(Some(true))` jika berubah dan diaudit,
/// atau `Ok(Some(false))` jika stan tidak memiliki perubahan rekening pending.
pub async fn reject_tenant_bank_change_with_audit(
    pool: &PgPool,
    tenant_id: i64,
    actor_user_id: i64,
    finance_name: &str,
    client_ip: &str,
) -> Result<Option<bool>, sqlx::Error> {
    apply_tenant_bank_decision_with_audit(
        pool,
        tenant_id,
        false,
        actor_user_id,
        finance_name,
        client_ip,
    )
    .await
}

/// Item notifikasi (belum dibaca maupun sudah di-ack) untuk popover Admin IT & Kasir.
#[derive(Debug, Clone, serde::Serialize)]
pub struct NotificationItem {
    #[serde(rename = "notifType")]
    pub notif_type: String,
    #[serde(rename = "refId")]
    pub ref_id: String,
    pub title: String,
    pub subtitle: String,
    pub acked: bool,
    #[serde(rename = "ackedAt")]
    pub acked_at: Option<String>,
}

/// Menandai notifikasi sebagai sudah dibaca/di-ack (idempoten).
pub async fn ack_notification(
    pool: &PgPool,
    role: &str,
    notif_type: &str,
    ref_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
        INSERT INTO notification_ack (role, notif_type, ref_id)
        VALUES ($1, $2, $3)
        ON CONFLICT (role, notif_type, ref_id) DO NOTHING
        "#,
    )
    .bind(role)
    .bind(notif_type)
    .bind(ref_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Cek apakah satu item notifikasi sudah pernah di-ack.
pub async fn is_acknowledged(
    pool: &PgPool,
    role: &str,
    notif_type: &str,
    ref_id: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        r#"
        SELECT EXISTS (
            SELECT 1 FROM notification_ack
            WHERE role = $1 AND notif_type = $2 AND ref_id = $3
        )
        "#,
    )
    .bind(role)
    .bind(notif_type)
    .bind(ref_id)
    .fetch_one(pool)
    .await
}

/// Daftar notifikasi & jumlah belum dibaca untuk kasir (payout pending & rekening ditolak).
pub async fn get_tenant_notifications(
    pool: &PgPool,
    tenant_id: i64,
) -> Result<(i64, i64, Vec<NotificationItem>), sqlx::Error> {
    let mut items = Vec::new();
    let mut payouts_unread: i64 = 0;
    let mut bank_rejected_unread: i64 = 0;

    let payout_rows = sqlx::query(
        r#"
        SELECT p.id, p.amount, p.receipt_no, na.acked_at
        FROM payouts p
        LEFT JOIN notification_ack na
          ON na.role = 'kasir'
         AND na.notif_type = 'payout_pending'
         AND na.ref_id = p.id::text
        WHERE p.tenant_id = $1 AND p.status = 'pending'
        ORDER BY (na.acked_at IS NOT NULL) ASC, p.created_at DESC, p.id DESC
        "#,
    )
    .bind(tenant_id)
    .fetch_all(pool)
    .await?;

    for r in payout_rows {
        let pid: i64 = r.get("id");
        let amount: i32 = r.get("amount");
        let receipt_no: Option<String> = r.get("receipt_no");
        let acked_at: Option<chrono::DateTime<chrono::Utc>> = r.get("acked_at");
        let acked = acked_at.is_some();
        if !acked {
            payouts_unread += 1;
        }
        let sub = match receipt_no {
            Some(ref rn) if !rn.trim().is_empty() => format!("Rp{} · {}", amount, rn),
            _ => format!("Rp{} · menunggu konfirmasi", amount),
        };
        items.push(NotificationItem {
            notif_type: "payout_pending".to_string(),
            ref_id: pid.to_string(),
            title: "Pencairan Menunggu Konfirmasi".to_string(),
            subtitle: sub,
            acked,
            acked_at: acked_at.map(|t| t.to_rfc3339()),
        });
    }

    let bank_rows = sqlx::query(
        r#"
        SELECT t.id, t.bank_change_rejected_at,
               (t.id::text || ':' || EXTRACT(EPOCH FROM t.bank_change_rejected_at)::bigint::text) AS ref_key,
               na.acked_at
        FROM tenants t
        LEFT JOIN notification_ack na
          ON na.role = 'kasir'
         AND na.notif_type = 'bank_rejected'
         AND na.ref_id = (t.id::text || ':' || EXTRACT(EPOCH FROM t.bank_change_rejected_at)::bigint::text)
        WHERE t.id = $1 AND t.bank_change_rejected_at IS NOT NULL
        "#,
    )
    .bind(tenant_id)
    .fetch_all(pool)
    .await?;

    for r in bank_rows {
        let ref_key: String = r.get("ref_key");
        let acked_at: Option<chrono::DateTime<chrono::Utc>> = r.get("acked_at");
        let acked = acked_at.is_some();
        if !acked {
            bank_rejected_unread += 1;
        }
        items.push(NotificationItem {
            notif_type: "bank_rejected".to_string(),
            ref_id: ref_key,
            title: "Perubahan Rekening Ditolak".to_string(),
            subtitle: "Periksa rekening Anda di tab Profil".to_string(),
            acked,
            acked_at: acked_at.map(|t| t.to_rfc3339()),
        });
    }

    items.sort_by_key(|it| it.acked);
    Ok((payouts_unread, bank_rejected_unread, items))
}

/// Ringkasan notifikasi untuk kasir: payout pending menunggu konfirmasi & rekening ditolak (belum di-ack).
pub async fn get_tenant_pending_counts(
    pool: &PgPool,
    tenant_id: i64,
) -> Result<(i64, i64), sqlx::Error> {
    let (p, b, _) = get_tenant_notifications(pool, tenant_id).await?;
    Ok((p, b))
}

pub async fn ack_tenant_bank_rejection(pool: &PgPool, tenant_id: i64) -> Result<bool, sqlx::Error> {
    let res = sqlx::query(
        "UPDATE tenants SET bank_change_rejected_at = NULL WHERE id = $1 AND bank_change_rejected_at IS NOT NULL",
    )
    .bind(tenant_id)
    .execute(pool)
    .await?;
    Ok(res.rows_affected() > 0)
}

/// Daftar notifikasi & jumlah belum dibaca untuk Admin IT (rekening pending, perangkat baru, stan baru hari ini WIB).
pub async fn get_admin_notifications(
    pool: &PgPool,
) -> Result<(i64, i64, i64, Vec<NotificationItem>), sqlx::Error> {
    let mut items = Vec::new();
    let mut pending_bank_unread: i64 = 0;
    let mut new_devices_unread: i64 = 0;
    let mut new_tenants_unread: i64 = 0;

    let bank_rows = sqlx::query(
        r#"
        SELECT t.id, t.name,
               CASE
                 WHEN t.bank_changed_at IS NOT NULL
                   THEN t.id::text || ':' || EXTRACT(EPOCH FROM t.bank_changed_at)::bigint::text
                 ELSE t.id::text
               END AS ref_key,
               na.acked_at
        FROM tenants t
        LEFT JOIN notification_ack na
          ON na.role = 'admin_it'
         AND na.notif_type = 'pending_bank'
         AND na.ref_id = CASE
                           WHEN t.bank_changed_at IS NOT NULL
                             THEN t.id::text || ':' || EXTRACT(EPOCH FROM t.bank_changed_at)::bigint::text
                           ELSE t.id::text
                         END
        WHERE t.bank_change_pending = true
        ORDER BY (na.acked_at IS NOT NULL) ASC, t.bank_changed_at DESC NULLS LAST, t.id DESC
        "#,
    )
    .fetch_all(pool)
    .await?;

    for r in bank_rows {
        let name: String = r.get("name");
        let ref_key: String = r.get("ref_key");
        let acked_at: Option<chrono::DateTime<chrono::Utc>> = r.get("acked_at");
        let acked = acked_at.is_some();
        if !acked {
            pending_bank_unread += 1;
        }
        items.push(NotificationItem {
            notif_type: "pending_bank".to_string(),
            ref_id: ref_key,
            title: format!("Ubah Rekening: {}", name),
            subtitle: "Menunggu verifikasi Biro Keuangan".to_string(),
            acked,
            acked_at: acked_at.map(|t| t.to_rfc3339()),
        });
    }

    let device_rows = sqlx::query(
        r#"
        WITH bounds AS (
            SELECT date_trunc('day', now() AT TIME ZONE 'Asia/Jakarta') AT TIME ZONE 'Asia/Jakarta' AS day_start
        )
        SELECT md.id, COALESCE(NULLIF(trim(md.label), ''), 'Perangkat Kasir') AS label, na.acked_at
        FROM master_devices md
        JOIN bounds ON md.approved_at >= bounds.day_start
        LEFT JOIN notification_ack na
          ON na.role = 'admin_it'
         AND na.notif_type = 'new_device'
         AND na.ref_id = md.id::text
        WHERE md.revoked_at IS NULL
        ORDER BY (na.acked_at IS NOT NULL) ASC, md.approved_at DESC, md.id DESC
        "#,
    )
    .fetch_all(pool)
    .await?;

    for r in device_rows {
        let did: i64 = r.get("id");
        let label: String = r.get("label");
        let acked_at: Option<chrono::DateTime<chrono::Utc>> = r.get("acked_at");
        let acked = acked_at.is_some();
        if !acked {
            new_devices_unread += 1;
        }
        items.push(NotificationItem {
            notif_type: "new_device".to_string(),
            ref_id: did.to_string(),
            title: format!("Perangkat Baru: {}", label),
            subtitle: "Terhubung via Master Pairing hari ini".to_string(),
            acked,
            acked_at: acked_at.map(|t| t.to_rfc3339()),
        });
    }

    let tenant_rows = sqlx::query(
        r#"
        WITH bounds AS (
            SELECT date_trunc('day', now() AT TIME ZONE 'Asia/Jakarta') AT TIME ZONE 'Asia/Jakarta' AS day_start
        )
        SELECT t.id, t.name, na.acked_at
        FROM tenants t
        JOIN bounds ON t.created_at >= bounds.day_start
        LEFT JOIN notification_ack na
          ON na.role = 'admin_it'
         AND na.notif_type = 'new_tenant'
         AND na.ref_id = t.id::text
        ORDER BY (na.acked_at IS NOT NULL) ASC, t.created_at DESC, t.id DESC
        "#,
    )
    .fetch_all(pool)
    .await?;

    for r in tenant_rows {
        let tid: i64 = r.get("id");
        let name: String = r.get("name");
        let acked_at: Option<chrono::DateTime<chrono::Utc>> = r.get("acked_at");
        let acked = acked_at.is_some();
        if !acked {
            new_tenants_unread += 1;
        }
        items.push(NotificationItem {
            notif_type: "new_tenant".to_string(),
            ref_id: tid.to_string(),
            title: format!("Stan Baru: {}", name),
            subtitle: "Terdaftar hari ini".to_string(),
            acked,
            acked_at: acked_at.map(|t| t.to_rfc3339()),
        });
    }

    items.sort_by_key(|it| it.acked);
    Ok((pending_bank_unread, new_devices_unread, new_tenants_unread, items))
}

/// Ringkasan notifikasi untuk Admin IT (jumlah item yang belum di-ack).
pub async fn get_admin_pending_counts(pool: &PgPool) -> Result<(i64, i64, i64), sqlx::Error> {
    let (b, d, t, _) = get_admin_notifications(pool).await?;
    Ok((b, d, t))
}

pub async fn delete_tenant(pool: &PgPool, id: i64) -> Result<(), String> {
    // Cek apakah tenant memiliki transaksi voucher
    let count: (i64,) =
        sqlx::query_as("SELECT count(*) FROM vouchers WHERE used_by_tenant_id = $1")
            .bind(id)
            .fetch_one(pool)
            .await
            .map_err(|e| {
                tracing::error!("Gagal memeriksa transaksi tenant id={}: {}", id, e);
                "Gagal memeriksa riwayat transaksi stan di database.".to_string()
            })?;

    if count.0 > 0 {
        return Err(format!(
            "Stan / Tenant ini sudah memiliki {} riwayat transaksi. Data tidak dapat dihapus permanen demi integritas laporan keuangan. Silakan nonaktifkan status stan.",
            count.0
        ));
    }

    // Hapus menu stan jika belum ada transaksi
    let _ = sqlx::query("DELETE FROM menu_items WHERE tenant_id = $1")
        .bind(id)
        .execute(pool)
        .await;

    sqlx::query("DELETE FROM tenants WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| {
            tracing::error!("Gagal menghapus tenant id={}: {}", id, e);
            "Gagal menghapus data stan dari database.".to_string()
        })?;

    Ok(())
}

pub const PAIRING_CODE_TTL_MINUTES: i64 = 15;

pub async fn issue_pairing_code(pool: &PgPool, tenant_id: i64) -> Result<String, sqlx::Error> {
    let code = generate_pairing_code();
    let hash = hash_pairing_code(&code);

    let sql = r#"
        UPDATE tenants
        SET access_hash = $2,
            pairing_expires_at = now() + interval '15 minutes',
            updated_at = now()
        WHERE id = $1 AND is_active
    "#;
    sqlx::query(sql)
        .bind(tenant_id)
        .bind(hash)
        .execute(pool)
        .await?;

    Ok(code)
}

pub async fn revoke_devices(pool: &PgPool, tenant_id: i64) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        r#"
        UPDATE tenants
        SET access_hash = NULL,
            pairing_expires_at = NULL,
            session_version = session_version + 1,
            updated_at = now()
        WHERE id = $1
        "#,
    )
    .bind(tenant_id)
    .execute(&mut *tx)
    .await?;

    let _ = sqlx::query(
        r#"
        UPDATE tenant_devices
        SET revoked_at = now()
        WHERE revoked_at IS NULL
          AND user_id IN (SELECT id FROM users WHERE tenant_id = $1)
        "#,
    )
    .bind(tenant_id)
    .execute(&mut *tx)
    .await;

    let _ = sqlx::query(
        r#"
        UPDATE sessions
        SET revoked_at = now()
        WHERE revoked_at IS NULL
          AND user_id IN (SELECT id FROM users WHERE tenant_id = $1)
        "#,
    )
    .bind(tenant_id)
    .execute(&mut *tx)
    .await;

    let _ = sqlx::query(
        "UPDATE master_devices SET current_tenant_id = NULL WHERE current_tenant_id = $1",
    )
    .bind(tenant_id)
    .execute(&mut *tx)
    .await;

    tx.commit().await?;
    Ok(())
}

/// Putus sesi kasir saat logout (naikkan session_version tanpa menghapus info lain).
pub async fn revoke_tenant_session(pool: &PgPool, tenant_id: i64) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
        UPDATE tenants
        SET session_version = session_version + 1, updated_at = now()
        WHERE id = $1
        "#,
    )
    .bind(tenant_id)
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RedeemPairingResult {
    Paired { tenant_id: i64, session_version: i32 },
    Expired,
    Invalid,
}

async fn record_tenant_device_connection_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tenant_id: i64,
    label: &str,
    ip: Option<&str>,
    user_agent: &str,
) -> Result<(), sqlx::Error> {
    let tenant_user_id: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM users WHERE tenant_id = $1 AND role = 'tenant' AND is_active = true ORDER BY id ASC LIMIT 1",
    )
    .bind(tenant_id)
    .fetch_optional(&mut **tx)
    .await?;

    let Some(t_uid) = tenant_user_id else {
        return Ok(());
    };

    let approved_by: i64 = sqlx::query_scalar(
        "SELECT id FROM users WHERE role = 'admin' AND is_active = true ORDER BY id ASC LIMIT 1",
    )
    .fetch_optional(&mut **tx)
    .await?
    .unwrap_or(t_uid);

    let key_raw = format!("{}:{}", tenant_id, crypto::generate_token());
    let key_hash = crypto::hash_token(&key_raw);
    let sess_raw = crypto::hash_token(&format!("sess:{}", crypto::generate_token()));
    let valid_ip = ip.and_then(|s| crate::net::parse_canonical_ip(s.trim()));

    let device_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO tenant_devices (user_id, device_key_hash, label, approved_by, approved_at, last_seen_at)
        VALUES ($1, $2, $3, $4, now(), now())
        RETURNING id
        "#,
    )
    .bind(t_uid)
    .bind(&key_hash)
    .bind(label.chars().take(90).collect::<String>())
    .bind(approved_by)
    .fetch_one(&mut **tx)
    .await?;

    let _ = sqlx::query(
        r#"
        INSERT INTO sessions (id, user_id, device_id, created_at, last_seen_at, expires_at, ip, user_agent)
        VALUES ($1, $2, $3, now(), now(), now() + interval '30 days', $4::inet, $5)
        "#,
    )
    .bind(&sess_raw)
    .bind(t_uid)
    .bind(device_id)
    .bind(valid_ip.as_deref())
    .bind(user_agent.chars().take(250).collect::<String>())
    .execute(&mut **tx)
    .await;

    Ok(())
}

pub async fn redeem_pairing_code(
    pool: &PgPool,
    raw_code: &str,
) -> Result<RedeemPairingResult, sqlx::Error> {
    let normalized = match crypto::normalize_pairing_code(raw_code) {
        Some(c) => c,
        None => return Ok(RedeemPairingResult::Invalid),
    };
    let hash = hash_pairing_code(&normalized);

    let mut tx = pool.begin().await?;
    let row = sqlx::query(
        r#"
        SELECT id, is_active, pairing_expires_at
        FROM tenants
        WHERE access_hash = $1
        FOR UPDATE
        "#,
    )
    .bind(&hash)
    .fetch_optional(&mut *tx)
    .await?;

    let Some(r) = row else {
        tx.rollback().await?;
        return Ok(RedeemPairingResult::Invalid);
    };

    let tenant_id: i64 = r.get("id");
    let is_active: bool = r.get("is_active");
    let expires_at: Option<DateTime<Utc>> = r.get("pairing_expires_at");

    if !is_active {
        tx.rollback().await?;
        return Ok(RedeemPairingResult::Invalid);
    }

    if let Some(exp) = expires_at {
        if Utc::now() > exp {
            let _ = sqlx::query(
                "UPDATE tenants SET access_hash = NULL, pairing_expires_at = NULL, updated_at = now() WHERE id = $1",
            )
            .bind(tenant_id)
            .execute(&mut *tx)
            .await;
            tx.commit().await?;
            return Ok(RedeemPairingResult::Expired);
        }
    }

    let updated = sqlx::query(
        r#"
        UPDATE tenants
        SET access_hash = NULL,
            pairing_expires_at = NULL,
            session_version = session_version + 1,
            updated_at = now()
        WHERE id = $1 AND access_hash = $2 AND is_active
        RETURNING id, session_version
        "#,
    )
    .bind(tenant_id)
    .bind(&hash)
    .fetch_one(&mut *tx)
    .await?;

    let _ = record_tenant_device_connection_tx(&mut tx, tenant_id, "Perangkat Kode Stan", None, "")
        .await;
    tx.commit().await?;

    Ok(RedeemPairingResult::Paired {
        tenant_id: updated.get("id"),
        session_version: updated.get("session_version"),
    })
}

pub async fn get_tenant_version(pool: &PgPool, tenant_id: i64) -> Result<Option<i32>, sqlx::Error> {
    let sql = "SELECT session_version FROM tenants WHERE id = $1 AND is_active";
    let row = sqlx::query(sql)
        .bind(tenant_id)
        .fetch_optional(pool)
        .await?;

    Ok(row.map(|r| r.get("session_version")))
}

pub async fn is_session_valid(
    pool: &PgPool,
    tenant_id: i64,
    version: i32,
) -> Result<bool, sqlx::Error> {
    let sql = "SELECT EXISTS (SELECT 1 FROM tenants WHERE id = $1 AND is_active AND session_version = $2)";
    let row = sqlx::query(sql)
        .bind(tenant_id)
        .bind(version)
        .fetch_one(pool)
        .await?;

    Ok(row.get(0))
}

pub async fn is_tenant_and_device_valid(
    pool: &PgPool,
    tenant_id: i64,
    tenant_version: i32,
    device_id: Option<i64>,
    device_version: Option<i32>,
) -> Result<bool, sqlx::Error> {
    if !is_session_valid(pool, tenant_id, tenant_version).await? {
        return Ok(false);
    }
    if let (Some(did), Some(dv)) = (device_id, device_version) {
        return is_master_device_valid(pool, did, dv).await;
    }
    Ok(true)
}

// ── Master Pairing Code & Master Devices ──────────────────────────

#[derive(Debug, Clone)]
pub struct MasterPairingStatus {
    pub code: String,
    pub formatted_code: String,
    pub qr_payload: String,
    pub code_version: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub async fn get_master_pairing(
    pool: &PgPool,
    qr_key: &[u8],
) -> Result<Option<MasterPairingStatus>, sqlx::Error> {
    let row: Option<(String, i32, DateTime<Utc>, DateTime<Utc>)> = sqlx::query_as(
        "SELECT code_encrypted, code_version, created_at, updated_at FROM master_pairing_config WHERE id = 1",
    )
    .fetch_optional(pool)
    .await?;

    let Some((enc, ver, created_at, updated_at)) = row else {
        return Ok(None);
    };
    let Some(code) = crypto::decrypt_master_code(qr_key, &enc) else {
        return Ok(None);
    };
    Ok(Some(MasterPairingStatus {
        formatted_code: crypto::format_pairing_code(&code),
        qr_payload: crypto::format_master_qr_payload(&code),
        code,
        code_version: ver,
        created_at,
        updated_at,
    }))
}

pub async fn generate_master_pairing(
    pool: &PgPool,
    qr_key: &[u8],
    created_by: Option<i64>,
) -> Result<MasterPairingStatus, sqlx::Error> {
    let code = generate_pairing_code();
    let hash = crypto::hash_master_pairing_code(&code);
    let enc = crypto::encrypt_master_code(qr_key, &code);

    let row: (i32, DateTime<Utc>, DateTime<Utc>) = sqlx::query_as(
        r#"
        INSERT INTO master_pairing_config (id, code_hash, code_encrypted, code_version, created_by, created_at, updated_at)
        VALUES (1, $1, $2, 1, $3, now(), now())
        ON CONFLICT (id) DO UPDATE
            SET code_hash = EXCLUDED.code_hash,
                code_encrypted = EXCLUDED.code_encrypted,
                code_version = master_pairing_config.code_version + 1,
                created_by = EXCLUDED.created_by,
                updated_at = now()
        RETURNING code_version, created_at, updated_at
        "#,
    )
    .bind(&hash)
    .bind(&enc)
    .bind(created_by)
    .fetch_one(pool)
    .await?;

    Ok(MasterPairingStatus {
        formatted_code: crypto::format_pairing_code(&code),
        qr_payload: crypto::format_master_qr_payload(&code),
        code,
        code_version: row.0,
        created_at: row.1,
        updated_at: row.2,
    })
}

pub async fn redeem_master_pairing_code(
    pool: &PgPool,
    raw_code: &str,
    label: Option<&str>,
    ip: Option<&str>,
    user_agent: &str,
) -> Result<Option<(i64, i32)>, sqlx::Error> {
    let Some(normalized) = crypto::normalize_master_pairing_input(raw_code) else {
        return Ok(None);
    };
    let hash = crypto::hash_master_pairing_code(&normalized);

    let mut tx = pool.begin().await?;
    let matched: Option<i32> = sqlx::query_scalar(
        "SELECT code_version FROM master_pairing_config WHERE id = 1 AND code_hash = $1 FOR SHARE",
    )
    .bind(&hash)
    .fetch_optional(&mut *tx)
    .await?;

    if matched.is_none() {
        tx.rollback().await?;
        return Ok(None);
    }

    let dev_token = crypto::generate_token();
    let dev_hash = crypto::hash_token(&dev_token);
    let dev_label = label
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Perangkat Kasir Master")
        .chars()
        .take(90)
        .collect::<String>();
    let valid_ip = ip.and_then(|s| crate::net::parse_canonical_ip(s.trim()));

    let row: (i64, i32) = sqlx::query_as(
        r#"
        INSERT INTO master_devices (
            device_token_hash, label, session_version, approved_at, last_seen_at, user_agent, ip
        )
        VALUES ($1, $2, 1, now(), now(), $3, $4::inet)
        RETURNING id, session_version
        "#,
    )
    .bind(&dev_hash)
    .bind(&dev_label)
    .bind(user_agent.chars().take(250).collect::<String>())
    .bind(valid_ip.as_deref())
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(Some(row))
}

pub async fn is_master_device_valid(
    pool: &PgPool,
    device_id: i64,
    version: i32,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        r#"
        SELECT EXISTS (
            SELECT 1 FROM master_devices
            WHERE id = $1 AND revoked_at IS NULL AND session_version = $2
        )
        "#,
    )
    .bind(device_id)
    .bind(version)
    .fetch_one(pool)
    .await
}

pub async fn select_tenant_for_master_device(
    pool: &PgPool,
    device_id: i64,
    device_version: i32,
    tenant_id: i64,
    ip: Option<&str>,
    user_agent: &str,
) -> Result<Option<(i64, i32, String, String)>, sqlx::Error> {
    let mut tx = pool.begin().await?;

    let valid_dev: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS (
            SELECT 1 FROM master_devices
            WHERE id = $1 AND revoked_at IS NULL AND session_version = $2
        )
        "#,
    )
    .bind(device_id)
    .bind(device_version)
    .fetch_one(&mut *tx)
    .await?;

    if !valid_dev {
        tx.rollback().await?;
        return Ok(None);
    }

    let tenant_row: Option<(i64, i32, String, String)> = sqlx::query_as(
        r#"
        SELECT id, session_version, name, COALESCE(stall_location, '')
        FROM tenants
        WHERE id = $1 AND is_active = true
        "#,
    )
    .bind(tenant_id)
    .fetch_optional(&mut *tx)
    .await?;

    let Some((t_id, t_ver, t_name, t_stall)) = tenant_row else {
        tx.rollback().await?;
        return Ok(None);
    };

    let dev_label: String = sqlx::query_scalar(
        r#"
        UPDATE master_devices
        SET current_tenant_id = $2, last_seen_at = now()
        WHERE id = $1
        RETURNING label
        "#,
    )
    .bind(device_id)
    .bind(t_id)
    .fetch_one(&mut *tx)
    .await?;

    let _ = record_tenant_device_connection_tx(&mut tx, t_id, &dev_label, ip, user_agent).await;
    tx.commit().await?;

    Ok(Some((t_id, t_ver, t_name, t_stall)))
}

pub async fn touch_master_device_last_seen(pool: &PgPool, device_id: i64) {
    let _ = sqlx::query(
        "UPDATE master_devices SET last_seen_at = now() WHERE id = $1 AND revoked_at IS NULL",
    )
    .bind(device_id)
    .execute(pool)
    .await;
}

pub async fn touch_tenant_device_last_seen(pool: &PgPool, tenant_id: i64) {
    let _ = sqlx::query(
        r#"
        UPDATE tenant_devices
        SET last_seen_at = now()
        WHERE id = (
            SELECT d.id
            FROM tenant_devices d
            JOIN users u ON u.id = d.user_id
            WHERE u.tenant_id = $1 AND d.revoked_at IS NULL
            ORDER BY d.approved_at DESC, d.id DESC
            LIMIT 1
        )
        "#,
    )
    .bind(tenant_id)
    .execute(pool)
    .await;
}

pub async fn list_master_devices(pool: &PgPool) -> Result<Vec<MasterDeviceInfo>, sqlx::Error> {
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let rows = sqlx::query(
        r#"
        SELECT md.id,
               md.label,
               md.current_tenant_id,
               t.name AS current_tenant_name,
               (md.revoked_at IS NULL AND md.last_seen_at >= now() - interval '5 minutes') AS is_online,
               md.approved_at,
               md.last_seen_at,
               md.revoked_at,
               host(md.ip) AS ip_str,
               md.user_agent
        FROM master_devices md
        LEFT JOIN tenants t ON t.id = md.current_tenant_id
        ORDER BY (md.revoked_at IS NULL) DESC, md.last_seen_at DESC, md.id DESC
        LIMIT 50
        "#,
    )
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|r| {
            let approved_at: DateTime<Utc> = r.get("approved_at");
            let last_seen_at: Option<DateTime<Utc>> = r.get("last_seen_at");
            let revoked_at: Option<DateTime<Utc>> = r.get("revoked_at");
            MasterDeviceInfo {
                id: r.get("id"),
                label: r.get("label"),
                current_tenant_id: r.get("current_tenant_id"),
                current_tenant_name: r.get("current_tenant_name"),
                online: r.get("is_online"),
                approved_at: approved_at.with_timezone(&wib).to_rfc3339(),
                last_seen_at: last_seen_at.map(|t| t.with_timezone(&wib).to_rfc3339()),
                revoked_at: revoked_at.map(|t| t.with_timezone(&wib).to_rfc3339()),
                ip: r.get("ip_str"),
                user_agent: r.get("user_agent"),
            }
        })
        .collect())
}

pub async fn revoke_master_device(pool: &PgPool, device_id: i64) -> Result<bool, sqlx::Error> {
    let res = sqlx::query(
        r#"
        UPDATE master_devices
        SET revoked_at = COALESCE(revoked_at, now()),
            session_version = session_version + 1,
            current_tenant_id = NULL
        WHERE id = $1
        "#,
    )
    .bind(device_id)
    .execute(pool)
    .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn delete_revoked_master_devices(
    pool: &PgPool,
    admin_user_id: Option<i64>,
    client_ip: Option<&str>,
) -> Result<u64, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let res = sqlx::query("DELETE FROM master_devices WHERE revoked_at IS NOT NULL")
        .execute(&mut *tx)
        .await?;
    let deleted = res.rows_affected();
    let reason = format!("Admin membersihkan {} perangkat revoked", deleted);
    write_audit_log_tx(
        &mut tx,
        admin_user_id,
        "MASTER_REVOKED_DEVICES_CLEARED",
        None,
        serde_json::json!({ "deleted_count": deleted }),
        Some(&reason),
        client_ip,
    )
    .await?;
    tx.commit().await?;
    Ok(deleted)
}

pub async fn unbind_master_device_tenant(
    pool: &PgPool,
    device_id: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE master_devices SET current_tenant_id = NULL WHERE id = $1")
        .bind(device_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn get_tenant_user_id(pool: &PgPool, tenant_id: i64) -> Result<Option<i64>, sqlx::Error> {
    let sql = "SELECT id FROM users WHERE tenant_id = $1 AND role = 'tenant' AND is_active = true ORDER BY id ASC LIMIT 1";
    let row = sqlx::query(sql)
        .bind(tenant_id)
        .fetch_optional(pool)
        .await?;
    Ok(row.map(|r| r.get("id")))
}

// ── Menu Queries ──────────────────────────────────────────────────

pub async fn list_menu_items(
    pool: &PgPool,
    tenant_id: i64,
    only_available: bool,
) -> Result<Vec<MenuItem>, sqlx::Error> {
    let sql = if only_available {
        "SELECT id, tenant_id, name, price, is_available FROM menu_items WHERE tenant_id = $1 AND is_available ORDER BY sort_order, name"
    } else {
        "SELECT id, tenant_id, name, price, is_available FROM menu_items WHERE tenant_id = $1 ORDER BY sort_order, name"
    };
    sqlx::query_as::<_, MenuItem>(sql)
        .bind(tenant_id)
        .fetch_all(pool)
        .await
}

pub async fn create_menu_item(
    pool: &PgPool,
    tenant_id: i64,
    in_data: &MenuItemInput,
) -> Result<i64, sqlx::Error> {
    let sql = r#"
        INSERT INTO menu_items (tenant_id, name, price, is_available)
        VALUES ($1, $2, $3, $4)
        RETURNING id
    "#;
    let row = sqlx::query(sql)
        .bind(tenant_id)
        .bind(in_data.name.trim())
        .bind(in_data.price)
        .bind(in_data.available)
        .fetch_one(pool)
        .await?;

    Ok(row.get("id"))
}

pub async fn update_menu_item(
    pool: &PgPool,
    id: i64,
    tenant_id: i64,
    in_data: &MenuItemInput,
) -> Result<(), sqlx::Error> {
    let sql = r#"
        UPDATE menu_items
        SET name = $3, price = $4, is_available = $5, updated_at = now()
        WHERE id = $1 AND tenant_id = $2
    "#;
    sqlx::query(sql)
        .bind(id)
        .bind(tenant_id)
        .bind(in_data.name.trim())
        .bind(in_data.price)
        .bind(in_data.available)
        .execute(pool)
        .await?;

    Ok(())
}

pub async fn delete_menu_item(pool: &PgPool, id: i64, tenant_id: i64) -> Result<(), sqlx::Error> {
    let sql = "DELETE FROM menu_items WHERE id = $1 AND tenant_id = $2";
    sqlx::query(sql)
        .bind(id)
        .bind(tenant_id)
        .execute(pool)
        .await?;

    Ok(())
}

// ── Scanner Voucher ───────────────────────────────────────────────

async fn count_tenant_used_today_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tenant_id: i64,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        r#"
        SELECT COALESCE(count(*), 0)
        FROM vouchers
        WHERE used_by_tenant_id = $1
          AND used_at >= CURRENT_DATE
          AND status = 'used'
        "#,
    )
    .bind(tenant_id)
    .fetch_one(&mut **tx)
    .await
}

async fn finalize_ok_scan_tx(
    mut tx: sqlx::Transaction<'_, sqlx::Postgres>,
    row: sqlx::postgres::PgRow,
    tenant_id: i64,
    items: Option<&[OrderLineIn]>,
) -> Result<ScanResult, sqlx::Error> {
    let voucher_id: i64 = row.get("id");
    let used_at: DateTime<Utc> = row.get("used_at");
    let order = if let Some(it) = items {
        record_order_items_tx(&mut tx, voucher_id, tenant_id, it).await
    } else {
        None
    };
    let today_count = count_tenant_used_today_tx(&mut tx, tenant_id).await?;
    tx.commit().await?;

    Ok(ScanResult {
        result: "ok".to_string(),
        success: true,
        staff: Some(row.get("staff")),
        unit: Some(row.get("unit")),
        amount: Some(row.get("amount")),
        at: Some(used_at.to_rfc3339()),
        used_at: Some(used_at.to_rfc3339()),
        tenant: None,
        message: Some("Voucher Valid".to_string()),
        order,
        today_count: Some(today_count),
    })
}

pub async fn scan_by_token_hash(
    pool: &PgPool,
    token_hash: &[u8],
    tenant_id: i64,
    user_id: i64,
    items: Option<&[OrderLineIn]>,
) -> Result<ScanResult, sqlx::Error> {
    scan_by_token_hash_with_mode(pool, token_hash, tenant_id, user_id, items, false).await
}

pub async fn scan_by_token_hash_with_mode(
    pool: &PgPool,
    token_hash: &[u8],
    tenant_id: i64,
    user_id: i64,
    items: Option<&[OrderLineIn]>,
    demo_mode: bool,
) -> Result<ScanResult, sqlx::Error> {
    let mut tx = pool.begin().await?;

    // 1. UPDATE atomik jika status masih 'issued' dan dalam rentang jam berlaku (atau 24 jam WIB saat demo_mode)
    let upd_sql = r#"
        WITH u AS (
            UPDATE vouchers
            SET status = 'used', used_at = now(),
                used_by_tenant_id = $2, scanned_by_user_id = $3
            WHERE token_hash = $1
              AND status = 'issued'
              AND (
                  ($4 = true AND voucher_date = (now() AT TIME ZONE 'Asia/Jakarta')::date)
                  OR (now() BETWEEN valid_from AND valid_until)
              )
            RETURNING id, staff_id, amount, used_at
        )
        SELECT u.id, s.name AS staff, s.unit, u.amount, u.used_at
        FROM u
        JOIN staff s ON s.id = u.staff_id
    "#;

    if let Some(row) = sqlx::query(upd_sql)
        .bind(token_hash)
        .bind(tenant_id)
        .bind(user_id)
        .bind(demo_mode)
        .fetch_optional(&mut *tx)
        .await?
    {
        return finalize_ok_scan_tx(tx, row, tenant_id, items).await;
    }

    tx.rollback().await?;

    // 2. Diagnosis mengapa tidak ter-update
    diagnose_voucher(pool, "v.token_hash = $1", token_hash).await
}

pub async fn scan_by_short_code(
    pool: &PgPool,
    code_hash: &[u8],
    voucher_date: NaiveDate,
    tenant_id: i64,
    user_id: i64,
    items: Option<&[OrderLineIn]>,
) -> Result<ScanResult, sqlx::Error> {
    scan_by_short_code_with_mode(pool, code_hash, voucher_date, tenant_id, user_id, items, false)
        .await
}

pub async fn scan_by_short_code_with_mode(
    pool: &PgPool,
    code_hash: &[u8],
    voucher_date: NaiveDate,
    tenant_id: i64,
    user_id: i64,
    items: Option<&[OrderLineIn]>,
    demo_mode: bool,
) -> Result<ScanResult, sqlx::Error> {
    let mut tx = pool.begin().await?;

    let upd_sql = r#"
        WITH u AS (
            UPDATE vouchers
            SET status = 'used', used_at = now(),
                used_by_tenant_id = $2, scanned_by_user_id = $3
            WHERE voucher_date = $4
              AND short_code_hash = $1
              AND status = 'issued'
              AND (
                  ($5 = true AND voucher_date = (now() AT TIME ZONE 'Asia/Jakarta')::date)
                  OR (now() BETWEEN valid_from AND valid_until)
              )
            RETURNING id, staff_id, amount, used_at
        )
        SELECT u.id, s.name AS staff, s.unit, u.amount, u.used_at
        FROM u
        JOIN staff s ON s.id = u.staff_id
    "#;

    if let Some(row) = sqlx::query(upd_sql)
        .bind(code_hash)
        .bind(tenant_id)
        .bind(user_id)
        .bind(voucher_date)
        .bind(demo_mode)
        .fetch_optional(&mut *tx)
        .await?
    {
        return finalize_ok_scan_tx(tx, row, tenant_id, items).await;
    }

    tx.rollback().await?;

    diagnose_voucher(pool, "v.short_code_hash = $1", code_hash).await
}

async fn diagnose_voucher(
    pool: &PgPool,
    where_clause: &str,
    hash: &[u8],
) -> Result<ScanResult, sqlx::Error> {
    let diag_sql = format!(
        r#"
        SELECT v.status::text AS status, v.used_at, v.valid_from, v.valid_until,
               t.name AS tenant, s.name AS staff
        FROM vouchers v
        JOIN staff s ON s.id = v.staff_id
        LEFT JOIN tenants t ON t.id = v.used_by_tenant_id
        WHERE {}
        "#,
        where_clause
    );

    let row = sqlx::query(&diag_sql)
        .bind(hash)
        .fetch_optional(pool)
        .await?;
    match row {
        Some(r) => {
            let status: String = r.get("status");
            let used_at: Option<DateTime<Utc>> = r.get("used_at");
            let valid_from: DateTime<Utc> = r.get("valid_from");
            let valid_until: DateTime<Utc> = r.get("valid_until");
            let tenant: Option<String> = r.get("tenant");
            let staff: Option<String> = r.get("staff");

            match status.as_str() {
                "used" => Ok(ScanResult {
                    result: "used".to_string(),
                    success: false,
                    staff,
                    unit: None,
                    amount: None,
                    at: None,
                    used_at: used_at.map(|t| t.to_rfc3339()),
                    tenant,
                    message: Some("Voucher ini sudah digunakan sebelumnya".to_string()),
                    order: None,
                    today_count: None,
                }),
                "void" => Ok(ScanResult {
                    result: "void".to_string(),
                    success: false,
                    staff: None,
                    unit: None,
                    amount: None,
                    at: None,
                    used_at: None,
                    tenant: None,
                    message: Some("Voucher telah dibatalkan".to_string()),
                    order: None,
                    today_count: None,
                }),
                "issued" => {
                    let now = Utc::now();
                    let message = if now < valid_from {
                        "Voucher belum berlaku (di luar jam makan siang)".to_string()
                    } else if now > valid_until {
                        "Voucher sudah kedaluwarsa (di luar jam makan siang)".to_string()
                    } else {
                        "Voucher sudah di luar jam berlaku".to_string()
                    };
                    Ok(ScanResult {
                        result: "expired".to_string(),
                        success: false,
                        staff: None,
                        unit: None,
                        amount: None,
                        at: None,
                        used_at: None,
                        tenant: None,
                        message: Some(message),
                        order: None,
                        today_count: None,
                    })
                }
                _ => Ok(ScanResult {
                    result: "expired".to_string(),
                    success: false,
                    staff: None,
                    unit: None,
                    amount: None,
                    at: None,
                    used_at: None,
                    tenant: None,
                    message: Some("Voucher sudah tidak berlaku".to_string()),
                    order: None,
                    today_count: None,
                }),
            }
        }
        None => Ok(ScanResult {
            result: "invalid".to_string(),
            success: false,
            staff: None,
            unit: None,
            amount: None,
            at: None,
            used_at: None,
            tenant: None,
            message: Some("Kode voucher tidak valid atau tidak terdaftar".to_string()),
            order: None,
            today_count: None,
        }),
    }
}

// ── Item Pesanan Menu Kantin (Voucher Items) ───────────────────────

async fn record_order_items_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    voucher_id: i64,
    tenant_id: i64,
    items: &[OrderLineIn],
) -> Option<OrderOut> {
    if items.is_empty() {
        return None;
    }

    let mut out_items = Vec::new();
    let mut total = 0;

    for item in items {
        if item.qty <= 0 {
            continue;
        }
        // Batasi qty antara 1 s/d 20 sesuai constraint database
        let valid_qty = item.qty.clamp(1, 20);

        // Hanya masukkan menu yang aktif (is_available = true) dan milik stan ini
        let sql = "SELECT name, price FROM menu_items WHERE id = $1 AND tenant_id = $2 AND is_available = true";
        if let Ok(Some(row)) = sqlx::query(sql)
            .bind(item.id)
            .bind(tenant_id)
            .fetch_optional(&mut **tx)
            .await
        {
            let name: String = row.get("name");
            let price: i32 = row.get("price");
            let subtotal = price * valid_qty;

            let ins_sql = r#"
                INSERT INTO voucher_items (voucher_id, menu_item_id, name, price, qty)
                VALUES ($1, $2, $3, $4, $5)
            "#;
            let ins_res = sqlx::query(ins_sql)
                .bind(voucher_id)
                .bind(item.id)
                .bind(&name)
                .bind(price)
                .bind(valid_qty)
                .execute(&mut **tx)
                .await;

            // Hanya sertakan di rincian pesanan jika penyimpanan ke database berhasil
            if ins_res.is_ok() {
                total += subtotal;
                out_items.push(OrderLineOut {
                    name,
                    qty: valid_qty,
                    price,
                    subtotal,
                });
            }
        }
    }

    if out_items.is_empty() {
        return None;
    }

    let voucher_amount: i32 = sqlx::query_scalar("SELECT amount FROM vouchers WHERE id = $1")
        .bind(voucher_id)
        .fetch_optional(&mut **tx)
        .await
        .ok()
        .flatten()
        .unwrap_or(5000);
    let pay = if total > voucher_amount {
        total - voucher_amount
    } else {
        0
    };
    Some(OrderOut {
        items: out_items,
        total,
        pay,
    })
}

pub async fn record_order_items(
    pool: &PgPool,
    voucher_id: i64,
    tenant_id: i64,
    items: &[OrderLineIn],
) -> Option<OrderOut> {
    let mut tx = pool.begin().await.ok()?;
    let res = record_order_items_tx(&mut tx, voucher_id, tenant_id, items).await;
    if res.is_some() {
        tx.commit().await.ok()?;
    }
    res
}

// ── Verifikasi Login Pengguna (Auth) ──────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginError {
    UsernameRequired,
    PasswordRequired,
    InvalidCredentials,
    NewlyLocked { user_id: i64 },
    Server,
}

impl LoginError {
    pub fn user_message(&self) -> &'static str {
        match self {
            LoginError::UsernameRequired => "Username wajib diisi",
            LoginError::PasswordRequired => "Password wajib diisi",
            LoginError::InvalidCredentials | LoginError::NewlyLocked { .. } => {
                "Username atau password salah"
            }
            LoginError::Server => "Terjadi kesalahan pada server. Silakan coba lagi.",
        }
    }
}

impl std::fmt::Display for LoginError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.user_message())
    }
}

impl std::error::Error for LoginError {}

impl PartialEq<&str> for LoginError {
    fn eq(&self, other: &&str) -> bool {
        self.user_message() == *other
    }
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct AuthUserState {
    pub id: i64,
    pub role: String,
    pub display_name: String,
    pub is_active: bool,
    pub session_version: i32,
}

/// Cari akun portal Admin/Keuangan untuk login Microsoft SSO.
///
/// Pencocokan HANYA memakai `microsoft_oid` atau alamat email LENGKAP persis
/// (`LOWER(username) = LOWER(email)`) — tidak pernah memotong bagian sebelum `@`
/// sehingga akun dengan prefix sama (mis. `admin@upitra.ac.id` vs
/// `admin@student.upitra.ac.id`) tidak dapat saling masuk.
pub async fn find_portal_user_by_ms(
    pool: &PgPool,
    ms_oid: Option<&str>,
    ms_email: &str,
    requested_role: &str,
) -> Result<Option<(i64, String, String, i32)>, sqlx::Error> {
    sqlx::query_as(
        r#"
        SELECT id, role::text AS role, display_name, session_version
        FROM users
        WHERE is_active = true
          AND role::text IN ('admin', 'finance')
          AND (
              ($1::text IS NOT NULL AND microsoft_oid::text = LOWER($1))
              OR LOWER(username) = LOWER($2)
          )
        ORDER BY
            CASE WHEN $1::text IS NOT NULL AND microsoft_oid::text = LOWER($1) THEN 0 ELSE 1 END,
            CASE WHEN role::text = $3 THEN 0 ELSE 1 END,
            id ASC
        LIMIT 1
        "#,
    )
    .bind(ms_oid)
    .bind(ms_email)
    .bind(requested_role)
    .fetch_optional(pool)
    .await
}

pub async fn get_auth_user_state(
    pool: &PgPool,
    user_id: i64,
) -> Result<Option<AuthUserState>, sqlx::Error> {
    sqlx::query_as::<_, AuthUserState>(
        r#"
        SELECT id, role::text AS role, display_name, is_active, session_version
        FROM users
        WHERE id = $1
        "#,
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await
}

pub async fn bump_user_session_version(pool: &PgPool, user_id: i64) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE users SET session_version = session_version + 1 WHERE id = $1")
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn verify_user_login(
    pool: &PgPool,
    role: &str,
    identifier: &str,
    password: &str,
) -> Result<User, LoginError> {
    #[derive(sqlx::FromRow)]
    struct LoginUserRow {
        id: i64,
        role: String,
        username: Option<String>,
        password_hash: Option<String>,
        display_name: String,
        is_active: bool,
        is_locked: bool,
        session_version: i32,
    }

    let id_clean = identifier.trim();

    // Tolak username kosong — mencegah login tanpa identifier
    if id_clean.is_empty() {
        return Err(LoginError::UsernameRequired);
    }
    // Jangan trim password agar spasi yang disengaja tetap diverifikasi persis.
    if password.is_empty() {
        return Err(LoginError::PasswordRequired);
    }

    // Hanya cocokkan kolom username yang unik (BUKAN display_name).
    let sql = r#"
        SELECT id, role::text AS role, username, password_hash, display_name, is_active,
               (locked_until IS NOT NULL AND locked_until > now()) AS is_locked,
               session_version
        FROM users
        WHERE role::text = $1
          AND LOWER(username) = LOWER($2)
        LIMIT 1
    "#;

    let user: Option<LoginUserRow> = sqlx::query_as::<_, LoginUserRow>(sql)
        .bind(role)
        .bind(id_clean)
        .fetch_optional(pool)
        .await
        .map_err(|_| LoginError::Server)?;

    let u = match user {
        Some(u) if u.is_active && !u.is_locked => u,
        _ => {
            // Samakan waktu respons saat akun tidak ada, nonaktif, atau terkunci.
            let _ = crate::crypto::verify_password(password, crate::crypto::dummy_password_hash());
            return Err(LoginError::InvalidCredentials);
        }
    };

    let hash = u.password_hash.as_deref().unwrap_or("");

    // Verifikasi password murni dengan Argon2id — tolak plaintext legacy (K-1)
    if !crate::crypto::verify_password(password, hash) {
        // Satu UPDATE atomik: reset ke 1 jika kunci sebelumnya sudah lewat,
        // selain itu naikkan counter dan kunci 15 menit pada kegagalan ke-5.
        let upd_fail_sql = r#"
            UPDATE users
            SET
                failed_logins = CASE
                    WHEN locked_until IS NOT NULL AND locked_until <= now() THEN 1::smallint
                    ELSE LEAST(failed_logins + 1, 32767)::smallint
                END,
                locked_until = CASE
                    WHEN locked_until IS NOT NULL AND locked_until <= now() THEN NULL
                    WHEN failed_logins + 1 >= 5 THEN now() + interval '15 minutes'
                    ELSE NULL
                END
            WHERE id = $1
              AND (locked_until IS NULL OR locked_until <= now())
            RETURNING failed_logins, locked_until
        "#;
        let upd_row: Option<(i16, Option<DateTime<Utc>>)> = sqlx::query_as(upd_fail_sql)
            .bind(u.id)
            .fetch_optional(pool)
            .await
            .map_err(|_| LoginError::Server)?;

        if let Some((_, Some(_))) = upd_row {
            return Err(LoginError::NewlyLocked { user_id: u.id });
        }

        return Err(LoginError::InvalidCredentials);
    }

    // Login berhasil -> reset penghitung & lock secara atomik (tetap jaga race jika terkunci bersamaan)
    let reset_sql = r#"
        UPDATE users
        SET failed_logins = 0,
            locked_until = NULL
        WHERE id = $1
          AND is_active = true
          AND (locked_until IS NULL OR locked_until <= now())
        RETURNING id
    "#;
    let reset_row: Option<(i64,)> = sqlx::query_as(reset_sql)
        .bind(u.id)
        .fetch_optional(pool)
        .await
        .map_err(|_| LoginError::Server)?;

    if reset_row.is_none() {
        return Err(LoginError::InvalidCredentials);
    }

    Ok(User {
        id: u.id,
        role: u.role,
        username: u.username,
        password_hash: u.password_hash,
        display_name: u.display_name,
        is_active: u.is_active,
        session_version: u.session_version,
    })
}

// ── Auto Expire Job (Tandai Voucher Kedaluwarsa) ──────────────────

pub async fn auto_expire_vouchers(pool: &PgPool) -> Result<u64, sqlx::Error> {
    auto_expire_vouchers_with_mode(pool, false).await
}

pub async fn auto_expire_vouchers_with_mode(
    pool: &PgPool,
    demo_mode: bool,
) -> Result<u64, sqlx::Error> {
    let sql = if demo_mode {
        r#"
        UPDATE vouchers
        SET status = 'expired'
        WHERE status = 'issued'
          AND voucher_date < (now() AT TIME ZONE 'Asia/Jakarta')::date
        "#
    } else {
        r#"
        UPDATE vouchers
        SET status = 'expired'
        WHERE status = 'issued'
          AND (now() > valid_until OR voucher_date < CURRENT_DATE)
        "#
    };
    let res = sqlx::query(sql).execute(pool).await?;
    Ok(res.rows_affected())
}

/// Varian transaksional + berbasis tanggal WIB untuk job close-day.
/// Menandai SEMUA voucher `issued` pada tanggal bisnis tersebut menjadi `expired`,
/// dalam transaksi pemanggil agar atomik bersama pembuatan settlement.
pub async fn auto_expire_vouchers_for_date_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    business_date: NaiveDate,
) -> Result<u64, sqlx::Error> {
    let sql = r#"
        UPDATE vouchers
        SET status = 'expired'
        WHERE voucher_date = $1
          AND status = 'issued'
    "#;
    let res = sqlx::query(sql)
        .bind(business_date)
        .execute(&mut **tx)
        .await?;
    Ok(res.rows_affected())
}

// ── Laporan Hari Ini (Kasir) ──────────────────────────────────────

pub async fn get_tenant_today_stats(
    pool: &PgPool,
    tenant_id: i64,
) -> Result<TodayData, sqlx::Error> {
    let sql = r#"
        SELECT COALESCE(count(*), 0) AS count,
               COALESCE(sum(amount), 0) AS total
        FROM vouchers
        WHERE used_by_tenant_id = $1
          AND (used_at AT TIME ZONE 'Asia/Jakarta')::date = (now() AT TIME ZONE 'Asia/Jakarta')::date
          AND status = 'used'
    "#;
    let row = sqlx::query(sql).bind(tenant_id).fetch_one(pool).await?;

    let recent_sql = r#"
        SELECT s.name AS staff_name, s.unit, v.amount, v.used_at,
               (v.status = 'void') AS voided
        FROM vouchers v
        JOIN staff s ON s.id = v.staff_id
        WHERE v.used_by_tenant_id = $1
          AND (v.used_at AT TIME ZONE 'Asia/Jakarta')::date = (now() AT TIME ZONE 'Asia/Jakarta')::date
          AND v.status IN ('used', 'void')
        ORDER BY v.used_at DESC
        LIMIT 10
    "#;
    let recent_rows = sqlx::query(recent_sql)
        .bind(tenant_id)
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    let recent = recent_rows
        .into_iter()
        .map(|r| {
            let used_at: DateTime<Utc> = r.get("used_at");
            crate::models::RecentScanItem {
                staff_name: r.get("staff_name"),
                unit: r.get("unit"),
                amount: r.get("amount"),
                used_at: used_at.to_rfc3339(),
                voided: r.get("voided"),
            }
        })
        .collect();

    Ok(TodayData {
        count: row.get("count"),
        total: row.get("total"),
        recent,
    })
}

/// Riwayat scan voucher bulanan untuk satu stan kantin (`tenant_id`).
/// Seluruh pengelompokan tanggal & jam memakai zona waktu WIB (`Asia/Jakarta`).
/// Voucher berstatus `void` tetap ditampilkan pada daftar harian dengan `voided = true`,
/// namun tidak dihitung ke total scan sah (`count`) maupun total nominal (`total`).
pub async fn get_tenant_monthly_history(
    pool: &PgPool,
    tenant_id: i64,
    month: NaiveDate,
) -> Result<TenantHistoryData, sqlx::Error> {
    use std::collections::BTreeMap;

    let month_start = NaiveDate::from_ymd_opt(month.year(), month.month(), 1)
        .expect("tanggal awal bulan selalu valid");
    let next_month_start = if month_start.month() == 12 {
        NaiveDate::from_ymd_opt(month_start.year() + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(month_start.year(), month_start.month() + 1, 1)
    }
    .expect("tanggal awal bulan berikutnya selalu valid");

    let wib = FixedOffset::east_opt(7 * 3600).expect("offset WIB selalu valid");
    let start_utc = month_start
        .and_hms_opt(0, 0, 0)
        .expect("jam 00:00:00 selalu valid")
        .and_local_timezone(wib)
        .unwrap()
        .with_timezone(&Utc);
    let end_utc = next_month_start
        .and_hms_opt(0, 0, 0)
        .expect("jam 00:00:00 selalu valid")
        .and_local_timezone(wib)
        .unwrap()
        .with_timezone(&Utc);

    let rows = sqlx::query(
        r#"
        SELECT v.id,
               s.name AS staff_name,
               s.unit,
               v.amount,
               v.used_at,
               (v.status = 'void') AS voided,
               (v.used_at AT TIME ZONE 'Asia/Jakarta')::date AS wib_date,
               TO_CHAR(v.used_at AT TIME ZONE 'Asia/Jakarta', 'HH24:MI') AS wib_time
        FROM vouchers v
        JOIN staff s ON s.id = v.staff_id
        WHERE v.used_by_tenant_id = $1
          AND v.used_at IS NOT NULL
          AND v.used_at >= $2
          AND v.used_at < $3
          AND v.status IN ('used', 'void')
        ORDER BY v.used_at DESC, v.id DESC
        "#,
    )
    .bind(tenant_id)
    .bind(start_utc)
    .bind(end_utc)
    .fetch_all(pool)
    .await?;

    let mut total_count: i64 = 0;
    let mut total_amount: i64 = 0;
    let mut total_void: i64 = 0;
    let mut grouped: BTreeMap<NaiveDate, HistoryDayGroup> = BTreeMap::new();

    for r in rows {
        let id: i64 = r.get("id");
        let staff_name: String = r.get("staff_name");
        let unit: String = r.get("unit");
        let amount: i32 = r.get("amount");
        let used_at: DateTime<Utc> = r.get("used_at");
        let voided: bool = r.get("voided");
        let wib_date: NaiveDate = r.get("wib_date");
        let wib_time: String = r.get("wib_time");

        let day = grouped.entry(wib_date).or_insert_with(|| HistoryDayGroup {
            date: wib_date.format("%Y-%m-%d").to_string(),
            count: 0,
            total: 0,
            void_count: 0,
            items: Vec::new(),
        });

        if voided {
            total_void += 1;
            day.void_count += 1;
        } else {
            total_count += 1;
            total_amount += amount as i64;
            day.count += 1;
            day.total += amount as i64;
        }

        day.items.push(HistoryScanItem {
            id,
            staff_name,
            unit,
            amount,
            used_at: used_at.to_rfc3339(),
            time_wib: wib_time,
            voided,
        });
    }

    let days: Vec<HistoryDayGroup> = grouped.into_values().rev().collect();

    Ok(TenantHistoryData {
        month: month_start.format("%Y-%m").to_string(),
        count: total_count,
        total: total_amount,
        void_count: total_void,
        days,
    })
}

// ── Audit Log (T-3 / A7: Jejak Audit Kriptografis / Tamper-Evident) ──

/// Kunci advisory untuk menyerialkan penulis hash chain audit_log.
/// Dipakai sebagai pg_advisory_xact_lock sehingga lepas otomatis saat transaksi selesai.
const AUDIT_CHAIN_ADVISORY_LOCK: i64 = 0x4155_4449_545F_4348; // "AUDIT_CH"

fn update_hash_opt_str(hasher: &mut sha2::Sha256, val: Option<&str>) {
    use sha2::Digest;
    match val {
        Some(s) => {
            hasher.update([1u8]);
            hasher.update((s.len() as u64).to_le_bytes());
            hasher.update(s.as_bytes());
        }
        None => hasher.update([0u8]),
    }
}

/// Rumus tunggal hash berantai untuk entri `audit_log`.
/// Menyertakan prev_hash, action, user_id, voucher_id, created_at (mikrodetik UTC),
/// detail, reason, dan ip agar seluruh field audit tidak dapat dimanipulasi diam-diam.
#[allow(clippy::too_many_arguments)]
pub fn compute_audit_row_hash(
    prev_hash: &[u8],
    action: &str,
    user_id: Option<i64>,
    voucher_id: Option<i64>,
    created_at: chrono::DateTime<chrono::Utc>,
    detail: &serde_json::Value,
    reason: Option<&str>,
    ip: Option<&str>,
) -> Vec<u8> {
    use sha2::{Digest, Sha256};

    let mut hasher = Sha256::new();
    hasher.update(prev_hash);
    hasher.update((action.len() as u64).to_le_bytes());
    hasher.update(action.as_bytes());
    match user_id {
        Some(uid) => {
            hasher.update([1u8]);
            hasher.update(uid.to_le_bytes());
        }
        None => hasher.update([0u8]),
    }
    match voucher_id {
        Some(vid) => {
            hasher.update([1u8]);
            hasher.update(vid.to_le_bytes());
        }
        None => hasher.update([0u8]),
    }
    hasher.update(created_at.timestamp_micros().to_le_bytes());
    let detail_str = detail.to_string();
    hasher.update((detail_str.len() as u64).to_le_bytes());
    hasher.update(detail_str.as_bytes());
    update_hash_opt_str(&mut hasher, reason);
    update_hash_opt_str(&mut hasher, ip);
    hasher.finalize().to_vec()
}

/// Menulis entri audit_log di DALAM transaksi pemanggil.
/// Hash chain diamankan dengan advisory lock transaksional agar dua penulis
/// tidak membaca prev_hash yang sama (tidak memutus rantai).
pub async fn write_audit_log_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    user_id: Option<i64>,
    action: &str,
    voucher_id: Option<i64>,
    detail: serde_json::Value,
    reason: Option<&str>,
    ip_str: Option<&str>,
) -> Result<i64, sqlx::Error> {
    // Serialisasi penulisan hash chain selama transaksi ini berlangsung.
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(AUDIT_CHAIN_ADVISORY_LOCK)
        .execute(&mut **tx)
        .await?;

    // Ambil row_hash terakhir untuk hash chaining
    let last_hash_opt: Option<(Vec<u8>,)> =
        sqlx::query_as("SELECT row_hash FROM audit_log ORDER BY id DESC LIMIT 1")
            .fetch_optional(&mut **tx)
            .await?;

    let prev_hash = match last_hash_opt {
        Some((h,)) => h,
        None => vec![0u8; 32],
    };

    // Samakan presisi mikrodetik dengan tipe timestamptz PostgreSQL.
    let now_raw = chrono::Utc::now();
    let now = chrono::DateTime::from_timestamp_micros(now_raw.timestamp_micros()).unwrap_or(now_raw);

    // Kanonisasi IP sebelum hashing dan penyimpanan inet agar hasil roundtrip host(ip) identik.
    let valid_ip: Option<String> = ip_str.and_then(|s| {
        let trimmed = s.trim();
        if trimmed.eq_ignore_ascii_case("localhost") {
            Some("127.0.0.1".to_string())
        } else {
            crate::net::parse_canonical_ip(trimmed)
        }
    });

    let row_hash = compute_audit_row_hash(
        &prev_hash,
        action,
        user_id,
        voucher_id,
        now,
        &detail,
        reason,
        valid_ip.as_deref(),
    );

    let sql = r#"
        INSERT INTO audit_log (
            created_at, user_id, action, voucher_id, detail, reason, ip, prev_hash, row_hash
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7::inet, $8, $9)
        RETURNING id
    "#;

    let row: (i64,) = sqlx::query_as(sql)
        .bind(now)
        .bind(user_id)
        .bind(action)
        .bind(voucher_id)
        .bind(detail)
        .bind(reason)
        .bind(valid_ip.as_deref())
        .bind(prev_hash)
        .bind(row_hash)
        .fetch_one(&mut **tx)
        .await?;

    Ok(row.0)
}

/// Versi mandiri: membuka transaksi sendiri lalu memakai `write_audit_log_tx`.
pub async fn write_audit_log(
    pool: &PgPool,
    user_id: Option<i64>,
    action: &str,
    voucher_id: Option<i64>,
    detail: serde_json::Value,
    reason: Option<&str>,
    ip_str: Option<&str>,
) -> Result<i64, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let id =
        write_audit_log_tx(&mut tx, user_id, action, voucher_id, detail, reason, ip_str).await?;
    tx.commit().await?;
    Ok(id)
}

// ── Employees Queries (Tahap B) ───────────────────────────────────

#[derive(Default, Clone, Debug)]
pub struct EmployeeFilter {
    pub q: Option<String>,
    pub kategori_any: Option<Vec<String>>,
    pub fakultas: Option<String>,
    pub prodi: Option<String>,
    pub unit_kerja: Option<String>,
    pub jabatan_fungsional: Option<String>,
    pub is_active: Option<bool>,
    pub perlu_tinjauan: Option<bool>,
    pub nidn_pinjam: Option<bool>,
    pub has_email: Option<bool>,
    pub sort_by: Option<String>,
    pub sort_dir: Option<String>,
    pub page: i64,
    pub limit: i64,
}

pub async fn list_employees(
    pool: &PgPool,
    filter: &EmployeeFilter,
) -> Result<(Vec<Employee>, i64, Vec<String>, Vec<String>), sqlx::Error> {
    let q_pat = filter
        .q
        .as_deref()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{}%", s));

    let kat = filter.kategori_any.as_ref().and_then(|list| {
        let cleaned: Vec<String> = list
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if cleaned.is_empty() {
            None
        } else {
            Some(cleaned)
        }
    });

    let fak = filter
        .fakultas
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let prodi = filter
        .prodi
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let unit_kerja = filter
        .unit_kerja
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let jabfung = filter
        .jabatan_fungsional
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let page = filter.page.max(1);
    let limit = filter.limit.clamp(1, 200);
    let offset = (page - 1) * limit;

    let count_sql = r#"
        SELECT COUNT(*)
        FROM employees
        WHERE ($1::text IS NULL OR LOWER(nama_lengkap) LIKE $1 OR LOWER(COALESCE(nidn, '')) LIKE $1 OR LOWER(COALESCE(email, '')) LIKE $1 OR LOWER(fakultas) LIKE $1 OR LOWER(prodi) LIKE $1 OR LOWER(unit_kerja) LIKE $1 OR LOWER(jabatan_fungsional) LIKE $1 OR LOWER(jabatan_struktural) LIKE $1)
          AND ($2::text[] IS NULL OR kategori::text = ANY($2))
          AND ($3::text IS NULL OR LOWER(fakultas) = LOWER($3))
          AND ($4::text IS NULL OR LOWER(prodi) = LOWER($4))
          AND ($5::text IS NULL OR LOWER(unit_kerja) = LOWER($5))
          AND ($6::text IS NULL OR (LOWER($6) IN ('kosong', 'belum ada') AND jabatan_fungsional = '') OR (LOWER($6) NOT IN ('kosong', 'belum ada') AND LOWER(jabatan_fungsional) = LOWER($6)))
          AND ($7::boolean IS NULL OR is_active = $7)
          AND ($8::boolean IS NULL OR perlu_tinjauan = $8)
          AND ($9::boolean IS NULL OR nidn_pinjam = $9)
          AND ($10::boolean IS NULL OR (($10 = true AND email IS NOT NULL AND email <> '') OR ($10 = false AND (email IS NULL OR email = ''))))
    "#;

    let total: i64 = sqlx::query_scalar(count_sql)
        .bind(&q_pat)
        .bind(&kat)
        .bind(&fak)
        .bind(&prodi)
        .bind(&unit_kerja)
        .bind(&jabfung)
        .bind(filter.is_active)
        .bind(filter.perlu_tinjauan)
        .bind(filter.nidn_pinjam)
        .bind(filter.has_email)
        .fetch_one(pool)
        .await?;

    let dir = match filter
        .sort_dir
        .as_deref()
        .map(|s| s.to_ascii_uppercase())
        .as_deref()
    {
        Some("DESC") => "DESC",
        _ => "ASC",
    };
    let order_clause = match filter.sort_by.as_deref().unwrap_or("") {
        "nama_lengkap" => format!("nama_lengkap {}, id ASC", dir),
        "kategori" => format!("kategori::text {}, nama_lengkap ASC", dir),
        "fakultas" => format!("fakultas {}, prodi ASC, nama_lengkap ASC", dir),
        "unit_kerja" => format!("unit_kerja {}, nama_lengkap ASC", dir),
        "prodi" => format!("prodi {}, nama_lengkap ASC", dir),
        "jabatan_fungsional" => format!("jabatan_fungsional {}, nama_lengkap ASC", dir),
        "is_active" => format!("is_active {}, nama_lengkap ASC", dir),
        "perlu_tinjauan" => format!("perlu_tinjauan {}, nama_lengkap ASC", dir),
        _ => "is_active DESC, perlu_tinjauan DESC, nama_lengkap ASC".to_string(),
    };

    let list_sql = format!(
        r#"
        SELECT id, source_key, nama_lengkap, nama_ternormalisasi,
               kategori::text AS kategori, unit_kerja, fakultas, prodi,
               jabatan_fungsional, jabatan_struktural, nidn, email,
               is_active, nidn_pinjam, perlu_tinjauan, catatan_status,
               created_at, updated_at
        FROM employees
        WHERE ($1::text IS NULL OR LOWER(nama_lengkap) LIKE $1 OR LOWER(COALESCE(nidn, '')) LIKE $1 OR LOWER(COALESCE(email, '')) LIKE $1 OR LOWER(fakultas) LIKE $1 OR LOWER(prodi) LIKE $1 OR LOWER(unit_kerja) LIKE $1 OR LOWER(jabatan_fungsional) LIKE $1 OR LOWER(jabatan_struktural) LIKE $1)
          AND ($2::text[] IS NULL OR kategori::text = ANY($2))
          AND ($3::text IS NULL OR LOWER(fakultas) = LOWER($3))
          AND ($4::text IS NULL OR LOWER(prodi) = LOWER($4))
          AND ($5::text IS NULL OR LOWER(unit_kerja) = LOWER($5))
          AND ($6::text IS NULL OR (LOWER($6) IN ('kosong', 'belum ada') AND jabatan_fungsional = '') OR (LOWER($6) NOT IN ('kosong', 'belum ada') AND LOWER(jabatan_fungsional) = LOWER($6)))
          AND ($7::boolean IS NULL OR is_active = $7)
          AND ($8::boolean IS NULL OR perlu_tinjauan = $8)
          AND ($9::boolean IS NULL OR nidn_pinjam = $9)
          AND ($10::boolean IS NULL OR (($10 = true AND email IS NOT NULL AND email <> '') OR ($10 = false AND (email IS NULL OR email = ''))))
        ORDER BY {}
        LIMIT $11 OFFSET $12
    "#,
        order_clause
    );

    let rows = sqlx::query_as::<_, Employee>(&list_sql)
        .bind(&q_pat)
        .bind(&kat)
        .bind(&fak)
        .bind(&prodi)
        .bind(&unit_kerja)
        .bind(&jabfung)
        .bind(filter.is_active)
        .bind(filter.perlu_tinjauan)
        .bind(filter.nidn_pinjam)
        .bind(filter.has_email)
        .bind(limit)
        .bind(offset)
        .fetch_all(pool)
        .await?;

    let fak_facets: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT fakultas FROM employees WHERE fakultas <> '' ORDER BY fakultas ASC",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    let prodi_facets: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT prodi FROM employees WHERE prodi <> '' AND ($1::text IS NULL OR LOWER(fakultas) = LOWER($1)) ORDER BY prodi ASC",
    )
    .bind(&fak)
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    Ok((rows, total, fak_facets, prodi_facets))
}

pub async fn get_employee_filters(pool: &PgPool) -> Result<serde_json::Value, sqlx::Error> {
    use std::collections::BTreeMap;

    let pairs = sqlx::query(
        r#"
        SELECT DISTINCT fakultas, prodi
        FROM employees
        WHERE fakultas <> '' OR prodi <> ''
        ORDER BY fakultas ASC, prodi ASC
        "#,
    )
    .fetch_all(pool)
    .await?;

    let mut fakultas_set = std::collections::BTreeSet::new();
    let mut prodi_set = std::collections::BTreeSet::new();
    let mut prodi_per_fakultas: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for r in pairs {
        let f: String = r.get("fakultas");
        let p: String = r.get("prodi");
        if !f.is_empty() {
            fakultas_set.insert(f.clone());
            let entry = prodi_per_fakultas.entry(f).or_default();
            if !p.is_empty() && !entry.contains(&p) {
                entry.push(p.clone());
            }
        }
        if !p.is_empty() {
            prodi_set.insert(p);
        }
    }

    let mut jab_rows: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT jabatan_fungsional FROM employees WHERE jabatan_fungsional <> '' ORDER BY jabatan_fungsional ASC",
    )
    .fetch_all(pool)
    .await?;
    if !jab_rows.iter().any(|j| j.eq_ignore_ascii_case("Belum ada")) {
        jab_rows.push("Belum ada".to_string());
    }

    let unit_rows: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT unit_kerja FROM employees WHERE unit_kerja <> '' ORDER BY unit_kerja ASC",
    )
    .fetch_all(pool)
    .await?;

    Ok(serde_json::json!({
        "fakultas": fakultas_set.into_iter().collect::<Vec<_>>(),
        "prodi": prodi_set.into_iter().collect::<Vec<_>>(),
        "prodi_per_fakultas": prodi_per_fakultas,
        "unit_kerja": unit_rows,
        "jabatan_fungsional": jab_rows,
    }))
}

pub async fn get_employee_by_id(pool: &PgPool, id: i64) -> Result<Option<Employee>, sqlx::Error> {
    let sql = r#"
        SELECT id, source_key, nama_lengkap, nama_ternormalisasi,
               kategori::text AS kategori, unit_kerja, fakultas, prodi,
               jabatan_fungsional, jabatan_struktural, nidn, email,
               is_active, nidn_pinjam, perlu_tinjauan, catatan_status,
               created_at, updated_at
        FROM employees
        WHERE id = $1
    "#;
    sqlx::query_as::<_, Employee>(sql)
        .bind(id)
        .fetch_optional(pool)
        .await
}

pub async fn get_employees_summary(pool: &PgPool) -> Result<serde_json::Value, sqlx::Error> {
    let counts = sqlx::query(
        r#"
        SELECT
            COUNT(*) AS total,
            COUNT(*) FILTER (WHERE is_active = true) AS aktif,
            COUNT(*) FILTER (WHERE is_active = false) AS non_aktif,
            COUNT(*) FILTER (WHERE perlu_tinjauan = true) AS perlu_tinjauan,
            COUNT(*) FILTER (WHERE nidn_pinjam = true) AS nidn_pinjam,
            COUNT(*) FILTER (WHERE kategori = 'dosen_tetap') AS dosen_tetap,
            COUNT(*) FILTER (WHERE kategori = 'dosen_tidak_tetap') AS dosen_tidak_tetap,
            COUNT(*) FILTER (WHERE kategori = 'tendik') AS tendik,
            COUNT(*) FILTER (WHERE kategori <> 'tendik' AND is_active = true) AS dosen_aktif,
            COUNT(*) FILTER (WHERE kategori <> 'tendik' AND is_active = false) AS dosen_non_aktif,
            COUNT(*) FILTER (WHERE kategori = 'tendik' AND is_active = true) AS tendik_aktif,
            COUNT(*) FILTER (WHERE kategori = 'tendik' AND is_active = false) AS tendik_non_aktif
        FROM employees
        "#,
    )
    .fetch_one(pool)
    .await?;

    let fak_rows = sqlx::query(
        r#"
        SELECT
            CASE WHEN fakultas = '' THEN 'Tanpa Fakultas' ELSE fakultas END AS fakultas,
            COUNT(*) AS total,
            COUNT(*) FILTER (WHERE is_active = true) AS aktif
        FROM employees
        WHERE fakultas <> '' OR kategori <> 'tendik'
        GROUP BY 1
        ORDER BY total DESC, 1 ASC
        "#,
    )
    .fetch_all(pool)
    .await?;

    let per_fakultas: Vec<serde_json::Value> = fak_rows
        .into_iter()
        .map(|r| {
            serde_json::json!({
                "fakultas": r.get::<String, _>("fakultas"),
                "total": r.get::<i64, _>("total"),
                "aktif": r.get::<i64, _>("aktif"),
            })
        })
        .collect();

    let unit_rows = sqlx::query(
        r#"
        SELECT
            unit_kerja,
            COUNT(*) AS total,
            COUNT(*) FILTER (WHERE is_active = true) AS aktif
        FROM employees
        WHERE unit_kerja <> ''
        GROUP BY 1
        ORDER BY total DESC, 1 ASC
        "#,
    )
    .fetch_all(pool)
    .await?;

    let per_unit_kerja: Vec<serde_json::Value> = unit_rows
        .into_iter()
        .map(|r| {
            serde_json::json!({
                "unit_kerja": r.get::<String, _>("unit_kerja"),
                "total": r.get::<i64, _>("total"),
                "aktif": r.get::<i64, _>("aktif"),
            })
        })
        .collect();

    let jab_rows = sqlx::query(
        r#"
        SELECT
            CASE WHEN jabatan_fungsional = '' THEN 'Belum Ada' ELSE jabatan_fungsional END AS jabatan,
            COUNT(*) AS count
        FROM employees
        WHERE kategori <> 'tendik'
        GROUP BY 1
        ORDER BY count DESC, 1 ASC
        "#,
    )
    .fetch_all(pool)
    .await?;

    let per_jabatan: Vec<serde_json::Value> = jab_rows
        .into_iter()
        .map(|r| {
            serde_json::json!({
                "jabatan": r.get::<String, _>("jabatan"),
                "count": r.get::<i64, _>("count"),
            })
        })
        .collect();

    Ok(serde_json::json!({
        "total": counts.get::<i64, _>("total"),
        "aktif": counts.get::<i64, _>("aktif"),
        "non_aktif": counts.get::<i64, _>("non_aktif"),
        "dosen_aktif": counts.get::<i64, _>("dosen_aktif"),
        "dosen_non_aktif": counts.get::<i64, _>("dosen_non_aktif"),
        "tendik_aktif": counts.get::<i64, _>("tendik_aktif"),
        "tendik_non_aktif": counts.get::<i64, _>("tendik_non_aktif"),
        "perlu_tinjauan": counts.get::<i64, _>("perlu_tinjauan"),
        "nidn_pinjam": counts.get::<i64, _>("nidn_pinjam"),
        "per_kategori": {
            "dosen_tetap": counts.get::<i64, _>("dosen_tetap"),
            "dosen_tidak_tetap": counts.get::<i64, _>("dosen_tidak_tetap"),
            "tendik": counts.get::<i64, _>("tendik"),
        },
        "per_fakultas": per_fakultas,
        "per_unit_kerja": per_unit_kerja,
        "per_jabatan_fungsional": per_jabatan,
    }))
}

pub async fn create_employee(
    pool: &PgPool,
    in_data: &EmployeeCreateInput,
) -> Result<Employee, sqlx::Error> {
    use crate::employee_normalization::{
        clean_jabatan_fungsional, is_fakultas_name, make_source_key, normalize_fakultas,
        normalize_person_name, normalize_prodi, normalize_unit_kerja,
    };

    let nama = in_data.nama_lengkap.trim().to_string();
    let nama_norm = normalize_person_name(&nama);
    let mut unit_kerja = normalize_unit_kerja(&in_data.unit_kerja);
    let fakultas = if in_data.fakultas.trim().is_empty() {
        String::new()
    } else if in_data.kategori == "tendik" {
        if is_fakultas_name(&in_data.fakultas) {
            normalize_fakultas(&in_data.fakultas)
        } else {
            if unit_kerja.is_empty() {
                unit_kerja = normalize_unit_kerja(&in_data.fakultas);
            }
            String::new()
        }
    } else {
        normalize_fakultas(&in_data.fakultas)
    };
    let prodi = if in_data.prodi.trim().is_empty() {
        String::new()
    } else {
        normalize_prodi(&in_data.prodi)
    };
    let jabfung = clean_jabatan_fungsional(&in_data.jabatan_fungsional);
    let jabstruk = in_data.jabatan_struktural.trim().to_string();
    let nidn_clean = in_data
        .nidn
        .as_deref()
        .map(|s| s.trim().trim_start_matches('\'').replace([' ', '-'], ""))
        .filter(|s| !s.is_empty());
    let email_clean = in_data
        .email
        .as_deref()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());

    let unit_for_key = if !prodi.is_empty() {
        &prodi
    } else if !unit_kerja.is_empty() {
        &unit_kerja
    } else {
        &fakultas
    };
    let source_key = make_source_key(nidn_clean.as_deref(), &nama, unit_for_key);

    let sql = r#"
        INSERT INTO employees
            (source_key, nama_lengkap, nama_ternormalisasi, kategori, unit_kerja, fakultas, prodi,
             jabatan_fungsional, jabatan_struktural, nidn, email,
             is_active, nidn_pinjam, perlu_tinjauan, catatan_status)
        VALUES ($1, $2, $3, $4::employee_category, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
        RETURNING id, source_key, nama_lengkap, nama_ternormalisasi,
                  kategori::text AS kategori, unit_kerja, fakultas, prodi,
                  jabatan_fungsional, jabatan_struktural, nidn, email,
                  is_active, nidn_pinjam, perlu_tinjauan, catatan_status,
                  created_at, updated_at
    "#;

    sqlx::query_as::<_, Employee>(sql)
        .bind(&source_key)
        .bind(&nama)
        .bind(&nama_norm)
        .bind(&in_data.kategori)
        .bind(&unit_kerja)
        .bind(&fakultas)
        .bind(&prodi)
        .bind(&jabfung)
        .bind(&jabstruk)
        .bind(nidn_clean.as_deref())
        .bind(email_clean.as_deref())
        .bind(in_data.is_active)
        .bind(in_data.nidn_pinjam)
        .bind(in_data.perlu_tinjauan)
        .bind(in_data.catatan_status.trim())
        .fetch_one(pool)
        .await
}

pub async fn patch_employee(
    pool: &PgPool,
    id: i64,
    patch: &EmployeePatchInput,
) -> Result<Option<(Employee, Employee)>, sqlx::Error> {
    use crate::employee_normalization::{
        clean_jabatan_fungsional, normalize_person_name, normalize_unit_kerja,
    };

    let before = match get_employee_by_id(pool, id).await? {
        Some(emp) => emp,
        None => return Ok(None),
    };

    let new_nama = patch
        .nama_lengkap
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| before.nama_lengkap.clone());
    let new_nama_norm = normalize_person_name(&new_nama);
    let new_kategori = patch
        .kategori
        .clone()
        .unwrap_or_else(|| before.kategori.clone());
    let new_unit_kerja = patch
        .unit_kerja
        .as_deref()
        .map(normalize_unit_kerja)
        .unwrap_or_else(|| before.unit_kerja.clone());
    let new_fakultas = patch
        .fakultas
        .as_deref()
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| before.fakultas.clone());
    let new_prodi = patch
        .prodi
        .as_deref()
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| before.prodi.clone());
    let new_jabfung = patch
        .jabatan_fungsional
        .as_deref()
        .map(clean_jabatan_fungsional)
        .unwrap_or_else(|| before.jabatan_fungsional.clone());
    let new_jabstruk = patch
        .jabatan_struktural
        .as_deref()
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| before.jabatan_struktural.clone());
    let new_nidn = match &patch.nidn {
        Some(n) => {
            let c = n.trim().trim_start_matches('\'').replace([' ', '-'], "");
            if c.is_empty() {
                None
            } else {
                Some(c)
            }
        }
        None => before.nidn.clone(),
    };
    let new_email = match &patch.email {
        Some(e) => {
            let c = e.trim().to_lowercase();
            if c.is_empty() {
                None
            } else {
                Some(c)
            }
        }
        None => before.email.clone(),
    };
    let new_is_active = patch.is_active.unwrap_or(before.is_active);
    let new_nidn_pinjam = patch.nidn_pinjam.unwrap_or(before.nidn_pinjam);
    let new_perlu_tinjauan = patch.perlu_tinjauan.unwrap_or(before.perlu_tinjauan);
    let new_catatan = patch
        .catatan_status
        .as_deref()
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| before.catatan_status.clone());

    let sql = r#"
        UPDATE employees
        SET nama_lengkap        = $2,
            nama_ternormalisasi = $3,
            kategori            = $4::employee_category,
            unit_kerja          = $5,
            fakultas            = $6,
            prodi               = $7,
            jabatan_fungsional  = $8,
            jabatan_struktural  = $9,
            nidn                = $10,
            email               = $11,
            is_active           = $12,
            nidn_pinjam         = $13,
            perlu_tinjauan      = $14,
            catatan_status      = $15,
            updated_at          = now()
        WHERE id = $1
        RETURNING id, source_key, nama_lengkap, nama_ternormalisasi,
                  kategori::text AS kategori, unit_kerja, fakultas, prodi,
                  jabatan_fungsional, jabatan_struktural, nidn, email,
                  is_active, nidn_pinjam, perlu_tinjauan, catatan_status,
                  created_at, updated_at
    "#;

    let after = sqlx::query_as::<_, Employee>(sql)
        .bind(id)
        .bind(&new_nama)
        .bind(&new_nama_norm)
        .bind(&new_kategori)
        .bind(&new_unit_kerja)
        .bind(&new_fakultas)
        .bind(&new_prodi)
        .bind(&new_jabfung)
        .bind(&new_jabstruk)
        .bind(new_nidn.as_deref())
        .bind(new_email.as_deref())
        .bind(new_is_active)
        .bind(new_nidn_pinjam)
        .bind(new_perlu_tinjauan)
        .bind(&new_catatan)
        .fetch_one(pool)
        .await?;

    Ok(Some((before, after)))
}

// ── Email Outbox Queries ──────────────────────────────────────────

#[derive(Clone, Debug)]
pub struct EnqueueOutboxInput {
    pub employee_id: Option<i64>,
    pub staff_id: Option<i64>,
    pub voucher_id: Option<i64>,
    pub to_email: String,
    pub subject: String,
    pub body: String,
    pub body_text: String,
    pub inline_png_b64: Option<String>,
    pub inline_cid: Option<String>,
    pub status: String, // "pending" | "skipped"
    pub last_error: String,
    pub provider: String,
    pub idempotency_key: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct ClaimedOutboxJob {
    pub id: i64,
    pub employee_id: Option<i64>,
    pub staff_id: Option<i64>,
    pub voucher_id: Option<i64>,
    pub to_email: String,
    pub subject: String,
    pub body: String,
    pub body_text: String,
    pub inline_png_b64: Option<String>,
    pub inline_cid: Option<String>,
    pub attempts: i32,
    pub provider: String,
    pub idempotency_key: String,
}

pub async fn enqueue_email_outbox_tx<'c>(
    tx: &mut sqlx::Transaction<'c, sqlx::Postgres>,
    input: &EnqueueOutboxInput,
) -> Result<Option<i64>, sqlx::Error> {
    let id_opt: Option<i64> = sqlx::query_scalar(
        r#"
        INSERT INTO email_outbox (
          employee_id, staff_id, voucher_id, to_email, subject,
          body, body_text, inline_png_b64, inline_cid,
          status, last_error, provider, idempotency_key
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10::email_outbox_status, $11, $12, $13)
        ON CONFLICT (idempotency_key) DO NOTHING
        RETURNING id
        "#,
    )
    .bind(input.employee_id)
    .bind(input.staff_id)
    .bind(input.voucher_id)
    .bind(&input.to_email)
    .bind(&input.subject)
    .bind(&input.body)
    .bind(&input.body_text)
    .bind(input.inline_png_b64.as_deref())
    .bind(input.inline_cid.as_deref())
    .bind(&input.status)
    .bind(&input.last_error)
    .bind(&input.provider)
    .bind(&input.idempotency_key)
    .fetch_optional(&mut **tx)
    .await?;

    Ok(id_opt)
}

pub async fn recover_stale_sending_outbox(
    pool: &PgPool,
    stale_after_secs: i64,
) -> Result<u64, sqlx::Error> {
    let res = sqlx::query(
        r#"
        UPDATE email_outbox
        SET status = 'pending',
            sending_started_at = NULL,
            next_attempt_at = now(),
            last_error = CASE
              WHEN last_error = '' THEN 'Dipulihkan otomatis dari status sending yang melebihi batas waktu'
              ELSE last_error
            END
        WHERE status = 'sending'
          AND sending_started_at IS NOT NULL
          AND sending_started_at < now() - make_interval(secs => $1)
        "#,
    )
    .bind(stale_after_secs as f64)
    .execute(pool)
    .await?;
    Ok(res.rows_affected())
}

pub async fn claim_next_outbox_item(
    pool: &PgPool,
) -> Result<Option<ClaimedOutboxJob>, sqlx::Error> {
    sqlx::query_as::<_, ClaimedOutboxJob>(
        r#"
        WITH next_job AS (
          SELECT id
          FROM email_outbox
          WHERE status = 'pending'
            AND next_attempt_at <= now()
          ORDER BY next_attempt_at ASC, id ASC
          LIMIT 1
          FOR UPDATE SKIP LOCKED
        )
        UPDATE email_outbox e
        SET status = 'sending',
            sending_started_at = now(),
            attempts = e.attempts + 1
        FROM next_job
        WHERE e.id = next_job.id
        RETURNING e.id, e.employee_id, e.staff_id, e.voucher_id,
                  e.to_email, e.subject, e.body, e.body_text,
                  e.inline_png_b64, e.inline_cid,
                  e.attempts, e.provider, e.idempotency_key
        "#,
    )
    .fetch_optional(pool)
    .await
}

pub async fn mark_outbox_sent(
    pool: &PgPool,
    outbox_id: i64,
    voucher_id: Option<i64>,
    provider: &str,
    graph_request_id: Option<&str>,
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;

    sqlx::query(
        r#"
        UPDATE email_outbox
        SET status = 'sent',
            sent_at = now(),
            sending_started_at = NULL,
            provider = $2,
            graph_request_id = $3,
            last_error = ''
        WHERE id = $1
        "#,
    )
    .bind(outbox_id)
    .bind(provider)
    .bind(graph_request_id)
    .execute(&mut *tx)
    .await?;

    if let Some(vid) = voucher_id {
        sqlx::query(
            r#"
            UPDATE vouchers
            SET email_sent_at = now(),
                email_message_id = COALESCE($2, email_message_id)
            WHERE id = $1
            "#,
        )
        .bind(vid)
        .bind(graph_request_id)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;
    Ok(())
}

pub async fn mark_outbox_failed(
    pool: &PgPool,
    outbox_id: i64,
    err_msg: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
        UPDATE email_outbox
        SET status = 'failed',
            sending_started_at = NULL,
            last_error = $2
        WHERE id = $1
        "#,
    )
    .bind(outbox_id)
    .bind(err_msg)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn reschedule_outbox_pending(
    pool: &PgPool,
    outbox_id: i64,
    err_msg: &str,
    delay_secs: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
        UPDATE email_outbox
        SET status = 'pending',
            sending_started_at = NULL,
            last_error = $2,
            next_attempt_at = now() + make_interval(secs => $3)
        WHERE id = $1
        "#,
    )
    .bind(outbox_id)
    .bind(err_msg)
    .bind(delay_secs.max(1) as f64)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn purge_expired_outbox_bodies(
    pool: &PgPool,
    retention_days: i32,
) -> Result<u64, sqlx::Error> {
    let res = sqlx::query(
        r#"
        UPDATE email_outbox
        SET body = '[Dihapus sesuai kebijakan retensi data sensitif]',
            body_text = '[Dihapus sesuai kebijakan retensi data sensitif]',
            inline_png_b64 = NULL,
            inline_cid = NULL,
            body_purged_at = now()
        WHERE status = 'sent'
          AND body_purged_at IS NULL
          AND sent_at IS NOT NULL
          AND sent_at < now() - make_interval(days => $1)
        "#,
    )
    .bind(retention_days.max(1))
    .execute(pool)
    .await?;
    Ok(res.rows_affected())
}

pub async fn get_outbox_summary_24h(pool: &PgPool) -> Result<serde_json::Value, sqlx::Error> {
    let row = sqlx::query(
        r#"
        SELECT
          COUNT(*) FILTER (WHERE status = 'pending') AS pending,
          COUNT(*) FILTER (WHERE status = 'sending') AS sending,
          COUNT(*) FILTER (WHERE status = 'sent')    AS sent,
          COUNT(*) FILTER (WHERE status = 'failed')  AS failed,
          COUNT(*) FILTER (WHERE status = 'skipped') AS skipped,
          COUNT(*)                                   AS total
        FROM email_outbox
        WHERE created_at >= now() - interval '24 hours'
        "#,
    )
    .fetch_one(pool)
    .await?;

    Ok(serde_json::json!({
        "pending": row.get::<i64, _>("pending"),
        "sending": row.get::<i64, _>("sending"),
        "sent": row.get::<i64, _>("sent"),
        "failed": row.get::<i64, _>("failed"),
        "skipped": row.get::<i64, _>("skipped"),
        "total": row.get::<i64, _>("total"),
    }))
}

pub async fn get_outbox_error_summary(
    pool: &PgPool,
) -> Result<Vec<serde_json::Value>, sqlx::Error> {
    let rows = sqlx::query(
        r#"
        SELECT status::text AS status, last_error, COUNT(*) AS total
        FROM email_outbox
        WHERE last_error <> ''
          AND status IN ('failed', 'pending', 'skipped')
        GROUP BY status, last_error
        ORDER BY total DESC, last_error ASC
        LIMIT 10
        "#,
    )
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|r| {
            serde_json::json!({
                "status": r.get::<String, _>("status"),
                "error": r.get::<String, _>("last_error"),
                "count": r.get::<i64, _>("total"),
            })
        })
        .collect())
}

pub async fn list_email_outbox(
    pool: &PgPool,
    status: Option<&str>,
    q: Option<&str>,
    page: i64,
    limit: i64,
) -> Result<(Vec<crate::models::EmailOutboxMeta>, i64), sqlx::Error> {
    let st = status
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    let q_pat = q
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{}%", s));

    let page = page.max(1);
    let limit = limit.clamp(1, 200);
    let offset = (page - 1) * limit;

    let total: i64 = sqlx::query_scalar(
        r#"
        SELECT COUNT(*)
        FROM email_outbox
        WHERE ($1::text IS NULL OR status::text = $1)
          AND ($2::text IS NULL OR LOWER(to_email) LIKE $2 OR LOWER(subject) LIKE $2 OR LOWER(last_error) LIKE $2)
        "#,
    )
    .bind(&st)
    .bind(&q_pat)
    .fetch_one(pool)
    .await?;

    let rows = sqlx::query_as::<_, crate::models::EmailOutboxMeta>(
        r#"
        SELECT id, employee_id, staff_id, voucher_id,
               to_email, subject, status::text AS status,
               attempts, last_error, provider, graph_request_id,
               idempotency_key, created_at, sent_at, next_attempt_at,
               sending_started_at, body_purged_at
        FROM email_outbox
        WHERE ($1::text IS NULL OR status::text = $1)
          AND ($2::text IS NULL OR LOWER(to_email) LIKE $2 OR LOWER(subject) LIKE $2 OR LOWER(last_error) LIKE $2)
        ORDER BY created_at DESC, id DESC
        LIMIT $3 OFFSET $4
        "#,
    )
    .bind(&st)
    .bind(&q_pat)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await?;

    Ok((rows, total))
}

pub async fn retry_failed_outbox_item(
    pool: &PgPool,
    outbox_id: i64,
) -> Result<Option<crate::models::EmailOutboxMeta>, String> {
    let row = sqlx::query_as::<_, crate::models::EmailOutboxMeta>(
        r#"
        UPDATE email_outbox
        SET status = 'pending',
            attempts = 0,
            last_error = '',
            next_attempt_at = now(),
            sending_started_at = NULL
        WHERE id = $1
          AND status = 'failed'
        RETURNING id, employee_id, staff_id, voucher_id,
                  to_email, subject, status::text AS status,
                  attempts, last_error, provider, graph_request_id,
                  idempotency_key, created_at, sent_at, next_attempt_at,
                  sending_started_at, body_purged_at
        "#,
    )
    .bind(outbox_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("Gagal memproses antrean ulang outbox: {}", e))?;

    Ok(row)
}

pub async fn count_admin_mail_tests_last_hour(
    pool: &PgPool,
    user_id: i64,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        r#"
        SELECT COUNT(*)
        FROM audit_log
        WHERE user_id = $1
          AND action = 'MAIL_TEST'
          AND created_at > now() - interval '1 hour'
        "#,
    )
    .bind(user_id)
    .fetch_one(pool)
    .await
}

// ── Manajemen Akun Portal (Admin IT & Biro Keuangan) ──────────────

#[derive(Debug, Clone, serde::Serialize)]
pub struct PortalAccount {
    pub id: i64,
    pub role: String,
    pub username: String,
    pub display_name: String,
    pub is_active: bool,
    pub failed_logins: i16,
    pub locked_until: Option<String>,
    pub created_at: String,
}

fn map_portal_account_row(r: &sqlx::postgres::PgRow) -> PortalAccount {
    let locked_until: Option<chrono::DateTime<chrono::Utc>> = r.get("locked_until");
    let created_at: chrono::DateTime<chrono::Utc> = r.get("created_at");
    let username: Option<String> = r.get("username");
    PortalAccount {
        id: r.get("id"),
        role: r.get("role"),
        username: username.unwrap_or_default(),
        display_name: r.get("display_name"),
        is_active: r.get("is_active"),
        failed_logins: r.get("failed_logins"),
        locked_until: locked_until.map(|t| t.to_rfc3339()),
        created_at: created_at.to_rfc3339(),
    }
}

pub async fn list_portal_accounts(
    pool: &PgPool,
    roles: &[&str],
) -> Result<Vec<PortalAccount>, sqlx::Error> {
    let role_list: Vec<String> = roles.iter().map(|s| s.to_string()).collect();
    let rows = sqlx::query(
        r#"
        SELECT id, role::text AS role, COALESCE(username::text, '') AS username, display_name,
               is_active, failed_logins, locked_until, created_at
        FROM users
        WHERE role::text = ANY($1)
          AND tenant_id IS NULL
        ORDER BY (role = 'admin') DESC, is_active DESC, id ASC
        "#,
    )
    .bind(&role_list)
    .fetch_all(pool)
    .await?;

    Ok(rows.iter().map(map_portal_account_row).collect())
}

pub async fn create_portal_account(
    pool: &PgPool,
    role: &str,
    username: &str,
    display_name: &str,
    password_hash: &str,
    is_active: bool,
    actor_user_id: i64,
    ip: Option<&str>,
) -> Result<PortalAccount, (u16, String)> {
    let mut tx = pool.begin().await.map_err(|e| {
        tracing::error!("Gagal memulai transaksi create_portal_account: {}", e);
        (500, "Gagal memulai transaksi database.".to_string())
    })?;

    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users WHERE LOWER(username::text) = LOWER($1))",
    )
    .bind(username)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!("Gagal cek username duplikat: {}", e);
        (500, "Gagal memeriksa ketersediaan username.".to_string())
    })?;

    if exists {
        return Err((409, "Username tersebut sudah digunakan akun lain.".to_string()));
    }

    let row = sqlx::query(
        r#"
        INSERT INTO users (role, username, password_hash, display_name, is_active, failed_logins, locked_until)
        VALUES ($1::user_role, $2, $3, $4, $5, 0, NULL)
        RETURNING id, role::text AS role, username::text AS username, display_name,
                  is_active, failed_logins, locked_until, created_at
        "#,
    )
    .bind(role)
    .bind(username)
    .bind(password_hash)
    .bind(display_name)
    .bind(is_active)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!("Gagal membuat akun portal: {}", e);
        (500, "Gagal menyimpan akun baru.".to_string())
    })?;

    let account = map_portal_account_row(&row);
    let _ = write_audit_log_tx(
        &mut tx,
        Some(actor_user_id),
        "ACCOUNT_CREATE",
        None,
        serde_json::json!({
            "target_user_id": account.id,
            "username": account.username,
            "role": account.role,
            "display_name": account.display_name,
            "is_active": account.is_active,
        }),
        Some("Pembuatan akun portal baru"),
        ip,
    )
    .await
    .map_err(|e| {
        tracing::error!("Gagal menulis audit ACCOUNT_CREATE: {}", e);
        (500, "Gagal mencatat jejak audit.".to_string())
    })?;

    tx.commit().await.map_err(|e| {
        tracing::error!("Gagal commit create_portal_account: {}", e);
        (500, "Gagal menyimpan perubahan akun.".to_string())
    })?;

    Ok(account)
}

#[allow(clippy::too_many_arguments)]
pub async fn update_portal_account(
    pool: &PgPool,
    target_id: i64,
    allowed_target_roles: &[&str],
    display_name: &str,
    new_role: Option<&str>,
    new_password_hash: Option<&str>,
    is_active: Option<bool>,
    actor_user_id: i64,
    ip: Option<&str>,
) -> Result<PortalAccount, (u16, String)> {
    let mut tx = pool.begin().await.map_err(|e| {
        tracing::error!("Gagal memulai transaksi update_portal_account: {}", e);
        (500, "Gagal memulai transaksi database.".to_string())
    })?;

    let existing = sqlx::query(
        r#"
        SELECT id, role::text AS role, username::text AS username, display_name,
               is_active, failed_logins, locked_until, created_at
        FROM users
        WHERE id = $1 AND tenant_id IS NULL
        FOR UPDATE
        "#,
    )
    .bind(target_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!("Gagal memuat akun target id={}: {}", target_id, e);
        (500, "Gagal memuat data akun.".to_string())
    })?
    .ok_or_else(|| (404, "Akun tidak ditemukan.".to_string()))?;

    let old_role: String = existing.get("role");
    let old_active: bool = existing.get("is_active");
    let old_display: String = existing.get("display_name");
    let username: String = existing
        .get::<Option<String>, _>("username")
        .unwrap_or_default();

    if !allowed_target_roles.contains(&old_role.as_str()) {
        return Err((
            403,
            "Anda tidak memiliki izin untuk mengelola akun dengan peran ini.".to_string(),
        ));
    }

    let final_role = new_role.unwrap_or(&old_role);
    if !allowed_target_roles.contains(&final_role) {
        return Err((
            403,
            "Anda tidak memiliki izin untuk menetapkan peran tersebut.".to_string(),
        ));
    }

    let final_active = is_active.unwrap_or(old_active);
    if target_id == actor_user_id {
        if !final_active {
            return Err((
                400,
                "Anda tidak dapat menonaktifkan akun Anda sendiri yang sedang digunakan."
                    .to_string(),
            ));
        }
        if final_role != old_role {
            return Err((
                400,
                "Anda tidak dapat mengubah peran akun Anda sendiri.".to_string(),
            ));
        }
    }

    let should_bump_session =
        new_password_hash.is_some() || (!final_active && old_active) || (final_role != old_role);
    let should_unlock = new_password_hash.is_some() || (final_active && !old_active);

    let updated = if let Some(pw_hash) = new_password_hash {
        sqlx::query(
            r#"
            UPDATE users
            SET role = $2::user_role,
                display_name = $3,
                is_active = $4,
                password_hash = $5,
                failed_logins = 0,
                locked_until = NULL,
                session_version = session_version + 1
            WHERE id = $1
            RETURNING id, role::text AS role, username::text AS username, display_name,
                      is_active, failed_logins, locked_until, created_at
            "#,
        )
        .bind(target_id)
        .bind(final_role)
        .bind(display_name)
        .bind(final_active)
        .bind(pw_hash)
        .fetch_one(&mut *tx)
        .await
    } else {
        sqlx::query(
            r#"
            UPDATE users
            SET role = $2::user_role,
                display_name = $3,
                is_active = $4,
                failed_logins = CASE WHEN $5 THEN 0 ELSE failed_logins END,
                locked_until = CASE WHEN $5 THEN NULL ELSE locked_until END,
                session_version = CASE WHEN $6 THEN session_version + 1 ELSE session_version END
            WHERE id = $1
            RETURNING id, role::text AS role, username::text AS username, display_name,
                      is_active, failed_logins, locked_until, created_at
            "#,
        )
        .bind(target_id)
        .bind(final_role)
        .bind(display_name)
        .bind(final_active)
        .bind(should_unlock)
        .bind(should_bump_session)
        .fetch_one(&mut *tx)
        .await
    }
    .map_err(|e| {
        tracing::error!("Gagal memperbarui akun target id={}: {}", target_id, e);
        (500, "Gagal memperbarui data akun.".to_string())
    })?;

    let account = map_portal_account_row(&updated);
    let _ = write_audit_log_tx(
        &mut tx,
        Some(actor_user_id),
        "ACCOUNT_UPDATE",
        None,
        serde_json::json!({
            "target_user_id": account.id,
            "username": username,
            "before": { "role": old_role, "display_name": old_display, "is_active": old_active },
            "after": { "role": account.role, "display_name": account.display_name, "is_active": account.is_active },
            "password_reset": new_password_hash.is_some(),
        }),
        Some("Pembaruan akun portal"),
        ip,
    )
    .await
    .map_err(|e| {
        tracing::error!("Gagal menulis audit ACCOUNT_UPDATE: {}", e);
        (500, "Gagal mencatat jejak audit.".to_string())
    })?;

    tx.commit().await.map_err(|e| {
        tracing::error!("Gagal commit update_portal_account: {}", e);
        (500, "Gagal menyimpan perubahan akun.".to_string())
    })?;

    Ok(account)
}

pub async fn deactivate_portal_account(
    pool: &PgPool,
    target_id: i64,
    allowed_target_roles: &[&str],
    actor_user_id: i64,
    ip: Option<&str>,
) -> Result<PortalAccount, (u16, String)> {
    if target_id == actor_user_id {
        return Err((
            400,
            "Anda tidak dapat menonaktifkan akun Anda sendiri yang sedang digunakan.".to_string(),
        ));
    }

    let mut tx = pool.begin().await.map_err(|e| {
        tracing::error!("Gagal memulai transaksi deactivate_portal_account: {}", e);
        (500, "Gagal memulai transaksi database.".to_string())
    })?;

    let existing = sqlx::query(
        r#"
        SELECT id, role::text AS role, username::text AS username, display_name, is_active
        FROM users
        WHERE id = $1 AND tenant_id IS NULL
        FOR UPDATE
        "#,
    )
    .bind(target_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!("Gagal memuat akun target id={}: {}", target_id, e);
        (500, "Gagal memuat data akun.".to_string())
    })?
    .ok_or_else(|| (404, "Akun tidak ditemukan.".to_string()))?;

    let role: String = existing.get("role");
    let username: String = existing
        .get::<Option<String>, _>("username")
        .unwrap_or_default();
    if !allowed_target_roles.contains(&role.as_str()) {
        return Err((
            403,
            "Anda tidak memiliki izin untuk menonaktifkan akun dengan peran ini.".to_string(),
        ));
    }

    let row = sqlx::query(
        r#"
        UPDATE users
        SET is_active = false,
            session_version = session_version + 1
        WHERE id = $1
        RETURNING id, role::text AS role, username::text AS username, display_name,
                  is_active, failed_logins, locked_until, created_at
        "#,
    )
    .bind(target_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!("Gagal menonaktifkan akun id={}: {}", target_id, e);
        (500, "Gagal menonaktifkan akun.".to_string())
    })?;

    let account = map_portal_account_row(&row);
    let _ = write_audit_log_tx(
        &mut tx,
        Some(actor_user_id),
        "ACCOUNT_DEACTIVATE",
        None,
        serde_json::json!({
            "target_user_id": account.id,
            "username": username,
            "role": role,
        }),
        Some("Penonaktifan akun (soft-disable) dan pencabutan sesi aktif"),
        ip,
    )
    .await
    .map_err(|e| {
        tracing::error!("Gagal menulis audit ACCOUNT_DEACTIVATE: {}", e);
        (500, "Gagal mencatat jejak audit.".to_string())
    })?;

    tx.commit().await.map_err(|e| {
        tracing::error!("Gagal commit deactivate_portal_account: {}", e);
        (500, "Gagal menyimpan penonaktifan akun.".to_string())
    })?;

    Ok(account)
}

#[cfg(test)]
mod audit_hash_tests {
    use super::compute_audit_row_hash;
    use chrono::TimeZone;

    #[test]
    fn hash_audit_menyertakan_semua_kolom_penting_dan_deterministik() {
        let created_at = chrono::Utc
            .timestamp_opt(1_700_000_000, 123_456_000)
            .single()
            .unwrap();
        let zero_prev = [0u8; 32];
        let detail = serde_json::json!({
            "nested": { "angka": 42, "teks": "Kafé ☕ ñ" },
            "aktif": true
        });

        let base = compute_audit_row_hash(
            &zero_prev,
            "PAYOUT_ADJUST",
            Some(5),
            Some(99),
            created_at,
            &detail,
            Some("Koreksi scan ganda"),
            Some("10.0.0.5"),
        );

        assert_eq!(base.len(), 32);
        assert_eq!(
            base,
            compute_audit_row_hash(
                &zero_prev,
                "PAYOUT_ADJUST",
                Some(5),
                Some(99),
                created_at,
                &detail,
                Some("Koreksi scan ganda"),
                Some("10.0.0.5"),
            )
        );
        assert_ne!(
            base,
            compute_audit_row_hash(
                &zero_prev,
                "PAYOUT_ADJUST",
                Some(5),
                Some(99),
                created_at,
                &detail,
                Some("Alasan diubah"),
                Some("10.0.0.5"),
            ),
            "perubahan reason wajib mengubah row_hash"
        );
        assert_ne!(
            base,
            compute_audit_row_hash(
                &zero_prev,
                "PAYOUT_ADJUST",
                Some(5),
                Some(100),
                created_at,
                &detail,
                Some("Koreksi scan ganda"),
                Some("10.0.0.5"),
            ),
            "perubahan voucher_id wajib mengubah row_hash"
        );
        assert_ne!(
            base,
            compute_audit_row_hash(
                &zero_prev,
                "PAYOUT_ADJUST",
                Some(5),
                Some(99),
                created_at,
                &detail,
                Some("Koreksi scan ganda"),
                Some("10.0.0.6"),
            ),
            "perubahan ip wajib mengubah row_hash"
        );
        assert_ne!(
            base,
            compute_audit_row_hash(
                &zero_prev,
                "PAYOUT_ADJUST",
                Some(5),
                Some(99),
                created_at + chrono::Duration::microseconds(1),
                &detail,
                Some("Koreksi scan ganda"),
                Some("10.0.0.5"),
            ),
            "perubahan created_at wajib mengubah row_hash"
        );
    }
}
