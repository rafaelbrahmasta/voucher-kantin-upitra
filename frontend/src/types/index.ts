export interface Staff {
  id: number
  nip: string
  name: string
  email: string
  unit: string
  is_active: boolean
  auto_issue?: boolean
  today_voucher_id?: number
  today_voucher_code?: string
  today_qr_payload?: string
  today_voucher_status?: string
  today_voucher_email_sent?: boolean
  today_voucher_used_at?: string
  today_tenant_name?: string
}

export interface StaffVoucherData {
  staff_id: number
  staff_name: string
  staff_email: string
  unit: string
  voucher_id: number
  date_str: string
  amount: number
  status: string
  email_sent: boolean
  short_code: string
  qr_payload: string
  qr_png_base64: string
  valid_hours: string
  used_at?: string
  tenant_name?: string
}

export interface IssueVoucherResponse {
  success: boolean
  voucher_id: number
  short_code_plaintext: string
  qr_payload_plaintext: string
  staff_id: number
  email_queued: boolean
}

export interface VoucherHistoryItem {
  id: number
  staff_name: string
  amount: number
  status: 'issued' | 'used' | 'expired' | 'void' | string
  created_at: string
  voucher_date?: string
  used_at?: string | null
}

export interface Tenant {
  id: number
  name: string
  stall: string
  owner: string
  bank_name: string
  bank_account: string
  active: boolean
  has_device: boolean
  device_time?: string
}

export interface MenuItem {
  id: number
  tenant_id: number
  name: string
  price: number
  available: boolean
}

export interface Transaction {
  ID?: number
  At: string
  Staff: string
  Unit: string
  Tenant: string
  Amount: number
  Voided: boolean
  Items: string
  TenantId?: number
  DateWib?: string
  TimeWib?: string
  Status?: 'used' | 'void' | string
  VoidReason?: string | null
  Device?: string
  PayoutStatus?: 'unpaid' | 'pending' | 'paid' | string
  ReceiptNo?: string | null
}

export interface FinanceTransactionSummary {
  total: number
  totalAmount: number
  voidCount: number
  perTenant: Array<{
    id: number
    name: string
    count: number
    amount: number
    voidCount: number
  }>
}

export interface AdminSummaryData {
  date: string
  sum: {
    Issued: number
    Used: number
    Nominal: number
  }
  unused: number
  pct: number
  tenantsUsage: Array<{
    ID?: number
    Name: string
    Count: number
    Amount: number
  }>
  tenantActivity?: Array<{
    id: number
    name: string
    today_count: number
    today_amount: number
    month_count: number
    month_amount: number
  }>
  recent: Transaction[]
  totalStaff: number
  activeStaff: number
  totalTenants: number
}

export interface TenantDeviceInfo {
  id: number
  label: string
  approved_at: string
  last_seen_at: string | null
  revoked_at: string | null
}

export interface TenantPayoutDate {
  date: string
  voucher_count: number
  total_amount: number
  status: string
}

export interface TenantPayoutItem {
  id: number
  receipt_no: string | null
  amount: number
  adjustment_amount: number
  adjustment_note: string | null
  status: string
  created_at: string
  confirmed_at: string | null
  created_by: string | null
  confirmed_by: string | null
  officer: string | null
  dispute_reason: string | null
  cancelled_reason: string | null
  dates: TenantPayoutDate[]
  date_from: string | null
  date_to: string | null
}

export interface TenantDailyLogItem {
  id: number
  staff_name: string
  unit: string
  amount: number
  used_at: string
  time_wib: string
  voided: boolean
}

export interface TenantDailyLogDay {
  date: string
  scan_count: number
  amount: number
  void_count: number
  settlement_status: string
  payout_receipt_no: string | null
  items: TenantDailyLogItem[]
}

export interface TenantOverviewData {
  month: string
  tenant: {
    id: number
    name: string
    stall: string
    owner: string
    bank_name: string | null
    bank_account: string | null
    active: boolean
    has_device: boolean
    menu_count: number
    bank_change_pending: boolean
    bank_changed_at: string | null
  }
  device: {
    has_device: boolean
    active_sessions: number
    devices: TenantDeviceInfo[]
  }
  kpi: {
    scan_count: number
    total_amount: number
    void_count: number
    working_days: number
    avg_amount_per_workday: number
    avg_scan_per_workday: number
    busiest_day: { date: string; scan_count: number; amount: number } | null
  }
  finance: {
    arrears: Array<{ date: string; count: number; amount: number }>
    arrears_total_amount: number
    arrears_total_count: number
    pending_payout: TenantPayoutItem | null
    last_payout: TenantPayoutItem | null
  }
  daily_log: TenantDailyLogDay[]
}

