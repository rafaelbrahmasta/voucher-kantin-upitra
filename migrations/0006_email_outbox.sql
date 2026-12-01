-- Migration 0006: Tabel email_outbox & pengaman staff.auto_issue
-- Idempotent: aman dijalankan berulang kali.

-- 1. Pengaman auto_issue pada staff:
--    Hanya menambahkan dan mengisi true SATU KALI untuk baris staff eksisting (employee_id IS NULL).
--    Pengulangan migrasi TIDAK pernah mengubah auto_issue staff hasil sinkronisasi employees (employee_id IS NOT NULL).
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

CREATE INDEX IF NOT EXISTS staff_active_auto_issue_idx
  ON staff (id) WHERE is_active = true AND auto_issue = true;

-- 2. Enum dan tabel email_outbox
DO $$ BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_type WHERE typname = 'email_outbox_status') THEN
    CREATE TYPE email_outbox_status AS ENUM ('pending', 'sending', 'sent', 'failed', 'skipped');
  END IF;
END $$;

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

CREATE INDEX IF NOT EXISTS email_outbox_worker_idx
  ON email_outbox (status, next_attempt_at, id);
CREATE INDEX IF NOT EXISTS email_outbox_created_idx
  ON email_outbox (created_at DESC);
CREATE INDEX IF NOT EXISTS email_outbox_voucher_idx
  ON email_outbox (voucher_id);
CREATE INDEX IF NOT EXISTS email_outbox_retention_idx
  ON email_outbox (sent_at) WHERE status = 'sent' AND body_purged_at IS NULL;
