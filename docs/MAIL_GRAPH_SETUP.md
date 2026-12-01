# Panduan Setup & Serah Terima Email Microsoft Graph (Outlook 365)

Dokumen ini ditujukan untuk **Admin IT UPITRA** dan pengelola infrastruktur untuk mengaktifkan pengiriman email voucher kantin resmi melalui **Microsoft Graph API (`Mail.Send`)** setelah melewati fase uji coba `dry_run`.

---

## 1. Permintaan ke Admin IT Microsoft 365 / Entra ID

Minta Admin IT tenant UPITRA melakukan langkah berikut di **Microsoft Entra ID (Azure AD)** & **Exchange Online**:

1. **App Registration di Microsoft Entra ID:**
   - Daftarkan atau gunakan aplikasi *Voucher Kantin UPITRA*.
   - Catat nilai:
     - **Directory (Tenant) ID** -> `GRAPH_TENANT_ID`
     - **Application (Client) ID** -> `GRAPH_CLIENT_ID`
   - Buat **Client Secret** baru (`Certificates & secrets` -> `New client secret`):
     - Catat *Secret Value* -> `GRAPH_CLIENT_SECRET` (hanya tampil sekali saat dibuat).
     - **PENTING — Catat Tanggal Kedaluwarsa Secret!** Client secret memiliki masa berlaku (umumnya 6, 12, atau 24 bulan). Pasang pengingat kalender minimal **30 hari sebelum kedaluwarsa** (lihat Bagian 5).

2. **Izin API (`API permissions`) & Admin Consent:**
   - Tambahkan **Microsoft Graph -> Application permissions -> `Mail.Send`**.
   - **WAJIB** klik **Grant admin consent for UPITRA** hingga status berubah hijau (*Granted*).

3. **Mailbox Pengirim Resmi (`MAIL_SENDER`):**
   - Tentukan alamat mailbox Microsoft 365 khusus pengirim sistem (misal `voucher@upitra.ac.id` atau *Shared Mailbox* resmi berlisensi sesuai kebijakan tenant).

4. **Pembatasan Keamanan Mailbox (`ApplicationAccessPolicy` / RBAC for Applications):**
   - Secara default, izin aplikasi `Mail.Send` dapat mengirim atas nama seluruh mailbox di tenant.
   - Demi prinsip *least privilege*, minta Admin Exchange Online membatasi aplikasi ini agar **HANYA** boleh mengirim dari mailbox `MAIL_SENDER` menggunakan *RBAC for Applications in Exchange Online* (atau `New-ApplicationAccessPolicy` untuk app-id tersebut membatasi ke grup/mailbox `voucher@upitra.ac.id` saja).

5. **Konfirmasi Batas Kirim Tenant (Rate Limit):**
   - Microsoft Graph / Exchange Online memiliki batas standar ~10.000 penerima/hari dan ~30 pesan/menit per mailbox.
   - Secara default aplikasi membatasi diri di **`MAIL_RATE_PER_MINUTE=20`** agar aman terhadap *throttling* (`429`).

---

## 2. Mengisi `.env` Setelah Izin Diberikan

Pastikan file `.env` TIDAK pernah di-commit ke Git (`.gitignore` sudah mengabaikan `.env`). Salin variabel dari `.env.example` dan isi dengan nilai asli:

```env
# Saat siap beralih dari mode uji ke pengiriman nyata via Microsoft Graph:
MAIL_PROVIDER=graph

GRAPH_TENANT_ID=<Directory-Tenant-ID>
GRAPH_CLIENT_ID=<Application-Client-ID>
GRAPH_CLIENT_SECRET=<Client-Secret-Value>
# Tanggal kedaluwarsa secret: YYYY-MM-DD (putar 30 hari sebelumnya!)
MAIL_SENDER=voucher@upitra.ac.id
MAIL_SENDER_NAME=Voucher Kantin UPITRA

# Rate limit & ketahanan outbox
MAIL_RATE_PER_MINUTE=20
MAIL_MAX_ATTEMPTS=5
MAIL_OUTBOX_RETENTION_DAYS=30
# Default false: jika true, email beserta QR & kode voucher aktif disimpan di folder Sent Items mailbox pengirim
MAIL_SAVE_TO_SENT_ITEMS=false

# Opsional: kontak bantuan yang muncul di footer email voucher (kosongkan jika tidak dipakai)
MAIL_HELPDESK_CONTACT=

# Domain yang diizinkan untuk pengiriman tes manual (dipisah koma; kosong = hanya email admin sendiri)
MAIL_TEST_ALLOWED_DOMAINS=upitra.ac.id

# Tetap false sampai data penerima (Tahap D) & hasil uji email dinyatakan siap!
VOUCHER_AUTO_ISSUE_ENABLED=false
```

> [!CAUTION]
> Jika `MAIL_PROVIDER=graph` tetapi salah satu variabel (`GRAPH_TENANT_ID`, `GRAPH_CLIENT_ID`, `GRAPH_CLIENT_SECRET`, atau `MAIL_SENDER`) kosong atau format `MAIL_SENDER` tidak valid, server akan **menolak menyala dengan pesan error yang jelas** (tidak pernah diam-diam turun ke `dry_run`).

