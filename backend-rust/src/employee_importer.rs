//! Import data pegawai dari Excel/CSV ke tabel `employees`.
//! Dapat dipanggil dari CLI binary (import_employees) maupun endpoint upload API.
//! Idempotent: pakai upsert berdasarkan source_key + penggabungan selektif lintas sheet.

use crate::employee_normalization::{
    canonical_fakultas_for_prodi, clean_jabatan_fungsional, evaluate_status, is_fakultas_name,
    is_valid_email, make_source_key, normalize_fakultas, normalize_person_name, normalize_prodi,
    normalize_unit_kerja, should_skip_row, ForwardFill,
};
use calamine::{open_workbook, Data, Reader, Xlsx};
use sqlx::{PgPool, Row};
use std::collections::{HashMap, HashSet};
use std::path::Path;

// ── Struct Laporan ────────────────────────────────────────────────

#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct ImportReport {
    pub total_read: usize,
    pub imported: usize,
    pub merged_count: usize,
    pub skipped: usize,
    pub skipped_reasons: Vec<String>,
    pub merged_records: Vec<MergedInfo>,
    pub review_rows: Vec<ReviewRow>,
    pub similar_names: Vec<SimilarNameRow>,
    pub vokasi_records: Vec<VokasiInfo>,
    pub rejected_rows: Vec<RejectedRow>,
    pub per_kategori: HashMap<String, usize>,
    pub per_fakultas: HashMap<String, usize>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct VokasiInfo {
    pub nama: String,
    pub prodi: String,
    pub sheet_sumber: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct RejectedRow {
    pub row_no: usize,
    pub sheet: String,
    pub nama_lengkap: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct MergedInfo {
    pub nama: String,
    pub source_key: String,
    pub info: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ReviewRow {
    pub nama: String,
    pub source_key: String,
    pub is_active: bool,
    pub nidn_pinjam: bool,
    pub catatan_status: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SimilarNameRow {
    pub nama_a: String,
    pub nama_b: String,
    pub note: String,
}

// ── Struct Preview & Email Import ─────────────────────────────────

#[derive(Debug, Clone, serde::Serialize)]
pub struct PreviewRow {
    pub row_no: usize,
    pub source_key: String,
    pub nama_lengkap: String,
    pub kategori: String,
    pub unit_kerja: String,
    pub fakultas: String,
    pub prodi: String,
    pub jabatan_fungsional: String,
    pub nidn: Option<String>,
    pub email: Option<String>,
    pub is_active: bool,
    pub nidn_pinjam: bool,
    pub perlu_tinjauan: bool,
    pub catatan_status: String,
    pub action: String, // "insert" | "update" | "merge_db" | "error"
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct PreviewSummary {
    pub total_read: usize,
    pub valid_count: usize,
    pub will_insert: usize,
    pub will_update: usize,
    pub will_merge: usize,
    pub merged_in_file: usize,
    pub skipped: usize,
    pub error_count: usize,
    pub warning_count: usize,
    pub per_kategori: HashMap<String, usize>,
    pub per_fakultas: HashMap<String, usize>,
    pub per_unit_kerja: HashMap<String, usize>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct PreviewReport {
    pub format: String,
    pub summary: PreviewSummary,
    pub rows: Vec<PreviewRow>,
    pub merged_records: Vec<MergedInfo>,
    pub skipped_reasons: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct EmailRowResult {
    pub row_no: usize,
    pub identifier: String,
    pub email: String,
    pub status: String, // "updated" | "error" | "ambiguous" | "duplicate"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub employee_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nama_lengkap: Option<String>,
    pub message: String,
}

#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct EmailImportReport {
    pub total_rows: usize,
    pub updated_count: usize,
    pub error_count: usize,
    pub ambiguous_count: usize,
    pub duplicate_count: usize,
    pub results: Vec<EmailRowResult>,
}

// ── Sheet yang diproses ───────────────────────────────────────────

const SHEET_DOSEN_2026: &str = "Data Dosen 2026";
const SHEET_DOSEN_LAMA: &str = "Data Dosen";
const SHEET_DTT: &str = "DTT";
const SHEET_PINJAM_NIDN: &str = "Data Peminjaman NIDN & Proses P";
const SHEET_TENDIK: &str = "Data Tendik";

fn skip_sheet(name: &str) -> bool {
    let lower = name.trim().to_lowercase();
    lower.contains("dashboard")
        || lower.contains("jad")
        || lower.contains("serdos")
        || lower.contains("quarter")
        || lower == "contoh"
        || lower.contains("contoh")
        || (lower.starts_with("dtt") && lower.contains("smt"))
}

// ── Helper: ambil nilai cell sebagai string ───────────────────────

fn cell_str(row: &[Data], idx: usize) -> String {
    row.get(idx)
        .map(|d| match d {
            Data::String(s) => s.trim().replace('\n', " ").trim().to_string(),
            Data::Float(f) => {
                if f.fract() == 0.0 {
                    format!("{:.0}", f)
                } else {
                    f.to_string()
                }
            }
            Data::Int(i) => i.to_string(),
            Data::Bool(b) => b.to_string(),
            _ => String::new(),
        })
        .unwrap_or_default()
}

// ── Helper: parser CSV sederhana (koma / titik-koma, quoted RFC4180) ──

pub fn parse_csv_bytes(bytes: &[u8]) -> Vec<Vec<Data>> {
    let text_cow = String::from_utf8_lossy(bytes);
    let text = text_cow.trim_start_matches('\u{feff}');
    // Deteksi pemisah baris pertama: `;` vs `,`
    let first_line = text.lines().next().unwrap_or("");
    let delim = if first_line.matches(';').count() > first_line.matches(',').count() {
        ';'
    } else {
        ','
    };

    let mut rows = Vec::new();
    let mut cur_row: Vec<Data> = Vec::new();
    let mut cur_field = String::new();
    let mut in_quotes = false;
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        if in_quotes {
            if ch == '"' {
                if i + 1 < chars.len() && chars[i + 1] == '"' {
                    cur_field.push('"');
                    i += 2;
                    continue;
                } else {
                    in_quotes = false;
                }
            } else {
                cur_field.push(ch);
            }
        } else if ch == '"' && cur_field.is_empty() {
            in_quotes = true;
        } else if ch == delim {
            let trimmed = cur_field.trim().to_string();
            cur_row.push(if trimmed.is_empty() {
                Data::Empty
            } else {
                Data::String(trimmed)
            });
            cur_field.clear();
        } else if ch == '\r' || ch == '\n' {
            if ch == '\r' && i + 1 < chars.len() && chars[i + 1] == '\n' {
                i += 1;
            }
            let trimmed = cur_field.trim().to_string();
            cur_row.push(if trimmed.is_empty() {
                Data::Empty
            } else {
                Data::String(trimmed)
            });
            cur_field.clear();
            if cur_row.iter().any(|c| !matches!(c, Data::Empty)) {
                rows.push(cur_row);
            }
            cur_row = Vec::new();
        } else {
            cur_field.push(ch);
        }
        i += 1;
    }

    if !cur_field.is_empty() || !cur_row.is_empty() {
        let trimmed = cur_field.trim().to_string();
        cur_row.push(if trimmed.is_empty() {
            Data::Empty
        } else {
            Data::String(trimmed)
        });
        if cur_row.iter().any(|c| !matches!(c, Data::Empty)) {
            rows.push(cur_row);
        }
    }

    rows
}

// ── Struct record sebelum upsert ──────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmployeeRecord {
    pub source_key: String,
    pub nama_lengkap: String,
    pub nama_ternormalisasi: String,
    pub kategori: String,
    pub unit_kerja: String,
    pub fakultas: String,
    pub prodi: String,
    pub jabatan_fungsional: String,
    pub jabatan_struktural: String,
    pub nidn: Option<String>,
    pub email: Option<String>,
    pub is_active: bool,
    pub nidn_pinjam: bool,
    pub perlu_tinjauan: bool,
    pub catatan_status: String,
    pub sheet_sumber: String,
}

struct ColMap {
    no: usize,
    nama: usize,
    nidn: Option<usize>,
    jabfung: Option<usize>,
    jabstruk: Option<usize>,
    status: Option<usize>,
    note: Option<usize>,
    unit_kerja: Option<usize>,
    fakultas: Option<usize>,
    prodi: Option<usize>,
    email: Option<usize>,
    kategori: Option<usize>,
}

fn detect_columns(header_row: &[Data], prefer_exact_nama: bool) -> ColMap {
    let mut map = ColMap {
        no: 0,
        nama: 1,
        nidn: None,
        jabfung: None,
        jabstruk: None,
        status: None,
        note: None,
        unit_kerja: None,
        fakultas: None,
        prodi: None,
        email: None,
        kategori: None,
    };
    let mut exact_nama_found = false;
    for (i, cell) in header_row.iter().enumerate() {
        let h = match cell {
            Data::String(s) => s.trim().to_uppercase().replace('\n', " "),
            _ => continue,
        };
        let h = h.split_whitespace().collect::<Vec<_>>().join(" ");
        match h.as_str() {
            "NO" | "NO." => map.no = i,
            "NAMA" if prefer_exact_nama => {
                map.nama = i;
                exact_nama_found = true;
            }
            "NAMA_LENGKAP" | "NAMA LENGKAP" => {
                map.nama = i;
                exact_nama_found = true;
            }
            s if s.contains("NAMA")
                && !s.contains("PRODI")
                && !s.contains("FUNGSIONAL")
                && !s.contains("STRUKTURAL") =>
            {
                if !(prefer_exact_nama && exact_nama_found) {
                    map.nama = i;
                }
            }
            s if s.contains("NIDN") || s.contains("NIDK") || s == "NIP_ATAU_ID" || s == "NIP" => {
                map.nidn = Some(i)
            }
            s if s.contains("FUNGSIONAL")
                || s == "JBT. FUNGSIONAL"
                || s == "JABATAN FUNGSIONAL"
                || s == "JAB. FUNGSIONAL" =>
            {
                map.jabfung = Some(i)
            }
            s if s.contains("STRUKTURAL")
                || s == "JABATAN STRUKTURAL"
                || s == "JAB. STRUKTURAL"
                || s == "JABATAN" =>
            {
                map.jabstruk = Some(i)
            }
            s if s == "STATUS"
                || s == "STATUS_AKTIF"
                || s.contains("AKTIF")
                || s == "KET"
                || s == "KETERANGAN" =>
            {
                map.status = Some(i)
            }
            s if s == "NOTE" || s == "CATATAN" => map.note = Some(i),
            s if s == "FAKULTAS" => map.fakultas = Some(i),
            s if s.contains("UNIT_KERJA") || s.contains("UNIT KERJA") || s == "UNIT" => {
                map.unit_kerja = Some(i)
            }
            s if s.contains("PRODI") || s.contains("PROGRAM STUDI") || s == "JURUSAN" => {
                map.prodi = Some(i)
            }
            s if s == "EMAIL" || s == "E-MAIL" => map.email = Some(i),
            s if s == "KATEGORI" => map.kategori = Some(i),
            _ => {}
        }
    }
    map
}

fn find_header_row(rows: &[Vec<Data>]) -> Option<usize> {
    rows.iter().position(|row| {
        let has_nama = row
            .iter()
            .any(|c| matches!(c, Data::String(s) if s.to_uppercase().contains("NAMA")));
        let has_other = row.iter().any(|c| {
            matches!(c, Data::String(s) if {
                let u = s.to_uppercase();
                u.contains("FAKULTAS")
                    || u.contains("PRODI")
                    || u.contains("JURUSAN")
                    || u.contains("UNIT_KERJA")
                    || u.contains("UNIT KERJA")
                    || u == "UNIT"
                    || u == "JABATAN"
                    || u == "KATEGORI"
                    || u == "EMAIL"
                    || u.contains("NIDN")
            })
        });
        has_nama && has_other
    })
}

fn is_template_example_row(
    nama_norm: &str,
    nidn_opt: Option<&str>,
    email_opt: Option<&str>,
    unit_or_fak: &str,
) -> Option<&'static str> {
    if let Some(em) = email_opt {
        if em.eq_ignore_ascii_case("siti.rahayu@upitra.ac.id")
            || em.eq_ignore_ascii_case("budi.santoso@upitra.ac.id")
        {
            return Some("Menggunakan email contoh template lama (siti.rahayu@upitra.ac.id / budi.santoso@upitra.ac.id)");
        }
    }
    if nama_norm == "siti rahayu"
        && (nidn_opt == Some("19850101001") || unit_or_fak.eq_ignore_ascii_case("Biro Akademik"))
    {
        return Some("Baris identik dengan data contoh template lama ('Siti Rahayu, S.E.')");
    }
    if nama_norm == "budi santoso"
        && (nidn_opt == Some("19780202002") || unit_or_fak.eq_ignore_ascii_case("BAUK"))
    {
        return Some("Baris identik dengan data contoh template lama ('Drs. Budi Santoso')");
    }
    if nama_norm == "rina wati" && unit_or_fak.eq_ignore_ascii_case("Perpustakaan") {
        return Some("Baris identik dengan data contoh template lama ('Rina Wati, A.Md.')");
    }
    None
}

fn parse_dosen_sheet(
    sheet_name: &str,
    rows: &[Vec<Data>],
    default_kategori: &str,
    header_row_idx: usize,
    prefer_exact_nama: bool,
    report: &mut ImportReport,
) -> Vec<EmployeeRecord> {
    let mut results = Vec::new();
    let mut ff = ForwardFill::default();

    let col_map = if let Some(hr) = rows.get(header_row_idx) {
        detect_columns(hr, prefer_exact_nama)
    } else {
        return results;
    };

    for (row_idx, row) in rows.iter().enumerate() {
        if row_idx <= header_row_idx {
            continue;
        }

        let no_val = cell_str(row, col_map.no);
        let nama_raw = cell_str(row, col_map.nama);

        // Pada template tendik lama, hentikan bila mencapai baris petunjuk "--- Hapus baris contoh..."
        if nama_raw.starts_with("---") || nama_raw.to_lowercase().starts_with("status_aktif:") {
            break;
        }

        let fak_raw = col_map
            .fakultas
            .map(|fi| cell_str(row, fi))
            .unwrap_or_default();
        let unit_kerja_raw = col_map
            .unit_kerja
            .map(|ui| cell_str(row, ui))
            .unwrap_or_default();
        let prodi_raw = col_map
            .prodi
            .map(|pi| cell_str(row, pi))
            .unwrap_or_default();

        // Hentikan loop jika sudah melewati data dosen dan masuk ke tabel rekap/SUMMARY
        if !results.is_empty() {
            let hit_summary = fak_raw.eq_ignore_ascii_case("FAKULTAS")
                || prodi_raw.eq_ignore_ascii_case("PRODI")
                || no_val.eq_ignore_ascii_case("NO.")
                || no_val.eq_ignore_ascii_case("NO")
                || row
                    .iter()
                    .any(|c| matches!(c, Data::String(s) if s.to_uppercase().contains("SUMMARY")));
            if hit_summary {
                break;
            }
        }

        let row_kat_raw = col_map
            .kategori
            .map(|ki| cell_str(row, ki).to_lowercase())
            .filter(|k| matches!(k.as_str(), "dosen_tetap" | "dosen_tidak_tetap" | "tendik"));
        let row_kategori = row_kat_raw.as_deref().unwrap_or(default_kategori);

        // Forward-fill hanya untuk sheet dosen bawaan (merged cell); untuk tendik/CSV jangan forward-fill
        let (fak_val, prodi_val) = if row_kategori == "tendik" || sheet_name == "CSV" {
            (fak_raw, prodi_raw)
        } else {
            (
                ff.fill_fakultas(&fak_raw).to_string(),
                ff.fill_prodi(&prodi_raw).to_string(),
            )
        };

        if should_skip_row(&nama_raw, &no_val) {
            continue;
        }

        report.total_read += 1;

        if nama_raw.trim().is_empty() {
            report.skipped += 1;
            report.skipped_reasons.push(format!(
                "[{}] Baris {} dilewati: nama kosong",
                sheet_name,
                row_idx + 1
            ));
            continue;
        }

        let nidn_raw = col_map.nidn.map(|i| cell_str(row, i));
        let jabfung_raw = col_map
            .jabfung
            .map(|i| cell_str(row, i))
            .unwrap_or_default();
        let jabstruk_raw = col_map
            .jabstruk
            .map(|i| cell_str(row, i))
            .unwrap_or_default();
        let status_raw = col_map.status.map(|i| cell_str(row, i)).unwrap_or_default();
        let note_raw = col_map.note.map(|i| cell_str(row, i)).unwrap_or_default();
        let email_raw = col_map.email.map(|i| cell_str(row, i));

        let (mut unit_kerja, mut fakultas) = if row_kategori == "tendik" {
            let mut uk = if !unit_kerja_raw.trim().is_empty() {
                normalize_unit_kerja(&unit_kerja_raw)
            } else {
                String::new()
            };
            let mut fk = String::new();
            // Jika hanya ada kolom unit_kerja_atau_fakultas (fakultas header tidak ada) dan isinya jelas Fakultas:
            if col_map.fakultas.is_none()
                && !unit_kerja_raw.trim().is_empty()
                && is_fakultas_name(&unit_kerja_raw)
            {
                fk = normalize_fakultas(&unit_kerja_raw);
                uk = String::new();
            } else if !fak_val.trim().is_empty() {
                if is_fakultas_name(&fak_val) {
                    fk = normalize_fakultas(&fak_val);
                } else if uk.is_empty() {
                    // Kolom fakultas diisi nama biro/unit bukan fakultas -> pindahkan ke unit_kerja
                    uk = normalize_unit_kerja(&fak_val);
                }
            }
            (uk, fk)
        } else {
            let fk = if fak_val.trim().is_empty() {
                String::new()
            } else {
                normalize_fakultas(&fak_val)
            };
            let uk = if unit_kerja_raw.trim().is_empty() {
                String::new()
            } else {
                normalize_unit_kerja(&unit_kerja_raw)
            };
            (uk, fk)
        };

        let prodi = if prodi_val.trim().is_empty() {
            String::new()
        } else {
            normalize_prodi(&prodi_val)
        };
        let jabfung = clean_jabatan_fungsional(&jabfung_raw);
        let jabstruk = jabstruk_raw.trim().replace('\n', " ").trim().to_string();
        let nama_clean = nama_raw.trim().replace('\n', " ");
        let nama_norm = normalize_person_name(&nama_clean);

        let nidn_clean = nidn_raw
            .as_deref()
            .map(|n| n.trim().trim_start_matches('\'').replace([' ', '-'], ""))
            .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_alphanumeric()));

        let email_raw_trimmed = email_raw
            .as_deref()
            .map(|e| e.trim().to_lowercase())
            .filter(|e| !e.is_empty());

        let check_unit = if !unit_kerja.is_empty() {
            unit_kerja.as_str()
        } else {
            fakultas.as_str()
        };
        if let Some(rej_msg) = is_template_example_row(
            &nama_norm,
            nidn_clean.as_deref(),
            email_raw_trimmed.as_deref(),
            check_unit,
        ) {
            let full_reason = format!(
                "Baris {} [{}]: {} (hapus baris contoh template lama atau isi data pegawai asli).",
                row_idx + 1,
                sheet_name,
                rej_msg
            );
            report.skipped += 1;
            report.skipped_reasons.push(full_reason.clone());
            report.rejected_rows.push(RejectedRow {
                row_no: row_idx + 1,
                sheet: sheet_name.to_string(),
                nama_lengkap: nama_clean,
                email: email_raw_trimmed,
                reason: full_reason,
            });
            continue;
        }

        let email_clean = email_raw_trimmed.filter(|e| is_valid_email(e));

        let ev = evaluate_status(&status_raw, &note_raw);
        let key_unit = if !prodi.is_empty() {
            &prodi
        } else if !unit_kerja.is_empty() {
            &unit_kerja
        } else {
            &fakultas
        };
        let source_key = make_source_key(nidn_clean.as_deref(), &nama_clean, key_unit);

        let eff_kategori = if ev.is_pinjam_nidn {
            "dosen_tidak_tetap".to_string()
        } else {
            row_kategori.to_string()
        };

        let mut perlu_tinjauan = ev.perlu_tinjauan;
        let mut catatan_status = ev.catatan_status;
        if fakultas.eq_ignore_ascii_case("Fakultas Vokasi") {
            fakultas = "Fakultas Vokasi".to_string();
            perlu_tinjauan = true;
            catatan_status = append_catatan(
                &catatan_status,
                "fakultas Vokasi vs prodi - konfirmasi kepegawaian",
            );
        }

        let _ = (&mut unit_kerja, &mut fakultas);

        results.push(EmployeeRecord {
            source_key,
            nama_lengkap: nama_clean,
            nama_ternormalisasi: nama_norm,
            kategori: eff_kategori,
            unit_kerja,
            fakultas,
            prodi,
            jabatan_fungsional: jabfung,
            jabatan_struktural: jabstruk,
            nidn: nidn_clean,
            email: email_clean,
            is_active: ev.is_active,
            nidn_pinjam: ev.is_pinjam_nidn,
            perlu_tinjauan,
            catatan_status,
            sheet_sumber: sheet_name.to_string(),
        });
    }

    results
}

/// Baca sheet "Data Peminjaman NIDN & Proses P" untuk mendapat daftar dosen peminjam NIDN.
fn parse_pinjam_nidn_sheet(rows: &[Vec<Data>]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut in_pinjam_table = false;

    for row in rows {
        let col0 = cell_str(row, 0);
        let col1 = cell_str(row, 1);
        let col2 = cell_str(row, 2);
        let col3 = cell_str(row, 3);
        let col4 = cell_str(row, 4);

        let col1_upper = col1.to_uppercase();
        if col1_upper.contains("NIDN YANG DIPINJAM") {
            in_pinjam_table = true;
            continue;
        }
        if col1_upper.contains("NYANTHOL") || col1_upper.contains("PDDIKTI") {
            break;
        }
        if !in_pinjam_table || col1.trim().is_empty() || col0.eq_ignore_ascii_case("NO") {
            continue;
        }

        let norm = normalize_person_name(&col1);
        if norm.is_empty() {
            continue;
        }

        let mut notes = Vec::new();
        if !col2.is_empty() {
            notes.push(col2);
        }
        if !col3.is_empty() {
            notes.push(col3);
        }
        if !col4.is_empty() {
            notes.push(col4);
        }
        map.insert(norm, notes.join(" — "));
    }

    map
}

fn append_catatan(existing: &str, addition: &str) -> String {
    let a = existing.trim();
    let b = addition.trim();
    if b.is_empty() {
        return a.to_string();
    }
    if a.is_empty() {
        return b.to_string();
    }
    if a.to_lowercase().contains(&b.to_lowercase()) {
        return a.to_string();
    }
    format!("{} | {}", a, b)
}

/// Aturan Penggabungan Orang:
/// Gabungkan jika `nama_ternormalisasi` sama DAN (`NIDN` sama ATAU `prodi` ternormalisasi sama).
/// Fakultas tidak dijadikan syarat penggabungan agar salah tulis fakultas di DTT tetap tergabung.
fn should_auto_merge(a: &EmployeeRecord, b: &EmployeeRecord) -> bool {
    if a.nama_ternormalisasi.is_empty() || a.nama_ternormalisasi != b.nama_ternormalisasi {
        return false;
    }
    let same_nidn =
        matches!((&a.nidn, &b.nidn), (Some(na), Some(nb)) if !na.is_empty() && na == nb);
    let same_prodi =
        !a.prodi.is_empty() && !b.prodi.is_empty() && a.prodi.eq_ignore_ascii_case(&b.prodi);
    same_nidn || same_prodi
}

fn merge_into(target: &mut EmployeeRecord, incoming: &EmployeeRecord, sheet_name: &str) {
    // Pertahankan NIDN jika salah satu punya
    if target.nidn.is_none() && incoming.nidn.is_some() {
        target.nidn = incoming.nidn.clone();
        target.source_key = incoming.source_key.clone();
    }
    if incoming.nidn_pinjam {
        target.nidn_pinjam = true;
        target.kategori = "dosen_tidak_tetap".to_string();
    }
    if !incoming.is_active {
        target.is_active = false;
        target.perlu_tinjauan = true;
    }
    if incoming.perlu_tinjauan {
        target.perlu_tinjauan = true;
    }

    // Cek konsistensi fakultas berdasarkan sumber utama + pemetaan resmi prodi -> fakultas
    if !incoming.fakultas.is_empty()
        && !target.fakultas.is_empty()
        && !incoming.fakultas.eq_ignore_ascii_case(&target.fakultas)
    {
        let resmi = canonical_fakultas_for_prodi(&target.prodi)
            .map(|f| format!(" (resmi prodi: '{}')", f))
            .unwrap_or_default();
        let conflict_note = format!(
            "Konflik fakultas di sheet {}: tertulis '{}' vs dipertahankan '{}'{}",
            sheet_name, incoming.fakultas, target.fakultas, resmi
        );
        target.perlu_tinjauan = true;
        target.catatan_status = append_catatan(&target.catatan_status, &conflict_note);
    } else if let Some(resmi_fak) = canonical_fakultas_for_prodi(&target.prodi) {
        if !target.fakultas.is_empty()
            && !target.fakultas.eq_ignore_ascii_case(resmi_fak)
            && !target.fakultas.eq_ignore_ascii_case("Fakultas Vokasi")
        {
            let warn = format!(
                "Fakultas '{}' tidak sesuai pemetaan resmi prodi '{}' ('{}')",
                target.fakultas, target.prodi, resmi_fak
            );
            target.perlu_tinjauan = true;
            target.catatan_status = append_catatan(&target.catatan_status, &warn);
        }
    }

    if !incoming.catatan_status.is_empty() {
        if target.catatan_status.eq_ignore_ascii_case("FT") {
            target.catatan_status = incoming.catatan_status.clone();
        } else {
            target.catatan_status =
                append_catatan(&target.catatan_status, &incoming.catatan_status);
        }
    }
    if target.jabatan_fungsional.is_empty() && !incoming.jabatan_fungsional.is_empty() {
        target.jabatan_fungsional = incoming.jabatan_fungsional.clone();
    }
    if target.jabatan_struktural.is_empty() && !incoming.jabatan_struktural.is_empty() {
        target.jabatan_struktural = incoming.jabatan_struktural.clone();
    }
    if target.unit_kerja.is_empty() && !incoming.unit_kerja.is_empty() {
        target.unit_kerja = incoming.unit_kerja.clone();
    }
    if target.email.is_none() && incoming.email.is_some() {
        target.email = incoming.email.clone();
    }
}

/// Pastikan source_key unik secara deterministik bila dua orang kembar beda prodi & NIDN tidak digabung.
fn disambiguate_source_key(rec: &mut EmployeeRecord, used_keys: &HashSet<String>) {
    if !used_keys.contains(&rec.source_key) {
        return;
    }
    let unit_raw = if !rec.unit_kerja.is_empty() {
        &rec.unit_kerja
    } else {
        &rec.fakultas
    };
    let fak_slug = make_source_key(None, unit_raw, "");
    let fak_part = fak_slug.trim_end_matches('|');
    let candidate = if !fak_part.is_empty() {
        format!("{}|{}", rec.source_key, fak_part)
    } else {
        format!("{}|2", rec.source_key)
    };
    if !used_keys.contains(&candidate) {
        rec.source_key = candidate;
        return;
    }
    let mut n = 2usize;
    loop {
        let next = format!("{}|{}", rec.source_key, n);
        if !used_keys.contains(&next) {
            rec.source_key = next;
            return;
        }
        n += 1;
    }
}

fn push_or_merge_record(
    mut rec: EmployeeRecord,
    sheet_name: &str,
    allow_merge: bool,
    records: &mut Vec<EmployeeRecord>,
    indices_by_norm: &mut HashMap<String, Vec<usize>>,
    used_keys: &mut HashSet<String>,
    report: &mut ImportReport,
) {
    if let Some(candidates) = indices_by_norm.get(&rec.nama_ternormalisasi).cloned() {
        if allow_merge {
            if let Some(&match_idx) = candidates
                .iter()
                .find(|&&ci| should_auto_merge(&records[ci], &rec))
            {
                let target = &mut records[match_idx];
                let old_key = target.source_key.clone();
                merge_into(target, &rec, sheet_name);
                if target.source_key != old_key {
                    used_keys.remove(&old_key);
                    used_keys.insert(target.source_key.clone());
                }
                report.merged_count += 1;
                report.merged_records.push(MergedInfo {
                    nama: target.nama_lengkap.clone(),
                    source_key: target.source_key.clone(),
                    info: format!(
                        "Digabung dari sheet {} (prodi: '{}', catatan: '{}')",
                        sheet_name, rec.prodi, rec.catatan_status
                    ),
                });
                return;
            }
        }

        // Nama sama tetapi prodi DAN NIDN berbeda:
        // JANGAN digabung dan JANGAN gagal -> simpan keduanya dengan 'nama kembar - cek manual'
        for &ci in &candidates {
            records[ci].perlu_tinjauan = true;
            records[ci].catatan_status =
                append_catatan(&records[ci].catatan_status, "nama kembar - cek manual");
            report.similar_names.push(SimilarNameRow {
                nama_a: records[ci].nama_lengkap.clone(),
                nama_b: rec.nama_lengkap.clone(),
                note: format!(
                    "nama kembar - cek manual ({} / {} vs {} / {})",
                    records[ci].fakultas, records[ci].prodi, rec.fakultas, rec.prodi
                ),
            });
        }
        rec.perlu_tinjauan = true;
        rec.catatan_status = append_catatan(&rec.catatan_status, "nama kembar - cek manual");
    }

    disambiguate_source_key(&mut rec, used_keys);
    let idx = records.len();
    used_keys.insert(rec.source_key.clone());
    indices_by_norm
        .entry(rec.nama_ternormalisasi.clone())
        .or_default()
        .push(idx);
    records.push(rec);
}

// ══════════════════════════════════════════════════════════════════
// Fungsi pembacaan utama: mendukung XLSX (multi-sheet & generik) & CSV
// ══════════════════════════════════════════════════════════════════

pub fn read_excel(path: &Path) -> Result<(Vec<EmployeeRecord>, ImportReport), String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    if ext == "csv" {
        let bytes = std::fs::read(path).map_err(|e| format!("Gagal membaca file CSV: {e}"))?;
        let rows = parse_csv_bytes(&bytes);
        let mut report = ImportReport::default();
        let mut records: Vec<EmployeeRecord> = Vec::new();
        let mut indices_by_norm: HashMap<String, Vec<usize>> = HashMap::new();
        let mut used_keys: HashSet<String> = HashSet::new();

        if let Some(header_idx) = find_header_row(&rows) {
            let parsed = parse_dosen_sheet("CSV", &rows, "tendik", header_idx, true, &mut report);
            for rec in parsed {
                push_or_merge_record(
                    rec,
                    "CSV",
                    true,
                    &mut records,
                    &mut indices_by_norm,
                    &mut used_keys,
                    &mut report,
                );
            }
        }
        finalize_report_lists(&records, &mut report);
        return Ok((records, report));
    }

    let mut workbook: Xlsx<_> =
        open_workbook(path).map_err(|e| format!("Gagal membuka file Excel: {e}"))?;

    let sheet_names: Vec<String> = workbook.sheet_names().to_vec();
    let mut report = ImportReport::default();

    let mut records: Vec<EmployeeRecord> = Vec::new();
    let mut indices_by_norm: HashMap<String, Vec<usize>> = HashMap::new();
    let mut used_keys: HashSet<String> = HashSet::new();

    let has_known_sheets = sheet_names.iter().any(|s| {
        matches!(
            s.as_str(),
            SHEET_DOSEN_2026 | SHEET_DOSEN_LAMA | SHEET_DTT | SHEET_TENDIK
        )
    });

    // 0. Petunjuk peminjaman NIDN
    let pinjam_nidn_map: HashMap<String, String> =
        if sheet_names.iter().any(|s| s == SHEET_PINJAM_NIDN) {
            match workbook.worksheet_range(SHEET_PINJAM_NIDN) {
                Ok(range) => {
                    let rows: Vec<Vec<Data>> = range.rows().map(|r| r.to_vec()).collect();
                    parse_pinjam_nidn_sheet(&rows)
                }
                Err(_) => HashMap::new(),
            }
        } else {
            HashMap::new()
        };

    // 1. Sheet "Data Dosen 2026" (sumber utama)
    if sheet_names.iter().any(|s| s == SHEET_DOSEN_2026) {
        if let Ok(range) = workbook.worksheet_range(SHEET_DOSEN_2026) {
            let rows: Vec<Vec<Data>> = range.rows().map(|r| r.to_vec()).collect();
            let header_idx = find_header_row(&rows).unwrap_or(0);
            let parsed = parse_dosen_sheet(
                SHEET_DOSEN_2026,
                &rows,
                "dosen_tetap",
                header_idx,
                false,
                &mut report,
            );
            for mut rec in parsed {
                if let Some(pinjam_note) = pinjam_nidn_map.get(&rec.nama_ternormalisasi) {
                    rec.nidn_pinjam = true;
                    rec.kategori = "dosen_tidak_tetap".to_string();
                    rec.perlu_tinjauan = true;
                    if rec.catatan_status.is_empty() {
                        rec.catatan_status = format!("Pinjam NIDN ({})", pinjam_note);
                    }
                }
                push_or_merge_record(
                    rec,
                    SHEET_DOSEN_2026,
                    true,
                    &mut records,
                    &mut indices_by_norm,
                    &mut used_keys,
                    &mut report,
                );
            }
        }
    }

    // 2. Sheet "Data Dosen" → hanya melengkapi yang belum ada (mis. Vokasi)
    if sheet_names.iter().any(|s| s == SHEET_DOSEN_LAMA) {
        if let Ok(range) = workbook.worksheet_range(SHEET_DOSEN_LAMA) {
            let rows: Vec<Vec<Data>> = range.rows().map(|r| r.to_vec()).collect();
            let header_idx = find_header_row(&rows).unwrap_or(1);
            let parsed = parse_dosen_sheet(
                SHEET_DOSEN_LAMA,
                &rows,
                "dosen_tetap",
                header_idx,
                false,
                &mut report,
            );
            for mut rec in parsed {
                let already_in_2026 = used_keys.contains(&rec.source_key)
                    || indices_by_norm
                        .get(&rec.nama_ternormalisasi)
                        .map(|cands| {
                            cands
                                .iter()
                                .any(|&ci| should_auto_merge(&records[ci], &rec))
                        })
                        .unwrap_or(false);

                if already_in_2026 {
                    report.skipped += 1;
                    report.skipped_reasons.push(format!(
                        "[Data Dosen] '{}' sudah ada di sheet 2026, dilewati",
                        rec.nama_lengkap
                    ));
                } else {
                    if let Some(pinjam_note) = pinjam_nidn_map.get(&rec.nama_ternormalisasi) {
                        rec.nidn_pinjam = true;
                        rec.kategori = "dosen_tidak_tetap".to_string();
                        rec.perlu_tinjauan = true;
                        rec.catatan_status = append_catatan(&rec.catatan_status, pinjam_note);
                    }
                    push_or_merge_record(
                        rec,
                        SHEET_DOSEN_LAMA,
                        true,
                        &mut records,
                        &mut indices_by_norm,
                        &mut used_keys,
                        &mut report,
                    );
                }
            }
        }
    }

    // 3. Sheet "DTT" (HANYA tabel kanan: kolom "Nama", Fakultas, Prodi, Status, Jabatan Fungsional, Note).
    //    Tabel kiri (29 pengampu "Nama Dosen" smt 2024/2025) TIDAK DIIMPOR sesuai Catatan 1.
    if sheet_names.iter().any(|s| s == SHEET_DTT) {
        if let Ok(range) = workbook.worksheet_range(SHEET_DTT) {
            let rows: Vec<Vec<Data>> = range.rows().map(|r| r.to_vec()).collect();
            let header_idx = find_header_row(&rows).unwrap_or(0);
            let parsed = parse_dosen_sheet(
                SHEET_DTT,
                &rows,
                "dosen_tidak_tetap",
                header_idx,
                true,
                &mut report,
            );
            for mut rec in parsed {
                if let Some(pinjam_note) = pinjam_nidn_map.get(&rec.nama_ternormalisasi) {
                    rec.nidn_pinjam = true;
                    rec.kategori = "dosen_tidak_tetap".to_string();
                    rec.perlu_tinjauan = true;
                    if rec.catatan_status.is_empty() {
                        rec.catatan_status = pinjam_note.clone();
                    }
                }
                push_or_merge_record(
                    rec,
                    SHEET_DTT,
                    true,
                    &mut records,
                    &mut indices_by_norm,
                    &mut used_keys,
                    &mut report,
                );
            }
        }
    }

    // 4. Sheet "Data Tendik" (template upload tendik) atau fallback sheet pertama untuk upload generik
    if sheet_names.iter().any(|s| s == SHEET_TENDIK) {
        if let Ok(range) = workbook.worksheet_range(SHEET_TENDIK) {
            let rows: Vec<Vec<Data>> = range.rows().map(|r| r.to_vec()).collect();
            let header_idx = find_header_row(&rows).unwrap_or(0);
            let parsed =
                parse_dosen_sheet(SHEET_TENDIK, &rows, "tendik", header_idx, true, &mut report);
            for rec in parsed {
                push_or_merge_record(
                    rec,
                    SHEET_TENDIK,
                    true,
                    &mut records,
                    &mut indices_by_norm,
                    &mut used_keys,
                    &mut report,
                );
            }
        }
    } else if !has_known_sheets {
        if let Some(first_sheet) = sheet_names.iter().find(|s| !skip_sheet(s)) {
            if let Ok(range) = workbook.worksheet_range(first_sheet) {
                let rows: Vec<Vec<Data>> = range.rows().map(|r| r.to_vec()).collect();
                let header_idx = find_header_row(&rows).unwrap_or(0);
                let parsed =
                    parse_dosen_sheet(first_sheet, &rows, "tendik", header_idx, true, &mut report);
                for rec in parsed {
                    push_or_merge_record(
                        rec,
                        first_sheet,
                        true,
                        &mut records,
                        &mut indices_by_norm,
                        &mut used_keys,
                        &mut report,
                    );
                }
            }
        }
    }

    for name in &sheet_names {
        if skip_sheet(name)
            && name != SHEET_DOSEN_2026
            && name != SHEET_DOSEN_LAMA
            && name != SHEET_DTT
            && name != SHEET_PINJAM_NIDN
            && name != SHEET_TENDIK
        {
            eprintln!("Sheet '{}' dilewati (blacklist).", name);
        }
    }

    finalize_report_lists(&records, &mut report);
    Ok((records, report))
}

