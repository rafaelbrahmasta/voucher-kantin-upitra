-- 0014: Status acknowledge notifikasi (Admin IT & Kasir).
-- Saat notifikasi diklik, badge berkurang/hilang namun item riwayat tetap tampil sebagai "dibaca".
CREATE TABLE IF NOT EXISTS notification_ack (
  id         SERIAL PRIMARY KEY,
  role       TEXT NOT NULL,            -- 'admin_it' | 'kasir'
  notif_type TEXT NOT NULL,            -- 'new_device' | 'pending_bank' | 'new_tenant' | 'payout_pending' | 'bank_rejected'
  ref_id     TEXT NOT NULL DEFAULT '', -- id perangkat/tenant/payout (atau "<id>:<epoch>")
  acked_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
  UNIQUE(role, notif_type, ref_id)
);

CREATE INDEX IF NOT EXISTS notification_ack_lookup_idx
  ON notification_ack (role, notif_type, ref_id);
