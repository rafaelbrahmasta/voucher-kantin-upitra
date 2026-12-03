//! Normalisasi data pegawai dari Excel → database employees
//! Semua fungsi murni (pure), tanpa I/O, mudah ditest.

use std::collections::HashMap;

// ── Peta normalisasi Fakultas ─────────────────────────────────────

fn fakultas_map() -> HashMap<&'static str, &'static str> {
    let mut m = HashMap::new();
    // Kunci dalam UPPERCASE (kita uppercase input sebelum lookup)
    for k in [
        "FST",
        "FAKULTAS SAINS DAN TEKNOLOGI",
        "SAINS DAN TEKNOLOGI",
        "SAINTEK",
    ] {
        m.insert(k, "Fakultas Sains dan Teknologi");
    }
    for k in [
        "FEB",
        "FAKULTAS EKONOMIKA DAN BISNIS",
        "EKONOMIKA DAN BISNIS",
        "EKONOMI DAN BISNIS",
    ] {
        m.insert(k, "Fakultas Ekonomika dan Bisnis");
    }
    for k in [
        "FSH",
        "FAKULTAS SOSIAL HUMANIORA",
        "SOSIAL HUMANIORA",
        "HUMANIORA",
    ] {
        m.insert(k, "Fakultas Sosial Humaniora");
    }
    for k in ["FKES", "FAKULTAS KESEHATAN", "KESEHATAN"] {
        m.insert(k, "Fakultas Kesehatan");
    }
    for k in ["VOKASI", "FAKULTAS VOKASI", "FV"] {
        m.insert(k, "Fakultas Vokasi");
    }
    m
}

/// Apakah teks ini merupakan nama fakultas resmi / singkatannya?
pub fn is_fakultas_name(raw: &str) -> bool {
    let clean = raw.trim().replace('\n', " ");
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.is_empty() {
        return false;
    }
    let upper = clean.to_uppercase();
    if upper.starts_with("FAKULTAS ") {
        return true;
    }
    let map = fakultas_map();
    map.contains_key(upper.as_str())
}

/// Normalisasi nama fakultas. Jika tidak dikenali kembalikan input (di-title-case).
pub fn normalize_fakultas(raw: &str) -> String {
    let clean = raw.trim().replace('\n', " ");
    let upper = clean.to_uppercase();
    let map = fakultas_map();
    if let Some(&canonical) = map.get(upper.as_str()) {
        return canonical.to_string();
    }
    // Coba prefix match (mis. "FST – ..." atau "FST/...")
    for (k, v) in &map {
        if upper.starts_with(k) {
            return v.to_string();
        }
    }
    // Kembalikan apa adanya kalau tidak dikenali
    title_case(&clean)
}

/// Normalisasi unit_kerja tendik memakai peta eksplisit `data/unit_kerja_map.json`.
/// Jika tidak ada aturan pemetaan eksplisit, pertahankan teks bersih (tidak menebak penggabungan unit).
pub fn normalize_unit_kerja_with_map(raw: &str, mapping: &HashMap<String, String>) -> String {
    let clean = raw.trim().replace('\n', " ");
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.is_empty() || clean == "-" {
        return String::new();
    }
    let upper = clean.to_uppercase();
    if let Some(mapped) = mapping.get(&upper) {
        return mapped.trim().to_string();
    }
    clean
}

/// Muat peta unit kerja dari `data/unit_kerja_map.json` (jika ada) lalu normalisasi `raw`.
pub fn normalize_unit_kerja(raw: &str) -> String {
    let mut mapping = HashMap::new();
    for path in ["data/unit_kerja_map.json", "../data/unit_kerja_map.json"] {
        if let Ok(content) = std::fs::read_to_string(path) {
            if let Ok(parsed) = serde_json::from_str::<HashMap<String, String>>(&content) {
                for (k, v) in parsed {
                    if !k.starts_with('_') {
                        let key = k
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                            .to_uppercase();
                        mapping.insert(key, v);
                    }
                }
            }
            break;
        }
    }
    normalize_unit_kerja_with_map(raw, &mapping)
}

