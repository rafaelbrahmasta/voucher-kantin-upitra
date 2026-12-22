import React, { useEffect, useMemo, useState } from 'react'
import { Link, useNavigate, useParams } from 'react-router-dom'
import {
  AlertCircle,
  ArrowLeft,
  Ban,
  CalendarDays,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  CreditCard,
  KeyRound,
  MapPin,
  ReceiptText,
  RefreshCw,
  ScanLine,
  Search,
  Smartphone,
  Store,
  Unplug,
  User,
  Wallet,
  X,
  Edit2,
  Trash2,
} from 'lucide-react'
import { api } from '../../services/api'
import {
  TenantOverviewData,
  TenantPayoutsData,
  TenantTransactionsData,
} from '../../types'
import { Badge, Card, PageHeader, StatCard } from '../../components/ui'

type TabKey = 'ringkasan' | 'harian' | 'scan' | 'payout' | 'profil'

const TABS: Array<{ key: TabKey; label: string }> = [
  { key: 'ringkasan', label: 'Ringkasan' },
  { key: 'harian', label: 'Log Harian' },
  { key: 'scan', label: 'Riwayat Scan' },
  { key: 'payout', label: 'Pencairan' },
  { key: 'profil', label: 'Profil & Perangkat' },
]

function currentWibMonth() {
  const parts = new Intl.DateTimeFormat('en-CA', {
    timeZone: 'Asia/Jakarta',
    year: 'numeric',
    month: '2-digit',
  }).formatToParts(new Date())
  const year = parts.find((p) => p.type === 'year')?.value || ''
  const month = parts.find((p) => p.type === 'month')?.value || ''
  return `${year}-${month}`
}

const formatRupiah = (val: number) =>
  new Intl.NumberFormat('id-ID', {
    style: 'currency',
    currency: 'IDR',
    maximumFractionDigits: 0,
  }).format(val || 0)

const formatDate = (dateStr: string) => {
  if (!dateStr) return '-'
  const d = new Date(`${dateStr}T00:00:00+07:00`)
  if (Number.isNaN(d.getTime())) return dateStr
  return new Intl.DateTimeFormat('id-ID', {
    timeZone: 'Asia/Jakarta',
    weekday: 'short',
    day: '2-digit',
    month: 'short',
    year: 'numeric',
  }).format(d)
}

const formatDateTimeWib = (iso: string | null) => {
  if (!iso) return '-'
  const d = new Date(iso)
  if (Number.isNaN(d.getTime())) return iso
  return new Intl.DateTimeFormat('id-ID', {
    timeZone: 'Asia/Jakarta',
    day: '2-digit',
    month: 'short',
    year: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  }).format(d)
}

const settlementLabel = (status: string) => {
  if (status === 'paid') return { text: 'Sudah dicairkan', tone: 'emerald' as const }
  if (status === 'ready') return { text: 'Siap dicairkan', tone: 'amber' as const }
  return { text: 'Belum ditutup', tone: 'slate' as const }
}

const payoutStatusLabel = (status: string) => {
  if (status === 'pending') return { text: 'Menunggu konfirmasi', tone: 'amber' as const }
  if (status === 'confirmed' || status === 'transferred') {
    return { text: 'Dicairkan', tone: 'emerald' as const }
  }
  if (status === 'disputed') return { text: 'Disanggah', tone: 'rose' as const }
  if (status === 'cancelled') return { text: 'Dibatalkan', tone: 'slate' as const }
  return { text: status || '-', tone: 'slate' as const }
}

