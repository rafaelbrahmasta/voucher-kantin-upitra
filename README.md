# Sistem Voucher Kantin UPITRA (Rust + React)

Aplikasi digitalisasi voucher makan harian karyawan & dosen Universitas Pignatelli Triputra (UPITRA).
Sistem ini menggunakan arsitektur modern berkinerja tinggi: **Rust (Axum)** untuk backend API & worker penerbit voucher, serta **React (Vite + Tailwind CSS)** untuk frontend SPA kasir stan dan portal administrasi/keuangan.

---

## 🏛️ Arsitektur Proyek

```
voucher-kantin/
├── backend-rust/       # Backend service berkinerja tinggi (Rust + Axum + SQLx + Tokio)
│   ├── src/
│   │   ├── main.rs           # Web server HTTP Axum & router terproteksi middleware
│   │   ├── lib.rs            # Core library & shared state
│   │   ├── bin/
│   │   │   └── issue_vouchers.rs # CLI/Cron Worker penerbitan voucher harian
│   │   ├── crypto.rs         # Kriptografi QR (HMAC-SHA256), short codes, & sesi cookie
│   │   ├── db.rs             # Database pool, auto-migrations, & query atomik
│   │   ├── issuer.rs         # Logika penerbitan voucher harian & filter hari libur
│   │   ├── rate_limit.rs     # In-memory rate limiter anti brute-force
│   │   └── routes/           # Modul REST API:
│   │       ├── auth.rs       # Autentikasi sesi staf, admin & kasir + middleware
│   │       ├── scan.rs       # Verifikasi voucher QR, kode darurat, & pairing kasir
│   │       ├── admin.rs      # Portal Admin IT: staf, stan/tenant, & transaksi
│   │       └── finance.rs    # Portal Keuangan: ringkasan harian & pencairan stan
│   ├── Cargo.toml      # Dependensi Rust (Axum, SQLx 0.8, Tokio, Serde, dll)
│   └── Cargo.lock
├── frontend/           # Frontend SPA (React 18.3, TypeScript, Tailwind CSS, Lucide Icons)
│   ├── src/            # Komponen halaman: Kasir Scan, Login, Admin IT, Keuangan
│   ├── dist/           # Bundle hasil build produksi (disajikan langsung oleh backend Rust)
│   ├── package.json
│   └── vite.config.ts
├── migrations/         # Skema database PostgreSQL (0001, 0002, 0003)
├── deploy/             # Docker compose (PostgreSQL + Mailpit) & data seed
├── run-rust.ps1        # Script kilat menjalankan server Rust di Windows
└── README.md
```

---

## 🔐 Manajemen Pengguna & Keamanan Kredensial

Demi keamanan dan kepatuhan audit (mencegah kredensial default publik dan kata sandi plaintext), seluruh akun administrasi menggunakan enkripsi hashing **Argon2id** dan dapat diinisialisasi secara aman via CLI:

### Membuat Akun Admin / Keuangan (CLI Aman):
Jalankan perintah berikut di folder `backend-rust`:
```bash
# Membuat Akun Admin Super IT:
cargo run --bin create_user -- admin admin.it "Admin Super IT" "KataSandiKuat#2026"

# Membuat Akun Biro Keuangan:
cargo run --bin create_user -- finance admin.finance "Biro Keuangan UPITRA" "KataSandiKeuangan#2026"
```

| Peran | URL Portal | Metode Masuk | Keterangan |
|---|---|---|---|
| **Admin Super IT** | `http://localhost:8080/admin/masuk` | Username + Password (Argon2id) / Microsoft SSO | Dibuat melalui CLI aman `create_user` |
| **Biro Keuangan** | `http://localhost:8080/finance/masuk` | Username + Password (Argon2id) / Microsoft SSO | Dibuat melalui CLI aman `create_user` |
| **Kasir Stan** | `http://localhost:8080/scan/masuk` | *Kode Pairing 10 Karakter* | Didapat dari tombol **"Kode Pairing"** di menu Stan Admin IT |


---

## 🚀 Prasyarat

- **Rust & Cargo** (v1.75+ atau v1.100+)
- **Node.js & npm** (v18+) untuk build frontend
- **PostgreSQL** (v14+) atau Docker Desktop

---

