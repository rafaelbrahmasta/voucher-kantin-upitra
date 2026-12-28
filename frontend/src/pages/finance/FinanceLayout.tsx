import React, { useEffect, useMemo, useState } from 'react'
import { Outlet, useLocation, useNavigate } from 'react-router-dom'
import {
  LayoutDashboard,
  HandCoins,
  ReceiptText,
  Store,
  UserCog,
  Bell,
} from 'lucide-react'
import { api } from '../../services/api'
import { AUTH_EXPIRED_EVENT, resetSessionUnauthorized } from '../../services/authSession'
import { AuthSession } from '../../types'
import { AppShell, AppShellNavGroup } from '../../components/ui/AppShell'
import type { CommandSearchItem } from '../../components/ui/CommandSearchModal'
import { FocusTargetType, setFocusTarget } from '../../utils/focusTarget'

export interface FinanceOutletContext {
  role?: 'admin' | 'finance' | 'tenant' | ''
  demoMode?: boolean
}

interface FinanceNotifItem {
  key: string
  kind: 'pending_bank' | 'payout_pending' | 'payout_expired'
  tenantId: number
  tenantName: string
  payoutId?: number
  amount?: number
  voucherCount?: number
  remainingMinutes?: number | null
  isExpired?: boolean
}

const FINANCE_ACK_STORAGE_KEY = 'finance_notif_ack_v1'

function loadFinanceAckMap(): Record<string, string> {
  try {
    const raw = localStorage.getItem(FINANCE_ACK_STORAGE_KEY)
    if (!raw) return {}
    const parsed = JSON.parse(raw)
    return parsed && typeof parsed === 'object' ? parsed : {}
  } catch {
    return {}
  }
}

function saveFinanceAckMap(map: Record<string, string>): void {
  try {
    localStorage.setItem(FINANCE_ACK_STORAGE_KEY, JSON.stringify(map))
  } catch {
    /* ignore */
  }
}

