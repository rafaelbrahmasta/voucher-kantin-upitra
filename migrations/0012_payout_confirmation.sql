-- 0012_payout_confirmation.sql
-- Bukti konfirmasi transfer pencairan oleh Biro Keuangan:
-- nomor referensi, tanggal transfer, dan bukti gambar (base64/data URL).

ALTER TABLE payouts
    ADD COLUMN IF NOT EXISTS reference_no text,
    ADD COLUMN IF NOT EXISTS transfer_date date,
    ADD COLUMN IF NOT EXISTS proof_data text,
    ADD COLUMN IF NOT EXISTS proof_mime varchar(64);