// ── Peta normalisasi Prodi ────────────────────────────────────────

fn prodi_map() -> HashMap<&'static str, &'static str> {
    let mut m = HashMap::new();
    m.insert("D3 M.KEUANGAN", "D3 Manajemen Keuangan");
    m.insert("D3 MAN.KEUANGAN", "D3 Manajemen Keuangan");
    m.insert("D3 MANAJEMEN KEUANGAN", "D3 Manajemen Keuangan");
    m.insert("S1 BK INGGRIS", "S1 Bahasa dan Kebudayaan Inggris");
    m.insert("S1 B&K INGGRIS", "S1 Bahasa dan Kebudayaan Inggris");
    m.insert(
        "S1 BAHASA DAN KEBUDAYAAN INGGRIS",
        "S1 Bahasa dan Kebudayaan Inggris",
    );
    m.insert("D3 B. INGGRIS", "D3 Bahasa Inggris");
    m.insert("D3 B.INGGRIS", "D3 Bahasa Inggris");
    m.insert("D3 BAHASA INGGRIS", "D3 Bahasa Inggris");
    m.insert("S1 K3", "S1 Keselamatan dan Kesehatan Kerja");
    m.insert("S1 K.3", "S1 Keselamatan dan Kesehatan Kerja");
    m.insert(
        "S1 KESELAMATAN DAN KESEHATAN KERJA",
        "S1 Keselamatan dan Kesehatan Kerja",
    );
    m.insert("S1 FISIO", "S1 Fisioterapi");
    m.insert("S1 FISIOTERAPI", "S1 Fisioterapi");
    m.insert("S1 INFORMATIKA", "S1 Informatika");
    m.insert("S1 IF", "S1 Informatika");
    m.insert("S1 TEKNIK INFORMATIKA", "S1 Informatika");
    m.insert("S1 SISTEM INFORMASI", "S1 Sistem Informasi");
    m.insert("SIST. INFORMASI", "S1 Sistem Informasi");
    m.insert("S1 RPL", "S1 RPL");
    m.insert("RPL", "S1 RPL");
    m.insert("S1 PARIWISATA", "S1 Pariwisata");
    m.insert("MKDU", "MKDU");
    m.insert("S1 MANAJEMEN", "S1 Manajemen");
    m.insert("S1 MAN", "S1 Manajemen");
    m.insert("S1 AKUNTANSI", "S1 Akuntansi");
    m.insert("S1 AKT", "S1 Akuntansi");
    m.insert("D3 AKUNTANSI", "D3 Akuntansi");
    m.insert("D3 AKT", "D3 Akuntansi");
    m.insert("S1 HUKUM", "S1 Hukum");
    m.insert("S1 PSIKOLOGI", "S1 Psikologi");
    m.insert("S1 KEPERAWATAN", "S1 Keperawatan");
    m.insert("S1 FARMASI", "S1 Farmasi");
    m.insert("S1 GIZI", "S1 Gizi");
    m.insert("S1 BIOLOGI", "S1 Biologi");
    m
}

