-- 0011: Tambah kolom is_open untuk status operasi stan + perbaikan handling expired voucher
ALTER TABLE tenants ADD COLUMN IF NOT EXISTS is_open boolean NOT NULL DEFAULT true;

-- Tambah kolom expires_at ke vouchers untuk tracking kapan voucher expires (jika belum ada)
-- Migrasi ini idempotent: ADD COLUMN IF NOT EXISTS tidak akan gagal jika kolom sudah ada
DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'vouchers' AND column_name = 'expires_at') THEN
        ALTER TABLE vouchers ADD COLUMN expires_at timestamptz;
    END IF;
END $$;

-- Index untuk performa query filter is_open
CREATE INDEX IF NOT EXISTS tenants_is_open_idx ON tenants (is_open);