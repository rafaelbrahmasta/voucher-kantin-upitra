use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, Timelike, Utc};
use sqlx::{PgPool, Row};

use crate::config::Config;
use crate::crypto;
use crate::db::{self, EnqueueOutboxInput};
use crate::employee_normalization::is_valid_email;
use crate::mail::template::{
    build_voucher_email_html, build_voucher_email_text, generate_qr_png_base64, VoucherEmailData,
};
use crate::simpeg_client::{SimpegClient, SimpegVoucherHarianData};

#[derive(Clone, Debug, serde::Serialize)]
pub struct IssueSummary {
    pub date: String,
    pub total_staff: usize,
    pub issued_count: usize,
    pub skipped_count: usize,
    pub failed_count: usize,
    pub skipped_holiday_or_weekend: bool,
    pub message: String,
    pub details: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssueScope {
    /// Hanya staf yang secara eksplisit diaktifkan `auto_issue = true` (dipakai scheduler latar belakang).
    AutoSchedulerOnly,
    /// Semua staf aktif (`is_active = true`) (dipakai tombol terbitkan manual & CLI).
    ManualAllActive,
}

/// Menentukan apakah waktu WIB berada dalam jendela auto-scheduler hari kerja:
/// Senin-Jumat, mulai pukul 09:55 WIB sampai sebelum 16:00 WIB (menit >= 9*60+55 dan < 16*60).
pub fn is_auto_issue_window_wib(now_wib: DateTime<FixedOffset>) -> bool {
    let is_weekday =
        now_wib.weekday() != chrono::Weekday::Sat && now_wib.weekday() != chrono::Weekday::Sun;
    let minute_of_day = now_wib.hour() * 60 + now_wib.minute();
    is_weekday && ((9 * 60 + 55)..(16 * 60)).contains(&minute_of_day)
}

/// Menghitung jam berlaku voucher.
/// Normal: 10:00 – 16:00 WIB. Saat `demo_mode = true`: 00:00 – 23:59:59 WIB (berlaku 24 jam).
pub fn calculate_voucher_validity_for_mode(
    date: NaiveDate,
    demo_mode: bool,
) -> (DateTime<Utc>, DateTime<Utc>) {
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let (from_hms, to_hms) = if demo_mode {
        ((0, 0, 0), (23, 59, 59))
    } else {
        ((10, 0, 0), (16, 0, 0))
    };
    let valid_from = date
        .and_hms_opt(from_hms.0, from_hms.1, from_hms.2)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap()
        .with_timezone(&Utc);
    let valid_until = date
        .and_hms_opt(to_hms.0, to_hms.1, to_hms.2)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap()
        .with_timezone(&Utc);
    (valid_from, valid_until)
}

/// Menghitung jam berlaku voucher (10:00 s.d 16:00 WIB dikonversi ke UTC)
pub fn calculate_voucher_validity(date: NaiveDate) -> (DateTime<Utc>, DateTime<Utc>) {
    calculate_voucher_validity_for_mode(date, false)
}

struct GeneratedVoucher {
    token_hash: Vec<u8>,
    qr_payload: String,
    short_code: String,
    short_code_hash: Vec<u8>,
}

fn generate_voucher_crypto(cfg: &Config, date_str: &str) -> GeneratedVoucher {
    let token = crypto::generate_token();
    let token_hash = crypto::hash_token(&token);
    let qr_payload = crypto::create_qr_payload(&cfg.qr_key, &token);

    let short_code = crypto::generate_short_code();
    let raw_code = short_code.replace(['-', ' '], "");
    let short_code_hash = crypto::short_code_hash(&cfg.short_key, date_str, &raw_code);

    GeneratedVoucher {
        token_hash,
        qr_payload,
        short_code,
        short_code_hash,
    }
}

struct IssueVoucherTarget<'a> {
    existing_voucher_id: Option<i64>,
    explicit_resend: bool,
    employee_id: Option<i64>,
    staff_id: i64,
    staff_name: &'a str,
    staff_email: &'a str,
    date: NaiveDate,
    amount: i32,
}

/// Hasil penerbitan voucher yang menyertakan nilai PLAINTEXT (kode pendek & payload QR)
/// agar dapat langsung ditampilkan oleh UI admin sesaat setelah diterbitkan.
#[derive(Clone, Debug)]
pub struct IssueOutcome {
    pub voucher_id: i64,
    pub queued_ok: bool,
    pub short_code: String,
    pub qr_payload: String,
}