/// Normalisasi nama prodi. Jika tidak dikenali kembalikan input di-title-case.
pub fn normalize_prodi(raw: &str) -> String {
    let clean = raw.trim().replace('\n', " ");
    let upper = clean.to_uppercase();
    // Hapus spasi ganda
    let upper = upper.split_whitespace().collect::<Vec<_>>().join(" ");
    let map = prodi_map();
    if let Some(&canonical) = map.get(upper.as_str()) {
        return canonical.to_string();
    }
    title_case(&clean.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Pemetaan resmi prodi -> fakultas untuk pengecekan konsistensi saat penggabungan data.
pub fn canonical_fakultas_for_prodi(prodi: &str) -> Option<&'static str> {
    let norm = normalize_prodi(prodi);
    match norm.as_str() {
        "S1 Informatika" | "S1 Sistem Informasi" | "S1 RPL" => Some("Fakultas Sains dan Teknologi"),
        "S1 Manajemen" | "S1 Akuntansi" | "D3 Akuntansi" | "D3 Manajemen Keuangan" => {
            Some("Fakultas Ekonomika dan Bisnis")
        }
        "S1 Pariwisata" | "S1 Bahasa dan Kebudayaan Inggris" | "D3 Bahasa Inggris" => {
            Some("Fakultas Sosial Humaniora")
        }
        "S1 Keselamatan dan Kesehatan Kerja" | "S1 Fisioterapi" => Some("Fakultas Kesehatan"),
        _ => None,
    }
}

/// Validasi format email sederhana yang ketat (tanpa spasi, 1 `@`, domain bertitik, maks 255).
pub fn is_valid_email(email: &str) -> bool {
    let e = email.trim();
    if e.is_empty() || e.len() > 255 || e.chars().any(|c| c.is_whitespace()) {
        return false;
    }
    let parts: Vec<&str> = e.split('@').collect();
    if parts.len() != 2 {
        return false;
    }
    let (local, domain) = (parts[0], parts[1]);
    !local.is_empty()
        && !domain.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains("..")
}

// ── Normalisasi jabatan fungsional ───────────────────────────────

/// Bersihkan jabatan fungsional:
/// - Strip angka kredit & tanggal: "Lektor 200/ 01 Juni 2025", "Lektor-300/1 Jan 2024", atau "Asisten Ahli_150/ 1 Juli 2021" → "Lektor" / "Asisten Ahli"
/// - "TP" → "Tenaga Pengajar"
/// - "-" → ""
/// - Trim, deduplicate spaces
pub fn clean_jabatan_fungsional(raw: &str) -> String {
    let pre = raw.trim().replace('\n', " ");
    let pre = pre.split_whitespace().collect::<Vec<_>>().join(" ");

    if pre.is_empty() || pre == "-" || pre == "--" || pre == "—" {
        return String::new();
    }

    let s = pre.replace(['_', '-', '/'], " ");
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.is_empty() {
        return String::new();
    }

    // Shorthand
    let upper = s.to_uppercase();
    if upper == "TP" || upper == "TNG. PENGAJAR" || upper == "TENAGA PENGAJAR" {
        return "Tenaga Pengajar".to_string();
    }

    // Ambil kata pertama (jabatan utama), buang angka dan slash
    let first_word = s.split_whitespace().next().unwrap_or("").to_string();
    if first_word.is_empty() {
        return s;
    }

    // Jika kata pertama adalah jabatan yang valid, kembalikan title-case-nya
    let jabatan_keywords = [
        "asisten",
        "lektor",
        "profesor",
        "guru",
        "peneliti",
        "pustakawan",
        "tenaga",
        "instruktur",
        "pengajar",
    ];
    let first_lower = first_word.to_lowercase();
    for kw in &jabatan_keywords {
        if first_lower.starts_with(kw) {
            // Tambahkan kata kedua jika relevan (mis. "Lektor Kepala", "Asisten Ahli")
            let words: Vec<&str> = s.split_whitespace().collect();
            if words.len() >= 2 {
                let second_lower = words[1].to_lowercase();
                if ["kepala", "ahli", "madya", "utama"].contains(&second_lower.as_str()) {
                    return title_case(&format!("{} {}", words[0], words[1]));
                }
            }
            return title_case(&first_word);
        }
    }

    // Jika tidak dikenali, kembalikan apa adanya
    title_case(&s)
}

// ── Normalisasi Nama Orang (untuk pencocokan lintas sheet) ───────

fn is_prefix_title(tok: &str) -> bool {
    matches!(
        tok,
        "prof" | "dr" | "drs" | "dra" | "ir" | "ftr" | "ns" | "apt" | "h" | "hj"
    )
}

fn is_suffix_degree(tok: &str) -> bool {
    // Token sudah lowercase, tanpa spasi, dengan titik dipertahankan untuk deteksi gelar
    let clean = tok.trim_end_matches(['.', ',']);
    let nodot = clean.replace('.', "");
    matches!(
        nodot.as_str(),
        "se" | "st"
            | "skom"
            | "spd"
            | "ss"
            | "sak"
            | "skm"
            | "skes"
            | "sfis"
            | "ssit"
            | "ssi"
            | "ssiteol"
            | "strpar"
            | "sm"
            | "sh"
            | "si"
            | "sip"
            | "skep"
            | "mm"
            | "mkom"
            | "mcs"
            | "msc"
            | "mt"
            | "msi"
            | "mak"
            | "mpd"
            | "mhum"
            | "mpar"
            | "meng"
            | "mkes"
            | "merg"
            | "mkkk"
            | "mpsdm"
            | "mh"
            | "mth"
            | "ma"
            | "macc"
            | "mba"
            | "mts"
            | "phd"
            | "ak"
            | "akt"
            | "ca"
            | "cpa"
            | "bkp"
            | "cfra"
            | "csa"
            | "ipm"
            | "asean"
            | "apt"
    )
}

/// Normalisasi nama orang:
/// - Hapus gelar depan (Prof., Dr., Drs., Dra., Ir., Ftr., H., Hj.) dan gelar belakang (S.E., M.Kom., Ph.D., dll.)
/// - Huruf kecil, hapus titik & koma, rapikan spasi.
/// Contoh: "Fransisca Roosiana Kurniawati. S.E., M.Si." -> "fransisca roosiana kurniawati"
///         "Dr. Ir. Dwi Poetra Sedjati, M.M."           -> "dwi poetra sedjati"
pub fn normalize_person_name(raw: &str) -> String {
    let cleaned = raw.trim().replace('\n', " ");
    // Potong pada koma pertama bila bukan koma di akhir kata saja — gelar hampir selalu setelah koma pertama
    // Kecuali kasus seperti "Kurniawati. S.E., M.Si." atau "Sangaji Yudhi Pratama,S.Pd."
    let before_comma = cleaned.split(',').next().unwrap_or(&cleaned);

    // Pecah per spasi; juga pisah jika ada titik menempel sebelum gelar/inisial (mis. "Dr.RR" -> "Dr" "RR")
    let mut raw_tokens: Vec<String> = Vec::new();
    for part in before_comma.split_whitespace() {
        // Jika mengandung titik di tengah dan tidak diikuti koma, cek apakah prefix seperti "Dr.RR"
        if let Some(dot_idx) = part.find('.') {
            let left = &part[..dot_idx];
            let right = &part[dot_idx + 1..];
            if !right.is_empty() && is_prefix_title(&left.to_lowercase()) {
                raw_tokens.push(left.to_string());
                for sub in right.split('.') {
                    if !sub.is_empty() {
                        raw_tokens.push(sub.to_string());
                    }
                }
                continue;
            }
        }
        raw_tokens.push(part.to_string());
    }

    // Buang gelar depan secara berulang
    let mut start = 0;
    while start < raw_tokens.len() {
        let tok_clean = raw_tokens[start]
            .trim_matches(['.', ','])
            .to_lowercase()
            .replace('.', "");
        if is_prefix_title(&tok_clean) {
            start += 1;
        } else {
            break;
        }
    }

    // Ambil token nama inti, hentikan bila bertemu token gelar belakang (mis. "S.E." setelah titik tanpa koma)
    let mut core_tokens: Vec<String> = Vec::new();
    for tok in &raw_tokens[start..] {
        let lower = tok.to_lowercase();
        if !core_tokens.is_empty() && is_suffix_degree(&lower) {
            break;
        }
        let clean = lower.replace(['.', ','], "");
        if !clean.is_empty() {
            core_tokens.push(clean);
        }
    }

    core_tokens.join(" ")
}

// ── Evaluasi Status & Perlu Tinjauan ──────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusEval {
    pub is_active: bool,
    pub perlu_tinjauan: bool,
    pub is_pinjam_nidn: bool,
    pub catatan_status: String,
}