export interface TenantScanTransaction {
  id: number
  used_at: string
  time_wib: string
  staff_name: string
  unit: string
  amount: number
  status: 'used' | 'void' | string
  voided: boolean
  void_reason: string | null
  device_label: string | null
  receipt_no: string | null
}

export interface TenantTransactionsData {
  month: string
  transactions: TenantScanTransaction[]
  total: number
  page: number
  pages: number
  perPage: number
  q: string
}

export interface TenantPayoutsData {
  month: string
  payouts: TenantPayoutItem[]
  total: number
}

export interface FinanceTenantPayoutHistoryItem {
  id: number
  receipt_no: string | null
  amount: number
  adjustment_amount: number
  adjustment_note: string | null
  status: string
  created_at: string
  confirmed_at: string | null
  officer: string | null
  created_by: string | null
  confirmed_by: string | null
  dispute_reason: string | null
  cancelled_reason: string | null
  dates: TenantPayoutDate[]
}

export interface FinanceTenantDetailData {
  date: string
  tenant: {
    id: number
    name: string
    stall: string
    owner: string
    bankName: string
    bankAccount: string
    bankChangePending: boolean
    bankChangedAt: string | null
    active: boolean
  }
  today: { count: number; amount: number }
  arrears: Array<{ date: string; count: number; amount: number }>
  arrearsTotalCount: number
  arrearsTotalAmount: number
  pending: {
    id: number
    receipt_no: string | null
    amount: number
    created_at: string
    remaining_seconds: number
    dates: Array<{ date: string; voucher_count: number; total_amount: number }>
  } | null
  history: FinanceTenantPayoutHistoryItem[]
  month: { month: string; count: number; total: number; voidCount: number }
}

export interface AuthSession {
  authenticated: boolean
  role: 'admin' | 'finance' | 'tenant' | ''
  displayName?: string
  userId?: number
  tenantId?: number
  stall?: string
}

// Kasir / Scan types
export interface MenuItemScan {
  id: number
  name: string
  price: number
}

export interface ScanResult {
  result: 'ok' | 'invalid' | 'used' | 'expired' | 'void'
  success?: boolean
  amount?: number
  staff?: string
  unit?: string
  at?: string
  usedAt?: string
  voucherId?: number
  message?: string
  todayCount?: number
  order?: {
    items: Array<{ name: string; qty: number; price: number; subtotal: number }>
    total: number
    pay: number
  }
}

export interface RecentScanItem {
  staff_name: string
  unit: string
  short_code?: string
  amount: number
  used_at: string
  voided?: boolean
}

export interface TodayData {
  count: number
  total: number
  recent?: RecentScanItem[]
}

export interface HistoryScanItem {
  id: number
  staff_name: string
  unit: string
  amount: number
  used_at: string
  time_wib: string
  voided: boolean
}

export interface HistoryDayGroup {
  date: string
  count: number
  total: number
  void_count: number
  items: HistoryScanItem[]
}

export interface TenantHistoryData {
  month: string
  count: number
  total: number
  void_count: number
  days: HistoryDayGroup[]
}

// Pencairan (payout) tenant
export interface PayoutPending {
  id: number
  /** NULL selama pending; nomor kuitansi baru terbit saat tenant mengonfirmasi. */
  receipt_no: string | null
  amount: number
  created_at: string
  remaining_seconds: number
  dates?: Array<{ date: string; voucher_count: number; total_amount: number; status?: string }>
}

export interface PayoutPendingResponse {
  pending: PayoutPending | null
}

export interface PayoutConfirmResult {
  ok: boolean
  payoutId: number
  settlementId?: number
  status: string
  receiptNo: string
  amount: number
}

export interface PayoutDisputeResult {
  ok: boolean
  payoutId: number
  settlementId?: number | null
  status: string
}