export default function AdminTenantDetailPage() {
  const { id } = useParams()
  const navigate = useNavigate()
  const tenantId = Number(id)

  const [month, setMonth] = useState(currentWibMonth)
  const [tab, setTab] = useState<TabKey>('ringkasan')

  const [overview, setOverview] = useState<TenantOverviewData | null>(null)
  const [loadingOverview, setLoadingOverview] = useState(true)
  const [errorMessage, setErrorMessage] = useState('')

  const [txData, setTxData] = useState<TenantTransactionsData | null>(null)
  const [txLoading, setTxLoading] = useState(false)
  const [txPage, setTxPage] = useState(1)
  const [txSearch, setTxSearch] = useState('')
  const [txQ, setTxQ] = useState('')

  const [payoutsData, setPayoutsData] = useState<TenantPayoutsData | null>(null)
  const [payoutsLoading, setPayoutsLoading] = useState(false)

  const [expandedDate, setExpandedDate] = useState<string | null>(null)
  const [toastMessage, setToastMessage] = useState('')

  const [pairingModal, setPairingModal] = useState({ open: false, tenantName: '', code: '' })
  const [editModalOpen, setEditModalOpen] = useState(false)
  const [editSubmitting, setEditSubmitting] = useState(false)
  const [editError, setEditError] = useState('')
  const [formData, setFormData] = useState({
    name: '',
    stall: '',
    owner: '',
    bank_name: '',
    bank_account: '',
    active: true,
  })

  const showToast = (msg: string) => {
    setToastMessage(msg)
    setTimeout(() => setToastMessage(''), 3500)
  }

  const loadOverview = async (silent = false) => {
    if (!tenantId) return
    try {
      if (!silent) setLoadingOverview(true)
      setErrorMessage('')
      const res = await api.admin.getTenantOverview(tenantId, month)
      setOverview(res)
    } catch (err: any) {
      if (!silent) setErrorMessage(err.message || 'Gagal memuat detail stan kantin')
    } finally {
      if (!silent) setLoadingOverview(false)
    }
  }

  const loadPayouts = async () => {
    if (!tenantId) return
    try {
      setPayoutsLoading(true)
      const res = await api.admin.getTenantPayouts(tenantId, month)
      setPayoutsData(res)
    } catch {
      setPayoutsData(null)
    } finally {
      setPayoutsLoading(false)
    }
  }

  const loadTransactions = async () => {
    if (!tenantId) return
    try {
      setTxLoading(true)
      const res = await api.admin.getTenantTransactions(tenantId, {
        month,
        page: txPage,
        q: txQ,
      })
      setTxData(res)
    } catch {
      setTxData(null)
    } finally {
      setTxLoading(false)
    }
  }

  useEffect(() => {
    loadOverview()
    loadPayouts()
  }, [tenantId, month])

  useEffect(() => {
    setTxPage(1)
  }, [month])

  useEffect(() => {
    const timer = setTimeout(() => {
      setTxPage(1)
      setTxQ(txSearch.trim())
    }, 300)
    return () => clearTimeout(timer)
  }, [txSearch])

  useEffect(() => {
    if (tab === 'scan') loadTransactions()
  }, [tenantId, month, txPage, txQ, tab])

  const tenantName = overview?.tenant.name || 'Detail Stan Kantin'

  const handleRefresh = async () => {
    await Promise.all([loadOverview(true), loadPayouts()])
    if (tab === 'scan') await loadTransactions()
  }

  const handleIssueCode = async () => {
    if (!overview) return
    try {
      const res = await api.admin.issueCode(overview.tenant.id)
      setPairingModal({
        open: true,
        tenantName: overview.tenant.name,
        code: res.code,
      })
    } catch (err: any) {
      alert(err.message || 'Gagal membuat kode pairing')
    }
  }

  const handleRevokeDevice = async () => {
    if (!overview) return
    if (!window.confirm(`Putus semua koneksi HP kasir untuk stan "${overview.tenant.name}"?`)) {
      return
    }
    try {
      await api.admin.revokeDevices(overview.tenant.id)
      showToast('Koneksi HP stan berhasil diputus')
      await loadOverview(true)
    } catch (err: any) {
      alert(err.message || 'Gagal memutuskan HP')
    }
  }

  const openEditModal = () => {
    if (!overview) return
    setEditError('')
    setFormData({
      name: overview.tenant.name || '',
      stall: overview.tenant.stall || '',
      owner: overview.tenant.owner || '',
      bank_name: overview.tenant.bank_name || '',
      bank_account: overview.tenant.bank_account || '',
      active: overview.tenant.active ?? true,
    })
    setEditModalOpen(true)
  }

  const handleEditSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    if (!overview) return
    setEditSubmitting(true)
    setEditError('')
    try {
      await api.admin.updateTenant(overview.tenant.id, formData)
      setEditModalOpen(false)
      showToast('Data stan kantin berhasil diperbarui')
      await loadOverview(true)
    } catch (err: any) {
      setEditError(err.message || 'Gagal menyimpan perubahan stan')
    } finally {
      setEditSubmitting(false)
    }
  }

  const handleDeleteTenant = async () => {
    if (!overview) return
    if (
      !window.confirm(
        `Hapus permanen stan "${overview.tenant.name}"? Pastikan tidak ada transaksi aktif.`
      )
    ) {
      return
    }
    try {
      await api.admin.deleteTenant(overview.tenant.id)
      navigate('/admin/tenant')
    } catch (err: any) {
      alert(err.message || 'Gagal menghapus stan kantin')
    }
  }

  const kpi = overview?.kpi
  const finance = overview?.finance
  const device = overview?.device

  const dailyLog = useMemo(() => overview?.daily_log || [], [overview])

  if (!tenantId || Number.isNaN(tenantId)) {
    return (
      <div className="space-y-4">
        <Card padding="lg" className="text-center py-12">
          <p className="text-sm font-semibold text-ink">Stan kantin tidak ditemukan.</p>
          <Link to="/admin/tenant" className="text-xs text-accent-text font-semibold mt-2 inline-block">
            Kembali ke daftar stan
          </Link>
        </Card>
      </div>
    )
  }

  return (
    <div className="space-y-6">
      {toastMessage && (
        <div className="fixed top-20 right-6 z-50 bg-emerald-600 text-white px-4 py-3 rounded-xl shadow-lg flex items-center gap-2.5">
          <CheckCircle2 className="w-5 h-5" strokeWidth={1.5} />
          <span className="text-xs font-semibold">{toastMessage}</span>
        </div>
      )}

      <PageHeader
        title={tenantName}
        subtitle={
          overview
            ? `${overview.tenant.stall || 'Stan Umum'} · Pemilik: ${overview.tenant.owner || '-'}`
            : 'Memuat profil dan aktivitas stan kantin...'
        }
        periodLabel={month}
        actions={
          <>
            <Link
              to="/admin/tenant"
              className="min-h-[40px] inline-flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-surface hover:bg-frame-bg text-ink-secondary border border-line text-xs font-semibold transition-colors"
            >
              <ArrowLeft className="w-4 h-4" strokeWidth={1.5} />
              <span>Kembali</span>
            </Link>
            <label className="min-h-[40px] inline-flex items-center gap-2 px-3 rounded-xl bg-surface border border-line">
              <CalendarDays className="w-4 h-4 text-ink-muted" strokeWidth={1.5} />
              <input
                type="month"
                value={month}
                onChange={(e) => {
                  setMonth(e.target.value)
                  setExpandedDate(null)
                }}
                aria-label="Pilih bulan laporan"
                className="bg-transparent text-xs font-semibold text-ink outline-none py-2 cursor-pointer"
              />
            </label>
            <button
              type="button"
              onClick={handleRefresh}
              aria-label="Muat ulang detail stan"
              className="min-w-[40px] min-h-[40px] flex items-center justify-center bg-surface hover:bg-frame-bg text-ink-secondary hover:text-accent-text rounded-xl border border-line transition-colors cursor-pointer"
            >
              <RefreshCw
                className={`w-4 h-4 ${loadingOverview ? 'animate-spin' : ''}`}
                strokeWidth={1.5}
              />
            </button>
          </>
        }
      />

      <div className="flex flex-wrap gap-2">
        {TABS.map((t) => (
          <button
            key={t.key}
            type="button"
            onClick={() => setTab(t.key)}
            className={`min-h-[40px] px-4 py-2 rounded-xl text-xs font-semibold border transition-colors cursor-pointer ${
              tab === t.key
                ? 'bg-accent text-white border-accent shadow-card'
                : 'bg-surface text-ink-secondary border-line hover:border-accent/30 hover:text-accent-text'
            }`}
          >
            {t.label}
          </button>
        ))}
      </div>

      {errorMessage && (
        <div className="p-4 rounded-xl bg-rose-50 border border-rose-200 text-rose-700 text-xs flex items-center gap-2">
          <AlertCircle className="w-4 h-4 shrink-0" strokeWidth={1.5} />
          <span>{errorMessage}</span>
        </div>
      )}

      {loadingOverview && !overview ? (
        <Card padding="lg" className="py-16 text-center text-ink-secondary">
          <div className="inline-block w-8 h-8 border-2 border-accent border-t-transparent rounded-full animate-spin mb-3"></div>
          <p className="text-xs">Memuat ringkasan stan kantin...</p>
        </Card>
      ) : overview && tab === 'ringkasan' ? (
        <div className="space-y-6">
          <div className="grid grid-cols-1 sm:grid-cols-2 xl:grid-cols-4 gap-4">
            <StatCard
              label="Jumlah Scan"
              value={kpi?.scan_count || 0}
              unit="transaksi"
              icon={ScanLine}
              iconTone="blue"
              footerText={`${kpi?.void_count || 0} scan dibatalkan (tidak dihitung)`}
            />
            <StatCard
              label="Total Nominal"
              value={formatRupiah(kpi?.total_amount || 0)}
              icon={Wallet}
              iconTone="emerald"
              footerText={`${kpi?.working_days || 0} hari kerja pada bulan ini`}
            />
            <StatCard
              label="Rata-rata per Hari Kerja"
              value={formatRupiah(kpi?.avg_amount_per_workday || 0)}
              icon={ReceiptText}
              iconTone="indigo"
              footerText={`${kpi?.avg_scan_per_workday || 0} scan / hari kerja`}
            />
            <StatCard
              label="Hari Tersibuk"
              value={
                kpi?.busiest_day
                  ? formatRupiah(kpi.busiest_day.amount)
                  : formatRupiah(0)
              }
              icon={CalendarDays}
              iconTone="amber"
              footerText={
                kpi?.busiest_day
                  ? `${formatDate(kpi.busiest_day.date)} · ${kpi.busiest_day.scan_count} scan`
                  : 'Belum ada scan pada bulan ini'
              }
            />
          </div>

          <div className="grid grid-cols-1 lg:grid-cols-3 gap-6">
            <Card padding="lg" className="space-y-4">
              <div className="flex items-center gap-2">
                <div className="w-8 h-8 rounded-lg bg-accent-soft text-accent-text flex items-center justify-center">
                  <Store className="w-4 h-4" strokeWidth={1.5} />
                </div>
                <div>
                  <h3 className="font-bold text-sm text-ink">Profil Stan</h3>
                  <p className="text-[11px] text-ink-secondary">Informasi dasar mitra kantin</p>
                </div>
              </div>
              <div className="space-y-3 text-xs">
                <div className="flex items-start gap-2.5">
                  <MapPin className="w-4 h-4 text-ink-muted shrink-0 mt-0.5" strokeWidth={1.5} />
                  <div>
                    <p className="text-ink-muted">Lokasi</p>
                    <p className="font-semibold text-ink">{overview.tenant.stall || '-'}</p>
                  </div>
                </div>
                <div className="flex items-start gap-2.5">
                  <User className="w-4 h-4 text-ink-muted shrink-0 mt-0.5" strokeWidth={1.5} />
                  <div>
                    <p className="text-ink-muted">Pemilik / Pengelola</p>
                    <p className="font-semibold text-ink">{overview.tenant.owner || '-'}</p>
                  </div>
                </div>
                <div className="flex items-start gap-2.5">
                  <CreditCard className="w-4 h-4 text-ink-muted shrink-0 mt-0.5" strokeWidth={1.5} />
                  <div>
                    <p className="text-ink-muted">Rekening Pencairan</p>
                    <p className="font-semibold text-ink font-mono">
                      {overview.tenant.bank_name || '-'} {overview.tenant.bank_account || ''}
                    </p>
                  </div>
                </div>
                <div className="flex items-center justify-between pt-2 border-t border-line">
                  <span className="text-ink-secondary">Status Operasional</span>
                  <Badge tone={overview.tenant.active ? 'emerald' : 'slate'} dot>
                    {overview.tenant.active ? 'Aktif' : 'Nonaktif'}
                  </Badge>
                </div>
              </div>
            </Card>

            <Card padding="lg" className="space-y-4">
              <div className="flex items-center gap-2">
                <div className="w-8 h-8 rounded-lg bg-emerald-50 text-emerald-600 flex items-center justify-center">
                  <Smartphone className="w-4 h-4" strokeWidth={1.5} />
                </div>
                <div>
                  <h3 className="font-bold text-sm text-ink">Status Perangkat Kasir</h3>
                  <p className="text-[11px] text-ink-secondary">Koneksi HP kasir stan</p>
                </div>
              </div>
              <div className="space-y-3 text-xs">
                <div className="flex items-center justify-between">
                  <span className="text-ink-secondary">Status Perangkat</span>
                  {device?.has_device ? (
                    <Badge tone="emerald" dot>
                      Terhubung
                    </Badge>
                  ) : (
                    <Badge tone="slate" dot>
                      Belum terhubung
                    </Badge>
                  )}
                </div>
                <div className="flex items-center justify-between">
                  <span className="text-ink-secondary">Sesi Aktif</span>
                  <span className="font-mono font-semibold text-ink">
                    {device?.active_sessions || 0}
                  </span>
                </div>
                <div className="flex items-center justify-between">
                  <span className="text-ink-secondary">Perangkat Tercatat</span>
                  <span className="font-mono font-semibold text-ink">
                    {device?.devices.length || 0}
                  </span>
                </div>
                {device?.devices && device.devices.length > 0 && (
                  <div className="pt-2 border-t border-line space-y-2">
                    {device.devices.slice(0, 3).map((d) => (
                      <div key={d.id} className="flex items-center justify-between gap-2">
                        <span className="font-medium text-ink truncate">{d.label}</span>
                        <span className="text-[11px] text-ink-muted shrink-0">
                          {d.revoked_at
                            ? 'Dicabut'
                            : d.last_seen_at
                            ? formatDateTimeWib(d.last_seen_at)
                            : 'Aktif'}
                        </span>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            </Card>

            <Card padding="lg" className="space-y-4">
              <div className="flex items-center gap-2">
                <div className="w-8 h-8 rounded-lg bg-amber-50 text-amber-600 flex items-center justify-center">
                  <Wallet className="w-4 h-4" strokeWidth={1.5} />
                </div>
                <div>
                  <h3 className="font-bold text-sm text-ink">Keuangan</h3>
                  <p className="text-[11px] text-ink-secondary">
                    Tunggakan, payout pending & terakhir
                  </p>
                </div>
              </div>
              <div className="space-y-3 text-xs">
                <div>
                  <div className="flex items-center justify-between">
                    <span className="text-ink-secondary">Tunggakan Belum Diambil</span>
                    <span className="font-bold font-mono text-amber-700">
                      {formatRupiah(finance?.arrears_total_amount || 0)}
                    </span>
                  </div>
                  <p className="text-[11px] text-ink-muted mt-0.5">
                    {finance?.arrears_total_count || 0} transaksi dari{' '}
                    {finance?.arrears.length || 0} tanggal
                  </p>
                </div>
                <div className="pt-2 border-t border-line">
                  <div className="flex items-center justify-between">
                    <span className="text-ink-secondary">Payout Pending</span>
                    {finance?.pending_payout ? (
                      <Badge tone="amber">
                        {formatRupiah(finance.pending_payout.amount)}
                      </Badge>
                    ) : (
                      <span className="text-ink-muted">Tidak ada</span>
                    )}
                  </div>
                </div>
                <div className="pt-2 border-t border-line">
                  <div className="flex items-center justify-between">
                    <span className="text-ink-secondary">Payout Terakhir</span>
                    {finance?.last_payout ? (
                      <Badge tone={payoutStatusLabel(finance.last_payout.status).tone}>
                        {payoutStatusLabel(finance.last_payout.status).text}
                      </Badge>
                    ) : (
                      <span className="text-ink-muted">Belum ada</span>
                    )}
                  </div>
                  {finance?.last_payout && (
                    <p className="text-[11px] text-ink-muted mt-1">
                      {formatRupiah(finance.last_payout.amount)} ·{' '}
                      {finance.last_payout.receipt_no || 'tanpa kuitansi'} ·{' '}
                      {formatDateTimeWib(finance.last_payout.confirmed_at)}
                    </p>
                  )}
                </div>
              </div>
            </Card>
          </div>

          {finance?.arrears && finance.arrears.length > 0 && (
            <Card padding="lg">
              <h3 className="font-bold text-sm text-ink mb-3">Rincian Tunggakan</h3>
              <div className="flex flex-wrap gap-2">
                {finance.arrears.map((a) => (
                  <div
                    key={a.date}
                    className="px-3 py-2 rounded-xl bg-amber-50 border border-amber-200 text-[11px]"
                  >
                    <p className="font-semibold text-amber-900">{formatDate(a.date)}</p>
                    <p className="text-amber-800 font-mono">
                      {a.count} scan · {formatRupiah(a.amount)}
                    </p>
                  </div>
                ))}
              </div>
            </Card>
          )}
        </div>
      ) : overview && tab === 'harian' ? (
        <Card padding="lg">
          <div className="flex items-center justify-between gap-3 mb-4 pb-3 border-b border-line">
            <div>
              <h3 className="font-bold text-sm text-ink">Log Harian {overview.month}</h3>
              <p className="text-xs text-ink-secondary">
                Seluruh hari kerja pada bulan ini, termasuk hari tanpa scan.
              </p>
            </div>
            <Badge tone="blue">{dailyLog.length} hari kerja</Badge>
          </div>
          <div className="overflow-x-auto">
            <table className="w-full text-left border-collapse">
              <thead>
                <tr className="text-[11px] uppercase tracking-wider text-ink-muted border-b border-line">
                  <th className="py-3 px-3 font-semibold">Tanggal</th>
                  <th className="py-3 px-3 font-semibold text-right">Scan</th>
                  <th className="py-3 px-3 font-semibold text-right">Nominal</th>
                  <th className="py-3 px-3 font-semibold text-right">Dibatalkan</th>
                  <th className="py-3 px-3 font-semibold">Settlement</th>
                  <th className="py-3 px-3 font-semibold">Kuitansi</th>
                  <th className="py-3 px-3"></th>
                </tr>
              </thead>
              <tbody className="divide-y divide-line">
                {dailyLog.map((row) => {
                  const expanded = expandedDate === row.date
                  const sLabel = settlementLabel(row.settlement_status)
                  return (
                    <React.Fragment key={row.date}>
                      <tr
                        onClick={() => setExpandedDate(expanded ? null : row.date)}
                        className="hover:bg-accent-soft/40 transition-colors cursor-pointer"
                      >
                        <td className="py-3 px-3 text-xs font-semibold text-ink">
                          {formatDate(row.date)}
                        </td>
                        <td className="py-3 px-3 text-right font-mono text-xs text-ink">
                          {row.scan_count}
                        </td>
                        <td className="py-3 px-3 text-right font-mono text-xs text-ink">
                          {formatRupiah(row.amount)}
                        </td>
                        <td className="py-3 px-3 text-right font-mono text-xs">
                          <span className={row.void_count > 0 ? 'text-rose-600 font-semibold' : 'text-ink-muted'}>
                            {row.void_count}
                          </span>
                        </td>
                        <td className="py-3 px-3">
                          <Badge tone={sLabel.tone}>{sLabel.text}</Badge>
                        </td>
                        <td className="py-3 px-3 text-xs font-mono text-ink-secondary">
                          {row.payout_receipt_no || '-'}
                        </td>
                        <td className="py-3 px-3 text-right text-ink-muted">
                          {expanded ? (
                            <ChevronDown className="w-4 h-4 inline" strokeWidth={1.5} />
                          ) : (
                            <ChevronRight className="w-4 h-4 inline" strokeWidth={1.5} />
                          )}
                        </td>
                      </tr>
                      {expanded && (
                        <tr className="bg-frame-bg/60">
                          <td colSpan={7} className="px-4 py-4">
                            {row.items && row.items.length > 0 ? (
                              <div className="space-y-2">
                                {row.items.map((item) => (
                                  <div
                                    key={item.id}
                                    className="flex flex-col sm:flex-row sm:items-center justify-between gap-1 px-3 py-2 rounded-xl bg-surface border border-line text-xs"
                                  >
                                    <div className="flex items-center gap-2 min-w-0">
                                      <span className="font-mono text-ink-muted shrink-0">
                                        {item.time_wib} WIB
                                      </span>
                                      <span className="font-semibold text-ink truncate">
                                        {item.staff_name}
                                      </span>
                                      <span className="text-ink-muted truncate">{item.unit}</span>
                                    </div>
                                    <div className="flex items-center gap-2 shrink-0">
                                      <span className="font-mono font-semibold text-ink">
                                        {formatRupiah(item.amount)}
                                      </span>
                                      {item.voided && <Badge tone="rose">Dibatalkan</Badge>}
                                    </div>
                                  </div>
                                ))}
                              </div>
                            ) : (
                              <p className="text-xs text-ink-muted text-center py-2">
                                Tidak ada scan pada tanggal ini.
                              </p>
                            )}
                          </td>
                        </tr>
                      )}
                    </React.Fragment>
                  )
                })}
              </tbody>
            </table>
          </div>
        </Card>
      ) : overview && tab === 'scan' ? (
        <Card padding="lg">
          <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3 mb-4 pb-3 border-b border-line">
            <div>
              <h3 className="font-bold text-sm text-ink">Riwayat Scan {month}</h3>
              <p className="text-xs text-ink-secondary">
                {txData ? `${txData.total} transaksi ditemukan` : 'Memuat riwayat scan...'}
              </p>
            </div>
            <div className="relative w-full sm:w-72">
              <Search className="w-4 h-4 text-ink-muted absolute left-3 top-1/2 -translate-y-1/2" strokeWidth={1.5} />
              <input
                type="search"
                value={txSearch}
                onChange={(e) => setTxSearch(e.target.value)}
                placeholder="Cari nama penerima..."
                className="w-full min-h-[40px] bg-subtle border border-line rounded-xl pl-9 pr-3 py-2 text-xs text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-accent/20 focus:border-accent"
              />
            </div>
          </div>

          {txLoading ? (
            <div className="py-12 text-center text-xs text-ink-secondary">
              <div className="inline-block w-6 h-6 border-2 border-accent border-t-transparent rounded-full animate-spin mb-2"></div>
              <p>Memuat riwayat scan...</p>
            </div>
          ) : !txData || txData.transactions.length === 0 ? (
            <div className="py-12 text-center text-xs text-ink-secondary">
              <ReceiptText className="w-8 h-8 mx-auto text-muted/50 mb-2" strokeWidth={1.5} />
              <p>Tidak ada transaksi scan pada bulan ini.</p>
            </div>
          ) : (
            <>
              <div className="overflow-x-auto">
                <table className="w-full text-left border-collapse">
                  <thead>
                    <tr className="text-[11px] uppercase tracking-wider text-ink-muted border-b border-line">
                      <th className="py-3 px-3 font-semibold">Waktu (WIB)</th>
                      <th className="py-3 px-3 font-semibold">Penerima</th>
                      <th className="py-3 px-3 font-semibold">Unit</th>
                      <th className="py-3 px-3 font-semibold text-right">Nominal</th>
                      <th className="py-3 px-3 font-semibold">Status</th>
                      <th className="py-3 px-3 font-semibold">Perangkat Kasir</th>
                      <th className="py-3 px-3 font-semibold">Kuitansi</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-line">
                    {txData.transactions.map((t) => (
                      <tr key={t.id} className={t.voided ? 'bg-rose-50/30' : ''}>
                        <td className="py-3 px-3 text-xs whitespace-nowrap">
                          <div className="font-semibold text-ink">{formatDateTimeWib(t.used_at)}</div>
                          <div className="text-[11px] text-ink-muted font-mono">{t.time_wib} WIB</div>
                        </td>
                        <td className="py-3 px-3 text-xs font-semibold text-ink">{t.staff_name}</td>
                        <td className="py-3 px-3 text-xs text-ink-secondary">{t.unit}</td>
                        <td className="py-3 px-3 text-xs text-right font-mono font-semibold text-ink">
                          {formatRupiah(t.amount)}
                        </td>
                        <td className="py-3 px-3 text-xs">
                          {t.voided ? (
                            <div>
                              <Badge tone="rose">
                                <Ban className="w-3 h-3" strokeWidth={1.5} />
                                Dibatalkan
                              </Badge>
                              {t.void_reason && (
                                <p className="text-[11px] text-rose-700 mt-1 max-w-[220px]">
                                  {t.void_reason}
                                </p>
                              )}
                            </div>
                          ) : (
                            <Badge tone="emerald">Terpakai</Badge>
                          )}
                        </td>
                        <td className="py-3 px-3 text-xs text-ink-secondary">
                          {t.device_label || '-'}
                        </td>
                        <td className="py-3 px-3 text-xs font-mono text-ink-secondary">
                          {t.receipt_no || '-'}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
              <div className="flex items-center justify-between gap-3 pt-4 mt-4 border-t border-line">
                <p className="text-xs text-ink-secondary">
                  Halaman {txData.page} dari {txData.pages} · {txData.total} transaksi
                </p>
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    disabled={txData.page <= 1}
                    onClick={() => setTxPage((p) => Math.max(1, p - 1))}
                    className="min-h-[36px] px-3 rounded-xl bg-surface border border-line text-xs font-semibold text-ink-secondary hover:text-accent-text disabled:opacity-40 disabled:cursor-not-allowed cursor-pointer"
                  >
                    Sebelumnya
                  </button>
                  <button
                    type="button"
                    disabled={txData.page >= txData.pages}
                    onClick={() => setTxPage((p) => p + 1)}
                    className="min-h-[36px] px-3 rounded-xl bg-surface border border-line text-xs font-semibold text-ink-secondary hover:text-accent-text disabled:opacity-40 disabled:cursor-not-allowed cursor-pointer"
                  >
                    Berikutnya
                  </button>
                </div>
              </div>
            </>
          )}
        </Card>
      ) : overview && tab === 'payout' ? (
        <Card padding="lg">
          <div className="flex items-center justify-between gap-3 mb-4 pb-3 border-b border-line">
            <div>
              <h3 className="font-bold text-sm text-ink">Riwayat Pencairan {month}</h3>
              <p className="text-xs text-ink-secondary">
                Pencairan yang mencakup tanggal pada bulan ini.
              </p>
            </div>
            <Badge tone="blue">{payoutsData?.total || 0} payout</Badge>
          </div>
          {payoutsLoading ? (
            <div className="py-12 text-center text-xs text-ink-secondary">Memuat pencairan...</div>
          ) : !payoutsData || payoutsData.payouts.length === 0 ? (
            <div className="py-12 text-center text-xs text-ink-secondary">
              <Wallet className="w-8 h-8 mx-auto text-muted/50 mb-2" strokeWidth={1.5} />
              <p>Belum ada riwayat pencairan pada bulan ini.</p>
            </div>
          ) : (
            <div className="overflow-x-auto">
              <table className="w-full text-left border-collapse">
                <thead>
                  <tr className="text-[11px] uppercase tracking-wider text-ink-muted border-b border-line">
                    <th className="py-3 px-3 font-semibold">Tanggal Dicakup</th>
                    <th className="py-3 px-3 font-semibold text-right">Jumlah</th>
                    <th className="py-3 px-3 font-semibold">Status</th>
                    <th className="py-3 px-3 font-semibold">No. Kuitansi</th>
                    <th className="py-3 px-3 font-semibold">Petugas</th>
                    <th className="py-3 px-3 font-semibold">Waktu Konfirmasi</th>
                    <th className="py-3 px-3 font-semibold">Alasan Sanggahan</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-line">
                  {payoutsData.payouts.map((p) => {
                    const st = payoutStatusLabel(p.status)
                    return (
                      <tr key={p.id}>
                        <td className="py-3 px-3 text-xs">
                          {p.dates.length > 0 ? (
                            <div className="space-y-1">
                              {p.dates.map((d) => (
                                <div key={d.date} className="font-semibold text-ink">
                                  {formatDate(d.date)}{' '}
                                  <span className="font-normal text-ink-muted">
                                    ({formatRupiah(d.total_amount)})
                                  </span>
                                </div>
                              ))}
                            </div>
                          ) : (
                            <span className="text-ink-muted">-</span>
                          )}
                        </td>
                        <td className="py-3 px-3 text-xs text-right font-mono font-semibold text-ink">
                          {formatRupiah(p.amount + (p.adjustment_amount || 0))}
                          {p.adjustment_amount !== 0 && (
                            <div className="text-[10px] text-ink-muted">
                              adj {formatRupiah(p.adjustment_amount)}
                            </div>
                          )}
                        </td>
                        <td className="py-3 px-3">
                          <Badge tone={st.tone}>{st.text}</Badge>
                        </td>
                        <td className="py-3 px-3 text-xs font-mono text-ink">
                          {p.receipt_no || '-'}
                        </td>
                        <td className="py-3 px-3 text-xs text-ink-secondary">
                          {p.officer || p.confirmed_by || '-'}
                        </td>
                        <td className="py-3 px-3 text-xs text-ink-secondary whitespace-nowrap">
                          {formatDateTimeWib(p.confirmed_at)}
                        </td>
                        <td className="py-3 px-3 text-xs text-rose-700 max-w-[240px]">
                          {p.dispute_reason || p.cancelled_reason || '-'}
                        </td>
                      </tr>
                    )
                  })}
                </tbody>
              </table>
            </div>
          )}
        </Card>
      ) : overview && tab === 'profil' ? (
        <div className="grid grid-cols-1 lg:grid-cols-2 gap-6">
          <Card padding="lg" className="space-y-4">
            <div className="flex items-center justify-between gap-3">
              <div className="flex items-center gap-2">
                <div className="w-8 h-8 rounded-lg bg-accent-soft text-accent-text flex items-center justify-center">
                  <Store className="w-4 h-4" strokeWidth={1.5} />
                </div>
                <div>
                  <h3 className="font-bold text-sm text-ink">Profil Stan</h3>
                  <p className="text-[11px] text-ink-secondary">Data mitra kantin</p>
                </div>
              </div>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={openEditModal}
                  className="min-h-[36px] inline-flex items-center gap-1.5 px-3 rounded-xl bg-white text-slate-700 border border-slate-300 hover:bg-blue-50 hover:text-[#1D4ED8] hover:border-[#1D4ED8] text-xs font-semibold transition-colors cursor-pointer portal-focus"
                >
                  <Edit2 className="w-3.5 h-3.5" strokeWidth={1.5} />
                  <span>Ubah</span>
                </button>
                <button
                  type="button"
                  onClick={handleDeleteTenant}
                  className="min-w-[36px] min-h-[36px] inline-flex items-center justify-center rounded-xl bg-[#FEF2F2] hover:bg-[#DC2626] text-[#DC2626] hover:text-white border border-[#FCA5A5] hover:border-[#DC2626] transition-colors cursor-pointer portal-focus"
                  aria-label="Hapus stan"
                  title="Hapus stan"
                >
                  <Trash2 className="w-3.5 h-3.5" strokeWidth={1.5} />
                </button>
              </div>
            </div>
            <div className="space-y-3 text-xs">
              <div className="flex items-start gap-2.5">
                <MapPin className="w-4 h-4 text-ink-muted shrink-0 mt-0.5" strokeWidth={1.5} />
                <div>
                  <p className="text-ink-muted">Lokasi / Nomor Stan</p>
                  <p className="font-semibold text-ink">{overview.tenant.stall || '-'}</p>
                </div>
              </div>
              <div className="flex items-start gap-2.5">
                <User className="w-4 h-4 text-ink-muted shrink-0 mt-0.5" strokeWidth={1.5} />
                <div>
                  <p className="text-ink-muted">Nama Pemilik / Pengelola</p>
                  <p className="font-semibold text-ink">{overview.tenant.owner || '-'}</p>
                </div>
              </div>
              <div className="flex items-start gap-2.5">
                <CreditCard className="w-4 h-4 text-ink-muted shrink-0 mt-0.5" strokeWidth={1.5} />
                <div>
                  <p className="text-ink-muted">Rekening Pencairan</p>
                  <p className="font-semibold text-ink font-mono">
                    {overview.tenant.bank_name || '-'} {overview.tenant.bank_account || ''}
                  </p>
                </div>
              </div>
              <div className="flex items-center justify-between pt-2 border-t border-line">
                <span className="text-ink-secondary">Status Stan</span>
                <Badge tone={overview.tenant.active ? 'emerald' : 'slate'} dot>
                  {overview.tenant.active ? 'Aktif' : 'Nonaktif'}
                </Badge>
              </div>
              {overview.tenant.bank_change_pending && (
                <div className="p-3 rounded-xl bg-amber-50 border border-amber-200 text-amber-900 text-[11px]">
                  Perubahan rekening menunggu verifikasi Biro Keuangan.
                </div>
              )}
            </div>
          </Card>

          <Card padding="lg" className="space-y-4">
            <div className="flex items-center justify-between gap-3">
              <div className="flex items-center gap-2">
                <div className="w-8 h-8 rounded-lg bg-emerald-50 text-emerald-600 flex items-center justify-center">
                  <Smartphone className="w-4 h-4" strokeWidth={1.5} />
                </div>
                <div>
                  <h3 className="font-bold text-sm text-ink">Perangkat Kasir</h3>
                  <p className="text-[11px] text-ink-secondary">Pairing & koneksi HP kasir</p>
                </div>
              </div>
              <Badge tone={overview.device.has_device ? 'emerald' : 'slate'} dot>
                {overview.device.has_device ? 'Terhubung' : 'Belum terhubung'}
              </Badge>
            </div>
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
              <button
                type="button"
                onClick={handleIssueCode}
                className="min-h-[40px] flex items-center justify-center gap-1.5 py-2 px-3 rounded-xl bg-[#1D4ED8] hover:bg-[#1E40AF] text-white border border-[#1D4ED8] shadow-sm text-xs font-semibold transition-colors cursor-pointer portal-focus"
              >
                <KeyRound className="w-3.5 h-3.5" strokeWidth={1.5} />
                <span>Kode Pairing</span>
              </button>
              <button
                type="button"
                onClick={handleRevokeDevice}
                disabled={!overview.device.has_device}
                className={`min-h-[40px] flex items-center justify-center gap-1.5 py-2 px-3 rounded-xl border text-xs font-semibold transition-colors cursor-pointer portal-focus ${
                  overview.device.has_device
                    ? 'bg-slate-800 hover:bg-slate-700 text-white border-slate-800'
                    : 'bg-slate-100 text-slate-400 border-slate-200 cursor-not-allowed'
                }`}
              >
                <Unplug className="w-3.5 h-3.5" strokeWidth={1.5} />
                <span>Putus HP</span>
              </button>
            </div>
            <div className="space-y-2 text-xs">
              <div className="flex items-center justify-between">
                <span className="text-ink-secondary">Sesi Aktif</span>
                <span className="font-mono font-semibold text-ink">
                  {overview.device.active_sessions}
                </span>
              </div>
              {overview.device.devices.length === 0 ? (
                <p className="text-[11px] text-ink-muted py-3 text-center bg-subtle rounded-xl border border-line">
                  Belum ada perangkat kasir yang tercatat.
                </p>
              ) : (
                overview.device.devices.map((d) => (
                  <div
                    key={d.id}
                    className="p-3 rounded-xl bg-subtle border border-line space-y-1"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="font-semibold text-ink">{d.label}</span>
                      <Badge tone={d.revoked_at ? 'slate' : 'emerald'}>
                        {d.revoked_at ? 'Dicabut' : 'Aktif'}
                      </Badge>
                    </div>
                    <p className="text-[11px] text-ink-muted">
                      Disetujui {formatDateTimeWib(d.approved_at)}
                      {d.last_seen_at ? ` · Terakhir aktif ${formatDateTimeWib(d.last_seen_at)}` : ''}
                    </p>
                  </div>
                ))
              )}
            </div>
          </Card>
        </div>
      ) : null}

      {pairingModal.open && (
        <div className="fixed inset-0 z-50 bg-slate-900/50 backdrop-blur-sm flex items-center justify-center p-4">
          <div className="bg-surface border border-line rounded-2xl max-w-sm w-full p-6 text-center shadow-2xl">
            <div className="w-12 h-12 rounded-2xl bg-accent-soft text-accent-text mx-auto flex items-center justify-center mb-4 border border-accent/20">
              <KeyRound className="w-6 h-6" strokeWidth={1.5} />
            </div>
            <h3 className="font-bold text-lg text-ink">Kode Pairing HP Kasir</h3>
            <p className="text-xs text-accent-text font-semibold mt-1">{pairingModal.tenantName}</p>
            <div className="my-5 p-5 rounded-2xl bg-accent-soft/70 border border-accent/30">
              <div className="font-mono text-3xl font-extrabold text-accent-text tracking-widest select-all">
                {pairingModal.code}
              </div>
              <p className="text-xs text-ink-secondary mt-2.5 leading-relaxed">
                Buka <strong>/scan/masuk</strong> di HP kasir, lalu masukkan kode aktivasi di atas.
              </p>
            </div>
            <button
              type="button"
              onClick={() => setPairingModal({ open: false, tenantName: '', code: '' })}
              className="w-full min-h-[42px] py-2.5 rounded-xl bg-accent hover:bg-accent-hover text-white text-xs font-semibold transition-colors cursor-pointer"
            >
              Selesai & Tutup
            </button>
          </div>
        </div>
      )}

      {editModalOpen && (
        <div className="fixed inset-0 z-50 bg-slate-900/50 backdrop-blur-sm flex items-center justify-center p-4">
          <div className="bg-surface border border-line rounded-2xl max-w-md w-full shadow-2xl overflow-hidden">
            <div className="flex items-center justify-between px-6 py-4 border-b border-line bg-subtle">
              <h3 className="font-bold text-sm text-ink flex items-center gap-2">
                <Store className="w-4 h-4 text-accent-text" strokeWidth={1.5} />
                <span>Ubah Stan: {overview?.tenant.name}</span>
              </h3>
              <button
                type="button"
                onClick={() => setEditModalOpen(false)}
                aria-label="Tutup modal"
                className="min-w-[40px] min-h-[40px] flex items-center justify-center text-ink-muted hover:text-ink rounded-xl hover: bg-frame-bg transition-colors cursor-pointer"
              >
                <X className="w-4 h-4" strokeWidth={1.5} />
              </button>
            </div>
            <form onSubmit={handleEditSubmit} className="p-6 space-y-4">
              {editError && (
                <div className="p-3 rounded-xl bg-rose-50 border border-rose-200 text-rose-700 text-xs flex items-center gap-2">
                  <AlertCircle className="w-4 h-4 shrink-0" strokeWidth={1.5} />
                  <span>{editError}</span>
                </div>
              )}
              <div>
                <label className="block text-xs font-semibold text-ink mb-1.5">
                  Nama Stan / Warung <span className="text-rose-500">*</span>
                </label>
                <input
                  type="text"
                  required
                  value={formData.name}
                  onChange={(e) => setFormData({ ...formData, name: e.target.value })}
                  className="w-full min-h-[42px] bg-subtle border border-line rounded-xl px-3.5 py-2 text-xs text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-accent/20 focus:border-accent font-medium"
                />
              </div>
              <div className="grid grid-cols-2 gap-3">
                <div>
                  <label className="block text-xs font-semibold text-ink mb-1.5">Lokasi Stan</label>
                  <input
                    type="text"
                    value={formData.stall}
                    onChange={(e) => setFormData({ ...formData, stall: e.target.value })}
                    className="w-full min-h-[42px] bg-subtle border border-line rounded-xl px-3.5 py-2 text-xs text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-accent/20 focus:border-accent font-medium"
                  />
                </div>
                <div>
                  <label className="block text-xs font-semibold text-ink mb-1.5">Pemilik</label>
                  <input
                    type="text"
                    value={formData.owner}
                    onChange={(e) => setFormData({ ...formData, owner: e.target.value })}
                    className="w-full min-h-[42px] bg-subtle border border-line rounded-xl px-3.5 py-2 text-xs text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-accent/20 focus:border-accent font-medium"
                  />
                </div>
              </div>
              <div className="grid grid-cols-2 gap-3">
                <div>
                  <label className="block text-xs font-semibold text-ink mb-1.5">Bank</label>
                  <input
                    type="text"
                    value={formData.bank_name}
                    onChange={(e) => setFormData({ ...formData, bank_name: e.target.value })}
                    className="w-full min-h-[42px] bg-subtle border border-line rounded-xl px-3.5 py-2 text-xs text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-accent/20 focus:border-accent font-medium"
                  />
                </div>
                <div>
                  <label className="block text-xs font-semibold text-ink mb-1.5">No. Rekening</label>
                  <input
                    type="text"
                    value={formData.bank_account}
                    onChange={(e) => setFormData({ ...formData, bank_account: e.target.value })}
                    className="w-full min-h-[42px] bg-subtle border border-line rounded-xl px-3.5 py-2 text-xs text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-accent/20 focus:border-accent font-mono font-bold"
                  />
                </div>
              </div>
              <label className="min-h-[44px] flex items-center gap-2.5 p-3 rounded-xl bg-subtle border border-line cursor-pointer">
                <input
                  type="checkbox"
                  checked={formData.active}
                  onChange={(e) => setFormData({ ...formData, active: e.target.checked })}
                  className="rounded border-line text-accent-text focus:ring-accent w-4 h-4 cursor-pointer"
                />
                <span className="text-xs font-semibold text-ink">Stan Beroperasi Aktif</span>
              </label>
              <div className="flex items-center justify-end gap-2.5 pt-4 border-t border-line">
                <button
                  type="button"
                  onClick={() => setEditModalOpen(false)}
                  className="min-h-[40px] px-4 py-2 rounded-xl text-xs font-semibold text-ink-secondary hover:text-ink bg-subtle hover:bg-line/70 border border-line transition-colors cursor-pointer"
                >
                  Batal
                </button>
                <button
                  type="submit"
                  disabled={editSubmitting}
                  className="min-h-[40px] px-5 py-2 rounded-xl text-xs font-semibold text-white bg-accent hover:bg-accent-hover transition-colors disabled:opacity-50 cursor-pointer"
                >
                  {editSubmitting ? 'Menyimpan...' : 'Simpan Perubahan'}
                </button>
              </div>
            </form>
          </div>
        </div>
      )}
    </div>
  )
}
