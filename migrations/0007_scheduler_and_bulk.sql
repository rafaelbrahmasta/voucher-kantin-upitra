-- Migration 0007: Cooldown penjadwal per staf & tabel idempotensi voucher_bulk_batches
-- Idempotent: aman dijalankan berulang kali.

ALTER TABLE staff ADD COLUMN IF NOT EXISTS auto_issue_fail_count integer NOT NULL DEFAULT 0;
ALTER TABLE staff ADD COLUMN IF NOT EXISTS auto_issue_cooldown_until timestamptz;
ALTER TABLE staff ADD COLUMN IF NOT EXISTS auto_issue_last_error text NOT NULL DEFAULT '';

CREATE TABLE IF NOT EXISTS voucher_bulk_batches (
  id              bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  idempotency_key varchar(180) NOT NULL UNIQUE,
  voucher_date    date NOT NULL,
  requested_by    bigint REFERENCES users(id) ON DELETE SET NULL,
  recipient_count integer NOT NULL DEFAULT 0,
  report_json     jsonb NOT NULL DEFAULT '{}'::jsonb,
  created_at      timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS voucher_bulk_batches_date_idx
  ON voucher_bulk_batches (voucher_date, created_at DESC);
