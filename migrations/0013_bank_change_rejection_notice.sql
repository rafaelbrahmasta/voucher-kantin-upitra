-- 0013_bank_change_rejection_notice.sql
-- Penanda notifikasi penolakan perubahan rekening bank untuk kasir.
-- Diisi saat Biro Keuangan menolak; dibersihkan saat kasir menindaklanjuti
-- atau saat perubahan rekening baru diajukan / diverifikasi.

ALTER TABLE tenants
    ADD COLUMN IF NOT EXISTS bank_change_rejected_at timestamptz;
