import React, { useEffect, useMemo, useState } from 'react'
import { Outlet, useNavigate } from 'react-router-dom'
import {
  Users,
  IdCard,
  Mail,
  Store,
  ReceiptText,
  Ticket,
  LayoutDashboard,
  Send,
  UserCog,
} from 'lucide-react'
import { api } from '../../services/api'
import { AUTH_EXPIRED_EVENT, resetSessionUnauthorized } from '../../services/authSession'
import { AuthSession, Tenant } from '../../types'
import { AppShell, AppShellNavGroup } from '../../components/ui/AppShell'
import type { CommandSearchItem } from '../../components/ui/CommandSearchModal'

export interface AdminOutletContext {
  refreshSidebarStats: () => void
  sidebarIssueTrigger: number
  demoMode: boolean
}

const getTodayWib = () =>
  new Intl.DateTimeFormat('en-CA', { timeZone: 'Asia/Jakarta' }).format(new Date())

export default function AdminLayout() {
  const navigate = useNavigate()
  const [session, setSession] = useState<AuthSession | null>(null)
  const [loading, setLoading] = useState(true)
  const [todayIssued, setTodayIssued] = useState<number>(0)
  const [todayUsed, setTodayUsed] = useState<number>(0)
  const [sidebarIssueTrigger, setSidebarIssueTrigger] = useState<number>(0)
  const [demoMode, setDemoMode] = useState<boolean>(false)
  const [tenants, setTenants] = useState<Tenant[]>([])

  const refreshSidebarStats = () => {
    api.config
      .get()
      .then((c) => setDemoMode(Boolean(c.demoMode)))
      .catch(() => {})
    api.admin
      .getTenants()
      .then((r) => setTenants(r.tenants || []))
      .catch(() => {})
    api.admin
      .getSummary(getTodayWib())
      .then((sum) => {
        setTodayIssued(sum.sum?.Issued || 0)
        setTodayUsed(sum.sum?.Used || 0)
      })
      .catch(() => {})
  }

  useEffect(() => {
    const onUnauthorized = () => {
      setSession(null)
      navigate('/admin/masuk', { replace: true })
    }
    window.addEventListener(AUTH_EXPIRED_EVENT, onUnauthorized)
    checkAuth()
    return () => {
      window.removeEventListener(AUTH_EXPIRED_EVENT, onUnauthorized)
    }
  }, [navigate])

  const checkAuth = async () => {
    try {
      const data = await api.auth.me()
      if (!data.authenticated || data.role !== 'admin') {
        setSession(null)
        navigate('/admin/masuk', { replace: true })
      } else {
        resetSessionUnauthorized()
        setSession(data)
        refreshSidebarStats()
      }
    } catch {
      setSession(null)
      navigate('/admin/masuk', { replace: true })
    } finally {
      setLoading(false)
    }
  }

  const handleLogout = async () => {
    try {
      await api.auth.logout()
      setSession(null)
      navigate('/admin/masuk', { replace: true })
    } catch (err) {
      console.error('Logout error', err)
    }
  }

  const handleSidebarIssueClick = () => {
    navigate('/admin')
    setSidebarIssueTrigger((n) => n + 1)
  }

  const commandItems = useMemo<CommandSearchItem[]>(() => {
    const pageItems: CommandSearchItem[] = [
      {
        id: 'adm-dashboard',
        group: 'Halaman Admin IT',
        label: 'Dashboard',
        subtitle: 'Ringkasan penerbitan & penukaran voucher',
        icon: LayoutDashboard,
        onSelect: () => navigate('/admin'),
      },
      {
        id: 'adm-pegawai',
        group: 'Halaman Admin IT',
        label: 'Data pegawai',
        subtitle: 'Master pegawai aktif & impor data',
        icon: IdCard,
        onSelect: () => navigate('/admin/pegawai'),
      },
      {
        id: 'adm-staf',
        group: 'Halaman Admin IT',
        label: 'Dosen & staf',
        subtitle: 'Kelola penerima voucher aktif',
        icon: Users,
        onSelect: () => navigate('/admin/staf'),
      },
      {
        id: 'adm-tenant',
        group: 'Halaman Admin IT',
        label: 'Stan kantin & Master Pairing',
        subtitle: 'CRUD stan, kode pairing global, perangkat',
        keywords: 'pairing qr master revoke suspend',
        icon: Store,
        onSelect: () => navigate('/admin/tenant'),
      },
      {
        id: 'adm-voucher',
        group: 'Halaman Admin IT',
        label: 'Riwayat voucher',
        subtitle: 'Status voucher harian & lihat QR baru',
        icon: Ticket,
        onSelect: () => navigate('/admin/voucher'),
      },
      {
        id: 'adm-tx',
        group: 'Halaman Admin IT',
        label: 'Riwayat transaksi',
        subtitle: 'Filter transaksi penukaran per stan',
        icon: ReceiptText,
        onSelect: () => navigate('/admin/transaksi'),
      },
      {
        id: 'adm-mail',
        group: 'Halaman Admin IT',
        label: 'Status email',
        subtitle: 'Antrean outbox & uji kirim',
        icon: Mail,
        onSelect: () => navigate('/admin/email'),
      },
      {
        id: 'adm-akun',
        group: 'Halaman Admin IT',
        label: 'Kelola Akun',
        subtitle: 'Akun Admin IT, Finance, dan Stan / Kasir',
        keywords: 'user password role akun admin finance stan',
        icon: UserCog,
        onSelect: () => navigate('/admin/akun'),
      },
    ]

    const tenantItems: CommandSearchItem[] = tenants.map((t) => ({
      id: `adm-stall-${t.id}`,
      group: 'Stan Kantin',
      label: t.name,
      subtitle: `${t.stall || 'Stan'} · ${t.active ? 'Aktif' : 'Ditangguhkan'}`,
      keywords: `${t.owner} ${t.menu_category || ''}`,
      icon: Store,
      onSelect: () => navigate(`/admin/stan/${t.id}`),
    }))

    return [...pageItems, ...tenantItems]
  }, [navigate, tenants])

  if (loading || !session) {
    return (
      <div
        data-theme="admin"
        className="min-h-screen app-bg-canvas flex items-center justify-center text-muted"
      >
        <div className="flex flex-col items-center gap-3">
          <div className="w-9 h-9 border-4 border-[#4688BD] border-t-transparent rounded-full animate-spin" />
          <p className="text-sm font-medium text-muted">Memuat portal Admin IT...</p>
        </div>
      </div>
    )
  }

  const navGroups: AppShellNavGroup[] = [
    {
      id: 'utama',
      title: 'Utama',
      items: [
        { to: '/admin', label: 'Dashboard', icon: LayoutDashboard, end: true },
        { to: '/admin/pegawai', label: 'Data pegawai', icon: IdCard },
        { to: '/admin/staf', label: 'Dosen & staf', icon: Users },
      ],
    },
    {
      id: 'manajemen',
      title: 'Operasional',
      collapsible: true,
      defaultOpen: true,
      items: [
        { to: '/admin/tenant', label: 'Stan kantin', icon: Store },
        { to: '/admin/voucher', label: 'Riwayat voucher', icon: Ticket },
        { to: '/admin/transaksi', label: 'Riwayat transaksi', icon: ReceiptText },
        { to: '/admin/email', label: 'Status email', icon: Mail },
      ],
    },
  ]

  const initials = (session?.displayName || 'AD')
    .split(' ')
    .map((w) => w[0])
    .join('')
    .slice(0, 2)
    .toUpperCase()

  const sidebarFooter = (
    <div
      className="rounded-[16px] p-4 text-white shadow-sm"
      style={{ background: 'linear-gradient(145deg, #4688BD 0%, #316796 100%)' }}
    >
      <div className="text-[11px] font-medium text-white/85">Penerbitan hari ini</div>
      <div className="mt-1 flex items-baseline gap-1.5 tabular-nums">
        <span className="text-2xl font-bold leading-none">{todayIssued}</span>
        <span className="text-xs text-white/85">terbit</span>
      </div>
      <div className="mt-1.5 text-[11px] text-white/85 tabular-nums">
        {todayIssued > 0
          ? `${todayUsed} dari ${todayIssued} voucher terpakai`
          : 'Jadwal otomatis pukul 10:00 WIB'}
      </div>
      <button
        type="button"
        onClick={handleSidebarIssueClick}
        className="mt-3 w-full min-h-[38px] px-3 py-2 rounded-[10px] bg-white hover:bg-[#EAF2F8] text-[#2B6291] text-xs font-semibold inline-flex items-center justify-center gap-1.5 transition-colors cursor-pointer"
      >
        <Send className="w-3.5 h-3.5" strokeWidth={2} aria-hidden="true" />
        <span>Terbitkan voucher</span>
      </button>
    </div>
  )

  return (
    <AppShell
      theme="admin"
      systemSubtitle="Portal Admin IT"
      navGroups={navGroups}
      bottomAccountItem={{ to: '/admin/akun', label: 'Kelola Akun', icon: UserCog }}
      sidebarFooter={sidebarFooter}
      userName={session?.displayName || 'Administrator IT'}
      userRole="Admin IT"
      userInitials={initials}
      onLogout={handleLogout}
      showLogoutInTopbar
      commandItems={commandItems}
      searchPlaceholder="Cari halaman, fitur, atau stan..."
    >
      <Outlet
        context={
          {
            refreshSidebarStats,
            sidebarIssueTrigger,
            demoMode,
          } satisfies AdminOutletContext
        }
      />
    </AppShell>
  )
}
