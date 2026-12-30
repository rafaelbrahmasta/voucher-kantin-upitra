import {
  Staff,
  StaffVoucherData,
  IssueVoucherResponse,
  Tenant,
  Transaction,
  VoucherHistoryItem,
  AdminSummaryData,
  AuthSession,
  MenuItemScan,
  ScanResult,
  TodayData,
  TenantHistoryData,
  PayoutPendingResponse,
  PayoutConfirmResult,
  PayoutDisputeResult,
  PayoutHistoryResponse,
  TenantOverviewData,
  TenantTransactionsData,
  TenantPayoutsData,
  FinanceTransactionSummary,
  FinanceTenantDetailData,
  PublicAppConfig,
  MasterPairingInfo,
  MasterDeviceInfo,
  TenantProfileData,
  ScanTenantOption,
  FinanceTenantBreakdownResponse,
  FinanceLedgerResponse,
  AdminDashboardStats,
  FinanceDashboardStats,
  NotificationItem,
  RevealedVoucherQr,
  PortalAccount,
} from '../types'
import { handleUnauthorizedResponse, resetSessionUnauthorized } from './authSession'

const API_BASE = (import.meta.env.VITE_API_URL || '').replace(/\/+$/, '') + '/api'

export class ApiError extends Error {
  status: number

  constructor(message: string, status: number) {
    super(message)
    this.name = 'ApiError'
    this.status = status
  }
}

async function request<T>(path: string, options?: RequestInit): Promise<T> {
  const cleanPath = path.startsWith('/api/') || path === '/api'
    ? path
    : `${API_BASE}${path.startsWith('/') ? path : `/${path}`}`

  const res = await fetch(cleanPath, {
    credentials: 'include',
    headers: {
      'Content-Type': 'application/json',
      ...options?.headers,
    },
    ...options,
  })

  if (!res.ok) {
    if (res.status === 401) {
      handleUnauthorizedResponse(cleanPath)
    }
    const errorData = await res.json().catch(() => null)
    const message = errorData?.error || errorData?.message || `Terjadi kesalahan (HTTP ${res.status})`
    throw new ApiError(message, res.status)
  }

  return res.json()
}