/// Helper privat terpusat: membuat/memutar token voucher di DB dan memasukkan tugas pengiriman ke `email_outbox`
/// dalam satu transaksi database (cepat, tidak memanggil Graph API di dalam transaksi).
async fn issue_or_regenerate_voucher_to_outbox(
    pool: &PgPool,
    cfg: &Config,
    target: IssueVoucherTarget<'_>,
) -> Result<IssueOutcome, String> {
    let date_str = target.date.format("%Y-%m-%d").to_string();
    let (valid_from, valid_until) = calculate_voucher_validity_for_mode(target.date, cfg.demo_mode);
    let g = generate_voucher_crypto(cfg, &date_str);
    let safe_amount = if target.amount > 0 {
        target.amount
    } else {
        5000
    };

    let mut tx = pool
        .begin()
        .await
        .map_err(|e| format!("Gagal memulai transaksi penerbitan voucher: {}", e))?;

    let voucher_id = if let Some(target_id) = target.existing_voucher_id {
        let upd_sql = r#"
            UPDATE vouchers
            SET token_hash = $1, short_code_hash = $2, short_code = NULL, qr_payload = NULL,
                valid_from = $3, valid_until = $4, email_sent_at = NULL, amount = $5
            WHERE id = $6 AND status = 'issued'
        "#;
        let res = sqlx::query(upd_sql)
            .bind(&g.token_hash)
            .bind(&g.short_code_hash)
            .bind(valid_from)
            .bind(valid_until)
            .bind(safe_amount)
            .bind(target_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| format!("Gagal update voucher retry #{}: {}", target_id, e))?;

        if res.rows_affected() == 0 {
            return Err("Voucher tidak ditemukan atau tidak berstatus 'issued'".to_string());
        }
        target_id
    } else {
        let ins_sql = r#"
            INSERT INTO vouchers (
                staff_id, employee_id, voucher_date, amount, token_hash, short_code_hash,
                short_code, qr_payload, valid_from, valid_until, status, email_sent_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, NULL, NULL, $7, $8, 'issued', NULL)
            RETURNING id
        "#;
        sqlx::query_scalar(ins_sql)
            .bind(target.staff_id)
            .bind(target.employee_id)
            .bind(target.date)
            .bind(safe_amount)
            .bind(&g.token_hash)
            .bind(&g.short_code_hash)
            .bind(valid_from)
            .bind(valid_until)
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| format!("Gagal insert voucher: {}", e))?
    };

    // Jika ini pengiriman ulang / retry token baru, batalkan antrean lama yang belum sent
    // agar tidak mengirim token lama yang sudah tidak valid.
    if target.existing_voucher_id.is_some() {
        sqlx::query(
            r#"
            UPDATE email_outbox
            SET status = 'skipped',
                sending_started_at = NULL,
                last_error = 'Digantikan oleh permintaan penerbitan/kirim ulang token baru'
            WHERE voucher_id = $1
              AND status IN ('pending', 'failed')
            "#,
        )
        .bind(voucher_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("Gagal menandai outbox lama: {}", e))?;
    }

    let trimmed_email = target.staff_email.trim().to_lowercase();
    let email_valid = is_valid_email(&trimmed_email);

    let (
        status,
        to_email,
        subject,
        html_body,
        text_body,
        inline_b64,
        inline_cid,
        err_note,
        queued_ok,
    ) = if email_valid {
        let qr_b64 = generate_qr_png_base64(&g.qr_payload)?;
        let data = VoucherEmailData {
            staff_name: target.staff_name,
            staff_email: &trimmed_email,
            date_str: &date_str,
            qr_payload: &g.qr_payload,
            short_code: &g.short_code,
        };
        let helpdesk = cfg.mail_helpdesk_contact.as_deref();
        let html = build_voucher_email_html(&data, helpdesk);
        let txt = build_voucher_email_text(&data, helpdesk);
        let subj = format!("Voucher Makan Kantin UPITRA - {}", date_str);
        (
            "pending",
            trimmed_email.clone(),
            subj,
            html,
            txt,
            Some(qr_b64),
            Some("voucher-qr".to_string()),
            String::new(),
            true,
        )
    } else {
        (
            "skipped",
            trimmed_email.clone(),
            format!(
                "Voucher Makan Kantin UPITRA - {} (Email Tidak Tersedia)",
                date_str
            ),
            String::new(),
            String::new(),
            None,
            None,
            "Pegawai belum memiliki alamat email yang valid di sistem".to_string(),
            false,
        )
    };

    let idempotency_key = if target.existing_voucher_id.is_none() {
        format!("voucher:{}:init", voucher_id)
    } else if target.explicit_resend {
        let nanos = Utc::now().timestamp_nanos_opt().unwrap_or(0);
        format!("voucher:{}:resend:{}", voucher_id, nanos)
    } else {
        let nanos = Utc::now().timestamp_nanos_opt().unwrap_or(0);
        format!("voucher:{}:retry:{}", voucher_id, nanos)
    };

    let outbox_in = EnqueueOutboxInput {
        employee_id: target.employee_id,
        staff_id: Some(target.staff_id),
        voucher_id: Some(voucher_id),
        to_email,
        subject,
        body: html_body,
        body_text: text_body,
        inline_png_b64: inline_b64,
        inline_cid,
        status: status.to_string(),
        last_error: err_note,
        provider: cfg.mail_provider.clone(),
        idempotency_key,
    };

    let inserted_id = db::enqueue_email_outbox_tx(&mut tx, &outbox_in)
        .await
        .map_err(|e| format!("Gagal memasukkan email ke antrean outbox: {}", e))?;

    tx.commit()
        .await
        .map_err(|e| format!("Gagal commit transaksi voucher & outbox: {}", e))?;

    let _ = inserted_id;

    Ok(IssueOutcome {
        voucher_id,
        queued_ok,
        short_code: g.short_code,
        qr_payload: g.qr_payload,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct StaffCandidate {
    id: i64,
    employee_id: Option<i64>,
    nip: String,
    name: String,
    email: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PlannedIssueTarget {
    staff_id: i64,
    employee_id: Option<i64>,
    nip: String,
    display_name: String,
    target_email: String,
    nominal: i32,
}

#[derive(Debug, PartialEq, Eq)]
enum SimpegIssuancePlan {
    Disabled {
        total_items: usize,
        message: String,
    },
    Active {
        total_items: usize,
        targets: Vec<PlannedIssueTarget>,
        skip_logs: Vec<String>,
    },
}

fn format_rupiah(amount: i32) -> String {
    let neg = amount < 0;
    let digits = amount.unsigned_abs().to_string();
    let mut out = String::new();
    for (idx, ch) in digits.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            out.push('.');
        }
        out.push(ch);
    }
    let formatted: String = out.chars().rev().collect();
    if neg {
        format!("-Rp {}", formatted)
    } else {
        format!("Rp {}", formatted)
    }
}

fn format_skip_log(nama: &str, nik: Option<&str>, alasan: &str) -> String {
    let nik_label = nik
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("null");
    format!(
        "⏭️ SKIP [{}] (NIK: {})\n   Alasan: {}",
        nama, nik_label, alasan
    )
}

fn format_issue_log(nama: &str, nik: &str, email: &str, nominal: i32) -> String {
    format!(
        "✅ ISSUE [{}] (NIK: {})\n   Email: {} | Nominal: {}",
        nama,
        nik,
        email,
        format_rupiah(nominal)
    )
}

/// Mengambil data voucher harian dari SIMPEG sesuai kebijakan fail-open/fail-closed.
/// Mengembalikan `(Some(data), None)` jika SIMPEG berhasil, `(None, None)` jika nonaktif,
/// atau `(None, Some(peringatan))` jika gagal dalam mode `fail_open = true`.
async fn load_simpeg_voucher_harian(
    cfg: &Config,
) -> Result<(Option<SimpegVoucherHarianData>, Option<String>), String> {
    if !cfg.simpeg_enabled {
        return Ok((None, None));
    }

    tracing::info!(
        "📡 SIMPEG enabled, mengambil data dari {}",
        cfg.simpeg_base_url
    );

    let result = match SimpegClient::from_config(cfg) {
        Ok(client) => client.get_voucher_harian().await,
        Err(e) => Err(e),
    };

    match result {
        Ok(data) => {
            tracing::info!(
                "✅ SIMPEG: {} pegawai, {} eligible (tanggal={}, aktif={}, items={})",
                data.summary.total_pegawai,
                data.summary.eligible_voucher,
                data.tanggal,
                data.config.aktif,
                data.items.len()
            );
            Ok((Some(data), None))
        }
        Err(e) if cfg.simpeg_fail_open => {
            let warn_msg = format!(
                "⚠️ SIMPEG error: {}. Fallback fail-open: terbitkan semua staf aktif lokal.",
                e
            );
            tracing::warn!("{}", warn_msg);
            Ok((None, Some(warn_msg)))
        }
        Err(e) => {
            tracing::error!("❌ SIMPEG error dan FAIL_OPEN=false: {}", e);
            Err(format!("SIMPEG error dan FAIL_OPEN=false: {}", e))
        }
    }
}

/// Memetakan dan memfilter item SIMPEG terhadap daftar staf lokal (`staff.nip` ada di `HashSet` NIK eligible SIMPEG).
fn plan_simpeg_issuance(
    data: &SimpegVoucherHarianData,
    staff_rows: &[StaffCandidate],
) -> SimpegIssuancePlan {
    if !data.config.aktif {
        return SimpegIssuancePlan::Disabled {
            total_items: data.items.len(),
            message: "SIMPEG voucher dinonaktifkan".to_string(),
        };
    }

    let mut staff_by_nip: HashMap<&str, &StaffCandidate> = HashMap::new();
    for s in staff_rows {
        let nip = s.nip.trim();
        if !nip.is_empty() {
            staff_by_nip.insert(nip, s);
        }
    }

    let mut eligible_niks: HashSet<String> = HashSet::new();
    let mut eligible_item_by_nik: HashMap<&str, &crate::simpeg_client::SimpegVoucherItem> =
        HashMap::new();
    let mut skip_logs = Vec::new();

    for item in &data.items {
        let nama = if item.nama_lengkap.trim().is_empty() {
            "Tanpa Nama"
        } else {
            item.nama_lengkap.trim()
        };

        let Some(nik) = item.nik.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            skip_logs.push(format_skip_log(nama, None, "NIK tidak ada di SIMPEG"));
            continue;
        };

        if !item.dapat_voucher {
            let alasan = item
                .alasan
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Tidak memenuhi syarat voucher di SIMPEG");
            skip_logs.push(format_skip_log(nama, Some(nik), alasan));
            continue;
        }

        if !staff_by_nip.contains_key(nik) {
            skip_logs.push(format_skip_log(
                nama,
                Some(nik),
                "Staf tidak terdaftar di voucher kantin",
            ));
            continue;
        }

        if !eligible_niks.insert(nik.to_string()) {
            skip_logs.push(format_skip_log(
                nama,
                Some(nik),
                "Duplikat NIK pada respons SIMPEG",
            ));
            continue;
        }

        eligible_item_by_nik.insert(nik, item);
    }

    let mut seen_staff_ids: HashSet<i64> = HashSet::new();
    let mut targets = Vec::new();

    // Filter loop staf lokal menggunakan HashSet NIK eligible dari SIMPEG
    for staff in staff_rows {
        let nip = staff.nip.trim();
        if nip.is_empty() || !eligible_niks.contains(nip) {
            continue;
        }
        let Some(item) = eligible_item_by_nik.get(nip).copied() else {
            continue;
        };
        if !seen_staff_ids.insert(staff.id) {
            continue;
        }

        let nama = if item.nama_lengkap.trim().is_empty() {
            staff.name.trim()
        } else {
            item.nama_lengkap.trim()
        };

        let target_email = item
            .email
            .as_deref()
            .map(str::trim)
            .filter(|e| !e.is_empty() && is_valid_email(e))
            .unwrap_or(staff.email.trim())
            .to_string();

        let nominal = if item.nominal_voucher > 0 {
            item.nominal_voucher
        } else if data.config.nominal_per_hari > 0 {
            data.config.nominal_per_hari
        } else {
            5000
        };

        targets.push(PlannedIssueTarget {
            staff_id: staff.id,
            employee_id: staff.employee_id,
            nip: nip.to_string(),
            display_name: nama.to_string(),
            target_email,
            nominal,
        });
    }

    SimpegIssuancePlan::Active {
        total_items: data.items.len(),
        targets,
        skip_logs,
    }
}

