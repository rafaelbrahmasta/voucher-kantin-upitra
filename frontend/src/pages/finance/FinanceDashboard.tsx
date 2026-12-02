import React, { useEffect, useState } from 'react'
import {
  Coins,
  Wallet,
  TrendingUp,
  Clock,
  Calendar,
  RefreshCw,
  Store,
  Receipt,
  ArrowUpRight,
  HandCoins,
  FileDown,
  CheckCircle2,
  AlertCircle,
  Check,
} from 'lucide-react'
import { Link } from 'react-router-dom'
import { api } from '../../services/api'
import { handleUnauthorizedResponse, isSessionUnauthorized } from '../../services/authSession'
import {
  Card,
  Badge,
  StatCard,
  ProgressList,
  PageHeader,
} from '../../components/ui'

// Format tanggal Indonesia
const formatTanggalIndo = (d: Date) => {
  const hari = ['Minggu', 'Senin', 'Selasa', 'Rabu', 'Kamis', 'Jumat', 'Sabtu']
  const bulan = [
    'Januari',
    'Februari',
    'Maret',
    'April',
    'Mei',
    'Juni',
    'Juli',
    'Agustus',
    'September',
    'Oktober',
    'November',
    'Desember',
  ]
  return `${hari[d.getDay()]}, ${d.getDate()} ${bulan[d.getMonth()]} ${d.getFullYear()}`
}

const getWibDateStr = () => {
  return new Intl.DateTimeFormat('en-CA', { timeZone: 'Asia/Jakarta' }).format(new Date())
}

const isWibAfter16 = () => {
  const hour = parseInt(
    new Intl.DateTimeFormat('en-GB', {
      timeZone: 'Asia/Jakarta',
      hour: '2-digit',
      hour12: false,
    }).format(new Date()),
    10
  )
  return hour >= 16
}

