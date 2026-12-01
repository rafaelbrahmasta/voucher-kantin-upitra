-- 0008_payout_workflow.sql
-- Alur payout: pending -> confirmed / disputed / cancelled.
-- Idempotent & aman dijalankan berulang pada database yang sudah berisi data.

-- 1. Nilai status yang dibutuhkan (cancelled mungkin sudah ada sejak 0001).
ALTER TYPE payout_status ADD VALUE IF NOT EXISTS 'cancelled';
ALTER TYPE payout_status ADD VALUE IF NOT EXISTS 'disputed';

-- 2. Maksimal satu payout pending per tenant (sudah ada sejak 0001, dipertahankan idempotent).
CREATE UNIQUE INDEX IF NOT EXISTS payouts_one_pending_idx
    ON payouts (tenant_id) WHERE status = 'pending';

-- 3. Kolom pendukung konfirmasi/dispute.
ALTER TABLE payouts ADD COLUMN IF NOT EXISTS dispute_reason text;
ALTER TABLE payouts ADD COLUMN IF NOT EXISTS confirmed_at timestamptz;

-- 4. Counter nomor kwitansi per tanggal, aman dari race condition.
--    Nilai diambil lewat next_payout_receipt_seq() yang memakai atomic upsert.
CREATE TABLE IF NOT EXISTS payout_receipt_counters (
    business_date date PRIMARY KEY,
    last_value    integer NOT NULL DEFAULT 0 CHECK (last_value >= 0)
);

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