---

## 3. Cara Menguji & Memantau Status

1. Nyalakan server backend dan buka **Portal Admin IT -> Status Email** (`/admin/email`).
2. Pastikan kartu **Status Provider** menampilkan badge hijau **`graph (Terkonfigurasi)`**.
3. Pada panel **Tes Kirim Email**:
   - Masukkan alamat email tujuan uji (secara default diarahkan ke alamat email admin yang login; alamat manual hanya diizinkan jika domain ada di `MAIL_TEST_ALLOWED_DOMAINS` dan kotak konfirmasi dicentang; batas **maksimal 5 email uji per jam per admin**).
   - Atau uji lewat CLI/HTTP: `POST /api/admin/mail/test`.
   - Email uji hanya berisi teks tetap tanpa data voucher dan tercatat di `audit_log`.
4. Periksa inbox tujuan dan folder Sent Items mailbox `MAIL_SENDER` (`saveToSentItems: true`).

---

## 4. Memahami Arti Status `202 Accepted` vs "Terkirim ke Inbox"

- Respons **`202 Accepted`** dari endpoint Microsoft Graph `/sendMail` (status `sent` di `email_outbox`, ditampilkan sebagai **"Diterima server email"**) **hanya berarti Microsoft 365 telah menerima permintaan pengiriman untuk diproses** — **BUKAN** jaminan email sudah mendarat di inbox penerima.
- Penolakan server tujuan (*hard/soft bounce*), mailbox penuh, atau filter spam terjadi secara asinkron setelah `202` dan hanya tampak pada laporan bounce (`NDR`) di mailbox pengirim `MAIL_SENDER` / Exchange Message Trace.

---

## 5. Rotasi Client Secret Sebelum Kedaluwarsa

Agar pengiriman email harian pukul `10:00 WIB` tidak mendadak berhenti karena token `401/invalid_client`:
1. Buka Entra ID App Registration -> **Certificates & secrets**, buat **Client Secret baru** sebelum tanggal kedaluwarsa secret lama berakhir (*overlap* 7 hari).
2. Perbarui nilai `GRAPH_CLIENT_SECRET` di file `.env` server produksi dan restart layanan backend.
3. Uji sekali melalui **Status Email -> Tes Kirim Email** (`POST /api/admin/mail/test`) untuk memastikan status sukses.
4. Hapus secret lama di Entra ID dan perbarui catatan tanggal kedaluwarsa di dokumentasi internal IT.

---

## 6. Retensi Data Sensitif Outbox & Privasi

- Isi `body`, `body_text`, dan gambar QR inline di tabel `email_outbox` mengandung kode voucher aktif.
- Pekerja latar belakang secara otomatis menghapus `body`, `body_text`, dan `inline_png_b64` dari baris berstatus `sent` setelah melewati **`MAIL_OUTBOX_RETENTION_DAYS`** (default **30 hari**), dengan tetap menyimpan metadata (`to_email`, `subject`, `status`, `graph_request_id`, `sent_at`) untuk audit.
- Halaman Admin `/admin/email` **tidak pernah menampilkan** isi body maupun kode voucher mentah.

---

## 7. Pemecahan Masalah (Troubleshooting HTTP Error)

| Kode HTTP | Penyebab Utama | Tindakan Perbaikan |
| :--- | :--- | :--- |
| **`401 Unauthorized`** | Token kedaluwarsa (sistem otomatis 1x refresh), atau `GRAPH_CLIENT_SECRET` salah / sudah kedaluwarsa (`invalid_client`). | Cek apakah `GRAPH_CLIENT_ID`, `GRAPH_TENANT_ID`, dan `GRAPH_CLIENT_SECRET` cocok dan belum *expired* di Entra ID. |
| **`403 Forbidden`** | Aplikasi belum diberi izin Application **`Mail.Send`**, lupa klik *Grant admin consent*, atau diblokir oleh *Exchange ApplicationAccessPolicy*. | Minta Admin M365 memeriksa `Mail.Send` (*Application*, bukan *Delegated*), status *Admin Consent*, dan cakupan kebijakan akses ke `MAIL_SENDER`. |
| **`404 Not Found`** | Mailbox `MAIL_SENDER` tidak ada di tenant, salah ketik, atau belum memiliki mailbox Exchange Online. | Verifikasi UPN/alamat email `MAIL_SENDER` aktif di Microsoft 365 Admin Center. |
| **`400 Bad Request`** | Alamat email penerima tidak valid atau format payload ditolak (gagal permanen, tidak diulang otomatis). | Perbaiki alamat email pegawai pada halaman **Data Pegawai** (`/admin/pegawai`), lalu kirim ulang. |
| **`429 Too Many Requests`** | Batas rate Microsoft Graph tercapai (sistem otomatis menghormati header `Retry-After` dan melakukan backoff). | Turunkan nilai `MAIL_RATE_PER_MINUTE` di `.env` (misal dari `20` menjadi `10`–`15`). |
