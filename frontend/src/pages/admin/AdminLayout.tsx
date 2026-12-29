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
  Bell,
} from 'lucide-react'
import { api } from '../../services/api'
import { AUTH_EXPIRED_EVENT, resetSessionUnauthorized } from '../../services/authSession'
import { AuthSession, NotificationItem, Tenant } from '../../types'
import { AppShell, AppShellNavGroup } from '../../components/ui/AppShell'
import type { CommandSearchItem } from '../../components/ui/CommandSearchModal'
import { FocusTargetType, setFocusTarget } from '../../utils/focusTarget'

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
  const [adminPending, setAdminPending] = useState({
    tenants_with_pending_bank: 0,
    new_master_devices: 0,
    new_tenants_today: 0,
  })
  const [adminNotifItems, setAdminNotifItems] = useState<NotificationItem[]>([])
  const [notifOpen, setNotifOpen] = useState(false)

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

  useEffect(() => {
    if (!session) return
    let stopped = false
    const run = () => {
      if (stopped || document.hidden) return
      api.admin
        .getPendingCount()
        .then((r) => {
          if (stopped) return
          setAdminPending({
            tenants_with_pending_bank: Number(r.tenants_with_pending_bank || 0),
            new_master_devices: Number(r.new_master_devices || 0),
            new_tenants_today: Number(r.new_tenants_today || 0),
          })
          setAdminNotifItems(Array.isArray(r.items) ? r.items : [])
        })
        .catch(() => {})
    }
    run()
    const intervalId = window.setInterval(run, 30000)
    const handleVisibility = () => {
      if (!document.hidden) run()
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
          <div className="w-9 h-9 border-4 border-accent border-t-transparent rounded-full animate-spin" />
          <p className="text-sm font-medium text-muted">Memuat portal Admin IT...</p>
        </div>
      </div>
    )
  }

  const navGroups: AppShellNavGroup[] = [
    {
      id: 'menu',
      title: 'Menu',
      items: [
        { to: '/admin', label: 'Dashboard', icon: LayoutDashboard, end: true },
        { to: '/admin/pegawai', label: 'Data pegawai', icon: IdCard },
        { to: '/admin/staf', label: 'Dosen & staf', icon: Users },
        {
          to: '/admin/tenant',
          label: 'Stan kantin',
          icon: Store,
          badge:
            adminPending.tenants_with_pending_bank > 0
              ? adminPending.tenants_with_pending_bank
              : undefined,
          badgeVariant: 'danger',
        },
        { to: '/admin/voucher', label: 'Riwayat voucher', icon: Ticket },
        { to: '/admin/transaksi', label: 'Riwayat transaksi', icon: ReceiptText },
        { to: '/admin/email', label: 'Status email', icon: Mail },
      ],
    },
    {
      id: 'pengaturan',
      title: 'Pengaturan',
      items: [{ to: '/admin/akun', label: 'Kelola Akun', icon: UserCog }],
    },
  ]

  const ackAdminNotif = (item: NotificationItem) => {
    if (item.acked) return
    setAdminNotifItems((prev) =>
      prev.map((x) =>
        x.notifType === item.notifType && x.refId === item.refId
          ? { ...x, acked: true, ackedAt: new Date().toISOString() }
          : x
      )
    )
    setAdminPending((prev) => ({
      tenants_with_pending_bank:
        item.notifType === 'pending_bank'
          ? Math.max(0, prev.tenants_with_pending_bank - 1)
          : prev.tenants_with_pending_bank,
      new_master_devices:
        item.notifType === 'new_device'
          ? Math.max(0, prev.new_master_devices - 1)
          : prev.new_master_devices,
      new_tenants_today:
        item.notifType === 'new_tenant'
          ? Math.max(0, prev.new_tenants_today - 1)
          : prev.new_tenants_today,
    }))
    void api.admin.ackNotification(item.notifType, item.refId).catch(() => {})
  }

  const handleViewAdminNotif = (item: NotificationItem) => {
    setNotifOpen(false)
    const idPart = item.refId ? item.refId.split(':')[0] : undefined
    setFocusTarget({ type: item.notifType as FocusTargetType, refId: idPart })
    navigate('/admin/tenant')
    // Tandai dibaca otomatis setelah user sempat melihat item (1.5 detik)
    if (!item.acked) {
      window.setTimeout(() => {
        ackAdminNotif(item)
      }, 1500)
    }
  }

  const adminPendingTotal =
    adminPending.tenants_with_pending_bank +
    adminPending.new_master_devices +
    adminPending.new_tenants_today

  const adminNotifTone = (notifType: string, acked: boolean) => {
    if (acked) return 'border-line bg-frame-bg/60 text-ink opacity-50'
    if (notifType === 'pending_bank') return 'border-amber-200 bg-amber-50 hover:bg-amber-100 text-amber-900'
    if (notifType === 'new_device') return 'border-sky-200 bg-sky-50 hover:bg-sky-100 text-sky-900'
    return 'border-emerald-200 bg-emerald-50 hover:bg-emerald-100 text-emerald-900'
  }

  const adminNotifEmoji = (notifType: string) => {
    if (notifType === 'pending_bank') return '🏪'
    if (notifType === 'new_device') return '📱'
    return '🆕'
  }

  const adminNotificationBell = (
    <div className="relative">
      <button
        type="button"
        onClick={() => setNotifOpen((v) => !v)}
        aria-label="Notifikasi"
        aria-expanded={notifOpen}
        title="Notifikasi"
        className="relative w-9 h-9 rounded-[10px] border border-line bg-surface hover:bg-frame-bg text-muted hover:text-ink inline-flex items-center justify-center transition-colors cursor-pointer"
      >
        <Bell className="w-4 h-4" strokeWidth={1.75} aria-hidden="true" />
        {adminPendingTotal > 0 && (
          <span className="absolute -top-1 -right-1 min-w-[20px] h-5 px-1 rounded-full bg-red-500 text-white text-[10px] font-bold flex items-center justify-center animate-pulse">
            {adminPendingTotal > 9 ? '9+' : adminPendingTotal}
          </span>
        )}
      </button>
      {notifOpen && (
        <div className="absolute right-0 top-11 w-80 max-w-[calc(100vw-2rem)] max-h-[65vh] overflow-y-auto rounded-2xl border border-line bg-surface shadow-xl p-3 space-y-2 z-50">
          <div className="flex items-center justify-between gap-2">
            <div className="text-xs font-bold text-ink">Notifikasi Admin</div>
            <button
              type="button"
              onClick={() => setNotifOpen(false)}
              className="text-[11px] text-muted hover:text-ink cursor-pointer"
            >
              Tutup
            </button>
          </div>
          {adminNotifItems.length === 0 ? (
            <div className="text-[11px] text-ink-muted italic py-1">
              Tidak ada notifikasi baru.
            </div>
          ) : (
            <div className="space-y-1.5">
              {adminNotifItems.map((item) => (
                <div
                  key={`${item.notifType}:${item.refId}`}
                  className={`w-full text-left rounded-xl border px-3 py-2 text-[11px] transition-all flex items-start justify-between gap-2 ${adminNotifTone(item.notifType, item.acked)}`}
                >
                  <button
                    type="button"
                    onClick={() => handleViewAdminNotif(item)}
                    className="flex-1 min-w-0 text-left cursor-pointer"
                  >
                    <div className="font-semibold truncate">
                      {adminNotifEmoji(item.notifType)} {item.title}
                    </div>
                    <div className="text-[10px] opacity-80 truncate mt-0.5">{item.subtitle}</div>
                  </button>
                  <div className="shrink-0 flex flex-col items-end gap-1 pt-0.5">
                    <button
                      type="button"
                      onClick={() => handleViewAdminNotif(item)}
                      className="font-bold whitespace-nowrap hover:underline cursor-pointer"
                    >
                      Lihat →
                    </button>
                    {item.acked ? (
                      <span className="inline-flex items-center gap-0.5 text-[10px] font-semibold text-emerald-700 whitespace-nowrap">
                        ✓ dibaca
                      </span>
                    ) : (
                      <button
                        type="button"
                        onClick={(e) => {
                          e.stopPropagation()
                          ackAdminNotif(item)
                        }}
                        className="text-[10px] font-medium opacity-75 hover:opacity-100 whitespace-nowrap cursor-pointer"
                        title="Tandai sudah dibaca"
                      >
                        ✓ Tandai dibaca
                      </button>
                    )}
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  )

  const initials = (session?.displayName || 'AD')
    .split(' ')
    .map((w) => w[0])
    .join('')
    .slice(0, 2)
    .toUpperCase()

  const sidebarFooter = (
    <div
      className="rounded-[14px] p-3 text-white shadow-sm"
      style={{ background: 'linear-gradient(145deg, var(--accent) 0%, var(--accent-hover) 100%)' }}
    >
      <div className="flex items-baseline justify-between gap-2">
        <div className="text-[11px] font-medium text-white/85 truncate">Penerbitan hari ini</div>
        <div className="flex items-baseline gap-1 tabular-nums shrink-0">
          <span className="text-xl font-bold leading-none">{todayIssued}</span>
          <span className="text-[11px] text-white/85">terbit</span>
        </div>
      </div>
      <div className="mt-1 text-[11px] text-white/85 tabular-nums truncate">
        {todayIssued > 0
          ? `${todayUsed} dari ${todayIssued} voucher terpakai`
          : 'Jadwal otomatis pukul 10:00 WIB'}
      </div>
      <button
        type="button"
        onClick={handleSidebarIssueClick}
        className="mt-2 w-full min-h-[34px] px-3 py-1.5 rounded-[10px] bg-surface hover:bg-accent-soft text-accent-text text-xs font-semibold inline-flex items-center justify-center gap-1.5 transition-colors cursor-pointer portal-focus"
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
      sidebarFooter={sidebarFooter}
      userName={session?.displayName || 'Administrator IT'}
      userRole="Admin IT"
      userInitials={initials}
      onLogout={handleLogout}
      showLogoutInTopbar
      topbarActions={adminNotificationBell}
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