## 🛠️ Cara Menjalankan

### 1. Database PostgreSQL
Jalankan container PostgreSQL & Mailpit:
```bash
docker compose -f deploy/docker-compose.yml up -d
```
*(Seluruh skema migrasi `0001`, `0002`, `0003` dan data contoh dev otomatis dijalankan).*

### 2. Konfigurasi Lingkungan (`.env`)
Salin file `.env.example` ke `.env` di direktori utama:
```bash
copy .env.example .env
```
Pastikan `DATABASE_URL` dan konfigurasi port terisi:
```env
DATABASE_URL=postgres://postgres:postgres@localhost:5432/voucher?sslmode=disable
PORT=8080
APP_ENV=dev
```

### 3. Jalankan Backend Server
Cukup jalankan script powershell:
```powershell
.\run-rust.ps1
```
Atau langsung lewat Cargo:
```bash
cd backend-rust
cargo run
```
Server akan aktif di: **`http://localhost:8080`**

---

## 🎟️ Penerbitan Voucher Harian (Otomatis & Manual)

### ⏰ 1. Otomatisasi Terkontrol & Aman (`VOUCHER_AUTO_ISSUE_ENABLED` + `auto_issue`)
Untuk mencegah pengiriman massal yang tidak disengaja ke data pegawai sebelum kesiapan produksi dikonfirmasi:
- Penjadwal otomatis hari kerja mengirim email mulai `09:55 WIB` (voucher tetap berlaku `10:00–16:00 WIB`) secara default **NONAKTIF** (`VOUCHER_AUTO_ISSUE_ENABLED=false`).
- Saat `VOUCHER_AUTO_ISSUE_ENABLED=true`, penjadwal otomatis **hanya** menerbitkan voucher untuk baris `staff` yang memiliki `is_active = true` dan `auto_issue = true` (kolom migrasi `0006_email_outbox.sql`).
- Pengiriman dimulai `09:55 WIB` agar antrean email selesai sebelum jam berlaku voucher, dengan mempertimbangkan pembatasan kecepatan kirim Exchange Online (`MAIL_RATE_PER_MINUTE`).
- Seluruh permintaan penerbitan/pengiriman ulang memasukkan tugas email ke tabel **`email_outbox`** dalam transaksi database yang sama dan diproses di latar belakang oleh worker ber-rate-limit (`MAIL_RATE_PER_MINUTE=20`).
- Mode pengiriman email default adalah **`MAIL_PROVIDER=dry_run`** (tidak mengirim email sungguhan ke mana pun). Lihat panduan serah terima IT Microsoft 365 pada [docs/MAIL_GRAPH_SETUP.md](docs/MAIL_GRAPH_SETUP.md) saat izin Microsoft Graph `Mail.Send` sudah siap.

### 📱 2. Desain Kartu Voucher (QR Code Inline CID & Nomor Kode Cadangan)
Setiap email voucher resmi yang diterima dosen/staf memuat:
- **Gambar QR Code Resmi (`cid:voucher-qr`)**: Dikirim sebagai *inline file attachment* (`isInline: true`) agar tampil rapi di Outlook 365 / klien email modern tanpa memakai data URI.
- **Nomor Kode Voucher Cadangan (8 Karakter)**: Kode alfanumerik unik (misal `X8K2-P9Q4`) tetap ditulis sebagai teks di badan HTML maupun versi plaintext email sebagai cadangan bila gambar diblokir.
- Kasir stan kantin dapat memindai QR Code menggunakan kamera HP, atau menginput Nomor Kode secara manual jika kamera kasir mengalami kendala.
- Format kartu voucher dapat dipratinjau langsung di portal Admin melalui tombol **"Preview Voucher (QR & Kode)"** dan status antrean email dapat dipantau melalui menu **Status Email** (`/admin/email`).

### 🛠️ 3. Penerbitan Cadangan Manual (Bila Dibutuhkan)

#### Opsi A: Lewat Dashboard Admin IT
Buka `http://localhost:8080/admin`, lalu klik tombol **"Terbitkan Voucher"** di bagian atas (secara default hanya memproses staf yang belum memiliki voucher atau yang pengiriman emailnya tertunda/gagal).

