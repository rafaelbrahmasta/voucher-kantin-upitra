# Panduan Backup dan Restore Database Voucher Kantin

Dokumen ini menjelaskan prosedur pencadangan harian database PostgreSQL serta langkah dekripsi dan pemulihan (*restore*) untuk sistem Voucher Kantin.

## 1. Arsitektur Backup

- **Skrip**: [`deploy/backup-db.sh`](../deploy/backup-db.sh)
- **Jadwal systemd**: `backup-db.timer` dijalankan setiap hari pukul **02:30 Asia/Jakarta** (`backup-db.service`), setelah verifikasi integritas `audit_log` (`verify-audit.timer` pukul 02:00 WIB).
- **Format Dump**: `pg_dump --format=custom` (terkompresi, mendukung *selective/parallel restore*).
- **Enkripsi**: **GnuPG (`gpg`) simetris AES-256** (`--cipher-algo AES256`).
  - Dipilih `gpg` karena sudah tersedia di mayoritas distribusi Linux server tanpa instalasi biner eksternal tambahan, serta mendukung pembacaan *passphrase* lewat file atau *file descriptor* sehingga kredensial tidak muncul pada daftar proses (`ps`) maupun log.
- **Penamaan & Retensi**:
  - Nama file: `voucher-db-YYYYMMDD-HHMMSS.dump.gpg` di `BACKUP_DIR` (default `/var/backups/voucher-kantin`).
  - Retensi: `BACKUP_RETENTION_DAYS` hari (default `30`). Dump mentah tak terenkripsi selalu dihapus otomatis setelah enkripsi maupun saat skrip gagal (`trap EXIT`).
  - **Sinkronisasi off-site**: hanya salin berkas `voucher-db-*.dump.gpg` di `BACKUP_DIR`. Folder kerja `BACKUP_DIR/.work` berisi dump mentah sementara dan **tidak boleh** ikut disinkronkan/disalin.

## 2. Konfigurasi Kunci Enkripsi di Server

Simpan *passphrase* enkripsi pada file terpisah di luar repositori (direkomendasikan daripada variabel environment langsung):

```bash
sudo install -d -m 750 -o voucher -g voucher /etc/voucher /var/backups/voucher-kantin
# Tulis passphrase acak yang kuat ke file lalu kunci izinnya
sudo chmod 600 /etc/voucher/backup.passphrase
sudo chown voucher:voucher /etc/voucher/backup.passphrase
```

Pada `/etc/voucher/env`, atur:

```env
BACKUP_DIR=/var/backups/voucher-kantin
BACKUP_RETENTION_DAYS=30
BACKUP_PASSPHRASE_FILE=/etc/voucher/backup.passphrase
```

> [!IMPORTANT]
> Simpan salinan *passphrase* backup di *password manager* institusi / brankas terpisah dari server database. Tanpa *passphrase*, file `.dump.gpg` tidak dapat didekripsi.

## 3. Menjalankan Backup Manual

```bash
sudo systemctl start backup-db.service
sudo journalctl -u backup-db.service -n 30 --no-pager
```

Atau jalankan langsung sebagai user `voucher` dengan env produksi dimuat:

```bash
sudo -u voucher bash -c 'set -a && source /etc/voucher/env && set +a && /opt/voucher-kantin/deploy/backup-db.sh'
```

## 4. Prosedur Dekripsi & Uji Restore (Staging)

> [!CAUTION]
> **PERINGATAN PRODUKSI:**
> - **JANGAN** menjalankan `pg_restore --clean` langsung ke database produksi yang sedang aktif melayani trafik.
> - **Selalu** uji dekripsi dan restore ke database staging/sementara terlebih dahulu sebelum menimpa data produksi.
> - Jika harus memulihkan sistem produksi, hentikan layanan backend dan seluruh *timer* Voucher Kantin (`voucher-backend`, `voucher-issue.timer`, `close-day.timer`, `cancel-stale-payouts.timer`, `verify-audit.timer`) terlebih dahulu.

### Langkah 4.1: Dekripsi File Backup

```bash
gpg --batch --yes --pinentry-mode loopback \
  --passphrase-file /etc/voucher/backup.passphrase \
  --decrypt --output /tmp/restore-test.dump \
  /var/backups/voucher-kantin/voucher-db-YYYYMMDD-HHMMSS.dump.gpg
```

### Langkah 4.2: Restore ke Database Staging

```bash
createdb -U postgres voucher_staging
pg_restore \
  --dbname="postgres://voucher:PASSWORD@localhost:5432/voucher_staging" \
  --no-owner \
  --no-privileges \
  --clean \
  --if-exists \
  /tmp/restore-test.dump
```

### Langkah 4.3: Verifikasi Pasca-Restore & Pembersihan

1. Jalankan verifikasi rantai hash `audit_log` pada database hasil restore:
   ```bash
   DATABASE_URL="postgres://voucher:PASSWORD@localhost:5432/voucher_staging" \
     /opt/voucher-kantin/bin/verify_audit
   ```
2. Pastikan angka tabel utama (`vouchers`, `settlements`, `payouts`, `audit_log`) sesuai ekspektasi.
3. Segera hapus dump hasil dekripsi agar tidak meninggalkan data mentah di disk:
   ```bash
   shred -u /tmp/restore-test.dump || rm -f /tmp/restore-test.dump
   ```