type ExistingVoucherRow = Option<(i64, Option<DateTime<Utc>>, String)>;

#[derive(Default)]
struct IssueRunStats {
    issued_count: usize,
    skipped_count: usize,
    failed_count: usize,
    details: Vec<String>,
}

async fn process_issue_target(
    pool: &PgPool,
    cfg: &Config,
    date: NaiveDate,
    resend: bool,
    target: &PlannedIssueTarget,
    from_simpeg: bool,
    stats: &mut IssueRunStats,
) {
    let existing_res: Result<ExistingVoucherRow, _> = sqlx::query_as(
        "SELECT id, email_sent_at, status::text FROM vouchers WHERE staff_id = $1 AND voucher_date = $2",
    )
    .bind(target.staff_id)
    .bind(date)
    .fetch_optional(pool)
    .await;

    let existing = match existing_res {
        Ok(opt) => opt,
        Err(e) => {
            stats.failed_count += 1;
            stats.details.push(format!(
                "Gagal: {} - Gagal cek voucher: {}",
                target.display_name, e
            ));
            return;
        }
    };

    let (target_voucher_id, is_retry) = if let Some((vid, email_sent_at, status_str)) = existing {
        if status_str != "issued" {
            stats.skipped_count += 1;
            let msg = if from_simpeg {
                format_skip_log(
                    &target.display_name,
                    Some(&target.nip),
                    &format!("Voucher hari ini sudah berstatus '{}'", status_str),
                )
            } else {
                format!(
                    "Lewati: {} ({}) voucher hari ini berstatus '{}'",
                    target.display_name, target.target_email, status_str
                )
            };
            if from_simpeg {
                tracing::info!("{}", msg);
            }
            stats.details.push(msg);
            return;
        }
        if email_sent_at.is_some() {
            if !resend {
                stats.skipped_count += 1;
                let msg = if from_simpeg {
                    format_skip_log(
                        &target.display_name,
                        Some(&target.nip),
                        "Sudah menerima voucher aktif hari ini",
                    )
                } else {
                    format!(
                        "Lewati: {} ({}) sudah menerima voucher aktif hari ini",
                        target.display_name, target.target_email
                    )
                };
                if from_simpeg {
                    tracing::info!("{}", msg);
                }
                stats.details.push(msg);
                return;
            }
            (Some(vid), true)
        } else {
            // Jangan menggandakan email jika sudah ada baris outbox 'pending'/'sending'/'sent' untuk voucher ini,
            // kecuali explicit resend=true atau sebelumnya gagal permanen ('failed').
            let active_outbox: Option<String> = sqlx::query_scalar(
                r#"
                SELECT status::text
                FROM email_outbox
                WHERE voucher_id = $1
                  AND status IN ('pending', 'sending', 'sent')
                ORDER BY id DESC
                LIMIT 1
                "#,
            )
            .bind(vid)
            .fetch_optional(pool)
            .await
            .unwrap_or(None);

            if let Some(st) = active_outbox {
                if !resend {
                    stats.skipped_count += 1;
                    let msg = if from_simpeg {
                        format_skip_log(
                            &target.display_name,
                            Some(&target.nip),
                            &format!("Email voucher sudah dalam status '{}'", st),
                        )
                    } else {
                        format!(
                            "Lewati: {} ({}) email voucher sudah dalam status '{}'",
                            target.display_name, target.target_email, st
                        )
                    };
                    if from_simpeg {
                        tracing::info!("{}", msg);
                    }
                    stats.details.push(msg);
                    return;
                }
            }
            (Some(vid), true)
        }
    } else {
        (None, false)
    };

    match issue_or_regenerate_voucher_to_outbox(
        pool,
        cfg,
        IssueVoucherTarget {
            existing_voucher_id: target_voucher_id,
            explicit_resend: resend,
            employee_id: target.employee_id,
            staff_id: target.staff_id,
            staff_name: &target.display_name,
            staff_email: &target.target_email,
            date,
            amount: target.nominal,
        },
    )
    .await
    {
        Ok(outcome) => {
            let voucher_id = outcome.voucher_id;
            let queued_ok = outcome.queued_ok;
            stats.issued_count += 1;
            if from_simpeg {
                let msg = format_issue_log(
                    &target.display_name,
                    &target.nip,
                    &target.target_email,
                    target.nominal,
                );
                tracing::info!("{}", msg);
                stats.details.push(msg);
            } else {
                let action_tag = if is_retry { "Kirim Ulang" } else { "Terbit" };
                let mail_note = if queued_ok {
                    "Masuk Antrean Outbox"
                } else {
                    "Email Dilewati (alamat kosong/tidak valid)"
                };
                stats.details.push(format!(
                    "Voucher #{} [{}] ({}, {}) -> {} ({})",
                    voucher_id,
                    format_rupiah(target.nominal),
                    action_tag,
                    mail_note,
                    target.display_name,
                    target.target_email
                ));
            }
        }
        Err(e) => {
            stats.failed_count += 1;
            stats
                .details
                .push(format!("Gagal: {} - {}", target.display_name, e));
        }
    }
}

/// Mode eksekusi CLI `issue_vouchers` berdasarkan flag manual dan konfigurasi `VOUCHER_AUTO_ISSUE_ENABLED`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CliIssueMode {
    /// Tanpa flag manual dan `VOUCHER_AUTO_ISSUE_ENABLED=false`: dilewati tanpa menerbitkan.
    AutoDisabled,
    /// Tanpa flag manual dan `VOUCHER_AUTO_ISSUE_ENABLED=true`: hanya staf `auto_issue = true`.
    AutoOnly,
    /// Ada `--force` atau `--resend`: terbit manual ke semua staf aktif.
    ManualAllActive,
}

/// Menentukan mode CLI `issue_vouchers`.
/// Hanya `--force` atau `--resend` yang dianggap opsi manual; tanpa flag atau hanya `--date`
/// tetap mode otomatis dan wajib mematuhi `VOUCHER_AUTO_ISSUE_ENABLED`.
pub fn resolve_cli_issue_mode(
    auto_issue_enabled: bool,
    force: bool,
    resend: bool,
) -> CliIssueMode {
    if force || resend {
        CliIssueMode::ManualAllActive
    } else if auto_issue_enabled {
        CliIssueMode::AutoOnly
    } else {
        CliIssueMode::AutoDisabled
    }
}