#### Opsi B: Lewat CLI / Systemd Timer
```bash
cd backend-rust

# Mode default / hanya --date (mode otomatis):
# - Bila VOUCHER_AUTO_ISSUE_ENABLED=false, job berhenti aman (exit 0) tanpa menerbitkan apa pun.
# - Bila VOUCHER_AUTO_ISSUE_ENABLED=true, hanya memproses staf is_active = true AND auto_issue = true.
cargo run --bin issue_vouchers
cargo run --bin issue_vouchers -- --date 2026-11-20

# Opsi --force (-f): mode manual ke semua staf aktif & melewati pengecekan akhir pekan/hari libur nasional.
# Voucher yang emailnya sudah terkirim (email_sent_at IS NOT NULL) TIDAK akan dibuat ulang tokennya.
cargo run --bin issue_vouchers -- --force

# Opsi --resend (-r): mode manual ke semua staf aktif & sengaja membuat ulang token untuk seluruh voucher berstatus 'issued'
# meskipun emailnya sudah terkirim (misal pembaruan massal jatah hari ini).
cargo run --bin issue_vouchers -- --resend

# Kombinasi force dan resend pada tanggal tertentu:
cargo run --bin issue_vouchers -- --date 2026-11-20 --force --resend
```

---

## 💰 Regulasi Cut-Off & Pencairan Kas Stan (16:00 WIB)

1. **Aturan Jam Cut-off (16:00 WIB):**
   - Pencairan dana kasir stan untuk transaksi **hari ini** baru dapat dilakukan **setelah pukul 16:00 WIB** (waktu operasional voucher kampus ditutup). Hal ini menjamin seluruh transaksi telah terekam lengkap dan tidak ada voucher yang tertinggal atau digunakan setelah klaim dibuat.
   - Pencairan dana untuk **tanggal kemarin atau hari sebelumnya** dapat diverifikasi dan dicairkan kapan saja.
   - Pencairan untuk tanggal di masa depan ditolak dengan error `HTTP 400 Bad Request`.
2. **Integritas Transaksi & Anti Race Condition:**
   - Seluruh pencairan dibungkus dalam transaksi database atomik dengan penguncian baris serial (`SELECT ... FOR UPDATE`) pada tabel `tenants`, `settlements`, dan baris `vouchers` yang belum terikat ke `settlement_id`.
   - Pencegahan pencairan ganda menggunakan `INSERT` murni tanpa `ON CONFLICT DO UPDATE`. Upaya klaim duplikat otomatis menghasilkan `HTTP 409 Conflict`.
   - Format nomor tanda terima klaim menggunakan kwitansi berurutan harian: `KW-YYYYMMDD-XXX` (dihasilkan atomik melalui `next_payout_receipt_seq`). Format tanggal klien divalidasi ketat `YYYY-MM-DD`.

### Kuitansi PDF Pencairan

- Unduh kuitansi resmi payout yang sudah berstatus `transferred` melalui:
  ```http
  GET /api/finance/payouts/:id/receipt.pdf
  ```
  Rute ini dilindungi `finance_auth_middleware` (sesi Biro Keuangan/Admin). Status selain `transferred` ditolak dengan `HTTP 409 Conflict`, payout yang tidak ada menghasilkan `HTTP 404`. Setiap unduhan dicatat ke `audit_log` dengan aksi `PAYOUT_RECEIPT_DOWNLOAD`.
- Isi kuitansi: nomor `KW-YYYYMMDD-XXX`, tanggal, nama tenant, bank & nomor rekening, jumlah pencairan, daftar settlement (tanggal bisnis, jumlah voucher, subtotal), serta kolom tanda tangan tenant dan petugas keuangan.
- PDF dibuat dengan crate ringan `pdf-writer` (pure Rust, tanpa dependensi sistem/font eksternal, memakai font bawaan Helvetica). Teks Indonesia disanitasi ke ASCII agar tampil benar.
- Frontend menampilkan tombol **"Unduh Kuitansi"** hanya pada baris berstatus `transferred` dan memakai `payoutId` dari server.

---

## Operasional Terjadwal (systemd timer, Asia/Jakarta)

