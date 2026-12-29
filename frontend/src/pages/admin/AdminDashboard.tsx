import React, { useEffect, useRef, useState } from 'react'
import { Link, useNavigate, useOutletContext } from 'react-router-dom'
import {
  Ticket,
  CheckCircle2,
  Clock,
  Store,
  Calendar,
  Eye,
  Send,
  Loader2,
  X,
  Copy,
  Printer,
  WifiOff,
  MailX,
  Wifi,
  ChevronRight,
  AlertCircle,
} from 'lucide-react'
import { api } from '../../services/api'
import { employeesApi } from '../../services/employeesApi'
import { mailApi } from '../../services/mailApi'
import { isSessionUnauthorized } from '../../services/authSession'
import { EmployeeSummaryResponse } from '../../types/employees'
import { KpiCard } from '../../components/ui/KpiCard'
import { ChangeBadge } from '../../components/ui/ChangeBadge'
import { StatusPill } from '../../components/ui/StatusPill'
import { AreaLineChart, WeekdayBars, GaugeSegmented } from '../../components/charts'
import { AdminDashboardStats, PublicAppConfig, Tenant } from '../../types'
import type { AdminOutletContext } from './AdminLayout'

const getWibDateStr = () =>
  new Intl.DateTimeFormat('en-CA', { timeZone: 'Asia/Jakarta' }).format(new Date())

const getWibNowMinutes = () => {
  const parts = new Intl.DateTimeFormat('en-GB', {
    timeZone: 'Asia/Jakarta',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  }).formatToParts(new Date())
  const hour = Number(parts.find((p) => p.type === 'hour')?.value ?? '0') % 24
  const minute = Number(parts.find((p) => p.type === 'minute')?.value ?? '0')
  return hour * 60 + minute
}

const parseCutoffMinutes = (cutoffWib: string | null | undefined, demoMode: boolean): number => {
  if (demoMode && !cutoffWib) return 24 * 60
  const raw = (cutoffWib || '16:00').trim()
  const match = raw.match(/^(\d{1,2}):(\d{2})$/)
  if (!match) return 16 * 60
  const h = Number(match[1])
  const m = Number(match[2])
  if (Number.isNaN(h) || Number.isNaN(m) || h < 0 || h > 23 || m < 0 || m > 59) {
    return 16 * 60
  }
  return h * 60 + m
}

const formatRupiah = (val: number) =>
  new Intl.NumberFormat('id-ID', {
    style: 'currency',
    currency: 'IDR',
    maximumFractionDigits: 0,
  }).format(val || 0)