fn contains_word_out(s_lower: &str) -> bool {
    s_lower
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| w == "out")
}

/// Evaluasi Status + Note dari Excel menjadi (is_active, perlu_tinjauan, is_pinjam_nidn, catatan_status).
pub fn evaluate_status(status_raw: &str, note_raw: &str) -> StatusEval {
    let st = status_raw.trim().replace('\n', " ");
    let nt = note_raw.trim().replace('\n', " ");
    let st_lower = st.to_lowercase();
    let nt_lower = nt.to_lowercase();

    let is_pinjam_nidn = st_lower.contains("pinjam nidn") || nt_lower.contains("pinjam nidn");

    let catatan_status = match (st.is_empty(), nt.is_empty()) {
        (true, true) => String::new(),
        (false, true) => st.clone(),
        (true, false) => nt.clone(),
        (false, false) => {
            if nt.eq_ignore_ascii_case(&st) {
                st.clone()
            } else {
                format!("{} | {}", st, nt)
            }
        }
    };

    // Aturan "Out" -> is_active = false, perlu_tinjauan = true
    if contains_word_out(&st_lower) || contains_word_out(&nt_lower) {
        return StatusEval {
            is_active: false,
            perlu_tinjauan: true,
            is_pinjam_nidn,
            catatan_status,
        };
    }

    // Nonaktif eksplisit -> is_active = false, perlu_tinjauan = false
    let inactive_markers = [
        "non aktif",
        "nonaktif",
        "tidak aktif",
        "purna",
        "pensiun",
        "keluar",
        "resign",
    ];
    if inactive_markers.iter().any(|m| st_lower.contains(m)) {
        return StatusEval {
            is_active: false,
            perlu_tinjauan: false,
            is_pinjam_nidn,
            catatan_status,
        };
    }

    // Status yang jelas aktif ("FT", "aktif", dll.) dan tidak ada catatan ambigu
    let clear_active = st_lower.is_empty()
        || st_lower == "ft"
        || st_lower == "aktif"
        || st_lower == "ya"
        || st_lower == "true"
        || st_lower == "1";

    let perlu_tinjauan = !clear_active || is_pinjam_nidn;

    StatusEval {
        is_active: true,
        perlu_tinjauan,
        is_pinjam_nidn,
        catatan_status,
    }
}

