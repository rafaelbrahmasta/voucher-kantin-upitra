Proyek: Sistem Voucher Kantin UPITRA (backend-rust Axum+SQLx+PostgreSQL, frontend React+Vite).
Aturan kerja untuk semua tugas:
- Ubah HANYA file yang relevan dengan tugas. Jangan refactor di luar tugas.
- Semua query SQL berparameter. Setiap perubahan uang/status harus dalam satu transaksi dan menulis audit_log (write_audit_log_tx) di transaksi yang sama.
- Perubahan skema: tambahkan berkas baru migrations/00NN_*.sql DAN fungsi ensure_* idempotent di db.rs. Jangan edit migrasi lama.
- Setiap perubahan perilaku wajib punya tes (tes DB bertanda #[ignore], dijalankan dengan TEST_DATABASE_URL). Satu fungsi tes per skenario. Taruh tes baru di backend-rust/tests/audit_and_security_tests.rs, atau di file tes terpisah yang memakai helper bersama; jangan menyalin pembuatan Config.
- Setelah mengubah main.rs atau route apa pun, jalankan cargo run beberapa detik dan pastikan server listen tanpa panic. Tes hijau saja tidak cukup.
- Jalankan sebelum selesai: cargo check --all-targets; cargo test -- --include-ignored --test-threads=1; di frontend: npx tsc -b --noEmit.
- Selesai = ringkasan perubahan, daftar file, hasil tes. Jika ada keputusan desain yang ambigu, berhenti dan tanyakan, jangan menebak.
- Jangan pernah menulis password, API key, atau isi file .env ke output, log, atau commit.
- Hanya satu agent yang boleh mengedit repo pada satu waktu.
- Jangan menjalankan git commit atau git push kecuali diminta secara eksplisit. Jangan mengubah riwayat git.
