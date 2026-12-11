-- 0009_security_hardening.sql
-- Penguatan keamanan pra-integrasi SimPeg (A1-A7).
-- Idempotent & aman dijalankan berulang.

-- A1: Masa berlaku kode pairing stan kantin (15 menit, sekali pakai)
ALTER TABLE tenants
    ADD COLUMN IF NOT EXISTS pairing_expires_at timestamptz;

-- A7: Pelacakan perubahan rekening stan oleh Admin IT (butuh verifikasi Keuangan sebelum pencairan)
ALTER TABLE tenants
    ADD COLUMN IF NOT EXISTS bank_change_pending boolean NOT NULL DEFAULT false;
ALTER TABLE tenants
    ADD COLUMN IF NOT EXISTS bank_changed_at timestamptz;
ALTER TABLE tenants
    ADD COLUMN IF NOT EXISTS bank_changed_by bigint REFERENCES users(id);

-- A2: Versi sesi pengguna admin/keuangan untuk pencabutan sesi instan (logout / nonaktif / ubah peran)
ALTER TABLE users
    ADD COLUMN IF NOT EXISTS session_version integer NOT NULL DEFAULT 1;

-- A6: Hapus seluruh short_code dan qr_payload polos yang sempat tersimpan di tabel vouchers.
--     Kolom dibiarkan nullable agar tidak merusak skrip lama, namun aplikasi tidak pernah
--     lagi menulis atau membaca nilai polos dari tabel vouchers.
--     Kolom mungkin belum ada pada database baru (dibuat oleh auto-migrasi aplikasi),
--     sehingga pembersihan dibungkus pengecekan agar idempotent dan tidak menggagalkan deploy.
DO $$
BEGIN
    IF EXISTS (
        SELECT 1 FROM information_schema.columns
        WHERE table_name = 'vouchers' AND column_name = 'short_code'
    ) AND EXISTS (
        SELECT 1 FROM information_schema.columns
        WHERE table_name = 'vouchers' AND column_name = 'qr_payload'
    ) THEN
        UPDATE vouchers
        SET short_code = NULL,
            qr_payload = NULL
        WHERE short_code IS NOT NULL
           OR qr_payload IS NOT NULL;
    END IF;
END $$;