/// Menjalankan penerbitan untuk CLI `issue_vouchers`:
/// - `Ok(None)` bila mode otomatis dan `VOUCHER_AUTO_ISSUE_ENABLED=false` (dilewati aman).
/// - Mode otomatis memproses hanya staf `is_active = true AND auto_issue = true` tanpa `force`/`resend`.
/// - Mode manual (`force` atau `resend`) memproses semua staf aktif.
pub async fn run_cli_issue_vouchers(
    pool: &PgPool,
    cfg: &Config,
    target_date: Option<NaiveDate>,
    force: bool,
    resend: bool,
) -> Result<Option<IssueSummary>, String> {
    match resolve_cli_issue_mode(cfg.voucher_auto_issue_enabled, force, resend) {
        CliIssueMode::AutoDisabled => Ok(None),
        CliIssueMode::AutoOnly => run_auto_issue_vouchers(pool, cfg, target_date)
            .await
            .map(Some),
        CliIssueMode::ManualAllActive => run_issue_vouchers(pool, cfg, target_date, force, resend)
            .await
            .map(Some),
    }
}

pub async fn run_issue_vouchers(
    pool: &PgPool,
    cfg: &Config,
    target_date: Option<NaiveDate>,
    force: bool,
    resend: bool,
) -> Result<IssueSummary, String> {
    run_issue_vouchers_with_scope(
        pool,
        cfg,
        target_date,
        force,
        resend,
        IssueScope::ManualAllActive,
    )
    .await
}

/// Jalur khusus penjadwal otomatis: hanya memproses `staff WHERE is_active = true AND auto_issue = true`.
pub async fn run_auto_issue_vouchers(
    pool: &PgPool,
    cfg: &Config,
    target_date: Option<NaiveDate>,
) -> Result<IssueSummary, String> {
    run_issue_vouchers_with_scope(
        pool,
        cfg,
        target_date,
        false,
        false,
        IssueScope::AutoSchedulerOnly,
    )
    .await
}

pub async fn run_issue_vouchers_with_scope(
    pool: &PgPool,
    cfg: &Config,
    target_date: Option<NaiveDate>,
    force: bool,
    resend: bool,
    scope: IssueScope,
) -> Result<IssueSummary, String> {
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let date = target_date.unwrap_or_else(|| Utc::now().with_timezone(&wib).date_naive());
    let date_str = date.format("%Y-%m-%d").to_string();

    // 1. Cek apakah akhir pekan (Sabtu / Minggu)
    let is_weekend =
        date.weekday() == chrono::Weekday::Sat || date.weekday() == chrono::Weekday::Sun;

    // 2. Cek apakah terdaftar di tabel hari libur (holidays)
    let holiday_check: Option<String> =
        sqlx::query_scalar("SELECT description FROM holidays WHERE date = $1")
            .bind(date)
            .fetch_optional(pool)
            .await
            .map_err(|e| format!("Gagal memeriksa tabel holidays: {}", e))?;

    if (is_weekend || holiday_check.is_some()) && !force {
        let reason = if is_weekend {
            "Akhir Pekan (Sabtu/Minggu)"
        } else {
            holiday_check.as_deref().unwrap_or("Hari Libur Nasional")
        };
        return Ok(IssueSummary {
            date: date_str.clone(),
            total_staff: 0,
            issued_count: 0,
            skipped_count: 0,
            failed_count: 0,
            skipped_holiday_or_weekend: true,
            message: format!(
                "Penerbitan voucher dilewati: tanggal {} adalah {}",
                date_str, reason
            ),
            details: vec![format!("Tanggal {} adalah {}", date_str, reason)],
        });
    }

    // 3. Jika integrasi SIMPEG aktif, ambil data voucher harian dari SIMPEG di awal
    let (simpeg_data, simpeg_fallback_warning) = load_simpeg_voucher_harian(cfg).await?;

    // 4. Ambil penerima dari tabel staff sesuai scope (AutoSchedulerOnly memfilter auto_issue = true)
    let staff_sql = match scope {
        IssueScope::AutoSchedulerOnly => {
            "SELECT id, employee_id, COALESCE(nip, '') AS nip, name, email FROM staff WHERE is_active = true AND auto_issue = true ORDER BY id"
        }
        IssueScope::ManualAllActive => {
            "SELECT id, employee_id, COALESCE(nip, '') AS nip, name, email FROM staff WHERE is_active = true ORDER BY id"
        }
    };

    let staff_rows: Vec<StaffCandidate> = sqlx::query(staff_sql)
        .fetch_all(pool)
        .await
        .map_err(|e| format!("Gagal membaca data staff: {}", e))?
        .into_iter()
        .map(|s| StaffCandidate {
            id: s.get("id"),
            employee_id: s.get("employee_id"),
            nip: s.get("nip"),
            name: s.get("name"),
            email: s.get("email"),
        })
        .collect();

    let mut stats = IssueRunStats::default();
    if let Some(ref warn_msg) = simpeg_fallback_warning {
        stats.details.push(warn_msg.clone());
    }
    let total_staff: usize;

    if let Some(ref data) = simpeg_data {
        match plan_simpeg_issuance(data, &staff_rows) {
            SimpegIssuancePlan::Disabled {
                total_items,
                message,
            } => {
                tracing::info!("⏸️ SIMPEG voucher dinonaktifkan. Skip semua penerbitan.");
                return Ok(IssueSummary {
                    date: date_str,
                    total_staff: total_items,
                    issued_count: 0,
                    skipped_count: total_items,
                    failed_count: 0,
                    skipped_holiday_or_weekend: false,
                    message: message.clone(),
                    details: vec![message],
                });
            }
            SimpegIssuancePlan::Active {
                total_items,
                targets,
                skip_logs,
            } => {
                total_staff = total_items;
                for log_line in skip_logs {
                    tracing::info!("{}", log_line);
                    stats.skipped_count += 1;
                    stats.details.push(log_line);
                }

                for target in &targets {
                    process_issue_target(pool, cfg, date, resend, target, true, &mut stats).await;
                }
            }
        }
    } else {
        total_staff = staff_rows.len();
        for s in &staff_rows {
            let target = PlannedIssueTarget {
                staff_id: s.id,
                employee_id: s.employee_id,
                nip: s.nip.clone(),
                display_name: s.name.clone(),
                target_email: s.email.clone(),
                nominal: 5000,
            };
            process_issue_target(pool, cfg, date, resend, &target, false, &mut stats).await;
        }
    }

    let message = match simpeg_fallback_warning {
        Some(warn_msg) => format!(
            "{} -> {} diterbitkan, {} dilewati, {} gagal (total {} staf lokal).",
            warn_msg, stats.issued_count, stats.skipped_count, stats.failed_count, total_staff
        ),
        None => format!(
            "Penerbitan voucher selesai untuk tanggal {}: {} diterbitkan, {} dilewati, {} gagal (total {} staf target).",
            date_str, stats.issued_count, stats.skipped_count, stats.failed_count, total_staff
        ),
    };

    Ok(IssueSummary {
        date: date_str,
        total_staff,
        issued_count: stats.issued_count,
        skipped_count: stats.skipped_count,
        failed_count: stats.failed_count,
        skipped_holiday_or_weekend: false,
        message,
        details: stats.details,
    })
}