// ── Penentuan is_active (kompatibilitas) ──────────────────────────

/// Kembalikan (is_active, is_ambiguous).
pub fn determine_is_active(raw: &str) -> (bool, bool) {
    let ev = evaluate_status(raw, "");
    (ev.is_active, ev.perlu_tinjauan)
}

// ── source_key builder ────────────────────────────────────────────

/// Buat source_key: gunakan NIDN jika ada, jika tidak pakai slug "nama|prodi".
pub fn make_source_key(nidn: Option<&str>, nama: &str, prodi: &str) -> String {
    if let Some(n) = nidn {
        let clean = n.trim().replace(['\n', ' ', '-'], "");
        if !clean.is_empty()
            && clean
                .chars()
                .all(|c| c.is_ascii_digit() || c.is_alphanumeric())
        {
            return clean;
        }
    }
    let slug_nama = slugify(nama);
    let slug_prodi = slugify(prodi);
    format!("{}|{}", slug_nama, slug_prodi)
}

// ── Forward-fill helper ───────────────────────────────────────────

/// Simpan nilai terakhir yang non-kosong dan kembalikannya (forward-fill merged cells).
#[derive(Default)]
pub struct ForwardFill {
    pub last_fakultas: String,
    pub last_prodi: String,
}

impl ForwardFill {
    pub fn fill_fakultas(&mut self, raw: &str) -> &str {
        let clean = raw.trim().replace('\n', " ");
        let clean = clean.trim();
        if !clean.is_empty() && !is_header_row_value(clean) {
            self.last_fakultas = clean.to_string();
        }
        &self.last_fakultas
    }

    pub fn fill_prodi(&mut self, raw: &str) -> &str {
        let clean = raw.trim().replace('\n', " ");
        let clean = clean.trim();
        if !clean.is_empty() && !is_header_row_value(clean) {
            self.last_prodi = clean.to_string();
        }
        &self.last_prodi
    }
}