export default function AdminDashboard() {
  const navigate = useNavigate()
  const outletCtx = useOutletContext<AdminOutletContext | undefined>()
  const lastTriggerRef = useRef(outletCtx?.sidebarIssueTrigger ?? 0)

  const [stats, setStats] = useState<AdminDashboardStats | null>(null)
  const [empSummary, setEmpSummary] = useState<EmployeeSummaryResponse | null>(null)
  const [tenantsList, setTenantsList] = useState<Tenant[]>([])
  const [failedMailCount, setFailedMailCount] = useState<number>(0)
  const [tenantsLoadState, setTenantsLoadState] = useState<'loading' | 'ok' | 'error'>('loading')
  const [mailLoadState, setMailLoadState] = useState<'loading' | 'ok' | 'error'>('loading')
  const [publicConfig, setPublicConfig] = useState<PublicAppConfig | null>(null)
  const [nowWibMinutes, setNowWibMinutes] = useState<number>(() => getWibNowMinutes())
  const [loading, setLoading] = useState(true)
  const [issuing, setIssuing] = useState(false)
  const [issueResult, setIssueResult] = useState<{
    message: string
    details: string[]
    failed_count?: number
  } | null>(null)
  const [date, setDate] = useState(() => getWibDateStr())

  const [previewModalOpen, setPreviewModalOpen] = useState(false)
  const [previewData, setPreviewData] = useState<{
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
  } | null>(null)
  const [previewLoading, setPreviewLoading] = useState(false)
  const [copied, setCopied] = useState(false)

  const loadSummary = async (selectedDate: string, silent = false) => {
    try {
      if (!silent) setLoading(true)
      setNowWibMinutes(getWibNowMinutes())
      const [statsRes, empRes, tenRes, mailRes] = await Promise.all([
        api.admin.getDashboardStats(selectedDate).then(
          (data) => ({ ok: true as const, data }),
          (err) => ({ ok: false as const, err })
        ),
        employeesApi.summary().catch(() => null),
        api.admin.getTenants().then(
          (data) => ({ ok: true as const, data }),
          () => ({ ok: false as const })
        ),
        mailApi.getStatus().then(
          (data) => ({ ok: true as const, data }),
          () => ({ ok: false as const })
        ),
      ])
      if (statsRes.ok) {
        setStats(statsRes.data)
      } else {
        console.error('Failed to load dashboard stats', statsRes.err)
      }
      if (empRes) setEmpSummary(empRes)
      if (tenRes.ok && Array.isArray(tenRes.data?.tenants)) {
        setTenantsList(tenRes.data.tenants)
        setTenantsLoadState('ok')
      } else {
        setTenantsLoadState('error')
      }
      if (mailRes.ok && mailRes.data?.counts_24h) {
        setFailedMailCount(mailRes.data.counts_24h.failed || 0)
        setMailLoadState('ok')
      } else {
        setMailLoadState('error')
      }
    } finally {
      if (!silent) setLoading(false)
    }
  }

  useEffect(() => {
    api.config
      .get()
      .then((cfg) => setPublicConfig(cfg))
      .catch(() => {})
  }, [])

  useEffect(() => {
    loadSummary(date)
  }, [date])

  useEffect(() => {
    if (date !== getWibDateStr()) return
    const interval = setInterval(() => {
      if (isSessionUnauthorized()) {
        clearInterval(interval)
        return
      }
      loadSummary(date, true)
    }, 5000)
    return () => clearInterval(interval)
  }, [date])

  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setPreviewModalOpen(false)
    }
    if (previewModalOpen) window.addEventListener('keydown', handleKeyDown)
    return () => window.removeEventListener('keydown', handleKeyDown)
  }, [previewModalOpen])

  const handleOpenPreview = async () => {
    try {
      setPreviewLoading(true)
      setPreviewModalOpen(true)
      const res = await api.admin.getVoucherPreview()
      setPreviewData(res)
    } catch (err) {
      console.error('Failed to load preview', err)
    } finally {
      setPreviewLoading(false)
    }
  }

  const handleIssueVouchers = async () => {
    if (!window.confirm(`Terbitkan jatah voucher kantin untuk tanggal ${date}?`)) return
    try {
      setIssuing(true)
      const res = await api.admin.issueVouchers(date, false)
      setIssueResult({
        message: res.message,
        details: res.details,
        failed_count: res.failed_count,
      })
      await loadSummary(date, true)
      outletCtx?.refreshSidebarStats()
    } catch (err: any) {
      alert(err.message || 'Gagal menerbitkan voucher')
    } finally {
      setIssuing(false)
    }
  }

  // Jalankan aksi terbitkan bila pengguna menekan tombol di kartu sidebar AdminLayout
  useEffect(() => {
    const current = outletCtx?.sidebarIssueTrigger ?? 0
    if (current > lastTriggerRef.current) {
      lastTriggerRef.current = current
      void handleIssueVouchers()
    }
  }, [outletCtx?.sidebarIssueTrigger])

  const copyShortCode = (code: string) => {
    navigator.clipboard.writeText(code)
    setCopied(true)
    setTimeout(() => setCopied(false), 2000)
  }

  const issuedTotal = stats?.issuedToday ?? 0
  const usedTotal = stats?.usedToday ?? 0
  const unusedTotal = stats?.unusedToday ?? 0
  const usedPct = stats?.usedPct ?? 0

  const isDemoMode = publicConfig?.demoMode ?? outletCtx?.demoMode ?? false
  const isTodaySelected = date === getWibDateStr()
  const cutoffMinutes = parseCutoffMinutes(publicConfig?.payoutCutoffWib, isDemoMode)
  const isCanteenStillOpen = isDemoMode ? true : nowWibMinutes < cutoffMinutes
  const isDayInProgress = isTodaySelected && isCanteenStillOpen

  const inProgressBadge = (
    <span className="inline-flex items-center px-2 py-0.5 rounded-full text-[11px] font-semibold bg-frame-bg text-ink-secondary whitespace-nowrap">
      masih berjalan
    </span>
  )

  const tenantMap = new Map<number, Tenant>()
  tenantsList.forEach((t) => tenantMap.set(t.id, t))
  const unpairedTenantsCount = tenantsList.filter((t) => t.active && !t.has_device).length

  const attentionLoadErrors = [
    tenantsLoadState === 'error' && 'data stan',
    mailLoadState === 'error' && 'status email',
  ].filter(Boolean) as string[]
  const attentionAllLoadedOk = tenantsLoadState === 'ok' && mailLoadState === 'ok'
  const attentionStillLoading =
    tenantsLoadState === 'loading' || mailLoadState === 'loading'

  // Daftar "Perlu perhatian": hanya tampilkan item operasional dengan jumlah > 0
  const attentionItems = [
    unpairedTenantsCount > 0 && {
      key: 'unpaired',
      label: 'Stan belum terhubung perangkat',
      count: unpairedTenantsCount,
      to: '/admin/tenant',
      icon: WifiOff,
      pillVariant: 'solid-cyan' as const,
    },
    failedMailCount > 0 && {
      key: 'mail',
      label: 'Email gagal kirim (24 jam)',
      count: failedMailCount,
      to: '/admin/email',
      icon: MailX,
      pillVariant: 'bad' as const,
    },
  ].filter(Boolean) as Array<{
    key: string
    label: string
    count: number
    to: string
    icon: typeof WifiOff
    pillVariant: 'warning' | 'solid-cyan' | 'bad'
  }>

  const activityRows = stats?.topTenants || []

  const topThreeStalls = activityRows.slice(0, 3).map((t) => ({
    name: t.name,
    count: t.period_count,
  }))
  const topBarColors = ['var(--series-1)', 'var(--series-2)', 'var(--series-3)']
  const totalTop3 = Math.max(
    topThreeStalls.reduce((s, x) => s + x.count, 0),
    1
  )

  const trend30d = stats?.trend30d || []
  const busiestDays = stats?.busiestDays || []
  const total30dRedemption = stats?.redemption30dTotal ?? 0
  const prev30dRedemption = trend30d.reduce((sum, d) => sum + (d.previous ?? 0), 0)
  const activeEmployeesCount = empSummary?.aktif ?? 0

  return (
    <div className="space-y-5">
      {/* Header Dashboard */}
      <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3">
        <div>
          <h2 className="text-2xl font-bold tracking-tight text-ink">Dashboard</h2>
          <p className="text-xs text-muted mt-0.5">
            Pantau penerbitan voucher, penukaran per stan, dan hal yang perlu ditindaklanjuti.
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <div className="min-h-[40px] flex items-center gap-2 bg-surface border border-line px-3 rounded-[12px] shadow-sm">
            <Calendar className="w-4 h-4 text-accent shrink-0" strokeWidth={1.75} aria-hidden="true" />
            <input
              type="date"
              value={date}
              onChange={(e) => setDate(e.target.value)}
              aria-label="Pilih tanggal dashboard"
              className="bg-transparent text-xs font-semibold text-ink focus:outline-none cursor-pointer"
            />
          </div>

          <button
            type="button"
            onClick={handleOpenPreview}
            className="min-h-[40px] px-3.5 rounded-[12px] bg-surface hover:bg-accent-soft border border-line text-ink text-xs font-semibold inline-flex items-center gap-1.5 shadow-sm transition-colors cursor-pointer"
          >
            <Eye className="w-4 h-4 text-muted" strokeWidth={1.75} aria-hidden="true" />
            <span>Preview voucher</span>
          </button>

          <button
            type="button"
            onClick={handleIssueVouchers}
            disabled={issuing}
            className="min-h-[40px] px-4 rounded-[12px] bg-accent hover:bg-accent-hover text-white text-xs font-semibold inline-flex items-center gap-1.5 shadow-sm transition-colors disabled:opacity-60 cursor-pointer"
          >
            {issuing ? (
              <Loader2 className="w-4 h-4 animate-spin" aria-hidden="true" />
            ) : (
              <Send className="w-4 h-4" strokeWidth={1.75} aria-hidden="true" />
            )}
            <span>{issuing ? 'Menerbitkan...' : 'Terbitkan voucher'}</span>
          </button>
        </div>
      </div>

      {/* Baris 1: 4 Kartu KPI (Data Real Database) */}
      <div className="grid grid-cols-1 sm:grid-cols-2 xl:grid-cols-4 gap-4">
        <KpiCard
          label="Voucher terbit"
          value={issuedTotal.toLocaleString('id-ID')}
          unit="lembar"
          icon={Ticket}
          iconClassName="bg-accent-soft text-accent"
          changePercent={stats?.deltas.issued ?? undefined}
          comparisonText={
            stats?.deltas.issued !== null && stats?.deltas.issued !== undefined
              ? 'dibanding hari kerja sebelumnya'
              : `Data WIB ${stats?.date || date}`
          }
          to="/admin/voucher"
        />

        <KpiCard
          label="Sudah terpakai"
          value={usedTotal.toLocaleString('id-ID')}
          unit="lembar"
          icon={CheckCircle2}
          iconClassName="bg-good-soft text-good-text"
          badgeNode={
            <span className="inline-flex items-center px-2 py-0.5 rounded-full text-[11px] font-semibold bg-good-soft text-good-text tabular-nums">
              {usedPct}% realisasi
            </span>
          }
          comparisonNode={isDayInProgress ? inProgressBadge : undefined}
          changePercent={isDayInProgress ? undefined : (stats?.deltas.used ?? undefined)}
          comparisonText={
            isDayInProgress
              ? undefined
              : stats?.deltas.used !== null && stats?.deltas.used !== undefined
                ? 'dibanding hari kerja sebelumnya'
                : `Nominal ${formatRupiah(stats?.nominalToday ?? 0)}`
          }
          to="/admin/transaksi"
        />

        <KpiCard
          label="Belum dipakai"
          value={unusedTotal.toLocaleString('id-ID')}
          unit="lembar"
          icon={Clock}
          iconClassName="bg-warn-soft text-warn-text"
          comparisonNode={isDayInProgress ? inProgressBadge : undefined}
          changePercent={isDayInProgress ? undefined : (stats?.deltas.unused ?? undefined)}
          comparisonText={
            isDayInProgress
              ? undefined
              : stats?.deltas.unused !== null && stats?.deltas.unused !== undefined
                ? 'dibanding hari kerja sebelumnya'
                : `${activeEmployeesCount.toLocaleString('id-ID')} pegawai aktif di UPITRA`
          }
          invertChangeColor
          to="/admin/staf"
        />

        <KpiCard
          label="Stan aktif"
          value={(stats?.totalTenants ?? 0).toLocaleString('id-ID')}
          unit="stan"
          icon={Store}
          iconClassName="bg-cyan-soft text-cyan-text"
          comparisonNode={
            unpairedTenantsCount > 0 ? (
              <span className="inline-flex items-center gap-0.5 text-[11px] font-semibold text-cyan-text underline underline-offset-2 decoration-cyan-text/50 hover:text-accent-text hover:decoration-accent-text transition-colors">
                <span>{unpairedTenantsCount} belum terhubung perangkat</span>
                <ChevronRight className="w-3 h-3 shrink-0" strokeWidth={2} aria-hidden="true" />
              </span>
            ) : (
              <span className="text-[11px] text-muted">Seluruh stan terhubung</span>
            )
          }
          to="/admin/tenant"
        />
      </div>

      {/* Baris 2: Kiri Lebar (col-span-2) + Kanan Lebih Sempit */}
      <div className="grid grid-cols-1 xl:grid-cols-3 gap-4 items-start">
        {/* Kiri: Penukaran voucher + kartu bersarang Stan teratas */}
        <section className="xl:col-span-2 bg-surface rounded-[16px] border border-line shadow-sm p-5 space-y-5">
          <div className="flex flex-col sm:flex-row sm:items-start justify-between gap-2">
            <div>
              <div className="flex items-center gap-2 flex-wrap">
                <h3 className="text-base font-bold text-ink">Penukaran voucher</h3>
                <span className="text-[10px] font-semibold px-2 py-0.5 rounded-full bg-accent-soft text-accent-text">
                  Data 30 hari terakhir
                </span>
              </div>
              <div className="mt-2 flex items-baseline gap-3 flex-wrap">
                <span className="text-3xl font-bold tracking-tight text-ink tabular-nums">
                  {total30dRedemption.toLocaleString('id-ID')}
                </span>
                <span className="text-xs text-muted">
                  voucher ditukar ({(stats?.issued30dTotal ?? 0).toLocaleString('id-ID')} terbit)
                </span>
                {stats?.deltas.redemption30d !== null &&
                stats?.deltas.redemption30d !== undefined ? (
                  <ChangeBadge
                    percent={stats.deltas.redemption30d}
                    comparison={`dibanding 30 hari sebelumnya (${prev30dRedemption.toLocaleString('id-ID')} voucher)`}
                  />
                ) : stats ? (
                  <span className="text-[11px] text-muted tabular-nums">
                    30 hari sebelumnya: {prev30dRedemption.toLocaleString('id-ID')} voucher
                  </span>
                ) : null}
              </div>
            </div>
            <div className="flex items-center gap-3 text-[11px] text-muted shrink-0 pt-1">
              <span className="inline-flex items-center gap-1.5">
                <span className="w-2.5 h-0.5 bg-accent rounded-full" aria-hidden="true" />
                30 hari ini
              </span>
              <span className="inline-flex items-center gap-1.5">
                <span className="w-3 border-t border-dashed border-muted" aria-hidden="true" />
                30 hari sebelumnya
              </span>
            </div>
          </div>

          <AreaLineChart
            data={trend30d}
            currentLabel="30 hari ini"
            previousLabel="30 hari sebelumnya"
            accentColor="var(--accent)"
            previousColor="var(--muted)"
            formatValue={(v) => `${v} voucher`}
            ariaLabel="Tren penukaran voucher 30 hari terakhir"
          />

          {/* Kartu bersarang: Stan teratas */}
          <div className="rounded-[14px] border border-line bg-surface-alt/60 p-4">
            <div className="flex items-center justify-between gap-2 mb-3">
              <h4 className="text-sm font-semibold text-ink">Stan teratas</h4>
              <Link
                to="/admin/tenant"
                className="text-xs font-semibold text-accent-text hover:underline inline-flex items-center gap-0.5"
              >
                <span>Semua stan</span>
                <ChevronRight className="w-3.5 h-3.5" aria-hidden="true" />
              </Link>
            </div>

            {topThreeStalls.length > 0 ? (
              <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
                {topThreeStalls.map((stall, i) => {
                  const pctWidth = Math.max(
                    12,
                    Math.round((stall.count / totalTop3) * 100)
                  )
                  return (
                    <div
                      key={`${stall.name}-${i}`}
                      className="rounded-[12px] bg-surface border border-line/80 p-3 flex flex-col justify-between gap-2.5"
                    >
                      <div>
                        <div className="text-xs text-muted truncate">{stall.name}</div>
                        <div className="text-xl font-bold text-ink tabular-nums mt-0.5">
                          {stall.count.toLocaleString('id-ID')}
                          <span className="text-[11px] font-medium text-muted ml-1">scan</span>
                        </div>
                      </div>
                      <div className="w-full h-1.5 rounded-full bg-frame-bg overflow-hidden">
                        <div
                          className="h-full rounded-full"
                          style={{
                            width: `${pctWidth}%`,
                            backgroundColor: topBarColors[i % 3],
                          }}
                        />
                      </div>
                    </div>
                  )
                })}
              </div>
            ) : (
              <div className="py-4 text-xs text-muted text-center">
                Belum ada transaksi penukaran stan. Scan kasir pertama akan muncul di sini.
              </div>
            )}
          </div>
        </section>

        {/* Kanan: Hari paling ramai, Realisasi voucher, Perlu perhatian */}
        <div className="space-y-4">
          {/* Hari paling ramai */}
          <section className="bg-surface rounded-[16px] border border-line shadow-sm p-5">
            <div className="flex items-center justify-between gap-2 mb-3">
              <h3 className="text-sm font-bold text-ink">Hari paling ramai</h3>
              <span className="text-[10px] font-semibold px-2 py-0.5 rounded-full bg-accent-soft text-accent-text">
                Top 5 · 30 hari
              </span>
            </div>
            <WeekdayBars
              data={busiestDays}
              accentColor="var(--accent)"
              mutedColor="var(--line)"
              formatValue={(v) => `${v}`}
              ariaLabel="5 hari paling ramai dalam 30 hari terakhir"
              emptyText="Belum ada data penukaran dalam 30 hari terakhir."
            />
          </section>

          {/* Realisasi voucher */}
          <section className="bg-surface rounded-[16px] border border-line shadow-sm p-5 flex flex-col items-center">
            <div className="w-full flex items-center justify-between mb-1">
              <h3 className="text-sm font-bold text-ink">Realisasi voucher</h3>
            </div>
            <GaugeSegmented
              percent={usedPct}
              caption={`${usedTotal} dari ${issuedTotal} voucher terpakai`}
              filledColor="var(--good)"
              emptyColor="var(--line)"
              ariaLabel={`Realisasi voucher ${usedPct} persen`}
            />
            <Link
              to="/admin/transaksi"
              className="mt-3 min-h-[36px] px-4 rounded-[10px] bg-frame-bg hover:bg-accent-soft text-ink text-xs font-semibold inline-flex items-center justify-center transition-colors border border-line"
            >
              Lihat detail
            </Link>
          </section>

          {/* Perlu perhatian */}
          <section className="bg-surface rounded-[16px] border border-line shadow-sm p-5">
            <h3 className="text-sm font-bold text-ink mb-3">Perlu perhatian</h3>
            {attentionItems.length > 0 ? (
              <div className="space-y-2.5">
                <ul className="space-y-2.5">
                  {attentionItems.map((item) => {
                    const Icon = item.icon
                    return (
                      <li key={item.key}>
                        <Link
                          to={item.to}
                          className="flex items-center justify-between gap-2 p-2.5 -mx-1 rounded-[12px] hover:bg-frame-bg transition-colors"
                        >
                          <div className="flex items-center gap-2.5 min-w-0">
                            <Icon className="w-4 h-4 text-muted shrink-0" strokeWidth={1.75} aria-hidden="true" />
                            <span className="text-xs font-medium text-ink truncate">
                              {item.label}
                            </span>
                          </div>
                          <span className="inline-flex items-center gap-1 shrink-0">
                            <StatusPill
                              label={`${item.count}`}
                              variant={item.pillVariant}
                              icon={Icon}
                            />
                            <ChevronRight className="w-3.5 h-3.5 text-muted" aria-hidden="true" />
                          </span>
                        </Link>
                      </li>
                    )
                  })}
                </ul>
                {attentionLoadErrors.length > 0 && (
                  <div className="flex items-center justify-between gap-2 pt-2 border-t border-line/60 text-[11px] text-bad-text">
                    <span className="inline-flex items-center gap-1.5 min-w-0">
                      <AlertCircle className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
                      <span className="truncate">
                        Gagal memuat {attentionLoadErrors.join(' dan ')}
                      </span>
                    </span>
                    <button
                      type="button"
                      onClick={() => void loadSummary(date, true)}
                      className="font-semibold underline underline-offset-2 shrink-0 cursor-pointer"
                    >
                      Coba lagi
                    </button>
                  </div>
                )}
              </div>
            ) : attentionLoadErrors.length > 0 ? (
              <div className="rounded-[12px] bg-bad-soft/70 border border-bad/20 px-3 py-2.5 flex items-start justify-between gap-2">
                <div className="flex items-start gap-2 min-w-0 text-bad-text">
                  <AlertCircle className="w-4 h-4 shrink-0 mt-0.5" strokeWidth={1.75} aria-hidden="true" />
                  <p className="text-xs font-medium leading-snug">
                    Gagal memuat data perhatian ({attentionLoadErrors.join(' & ')}).
                  </p>
                </div>
                <button
                  type="button"
                  onClick={() => void loadSummary(date, true)}
                  className="text-[11px] font-semibold text-bad-text underline underline-offset-2 shrink-0 cursor-pointer"
                >
                  Coba lagi
                </button>
              </div>
            ) : attentionStillLoading ? (
              <div className="flex items-center gap-2 text-xs text-muted py-1">
                <Loader2 className="w-4 h-4 animate-spin text-accent shrink-0" aria-hidden="true" />
                <span>Memuat status operasional...</span>
              </div>
            ) : attentionAllLoadedOk ? (
              <div className="rounded-[12px] bg-good-soft/70 border border-good/20 px-3 py-2.5 flex items-center gap-2 text-good-text">
                <CheckCircle2 className="w-4 h-4 shrink-0" strokeWidth={1.75} aria-hidden="true" />
                <span className="text-xs font-semibold">Semua aman</span>
              </div>
            ) : null}
          </section>
        </div>
      </div>

      {/* Baris 3: Tabel lebar Stan paling aktif */}
      <section className="bg-surface rounded-[16px] border border-line shadow-sm overflow-hidden">
        <div className="px-5 py-4 flex items-center justify-between gap-3 border-b border-line/70">
          <div>
            <h3 className="text-base font-bold text-ink">Stan paling aktif</h3>
            <p className="text-xs text-muted mt-0.5">
              Klik baris stan untuk membuka rincian perangkat, log scan, dan riwayat pencairan.
            </p>
          </div>
          <Link
            to="/admin/tenant"
            className="text-xs font-semibold text-accent-text hover:underline inline-flex items-center gap-1 shrink-0"
          >
            <span>Kelola stan</span>
            <ChevronRight className="w-3.5 h-3.5" aria-hidden="true" />
          </Link>
        </div>

        <div className="overflow-x-auto">
          <table className="w-full text-left border-collapse text-sm">
            <thead>
              <tr className="text-[11px] font-semibold text-muted uppercase tracking-wider border-b border-line bg-surface-alt">
                <th className="py-3 px-5 w-20">Peringkat</th>
                <th className="py-3 px-4">Nama stan</th>
                <th className="py-3 px-4 text-right">Scan bulan ini</th>
                <th className="py-3 px-4 text-right">Nominal</th>
                <th className="py-3 px-5 text-right">Status perangkat</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-line/60">
              {loading && activityRows.length === 0 ? (
                <tr>
                  <td colSpan={5} className="py-10 text-center text-xs text-muted">
                    <Loader2 className="w-5 h-5 animate-spin mx-auto mb-2 text-accent" />
                    Memuat daftar stan aktif...
                  </td>
                </tr>
              ) : activityRows.length === 0 ? (
                <tr>
                  <td colSpan={5} className="py-10 text-center text-xs text-muted">
                    Belum ada stan aktif terdaftar. Tambahkan stan kantin dari menu Stan kantin.
                  </td>
                </tr>
              ) : (
                activityRows.map((row, idx) => {
                  const tenantMeta = tenantMap.get(row.id)
                  const hasDevice = tenantMeta?.has_device ?? false
                  return (
                    <tr
                      key={row.id}
                      role="button"
                      tabIndex={0}
                      onClick={() => navigate(`/admin/stan/${row.id}`)}
                      onKeyDown={(e) => {
                        if (e.key === 'Enter' || e.key === ' ') {
                          e.preventDefault()
                          navigate(`/admin/stan/${row.id}`)
                        }
                      }}
                      className="hover:bg-accent-soft/45 transition-colors cursor-pointer"
                    >
                      <td className="py-3.5 px-5 font-semibold text-muted tabular-nums">
                        #{idx + 1}
                      </td>
                      <td className="py-3.5 px-4">
                        <div className="font-semibold text-ink">{row.name}</div>
                        {tenantMeta?.stall && (
                          <div className="text-[11px] text-muted">{tenantMeta.stall}</div>
                        )}
                      </td>
                      <td className="py-3.5 px-4 text-right font-medium text-ink tabular-nums">
                        {row.period_count.toLocaleString('id-ID')}
                      </td>
                      <td className="py-3.5 px-4 text-right font-semibold text-ink tabular-nums">
                        {formatRupiah(row.period_amount)}
                      </td>
                      <td className="py-3.5 px-5 text-right">
                        {row.has_device || hasDevice ? (
                          <StatusPill label="Terhubung" variant="good" icon={Wifi} />
                        ) : (
                          <StatusPill
                            label="Belum terhubung"
                            variant="solid-cyan"
                            icon={WifiOff}
                          />
                        )}
                      </td>
                    </tr>
                  )
                })
              )}
            </tbody>
          </table>
        </div>
      </section>

      <p className="text-[11px] text-muted text-right">
        Seluruh angka dan grafik diambil langsung dari database PostgreSQL (zona waktu WIB).
      </p>

      {/* Modal Hasil Penerbitan Voucher */}
      {issueResult && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-slate-900/50 backdrop-blur-[1px]">
          <div className="bg-surface rounded-[20px] max-w-lg w-full shadow-2xl border border-line overflow-hidden p-6">
            <div className="w-12 h-12 rounded-2xl bg-accent-soft flex items-center justify-center text-accent mb-4 mx-auto">
              <Ticket className="w-6 h-6" strokeWidth={1.75} />
            </div>
            <h3 className="text-base font-bold text-ink text-center mb-1">
              Hasil penerbitan voucher
            </h3>
            <p className="text-xs text-muted text-center mb-4 leading-relaxed">
              {issueResult.message}
            </p>
            {(issueResult.failed_count ?? 0) > 0 && (
              <div className="mb-3 px-3 py-2 bg-warn-soft rounded-xl text-xs font-semibold text-warn-text text-center">
                Ada {issueResult.failed_count} staf gagal diproses.
              </div>
            )}
            <div className="max-h-48 overflow-y-auto bg-frame-bg border border-line rounded-xl p-3 text-xs space-y-1 mb-5 font-mono text-ink">
              {issueResult.details.map((d, i) => (
                <div key={i} className="py-0.5 border-b border-line/60 last:border-0">
                  {d}
                </div>
              ))}
            </div>
            <button
              type="button"
              onClick={() => setIssueResult(null)}
              className="w-full min-h-[42px] rounded-[12px] text-xs font-semibold text-white bg-accent hover:bg-accent-hover transition-colors cursor-pointer"
            >
              Tutup & perbarui ringkasan
            </button>
          </div>
        </div>
      )}

      {/* Modal Preview Voucher */}
      {previewModalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center p-3 sm:p-4 bg-slate-900/50 backdrop-blur-[1px] overflow-y-auto"
          onClick={() => setPreviewModalOpen(false)}
        >
          <style>{`
            @media print {
              body * { visibility: hidden !important; }
              #printable-preview-card, #printable-preview-card * { visibility: visible !important; }
              #printable-preview-card {
                position: fixed !important; left: 50% !important; top: 50% !important;
                transform: translate(-50%, -50%) !important; width: 340px !important;
                border: 2px dashed var(--accent) !important; padding: 16px !important;
                background: white !important; box-shadow: none !important;
              }
            }
          `}</style>
          <div
            className="relative bg-surface rounded-[20px] max-w-sm w-full my-auto shadow-2xl border border-line flex flex-col max-h-[90vh] overflow-hidden"
            onClick={(e) => e.stopPropagation()}
          >
            <button
              type="button"
              onClick={() => setPreviewModalOpen(false)}
              aria-label="Tutup preview voucher"
              className="absolute top-2.5 right-2.5 w-9 h-9 rounded-full bg-surface/15 hover:bg-surface/25 text-white flex items-center justify-center transition-colors z-50 cursor-pointer"
            >
              <X className="w-5 h-5" />
            </button>
            <div className="bg-accent px-5 py-3.5 pr-12 text-white flex items-center gap-2.5 shrink-0">
              <div className="w-8 h-8 rounded-lg bg-surface/20 flex items-center justify-center font-bold text-xs">
                UP
              </div>
              <div>
                <h3 className="font-bold text-xs">Preview voucher dosen & staf</h3>
                <p className="text-[11px] text-white/85">Pratinjau tampilan email penerima</p>
              </div>
            </div>
            <div className="p-4 overflow-y-auto space-y-3 bg-frame-bg">
              {previewLoading ? (
                <div className="py-12 text-center text-muted">
                  <Loader2 className="w-7 h-7 animate-spin mx-auto text-accent mb-2" />
                  <p className="text-xs font-medium">Membuat preview voucher...</p>
                </div>
              ) : previewData ? (
                <div className="space-y-3">
                  <div
                    id="printable-preview-card"
                    className="bg-surface border-2 border-dashed border-accent/60 rounded-[16px] p-4 text-center shadow-sm"
                  >
                    <div className="flex items-center justify-between border-b border-line pb-2.5 mb-2.5 text-xs">
                      <div className="text-left">
                        <span className="text-[10px] text-muted font-medium block">
                          Subsidi kampus
                        </span>
                        <span className="font-bold text-accent-text text-sm tabular-nums">
                          {formatRupiah(previewData.amount)}
                        </span>
                      </div>
                      <div className="text-right">
                        <span className="text-[10px] text-muted font-medium block">
                          Jam berlaku
                        </span>
                        <span className="font-semibold text-ink text-xs">
                          {previewData.valid_hours || '10.00 – 16.00 WIB'}
                        </span>
                      </div>
                    </div>
                    <div className="bg-surface p-2 rounded-xl inline-block border border-line mb-1.5">
                      {previewData.qr_png_base64 ? (
                        <img
                          src={`data:image/png;base64,${previewData.qr_png_base64}`}
                          alt="Pratinjau QR Code voucher"
                          className="w-36 h-36 mx-auto rounded-lg"
                        />
                      ) : (
                        <div className="w-36 h-36 flex items-center justify-center bg-frame-bg text-muted text-xs rounded-lg">
                          QR Code
                        </div>
                      )}
                    </div>
                    <p className="text-[11px] font-medium text-accent-text mb-2.5">
                      Tunjukkan QR code ke kamera kasir
                    </p>
                    <div className="bg-good-soft rounded-xl p-2.5 text-center">
                      <span className="text-[10px] text-good-text font-semibold block mb-0.5">
                        Format kode manual
                      </span>
                      <div className="flex items-center justify-center gap-2">
                        <span className="font-mono text-lg font-bold text-good-text tracking-wider">
                          {previewData.short_code}
                        </span>
                        <button
                          type="button"
                          onClick={() => copyShortCode(previewData.short_code)}
                          aria-label="Salin kode voucher"
                          className="w-8 h-8 flex items-center justify-center hover:bg-surface/60 rounded-lg text-good-text cursor-pointer"
                        >
                          <Copy className="w-3.5 h-3.5" />
                        </button>
                      </div>
                      {copied && (
                        <span className="text-[10px] text-good-text font-semibold block">
                          Berhasil disalin
                        </span>
                      )}
                    </div>
                    <div className="mt-2.5 text-[11px] text-muted border-t border-line pt-2 flex justify-between">
                      <span className="font-semibold text-ink">{previewData.staff_name}</span>
                      <span>{previewData.unit}</span>
                    </div>
                  </div>
                </div>
              ) : null}
            </div>
            <div className="p-3.5 bg-surface border-t border-line shrink-0 flex items-center gap-2.5">
              <button
                type="button"
                onClick={() => window.print()}
                className="flex-1 min-h-[40px] px-3 rounded-[10px] text-xs font-semibold text-accent-text bg-accent-soft hover:bg-accent-soft transition-colors inline-flex items-center justify-center gap-1.5 cursor-pointer"
              >
                <Printer className="w-4 h-4" />
                <span>Cetak</span>
              </button>
              <button
                type="button"
                onClick={() => setPreviewModalOpen(false)}
                className="flex-1 min-h-[40px] px-3 rounded-[10px] text-xs font-semibold text-white bg-ink hover:bg-ink/85 transition-colors cursor-pointer"
              >
                Tutup
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  )
}