export const api = {
  // Config publik (status Mode Demo)
  config: {
    get: () => request<PublicAppConfig>('/config'),
  },

  // Auth
  auth: {
    me: () => request<AuthSession>('/auth/me'),
    login: async (role: 'admin' | 'finance', email?: string, password?: string) => {
      const res = await request<{ ok: boolean; role: string; displayName: string }>('/auth/login', {
        method: 'POST',
        body: JSON.stringify({ role, email, password }),
      })
      resetSessionUnauthorized()
      return res
    },
    logout: () => request<{ ok: boolean }>('/auth/logout', { method: 'POST' }),
  },

  // Admin IT
  admin: {
    getPendingCount: () =>
      request<{
        tenants_with_pending_bank: number
        new_master_devices: number
        new_tenants_today: number
        items?: NotificationItem[]
      }>('/admin/pending-count'),
    ackNotification: (notifType: string, refId: string) =>
      request<{ ok: boolean }>('/admin/notifications/ack', {
        method: 'POST',
        body: JSON.stringify({ notifType, refId }),
      }),
    getSummary: (tanggal?: string) =>
      request<AdminSummaryData>(`/admin/summary${tanggal ? `?tanggal=${tanggal}` : ''}`),
    getDashboardStats: (tanggal?: string) =>
      request<AdminDashboardStats>(
        `/admin/dashboard/stats${tanggal ? `?tanggal=${encodeURIComponent(tanggal)}` : ''}`
      ),
    getAccounts: () => request<{ accounts: PortalAccount[] }>('/admin/accounts'),
    createAccount: (payload: {
      username: string
      display_name: string
      password: string
      role: 'admin' | 'finance'
      is_active: boolean
    }) =>
      request<{ ok: boolean; account: PortalAccount }>('/admin/accounts', {
        method: 'POST',
        body: JSON.stringify(payload),
      }),
    updateAccount: (
      id: number,
      payload: {
        display_name: string
        role?: 'admin' | 'finance'
        password?: string
        is_active?: boolean
      }
    ) =>
      request<{ ok: boolean; account: PortalAccount }>(`/admin/accounts/${id}`, {
        method: 'PUT',
        body: JSON.stringify(payload),
      }),
    deactivateAccount: (id: number) =>
      request<{ ok: boolean; account: PortalAccount }>(`/admin/accounts/${id}`, {
        method: 'DELETE',
      }),
    revealVoucherQr: (voucherId: number) =>
      request<RevealedVoucherQr>(`/admin/vouchers/${voucherId}/reveal-qr`, {
        method: 'POST',
      }),

    // Staf
    getStaff: (q?: string) =>
      request<{ staff: Staff[]; total: number; totalActive: number; q: string }>(
        `/admin/staff${q ? `?q=${encodeURIComponent(q)}` : ''}`
      ),
    getStaffById: (id: number) => request<{ staff: Staff }>(`/admin/staff/${id}`),
    createStaff: (data: Omit<Staff, 'id'>) =>
      request<{ ok: boolean; id: number }>('/admin/staff', {
        method: 'POST',
        body: JSON.stringify(data),
      }),
    updateStaff: (id: number, data: Omit<Staff, 'id'>) =>
      request<{ ok: boolean }>(`/admin/staff/${id}`, {
        method: 'PUT',
        body: JSON.stringify(data),
      }),
    toggleStaff: (id: number) =>
      request<{ ok: boolean }>(`/admin/staff/${id}/toggle`, { method: 'POST' }),
    deleteStaff: (id: number) =>
      request<{ ok: boolean }>(`/admin/staff/${id}`, { method: 'DELETE' }),
    resendVoucher: (id: number) =>
      request<{ ok: boolean; message: string }>(`/admin/staff/${id}/resend-voucher`, {
        method: 'POST',
      }),
    getStaffVoucher: (id: number) =>
      request<StaffVoucherData>(`/admin/staff/${id}/voucher`),
    issueVoucher: (staffId: number, date?: string) =>
      request<IssueVoucherResponse>('/admin/vouchers/issue', {
        method: 'POST',
        body: JSON.stringify({ staff_id: staffId, date }),
      }),
    voidVoucher: (voucherId: number, reason: string) =>
      request<{ ok: boolean; voucherId: number; reason: string }>(
        `/admin/vouchers/${voucherId}/void`,
        {
          method: 'POST',
          body: JSON.stringify({ reason }),
        }
      ),
    getVouchers: (params?: { status?: string; q?: string; tanggal?: string }) => {
      const search = new URLSearchParams()
      if (params?.status) search.set('status', params.status)
      if (params?.q) search.set('q', params.q)
      if (params?.tanggal) search.set('tanggal', params.tanggal)
      const qs = search.toString()
      return request<VoucherHistoryItem[]>(`/admin/vouchers${qs ? `?${qs}` : ''}`)
    },
    issueVouchers: (date?: string, force?: boolean, resend?: boolean) =>
      request<{
        date: string
        total_staff: number
        issued_count: number
        skipped_count: number
        failed_count: number
        skipped_holiday_or_weekend: boolean
        message: string
        details: string[]
      }>('/admin/issue-vouchers', {
        method: 'POST',
        body: JSON.stringify({ date, force, resend }),
      }),
    getVoucherPreview: () =>
      request<{
        staff_name: string
        staff_email: string
        unit: string
        date_str: string
        amount: number
        short_code: string
        qr_payload: string
        qr_png_base64: string
        valid_hours: string
        auto_schedule: string
      }>('/admin/voucher-preview'),

    // Tenants
    getTenants: () => request<{ tenants: Tenant[] }>('/admin/tenants'),
    createTenant: (data: {
      name: string
      stall: string
      owner: string
      bank_name: string
      bank_account: string
      active: boolean
      description?: string
      menu_category?: string
      open_hours?: string
      contact_phone?: string
    }) =>
      request<{ ok: boolean; id: number }>('/admin/tenants', {
        method: 'POST',
        body: JSON.stringify(data),
      }),
    updateTenant: (
      id: number,
      data: {
        name: string
        stall: string
        owner: string
        bank_name: string
        bank_account: string
        active: boolean
        description?: string
        menu_category?: string
        open_hours?: string
        contact_phone?: string
      }
    ) =>
      request<{ ok: boolean; bankChangePending?: boolean }>(`/admin/tenants/${id}`, {
        method: 'PUT',
        body: JSON.stringify(data),
      }),
    toggleTenant: (id: number) =>
      request<{ ok: boolean; id: number; active: boolean; name: string }>(
        `/admin/tenants/${id}/toggle`,
        { method: 'POST' }
      ),
    deleteTenant: (id: number) =>
      request<{ ok: boolean }>(`/admin/tenants/${id}`, { method: 'DELETE' }),
    issueCode: (id: number) =>
      request<{ ok: boolean; code: string }>(`/admin/tenants/${id}/code`, { method: 'POST' }),
    revokeDevices: (id: number) =>
      request<{ ok: boolean }>(`/admin/tenants/${id}/revoke`, { method: 'POST' }),
    getMasterPairing: () => request<MasterPairingInfo>('/admin/master-pairing'),
    generateMasterPairing: () =>
      request<MasterPairingInfo>('/admin/master-pairing', { method: 'POST' }),
    getMasterDevices: () => request<{ devices: MasterDeviceInfo[] }>('/admin/master-devices'),
    revokeMasterDevice: (deviceId: number) =>
      request<{ ok: boolean; deviceId: number }>(`/admin/master-devices/${deviceId}/revoke`, {
        method: 'POST',
      }),
    clearRevokedMasterDevices: () =>
      request<{ ok: boolean; deleted: number }>('/admin/tenants/devices/revoked', {
        method: 'DELETE',
      }),
    getTenantOverview: (id: number, month?: string) =>
      request<TenantOverviewData>(
        `/admin/tenants/${id}/overview${month ? `?month=${encodeURIComponent(month)}` : ''}`
      ),
    getTenantTransactions: (
      id: number,
      params?: { month?: string; page?: number; q?: string }
    ) => {
      const search = new URLSearchParams()
      if (params?.month) search.set('month', params.month)
      if (params?.page) search.set('page', params.page.toString())
      if (params?.q) search.set('q', params.q)
      const qs = search.toString()
      return request<TenantTransactionsData>(
        `/admin/tenants/${id}/transactions${qs ? `?${qs}` : ''}`
      )
    },
    getTenantPayouts: (id: number, month?: string) =>
      request<TenantPayoutsData>(
        `/admin/tenants/${id}/payouts${month ? `?month=${encodeURIComponent(month)}` : ''}`
      ),

    // Transaksi
    getTransactions: (params?: {
      dari?: string
      sampai?: string
      tenant?: number
      unit?: string
      status?: string
      payout?: string
      q?: string
      halaman?: number
    }) => {
      const search = new URLSearchParams()
      if (params?.dari) search.set('dari', params.dari)
      if (params?.sampai) search.set('sampai', params.sampai)
      if (params?.tenant) search.set('tenant', params.tenant.toString())
      if (params?.unit) search.set('unit', params.unit)
      if (params?.status) search.set('status', params.status)
      if (params?.payout) search.set('payout', params.payout)
      if (params?.q) search.set('q', params.q)
      if (params?.halaman) search.set('halaman', params.halaman.toString())
      return request<{
        transactions: Transaction[]
        total: number
        page: number
        pages: number
        perPage: number
        dari: string
        sampai: string
        units: string[]
        tenants: Array<{ ID: number; Name: string }>
        summary?: FinanceTransactionSummary
      }>(`/admin/transactions?${search.toString()}`)
    },
  },

  // Finance
  finance: {
    getSummary: (tanggal?: string) =>
      request<{
        date: string
        dateLabel: string
        isToday: boolean
        sum: { Issued: number; Used: number; Nominal: number; Void: number }
        unused: number
        pctUsed: number
        pctExpired: number
        pctVoid: number
        budgetIssued: number
        budgetUsed: number
        budgetExpired: number
        budgetVoid: number
        tenants: Array<{ Name: string; Count: number; Amount: number }>
        recent: Transaction[]
      }>(`/finance/summary${tanggal ? `?tanggal=${tanggal}` : ''}`),
    getDashboardStats: (tanggal?: string) =>
      request<FinanceDashboardStats>(
        `/finance/dashboard/stats${tanggal ? `?tanggal=${encodeURIComponent(tanggal)}` : ''}`
      ),
    getAccounts: () => request<{ accounts: PortalAccount[] }>('/finance/accounts'),
    createAccount: (payload: {
      username: string
      display_name: string
      password: string
      is_active: boolean
    }) =>
      request<{ ok: boolean; account: PortalAccount }>('/finance/accounts', {
        method: 'POST',
        body: JSON.stringify(payload),
      }),
    updateAccount: (
      id: number,
      payload: {
        display_name: string
        password?: string
        is_active?: boolean
      }
    ) =>
      request<{ ok: boolean; account: PortalAccount }>(`/finance/accounts/${id}`, {
        method: 'PUT',
        body: JSON.stringify(payload),
      }),
    deactivateAccount: (id: number) =>
      request<{ ok: boolean; account: PortalAccount }>(`/finance/accounts/${id}`, {
        method: 'DELETE',
      }),

    getPayouts: (tanggal?: string) =>
      request<{
        date: string
        dateLabel: string
        payouts: Array<{
          id: number
          name: string
          stall: string
          owner: string
          bankName: string
          bankAccount: string
          bankChangePending?: boolean
          bankChangedAt?: string | null
          count: number
          amount: number
          active: boolean
          transferred: boolean
          payoutStatus?: 'pending' | 'transferred' | 'cancelled' | 'disputed' | null
          payoutId?: number | null
          receiptNo?: string | null
          disputeReason?: string | null
          cancelledReason?: string | null
          isExpiredPending?: boolean
          expiredAt?: string | null
        }>
        totalCount: number
        totalAmount: number
        pendingBankChangesCount?: number
        expiredPendingCount?: number
      }>(`/finance/payouts${tanggal ? `?tanggal=${tanggal}` : ''}`),

    getPendingCount: () =>
      request<{
        tenants_with_pending_bank: number
        payouts_pending: number
        payouts_expired_pending: number
      }>('/finance/pending-count'),

    downloadPayoutReceipt: async (payoutId: number): Promise<Blob> => {
      const path = `${API_BASE}/finance/payouts/${payoutId}/receipt.pdf`
      const res = await fetch(path, { method: 'GET', credentials: 'include' })
      if (!res.ok) {
        if (res.status === 401) {
          handleUnauthorizedResponse(path)
        }
        const errorData = await res.json().catch(() => null)
        const message =
          errorData?.error ||
          errorData?.message ||
          `Gagal mengunduh kuitansi (HTTP ${res.status})`
        throw new ApiError(message, res.status)
      }
      return res.blob()
    },

    claimPayout: (tenantId: number, date: string) =>
      request<{ ok: boolean; receiptNo?: string | null; payoutId: number; amount: number }>('/finance/payouts/claim', {
        method: 'POST',
        body: JSON.stringify({ tenantId, date }),
      }),

    claimPayoutDates: (tenantId: number, dates: string[]) =>
      request<{
        ok: boolean
        receiptNo?: string | null
        payoutId: number
        amount: number
        merged?: boolean
        dates?: string[]
      }>('/finance/payouts/claim', {
        method: 'POST',
        body: JSON.stringify({ tenantId, date: dates[0] || '', dates }),
      }),

    cancelPayout: (payoutId: number, reason: string) =>
      request<{ ok: boolean; payoutId: number; status: string; cancelledReason: string }>(
        `/finance/payouts/${payoutId}/cancel`,
        { method: 'POST', body: JSON.stringify({ reason }) }
      ),

    approveManual: (
      payoutId: number,
      payload?: {
        reference_no: string
        transfer_date?: string
        proof_data?: string
        proof_mime?: string
      }
    ) =>
      request<{
        ok: boolean
        payoutId: number
        receiptNo?: string
        manualApproved?: boolean
        referenceNo?: string
        transferDate?: string
      }>(`/finance/payouts/${payoutId}/approve-manual`, {
        method: 'POST',
        body: JSON.stringify(payload ?? {}),
      }),

    resetPayoutTimer: (payoutId: number) =>
      request<{ ok: boolean; payoutId: number; remainingSeconds: number }>(
        `/finance/payouts/${payoutId}/reset-timer`,
        { method: 'POST' }
      ),

    getTenantDetail: (tenantId: number, tanggal?: string) =>
      request<FinanceTenantDetailData>(
        `/finance/tenants/${tenantId}/detail${tanggal ? `?tanggal=${encodeURIComponent(tanggal)}` : ''}`
      ),

    verifyBank: (tenantId: number) =>
      request<{ ok: boolean; tenantId: number; verified: boolean }>(
        `/finance/tenants/${tenantId}/verify-bank`,
        { method: 'POST' }
      ),

    rejectBank: (tenantId: number) =>
      request<{ ok: boolean; tenantId: number; rejected: boolean }>(
        `/finance/tenants/${tenantId}/reject-bank`,
        { method: 'POST' }
      ),

    getTenantBreakdown: (params: {
      mode?: 'day' | 'week' | 'month' | 'range'
      tanggal?: string
      dari?: string
      sampai?: string
      tenant?: number
    }) => {
      const search = new URLSearchParams()
      if (params.mode) search.set('mode', params.mode)
      if (params.tanggal) search.set('tanggal', params.tanggal)
      if (params.dari) search.set('dari', params.dari)
      if (params.sampai) search.set('sampai', params.sampai)
      if (params.tenant) search.set('tenant', String(params.tenant))
      const qs = search.toString()
      return request<FinanceTenantBreakdownResponse>(
        `/finance/tenant-breakdown${qs ? `?${qs}` : ''}`
      )
    },

    getLedger: (params: {
      mode?: 'day' | 'week' | 'month' | 'range'
      tanggal?: string
      dari?: string
      sampai?: string
      tenant?: number
      limit?: number
    }) => {
      const search = new URLSearchParams()
      if (params.mode) search.set('mode', params.mode)
      if (params.tanggal) search.set('tanggal', params.tanggal)
      if (params.dari) search.set('dari', params.dari)
      if (params.sampai) search.set('sampai', params.sampai)
      if (params.tenant) search.set('tenant', String(params.tenant))
      if (params.limit) search.set('limit', String(params.limit))
      const qs = search.toString()
      return request<FinanceLedgerResponse>(`/finance/ledger${qs ? `?${qs}` : ''}`)
    },

    getTransactions: (params?: {
      dari?: string
      sampai?: string
      tenant?: number
      unit?: string
      status?: string
      payout?: string
      q?: string
      halaman?: number
    }) => {
      const search = new URLSearchParams()
      if (params?.dari) search.set('dari', params.dari)
      if (params?.sampai) search.set('sampai', params.sampai)
      if (params?.tenant) search.set('tenant', params.tenant.toString())
      if (params?.unit) search.set('unit', params.unit)
      if (params?.status) search.set('status', params.status)
      if (params?.payout) search.set('payout', params.payout)
      if (params?.q) search.set('q', params.q)
      if (params?.halaman) search.set('halaman', params.halaman.toString())
      return request<{
        transactions: Transaction[]
        total: number
        page: number
        pages: number
        perPage: number
        dari: string
        sampai: string
        units: string[]
        tenants: Array<{ ID: number; Name: string }>
        summary?: FinanceTransactionSummary
      }>(`/finance/transactions?${search.toString()}`)
    },
  },

  // Kasir / Tenant (pakai cookie sesi kasir)
  kasir: {
    me: () => request<AuthSession>('/scan/me'),
    scan: (qr: string, items?: Array<{ id: number; qty: number }>) =>
      request<ScanResult>('/scan', {
        method: 'POST',
        body: JSON.stringify({ qr, items: items || [] }),
      }),
    scanCode: (code: string, items?: Array<{ id: number; qty: number }>) =>
      request<ScanResult>('/scan/code', {
        method: 'POST',
        body: JSON.stringify({ code, items: items || [] }),
      }),
    scanVoucher: (
      payload: string,
      items?: Array<{ id: number; qty: number }>,
      options?: { signal?: AbortSignal }
    ) => {
      // Jika format kode pendek 8-9 karakter (xxxx-xxxx atau xxxxxxxx), gunakan endpoint kode
      const clean = payload.trim().replace('-', '')
      if (clean.length === 8 && /^[a-zA-Z0-9]+$/.test(clean)) {
        return request<ScanResult>('/scan/code', {
          method: 'POST',
          body: JSON.stringify({ code: payload.trim(), items: items || [] }),
          signal: options?.signal,
        })
      }
      return request<ScanResult>('/scan', {
        method: 'POST',
        body: JSON.stringify({ qr: payload.trim(), items: items || [] }),
        signal: options?.signal,
      })
    },
    today: () => request<TodayData>('/today'),
    getToday: () => request<TodayData>('/today'),
    getHistory: (month?: string) =>
      request<TenantHistoryData>(`/history${month ? `?month=${encodeURIComponent(month)}` : ''}`),
    menu: () => request<{ items: MenuItemScan[] }>('/menu'),
    getMenu: () => request<{ items: MenuItemScan[] }>('/menu'),
    pair: (payload: { code: string; label?: string }) =>
      request<{
        ok: boolean
        mode?: 'master' | 'tenant'
        device_id?: number
        tenant_id?: number
        stall?: string
        error?: string
      }>('/scan/pair', {
        method: 'POST',
        body: JSON.stringify(payload),
      }),
    getSelectableTenants: () =>
      request<{ tenants: ScanTenantOption[]; masterPaired: boolean; deviceId?: number }>(
        '/scan/tenants'
      ),
    selectTenant: (tenantId: number) =>
      request<{ ok: boolean; tenant_id: number; stall: string; stallLocation?: string }>(
        '/scan/select-tenant',
        {
          method: 'POST',
          body: JSON.stringify({ tenant_id: tenantId }),
        }
      ),
    getDemoVoucher: () =>
      request<{
        ok: boolean
        voucherId: number
        qr_payload: string
        short_code: string
        staff_name: string
        unit: string
        amount: number
      }>('/scan/demo-voucher', { method: 'POST' }),
    getProfile: () => request<{ profile: TenantProfileData }>('/scan/profile'),
    setOpenStatus: (isOpen: boolean) =>
      request<{ ok: boolean; isOpen: boolean }>('/scan/profile/open', {
        method: 'PUT',
        body: JSON.stringify({ isOpen }),
      }),
    updateProfile: (payload: {
      name: string
      owner?: string
      description: string
      menu_category: string
      open_hours: string
      contact_phone: string
      bank_name?: string
      bank_account?: string
    }) =>
      request<{ ok: boolean; bankChangePending: boolean; profile: TenantProfileData }>(
        '/scan/profile',
        {
          method: 'PUT',
          body: JSON.stringify(payload),
        }
      ),
    uploadProfileImage: async (
      kind: 'logo' | 'cover',
      file: File
    ): Promise<{ ok: boolean; kind: string; url: string; sizeBytes: number }> => {
      const fd = new FormData()
      fd.append('kind', kind)
      fd.append('file', file)
      const res = await fetch(`${API_BASE}/scan/profile/image`, {
        method: 'POST',
        credentials: 'include',
        body: fd,
      })
      if (!res.ok) {
        if (res.status === 401) {
          handleUnauthorizedResponse('/scan/profile/image')
        }
        const err = await res.json().catch(() => null)
        throw new ApiError(
          err?.error || err?.message || `Gagal mengunggah gambar (HTTP ${res.status})`,
          res.status
        )
      }
      return res.json()
    },
    logout: (scope?: 'stall' | 'all') =>
      request<{ ok: boolean }>('/scan/logout', {
        method: 'POST',
        body: scope ? JSON.stringify({ scope }) : undefined,
      }),

    getPendingCount: () =>
      request<{
        payouts_awaiting_confirm: number
        bank_change_rejected: number
        items?: NotificationItem[]
      }>('/scan/pending-count'),
    ackNotification: (notifType: string, refId: string) =>
      request<{ ok: boolean }>('/scan/notifications/ack', {
        method: 'POST',
        body: JSON.stringify({ notifType, refId }),
      }),
    ackBankReject: () =>
      request<{ ok: boolean; acknowledged: boolean }>('/scan/pending-count/ack-bank-reject', {
        method: 'POST',
      }),

    // Pencairan (payout) milik tenant yang sedang login
    getPendingPayout: () => request<PayoutPendingResponse>('/payout/pending'),
    getPayoutHistory: (params: { mode: 'today' | 'date' | 'month'; date?: string; month?: string }) => {
      const search = new URLSearchParams({ mode: params.mode })
      if (params.date) search.set('date', params.date)
      if (params.month) search.set('month', params.month)
      return request<PayoutHistoryResponse>(`/payout/history?${search.toString()}`)
    },
    confirmPayout: (id: number) =>
      request<PayoutConfirmResult>(`/payout/${id}/confirm`, { method: 'POST' }),
    disputePayout: (id: number, reason: string) =>
      request<PayoutDisputeResult>(`/payout/${id}/dispute`, {
        method: 'POST',
        body: JSON.stringify({ reason }),
      }),
  },
}