| Timer | Jadwal | Fungsi |
|---|---|---|
| `voucher-issue.timer` | Senin-Jumat 09:55 WIB | Terbit voucher harian (patuh `VOUCHER_AUTO_ISSUE_ENABLED` & hanya `auto_issue=true`) |
| `close-day.timer` | Senin-Jumat 16:05 WIB | Tutup hari & buat settlement (`--date` / `--date=YYYY-MM-DD` menolak masa depan, hari ini sebelum 16:05 WIB, dan hari ini saat `DEMO_MODE=true`; argumen invalid/hilang gagal langsung) |
| `cancel-stale-payouts.timer` | Berkala | Batalkan payout pending kedaluwarsa |
| `verify-audit.timer` | Harian **02:00 WIB** | Verifikasi rantai hash `audit_log`; kirim peringatan admin bila terputus |
| `backup-db.timer` | Harian **02:30 WIB** | Backup PostgreSQL terenkripsi + retensi N hari |

Panduan backup, dekripsi, dan restore ada di [docs/BACKUP_RESTORE.md](docs/BACKUP_RESTORE.md).

---

## 🛡️ Fitur Keamanan yang Diterapkan

1. **Proteksi Middleware Sesi (RBAC):** Seluruh rute `/api/admin/*` dan `/api/finance/*` dilindungi middleware yang memverifikasi tanda tangan HMAC cookie sesi (`admin_sess` dan `finance_sess`). Akses tanpa izin otomatis ditolak dengan `HTTP 401 Unauthorized`. Pemisahan peran ketat memastikan Admin IT tidak dapat mencairkan dana keuangan stan.
2. **Kredensial Terverifikasi:** Login admin dan keuangan memverifikasi username dan hash password pada tabel `users`.
3. **Pemberitahuan Kadaluwarsa & Konfirmasi Kirim Ulang:** Pada portal Admin Staf, tombol kirim ulang voucher akan menampilkan konfirmasi tegas *"QR lama akan tidak berlaku. Lanjutkan?"* jika voucher telah terkirim sebelumnya. Pembuatan ulang token otomatis ditolak jika staf nonaktif, voucher sudah berstatus `used`, atau telah melewati batas 16:00 WIB.
4. **Isolasi Kegagalan Batch Penerbitan:** Kesalahan database pada satu staf tidak menghentikan penerbitan staf lainnya. Staf yang gagal dicatat ke daftar error rincian dan dilaporkan lewat metrik `failed_count`.
5. **Pairing Kasir Anti-Spoofing:** Kasir hanya bisa terhubung dengan memasukkan kode aktivasi 10 karakter yang sah dari Admin IT. Mode bypass stan langsung telah dinonaktifkan.
6. **Perlindungan Brute-Force (Rate Limiter):** Endpoint scan QR dan pairing kasir dibatasi maksimal 8 percobaan salah per menit per IP, sedangkan verifikasi kode voucher pendek dibatasi maksimal 10 percobaan salah per menit per IP (`HTTP 429 Too Many Requests`).
7. **Jejak Audit Finansial (Tamper-Evident):** Seluruh aktivitas krusial (penerbitan voucher, kirim ulang, pairing kasir, pembaruan rekening, dan pencairan kas) dicatat ke tabel `audit_log` dengan hash kriptografi berantai (prev_hash & row_hash).
8. **Integritas Transaksi & Audit:** Staf dan stan yang memiliki riwayat voucher tidak dapat di-hard delete untuk menjaga akurasi laporan keuangan kampus (tersedia opsi Deaktivasi / Nonaktifkan).
9. **Pencatatan Menu Pemesanan:** Rincian pesanan menu saat pemindaian voucher otomatis dicatat secara atomik ke tabel `voucher_items`.

---

## 🔐 Cookie Sesi, CORS/CSRF, dan Login Microsoft

### Cookie sesi (`admin_sess`, `finance_sess`, `tenant_sess`)

- Semua cookie sesi bersifat `HttpOnly`, `Path=/`, dan memakai satu aturan `Secure` yang sama:
  - **`APP_ENV=dev`**: tanpa `Secure` (mendukung localhost/Vite).
  - **Non-dev**: `Secure=true` secara default.