/// Preview / dry-run integrasi SIMPEG terhadap daftar staf aktif lokal tanpa menulis ke database.
/// Dipakai oleh CLI `issue_vouchers --simpeg-preview`.
pub async fn run_simpeg_preview(
    pool: &PgPool,
    cfg: &Config,
    target_date: Option<NaiveDate>,
    resend: bool,
) -> Result<IssueSummary, String> {
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let date = target_date.unwrap_or_else(|| Utc::now().with_timezone(&wib).date_naive());
    let date_str = date.format("%Y-%m-%d").to_string();

    if !cfg.simpeg_enabled {
        tracing::warn!(
            "⚠️ SIMPEG_ENABLED=false di .env, namun --simpeg-preview tetap menguji koneksi ke {}",
            cfg.simpeg_base_url
        );
    }

    tracing::info!(
        "📡 SIMPEG enabled, mengambil seluruh data harian dari {} (mode preview / dry-run)",
        cfg.simpeg_base_url
    );

    let client = SimpegClient::from_config(cfg)?;
    let data = client.get_voucher_harian_all().await?;

    tracing::info!(
        "✅ SIMPEG: {} pegawai, {} eligible, {} terlambat, {} belum hadir/izin (tanggal={}, aktif={}, items={})",
        data.summary.total_pegawai,
        data.summary.eligible_voucher,
        data.summary.terlambat,
        data.summary.belum_hadir_atau_izin,
        data.tanggal,
        data.config.aktif,
        data.items.len()
    );

    let staff_rows: Vec<StaffCandidate> = sqlx::query(
        "SELECT id, employee_id, COALESCE(nip, '') AS nip, name, email FROM staff WHERE is_active = true ORDER BY id",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| format!("Gagal membaca data staff: {}", e))?
    .into_iter()
    .map(|s| StaffCandidate {
        id: s.get("id"),
        employee_id: s.get("employee_id"),
        nip: s.get("nip"),
        name: s.get("name"),
        email: s.get("email"),
    })
    .collect();

    let local_with_nip = staff_rows.iter().filter(|s| !s.nip.trim().is_empty()).count();
    tracing::info!(
        "👥 Staf aktif lokal di database: {} total ({} memiliki NIP/NIK)",
        staff_rows.len(),
        local_with_nip
    );

    match plan_simpeg_issuance(&data, &staff_rows) {
        SimpegIssuancePlan::Disabled {
            total_items,
            message,
        } => {
            tracing::info!("⏸️ SIMPEG voucher dinonaktifkan. Skip semua penerbitan.");
            Ok(IssueSummary {
                date: date_str,
                total_staff: total_items,
                issued_count: 0,
                skipped_count: total_items,
                failed_count: 0,
                skipped_holiday_or_weekend: false,
                message: format!("[SIMPEG PREVIEW] {}", message),
                details: vec![message],
            })
        }
        SimpegIssuancePlan::Active {
            total_items,
            targets,
            skip_logs,
        } => {
            let mut stats = IssueRunStats::default();
            for log_line in skip_logs {
                tracing::info!("{}", log_line);
                stats.skipped_count += 1;
                stats.details.push(log_line);
            }

            let matched_staff_ids: HashSet<i64> = targets.iter().map(|t| t.staff_id).collect();
            let simpeg_niks: HashSet<String> = data
                .items
                .iter()
                .filter_map(|it| it.nik.as_deref().map(str::trim).filter(|s| !s.is_empty()))
                .map(str::to_string)
                .collect();

            for local in &staff_rows {
                if matched_staff_ids.contains(&local.id) {
                    continue;
                }
                let local_nip = local.nip.trim();
                if local_nip.is_empty() {
                    let msg = format_skip_log(
                        &local.name,
                        None,
                        "Staf lokal tidak memiliki NIP/NIK untuk dicocokkan dengan SIMPEG",
                    );
                    tracing::info!("{}", msg);
                    stats.skipped_count += 1;
                    stats.details.push(msg);
                } else if !simpeg_niks.contains(local_nip) {
                    let msg = format_skip_log(
                        &local.name,
                        Some(local_nip),
                        "Tidak ada pada daftar eligible SIMPEG hari ini",
                    );
                    tracing::info!("{}", msg);
                    stats.skipped_count += 1;
                    stats.details.push(msg);
                }
            }

            for target in &targets {
                let existing_res: Result<ExistingVoucherRow, _> = sqlx::query_as(
                    "SELECT id, email_sent_at, status::text FROM vouchers WHERE staff_id = $1 AND voucher_date = $2",
                )
                .bind(target.staff_id)
                .bind(date)
                .fetch_optional(pool)
                .await;

                match existing_res {
                    Err(e) => {
                        stats.failed_count += 1;
                        stats.details.push(format!(
                            "Gagal: {} - Gagal cek voucher: {}",
                            target.display_name, e
                        ));
                    }
                    Ok(Some((vid, email_sent_at, status_str))) => {
                        if status_str != "issued" {
                            stats.skipped_count += 1;
                            let msg = format_skip_log(
                                &target.display_name,
                                Some(&target.nip),
                                &format!("Voucher hari ini sudah berstatus '{}'", status_str),
                            );
                            tracing::info!("{}", msg);
                            stats.details.push(msg);
                        } else if email_sent_at.is_some() && !resend {
                            stats.skipped_count += 1;
                            let msg = format_skip_log(
                                &target.display_name,
                                Some(&target.nip),
                                "Sudah menerima voucher aktif hari ini",
                            );
                            tracing::info!("{}", msg);
                            stats.details.push(msg);
                        } else {
                            let active_outbox: Option<String> = if email_sent_at.is_none() && !resend
                            {
                                sqlx::query_scalar(
                                    r#"
                                    SELECT status::text
                                    FROM email_outbox
                                    WHERE voucher_id = $1
                                      AND status IN ('pending', 'sending', 'sent')
                                    ORDER BY id DESC
                                    LIMIT 1
                                    "#,
                                )
                                .bind(vid)
                                .fetch_optional(pool)
                                .await
                                .unwrap_or(None)
                            } else {
                                None
                            };

                            if let Some(st) = active_outbox {
                                stats.skipped_count += 1;
                                let msg = format_skip_log(
                                    &target.display_name,
                                    Some(&target.nip),
                                    &format!("Email voucher sudah dalam status '{}'", st),
                                );
                                tracing::info!("{}", msg);
                                stats.details.push(msg);
                            } else {
                                stats.issued_count += 1;
                                let msg = format!(
                                    "[PREVIEW] {}",
                                    format_issue_log(
                                        &target.display_name,
                                        &target.nip,
                                        &target.target_email,
                                        target.nominal,
                                    )
                                );
                                tracing::info!("{}", msg);
                                stats.details.push(msg);
                            }
                        }
                    }
                    Ok(None) => {
                        stats.issued_count += 1;
                        let msg = format!(
                            "[PREVIEW] {}",
                            format_issue_log(
                                &target.display_name,
                                &target.nip,
                                &target.target_email,
                                target.nominal,
                            )
                        );
                        tracing::info!("{}", msg);
                        stats.details.push(msg);
                    }
                }
            }

            let message = format!(
                "[SIMPEG PREVIEW - TANPA MENULIS DB] Tanggal {}: {} akan diterbitkan, {} dilewati, {} gagal (total {} item SIMPEG, {} cocok staf lokal).",
                date_str,
                stats.issued_count,
                stats.skipped_count,
                stats.failed_count,
                total_items,
                targets.len()
            );

            Ok(IssueSummary {
                date: date_str,
                total_staff: total_items,
                issued_count: stats.issued_count,
                skipped_count: stats.skipped_count,
                failed_count: stats.failed_count,
                skipped_holiday_or_weekend: false,
                message,
                details: stats.details,
            })
        }
    }
}

// ── Kirim Ulang / Buat Ulang Voucher Tunggal ────────────────────────────

pub async fn resend_single_voucher(
    pool: &PgPool,
    cfg: &Config,
    staff_id: i64,
) -> Result<String, String> {
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let now_wib = Utc::now().with_timezone(&wib);
    resend_single_voucher_at(pool, cfg, staff_id, now_wib).await
}