fn finalize_report_lists(records: &[EmployeeRecord], report: &mut ImportReport) {
    for rec in records {
        if rec.perlu_tinjauan || rec.nidn_pinjam {
            report.review_rows.push(ReviewRow {
                nama: rec.nama_lengkap.clone(),
                source_key: rec.source_key.clone(),
                is_active: rec.is_active,
                nidn_pinjam: rec.nidn_pinjam,
                catatan_status: rec.catatan_status.clone(),
            });
        }
        if rec.fakultas.eq_ignore_ascii_case("Fakultas Vokasi") {
            report.vokasi_records.push(VokasiInfo {
                nama: rec.nama_lengkap.clone(),
                prodi: rec.prodi.clone(),
                sheet_sumber: rec.sheet_sumber.clone(),
            });
        }
    }
}

// ══════════════════════════════════════════════════════════════════
// Preview Import Tanpa Menyimpan (Read-Only)
// ══════════════════════════════════════════════════════════════════

pub async fn preview_import(pool: &PgPool, path: &Path) -> Result<PreviewReport, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("xlsx")
        .to_lowercase();
    let (records, rep) = read_excel(path)?;

    let existing_rows =
        sqlx::query("SELECT source_key, nama_ternormalisasi, nidn, prodi FROM employees")
            .fetch_all(pool)
            .await
            .map_err(|e| format!("Gagal membaca data pegawai saat ini: {e}"))?;

    let mut existing_keys: HashSet<String> = HashSet::new();
    let mut existing_by_norm: HashMap<String, Vec<(Option<String>, String)>> = HashMap::new();
    for r in existing_rows {
        let sk: String = r.get("source_key");
        let norm: String = r.get("nama_ternormalisasi");
        let nidn: Option<String> = r.get("nidn");
        let prodi: String = r.get("prodi");
        existing_keys.insert(sk);
        existing_by_norm
            .entry(norm)
            .or_default()
            .push((nidn, prodi));
    }

    let mut preview_rows = Vec::with_capacity(records.len() + rep.rejected_rows.len());
    let mut will_insert = 0usize;
    let mut will_update = 0usize;
    let mut will_merge = 0usize;
    let mut error_count = 0usize;
    let mut warning_count = 0usize;
    let mut per_kategori: HashMap<String, usize> = HashMap::new();
    let mut per_fakultas: HashMap<String, usize> = HashMap::new();
    let mut per_unit_kerja: HashMap<String, usize> = HashMap::new();

    for (idx, rec) in records.iter().enumerate() {
        let mut errors = Vec::new();
        let mut warnings = Vec::new();

        if rec.nama_lengkap.trim().is_empty() {
            errors.push("Nama lengkap wajib diisi".to_string());
        }
        if !matches!(
            rec.kategori.as_str(),
            "dosen_tetap" | "dosen_tidak_tetap" | "tendik"
        ) {
            errors.push(format!("Kategori tidak valid: '{}'", rec.kategori));
        }

        if rec.perlu_tinjauan {
            warnings.push(format!("Perlu tinjauan: {}", rec.catatan_status));
        }
        if rec.nidn_pinjam {
            warnings.push("Ditandai pinjam NIDN (sementara dosen_tidak_tetap)".to_string());
        }
        if !rec.is_active {
            warnings.push("Status nonaktif".to_string());
        }

        let action = if !errors.is_empty() {
            error_count += 1;
            "error"
        } else if existing_keys.contains(&rec.source_key) {
            will_update += 1;
            "update"
        } else if existing_by_norm
            .get(&rec.nama_ternormalisasi)
            .map(|list| {
                list.iter().any(|(nidn_opt, prodi_str)| {
                    let same_nidn = matches!((nidn_opt, &rec.nidn), (Some(a), Some(b)) if !a.is_empty() && a == b);
                    let same_prodi = !prodi_str.is_empty()
                        && !rec.prodi.is_empty()
                        && prodi_str.eq_ignore_ascii_case(&rec.prodi);
                    same_nidn || same_prodi
                })
            })
            .unwrap_or(false)
        {
            will_merge += 1;
            "merge_db"
        } else {
            will_insert += 1;
            "insert"
        };

        if !warnings.is_empty() {
            warning_count += 1;
        }
        if errors.is_empty() {
            *per_kategori.entry(rec.kategori.clone()).or_insert(0) += 1;
            if !rec.fakultas.is_empty() {
                *per_fakultas.entry(rec.fakultas.clone()).or_insert(0) += 1;
            }
            if !rec.unit_kerja.is_empty() {
                *per_unit_kerja.entry(rec.unit_kerja.clone()).or_insert(0) += 1;
            }
        }

        preview_rows.push(PreviewRow {
            row_no: idx + 1,
            source_key: rec.source_key.clone(),
            nama_lengkap: rec.nama_lengkap.clone(),
            kategori: rec.kategori.clone(),
            unit_kerja: rec.unit_kerja.clone(),
            fakultas: rec.fakultas.clone(),
            prodi: rec.prodi.clone(),
            jabatan_fungsional: rec.jabatan_fungsional.clone(),
            nidn: rec.nidn.clone(),
            email: rec.email.clone(),
            is_active: rec.is_active,
            nidn_pinjam: rec.nidn_pinjam,
            perlu_tinjauan: rec.perlu_tinjauan,
            catatan_status: rec.catatan_status.clone(),
            action: action.to_string(),
            errors,
            warnings,
        });
    }

    for rej in &rep.rejected_rows {
        error_count += 1;
        preview_rows.push(PreviewRow {
            row_no: rej.row_no,
            source_key: String::new(),
            nama_lengkap: rej.nama_lengkap.clone(),
            kategori: "tendik".to_string(),
            unit_kerja: String::new(),
            fakultas: String::new(),
            prodi: String::new(),
            jabatan_fungsional: String::new(),
            nidn: None,
            email: rej.email.clone(),
            is_active: false,
            nidn_pinjam: false,
            perlu_tinjauan: false,
            catatan_status: String::new(),
            action: "error".to_string(),
            errors: vec![rej.reason.clone()],
            warnings: vec![],
        });
    }

    Ok(PreviewReport {
        format: ext,
        summary: PreviewSummary {
            total_read: rep.total_read,
            valid_count: records.len().saturating_sub(
                preview_rows
                    .iter()
                    .take(records.len())
                    .filter(|r| r.action == "error")
                    .count(),
            ),
            will_insert,
            will_update,
            will_merge,
            merged_in_file: rep.merged_count,
            skipped: rep.skipped,
            error_count,
            warning_count,
            per_kategori,
            per_fakultas,
            per_unit_kerja,
        },
        rows: preview_rows,
        merged_records: rep.merged_records,
        skipped_reasons: rep.skipped_reasons,
    })
}