- `SameSite`:
  - `admin_sess`/`finance_sess` mengikuti `COOKIE_SAMESITE` (`strict` atau `lax`).
  - `tenant_sess` di dev selalu `Lax`.
  - `tenant_sess` di non-dev mengikuti `COOKIE_SAMESITE`, **kecuali** `TENANT_COOKIE_CROSS_SITE=true` yang membuatnya `SameSite=None;Secure`.
- `TENANT_COOKIE_CROSS_SITE=true` **hanya** diperlukan bila frontend dan backend di-deploy di domain berbeda (mis. `VITE_API_URL` ke domain lain). Untuk akses same-origin `http://IP-KAMPUS:8080`, biarkan `false`.
- Cookie hapus saat logout memakai atribut yang sama dengan cookie yang dibuat, sehingga terhapus dengan benar di browser.

### Pilot lewat `http://IP-KAMPUS:8080` (tanpa HTTPS)

Cookie ber-atribut `Secure` **tidak** disimpan browser pada `http://`. Untuk pilot di jaringan kampus tertutup:

```env
APP_ENV=production
COOKIE_SECURE=false
```

Server akan mencatat **peringatan** saat start. Ini **kurang aman** (cookie sesi dapat terkirim lewat HTTP) dan hanya boleh dipakai di jaringan kampus tertutup. Jangan gunakan `COOKIE_SECURE=false` di internet publik; gunakan HTTPS/reverse proxy.

Akses pengembangan dari localhost (`http://localhost:5173`, `http://localhost:3000`, `http://127.0.0.1:...`) tetap diizinkan oleh whitelist CORS/CSRF bawaan. Tambahkan origin lain melalui `ALLOWED_ORIGINS` (dipisah koma).

### Proteksi CSRF (Origin/Referer)

- Untuk `POST`, `PUT`, `PATCH`, `DELETE`, backend memeriksa `Origin`; bila tidak ada, memeriksa `Referer`.
- Nilai harus ada di whitelist yang sama dengan CORS (localhost bawaan + `ALLOWED_ORIGINS`) **atau** sama dengan `Host` permintaan (same-origin, termasuk port).
- Bila `Origin` dan `Referer` sama-sama tidak ada, request state-changing ditolak `403` — kecuali endpoint awal tanpa sesi yang didokumentasikan di kode: `POST /api/auth/login` dan `POST /api/scan/pair`. Untuk endpoint tersebut, jika `Origin`/`Referer` **ada**, tetap wajib lolos whitelist.
- `GET`/`HEAD`/`OPTIONS` serta `/healthz` dan alur Microsoft OAuth (GET) tidak terpengaruh.
- Pemeriksaan Origin berjalan **sebelum** autentikasi sesi, sehingga request dengan Origin asing tetap mendapat `403` walau tanpa sesi.
- Tidak dipakai double-submit token / `X-CSRF-Token`: kombinasi cookie `SameSite` + pemeriksaan Origin/Referer sudah memadai untuk aplikasi ini dan menghindari kompleksitas tambahan di frontend.

### Login Microsoft (OAuth 2.0 + PKCE)

- `GET /auth/microsoft` membuat `code_verifier` acak kriptografis (43–128 karakter RFC 7636), mengirim `code_challenge` S256 pada URL otorisasi, dan menyimpan verifier di cookie `HttpOnly` berumur pendek.
- Callback menukar `code` beserta `code_verifier`. Bila cookie verifier tidak ada, login ditolak dengan pesan umum dan dicatat ke `audit_log` (`MICROSOFT_LOGIN_FAILED`).
- Validasi yang sudah ada (state, domain email, `tid`, resolusi role/redirect) tetap berlaku.

### Menonaktifkan login kata sandi

`ALLOW_PASSWORD_LOGIN` secara default `true` di `APP_ENV=dev` dan `false` di non-dev. Bila `false`, endpoint login password admin/finance menolak lebih awal dengan pesan umum tanpa memverifikasi password (lockout 5x gagal & sliding expiry tidak berubah). Frontend menampilkan arahan untuk memakai Microsoft SSO.

> **TODO:** matikan `ALLOW_PASSWORD_LOGIN` sebelum pilot produksi setelah izin Admin IT dan MFA Microsoft siap. Login kasir memakai kode pairing perangkat, bukan password, sehingga tidak dipengaruhi flag ini.

---

## 🧪 Menjalankan Pengujian (Unit & Integration Tests)

