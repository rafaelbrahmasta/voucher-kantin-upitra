import React, { useEffect, useMemo, useState } from 'react'
import { Outlet, useLocation, useNavigate } from 'react-router-dom'
import {
  LayoutDashboard,
  HandCoins,
  ReceiptText,
  Store,
  UserCog,
} from 'lucide-react'
import { api } from '../../services/api'
import { AUTH_EXPIRED_EVENT, resetSessionUnauthorized } from '../../services/authSession'
import { AuthSession } from '../../types'
import { AppShell, AppShellNavGroup } from '../../components/ui/AppShell'
import type { CommandSearchItem } from '../../components/ui/CommandSearchModal'

export interface FinanceOutletContext {
  role?: 'admin' | 'finance' | 'tenant' | ''
  demoMode?: boolean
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

  useEffect(() => {
    const onUnauthorized = () => {
      setSession(null)
      navigate('/finance/masuk', { replace: true })
    }
    const onPendingBank = (ev: Event) => {
      const detail = (ev as CustomEvent<{ count?: number }>).detail
      if (typeof detail?.count === 'number') setPendingBankCount(detail.count)
    }
    const onPendingExpired = (ev: Event) => {
      const detail = (ev as CustomEvent<{ count?: number }>).detail
      if (typeof detail?.count === 'number') setPendingExpiredCount(detail.count)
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

  return (
    <AppShell
      theme="finance"
      systemSubtitle="Portal Biro Keuangan"
      topbarTitle={topbarTitle}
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