export default function FinanceLayout() {
  const navigate = useNavigate()
  const location = useLocation()
  const [session, setSession] = useState<AuthSession | null>(null)
  const [loading, setLoading] = useState(true)
  const [demoMode, setDemoMode] = useState(false)
  const [stalls, setStalls] = useState<Array<{ id: number; name: string; stall: string }>>([])
  const [pendingBankCount, setPendingBankCount] = useState(0)
  const [pendingExpiredCount, setPendingExpiredCount] = useState(0)
  const [financePending, setFinancePending] = useState({
    tenants_with_pending_bank: 0,
    payouts_pending: 0,
    payouts_expired_pending: 0,
  })
  const [notifItems, setNotifItems] = useState<FinanceNotifItem[]>([])
  const [ackedMap, setAckedMap] = useState<Record<string, string>>(() => loadFinanceAckMap())
  const [notifOpen, setNotifOpen] = useState(false)

  useEffect(() => {
    const onUnauthorized = () => {
      setSession(null)
      navigate('/finance/masuk', { replace: true })
    }
    const onPendingBank = (ev: Event) => {
      const detail = (ev as CustomEvent<{ count?: number }>).detail
      if (typeof detail?.count === 'number') {
        setPendingBankCount(detail.count)
        setFinancePending((prev) => ({ ...prev, tenants_with_pending_bank: detail.count! }))
      }
    }
    const onPendingExpired = (ev: Event) => {
      const detail = (ev as CustomEvent<{ count?: number }>).detail
      if (typeof detail?.count === 'number') {
        setPendingExpiredCount(detail.count)
        setFinancePending((prev) => ({ ...prev, payouts_expired_pending: detail.count! }))
      }
    }
    window.addEventListener(AUTH_EXPIRED_EVENT, onUnauthorized)
    window.addEventListener('finance-pending-bank', onPendingBank)
    window.addEventListener('finance-pending-expired', onPendingExpired)
    checkAuth()
    return () => {
      window.removeEventListener(AUTH_EXPIRED_EVENT, onUnauthorized)
      window.removeEventListener('finance-pending-bank', onPendingBank)
      window.removeEventListener('finance-pending-expired', onPendingExpired)
    }
  }, [navigate])

  useEffect(() => {
    if (!session) return
    let stopped = false
    const run = async () => {
      if (stopped || document.hidden) return
      try {
        const [countsRes, payoutsRes] = await Promise.all([
          api.finance.getPendingCount(),
          api.finance.getPayouts().catch(() => null),
        ])
        if (stopped) return

        const bank = Number(countsRes.tenants_with_pending_bank || 0)
        const pending = Number(countsRes.payouts_pending || 0)
        const expired = Number(countsRes.payouts_expired_pending || 0)
        setFinancePending({
          tenants_with_pending_bank: bank,
          payouts_pending: pending,
          payouts_expired_pending: expired,
        })
        setPendingBankCount(bank)
        setPendingExpiredCount(expired)

        const list = payoutsRes?.payouts || []
        if (list.length > 0) {
          setStalls(
            list.map((x) => ({
              id: x.id,
              name: x.name,
              stall: x.stall || '',
            }))
          )
        }

        const collected: FinanceNotifItem[] = []
        const seenKeys = new Set<string>()
        const pendingTenantIds = new Set<number>()
        const bankTenantIds = new Set<number>()

        for (const p of list) {
          if (p.bankChangePending) {
            const key = `bank:${p.id}`
            seenKeys.add(key)
            bankTenantIds.add(p.id)
            collected.push({
              key,
              kind: 'pending_bank',
              tenantId: p.id,
              tenantName: p.name,
            })
          }
          if (p.payoutStatus === 'pending' && p.payoutId) {
            const isExp = Boolean(p.isExpiredPending)
            const remMin = p.expiredAt
              ? Math.max(0, Math.ceil((new Date(p.expiredAt).getTime() - Date.now()) / 60000))
              : null
            const key = `payout:${p.payoutId}`
            seenKeys.add(key)
            pendingTenantIds.add(p.id)
            collected.push({
              key,
              kind: isExp ? 'payout_expired' : 'payout_pending',
              tenantId: p.id,
              tenantName: p.name,
              payoutId: p.payoutId,
              amount: Number(p.amount || 0),
              voucherCount: Number(p.count || 0),
              remainingMinutes: remMin,
              isExpired: isExp,
            })
          }
        }

        // Jika ada payout pending dari tanggal sebelumnya (tidak muncul di GET /payouts hari ini),
        // ambil rincian spesifik per stan dari GET /finance/tenants/:id/detail (endpoint existing).
        const expectedPendingTotal = pending + expired
        if (
          (pendingTenantIds.size < expectedPendingTotal || bankTenantIds.size < bank) &&
          list.length > 0
        ) {
          const candidates = list.filter(
            (x) => !pendingTenantIds.has(x.id) || !bankTenantIds.has(x.id)
          )
          const details = await Promise.allSettled(
            candidates.map((c) => api.finance.getTenantDetail(c.id))
          )
          if (stopped) return
          for (const dRes of details) {
            if (dRes.status !== 'fulfilled') continue
            const d = dRes.value
            if (d.tenant.bankChangePending) {
              const key = `bank:${d.tenant.id}`
              if (!seenKeys.has(key)) {
                seenKeys.add(key)
                collected.push({
                  key,
                  kind: 'pending_bank',
                  tenantId: d.tenant.id,
                  tenantName: d.tenant.name,
                })
              }
            }
            if (d.pending) {
              const key = `payout:${d.pending.id}`
              if (!seenKeys.has(key)) {
                seenKeys.add(key)
                const isExp = Boolean(
                  d.pending.isExpiredPending ??
                    d.pending.is_expired ??
                    d.pending.remaining_seconds <= 0
                )
                const vCount = (d.pending.dates || []).reduce(
                  (sum, dt) => sum + Number(dt.voucher_count || 0),
                  0
                )
                collected.push({
                  key,
                  kind: isExp ? 'payout_expired' : 'payout_pending',
                  tenantId: d.tenant.id,
                  tenantName: d.tenant.name,
                  payoutId: d.pending.id,
                  amount: Number(d.pending.amount || 0),
                  voucherCount: vCount,
                  remainingMinutes: Math.max(
                    0,
                    Math.ceil(Number(d.pending.remaining_seconds || 0) / 60)
                  ),
                  isExpired: isExp,
                })
              }
            }
          }
        }

        setNotifItems(collected)
      } catch {
        /* non-kritis */
      }
    }
    void run()
    const intervalId = window.setInterval(() => void run(), 30000)
    const handleVisibility = () => {
      if (!document.hidden) void run()
    }
    document.addEventListener('visibilitychange', handleVisibility)
    return () => {
      stopped = true
      window.clearInterval(intervalId)
      document.removeEventListener('visibilitychange', handleVisibility)
    }
  }, [session])

  const checkAuth = async () => {
    try {
      const data = await api.auth.me()
      if (!data.authenticated || (data.role !== 'finance' && data.role !== 'admin')) {
        setSession(null)
        navigate('/finance/masuk', { replace: true })
      } else {
        resetSessionUnauthorized()
        setSession(data)
        api.config
          .get()
          .then((c) => setDemoMode(Boolean(c.demoMode)))
          .catch(() => {})
        api.finance
          .getPayouts()
          .then((p) => {
            const list = p.payouts || []
            setStalls(
              list.map((x) => ({
                id: x.id,
                name: x.name,
                stall: x.stall || '',
              }))
            )
            setPendingBankCount(
              p.pendingBankChangesCount ?? list.filter((x) => x.bankChangePending).length
            )
            setPendingExpiredCount(
              p.expiredPendingCount ?? list.filter((x) => x.isExpiredPending).length
            )
          })
          .catch(() => {})
      }
    } catch {
      setSession(null)
      navigate('/finance/masuk', { replace: true })
    } finally {
      setLoading(false)
    }
  }

  const handleLogout = async () => {
    try {
      await api.auth.logout()
      setSession(null)
      navigate('/finance/masuk', { replace: true })
    } catch (err) {
      console.error('Logout error', err)
    }
  }

  const commandItems = useMemo<CommandSearchItem[]>(() => {
    const pages: CommandSearchItem[] = [
      {
        id: 'fin-dashboard',
        group: 'Halaman Keuangan',
        label: 'Ringkasan kas',
        subtitle: 'KPI kas keluar, grafik, & porsi stan',
        icon: LayoutDashboard,
        onSelect: () => navigate('/finance'),
      },
      {
        id: 'fin-payouts',
        group: 'Halaman Keuangan',
        label: 'Rekap pencairan',
        subtitle: 'Pencairan, rincian per stan, & buku besar',
        keywords: 'buku besar ledger rincian ekspor csv verifikasi rekening',
        icon: HandCoins,
        onSelect: () => navigate('/finance/pencairan'),
      },
      {
        id: 'fin-tx',
        group: 'Halaman Keuangan',
        label: 'Audit transaksi',
        subtitle: 'Daftar transaksi voucher & ekspor CSV',
        icon: ReceiptText,
        onSelect: () => navigate('/finance/transaksi'),
      },
      {
        id: 'fin-akun',
        group: 'Halaman Keuangan',
        label: 'Kelola Akun Finance',
        subtitle: 'Tambah, edit, reset password akun finance',
        keywords: 'user akun finance password role',
        icon: UserCog,
        onSelect: () => navigate('/finance/akun'),
      },
    ]

    const stallItems: CommandSearchItem[] = stalls.map((s) => ({
      id: `fin-stall-${s.id}`,
      group: 'Stan Kantin',
      label: s.name,
      subtitle: `${s.stall || 'Stan'} · Lihat rincian pencairan`,
      icon: Store,
      onSelect: () => navigate(`/finance/pencairan?tenant=${s.id}`),
    }))

    return [...pages, ...stallItems]
  }, [navigate, stalls])

  if (loading || !session) {
    return (
      <div
        data-theme="finance"
        className="min-h-screen app-bg-canvas flex items-center justify-center text-ink"
      >
        <div className="bg-surface rounded-[16px] px-6 py-5 shadow-frame flex flex-col items-center gap-3">
          <div className="w-9 h-9 border-4 border-accent border-t-transparent rounded-full animate-spin" />
          <p className="text-sm font-medium text-muted">Memuat portal Biro Keuangan...</p>
        </div>
      </div>
    )
  }

  const navGroups: AppShellNavGroup[] = [
    {
      id: 'menu',
      title: 'Menu',
      items: [
        { to: '/finance', label: 'Ringkasan kas', icon: LayoutDashboard, end: true },
        {
          to: '/finance/pencairan',
          label: 'Rekap pencairan',
          icon: HandCoins,
          badge:
            pendingBankCount > 0
              ? pendingBankCount
              : pendingExpiredCount > 0
                ? pendingExpiredCount
                : '16:00',
          badgeVariant:
            pendingBankCount > 0
              ? 'danger'
              : pendingExpiredCount > 0
                ? 'warning'
                : 'accent',
          secondaryBadge:
            pendingBankCount > 0 && pendingExpiredCount > 0
              ? pendingExpiredCount
              : undefined,
          secondaryBadgeVariant: 'warning',
        },
      ],
    },
    {
      id: 'laporan',
      title: 'Laporan',
      items: [
        { to: '/finance/transaksi', label: 'Audit transaksi', icon: ReceiptText },
      ],
    },
    {
      id: 'pengaturan',
      title: 'Pengaturan',
      items: [
        { to: '/finance/akun', label: 'Kelola Akun Finance', icon: UserCog },
      ],
    },
  ]

  const topbarTitle = location.pathname.includes('/pencairan') || location.pathname.includes('/payouts')
    ? 'Rekap Pencairan'
    : location.pathname.includes('/transaksi')
      ? 'Audit Transaksi'
      : location.pathname.includes('/akun')
        ? 'Kelola Akun Finance'
        : 'Ringkasan Kas'

  const initials = (session?.displayName || 'BK')
    .split(' ')
    .map((w) => w[0])
    .join('')
    .slice(0, 2)
    .toUpperCase()

  const financePendingTotal =
    financePending.tenants_with_pending_bank +
    financePending.payouts_pending +
    financePending.payouts_expired_pending

  const unreadItems = notifItems.filter((it) => !ackedMap[it.key])
  const unreadCount = notifItems.length > 0 ? unreadItems.length : financePendingTotal

  const hasUnreadBank =
    notifItems.length > 0
      ? unreadItems.some((it) => it.kind === 'pending_bank')
      : financePending.tenants_with_pending_bank > 0
  const hasUnreadExpired =
    notifItems.length > 0
      ? unreadItems.some((it) => it.kind === 'payout_expired')
      : financePending.payouts_expired_pending > 0

  const financeBadgeClass = hasUnreadBank
    ? 'bg-red-500 text-white'
    : hasUnreadExpired
      ? 'bg-amber-500 text-white'
      : 'bg-yellow-400 text-yellow-950'

  const ackFinanceNotif = (key: string) => {
    setAckedMap((prev) => {
      if (prev[key]) return prev
      const next = { ...prev, [key]: new Date().toISOString() }
      saveFinanceAckMap(next)
      return next
    })
  }

  const formatRupiahShort = (val: number) =>
    new Intl.NumberFormat('id-ID', {
      style: 'currency',
      currency: 'IDR',
      maximumFractionDigits: 0,
    }).format(val || 0)

  const handleViewNotifItem = (item: FinanceNotifItem) => {
    setNotifOpen(false)
    if (item.payoutId) {
      try {
        sessionStorage.setItem('focusPayout', String(item.payoutId))
        sessionStorage.setItem('focusPayoutTenant', String(item.tenantId))
      } catch {
        /* ignore */
      }
    }
    setFocusTarget({
      type: item.kind,
      refId: String(item.payoutId ?? item.tenantId),
      tenantId: item.tenantId,
    })
    navigate('/finance/pencairan')
    // ACK otomatis setelah user melihat & scroll menuju item (disimpan di localStorage)
    if (!ackedMap[item.key]) {
      window.setTimeout(() => {
        ackFinanceNotif(item.key)
      }, 900)
    }
  }

  const sortedNotifItems = [...notifItems].sort((a, b) => {
    const aAck = Boolean(ackedMap[a.key])
    const bAck = Boolean(ackedMap[b.key])
    if (aAck !== bAck) return aAck ? 1 : -1
    const rank = (k: FinanceNotifItem['kind']) =>
      k === 'pending_bank' ? 0 : k === 'payout_expired' ? 1 : 2
    return rank(a.kind) - rank(b.kind)
  })

  const financeNotificationBell = (
    <div className="relative">
      <button
        type="button"
        onClick={() => setNotifOpen((v) => !v)}
        aria-label="Notifikasi Finance"
        aria-expanded={notifOpen}
        className="relative min-w-[38px] min-h-[38px] rounded-[10px] border border-line bg-surface hover:bg-frame-bg flex items-center justify-center text-ink transition-colors cursor-pointer"
      >
        <Bell className="w-4 h-4" strokeWidth={1.75} />
        {unreadCount > 0 && (
          <span
            className={`absolute -top-1 -right-1 min-w-[18px] h-[18px] px-1 rounded-full text-[10px] font-bold flex items-center justify-center ${financeBadgeClass}`}
          >
            {unreadCount}
          </span>
        )}
      </button>
      {notifOpen && (
        <div className="absolute right-0 top-11 w-96 max-w-[calc(100vw-2rem)] max-h-[70vh] overflow-y-auto rounded-2xl border border-line bg-surface shadow-xl p-3 space-y-2 z-50">
          <div className="flex items-center justify-between gap-2 pb-1.5 border-b border-line">
            <div className="text-xs font-bold text-ink flex items-center gap-1.5">
              <span>🔔 Notifikasi Finance</span>
            </div>
            <button
              type="button"
              onClick={() => setNotifOpen(false)}
              className="text-[11px] text-muted hover:text-ink cursor-pointer"
            >
              Tutup
            </button>
          </div>
          {sortedNotifItems.length === 0 && financePendingTotal === 0 ? (
            <div className="text-[11px] text-ink-muted italic py-2 text-center">
              Tidak ada notifikasi baru.
            </div>
          ) : (
            <div className="space-y-2">
              {sortedNotifItems.map((item) => {
                const isAcked = Boolean(ackedMap[item.key])
                const tone = isAcked
                  ? 'border-line bg-frame-bg/60 text-ink opacity-55'
                  : item.kind === 'pending_bank'
                    ? 'border-red-200 bg-red-50 hover:bg-red-100/80 text-red-950'
                    : item.kind === 'payout_expired'
                      ? 'border-amber-300 bg-amber-50 hover:bg-amber-100/80 text-amber-950'
                      : 'border-yellow-300 bg-yellow-50 hover:bg-yellow-100/80 text-yellow-950'
                const icon =
                  item.kind === 'pending_bank'
                    ? '🔴'
                    : item.kind === 'payout_expired'
                      ? '🟠'
                      : '🟡'
                return (
                  <div
                    key={item.key}
                    className={`w-full rounded-xl border px-3 py-2.5 text-[11px] transition-all flex items-start justify-between gap-2.5 ${tone}`}
                  >
                    <div className="min-w-0 flex-1 space-y-0.5">
                      <div className="leading-snug">
                        <span className="mr-1">{icon}</span>
                        <span className="font-bold">{item.tenantName}</span>
                        {item.kind === 'pending_bank' ? (
                          <span className="font-medium"> — Perubahan Rekening</span>
                        ) : (
                          <span className="font-semibold tabular-nums">
                            {' '}
                            — {formatRupiahShort(item.amount || 0)}
                            {item.voucherCount && item.voucherCount > 0
                              ? ` (${item.voucherCount} voucher)`
                              : ''}
                          </span>
                        )}
                      </div>
                      <div
                        className={`text-[10px] ${
                          item.kind === 'payout_expired' && !isAcked
                            ? 'font-bold text-red-700'
                            : 'opacity-80'
                        }`}
                      >
                        {item.kind === 'pending_bank'
                          ? 'Menunggu verifikasi Biro Keuangan'
                          : item.isExpired
                            ? 'Batas waktu: Habis'
                            : item.remainingMinutes != null
                              ? `Batas waktu: ${item.remainingMinutes} menit lagi`
                              : 'Menunggu konfirmasi kasir'}
                      </div>
                    </div>
                    <div className="shrink-0 flex flex-col items-end gap-1 pt-0.5">
                      <button
                        type="button"
                        onClick={() => handleViewNotifItem(item)}
                        className="font-bold whitespace-nowrap hover:underline cursor-pointer"
                      >
                        Lihat →
                      </button>
                      {isAcked && (
                        <span className="inline-flex items-center gap-0.5 text-[10px] font-semibold text-emerald-700 whitespace-nowrap">
                          ✓ dibaca
                        </span>
                      )}
                    </div>
                  </div>
                )
              })}
            </div>
          )}
        </div>
      )}
    </div>
  )

  return (
    <AppShell
      theme="finance"
      systemSubtitle="Portal Biro Keuangan"
      topbarTitle={topbarTitle}
      topbarActions={financeNotificationBell}
      navGroups={navGroups}
      userName={session?.displayName || 'Biro Keuangan'}
      userRole="Biro Keuangan"
      userInitials={initials}
      onLogout={handleLogout}
      showLogoutInTopbar
      commandItems={commandItems}
      searchPlaceholder="Cari laporan, fitur, atau stan..."
    >
      <Outlet context={{ role: session.role, demoMode } satisfies FinanceOutletContext} />
    </AppShell>
  )
}
