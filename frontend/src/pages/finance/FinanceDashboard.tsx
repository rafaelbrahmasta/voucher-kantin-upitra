import React, { useEffect, useState } from 'react'
import { Link } from 'react-router-dom'
import {
  Wallet,
  Clock,
  HandCoins,
  Ticket,
  Calendar,
  FileDown,
  AlertCircle,
  CheckCircle2,
  XCircle,
  AlertTriangle,
  ChevronRight,
  RefreshCw,
} from 'lucide-react'
import { api } from '../../services/api'
import { handleUnauthorizedResponse, isSessionUnauthorized } from '../../services/authSession'
import { KpiCard } from '../../components/ui/KpiCard'
import { StatusPill, StatusPillVariant } from '../../components/ui/StatusPill'
import { GroupedBarChart, DonutChart } from '../../components/charts'
import { FinanceDashboardStats } from '../../types'

const getWibDateStr = () =>
  new Intl.DateTimeFormat('en-CA', { timeZone: 'Asia/Jakarta' }).format(new Date())

const formatRupiah = (val: number) =>
  new Intl.NumberFormat('id-ID', {
    style: 'currency',
    currency: 'IDR',
    maximumFractionDigits: 0,
  }).format(val || 0)

const formatDateShort = (dateStr: string) => {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(dateStr)) return dateStr
  return new Intl.DateTimeFormat('id-ID', {
    timeZone: 'Asia/Jakarta',
    day: 'numeric',
    month: 'short',
    year: 'numeric',
  }).format(new Date(`${dateStr}T12:00:00+07:00`))
}

function payoutPill(status: string): {
  label: string
  variant: StatusPillVariant
  icon: typeof CheckCircle2
} {
  switch (status) {
    case 'transferred':
    case 'confirmed':
      return { label: 'Lunas', variant: 'good', icon: CheckCircle2 }
    case 'pending':
      return { label: 'Menunggu konfirmasi', variant: 'cyan', icon: Clock }
    case 'disputed':
      return { label: 'Disanggah', variant: 'bad', icon: AlertTriangle }
    case 'cancelled':
      return { label: 'Dibatalkan', variant: 'neutral', icon: XCircle }
    default:
      return { label: 'Belum diambil', variant: 'warning', icon: Clock }
  }
}