// ── Filter baris non-data ─────────────────────────────────────────

/// Periksa apakah nilai adalah nilai header/total yang perlu dibuang.
pub fn is_header_row_value(s: &str) -> bool {
    let upper = s.trim().to_uppercase();
    matches!(
        upper.as_str(),
        "FAKULTAS"
            | "PRODI"
            | "NO"
            | "NO."
            | "NAMA"
            | "NIDN"
            | "TOTAL"
            | "PROGRAM STUDI"
            | "NAMA DOSEN"
            | "NAMA LENGKAP"
            | "JENJANG"
            | "STATUS"
            | "JABATAN"
            | "KET"
            | "KETERANGAN"
            | "DT"
            | "DTT"
            | "JUMLAH"
            | "%"
    ) || upper.starts_with("TOTAL")
        || upper.starts_with("JUMLAH")
        || upper.starts_with("SUMMARY")
        || upper.starts_with("SUB")
}

/// Apakah baris ini harus dilewati sepenuhnya?
/// nama kosong, tidak punya huruf alfabet (mis. angka rekap), atau nama adalah header/total
pub fn should_skip_row(nama: &str, no_col: &str) -> bool {
    let nama_clean = nama.trim();
    if nama_clean.is_empty() {
        return true;
    }
    if !nama_clean.chars().any(|c| c.is_alphabetic()) {
        return true;
    }
    if is_header_row_value(nama_clean) {
        return true;
    }
    // "No" column is non-numeric letter marker (like "FAKULTAS") → skip
    let no_clean = no_col.trim().to_uppercase();
    if no_clean == "NO" || no_clean == "NO." || no_clean == "NOMOR" {
        return true;
    }
    false
}

// ── Helpers ───────────────────────────────────────────────────────

fn slugify(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    s.nfc()
        .collect::<String>()
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c
            } else if c == ' ' || c == '-' || c == '_' {
                '-'
            } else {
                '\0'
            }
        })
        .filter(|&c| c != '\0')
        .collect::<String>()
        // collapse multiple dashes
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

