-- 0010_demo_master_pairing_and_tenant_profiles.sql
-- Dukungan Master Pairing Code global, manajemen perangkat kasir terpusat,
-- dan profil lengkap stan kantin (deskripsi, kategori, jam buka, kontak, logo/sampul DB).
-- Idempotent & aman dijalankan berulang.

-- 1. Konfigurasi Master Pairing Code terpusat (1 baris aktif, id = 1)
CREATE TABLE IF NOT EXISTS master_pairing_config (
    id             integer PRIMARY KEY DEFAULT 1 CHECK (id = 1),
    code_hash      bytea NOT NULL,
    code_encrypted text NOT NULL,
    code_version   integer NOT NULL DEFAULT 1,
    created_by     bigint REFERENCES users(id) ON DELETE SET NULL,
    created_at     timestamptz NOT NULL DEFAULT now(),
    updated_at     timestamptz NOT NULL DEFAULT now()
);

-- 2. Daftar perangkat kasir yang terhubung via Master Pairing Code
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

CREATE INDEX IF NOT EXISTS master_devices_active_idx
    ON master_devices (last_seen_at DESC)
    WHERE revoked_at IS NULL;

-- 3. Kolom profil lengkap dan media (disimpan sebagai bytea, maks 1 MB/gambar) pada tabel tenants
ALTER TABLE tenants ADD COLUMN IF NOT EXISTS description text NOT NULL DEFAULT '';
ALTER TABLE tenants ADD COLUMN IF NOT EXISTS menu_category varchar(80) NOT NULL DEFAULT '';
ALTER TABLE tenants ADD COLUMN IF NOT EXISTS open_hours varchar(60) NOT NULL DEFAULT '10:00 – 16:00 WIB';
ALTER TABLE tenants ADD COLUMN IF NOT EXISTS contact_phone varchar(40) NOT NULL DEFAULT '';
ALTER TABLE tenants ADD COLUMN IF NOT EXISTS logo_data bytea;
ALTER TABLE tenants ADD COLUMN IF NOT EXISTS logo_mime varchar(32);
ALTER TABLE tenants ADD COLUMN IF NOT EXISTS cover_data bytea;
ALTER TABLE tenants ADD COLUMN IF NOT EXISTS cover_mime varchar(32);