pub async fn resend_single_voucher_at(
    pool: &PgPool,
    cfg: &Config,
    staff_id: i64,
    now_wib: DateTime<FixedOffset>,
) -> Result<String, String> {
    let date = now_wib.date_naive();

    let q = r#"
        SELECT s.id AS staff_id, s.employee_id, s.name AS staff_name, s.email AS staff_email, s.is_active,
               v.id AS voucher_id, v.status::text AS voucher_status, COALESCE(v.amount, 5000) AS voucher_amount
        FROM staff s
        LEFT JOIN vouchers v ON v.staff_id = s.id AND v.voucher_date = $2
        WHERE s.id = $1
    "#;

    let row = sqlx::query(q)
        .bind(staff_id)
        .bind(date)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("Gagal memeriksa staf & voucher: {}", e))?
        .ok_or_else(|| "Staf tidak ditemukan.".to_string())?;

    let is_active: bool = row.get("is_active");
    let employee_id: Option<i64> = row.get("employee_id");
    let staff_name: String = row.get("staff_name");
    let staff_email: String = row.get("staff_email");

    // Tolak jika staf tidak aktif (diperiksa sebelum kedaluwarsa agar status nonaktif selalu terdeteksi)
    if !is_active {
        return Err(format!(
            "Staf {} berstatus nonaktif, tidak dapat mengirim ulang voucher.",
            staff_name
        ));
    }

    // Tolak jika sekarang sudah melewati valid_until (16:00 WIB), kecuali saat demo_mode aktif
    let (_, valid_until) = calculate_voucher_validity_for_mode(date, cfg.demo_mode);
    let now_utc = now_wib.with_timezone(&Utc);
    if now_utc >= valid_until {
        return Err(
            "Voucher hari ini sudah kedaluwarsa (melewati batas pukul 16:00 WIB), tidak dapat dikirim ulang."
                .to_string(),
        );
    }

    let voucher_id: Option<i64> = row.get("voucher_id");
    let voucher_id = voucher_id.ok_or_else(|| {
        "Staf ini belum memiliki voucher yang diterbitkan untuk hari ini.".to_string()
    })?;

    let voucher_status: Option<String> = row.get("voucher_status");
    let voucher_amount: i32 = row.get("voucher_amount");
    let status = voucher_status.unwrap_or_default();
    if status != "issued" {
        return Err(format!(
            "Voucher staf {} sudah berstatus '{}' (misal sudah digunakan di kantin), tidak dapat dibuat ulang.",
            staff_name, status
        ));
    }

    let outcome = issue_or_regenerate_voucher_to_outbox(
        pool,
        cfg,
        IssueVoucherTarget {
            existing_voucher_id: Some(voucher_id),
            explicit_resend: true,
            employee_id,
            staff_id,
            staff_name: &staff_name,
            staff_email: &staff_email,
            date,
            amount: voucher_amount,
        },
    )
    .await?;

    let queued_ok = outcome.queued_ok;

    if queued_ok {
        Ok(format!(
            "Voucher baru berhasil dibuat dan dimasukkan ke antrean pengiriman email ke {}",
            staff_email
        ))
    } else {
        Err(format!(
            "Token voucher baru dibuat, namun pengiriman ke '{}' dilewati karena alamat email tidak valid/kosong.",
            staff_email
        ))
    }
}

/// Menerbitkan voucher untuk SATU staf (dipanggil tombol "Terbitkan Voucher" di UI admin).
///
/// - `staff_id` wajib merujuk staf aktif.
/// - `voucher_date` default = hari ini (WIB); nominal tetap Rp 5.000.
/// - Token QR & kode pendek dibuat dengan fungsi kriptografi yang sama seperti penerbitan massal.
/// - Mengembalikan nilai PLAINTEXT (`short_code` & `qr_payload`) agar UI bisa menampilkannya langsung.
/// - Jika voucher staf tersebut untuk tanggal ini sudah ada dan masih `issued`, token dibuat ulang;
///   jika sudah `used`/`void`/`expired`, penerbitan ditolak.
pub async fn issue_single_voucher(
    pool: &PgPool,
    cfg: &Config,
    staff_id: i64,
    target_date: Option<NaiveDate>,
) -> Result<IssueOutcome, String> {
    if staff_id <= 0 {
        return Err("staff_id tidak valid.".to_string());
    }

    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let date = target_date.unwrap_or_else(|| Utc::now().with_timezone(&wib).date_naive());

    let row = sqlx::query("SELECT id, employee_id, name, email, is_active FROM staff WHERE id = $1")
        .bind(staff_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("Gagal memeriksa data staf: {}", e))?
        .ok_or_else(|| "Staf tidak ditemukan.".to_string())?;

    let staff_name: String = row.get("name");
    let staff_email: String = row.get("email");
    let employee_id: Option<i64> = row.get("employee_id");
    let is_active: bool = row.get("is_active");

    if !is_active {
        return Err(format!(
            "Staf {} berstatus nonaktif, voucher tidak dapat diterbitkan.",
            staff_name
        ));
    }

    let existing: Option<(i64, String)> = sqlx::query_as(
        "SELECT id, status::text FROM vouchers WHERE staff_id = $1 AND voucher_date = $2",
    )
    .bind(staff_id)
    .bind(date)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("Gagal memeriksa voucher staf: {}", e))?;

    let existing_voucher_id = match existing {
        None => None,
        Some((voucher_id, status)) if status == "issued" => Some(voucher_id),
        Some((_, status)) => {
            return Err(format!(
                "Voucher staf {} untuk tanggal {} sudah berstatus '{}' dan tidak dapat diterbitkan ulang.",
                staff_name,
                date.format("%Y-%m-%d"),
                status
            ));
        }
    };

    issue_or_regenerate_voucher_to_outbox(
        pool,
        cfg,
        IssueVoucherTarget {
            existing_voucher_id,
            explicit_resend: existing_voucher_id.is_some(),
            employee_id,
            staff_id,
            staff_name: &staff_name,
            staff_email: &staff_email,
            date,
            amount: 5000,
        },
    )
    .await
}

/// Metadata non-rahasia voucher yang dikembalikan bersama QR baru saat Admin IT menekan "Lihat QR".
#[derive(Clone, Debug)]
pub struct RevealedVoucherMeta {
    pub staff_id: i64,
    pub staff_name: String,
    pub staff_email: String,
    pub unit: String,
    pub voucher_date: NaiveDate,
    pub amount: i32,
    pub valid_from: DateTime<Utc>,
    pub valid_until: DateTime<Utc>,
}