fn title_case(s: &str) -> String {
    s.split_whitespace()
        .enumerate()
        .map(|(idx, word)| {
            let lower = word.to_lowercase();
            if idx > 0 && matches!(lower.as_str(), "dan" | "atau" | "di" | "ke") {
                return lower;
            }
            // Pertahankan singkatan pendek <= 3 huruf (mis. S1, D3, RPL, K3, IT)
            if word.len() <= 3 && word.chars().all(|c| c.is_uppercase() || c.is_ascii_digit()) {
                return word.to_string();
            }
            let mut c = word.chars();
            match c.next() {
                None => String::new(),
                Some(f) => f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

// ── Unit Tests ────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_fakultas() {
        assert_eq!(normalize_fakultas("FST"), "Fakultas Sains dan Teknologi");
        assert_eq!(normalize_fakultas("FEB"), "Fakultas Ekonomika dan Bisnis");
        assert_eq!(normalize_fakultas("FSH"), "Fakultas Sosial Humaniora");
        assert_eq!(normalize_fakultas("FKES"), "Fakultas Kesehatan");
        assert_eq!(normalize_fakultas("VOKASI"), "Fakultas Vokasi");
        assert_eq!(normalize_fakultas("fst"), "Fakultas Sains dan Teknologi");
        assert_eq!(
            normalize_fakultas("  FST  "),
            "Fakultas Sains dan Teknologi"
        );
        // Unknown → title case
        let unk = normalize_fakultas("Teknik Sipil");
        assert_eq!(unk, "Teknik Sipil");
    }

    #[test]
    fn test_normalize_prodi() {
        assert_eq!(normalize_prodi("S1 Fisio"), "S1 Fisioterapi");
        assert_eq!(normalize_prodi("D3 M.Keuangan"), "D3 Manajemen Keuangan");
        assert_eq!(
            normalize_prodi("S1 BK Inggris"),
            "S1 Bahasa dan Kebudayaan Inggris"
        );
        assert_eq!(normalize_prodi("D3 B. Inggris"), "D3 Bahasa Inggris");
        assert_eq!(
            normalize_prodi("S1 K3"),
            "S1 Keselamatan dan Kesehatan Kerja"
        );
    }

    #[test]
    fn test_clean_jabatan_fungsional() {
        assert_eq!(
            clean_jabatan_fungsional("Lektor 200/ 01 Juni 2025"),
            "Lektor"
        );
        assert_eq!(
            clean_jabatan_fungsional("Lektor_200/ 1 Desember 2025"),
            "Lektor"
        );
        assert_eq!(
            clean_jabatan_fungsional("Asisten Ahli_150/ 1 Juli 2021"),
            "Asisten Ahli"
        );
        assert_eq!(clean_jabatan_fungsional("Asisten Ahli"), "Asisten Ahli");
        assert_eq!(clean_jabatan_fungsional("Lektor Kepala"), "Lektor Kepala");
        assert_eq!(clean_jabatan_fungsional("TP"), "Tenaga Pengajar");
        assert_eq!(clean_jabatan_fungsional("PROFESOR"), "Profesor");
        assert_eq!(clean_jabatan_fungsional("-"), "");
        assert_eq!(clean_jabatan_fungsional(" - "), "");
    }

    #[test]
    fn test_normalize_person_name() {
        assert_eq!(
            normalize_person_name("Deni Lukmanul Hakim, S.Kom., M.Kom."),
            "deni lukmanul hakim"
        );
        assert_eq!(
            normalize_person_name("Fransisca Roosiana Kurniawati. S.E., M.Si."),
            "fransisca roosiana kurniawati"
        );
        assert_eq!(
            normalize_person_name("Dr. Ir. Dwi Poetra Sedjati, M.M."),
            "dwi poetra sedjati"
        );
        assert_eq!(
            normalize_person_name("Dr. Dwi Poetra Sedjati, M.M."),
            "dwi poetra sedjati"
        );
        assert_eq!(
            normalize_person_name("Imelda Gondo, S.Ak., M.Ak."),
            normalize_person_name("Imelda Gondo")
        );
        assert_eq!(
            normalize_person_name("Dr.RR Erna Sadiarti Budiningtyas, S.Sos., M.Sc."),
            normalize_person_name("Dr. RR Erna Sadiarti Budiningtyas, S.Sos., M.Sc.")
        );
        assert_eq!(
            normalize_person_name("Ftr. Lily Suryani, M.Kes."),
            "lily suryani"
        );
        assert_eq!(normalize_person_name("Drs. M. Sirod, M.Pd"), "m sirod");
    }

    #[test]
    fn test_evaluate_status() {
        let out_eval = evaluate_status("Dosen tetap (Pinjam NIDN)", "Out");
        assert!(!out_eval.is_active);
        assert!(out_eval.perlu_tinjauan);
        assert!(out_eval.is_pinjam_nidn);

        let msh = evaluate_status("msh butuh", "");
        assert!(msh.is_active);
        assert!(msh.perlu_tinjauan);

        let ft = evaluate_status("FT", "");
        assert!(ft.is_active);
        assert!(!ft.perlu_tinjauan);

        let nonaktif = evaluate_status("non aktif", "");
        assert!(!nonaktif.is_active);
        assert!(!nonaktif.perlu_tinjauan);
    }

    #[test]
    fn test_determine_is_active() {
        assert_eq!(determine_is_active("non aktif"), (false, false));
        assert_eq!(determine_is_active("Non Aktif"), (false, false));
        assert_eq!(determine_is_active("aktif"), (true, false));
        assert_eq!(determine_is_active(""), (true, false));
        assert_eq!(determine_is_active("FT"), (true, false));
        assert_eq!(determine_is_active("msh butuh"), (true, true)); // ambiguous
        assert_eq!(determine_is_active("3"), (true, true)); // ambiguous (nomor urut)
        assert_eq!(determine_is_active("pensiun"), (false, false));
    }

    #[test]
    fn test_make_source_key_with_nidn() {
        assert_eq!(
            make_source_key(Some("1234567890"), "Dr. Test Nama", "S1 Informatika"),
            "1234567890"
        );
    }

    #[test]
    fn test_make_source_key_without_nidn() {
        let key = make_source_key(None, "Dr. Test Nama", "S1 Informatika");
        assert_eq!(key, "dr-test-nama|s1-informatika");
    }

    #[test]
    fn test_make_source_key_empty_nidn() {
        let key = make_source_key(Some(""), "Budi Santoso M.T.", "S1 Teknik Mesin");
        assert_eq!(key, "budi-santoso-mt|s1-teknik-mesin");
    }

    #[test]
    fn test_should_skip_row() {
        assert!(should_skip_row("", "1"));
        assert!(should_skip_row("FAKULTAS", ""));
        assert!(should_skip_row("Total", ""));
        assert!(!should_skip_row("Dr. Budi Santoso", "1"));
    }

    #[test]
    fn test_forward_fill() {
        let mut ff = ForwardFill::default();
        ff.fill_fakultas("FST");
        ff.fill_prodi("S1 Informatika");
        // Merged cell → kosong → kembalikan nilai sebelumnya
        assert_eq!(ff.fill_fakultas(""), "FST");
        assert_eq!(ff.fill_prodi(""), "S1 Informatika");
        // Nilai baru menimpa
        ff.fill_fakultas("FEB");
        assert_eq!(ff.fill_fakultas(""), "FEB");
    }

    #[test]
    fn test_clean_jabatan_and_canonical_fakultas() {
        assert_eq!(clean_jabatan_fungsional("Lektor-300/1 Jan 2024"), "Lektor");
        assert_eq!(clean_jabatan_fungsional("Lektor-300/1"), "Lektor");
        assert_eq!(
            clean_jabatan_fungsional("Asisten Ahli-150/1 Mei 2024"),
            "Asisten Ahli"
        );
        assert_eq!(
            canonical_fakultas_for_prodi("S1 Fisioterapi"),
            Some("Fakultas Kesehatan")
        );
        assert_eq!(
            canonical_fakultas_for_prodi("S1 K3"),
            Some("Fakultas Kesehatan")
        );
        assert_eq!(
            canonical_fakultas_for_prodi("S1 Informatika"),
            Some("Fakultas Sains dan Teknologi")
        );
        assert!(is_valid_email("dosen@upitra.ac.id"));
        assert!(!is_valid_email("bukan-email"));
        assert!(!is_valid_email("spasi @upitra.ac.id"));
    }

    #[test]
    fn test_is_header_row_value() {
        assert!(is_header_row_value("FAKULTAS"));
        assert!(is_header_row_value("Total"));
        assert!(is_header_row_value("JUMLAH DOSEN"));
        assert!(!is_header_row_value("Dr. Budi"));
    }

    #[test]
    fn test_unit_kerja_mapping_and_fakultas_detection() {
        assert!(is_fakultas_name("FST"));
        assert!(is_fakultas_name("Fakultas Sains dan Teknologi"));
        assert!(is_fakultas_name("Fakultas Vokasi"));
        assert!(!is_fakultas_name("BAUK"));
        assert!(!is_fakultas_name("Biro Akademik"));

        let empty_map = HashMap::new();
        assert_eq!(
            normalize_unit_kerja_with_map("  BAUK \n ", &empty_map),
            "BAUK"
        );
        assert_eq!(
            normalize_unit_kerja_with_map("Biro   Akademik", &empty_map),
            "Biro Akademik"
        );

        let mut custom = HashMap::new();
        custom.insert("LPPM".to_string(), "LPPM UPITRA".to_string());
        assert_eq!(
            normalize_unit_kerja_with_map("lppm", &custom),
            "LPPM UPITRA"
        );
        assert_eq!(normalize_unit_kerja_with_map("BAUK", &custom), "BAUK");
    }
}
