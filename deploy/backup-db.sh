#!/usr/bin/env bash
set -euo pipefail
set +x

# Skrip backup harian PostgreSQL Voucher Kantin terenkripsi (GPG AES-256).
# Menggunakan gpg karena tersedia standar di mayoritas distro Linux server tanpa
# ketergantungan biner pihak ketiga dan mendukung input passphrase via FD/file.

umask 077

if [ -z "${DATABASE_URL:-}" ]; then
  echo "[backup-db] ERROR: DATABASE_URL belum diatur." >&2
  exit 1
fi

BACKUP_DIR="${BACKUP_DIR:-/var/backups/voucher-kantin}"
BACKUP_RETENTION_DAYS="${BACKUP_RETENTION_DAYS:-30}"

if ! [[ "$BACKUP_RETENTION_DAYS" =~ ^[0-9]+$ ]] || [ "$BACKUP_RETENTION_DAYS" -lt 1 ]; then
  echo "[backup-db] ERROR: BACKUP_RETENTION_DAYS harus bilangan bulat >= 1." >&2
  exit 1
fi

if ! command -v pg_dump >/dev/null 2>&1; then
  echo "[backup-db] ERROR: pg_dump tidak ditemukan di PATH." >&2
  exit 1
fi

if ! command -v gpg >/dev/null 2>&1; then
  echo "[backup-db] ERROR: gpg tidak ditemukan di PATH." >&2
  exit 1
fi

mkdir -p "$BACKUP_DIR"
WORK_DIR="${BACKUP_DIR}/.work"
mkdir -p "$WORK_DIR"
chmod 700 "$WORK_DIR"

TIMESTAMP="$(date +%Y%m%d-%H%M%S)"
RAW_DUMP="$(mktemp "${WORK_DIR}/voucher-db-${TIMESTAMP}.XXXXXX.dump")"
TMP_GPG="${WORK_DIR}/voucher-db-${TIMESTAMP}.$$.dump.gpg.tmp"
FINAL_GPG="${BACKUP_DIR}/voucher-db-${TIMESTAMP}.dump.gpg"
GNUPG_TMP_DIR="$(mktemp -d)"

cleanup() {
  rm -f "$RAW_DUMP" "$TMP_GPG"
  rm -rf "$GNUPG_TMP_DIR"
}
trap cleanup EXIT

chmod 700 "$GNUPG_TMP_DIR"

# URL diberikan lewat PGDATABASE agar password tidak terlihat di argumen proses.
PGDATABASE="$DATABASE_URL" pg_dump \
  --format=custom \
  --no-owner \
  --no-privileges \
  --file="$RAW_DUMP"

if [ -n "${BACKUP_PASSPHRASE_FILE:-}" ]; then
  if [ ! -r "$BACKUP_PASSPHRASE_FILE" ] || [ ! -s "$BACKUP_PASSPHRASE_FILE" ]; then
    echo "[backup-db] ERROR: BACKUP_PASSPHRASE_FILE tidak ada, kosong, atau tidak dapat dibaca." >&2
    exit 1
  fi
  gpg --homedir "$GNUPG_TMP_DIR" \
    --batch --yes --pinentry-mode loopback \
    --symmetric --cipher-algo AES256 \
    --passphrase-file "$BACKUP_PASSPHRASE_FILE" \
    --output "$TMP_GPG" \
    "$RAW_DUMP"
elif [ -n "${BACKUP_PASSPHRASE:-}" ]; then
  gpg --homedir "$GNUPG_TMP_DIR" \
    --batch --yes --pinentry-mode loopback \
    --symmetric --cipher-algo AES256 \
    --passphrase-fd 3 \
    --output "$TMP_GPG" \
    "$RAW_DUMP" 3<<<"$BACKUP_PASSPHRASE"
else
  echo "[backup-db] ERROR: Atur BACKUP_PASSPHRASE_FILE atau BACKUP_PASSPHRASE untuk enkripsi backup." >&2
  exit 1
fi

mv -f "$TMP_GPG" "$FINAL_GPG"
chmod 600 "$FINAL_GPG"

# Hapus segera dump mentah tidak terenkripsi sebelum tahap retensi.
rm -f "$RAW_DUMP"

# Rotasi backup terenkripsi yang lebih tua dari BACKUP_RETENTION_DAYS hari.
find "$BACKUP_DIR" -maxdepth 1 -type f -name 'voucher-db-*.dump.gpg' -mtime +"$BACKUP_RETENTION_DAYS" -delete

echo "[backup-db] Backup terenkripsi berhasil dibuat: $(basename "$FINAL_GPG") (retensi ${BACKUP_RETENTION_DAYS} hari)."