### Unit Tests
```bash
cd backend-rust
cargo test --lib
```

### Integration Tests (8 Skenario Audit & Keamanan C4.1 - C4.8)
Tes DB ditandai `#[ignore]`, jadi harus dijalankan dengan `--include-ignored`. Tes memerlukan variabel lingkungan `TEST_DATABASE_URL` yang menunjuk ke database PostgreSQL khusus tes; nama database **wajib** memuat kata `test` (mis. `voucher_test`) atau tes akan menolak berjalan demi keamanan.

Jalankan migrasi otomatis terlebih dahulu (skema akan disiapkan oleh tes), lalu:
```bash
cd backend-rust
# PowerShell
$env:TEST_DATABASE_URL = "postgres://postgres:password@localhost:5432/voucher_test?sslmode=disable"
cargo test -- --include-ignored --test-threads=1
```
```bash
# bash / zsh
export TEST_DATABASE_URL="postgres://postgres:password@localhost:5432/voucher_test?sslmode=disable"
cargo test -- --include-ignored --test-threads=1
```
Gunakan `--test-threads=1` karena beberapa skenario berbagi state/basis data yang sama.

---

## 📦 Build Frontend

```bash
cd frontend
npm install
npm run build
```
Hasil build otomatis tersimpan di `frontend/dist/` dan langsung disajikan oleh server Axum Rust.

---

## 🧩 Service Worker Halaman Scanner (`/scan`)

Frontend menyertakan `frontend/public/sw.js` (disalin ke `dist/sw.js` saat build dan disajikan oleh backend Axum sebagai file statis).

- **Cakupan (scope):** hanya `/scan`, didaftarkan hanya dari halaman scanner kasir. Rute admin (`/admin/*`) dan keuangan (`/finance/*`) **tidak** mendaftarkan service worker.
- **Strategi cache:**
  - `/assets/*` (bundle berhash): **cache-first** untuk muat ulang cepat & hemat bandwidth.
  - Navigasi `/scan`: **network-first**, fallback ke cache saat offline (halaman tetap terbuka tanpa jaringan setelah pernah dikunjungi online).
  - `/api/*` dan `/auth/*`: **tidak pernah di-cache**, selalu langsung ke jaringan. Data voucher, sesi, dan respons API apa pun tidak disimpan oleh service worker.
- **Versi cache:** nama cache diisi versi (`voucher-kantin-scan-v1`); cache lama dihapus saat `activate`.
- **Keterbatasan HTTPS:** service worker hanya aktif di **HTTPS** atau **localhost**. Pada akses via HTTP alamat IP kampus (mis. `http://IP-KAMPUS`) service worker tidak terdaftar dan tidak berjalan. Halaman scanner tetap berfungsi normal tanpa service worker (pendaftaran yang gagal diabaikan).
- **Header:** backend menyajikan `/sw.js` dengan `Cache-Control: no-cache` sehingga SW versi lama tidak tersimpan setelah deploy baru.

```bash
# Build frontend (termasuk salinan sw.js ke dist)
cd frontend
npm install
npm run build
```

---

## 🗄️ Kebijakan Cache & Kompresi File Statis

Backend menyajikan berkas statis frontend dengan kebijakan berikut:

- **Aset berhash (`/assets/*`):** `Cache-Control: public, max-age=31536000, immutable` **hanya** untuk respons sukses (2xx) dan `304 Not Modified`. Respons error (404, 403, 5xx, dst.) memakai `Cache-Control: no-store` agar browser tidak menyimpan respons gagal selama setahun.
- **`index.html` dan fallback SPA:** `Cache-Control: no-cache` untuk semua status agar pembaruan aplikasi langsung terdeteksi.
- **`/sw.js`:** `Cache-Control: no-cache` untuk semua status agar service worker baru segera aktif setelah deploy.
- **Kompresi:** gzip hanya diterapkan pada berkas statis (`/assets`, `/sw.js`, dan fallback). Rute `/api`, `/auth`, dan PDF kuitansi **tidak** dikompresi oleh layer ini.

Jika ada reverse proxy (mis. Nginx) di depan backend: jangan mengompresi respons yang sudah gzip (hindari kompresi ganda) dan jangan menimpa header `Cache-Control` yang sudah ditetapkan backend.