// ══════════════════════════════════════════════════════════════════
// Update Email Massal dari Excel / CSV
// ══════════════════════════════════════════════════════════════════

pub async fn import_emails_from_file(
    pool: &PgPool,
    path: &Path,
) -> Result<EmailImportReport, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    let rows: Vec<Vec<Data>> = if ext == "csv" {
        let bytes = std::fs::read(path).map_err(|e| format!("Gagal membaca file CSV: {e}"))?;
        parse_csv_bytes(&bytes)
    } else {
        let mut wb: Xlsx<_> =
            open_workbook(path).map_err(|e| format!("Gagal membuka file Excel: {e}"))?;
        let first_sheet = wb
            .sheet_names()
            .first()
            .cloned()
            .ok_or_else(|| "File Excel tidak memiliki sheet".to_string())?;
        let range = wb
            .worksheet_range(&first_sheet)
            .map_err(|e| format!("Gagal membaca sheet Excel: {e}"))?;
        range.rows().map(|r| r.to_vec()).collect()
    };

    // Cari baris header (mengandung EMAIL dan salah satu dari NIDN / NAMA)
    let header_idx = rows
        .iter()
        .position(|row| {
            let has_email = row
                .iter()
                .any(|c| matches!(c, Data::String(s) if s.to_uppercase().contains("EMAIL") || s.to_uppercase().contains("E-MAIL")));
            let has_id = row.iter().any(|c| {
                matches!(c, Data::String(s) if {
                    let u = s.to_uppercase();
                    u.contains("NIDN") || u.contains("NAMA") || u.contains("NIP")
                })
            });
            has_email && has_id
        })
        .ok_or_else(|| {
            "Header wajib tidak ditemukan. File harus memiliki kolom 'email' dan kolom 'nidn' atau 'nama_lengkap'.".to_string()
        })?;

    let header_row = &rows[header_idx];
    let mut nidn_col: Option<usize> = None;
    let mut nama_col: Option<usize> = None;
    let mut email_col: Option<usize> = None;

    for (i, c) in header_row.iter().enumerate() {
        let h = match c {
            Data::String(s) => s.trim().to_uppercase(),
            _ => continue,
        };
        if h == "EMAIL" || h == "E-MAIL" {
            email_col = Some(i);
        } else if h.contains("NIDN") || h.contains("NIDK") || h == "NIP" || h == "NIP_ATAU_ID" {
            nidn_col = Some(i);
        } else if h.contains("NAMA") {
            nama_col = Some(i);
        }
    }

    let email_idx = email_col.ok_or_else(|| "Kolom 'email' tidak ditemukan.".to_string())?;
    if nidn_col.is_none() && nama_col.is_none() {
        return Err("Kolom identitas ('nidn' atau 'nama_lengkap') tidak ditemukan.".to_string());
    }

    // Muat data pegawai yang ada di DB
    let db_rows =
        sqlx::query("SELECT id, nama_lengkap, nama_ternormalisasi, nidn, email FROM employees")
            .fetch_all(pool)
            .await
            .map_err(|e| format!("Gagal memuat data pegawai: {e}"))?;

    struct DbEmp {
        id: i64,
        nama_lengkap: String,
        nama_norm: String,
        nidn: Option<String>,
        email: Option<String>,
    }

    let db_emps: Vec<DbEmp> = db_rows
        .into_iter()
        .map(|r| DbEmp {
            id: r.get("id"),
            nama_lengkap: r.get("nama_lengkap"),
            nama_norm: r.get("nama_ternormalisasi"),
            nidn: r.get("nidn"),
            email: r.get("email"),
        })
        .collect();

    // Cek email yang sudah dipakai oleh pegawai di DB: email_lower -> vec<emp_id>
    let mut db_email_owners: HashMap<String, i64> = HashMap::new();
    for e in &db_emps {
        if let Some(ref em) = e.email {
            let clean = em.trim().to_lowercase();
            if !clean.is_empty() {
                db_email_owners.insert(clean, e.id);
            }
        }
    }

    // Hitung frekuensi email di dalam file untuk menolak duplikat per baris
    let mut email_counts_in_file: HashMap<String, usize> = HashMap::new();
    for row in rows.iter().skip(header_idx + 1) {
        let raw_em = cell_str(row, email_idx).to_lowercase();
        if !raw_em.is_empty() {
            *email_counts_in_file.entry(raw_em).or_insert(0) += 1;
        }
    }

    let mut report = EmailImportReport::default();

    for (offset, row) in rows.iter().skip(header_idx + 1).enumerate() {
        let row_no = header_idx + 2 + offset;
        let raw_nidn = nidn_col
            .map(|c| {
                cell_str(row, c)
                    .trim()
                    .trim_start_matches('\'')
                    .replace([' ', '-'], "")
            })
            .filter(|s| !s.is_empty());
        let raw_nama = nama_col
            .map(|c| cell_str(row, c).trim().to_string())
            .filter(|s| !s.is_empty());
        let raw_email = cell_str(row, email_idx).trim().to_lowercase();

        if raw_nidn.is_none() && raw_nama.is_none() && raw_email.is_empty() {
            continue;
        }
        report.total_rows += 1;

        let identifier = raw_nidn
            .as_deref()
            .or(raw_nama.as_deref())
            .unwrap_or("")
            .to_string();

        if raw_email.is_empty() || !is_valid_email(&raw_email) {
            report.error_count += 1;
            report.results.push(EmailRowResult {
                row_no,
                identifier,
                email: raw_email,
                status: "error".to_string(),
                employee_id: None,
                nama_lengkap: None,
                message: "Format email tidak valid".to_string(),
            });
            continue;
        }

        if email_counts_in_file.get(&raw_email).copied().unwrap_or(0) > 1 {
            report.duplicate_count += 1;
            report.results.push(EmailRowResult {
                row_no,
                identifier,
                email: raw_email,
                status: "duplicate".to_string(),
                employee_id: None,
                nama_lengkap: None,
                message: "Email duplikat muncul lebih dari satu kali di dalam file".to_string(),
            });
            continue;
        }

        // Cocokkan target pegawai (prioritas NIDN exact, lalu nama exact, lalu nama ternormalisasi)
        let matches: Vec<&DbEmp> = if let Some(ref n) = raw_nidn {
            let by_nidn: Vec<&DbEmp> = db_emps
                .iter()
                .filter(|e| e.nidn.as_deref() == Some(n.as_str()))
                .collect();
            if !by_nidn.is_empty() {
                by_nidn
            } else if let Some(ref nm) = raw_nama {
                let by_exact: Vec<&DbEmp> = db_emps
                    .iter()
                    .filter(|e| e.nama_lengkap.eq_ignore_ascii_case(nm))
                    .collect();
                if !by_exact.is_empty() {
                    by_exact
                } else {
                    let norm_q = normalize_person_name(nm);
                    db_emps
                        .iter()
                        .filter(|e| !norm_q.is_empty() && e.nama_norm == norm_q)
                        .collect()
                }
            } else {
                Vec::new()
            }
        } else if let Some(ref nm) = raw_nama {
            let by_exact: Vec<&DbEmp> = db_emps
                .iter()
                .filter(|e| e.nama_lengkap.eq_ignore_ascii_case(nm))
                .collect();
            if !by_exact.is_empty() {
                by_exact
            } else {
                let norm_q = normalize_person_name(nm);
                db_emps
                    .iter()
                    .filter(|e| !norm_q.is_empty() && e.nama_norm == norm_q)
                    .collect()
            }
        } else {
            Vec::new()
        };

        if matches.is_empty() {
            report.error_count += 1;
            report.results.push(EmailRowResult {
                row_no,
                identifier,
                email: raw_email,
                status: "error".to_string(),
                employee_id: None,
                nama_lengkap: None,
                message: "Pegawai tidak ditemukan di database".to_string(),
            });
            continue;
        }

        if matches.len() > 1 {
            report.ambiguous_count += 1;
            report.results.push(EmailRowResult {
                row_no,
                identifier,
                email: raw_email,
                status: "ambiguous".to_string(),
                employee_id: None,
                nama_lengkap: None,
                message: format!(
                    "Baris ambigu: cocok dengan {} pegawai sekaligus — tidak ditebak otomatis (gunakan NIDN)",
                    matches.len()
                ),
            });
            continue;
        }

        let target = matches[0];

        if let Some(&owner_id) = db_email_owners.get(&raw_email) {
            if owner_id != target.id {
                report.duplicate_count += 1;
                report.results.push(EmailRowResult {
                    row_no,
                    identifier,
                    email: raw_email,
                    status: "duplicate".to_string(),
                    employee_id: Some(target.id),
                    nama_lengkap: Some(target.nama_lengkap.clone()),
                    message: format!("Email sudah terdaftar untuk pegawai lain (ID {})", owner_id),
                });
                continue;
            }
        }

        match sqlx::query("UPDATE employees SET email = $1, updated_at = now() WHERE id = $2")
            .bind(&raw_email)
            .bind(target.id)
            .execute(pool)
            .await
        {
            Ok(_) => {
                db_email_owners.insert(raw_email.clone(), target.id);
                report.updated_count += 1;
                report.results.push(EmailRowResult {
                    row_no,
                    identifier,
                    email: raw_email,
                    status: "updated".to_string(),
                    employee_id: Some(target.id),
                    nama_lengkap: Some(target.nama_lengkap.clone()),
                    message: "Email berhasil diperbarui".to_string(),
                });
            }
            Err(e) => {
                tracing::error!("Gagal update email employee id={}: {}", target.id, e);
                report.error_count += 1;
                report.results.push(EmailRowResult {
                    row_no,
                    identifier,
                    email: raw_email,
                    status: "error".to_string(),
                    employee_id: Some(target.id),
                    nama_lengkap: Some(target.nama_lengkap.clone()),
                    message: "Gagal menyimpan email ke database".to_string(),
                });
            }
        }
    }

    Ok(report)
}