export default function FinanceDashboard() {
  const [summary, setSummary] = useState<any>(null)
  const [payoutsData, setPayoutsData] = useState<any>(null)
  const [stats, setStats] = useState<FinanceDashboardStats | null>(null)
  const [loading, setLoading] = useState(true)
  const [syncing, setSyncing] = useState(false)
  const [date, setDate] = useState(() => getWibDateStr())
  const [exporting, setExporting] = useState(false)
  const [errorMessage, setErrorMessage] = useState('')

  const loadData = async (selectedDate: string, silent = false) => {
    try {
      if (!silent) setLoading(true)
      setSyncing(true)
      const [sumRes, payRes, statsRes] = await Promise.all([
        api.finance.getSummary(selectedDate),
        api.finance.getPayouts(selectedDate).catch(() => null),
        api.finance.getDashboardStats(selectedDate).catch(() => null),
      ])
      setSummary(sumRes)
      if (payRes) setPayoutsData(payRes)
      if (statsRes) setStats(statsRes)
      setErrorMessage('')
    } catch (err: any) {
      if (!silent) setErrorMessage(err.message || 'Gagal memuat data keuangan.')
    } finally {
      if (!silent) setLoading(false)
      setSyncing(false)
    }
  }

  useEffect(() => {
    loadData(date)
  }, [date])

  useEffect(() => {
    if (date !== getWibDateStr()) return
    const interval = setInterval(() => {
      if (isSessionUnauthorized()) {
        clearInterval(interval)
        return
      }
      loadData(date, true)
    }, 5000)
    return () => clearInterval(interval)
  }, [date])

  const handleExport = async () => {
    try {
      setExporting(true)
      const apiBase = (import.meta.env.VITE_API_URL || '').replace(/\/+$/, '')
      const url = `${apiBase}/api/finance/export?dari=${date}&sampai=${date}`
      const res = await fetch(url, { credentials: 'include' })
      if (res.status === 401) {
        handleUnauthorizedResponse('/api/finance/export')
        return
      }
      if (!res.ok) throw new Error('Gagal mengunduh rekap')
      const blob = await res.blob()
      const link = document.createElement('a')
      link.href = URL.createObjectURL(blob)
      link.download = `rekap-voucher-${date}.csv`
      link.click()
      URL.revokeObjectURL(link.href)
    } catch {
      alert('Gagal mengunduh file rekap. Silakan coba lagi.')
    } finally {
      setExporting(false)
    }
  }

  const payoutItems: any[] = payoutsData?.payouts || []
  const usedCountToday = summary?.sum?.Used || 0

  let paidAmount = 0
  let pendingAmount = 0
  let unclaimedAmount = 0
  let paidCountStalls = 0
  let pendingCountStalls = 0
  let unclaimedCountStalls = 0

  payoutItems.forEach((p) => {
    const amt = p.amount || 0
    if (amt <= 0) return
    const status = p.payoutStatus ?? (p.transferred ? 'transferred' : null)
    if (status === 'transferred' || status === 'confirmed') {
      paidAmount += amt
      paidCountStalls += 1
    } else if (status === 'pending') {
      pendingAmount += amt
      pendingCountStalls += 1
    } else {
      unclaimedAmount += amt
      unclaimedCountStalls += 1
    }
  })

  // Jika belum ada payout hari ini, tampilkan anggaran terpakai sebagai belum diambil
  if (payoutItems.length === 0 && (summary?.budgetUsed || 0) > 0) {
    unclaimedAmount = summary.budgetUsed
  }

  const topBills = [...payoutItems]
    .filter((p) => (p.amount || 0) > 0)
    .sort((a, b) => (b.amount || 0) - (a.amount || 0))
    .slice(0, 4)

  const recentRows = stats?.recentPayouts || []
  const payouts7d = stats?.payouts7d || []
  const unpaidAllDates = stats?.unpaidAllDates
  const unpaidItems = unpaidAllDates?.items || []
  const selectedDateLabel = formatDateShort(date)
  const deltaPeriodLabel = '7 hari kalender vs 7 hari sebelumnya'

  // Donut 1: Status tagihan (hijau untuk Lunas)
  const statusDonutData = [
    { label: 'Lunas', value: paidAmount, color: '#16a34a' },
    { label: 'Menunggu konfirmasi', value: pendingAmount, color: '#3b82f6' },
    { label: 'Belum diambil', value: unclaimedAmount, color: '#f97316' },
  ]
  const totalBillNominal = paidAmount + pendingAmount + unclaimedAmount
  const totalBillStalls = paidCountStalls + pendingCountStalls + unclaimedCountStalls

  // Donut 2: Porsi per stan (orange utama untuk stan pertama)
  const palette = ['#f97316', '#3b82f6', '#16a34a', '#8b5cf6']
  const tenantsLive: Array<{ Name: string; Amount: number }> = summary?.tenants || []
  const shareDonutData = tenantsLive
    .filter((t) => t.Amount > 0)
    .slice(0, 4)
    .map((t, idx) => ({
      label: t.Name,
      value: t.Amount,
      color: palette[idx % palette.length],
    }))
  const totalShareAmount = shareDonutData.reduce((s, d) => s + d.value, 0) || summary?.budgetUsed || 0

  return (
    <div className="space-y-5">
      {/* Toolbar tanggal & aksi */}
      <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3">
        <div>
          <h2 className="text-xl sm:text-2xl font-bold tracking-tight text-ink">
            Ringkasan kas
          </h2>
          <p className="text-xs text-muted mt-0.5">
            Pantau uang keluar harian, tagihan menunggu konfirmasi, dan pencairan belum diambil.
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <div className="min-h-[40px] flex items-center gap-2 bg-surface border border-line px-3 rounded-[12px] shadow-sm">
            <Calendar className="w-4 h-4 text-accent shrink-0" strokeWidth={1.75} aria-hidden="true" />
            <input
              type="date"
              value={date}
              onChange={(e) => setDate(e.target.value)}
              aria-label="Pilih tanggal ringkasan kas"
              className="bg-transparent text-xs font-semibold text-ink focus:outline-none cursor-pointer"
            />
          </div>

          <button
            type="button"
            onClick={() => loadData(date)}
            aria-label="Muat ulang ringkasan kas"
            className="min-w-[40px] min-h-[40px] flex items-center justify-center rounded-[12px] bg-surface hover:bg-accent-soft border border-line text-muted hover:text-ink transition-colors cursor-pointer"
          >
            <RefreshCw className={`w-4 h-4 ${loading || syncing ? 'animate-spin' : ''}`} strokeWidth={1.75} />
          </button>

          <button
            type="button"
            onClick={handleExport}
            disabled={exporting}
            className="min-h-[40px] px-4 rounded-[12px] bg-accent hover:bg-accent-hover text-accent-ink text-xs font-semibold inline-flex items-center gap-1.5 shadow-sm transition-colors disabled:opacity-60 cursor-pointer"
          >
            <FileDown className="w-4 h-4" strokeWidth={1.75} aria-hidden="true" />
            <span>{exporting ? 'Mengunduh...' : 'Ekspor CSV'}</span>
          </button>
        </div>
      </div>

      {errorMessage && (
        <div className="p-4 rounded-[16px] bg-bad-soft border border-bad/25 text-bad-text flex items-center justify-between gap-3 text-xs">
          <div className="flex items-center gap-2.5">
            <AlertCircle className="w-5 h-5 shrink-0" aria-hidden="true" />
            <span className="font-semibold">{errorMessage}</span>
          </div>
          <button
            type="button"
            onClick={() => loadData(date)}
            className="min-h-[36px] px-3 rounded-[10px] bg-bad text-white font-semibold cursor-pointer"
          >
            Coba lagi
          </button>
        </div>
      )}

      {/* Baris 1: 4 Kartu KPI Harian */}
      <div className="grid grid-cols-1 sm:grid-cols-2 xl:grid-cols-4 gap-4">
        <KpiCard
          label={`Uang keluar (${selectedDateLabel})`}
          value={formatRupiah(paidAmount)}
          icon={Wallet}
          iconClassName="bg-accent-soft text-accent"
          changePercent={stats?.deltas.outToday ?? undefined}
          comparisonText={deltaPeriodLabel}
          to={`/finance/pencairan?tanggal=${encodeURIComponent(date)}`}
        />

        <KpiCard
          label={`Menunggu konfirmasi (${selectedDateLabel})`}
          value={formatRupiah(pendingAmount)}
          icon={Clock}
          iconClassName="bg-cyan-soft text-cyan-text"
          changePercent={stats?.deltas.pendingConfirm ?? undefined}
          comparisonText={deltaPeriodLabel}
          invertChangeColor
          to={`/finance/pencairan?tanggal=${encodeURIComponent(date)}`}
        />

        <KpiCard
          label={`Belum diambil (${selectedDateLabel})`}
          value={formatRupiah(unclaimedAmount)}
          icon={HandCoins}
          iconClassName="bg-accent-soft text-accent"
          changePercent={stats?.deltas.unclaimed ?? undefined}
          comparisonText={deltaPeriodLabel}
          invertChangeColor
          to={`/finance/pencairan?tanggal=${encodeURIComponent(date)}`}
        />

        <KpiCard
          label={`Voucher terpakai (${selectedDateLabel})`}
          value={usedCountToday.toLocaleString('id-ID')}
          unit="lembar"
          icon={Ticket}
          iconClassName="bg-good-soft text-good-text"
          changePercent={stats?.deltas.usedToday ?? undefined}
          comparisonText={deltaPeriodLabel}
          to="/finance/transaksi"
        />
      </div>

      {/* Baris 1b: Total belum dicairkan lintas semua tanggal + daftar per stan & tanggal */}
      <div className="grid grid-cols-1 xl:grid-cols-3 gap-4 items-start">
        <KpiCard
          label="Total belum dicairkan (semua tanggal)"
          value={
            unpaidAllDates
              ? formatRupiah(unpaidAllDates.totalAmount)
              : loading
                ? 'Memuat...'
                : '—'
          }
          icon={AlertTriangle}
          iconClassName="bg-warn-soft text-warn-text"
          comparisonNode={
            unpaidAllDates ? (
              <div className="space-y-0.5 text-[11px] text-muted tabular-nums">
                <div>
                  {unpaidAllDates.totalCount.toLocaleString('id-ID')} voucher siap dicairkan dari{' '}
                  {unpaidItems.length.toLocaleString('id-ID')} baris stan/tanggal
                </div>
                {unpaidAllDates.pendingAmount > 0 && (
                  <div className="text-cyan-text font-medium">
                    Di luar {formatRupiah(unpaidAllDates.pendingAmount)} ({unpaidAllDates.pendingCount.toLocaleString('id-ID')} voucher) menunggu konfirmasi
                  </div>
                )}
              </div>
            ) : (
              <span className="text-[11px] text-muted">
                Termasuk seluruh tanggal yang belum diklaim atau dilepas dari sanggahan/batal
              </span>
            )
          }
          to={
            unpaidItems.length > 0
              ? `/finance/pencairan?tanggal=${encodeURIComponent(unpaidItems[0].date)}&tenant=${unpaidItems[0].tenantId}`
              : '/finance/pencairan'
          }
        />

        <section className="xl:col-span-2 bg-surface rounded-[16px] border border-line shadow-sm overflow-hidden">
          <div className="px-5 py-3.5 flex items-center justify-between gap-2 border-b border-line/70 flex-wrap">
            <div>
              <h3 className="text-sm font-bold text-ink">Rincian belum dicairkan (per stan & tanggal)</h3>
              <p className="text-[11px] text-muted mt-0.5">
                Diurutkan dari tanggal terlama. Klik baris untuk membuka rekap pencairan tanggal tersebut.
              </p>
            </div>
            {unpaidAllDates && (
              <span className="text-[11px] font-semibold px-2.5 py-0.5 rounded-full bg-warn-soft text-warn-text tabular-nums shrink-0">
                {unpaidItems.length} baris
              </span>
            )}
          </div>

          {!unpaidAllDates ? (
            <div className="px-5 py-6 text-xs text-muted text-center">
              {loading ? 'Memuat daftar tunggakan pencairan...' : 'Data tunggakan belum tersedia.'}
            </div>
          ) : unpaidItems.length === 0 ? (
            <div className="px-5 py-6 text-xs text-good-text font-semibold flex items-center justify-center gap-2 bg-good-soft/40">
              <CheckCircle2 className="w-4 h-4 shrink-0" strokeWidth={1.75} aria-hidden="true" />
              <span>Seluruh voucher sudah dicairkan atau sedang menunggu konfirmasi.</span>
            </div>
          ) : (
            <div className="max-h-60 overflow-y-auto divide-y divide-line/60">
              {unpaidItems.map((item) => (
                <Link
                  key={`${item.tenantId}-${item.date}`}
                  to={`/finance/pencairan?tanggal=${encodeURIComponent(item.date)}&tenant=${item.tenantId}`}
                  className="px-5 py-2.5 flex items-center justify-between gap-3 hover:bg-accent-soft/40 transition-colors"
                >
                  <div className="flex items-center gap-3 min-w-0">
                    <span className="text-xs font-mono font-semibold text-muted whitespace-nowrap shrink-0">
                      {formatDateShort(item.date)}
                    </span>
                    <span className="text-sm font-semibold text-ink truncate">
                      {item.tenantName}
                    </span>
                  </div>
                  <div className="flex items-center gap-3 shrink-0 tabular-nums">
                    <span className="text-[11px] text-muted hidden sm:inline">
                      {item.count.toLocaleString('id-ID')} voucher
                    </span>
                    <span className="text-sm font-bold text-ink">
                      {formatRupiah(item.amount)}
                    </span>
                    <ChevronRight className="w-4 h-4 text-muted" aria-hidden="true" />
                  </div>
                </Link>
              ))}
            </div>
          )}
        </section>
      </div>

      {/* Baris 2: Kiri Lebar (GroupedBarChart) + Kanan (Tagihan terbesar) */}
      <div className="grid grid-cols-1 xl:grid-cols-3 gap-4 items-start">
        <section className="xl:col-span-2 bg-surface rounded-[16px] border border-line shadow-sm p-5 space-y-4">
          <div className="flex items-center justify-between gap-2 flex-wrap">
            <div>
              <div className="flex items-center gap-2">
                <h3 className="text-base font-bold text-ink">Pencairan per hari</h3>
                <span className="text-[10px] font-semibold px-2 py-0.5 rounded-full bg-accent-soft text-accent-text">
                  7 hari kerja terakhir
                </span>
              </div>
              <p className="text-xs text-muted mt-0.5">
                Perbandingan dana sudah dicairkan dengan tagihan yang belum diambil.
              </p>
            </div>
            <Link
              to="/finance/pencairan"
              className="text-xs font-semibold text-accent-text hover:underline inline-flex items-center gap-0.5"
            >
              <span>Buka rekap</span>
              <ChevronRight className="w-3.5 h-3.5" aria-hidden="true" />
            </Link>
          </div>

          <GroupedBarChart
            data={payouts7d}
            labelA="Sudah dicairkan"
            labelB="Belum diambil"
            colorA="var(--series-1)"
            colorB="var(--series-2)"
            formatValue={(v) => formatRupiah(v)}
            formatYTick={(v) => (v === 0 ? '0' : `${Math.round(v / 1000)}rb`)}
            ariaLabel="Perbandingan pencairan sudah dicairkan dan belum diambil 7 hari kerja terakhir"
          />
        </section>

        <section className="bg-surface rounded-[16px] border border-line shadow-sm p-5 space-y-3">
          <div className="flex items-center justify-between gap-2">
            <h3 className="text-sm font-bold text-ink">Tagihan terbesar</h3>
            <Link
              to="/finance/pencairan"
              className="text-xs font-semibold text-accent-text hover:underline"
            >
              Semua
            </Link>
          </div>

          {topBills.length > 0 ? (
            <ul className="divide-y divide-line/60">
              {topBills.map((bill) => {
                const statusKey =
                  bill.payoutStatus ?? (bill.transferred ? 'transferred' : 'unpaid')
                const pill = payoutPill(statusKey)
                return (
                  <li key={bill.id} className="py-3 first:pt-1 last:pb-1 space-y-1.5">
                    <div className="flex items-start justify-between gap-2">
                      <div className="min-w-0">
                        <div className="text-sm font-semibold text-ink truncate">{bill.name}</div>
                        <div className="text-[11px] text-muted tabular-nums">
                          {bill.count} voucher
                        </div>
                      </div>
                      <span className="text-sm font-bold text-ink tabular-nums shrink-0">
                        {formatRupiah(bill.amount)}
                      </span>
                    </div>
                    <StatusPill label={pill.label} variant={pill.variant} icon={pill.icon} />
                  </li>
                )
              })}
            </ul>
          ) : (
            <div className="py-8 text-center text-xs text-muted rounded-xl bg-frame-bg/60 border border-dashed border-line px-3">
              Belum ada tagihan stan pada tanggal ini. Tagihan muncul otomatis setelah voucher ditukar.
            </div>
          )}
        </section>
      </div>

      {/* Baris 3: 2 DonutChart berdampingan (responsive: 1 col mobile, 2 col desktop) */}
      <div className="grid grid-cols-1 md:grid-cols-2 gap-4 items-start">
        {/* Kartu Status Tagihan */}
        <section className="bg-white rounded-xl border border-gray-200 shadow-sm p-4 h-auto space-y-3">
          <div className="flex items-center justify-between gap-2">
            <h3 className="text-sm font-bold text-gray-900">Status tagihan</h3>
          </div>
          <DonutChart
            data={statusDonutData}
            showLegend={false}
            size={140}
            thickness={18}
            centerValue={String(totalBillStalls)}
            centerValueClassName="text-xl font-extrabold text-gray-900 tabular-nums leading-tight"
            centerLabel="stan bertagihan"
            formatValue={(v) => formatRupiah(v)}
            ariaLabel="Proporsi status tagihan pencairan"
            emptyText="Belum ada tagihan pada tanggal ini."
          />
          {totalBillNominal > 0 && (
            <div className="space-y-1.5 pt-1 border-t border-gray-100">
              <div className="flex flex-wrap items-center justify-center gap-x-4 gap-y-1 text-xs">
                <span className="inline-flex items-center gap-1.5 text-gray-700 font-medium">
                  <span className="w-2.5 h-2.5 rounded-full bg-green-600 shrink-0" aria-hidden="true" />
                  <span>Lunas: {paidCountStalls}</span>
                </span>
                {pendingCountStalls > 0 && (
                  <span className="inline-flex items-center gap-1.5 text-gray-700 font-medium">
                    <span className="w-2.5 h-2.5 rounded-full bg-blue-500 shrink-0" aria-hidden="true" />
                    <span>Menunggu: {pendingCountStalls}</span>
                  </span>
                )}
                <span className="inline-flex items-center gap-1.5 text-gray-700 font-medium">
                  <span className="w-2.5 h-2.5 rounded-full bg-orange-500 shrink-0" aria-hidden="true" />
                  <span>Belum: {unclaimedCountStalls}</span>
                </span>
              </div>
              <div className="text-[11px] text-gray-500 text-center tabular-nums">
                Total nominal: <span className="font-semibold text-gray-700">{formatRupiah(totalBillNominal)}</span>
              </div>
            </div>
          )}
        </section>

        {/* Kartu Porsi per Stan */}
        <section className="bg-white rounded-xl border border-gray-200 shadow-sm p-4 h-auto space-y-3">
          <div className="flex items-center justify-between gap-2">
            <h3 className="text-sm font-bold text-gray-900">Porsi per stan</h3>
          </div>
          <DonutChart
            data={shareDonutData}
            showLegend={false}
            size={140}
            thickness={18}
            centerValue={formatRupiah(totalShareAmount)}
            centerValueClassName="text-sm font-extrabold text-gray-900 tabular-nums leading-tight"
            centerLabel="total pencairan"
            formatValue={(v) => formatRupiah(v)}
            ariaLabel="Porsi nominal penukaran per stan"
            emptyText="Belum ada klaim voucher dari stan pada tanggal ini."
          />
          {shareDonutData.length > 0 && (
            <div className="space-y-1.5 pt-1 border-t border-gray-100">
              {shareDonutData.length === 1 && (
                <div className="text-[11px] text-gray-500 text-center">
                  Hanya 1 stan dengan transaksi
                </div>
              )}
              <ul className="space-y-1 text-xs">
                {shareDonutData.map((d) => {
                  const pct =
                    totalShareAmount > 0
                      ? Math.round((d.value / totalShareAmount) * 1000) / 10
                      : 0
                  return (
                    <li
                      key={d.label}
                      className="flex items-center justify-between gap-2 text-gray-700"
                    >
                      <span className="inline-flex items-center gap-1.5 min-w-0">
                        <span
                          className="w-2 h-2 rounded-full shrink-0"
                          style={{ backgroundColor: d.color }}
                          aria-hidden="true"
                        />
                        <span className="truncate font-medium">{d.label}</span>
                      </span>
                      <span className="shrink-0 tabular-nums text-gray-900 font-semibold">
                        {formatRupiah(d.value)}{' '}
                        <span className="text-gray-500 font-normal">
                          ({pct.toFixed(1).replace(/\.0$/, '')}%)
                        </span>
                      </span>
                    </li>
                  )
                })}
              </ul>
            </div>
          )}
        </section>
      </div>

      {/* Baris 4: Tabel Pencairan terbaru */}
      <section className="bg-surface rounded-[16px] border border-line shadow-sm overflow-hidden">
          <div className="px-5 py-4 flex items-center justify-between gap-2 border-b border-line/70 flex-wrap">
            <div>
              <div className="flex items-center gap-2">
                <h3 className="text-base font-bold text-ink">Pencairan terbaru</h3>
              </div>
              <p className="text-xs text-muted mt-0.5">
                Daftar kuitansi, tanggal yang dicakup, petugas pencair, dan status terakhir.
              </p>
            </div>
            <Link
              to="/finance/pencairan"
              className="text-xs font-semibold text-accent-text hover:underline inline-flex items-center gap-0.5"
            >
              <span>Proses pencairan</span>
              <ChevronRight className="w-3.5 h-3.5" aria-hidden="true" />
            </Link>
          </div>

          <div className="overflow-x-auto">
            <table className="w-full text-left border-collapse text-sm">
              <thead>
                <tr className="text-[11px] font-semibold text-muted uppercase tracking-wider border-b border-line bg-surface-alt">
                  <th className="py-3 px-4">No. kuitansi</th>
                  <th className="py-3 px-4">Stan</th>
                  <th className="py-3 px-4">Tanggal dicakup</th>
                  <th className="py-3 px-4">Petugas</th>
                  <th className="py-3 px-4">Status</th>
                  <th className="py-3 px-4 text-right">Total</th>
                </tr>
              </thead>
              <tbody>
                {recentRows.length === 0 ? (
                  <tr>
                    <td colSpan={6} className="py-10 text-center text-xs text-muted">
                      Belum ada riwayat pencairan tercatat di database.
                    </td>
                  </tr>
                ) : (
                  recentRows.map((row, idx) => {
                    const pill = payoutPill(row.status)
                    return (
                      <tr
                        key={`${row.id}-${idx}`}
                        className={idx % 2 === 1 ? 'bg-frame-bg/45' : 'bg-surface'}
                      >
                        <td className="py-3.5 px-4 font-mono text-xs text-muted whitespace-nowrap">
                          {row.receiptNo}
                        </td>
                        <td className="py-3.5 px-4 font-semibold text-ink whitespace-nowrap">
                          {row.tenantName}
                        </td>
                        <td className="py-3.5 px-4 text-xs text-muted whitespace-nowrap">
                          {row.coveredDates}
                        </td>
                        <td className="py-3.5 px-4 text-xs text-muted whitespace-nowrap">
                          {row.officer}
                        </td>
                        <td className="py-3.5 px-4 whitespace-nowrap">
                          <StatusPill label={pill.label} variant={pill.variant} icon={pill.icon} />
                        </td>
                        <td className="py-3.5 px-4 text-right font-semibold text-ink tabular-nums whitespace-nowrap">
                          {formatRupiah(row.total)}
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
        Seluruh angka dan grafik kas diambil langsung dari database PostgreSQL (zona waktu WIB).
      </p>
    </div>
  )
}