export default function FinanceDashboard() {
  const [data, setData] = useState<any>(null)
  const [loading, setLoading] = useState(true)
  const [isSyncing, setIsSyncing] = useState(false)
  const [date, setDate] = useState(() => getWibDateStr())
  const [exporting, setExporting] = useState(false)
  const [lastUpdated, setLastUpdated] = useState<string>('')
  const [errorMessage, setErrorMessage] = useState('')

  const loadSummary = async (selectedDate: string, silent = false) => {
    try {
      if (!silent) setLoading(true)
      setIsSyncing(true)
      const res = await api.finance.getSummary(selectedDate)
      setData(res)
      setErrorMessage('')
      setLastUpdated(
        new Date().toLocaleTimeString('id-ID', {
          hour: '2-digit',
          minute: '2-digit',
          second: '2-digit',
          timeZone: 'Asia/Jakarta',
        }) + ' WIB'
      )
    } catch (err: any) {
      if (!silent) setErrorMessage(err.message || 'Gagal memuat data keuangan')
    } finally {
      if (!silent) setLoading(false)
      setIsSyncing(false)
    }
  }

  useEffect(() => {
    loadSummary(date)
  }, [date])

  useEffect(() => {
    const isToday = date === getWibDateStr()
    if (!isToday) return
    const interval = setInterval(() => {
      if (isSessionUnauthorized()) {
        clearInterval(interval)
        return
      }
      loadSummary(date, true)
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
    } catch (err) {
      alert('Gagal mengunduh file rekap. Silakan coba lagi.')
    } finally {
      setExporting(false)
    }
  }

  const formatRupiah = (val: number) =>
    new Intl.NumberFormat('id-ID', {
      style: 'currency',
      currency: 'IDR',
      maximumFractionDigits: 0,
    }).format(val || 0)

  const parseTransactionTime = (tx: any) => {
    if (tx.TimeStr && tx.TimeStr !== '-') return `${tx.TimeStr} WIB`
    if (tx.At) {
      try {
        const d = new Date(tx.At)
        if (!isNaN(d.getTime()))
          return `${d.toLocaleTimeString('id-ID', {
            hour: '2-digit',
            minute: '2-digit',
            timeZone: 'Asia/Jakarta',
          })} WIB`
      } catch (e) {}
    }
    return '-'
  }

  const totalIssued = data?.sum?.Issued || 0
  const totalUsed = data?.sum?.Used || 0
  const totalUnused =
    data?.unused !== undefined ? data.unused : Math.max(0, totalIssued - totalUsed)
  const remainingBudget = totalUnused * 5000
  const usedBudget = data?.budgetUsed || totalUsed * 5000
  const issuedBudget = data?.budgetIssued || totalIssued * 5000

  const today = new Date()
  const maxTenantCount = data?.tenants?.length
    ? Math.max(...data.tenants.map((t: any) => t.Count || 0), 1)
    : 1

  const tenantProgressItems = (data?.tenants || []).map((t: any, idx: number) => ({
    label: t.Name,
    valueText: formatRupiah(t.Amount),
    secondaryText: `(${t.Count} voucher)`,
    percent: Math.round(((t.Count || 0) / maxTenantCount) * 100),
    barColorClass: ['bg-brand-blue', 'bg-brand-indigo', 'bg-brand-emerald', 'bg-blue-500'][
      idx % 4
    ],
  }))

  return (
    <div className="space-y-6">
      {/* ── Hero Card ── */}
      <PageHeader
        dateLabel={formatTanggalIndo(today)}
        periodLabel={date === getWibDateStr() ? 'Live Sync Real-Time' : `Periode ${date}`}
        periodTone={date === getWibDateStr() ? 'emerald' : 'blue'}
        title="Audit Realisasi Anggaran"
        subtitle="Monitoring pemotongan kuota voucher dan audit kewajiban pencairan dana kasir mitra stan UPITRA."
        actions={
          <>
            <div className="min-h-[40px] flex items-center gap-2 bg-subtle border border-line px-3 py-2 rounded-xl">
              <Calendar className="w-4 h-4 text-brand-blue shrink-0" strokeWidth={1.5} />
              <input
                type="date"
                value={date}
                onChange={(e) => setDate(e.target.value)}
                aria-label="Pilih tanggal laporan"
                className="bg-transparent text-xs text-ink font-semibold focus:outline-none cursor-pointer"
              />
            </div>

            <button
              type="button"
              onClick={() => loadSummary(date)}
              disabled={loading}
              aria-label="Muat ulang laporan"
              title={`Refresh (Terakhir: ${lastUpdated || '-'})`}
              className="min-w-[40px] min-h-[40px] flex items-center justify-center bg-surface hover:bg-slate-50 text-ink-secondary hover:text-brand-blue rounded-xl border border-line transition-colors cursor-pointer"
            >
              <RefreshCw
                className={`w-4 h-4 ${loading || isSyncing ? 'animate-spin text-brand-blue' : ''}`}
                strokeWidth={1.5}
              />
            </button>

            <Link
              to="/finance/pencairan"
              className="min-h-[40px] inline-flex items-center gap-2 px-4 py-2 bg-brand-gold hover:bg-brand-gold-hover text-white text-xs font-semibold rounded-xl shadow-card transition-colors"
            >
              <HandCoins className="w-4 h-4" strokeWidth={1.5} />
              <span>Rekap Pencairan</span>
            </Link>

            <button
              type="button"
              onClick={handleExport}
              disabled={exporting}
              className="min-h-[40px] inline-flex items-center gap-2 px-4 py-2 bg-brand-blue hover:bg-brand-blue-hover disabled:opacity-60 text-white text-xs font-semibold rounded-xl shadow-card transition-colors cursor-pointer"
            >
              <FileDown className="w-4 h-4" strokeWidth={1.5} />
              <span>{exporting ? 'Mengunduh...' : 'Export Excel'}</span>
            </button>
          </>
        }
      />

      {/* Error */}
      {errorMessage && (
        <div className="p-4 rounded-2xl bg-rose-50 border border-rose-200 text-rose-800 flex items-center justify-between text-xs shadow-card">
          <div className="flex items-center gap-2.5">
            <AlertCircle className="w-5 h-5 text-rose-600 shrink-0" strokeWidth={1.5} />
            <span className="font-semibold">{errorMessage}</span>
          </div>
          <button
            type="button"
            onClick={() => loadSummary(date)}
            className="min-h-[36px] px-3 py-1.5 bg-rose-600 hover:bg-rose-700 text-white rounded-xl font-semibold cursor-pointer"
          >
            Coba Lagi
          </button>
        </div>
      )}

      {/* ── 4 KPI Stat Cards ── */}
      <div className="grid grid-cols-1 sm:grid-cols-2 xl:grid-cols-4 gap-4">
        <StatCard
          highlighted
          label="Plafon Anggaran Harian"
          value={formatRupiah(issuedBudget)}
          icon={Wallet}
          iconTone="blue"
          valueClassName="text-ink font-mono text-2xl sm:text-[26px]"
          footerText={`${totalIssued} kuota voucher terbit`}
        />

        <StatCard
          label="Realisasi Terpotong"
          value={formatRupiah(usedBudget)}
          badge={{ text: `${data?.pctUsed || 0}%`, tone: 'emerald' }}
          icon={TrendingUp}
          iconTone="emerald"
          valueClassName="text-emerald-700 font-mono text-2xl sm:text-[26px]"
          footerText={`${totalUsed} voucher diklaim kasir`}
          footerTo="/finance/transaksi"
        />

        <StatCard
          label="Sisa Kuota Aktif"
          value={formatRupiah(remainingBudget)}
          badge={{
            text: totalUnused === 0 && totalIssued > 0 ? 'Habis' : 'Aktif',
            tone: totalUnused === 0 && totalIssued > 0 ? 'emerald' : 'blue',
          }}
          icon={Coins}
          iconTone="indigo"
          valueClassName="text-brand-blue font-mono text-2xl sm:text-[26px]"
          footerText={`${totalUnused} voucher belum ditukar`}
        />

        <StatCard
          label="Kewajiban Pencairan Stan"
          value={formatRupiah(usedBudget)}
          icon={HandCoins}
          iconTone="amber"
          valueClassName="text-amber-700 font-mono text-2xl sm:text-[26px]"
          footerText="Siap diverifikasi ke stan mitra"
          footerTo="/finance/pencairan"
        />
      </div>

      {/* Status + Cut-Off Banners */}
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
        <Card padding="sm" className="flex items-start justify-between gap-3">
          <div className="flex items-start gap-3">
            <div
              className={`w-10 h-10 rounded-xl flex items-center justify-center shrink-0 border ${
                totalUnused === 0 && totalIssued > 0
                  ? 'bg-emerald-50 text-emerald-600 border-emerald-100'
                  : 'bg-blue-50 text-brand-blue border-blue-100'
              }`}
            >
              {totalUnused === 0 && totalIssued > 0 ? (
                <CheckCircle2 className="w-5 h-5" strokeWidth={1.5} />
              ) : (
                <TrendingUp className="w-5 h-5" strokeWidth={1.5} />
              )}
            </div>
            <div>
              <div className="flex items-center gap-2 flex-wrap">
                <span className="font-bold text-xs text-ink">Status Pemotongan Subsidi</span>
                {totalUnused === 0 && totalIssued > 0 ? (
                  <Badge tone="emerald">
                    <Check className="w-3 h-3" strokeWidth={1.5} /> Lunas 100%
                  </Badge>
                ) : (
                  <Badge tone="amber">
                    {totalUsed}/{totalIssued} Terpotong ({data?.pctUsed || 0}%)
                  </Badge>
                )}
              </div>
              <p className="text-xs text-ink-secondary mt-1 leading-relaxed">
                Dari pagu <strong className="text-ink">{formatRupiah(issuedBudget)}</strong>, sebanyak{' '}
                <strong className="text-emerald-700">{formatRupiah(usedBudget)}</strong> telah terpotong.
              </p>
            </div>
          </div>
        </Card>

        {date === getWibDateStr() && (
          <Card padding="sm" className="flex items-center justify-between gap-3">
            <div className="flex items-start gap-3">
              <div
                className={`w-10 h-10 rounded-xl flex items-center justify-center shrink-0 border ${
                  isWibAfter16()
                    ? 'bg-emerald-50 text-emerald-600 border-emerald-100'
                    : 'bg-amber-50 text-amber-600 border-amber-100'
                }`}
              >
                {isWibAfter16() ? (
                  <CheckCircle2 className="w-5 h-5" strokeWidth={1.5} />
                ) : (
                  <Clock className="w-5 h-5" strokeWidth={1.5} />
                )}
              </div>
              <div>
                <div className="text-xs font-bold text-ink">
                  {isWibAfter16()
                    ? 'Cut-Off Operasional Selesai (16:00 WIB)'
                    : 'Jam Operasional Voucher Berlangsung (10:00 – 16:00 WIB)'}
                </div>
                <p className="text-xs text-ink-secondary mt-0.5">
                  {isWibAfter16()
                    ? 'Sisa voucher tidak terpakai hangus. Stan kantin siap dicairkan.'
                    : 'Staf dapat menukarkan voucher hingga 16:00 WIB.'}
                </p>
              </div>
            </div>
            <Link
              to="/finance/pencairan"
              className="min-h-[40px] shrink-0 inline-flex items-center gap-1 px-3 py-2 rounded-xl bg-surface hover:bg-slate-50 border border-line text-xs font-semibold text-ink transition-colors"
            >
              <span>Pencairan</span>
              <ArrowUpRight className="w-3.5 h-3.5" strokeWidth={1.5} />
            </Link>
          </Card>
        )}
      </div>

      {/* Allocation Progress Bar Card */}
      <Card padding="md" className="space-y-3">
        <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-2 text-xs">
          <span className="font-bold text-ink text-sm">
            Alokasi & Penyerapan Subsidi Kampus Hari Ini
          </span>
          <span className="text-ink-secondary font-mono">
            Total Pagu: {totalIssued} lembar ({formatRupiah(issuedBudget)})
          </span>
        </div>
        <div className="w-full bg-slate-100 h-2.5 rounded-full overflow-hidden flex">
          <div
            title={`Terpotong: ${data?.pctUsed || 0}%`}
            style={{ width: `${data?.pctUsed || 0}%` }}
            className="bg-brand-emerald h-full transition-all duration-500"
          />
          <div
            title="Sisa Aktif"
            style={{
              width: `${Math.max(
                0,
                100 - (data?.pctUsed || 0) - (data?.pctExpired || 0) - (data?.pctVoid || 0)
              )}%`,
            }}
            className="bg-brand-blue h-full transition-all duration-500"
          />
          <div
            title="Hangus"
            style={{ width: `${data?.pctExpired || 0}%` }}
            className="bg-brand-gold h-full transition-all duration-500"
          />
          <div
            title="Dibatalkan"
            style={{ width: `${data?.pctVoid || 0}%` }}
            className="bg-rose-500 h-full transition-all duration-500"
          />
        </div>
        <div className="flex flex-wrap items-center gap-5 text-xs pt-1">
          <div className="flex items-center gap-2">
            <span className="w-2.5 h-2.5 rounded-full bg-brand-emerald" />
            <span className="text-ink-secondary">
              Terpotong: <strong className="text-ink">{data?.pctUsed || 0}%</strong> (
              {formatRupiah(usedBudget)})
            </span>
          </div>
          <div className="flex items-center gap-2">
            <span className="w-2.5 h-2.5 rounded-full bg-brand-blue" />
            <span className="text-ink-secondary">
              Sisa Kuota:{' '}
              <strong className="text-ink">
                {Math.max(
                  0,
                  100 - (data?.pctUsed || 0) - (data?.pctExpired || 0) - (data?.pctVoid || 0)
                )}
                %
              </strong>{' '}
              ({formatRupiah(remainingBudget)})
            </span>
          </div>
          {data?.budgetExpired > 0 && (
            <div className="flex items-center gap-2">
              <span className="w-2.5 h-2.5 rounded-full bg-brand-gold" />
              <span className="text-ink-secondary">
                Hangus: <strong className="text-ink">{data?.pctExpired || 0}%</strong>
              </span>
            </div>
          )}
        </div>
      </Card>

      {/* 2-col lower section */}
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-6">
        {/* Left: Klaim Kas per Stan Kantin */}
        <ProgressList
          title="Klaim Kas per Stan Kantin"
          subtitle="Kewajiban pencairan dana per mitra stan"
          icon={Store}
          items={tenantProgressItems}
          emptyIcon={Store}
          emptyText="Belum ada klaim pencairan voucher pada tanggal ini."
          headerAction={
            <Link
              to="/finance/pencairan"
              className="text-xs text-brand-blue hover:text-brand-blue-hover flex items-center gap-1 font-semibold"
            >
              <span>Lihat Rekap</span>
              <ArrowUpRight className="w-3.5 h-3.5" strokeWidth={1.5} />
            </Link>
          }
          footer={
            <>
              <span>Metode Pencairan:</span>
              <span className="font-semibold text-ink">Transfer Bank Mitra (BCA / Mandiri / BRI)</span>
            </>
          }
        />

        {/* Right: Audit Transaksi Terkini */}
        <Card hoverable padding="lg" className="flex flex-col justify-between">
          <div>
            <div className="flex items-center justify-between mb-5 pb-3 border-b border-slate-100">
              <div>
                <h3 className="font-bold text-base text-ink">Audit Transaksi Terkini</h3>
                <p className="text-xs text-ink-secondary mt-0.5">
                  Log klaim voucher terbaru di kasir stan
                </p>
              </div>
              <Link
                to="/finance/transaksi"
                className="text-xs text-brand-blue hover:text-brand-blue-hover flex items-center gap-1 font-semibold"
              >
                <span>Buka Semua</span>
                <ArrowUpRight className="w-3.5 h-3.5" strokeWidth={1.5} />
              </Link>
            </div>

            {data?.recent && data.recent.length > 0 ? (
              <div className="divide-y divide-slate-100">
                {data.recent.slice(0, 5).map((tx: any, idx: number) => (
                  <div
                    key={idx}
                    className="py-3 flex items-center justify-between text-xs hover:bg-subtle px-2 -mx-2 rounded-xl transition-colors"
                  >
                    <div className="min-w-0">
                      <div className="font-bold text-ink truncate">{tx.Staff}</div>
                      <div className="text-[11px] text-ink-secondary flex items-center gap-2 mt-0.5">
                        <span>{tx.Unit}</span>
                        <span className="text-ink-muted">•</span>
                        <span className="text-brand-blue font-semibold">
                          {tx.Tenant || tx.Kantin || 'Stan Kantin'}
                        </span>
                      </div>
                    </div>
                    <div className="text-right shrink-0">
                      <div className="font-mono text-emerald-700 font-bold text-sm">
                        {formatRupiah(tx.Amount)}
                      </div>
                      <div className="text-[11px] text-ink-muted font-mono mt-0.5">
                        {parseTransactionTime(tx)}
                      </div>
                    </div>
                  </div>
                ))}
              </div>
            ) : (
              <div className="py-10 text-center text-ink-muted text-xs">
                <Receipt className="w-8 h-8 mx-auto text-slate-200 mb-2" strokeWidth={1.5} />
                Belum ada transaksi tercatat pada tanggal ini.
              </div>
            )}
          </div>

          <div className="mt-5 pt-4 border-t border-slate-100">
            <Link
              to="/finance/pencairan"
              className="w-full min-h-[42px] flex items-center justify-center gap-2 py-2.5 rounded-xl bg-amber-50 hover:bg-amber-100 border border-amber-200 text-xs font-semibold text-amber-900 transition-colors"
            >
              <HandCoins className="w-4 h-4 text-amber-600" strokeWidth={1.5} />
              <span>Proses Rekap Pencairan Kas Stan Kantin</span>
            </Link>
          </div>
        </Card>
      </div>
    </div>
  )
}