/// Regenerasi token & short_code BARU untuk voucher berstatus `'issued'` (tanpa menyimpan plaintext/cipher di DB),
/// membatalkan outbox lama yang belum terkirim, memasukkan email baru ke antrean outbox,
/// dan mengembalikan payload QR & kode manual baru tepat sekali ke pemanggil.
pub async fn reveal_and_regenerate_voucher_by_id(
    pool: &PgPool,
    cfg: &Config,
    voucher_id: i64,
) -> Result<(IssueOutcome, RevealedVoucherMeta), (u16, String)> {
    if voucher_id <= 0 {
        return Err((400, "ID voucher tidak valid.".to_string()));
    }

    let row = sqlx::query(
        r#"
        SELECT v.id, v.staff_id, s.employee_id, s.name AS staff_name, s.email AS staff_email,
               s.unit AS staff_unit, s.is_active AS staff_active,
               v.voucher_date, v.amount, v.status::text AS status, v.valid_from, v.valid_until
        FROM vouchers v
        JOIN staff s ON s.id = v.staff_id
        WHERE v.id = $1
        "#,
    )
    .bind(voucher_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| {
        tracing::error!("Gagal memuat voucher id={} untuk reveal QR: {}", voucher_id, e);
        (500, "Terjadi kesalahan internal saat memeriksa voucher.".to_string())
    })?
    .ok_or_else(|| (404, "Voucher tidak ditemukan.".to_string()))?;

    let status: String = row.get("status");
    if status != "issued" {
        return Err((
            409,
            format!(
                "QR hanya dapat dilihat ulang untuk voucher berstatus 'issued' (status saat ini: '{}').",
                status
            ),
        ));
    }

    let staff_active: bool = row.get("staff_active");
    if !staff_active {
        return Err((
            409,
            "Staf penerima berstatus nonaktif sehingga voucher tidak dapat dibuat ulang."
                .to_string(),
        ));
    }

    let voucher_date: NaiveDate = row.get("voucher_date");
    let (valid_from, valid_until) = calculate_voucher_validity_for_mode(voucher_date, cfg.demo_mode);
    if Utc::now() >= valid_until {
        return Err((
            409,
            "Voucher sudah melewati batas waktu berlaku, QR tidak dapat dibuat ulang.".to_string(),
        ));
    }

    let staff_id: i64 = row.get("staff_id");
    let employee_id: Option<i64> = row.get("employee_id");
    let staff_name: String = row.get("staff_name");
    let staff_email: String = row.get("staff_email");
    let unit: String = row.get("staff_unit");
    let amount: i32 = row.get("amount");

    let outcome = issue_or_regenerate_voucher_to_outbox(
        pool,
        cfg,
        IssueVoucherTarget {
            existing_voucher_id: Some(voucher_id),
            explicit_resend: true,
            employee_id,
            staff_id,
            staff_name: &staff_name,
            staff_email: &staff_email,
            date: voucher_date,
            amount,
        },
    )
    .await
    .map_err(|e| (409, e))?;

    Ok((
        outcome,
        RevealedVoucherMeta {
            staff_id,
            staff_name,
            staff_email,
            unit,
            voucher_date,
            amount,
            valid_from,
            valid_until,
        },
    ))
}

