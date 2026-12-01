-- Migration 0005: Tabel employees (dosen & tendik)
-- Idempotent: aman dijalankan berulang kali

DO $$ BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_type WHERE typname = 'employee_category') THEN
    CREATE TYPE employee_category AS ENUM ('dosen_tetap', 'dosen_tidak_tetap', 'tendik');
  END IF;
END $$;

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

CREATE UNIQUE INDEX IF NOT EXISTS employees_source_key_uq
    ON employees (source_key);
CREATE INDEX IF NOT EXISTS employees_nama_ternormalisasi_idx
    ON employees (nama_ternormalisasi);
CREATE INDEX IF NOT EXISTS employees_kategori_idx       ON employees (kategori);
CREATE INDEX IF NOT EXISTS employees_unit_kerja_idx     ON employees (unit_kerja);
CREATE INDEX IF NOT EXISTS employees_fakultas_idx       ON employees (fakultas);
CREATE INDEX IF NOT EXISTS employees_prodi_idx          ON employees (prodi);
CREATE INDEX IF NOT EXISTS employees_is_active_idx      ON employees (is_active);
CREATE INDEX IF NOT EXISTS employees_nidn_pinjam_idx    ON employees (nidn_pinjam);
CREATE INDEX IF NOT EXISTS employees_perlu_tinjauan_idx ON employees (perlu_tinjauan);
CREATE INDEX IF NOT EXISTS employees_nama_lower_idx     ON employees (LOWER(nama_lengkap));

ALTER TABLE staff    ADD COLUMN IF NOT EXISTS employee_id bigint REFERENCES employees(id) ON DELETE SET NULL;
ALTER TABLE vouchers ADD COLUMN IF NOT EXISTS employee_id bigint REFERENCES employees(id) ON DELETE SET NULL;
