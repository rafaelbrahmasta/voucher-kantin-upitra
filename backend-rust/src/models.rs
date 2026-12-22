use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

// ── Master Dosen & Staf ───────────────────────────────────────────

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct Staff {
    pub id: i64,
    pub nip: Option<String>,
    pub name: String,
    pub email: String,
    pub unit: String,
    pub is_active: bool,
    #[serde(default)]
    pub auto_issue: bool,
    pub created_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub today_voucher_id: Option<i64>,
    #[serde(default)]
    pub today_voucher_status: Option<String>,
    #[serde(default)]
    pub today_voucher_email_sent: Option<bool>,
    #[serde(default)]
    pub today_voucher_used_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub today_tenant_name: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct StaffInput {
    pub nip: Option<String>,
    pub name: String,
    pub email: String,
    pub unit: String,
    #[serde(default = "default_true")]
    pub is_active: bool,
    #[serde(default)]
    pub auto_issue: Option<bool>,
}

#[derive(Clone, Debug, Serialize, sqlx::FromRow)]
pub struct EmailOutboxMeta {
    pub id: i64,
    pub employee_id: Option<i64>,
    pub staff_id: Option<i64>,
    pub voucher_id: Option<i64>,
    pub to_email: String,
    pub subject: String,
    pub status: String,
    pub attempts: i32,
    pub last_error: String,
    pub provider: String,
    pub graph_request_id: Option<String>,
    pub idempotency_key: String,
    pub created_at: DateTime<Utc>,
    pub sent_at: Option<DateTime<Utc>>,
    pub next_attempt_at: DateTime<Utc>,
    pub sending_started_at: Option<DateTime<Utc>>,
    pub body_purged_at: Option<DateTime<Utc>>,
}

fn default_true() -> bool {
    true
}

// ── Master Stan Kantin (Tenant) ───────────────────────────────────

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct Tenant {
    pub id: i64,
    pub name: String,
    #[serde(rename = "stall")]
    pub stall_location: Option<String>,
    #[serde(rename = "owner")]
    pub owner_name: String,
    pub bank_name: Option<String>,
    pub bank_account: Option<String>,
    #[serde(rename = "active")]
    pub is_active: bool,
    #[serde(default)]
    pub has_device: bool,
    pub menu_count: Option<i64>,
    pub is_open: bool,
    #[serde(default)]
    pub bank_change_pending: bool,
    #[serde(default)]
    pub bank_changed_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub menu_category: String,
    #[serde(default)]
    pub open_hours: String,
    #[serde(default)]
    pub contact_phone: String,
    #[serde(default)]
    pub has_logo: bool,
    #[serde(default)]
    pub has_cover: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct TenantInput {
    pub name: String,
    #[serde(default)]
    pub stall: Option<String>,
    pub owner: String,
    #[serde(default)]
    pub bank_name: Option<String>,
    #[serde(default)]
    pub bank_account: Option<String>,
    #[serde(default = "default_true")]
    pub active: bool,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub menu_category: Option<String>,
    #[serde(default)]
    pub open_hours: Option<String>,
    #[serde(default)]
    pub contact_phone: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct TenantCashierProfileInput {
    pub name: String,
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub menu_category: String,
    #[serde(default)]
    pub open_hours: String,
    #[serde(default)]
    pub contact_phone: String,
    #[serde(default)]
    pub bank_name: Option<String>,
    #[serde(default)]
    pub bank_account: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct MasterDeviceInfo {
    pub id: i64,
    pub label: String,
    pub current_tenant_id: Option<i64>,
    pub current_tenant_name: Option<String>,
    pub online: bool,
    pub approved_at: String,
    pub last_seen_at: Option<String>,
    pub revoked_at: Option<String>,
    pub ip: Option<String>,
    pub user_agent: String,
}

// ── Pengguna Sistem (Users) ───────────────────────────────────────

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct User {
    pub id: i64,
    pub role: String,
    pub username: Option<String>,
    pub password_hash: Option<String>,
    pub display_name: String,
    pub is_active: bool,
    #[serde(default = "default_session_version")]
    pub session_version: i32,
}

fn default_session_version() -> i32 {
    1
}

// ── Menu Items ────────────────────────────────────────────────────

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct MenuItem {
    pub id: i64,
    pub tenant_id: i64,
    pub name: String,
    pub price: i32,
    pub is_available: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct MenuItemInput {
    pub name: String,
    pub price: i32,
    #[serde(default = "default_true")]
    pub available: bool,
}

// ── Scanner & Hasil Scan ──────────────────────────────────────────

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OrderLineIn {
    pub id: i64,
    pub qty: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OrderLineOut {
    pub name: String,
    pub qty: i32,
    pub price: i32,
    pub subtotal: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OrderOut {
    pub items: Vec<OrderLineOut>,
    pub total: i32,
    pub pay: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScanResult {
    pub result: String, // "ok" | "invalid" | "used" | "expired" | "void"
    #[serde(default)]
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub staff: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(rename = "usedAt", skip_serializing_if = "Option::is_none")]
    pub used_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tenant: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<OrderOut>,
    #[serde(rename = "todayCount", skip_serializing_if = "Option::is_none")]
    pub today_count: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecentScanItem {
    pub staff_name: String,
    pub unit: String,
    pub amount: i32,
    pub used_at: String,
    #[serde(default)]
    pub voided: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TodayData {
    pub count: i64,
    pub total: i64,
    #[serde(default)]
    pub recent: Vec<RecentScanItem>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryScanItem {
    pub id: i64,
    pub staff_name: String,
    pub unit: String,
    pub amount: i32,
    pub used_at: String,
    pub time_wib: String,
    #[serde(default)]
    pub voided: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryDayGroup {
    pub date: String,
    pub count: i64,
    pub total: i64,
    pub void_count: i64,
    pub items: Vec<HistoryScanItem>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TenantHistoryData {
    pub month: String,
    pub count: i64,
    pub total: i64,
    pub void_count: i64,
    pub days: Vec<HistoryDayGroup>,
}

// ── Transaksi ─────────────────────────────────────────────────────

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Transaction {
    #[serde(rename = "At")]
    pub at: String,
    #[serde(rename = "Staff")]
    pub staff: String,
    #[serde(rename = "Unit")]
    pub unit: String,
    #[serde(rename = "Tenant")]
    pub tenant: String,
    #[serde(rename = "Amount")]
    pub amount: i32,
    #[serde(rename = "Voided")]
    pub voided: bool,
    #[serde(rename = "Items")]
    pub items: String,
}

// ── Master Pegawai (Employees: Dosen & Tendik) ────────────────────

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct Employee {
    pub id: i64,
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
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct EmployeeCreateInput {
    pub nama_lengkap: String,
    pub kategori: String,
    #[serde(default)]
    pub unit_kerja: String,
    #[serde(default)]
    pub fakultas: String,
    #[serde(default)]
    pub prodi: String,
    #[serde(default)]
    pub jabatan_fungsional: String,
    #[serde(default)]
    pub jabatan_struktural: String,
    #[serde(default)]
    pub nidn: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default = "default_true")]
    pub is_active: bool,
    #[serde(default)]
    pub nidn_pinjam: bool,
    #[serde(default)]
    pub perlu_tinjauan: bool,
    #[serde(default)]
    pub catatan_status: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct EmployeePatchInput {
    #[serde(default)]
    pub is_active: Option<bool>,
    #[serde(default)]
    pub kategori: Option<String>,
    #[serde(default)]
    pub nidn_pinjam: Option<bool>,
    #[serde(default)]
    pub perlu_tinjauan: Option<bool>,
    #[serde(default)]
    pub catatan_status: Option<String>,
    #[serde(default)]
    pub nama_lengkap: Option<String>,
    #[serde(default)]
    pub unit_kerja: Option<String>,
    #[serde(default)]
    pub fakultas: Option<String>,
    #[serde(default)]
    pub prodi: Option<String>,
    #[serde(default)]
    pub jabatan_fungsional: Option<String>,
    #[serde(default)]
    pub jabatan_struktural: Option<String>,
    #[serde(default)]
    pub nidn: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}