/// Menghasilkan/merotasi voucher aktif bertanda tangan HMAC-SHA256 khusus untuk simulasi `DEMO_MODE=true`.
/// Di DB hanya disimpan `token_hash` & `short_code_hash` (aman A6); nilai plaintext dikembalikan ke caller demo.
pub async fn issue_demo_voucher_for_scan(
    pool: &PgPool,
    cfg: &Config,
) -> Result<(IssueOutcome, String, String, i32), String> {
    if !cfg.demo_mode || cfg.env != "dev" {
        return Err("Endpoint demo hanya tersedia saat DEMO_MODE=true dan APP_ENV=dev.".to_string());
    }
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let today = Utc::now().with_timezone(&wib).date_naive();

    // Cari/buat staf demo khusus simulasi scan agar voucher bisa terus diterbitkan untuk demo
    let staff_row: (i64, String, String, String) = sqlx::query_as(
        r#"
        INSERT INTO staff (nip, name, email, unit, is_active, auto_issue)
        VALUES ('DEMO-SCAN-01', 'Dr. Simulasi Demo UPITRA', 'demo.simulasi@upitra.ac.id', 'Laboratorium Demo', true, true)
        ON CONFLICT (email) DO UPDATE
            SET is_active = true, updated_at = now()
        RETURNING id, name, email, unit
        "#,
    )
    .fetch_one(pool)
    .await
    .map_err(|e| format!("Gagal menyiapkan staf demo: {}", e))?;

    let (staff_id, staff_name, staff_email, staff_unit) = staff_row;
    let existing: Option<(i64, String)> = sqlx::query_as(
        "SELECT id, status::text FROM vouchers WHERE staff_id = $1 AND voucher_date = $2",
    )
    .bind(staff_id)
    .bind(today)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("Gagal memeriksa voucher demo: {}", e))?;

    // Jika voucher demo tester hari ini sudah dipakai/void/expired, pakai slot staf demo berurutan
    let (target_staff_id, target_name, target_email, target_unit, existing_id) = match existing {
        None => (staff_id, staff_name, staff_email, staff_unit, None),
        Some((vid, status)) if status == "issued" => {
            (staff_id, staff_name, staff_email, staff_unit, Some(vid))
        }
        Some(_) => {
            let suffix = Utc::now().timestamp_millis() % 1_000_000;
            let dyn_nip = format!("DEMO-{}", suffix);
            let dyn_email = format!("demo.scan.{}@upitra.ac.id", suffix);
            let row: (i64, String, String, String) = sqlx::query_as(
                r#"
                INSERT INTO staff (nip, name, email, unit, is_active, auto_issue)
                VALUES ($1, $2, $3, 'Peserta Simulasi Demo', true, false)
                RETURNING id, name, email, unit
                "#,
            )
            .bind(&dyn_nip)
            .bind(format!("Dosen Simulasi #{}", suffix % 1000))
            .bind(&dyn_email)
            .fetch_one(pool)
            .await
            .map_err(|e| format!("Gagal membuat staf simulasi baru: {}", e))?;
            (row.0, row.1, row.2, row.3, None)
        }
    };

    let outcome = issue_or_regenerate_voucher_to_outbox(
        pool,
        cfg,
        IssueVoucherTarget {
            existing_voucher_id: existing_id,
            explicit_resend: existing_id.is_some(),
            employee_id: None,
            staff_id: target_staff_id,
            staff_name: &target_name,
            staff_email: &target_email,
            date: today,
            amount: 5000,
        },
    )
    .await?;

    Ok((outcome, target_name, target_unit, 5000))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_auto_issue_window_wib_boundaries() {
        let wib = FixedOffset::east_opt(7 * 3600).unwrap();
        // 2026-12-03 adalah hari Kamis (weekday)
        let weekday = NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
        let make_wib = |d: NaiveDate, h: u32, m: u32, s: u32| {
            d.and_hms_opt(h, m, s)
                .unwrap()
                .and_local_timezone(wib)
                .unwrap()
        };

        assert!(
            !is_auto_issue_window_wib(make_wib(weekday, 9, 54, 59)),
            "09:54 WIB tidak boleh jalan"
        );
        assert!(
            is_auto_issue_window_wib(make_wib(weekday, 9, 55, 0)),
            "09:55 WIB harus mulai jalan"
        );
        assert!(
            is_auto_issue_window_wib(make_wib(weekday, 15, 59, 59)),
            "15:59 WIB masih harus jalan"
        );
        assert!(
            !is_auto_issue_window_wib(make_wib(weekday, 16, 0, 0)),
            "16:00 WIB harus berhenti"
        );

        // Akhir pekan (Sabtu/Minggu) tetap tidak jalan
        let saturday = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        assert!(!is_auto_issue_window_wib(make_wib(saturday, 10, 0, 0)));

        // Masa berlaku voucher tetap 10:00 - 16:00 WIB
        let (valid_from, valid_until) = calculate_voucher_validity(weekday);
        assert_eq!(valid_from.with_timezone(&wib).hour(), 10);
        assert_eq!(valid_from.with_timezone(&wib).minute(), 0);
        assert_eq!(valid_until.with_timezone(&wib).hour(), 16);
        assert_eq!(valid_until.with_timezone(&wib).minute(), 0);
    }

    #[test]
    fn test_plan_simpeg_issuance_matching_filtering_and_logging() {
        use crate::simpeg_client::{SimpegVoucherConfig, SimpegVoucherItem, SimpegVoucherSummary};

        let staff = vec![
            StaffCandidate {
                id: 1,
                employee_id: Some(101),
                nip: "202208020063".to_string(),
                name: "Endang DB".to_string(),
                email: "db.endang@upitra.ac.id".to_string(),
            },
            StaffCandidate {
                id: 2,
                employee_id: Some(102),
                nip: "198001012005011001".to_string(),
                name: "Budi Santoso".to_string(),
                email: "budi@upitra.ac.id".to_string(),
            },
            StaffCandidate {
                id: 3,
                employee_id: None,
                nip: "199001012015011003".to_string(),
                name: "Andi".to_string(),
                email: "andi.db@upitra.ac.id".to_string(),
            },
        ];

        // 1. config.aktif == false -> skip semua
        let disabled_data = SimpegVoucherHarianData {
            tanggal: "2026-12-11".to_string(),
            synced_at: None,
            config: SimpegVoucherConfig {
                aktif: false,
                jam_batas_masuk: Some("08:00:00".to_string()),
                nominal_per_hari: 5000,
            },
            summary: SimpegVoucherSummary {
                total_pegawai: 1,
                eligible_voucher: 0,
                terlambat: 0,
                belum_hadir_atau_izin: 1,
                total_nominal_eligible: 0,
            },
            items: vec![SimpegVoucherItem {
                karyawan_id: 1,
                nama_lengkap: "Endang".to_string(),
                email: None,
                nidn: None,
                nik: Some("202208020063".to_string()),
                tipe_karyawan: None,
                status_keaktifan: None,
                jam_masuk: None,
                status_presensi: None,
                keterlambatan_menit: None,
                dapat_voucher: true,
                nominal_voucher: 5000,
                alasan: None,
            }],
        };

        assert_eq!(
            plan_simpeg_issuance(&disabled_data, &staff),
            SimpegIssuancePlan::Disabled {
                total_items: 1,
                message: "SIMPEG voucher dinonaktifkan".to_string(),
            }
        );

        // 2. config.aktif == true -> cek matching nik==nip, dapat_voucher, email SIMPEG, nominal fallback
        let active_data = SimpegVoucherHarianData {
            tanggal: "2026-12-11".to_string(),
            synced_at: Some("2026-12-11T08:26:23+00:00".to_string()),
            config: SimpegVoucherConfig {
                aktif: true,
                jam_batas_masuk: Some("08:00:00".to_string()),
                nominal_per_hari: 5000,
            },
            summary: SimpegVoucherSummary {
                total_pegawai: 5,
                eligible_voucher: 2,
                terlambat: 1,
                belum_hadir_atau_izin: 2,
                total_nominal_eligible: 10000,
            },
            items: vec![
                // Eligible + email dari SIMPEG + nominal_voucher 0 -> fallback ke config.nominal_per_hari (5000)
                SimpegVoucherItem {
                    karyawan_id: 1,
                    nama_lengkap: "Endang Anggiratih, S.T., M.Cs".to_string(),
                    email: Some("endang.anggiratih@upitra.ac.id".to_string()),
                    nidn: Some("0608048602".to_string()),
                    nik: Some("202208020063".to_string()),
                    tipe_karyawan: Some("DOSEN".to_string()),
                    status_keaktifan: Some("AKTIF".to_string()),
                    jam_masuk: Some("07:55:00".to_string()),
                    status_presensi: Some("HADIR".to_string()),
                    keterlambatan_menit: Some(0),
                    dapat_voucher: true,
                    nominal_voucher: 0,
                    alasan: None,
                },
                // Terlambat (dapat_voucher == false)
                SimpegVoucherItem {
                    karyawan_id: 2,
                    nama_lengkap: "Budi Santoso".to_string(),
                    email: Some("budi@upitra.ac.id".to_string()),
                    nidn: None,
                    nik: Some("198001012005011001".to_string()),
                    tipe_karyawan: Some("TENDIK".to_string()),
                    status_keaktifan: Some("AKTIF".to_string()),
                    jam_masuk: Some("09:27:52".to_string()),
                    status_presensi: Some("TERLAMBAT".to_string()),
                    keterlambatan_menit: Some(87),
                    dapat_voucher: false,
                    nominal_voucher: 0,
                    alasan: Some("Terlambat (+87 menit lewat 08:00 WIB)".to_string()),
                },
                // NIK null
                SimpegVoucherItem {
                    karyawan_id: 3,
                    nama_lengkap: "Siti Aminah".to_string(),
                    email: None,
                    nidn: None,
                    nik: None,
                    tipe_karyawan: Some("TENDIK".to_string()),
                    status_keaktifan: Some("AKTIF".to_string()),
                    jam_masuk: None,
                    status_presensi: Some("HADIR".to_string()),
                    keterlambatan_menit: None,
                    dapat_voucher: true,
                    nominal_voucher: 5000,
                    alasan: None,
                },
                // Tidak terdaftar di tabel staff lokal
                SimpegVoucherItem {
                    karyawan_id: 4,
                    nama_lengkap: "Pegawai Baru".to_string(),
                    email: Some("baru@upitra.ac.id".to_string()),
                    nidn: None,
                    nik: Some("9999999999".to_string()),
                    tipe_karyawan: Some("TENDIK".to_string()),
                    status_keaktifan: Some("AKTIF".to_string()),
                    jam_masuk: Some("07:40:00".to_string()),
                    status_presensi: Some("HADIR".to_string()),
                    keterlambatan_menit: Some(0),
                    dapat_voucher: true,
                    nominal_voucher: 7500,
                    alasan: None,
                },
            ],
        };

        match plan_simpeg_issuance(&active_data, &staff) {
            SimpegIssuancePlan::Active {
                total_items,
                targets,
                skip_logs,
            } => {
                assert_eq!(total_items, 4);
                assert_eq!(targets.len(), 1);
                assert_eq!(targets[0].staff_id, 1);
                assert_eq!(targets[0].target_email, "endang.anggiratih@upitra.ac.id");
                assert_eq!(targets[0].nominal, 5000);

                assert_eq!(skip_logs.len(), 3);
                assert!(skip_logs[0].contains("⏭️ SKIP [Budi Santoso] (NIK: 198001012005011001)"));
                assert!(skip_logs[0].contains("Terlambat (+87 menit lewat 08:00 WIB)"));
                assert!(skip_logs[1].contains("⏭️ SKIP [Siti Aminah] (NIK: null)"));
                assert!(skip_logs[1].contains("NIK tidak ada di SIMPEG"));
                assert!(skip_logs[2].contains("⏭️ SKIP [Pegawai Baru] (NIK: 9999999999)"));
                assert!(skip_logs[2].contains("Staf tidak terdaftar di voucher kantin"));

                let issue_log = format_issue_log(
                    &targets[0].display_name,
                    &targets[0].nip,
                    &targets[0].target_email,
                    targets[0].nominal,
                );
                assert!(issue_log.contains("✅ ISSUE [Endang Anggiratih, S.T., M.Cs] (NIK: 202208020063)"));
                assert!(issue_log.contains("Email: endang.anggiratih@upitra.ac.id | Nominal: Rp 5.000"));
            }
            other => panic!("Harus Active plan, didapat: {:?}", other),
        }
    }

    #[tokio::test]
    async fn test_load_simpeg_voucher_harian_fail_open_and_fail_closed() {
        let mut cfg = crate::config::test_config_for_env("dev");
        cfg.simpeg_enabled = false;
        // 1. simpeg_enabled = false -> (None, None)
        assert_eq!(load_simpeg_voucher_harian(&cfg).await.unwrap(), (None, None));

        // 2. Simulasikan SIMPEG aktif tapi konfigurasi tidak valid / server tidak tersedia
        cfg.simpeg_enabled = true;
        cfg.simpeg_base_url = "http://127.0.0.1:1".to_string();
        cfg.simpeg_api_key = String::new();
        cfg.simpeg_fail_open = true;
        let (fallback_data, fallback_warn) = load_simpeg_voucher_harian(&cfg).await.unwrap();
        assert!(
            fallback_data.is_none(),
            "Fail-open harus mengembalikan None saat SIMPEG gagal"
        );
        assert!(
            fallback_warn.as_deref().unwrap_or("").contains("Fallback fail-open"),
            "Fail-open harus menyertakan pesan peringatan"
        );

        cfg.simpeg_fail_open = false;
        assert!(
            load_simpeg_voucher_harian(&cfg).await.is_err(),
            "Fail-closed harus mengembalikan Err saat SIMPEG gagal"
        );
    }
}
