//! CLI: import data pegawai dari file Excel ke database employees.
//! Jalankan: cargo run --bin import_employees
//! Idempotent — aman dijalankan berulang kali.

use std::path::PathBuf;
use voucher_kantin_backend::{db, employee_importer};

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();
    dotenvy::from_filename("../.env").ok();

    let excel_path: PathBuf = {
        let candidates = [
            "data/Dashboard_dan_Data_Kecukupan_Dosen_Update.xlsx",
            "../data/Dashboard_dan_Data_Kecukupan_Dosen_Update.xlsx",
        ];
        candidates
            .iter()
            .map(PathBuf::from)
            .find(|p| p.exists())
            .unwrap_or_else(|| {
                eprintln!("ERROR: File Excel tidak ditemukan di:");
                for c in &candidates {
                    eprintln!("  {}", c);
                }
                std::process::exit(1);
            })
    };

    println!("📂 Membaca: {}", excel_path.display());

    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--inspect-dtt") {
        use calamine::{open_workbook, Reader, Xlsx};
        let mut wb: Xlsx<_> = open_workbook(&excel_path).expect("Gagal buka Excel");
        if let Ok(range) = wb.worksheet_range("DTT") {
            println!("=== 15 BARIS PERTAMA SHEET DTT ===");
            for (i, row) in range.rows().take(15).enumerate() {
                let g = |col: usize| -> String {
                    row.get(col)
                        .map(|c| format!("{:?}", c))
                        .unwrap_or_else(|| "Empty".to_string())
                };
                println!(
                    "Row {:02} | Nama Dosen(1)={} | Mata Kuliah(2)={} | Fakultas(6)={} | Prodi(7)={} | Nama(8)={} | Status(9)={} | Note(11)={}",
                    i, g(1), g(2), g(6), g(7), g(8), g(9), g(11)
                );
            }
        }
        return;
    }

    if args.iter().any(|a| a == "--dry-run") {
        match employee_importer::read_excel(&excel_path) {
            Ok((records, report)) => {
                println!(
                    "DRY RUN: total_read={}, unique_records={}, merged={}, skipped={}, review={}, similar={}",
                    report.total_read,
                    records.len(),
                    report.merged_count,
                    report.skipped,
                    report.review_rows.len(),
                    report.similar_names.len()
                );
                let mut by_kat: std::collections::BTreeMap<&str, usize> =
                    std::collections::BTreeMap::new();
                let mut by_fak: std::collections::BTreeMap<&str, usize> =
                    std::collections::BTreeMap::new();
                for r in &records {
                    *by_kat.entry(r.kategori.as_str()).or_insert(0) += 1;
                    *by_fak.entry(r.fakultas.as_str()).or_insert(0) += 1;
                }
                println!("\nPer Kategori: {:?}", by_kat);
                println!("Per Fakultas: {:?}", by_fak);
                println!("\nMerged ({}):", report.merged_records.len());
                for m in &report.merged_records {
                    println!("  {} [{}] -> {}", m.nama, m.source_key, m.info);
                }
                println!("\nSimilar names ({}):", report.similar_names.len());
                for s in &report.similar_names {
                    println!("  '{}' vs '{}' ({})", s.nama_a, s.nama_b, s.note);
                }
                println!("\nReview / Pinjam NIDN ({}):", report.review_rows.len());
                for r in &report.review_rows {
                    println!(
                        "  {} | active={} | nidn_pinjam={} | catatan='{}'",
                        r.nama, r.is_active, r.nidn_pinjam, r.catatan_status
                    );
                }
            }
            Err(e) => eprintln!("ERR: {}", e),
        }
        return;
    }

    let database_url = std::env::var("DATABASE_URL").expect("DATABASE_URL wajib diisi di .env");

    let pool = db::create_pool(&database_url)
        .await
        .expect("Gagal koneksi ke database");

    println!("✅ Koneksi database berhasil. Memulai import...\n");

    match employee_importer::import_from_excel(&pool, &excel_path).await {
        Ok(report) => {
            println!("╔══════════════════════════════════════════════════╗");
            println!("║           LAPORAN IMPORT PEGAWAI                 ║");
            println!("╚══════════════════════════════════════════════════╝\n");

            println!("📊 Ringkasan:");
            println!("   Total baris dibaca : {}", report.total_read);
            println!("   Berhasil di-upsert : {}", report.imported);
            println!("   Digabung lintas sheet : {}", report.merged_count);
            println!("   Dilewati           : {}", report.skipped);

            println!("\n📂 Per Kategori:");
            let mut kategori_sorted: Vec<_> = report.per_kategori.iter().collect();
            kategori_sorted.sort_by_key(|(k, _)| k.as_str());
            for (kat, count) in &kategori_sorted {
                println!("   {:25} : {}", kat, count);
            }

            println!("\n🏛️  Per Fakultas:");
            let mut fak_sorted: Vec<_> = report.per_fakultas.iter().collect();
            fak_sorted.sort_by(|a, b| b.1.cmp(a.1));
            for (fak, count) in &fak_sorted {
                println!("   {:40} : {}", fak, count);
            }

            if !report.merged_records.is_empty() {
                println!("\n🔗 Record Digabung ({}):", report.merged_records.len());
                for m in &report.merged_records {
                    println!("   {} [{}] — {}", m.nama, m.source_key, m.info);
                }
            }

            if !report.similar_names.is_empty() {
                println!(
                    "\n🔎 Nama Mirip Tidak Digabung Otomatis ({}):",
                    report.similar_names.len()
                );
                for s in &report.similar_names {
                    println!("   '{}' <-> '{}' ({})", s.nama_a, s.nama_b, s.note);
                }
            }

            if !report.vokasi_records.is_empty() {
                println!(
                    "\n🏫 Fakultas Vokasi ({} pegawai, perlu konfirmasi kepegawaian):",
                    report.vokasi_records.len()
                );
                for v in &report.vokasi_records {
                    println!(
                        "   {} | prodi: '{}' | sheet: '{}'",
                        v.nama, v.prodi, v.sheet_sumber
                    );
                }
            }

            if !report.rejected_rows.is_empty() {
                println!("\n⛔ Baris Ditolak ({}):", report.rejected_rows.len());
                for r in &report.rejected_rows {
                    println!("   {}", r.reason);
                }
            }

            println!("\n✅ Import selesai.");

            if args.iter().any(|a| a == "--verify") {
                use sqlx::Row;
                println!("\n╔══════════════════════════════════════════════════╗");
                println!("║           VERIFIKASI DATABASE                    ║");
                println!("╚══════════════════════════════════════════════════╝");

                let emp_cnt: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM employees")
                    .fetch_one(&pool)
                    .await
                    .unwrap();
                let staff_cnt: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM staff")
                    .fetch_one(&pool)
                    .await
                    .unwrap();
                let voucher_cnt: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM vouchers")
                    .fetch_one(&pool)
                    .await
                    .unwrap();
                println!(
                    "Total employees: {} | staff (utuh): {} | vouchers (utuh): {}",
                    emp_cnt.0, staff_cnt.0, voucher_cnt.0
                );

                println!("\n-- SELECT kategori, COUNT(*) FROM employees GROUP BY kategori --");
                let kat_rows = sqlx::query("SELECT kategori::text AS kat, COUNT(*) AS cnt FROM employees GROUP BY kategori ORDER BY kat")
                    .fetch_all(&pool).await.unwrap();
                for r in kat_rows {
                    println!(
                        "  {:20} | {}",
                        r.get::<String, _>("kat"),
                        r.get::<i64, _>("cnt")
                    );
                }

                println!("\n-- SELECT fakultas, COUNT(*) FROM employees GROUP BY fakultas ORDER BY COUNT(*) DESC --");
                let fak_rows = sqlx::query("SELECT fakultas, COUNT(*) AS cnt FROM employees GROUP BY fakultas ORDER BY cnt DESC")
                    .fetch_all(&pool).await.unwrap();
                for r in fak_rows {
                    println!(
                        "  {:35} | {}",
                        r.get::<String, _>("fakultas"),
                        r.get::<i64, _>("cnt")
                    );
                }

                println!("\n-- Distribusi Jabatan Fungsional --");
                let jf_rows = sqlx::query("SELECT CASE WHEN jabatan_fungsional = '' THEN 'Belum Ada' ELSE jabatan_fungsional END AS jf, COUNT(*) AS cnt FROM employees GROUP BY 1 ORDER BY cnt DESC, 1 ASC")
                    .fetch_all(&pool).await.unwrap();
                for r in jf_rows {
                    println!(
                        "  {:25} | {}",
                        r.get::<String, _>("jf"),
                        r.get::<i64, _>("cnt")
                    );
                }

                println!("\n-- Semua employees dengan is_active = false --");
                let nonaktif_rows = sqlx::query("SELECT id, source_key, nama_lengkap, kategori::text AS kat, fakultas, prodi, perlu_tinjauan, catatan_status FROM employees WHERE is_active = false ORDER BY id")
                    .fetch_all(&pool).await.unwrap();
                println!("  Jumlah is_active = false: {}", nonaktif_rows.len());
                for r in nonaktif_rows {
                    println!(
                        "  id={} | key={} | {} | kat={} | {} / {} | tinjau={} | catatan='{}'",
                        r.get::<i64, _>("id"),
                        r.get::<String, _>("source_key"),
                        r.get::<String, _>("nama_lengkap"),
                        r.get::<String, _>("kat"),
                        r.get::<String, _>("fakultas"),
                        r.get::<String, _>("prodi"),
                        r.get::<bool, _>("perlu_tinjauan"),
                        r.get::<String, _>("catatan_status"),
                    );
                }

                println!("\n-- Cek Duplikat: SELECT lower(nama_lengkap), count(*) FROM employees GROUP BY lower(nama_lengkap) HAVING count(*) > 1 --");
                let dup_full = sqlx::query("SELECT lower(nama_lengkap) AS n, COUNT(*) AS cnt FROM employees GROUP BY lower(nama_lengkap) HAVING COUNT(*) > 1")
                    .fetch_all(&pool).await.unwrap();
                println!("  Baris duplikat lower(nama_lengkap): {}", dup_full.len());

                let dup_norm = sqlx::query("SELECT nama_ternormalisasi AS n, COUNT(*) AS cnt FROM employees GROUP BY nama_ternormalisasi HAVING COUNT(*) > 1")
                    .fetch_all(&pool).await.unwrap();
                println!("  Baris duplikat nama_ternormalisasi: {}", dup_norm.len());

                println!("\n-- Semua employees dengan nidn_pinjam = true --");
                let pinjam_rows = sqlx::query("SELECT id, source_key, nama_lengkap, kategori::text AS kat, is_active, perlu_tinjauan, catatan_status FROM employees WHERE nidn_pinjam = true ORDER BY id")
                    .fetch_all(&pool).await.unwrap();
                println!("  Jumlah nidn_pinjam = true: {}", pinjam_rows.len());
                for r in pinjam_rows {
                    println!(
                        "  id={} | key={} | {} | kat={} | active={} | tinjau={} | catatan='{}'",
                        r.get::<i64, _>("id"),
                        r.get::<String, _>("source_key"),
                        r.get::<String, _>("nama_lengkap"),
                        r.get::<String, _>("kat"),
                        r.get::<bool, _>("is_active"),
                        r.get::<bool, _>("perlu_tinjauan"),
                        r.get::<String, _>("catatan_status"),
                    );
                }

                println!("\n-- Semua employees dengan perlu_tinjauan = true --");
                let tinjau_rows = sqlx::query("SELECT id, source_key, nama_lengkap, kategori::text AS kat, is_active, nidn_pinjam, catatan_status FROM employees WHERE perlu_tinjauan = true ORDER BY id")
                    .fetch_all(&pool).await.unwrap();
                println!("  Jumlah perlu_tinjauan = true: {}", tinjau_rows.len());
                for r in tinjau_rows {
                    println!(
                        "  id={} | key={} | {} | kat={} | active={} | pinjam={} | catatan='{}'",
                        r.get::<i64, _>("id"),
                        r.get::<String, _>("source_key"),
                        r.get::<String, _>("nama_lengkap"),
                        r.get::<String, _>("kat"),
                        r.get::<bool, _>("is_active"),
                        r.get::<bool, _>("nidn_pinjam"),
                        r.get::<String, _>("catatan_status"),
                    );
                }
            }
        }
        Err(e) => {
            eprintln!("❌ Import gagal: {}", e);
            std::process::exit(1);
        }
    }
}
