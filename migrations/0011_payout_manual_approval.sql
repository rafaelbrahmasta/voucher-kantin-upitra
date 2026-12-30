-- 0011_payout_manual_approval.sql
-- Penanda payout pending yang disetujui manual oleh Biro Keuangan setelah
-- melewati batas konfirmasi kasir. Idempotent untuk database berisi data.

ALTER TABLE payouts
    ADD COLUMN IF NOT EXISTS approved_by_finance_manual boolean NOT NULL DEFAULT false;