// ══════════════════════════════════════════════════════════════════
// Penggabungan transaksional di database
// ══════════════════════════════════════════════════════════════════

/// Gabungkan record `remove_id` ke `keep_id` dalam SATU transaksi database:
/// pindahkan dulu `staff.employee_id` dan `vouchers.employee_id`, lalu hapus `remove_id`.
pub async fn merge_employee_records(
    pool: &PgPool,
    keep_id: i64,
    remove_id: i64,
) -> Result<(), sqlx::Error> {
    if keep_id == remove_id {
        return Ok(());
    }
    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE staff SET employee_id = $1 WHERE employee_id = $2")
        .bind(keep_id)
        .bind(remove_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE vouchers SET employee_id = $1 WHERE employee_id = $2")
        .bind(keep_id)
        .bind(remove_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM employees WHERE id = $1")
        .bind(remove_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

// ══════════════════════════════════════════════════════════════════
// Upsert ke database (idempotent, gabungkan by NIDN atau Prodi)
// ══════════════════════════════════════════════════════════════════

pub async fn upsert_employees(
    pool: &PgPool,
    records: Vec<EmployeeRecord>,
    report: &mut ImportReport,
) -> Result<(), sqlx::Error> {
    for rec in &records {
        let nidn_opt = rec.nidn.as_deref();
        let email_opt = rec.email.as_deref();

        let res = sqlx::query(r#"
            INSERT INTO employees
                (source_key, nama_lengkap, nama_ternormalisasi, kategori, unit_kerja, fakultas, prodi,
                 jabatan_fungsional, jabatan_struktural, nidn, email, is_active,
                 nidn_pinjam, perlu_tinjauan, catatan_status, created_at, updated_at)
            VALUES ($1, $2, $3, $4::employee_category, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, now(), now())
            ON CONFLICT (source_key) DO UPDATE SET
                nama_lengkap        = EXCLUDED.nama_lengkap,
                nama_ternormalisasi = EXCLUDED.nama_ternormalisasi,
                kategori            = EXCLUDED.kategori,
                unit_kerja          = EXCLUDED.unit_kerja,
                fakultas            = EXCLUDED.fakultas,
                prodi               = EXCLUDED.prodi,
                jabatan_fungsional  = EXCLUDED.jabatan_fungsional,
                jabatan_struktural  = EXCLUDED.jabatan_struktural,
                nidn                = EXCLUDED.nidn,
                email               = COALESCE(EXCLUDED.email, employees.email),
                is_active           = EXCLUDED.is_active,
                nidn_pinjam         = EXCLUDED.nidn_pinjam,
                perlu_tinjauan      = EXCLUDED.perlu_tinjauan,
                catatan_status      = EXCLUDED.catatan_status,
                updated_at          = now()
            RETURNING id
        "#)
        .bind(&rec.source_key)
        .bind(&rec.nama_lengkap)
        .bind(&rec.nama_ternormalisasi)
        .bind(&rec.kategori)
        .bind(&rec.unit_kerja)
        .bind(&rec.fakultas)
        .bind(&rec.prodi)
        .bind(&rec.jabatan_fungsional)
        .bind(&rec.jabatan_struktural)
        .bind(nidn_opt)
        .bind(email_opt)
        .bind(rec.is_active)
        .bind(rec.nidn_pinjam)
        .bind(rec.perlu_tinjauan)
        .bind(&rec.catatan_status)
        .fetch_one(pool)
        .await;

        match res {
            Ok(row) => {
                let keep_id: i64 = row.get("id");

                // Gabungkan record duplikat lama bila nama_ternormalisasi sama DAN (NIDN sama ATAU prodi ternormalisasi sama)
                // Tidak mensyaratkan fakultas harus sama sehingga konflik FKES vs FST otomatis tergabung.
                if !rec.nama_ternormalisasi.is_empty() {
                    let old_dups: Vec<(i64,)> = sqlx::query_as(
                        r#"
                        SELECT id FROM employees
                        WHERE id <> $1
                          AND nama_ternormalisasi = $2
                          AND (
                            ($3::text IS NOT NULL AND nidn = $3)
                            OR ($4 <> '' AND LOWER(prodi) = LOWER($4))
                          )
                    "#,
                    )
                    .bind(keep_id)
                    .bind(&rec.nama_ternormalisasi)
                    .bind(nidn_opt)
                    .bind(&rec.prodi)
                    .fetch_all(pool)
                    .await?;

                    for (dup_id,) in old_dups {
                        merge_employee_records(pool, keep_id, dup_id).await?;
                    }
                }

                report.imported += 1;
                *report.per_kategori.entry(rec.kategori.clone()).or_insert(0) += 1;
                *report.per_fakultas.entry(rec.fakultas.clone()).or_insert(0) += 1;
            }
            Err(e) => {
                report.skipped += 1;
                report
                    .skipped_reasons
                    .push(format!("DB error upsert '{}': {}", rec.source_key, e));
            }
        }
    }

    Ok(())
}

/// Entry point lengkap: baca Excel/CSV lalu upsert ke DB.
pub async fn import_from_excel(pool: &PgPool, path: &Path) -> Result<ImportReport, String> {
    let (records, mut report) = read_excel(path)?;
    upsert_employees(pool, records, &mut report)
        .await
        .map_err(|e| format!("DB error: {e}"))?;
    Ok(report)
}

/// Hasilkan berkas template Excel tendik (.xlsx):
/// - Sheet 1 "Data Tendik": hanya berisi baris header (tanpa data contoh)
/// - Sheet 2 "Contoh": contoh pengisian & petunjuk (tidak pernah dibaca importer)
pub fn build_tendik_template_bytes() -> Result<Vec<u8>, rust_xlsxwriter::XlsxError> {
    use rust_xlsxwriter::{Format, Workbook};

    let mut workbook = Workbook::new();

    let sheet = workbook.add_worksheet();
    sheet.set_name("Data Tendik")?;

    let header_fmt = Format::new()
        .set_bold()
        .set_background_color(0x2563EB_u32)
        .set_font_color(0xFFFFFF_u32);

    let headers = [
        "nama_lengkap",
        "unit_kerja",
        "fakultas",
        "jabatan",
        "status_aktif",
        "nip_atau_id",
        "email",
    ];

    for (col, h) in headers.iter().enumerate() {
        sheet.write_string_with_format(0, col as u16, *h, &header_fmt)?;
        sheet.set_column_width(col as u16, 26.0)?;
    }

    let contoh = workbook.add_worksheet();
    contoh.set_name("Contoh")?;
    for (col, h) in headers.iter().enumerate() {
        contoh.write_string_with_format(0, col as u16, *h, &header_fmt)?;
        contoh.set_column_width(col as u16, 26.0)?;
    }

    let examples: &[&[&str]] = &[
        &[
            "Siti Rahayu, S.E.",
            "Biro Akademik",
            "",
            "Staf Administrasi",
            "aktif",
            "19850101001",
            "siti.rahayu@upitra.ac.id",
        ],
        &[
            "Drs. Budi Santoso",
            "BAUK",
            "",
            "Kepala Bagian Keuangan",
            "aktif",
            "19780202002",
            "budi.santoso@upitra.ac.id",
        ],
        &[
            "Rina Wati, A.Md.",
            "Perpustakaan",
            "",
            "Pustakawan",
            "aktif",
            "",
            "",
        ],
        &[
            "Agus Prasetyo, S.Kom.",
            "Laboratorium Komputer",
            "Fakultas Sains dan Teknologi",
            "Laboran",
            "aktif",
            "",
            "",
        ],
    ];
    let example_fmt = Format::new().set_background_color(0xF0F9FF_u32);
    for (r, ex) in examples.iter().enumerate() {
        for (c, val) in ex.iter().enumerate() {
            contoh.write_string_with_format((r + 1) as u32, c as u16, *val, &example_fmt)?;
        }
    }

    let note_fmt = Format::new().set_italic().set_font_color(0x475569_u32);
    contoh.write_string_with_format(
        6,
        0,
        "PETUNJUK PENGISIAN (Sheet 'Contoh' ini TIDAK dibaca saat import):",
        &note_fmt,
    )?;
    contoh.write_string_with_format(
        7,
        0,
        "1. Isi data pegawai di sheet 'Data Tendik' mulai baris ke-2.",
        &note_fmt,
    )?;
    contoh.write_string_with_format(
        8,
        0,
        "2. unit_kerja: isi nama biro/unit (mis. Biro Akademik, BAUK, Perpustakaan).",
        &note_fmt,
    )?;
    contoh.write_string_with_format(
        9,
        0,
        "3. fakultas: kosongkan untuk unit non-fakultas; isi jika bekerja di bawah fakultas.",
        &note_fmt,
    )?;
    contoh.write_string_with_format(
        10,
        0,
        "4. status_aktif: isi 'aktif' atau 'non aktif'.",
        &note_fmt,
    )?;

    workbook.save_to_buffer()
}

// ══════════════════════════════════════════════════════════════════
// Unit Tests Importer
// ══════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;
    use rust_xlsxwriter::Workbook;

    fn write_test_workbook(path: &Path) {
        let mut wb = Workbook::new();

        // Sheet 1: Data Dosen 2026
        let s1 = wb.add_worksheet();
        s1.set_name("Data Dosen 2026").unwrap();
        let headers1 = [
            "NO",
            "FAKULTAS",
            "PRODI",
            "NAMA DOSEN",
            "Status",
            "NIDN/NIDK",
            "Jabatan Struktural",
            "Jabatan Fungsional",
        ];
        for (c, h) in headers1.iter().enumerate() {
            s1.write_string(0, c as u16, *h).unwrap();
        }
        // Row 1: Budi FST + jabfung '-'
        s1.write_number(1, 0, 1.0).unwrap();
        s1.write_string(1, 1, "FST").unwrap();
        s1.write_string(1, 2, "S1 Informatika").unwrap();
        s1.write_string(1, 3, "Budi Santoso, S.Kom., M.Kom.")
            .unwrap();
        s1.write_string(1, 4, "FT").unwrap();
        s1.write_string(1, 5, "0601019001").unwrap();
        s1.write_string(1, 6, "").unwrap();
        s1.write_string(1, 7, "-").unwrap();

        // Row 2: Imelda + jabfung Lektor-300/1
        s1.write_number(2, 0, 2.0).unwrap();
        s1.write_string(2, 1, "FEB").unwrap();
        s1.write_string(2, 2, "D3 Akuntansi").unwrap();
        s1.write_string(2, 3, "Imelda Gondo, S.Ak., M.Ak.").unwrap();
        s1.write_string(2, 4, "msh dibutuhkan sampai prodi tutup")
            .unwrap();
        s1.write_string(2, 5, "0616099801").unwrap();
        s1.write_string(2, 6, "").unwrap();
        s1.write_string(2, 7, "Lektor-300/1 Jan 2024").unwrap();

        // Row 3: Deni
        s1.write_number(3, 0, 3.0).unwrap();
        s1.write_string(3, 1, "FST").unwrap();
        s1.write_string(3, 2, "S1 Informatika").unwrap();
        s1.write_string(3, 3, "Deni Lukmanul Hakim, S.Kom., M.Kom.")
            .unwrap();
        s1.write_string(3, 4, "msh butuh").unwrap();
        s1.write_string(3, 5, "0611108702").unwrap();
        s1.write_string(3, 6, "").unwrap();
        s1.write_string(3, 7, "").unwrap();

        // Row 4: Orang kembar beda prodi & beda NIDN -> TIDAK boleh digabung!
        s1.write_number(4, 0, 4.0).unwrap();
        s1.write_string(4, 1, "FEB").unwrap();
        s1.write_string(4, 2, "S1 Manajemen").unwrap();
        s1.write_string(4, 3, "Budi Santoso, S.E., M.M.").unwrap();
        s1.write_string(4, 4, "FT").unwrap();
        s1.write_string(4, 5, "0602029002").unwrap();
        s1.write_string(4, 6, "").unwrap();
        s1.write_string(4, 7, "Lektor").unwrap();

        // Rows 5-8: 4 kasus FKES (Angelina, Erlando, Ftr. Lily, Norma) tanpa NIDN
        s1.write_number(5, 0, 5.0).unwrap();
        s1.write_string(5, 1, "FKES").unwrap();
        s1.write_string(5, 2, "S1 Keselamatan dan Kesehatan Kerja")
            .unwrap();
        s1.write_string(5, 3, "Angelina Candra Dewi, S.K.M., M.Sc")
            .unwrap();
        s1.write_string(5, 4, "").unwrap();

        s1.write_number(6, 0, 6.0).unwrap();
        s1.write_string(6, 1, "").unwrap();
        s1.write_string(6, 2, "").unwrap();
        s1.write_string(6, 3, "Erlando Syaiful, S.K.M., M.Kes.")
            .unwrap();

        s1.write_number(7, 0, 7.0).unwrap();
        s1.write_string(7, 1, "").unwrap();
        s1.write_string(7, 2, "S1 Fisioterapi").unwrap();
        s1.write_string(7, 3, "Ftr. Lily Suryani, M.Kes.").unwrap();

        s1.write_number(8, 0, 8.0).unwrap();
        s1.write_string(8, 1, "").unwrap();
        s1.write_string(8, 2, "").unwrap();
        s1.write_string(8, 3, "Norma Wardhani, S.Pd., M.Pd.")
            .unwrap();

        // Sheet 2: DTT (menyertakan tabel kiri pengampu + tabel kanan Pinjam NIDN termasuk 4 kasus FKES ditulis FST!)
        let s2 = wb.add_worksheet();
        s2.set_name("DTT").unwrap();
        s2.write_string(0, 0, "No").unwrap();
        s2.write_string(0, 1, "Nama Dosen").unwrap();
        s2.write_string(0, 2, "Fakultas").unwrap();
        s2.write_string(0, 3, "Prodi").unwrap();
        s2.write_string(0, 4, "Nama").unwrap();
        s2.write_string(0, 5, "Status").unwrap();
        s2.write_string(0, 6, "Jabatan Fungsional").unwrap();
        s2.write_string(0, 7, "Note").unwrap();

        s2.write_number(1, 0, 1.0).unwrap();
        s2.write_string(1, 1, "Dosen Luar Tidak Terpakai").unwrap();
        s2.write_string(1, 2, "FEB").unwrap();
        s2.write_string(1, 3, "D3 Akuntansi").unwrap();
        s2.write_string(1, 4, "Imelda Gondo, S.Ak., M.Ak.").unwrap();
        s2.write_string(1, 5, "Dosen tetap (Pinjam NIDN)").unwrap();
        s2.write_string(1, 7, "Out").unwrap();

        s2.write_string(2, 2, "FST").unwrap();
        s2.write_string(2, 3, "S1 Informatika").unwrap();
        s2.write_string(2, 4, "Deni Lukmanul Hakim, S.Kom., M.Kom.")
            .unwrap();
        s2.write_string(2, 5, "Dosen tetap (Pinjam NIDN)").unwrap();
        s2.write_string(2, 7, "Masih diperlukan untuk prodi")
            .unwrap();

        // 4 kasus konflik fakultas: di DTT ditulis FST padahal di Data Dosen 2026 = FKES (prodi sama!)
        for (idx, (prodi, nama)) in [
            (
                "S1 Keselamatan dan Kesehatan Kerja",
                "Angelina Candra Dewi, S.K.M., M.Sc",
            ),
            (
                "S1 Keselamatan dan Kesehatan Kerja",
                "Erlando Syaiful, S.K.M., M.Kes.",
            ),
            ("S1 Fisioterapi", "Ftr. Lily Suryani, M.Kes."),
            ("S1 Fisioterapi", "Norma Wardhani, S.Pd., M.Pd."),
        ]
        .iter()
        .enumerate()
        {
            let r = (3 + idx) as u32;
            s2.write_string(r, 2, "FST").unwrap();
            s2.write_string(r, 3, *prodi).unwrap();
            s2.write_string(r, 4, *nama).unwrap();
            s2.write_string(r, 5, "Dosen tetap (Pinjam NIDN)").unwrap();
            s2.write_string(r, 7, "Masih diperlukan untuk prodi")
                .unwrap();
        }

        // Sheet 3: Data Peminjaman NIDN & Proses P
        let s3 = wb.add_worksheet();
        s3.set_name("Data Peminjaman NIDN & Proses P").unwrap();
        s3.write_string(0, 0, "No").unwrap();
        s3.write_string(0, 1, "NIDN yang dipinjam").unwrap();
        s3.write_string(0, 2, "Prodi").unwrap();
        s3.write_string(0, 3, "Peminjaman NIDN sampai kapan")
            .unwrap();
        s3.write_number(1, 0, 1.0).unwrap();
        s3.write_string(1, 1, "Imelda Gondo").unwrap();
        s3.write_string(1, 2, "Dosen Tidak Tetap D3 Akt").unwrap();
        s3.write_string(1, 3, "diinfokan untuk diproses out")
            .unwrap();

        wb.save(path).unwrap();
    }

    #[test]
    fn test_importer_merges_fkes_and_fst_by_same_prodi_logs_conflict() {
        let tmp = std::env::temp_dir().join("vk_test_merge_prodi_v3.xlsx");
        write_test_workbook(&tmp);

        let (records, report) = read_excel(&tmp).expect("read_excel harus berhasil");
        let _ = std::fs::remove_file(&tmp);

        // 8 orang unik: Budi FST, Budi FEB, Imelda, Deni, Angelina, Erlando, Lily, Norma
        assert_eq!(records.len(), 8);
        assert_eq!(report.merged_count, 6); // Imelda + Deni + 4 FKES/FST

        for key in [
            "angelina-candra-dewi-skm-msc|s1-keselamatan-dan-kesehatan-kerja",
            "erlando-syaiful-skm-mkes|s1-keselamatan-dan-kesehatan-kerja",
            "ftr-lily-suryani-mkes|s1-fisioterapi",
            "norma-wardhani-spd-mpd|s1-fisioterapi",
        ] {
            let matches: Vec<&EmployeeRecord> =
                records.iter().filter(|r| r.source_key == key).collect();
            assert_eq!(matches.len(), 1, "Harus tepat 1 record untuk {}", key);
            let emp = matches[0];
            assert_eq!(emp.fakultas, "Fakultas Kesehatan");
            assert_eq!(emp.kategori, "dosen_tidak_tetap");
            assert!(emp.nidn_pinjam);
            assert!(emp.perlu_tinjauan);
            assert!(
                emp.catatan_status.contains("Konflik fakultas"),
                "Konflik fakultas harus dicatat di catatan_status, dapat: {}",
                emp.catatan_status
            );
        }
    }

    #[test]
    fn test_importer_twin_names_different_prodi_and_nidn_kept_both() {
        let tmp = std::env::temp_dir().join("vk_test_twin_names_v3.xlsx");
        write_test_workbook(&tmp);

        let (records, _) = read_excel(&tmp).expect("read_excel harus berhasil");
        let _ = std::fs::remove_file(&tmp);

        // Tabel kiri DTT ("Dosen Luar Tidak Terpakai") diabaikan
        assert!(!records
            .iter()
            .any(|r| r.nama_lengkap.contains("Tidak Terpakai")));

        let budis: Vec<&EmployeeRecord> = records
            .iter()
            .filter(|r| r.nama_ternormalisasi == "budi santoso")
            .collect();
        assert_eq!(budis.len(), 2);
        for b in budis {
            assert!(b.perlu_tinjauan);
            assert!(b.catatan_status.contains("nama kembar - cek manual"));
        }
    }

    #[test]
    fn test_importer_cross_sheet_merge_out_and_nidn_pinjam() {
        let tmp = std::env::temp_dir().join("vk_test_importer_rules_v3.xlsx");
        write_test_workbook(&tmp);

        let (records, _) = read_excel(&tmp).expect("read_excel harus berhasil");
        let _ = std::fs::remove_file(&tmp);

        let budi = records
            .iter()
            .find(|r| r.source_key == "0601019001")
            .unwrap();
        assert_eq!(budi.jabatan_fungsional, "");

        let imelda = records
            .iter()
            .find(|r| r.source_key == "0616099801")
            .unwrap();
        assert_eq!(imelda.jabatan_fungsional, "Lektor");
        assert_eq!(imelda.kategori, "dosen_tidak_tetap");
        assert!(!imelda.is_active);
        assert!(imelda.perlu_tinjauan);
        assert!(imelda.nidn_pinjam);
        assert!(imelda.catatan_status.contains("Out"));
    }

    #[test]
    fn test_importer_idempotency_pipeline() {
        let tmp = std::env::temp_dir().join("vk_test_importer_idempotent_v3.xlsx");
        write_test_workbook(&tmp);

        let (run1, rep1) = read_excel(&tmp).expect("run 1");
        let (run2, rep2) = read_excel(&tmp).expect("run 2");
        let _ = std::fs::remove_file(&tmp);

        assert_eq!(run1, run2);
        assert_eq!(rep1.merged_count, rep2.merged_count);
        assert_eq!(rep1.total_read, rep2.total_read);
        assert_eq!(run1.len(), 8);
    }

    #[test]
    fn test_parse_csv_bytes_handles_semicolon_and_quotes() {
        let csv = b"nama_lengkap;fakultas;prodi;email\n\"Budi, S.T.\";FST;S1 Informatika;budi@upitra.ac.id\n";
        let rows = parse_csv_bytes(csv);
        assert_eq!(rows.len(), 2);
        assert_eq!(cell_str(&rows[1], 0), "Budi, S.T.");
        assert_eq!(cell_str(&rows[1], 3), "budi@upitra.ac.id");
    }

    #[test]
    fn test_tendik_template_header_only_and_contoh_ignored() {
        let bytes = build_tendik_template_bytes().expect("generate template");
        let tmp = std::env::temp_dir().join("vk_test_template_header_only.xlsx");
        std::fs::write(&tmp, &bytes).unwrap();

        let (records, report) = read_excel(&tmp).expect("read template");
        let _ = std::fs::remove_file(&tmp);

        assert_eq!(
            records.len(),
            0,
            "Sheet Contoh tidak boleh dibaca importer & Data Tendik hanya header"
        );
        assert_eq!(report.total_read, 0);
    }

    #[test]
    fn test_importer_rejects_old_example_rows_and_extracts_unit_kerja() {
        let mut wb = Workbook::new();
        let s = wb.add_worksheet();
        s.set_name("Data Tendik").unwrap();
        let headers = [
            "nama_lengkap",
            "unit_kerja",
            "fakultas",
            "jabatan",
            "status_aktif",
            "nip_atau_id",
            "email",
        ];
        for (c, h) in headers.iter().enumerate() {
            s.write_string(0, c as u16, *h).unwrap();
        }
        // Baris 1: contoh lama (harus ditolak)
        s.write_string(1, 0, "Siti Rahayu, S.E.").unwrap();
        s.write_string(1, 1, "Biro Akademik").unwrap();
        s.write_string(1, 2, "").unwrap();
        s.write_string(1, 3, "Staf Administrasi").unwrap();
        s.write_string(1, 4, "aktif").unwrap();
        s.write_string(1, 5, "19850101001").unwrap();
        s.write_string(1, 6, "siti.rahayu@upitra.ac.id").unwrap();

        // Baris 2: tendik asli BAUK (fakultas harus kosong!)
        s.write_string(2, 0, "Andi Wijaya, S.Ak.").unwrap();
        s.write_string(2, 1, "BAUK").unwrap();
        s.write_string(2, 2, "").unwrap();
        s.write_string(2, 3, "Staf Keuangan").unwrap();
        s.write_string(2, 4, "aktif").unwrap();
        s.write_string(2, 5, "2024001").unwrap();
        s.write_string(2, 6, "andi.wijaya@upitra.ac.id").unwrap();

        // Sheet Contoh tambahan (harus diabaikan sepenuhnya)
        let contoh = wb.add_worksheet();
        contoh.set_name("Contoh").unwrap();
        contoh.write_string(0, 0, "nama_lengkap").unwrap();
        contoh.write_string(0, 1, "unit_kerja").unwrap();
        contoh.write_string(1, 0, "Drs. Contoh Abaikan").unwrap();
        contoh.write_string(1, 1, "BAUK").unwrap();

        let tmp = std::env::temp_dir().join("vk_test_tendik_unit_and_reject.xlsx");
        wb.save(&tmp).unwrap();

        let (records, report) = read_excel(&tmp).expect("read_excel");
        let _ = std::fs::remove_file(&tmp);

        assert_eq!(records.len(), 1);
        assert_eq!(records[0].nama_lengkap, "Andi Wijaya, S.Ak.");
        assert_eq!(records[0].unit_kerja, "BAUK");
        assert_eq!(records[0].fakultas, "");
        assert_eq!(records[0].kategori, "tendik");

        assert_eq!(report.rejected_rows.len(), 1);
        assert!(report.rejected_rows[0]
            .reason
            .contains("contoh template lama"));
    }

    #[test]
    fn test_vokasi_preserved_and_flagged_for_review() {
        let mut wb = Workbook::new();
        let s = wb.add_worksheet();
        s.set_name("Data Dosen").unwrap();
        let headers = [
            "NO",
            "FAKULTAS",
            "PRODI",
            "NAMA DOSEN",
            "Status",
            "NIDN/NIDK",
        ];
        for (c, h) in headers.iter().enumerate() {
            s.write_string(0, c as u16, *h).unwrap();
        }
        s.write_number(1, 0, 1.0).unwrap();
        s.write_string(1, 1, "Vokasi").unwrap();
        s.write_string(1, 2, "D3 Akuntansi").unwrap();
        s.write_string(1, 3, "Drs. M. Contoh Vokasi, M.Pd").unwrap();
        s.write_string(1, 4, "DT").unwrap();
        s.write_string(1, 5, "0600001122").unwrap();

        let tmp = std::env::temp_dir().join("vk_test_vokasi_review.xlsx");
        wb.save(&tmp).unwrap();

        let (records, report) = read_excel(&tmp).expect("read_excel");
        let _ = std::fs::remove_file(&tmp);

        assert_eq!(records.len(), 1);
        assert_eq!(records[0].fakultas, "Fakultas Vokasi");
        assert!(records[0].perlu_tinjauan);
        assert!(records[0]
            .catatan_status
            .contains("fakultas Vokasi vs prodi - konfirmasi kepegawaian"));
        assert_eq!(report.vokasi_records.len(), 1);
        assert_eq!(report.vokasi_records[0].sheet_sumber, "Data Dosen");
    }
}
