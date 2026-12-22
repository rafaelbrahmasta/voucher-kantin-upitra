import React, { useEffect, useState } from 'react'
import {
  ReceiptText,
  RefreshCw,
  ChevronLeft,
  ChevronRight,
  FileDown,
  CheckCircle2,
  XCircle,
  Clock,
  Store,
} from 'lucide-react'
import { useLocation } from 'react-router-dom'
import { api } from '../../services/api'
import { handleUnauthorizedResponse } from '../../services/authSession'
import { FinanceTransactionSummary, Transaction } from '../../types'
import { Card, PageHeader } from '../../components/ui'
import { StatusPill } from '../../components/ui/StatusPill'

const WIB_TZ = 'Asia/Jakarta'

function getTodayWibStr(): string {
  return new Intl.DateTimeFormat('en-CA', {
    timeZone: WIB_TZ,
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
  }).format(new Date())
}

function getWibDateFromIso(iso: string): string {
  const d = new Date(iso)
  if (Number.isNaN(d.getTime())) return ''
  return new Intl.DateTimeFormat('en-CA', {
    timeZone: WIB_TZ,
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
  }).format(d)
}

function isBeforeVoidCutoff(): boolean {
  const parts = new Intl.DateTimeFormat('en-GB', {
    timeZone: WIB_TZ,
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  }).formatToParts(new Date())
  const hour = Number(parts.find((p) => p.type === 'hour')?.value || 0)
  const minute = Number(parts.find((p) => p.type === 'minute')?.value || 0)
  return hour * 60 + minute < 16 * 60 + 5
}

function formatWibDate(iso: string): string {
  const d = new Date(iso)
  if (Number.isNaN(d.getTime())) return '-'
  return new Intl.DateTimeFormat('id-ID', {
    timeZone: WIB_TZ,
    day: 'numeric',
    month: 'short',
    year: 'numeric',
  }).format(d)
}

function formatWibTime(iso: string): string {
  const d = new Date(iso)
  if (Number.isNaN(d.getTime())) return '-'
  return new Intl.DateTimeFormat('id-ID', {
    timeZone: WIB_TZ,
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  }).format(d)
}

export default function AdminTransactionsPage() {
  const [transactions, setTransactions] = useState<Transaction[]>([])
  const [loading, setLoading] = useState(true)
  const [total, setTotal] = useState(0)
  const [page, setPage] = useState(1)
  const [pages, setPages] = useState(1)
  const [exporting, setExporting] = useState(false)
  const [summary, setSummary] = useState<FinanceTransactionSummary | null>(null)

  // Modal void voucher (khusus Admin)
  const [voidTarget, setVoidTarget] = useState<Transaction | null>(null)
  const [voidReason, setVoidReason] = useState('')
  const [voidSubmitting, setVoidSubmitting] = useState(false)
  const [voidError, setVoidError] = useState<string | null>(null)
  const [claimingKey, setClaimingKey] = useState<string | null>(null)

  // Filter options
  const [units, setUnits] = useState<string[]>([])
  const [tenants, setTenants] = useState<Array<{ ID: number; Name: string }>>([])

  const [dari, setDari] = useState(getTodayWibStr)
  const [sampai, setSampai] = useState(getTodayWibStr)
  const [selectedTenant, setSelectedTenant] = useState<number>(0)
  const [selectedUnit, setSelectedUnit] = useState<string>('')
  const [statusFilter, setStatusFilter] = useState<string>('')
  const [payoutFilter, setPayoutFilter] = useState<string>('')
  const [searchQuery, setSearchQuery] = useState<string>('')

  // Deteksi apakah diakses dari /finance (untuk tampilkan tombol export)
  const location = useLocation()
  const isFinance = location.pathname.startsWith('/finance')

  useEffect(() => {
    loadTransactions(1)
  }, [dari, sampai, selectedTenant, selectedUnit, statusFilter, payoutFilter, searchQuery])

  const loadTransactions = async (pageTarget = 1) => {
    try {
      setLoading(true)
      const getter = isFinance ? api.finance.getTransactions : api.admin.getTransactions
      const res = await getter({
        dari,
        sampai,
        tenant: selectedTenant || undefined,
        unit: selectedUnit || undefined,
        status: statusFilter || undefined,
        payout: payoutFilter || undefined,
        q: searchQuery.trim() || undefined,
        halaman: pageTarget,
      })
      setTransactions(res.transactions || [])
      setTotal(res.total || 0)
      setPage(res.page || 1)
      setPages(res.pages || 1)
      setSummary(res.summary || null)
      if (res.units) setUnits(res.units)
      if (res.tenants) setTenants(res.tenants)
    } catch (err) {
      console.error('Failed to load transactions', err)
    } finally {
      setLoading(false)
    }
  }

  const handleExport = async () => {
    try {
      setExporting(true)
      const apiBase = (import.meta.env.VITE_API_URL || '').replace(/\/+$/, '')
      const params = new URLSearchParams({ dari, sampai })
      if (selectedTenant) params.set('tenant', String(selectedTenant))
      if (selectedUnit) params.set('unit', selectedUnit)
      if (statusFilter) params.set('status', statusFilter)
      if (payoutFilter) params.set('payout', payoutFilter)
      if (searchQuery.trim()) params.set('q', searchQuery.trim())
      const url = `${apiBase}/api/finance/export?${params.toString()}`
      const res = await fetch(url, { credentials: 'include' })
      if (res.status === 401) {
        handleUnauthorizedResponse('/api/finance/export')
        return
      }
      if (!res.ok) throw new Error('Gagal mengunduh rekap')
      const blob = await res.blob()
      const link = document.createElement('a')
      link.href = URL.createObjectURL(blob)
      link.download = `rekap-voucher-${dari}-sd-${sampai}.csv`
      link.click()
      URL.revokeObjectURL(link.href)
    } catch (err) {
      console.error('Export error', err)
      alert('Gagal mengunduh file rekap. Silakan coba lagi.')
    } finally {
      setExporting(false)
    }
  }

  const formatRupiah = (val: number) => {
    return new Intl.NumberFormat('id-ID', {
      style: 'currency',
      currency: 'IDR',
      maximumFractionDigits: 0,
    }).format(val)
  }

  const canVoid = (tx: Transaction) => {
    if (isFinance || typeof tx.ID !== 'number' || tx.Voided) return false
    const dateWib = tx.DateWib || getWibDateFromIso(tx.At)
    return dateWib === getTodayWibStr() && isBeforeVoidCutoff()
  }

  const openVoidModal = (tx: Transaction) => {
    setVoidTarget(tx)
    setVoidReason('')
    setVoidError(null)
  }

  const closeVoidModal = () => {
    if (voidSubmitting) return
    setVoidTarget(null)
    setVoidReason('')
    setVoidError(null)
  }

  const handleVoidSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    if (!voidTarget || typeof voidTarget.ID !== 'number') return
    const reason = voidReason.trim()
    if (reason.length < 5) {
      setVoidError('Alasan void wajib diisi minimal 5 karakter.')
      return
    }
    if (reason.length > 500) {
      setVoidError('Alasan void maksimal 500 karakter.')
      return
    }
    setVoidSubmitting(true)
    setVoidError(null)
    try {
      await api.admin.voidVoucher(voidTarget.ID, reason)
      setVoidTarget(null)
      setVoidReason('')
      await loadTransactions(page)
    } catch (err) {
      setVoidError(err instanceof Error ? err.message : 'Gagal membatalkan voucher.')
    } finally {
      setVoidSubmitting(false)
    }
  }

  const handleClaimTx = async (tx: Transaction) => {
    if (!isFinance || claimingKey) return
    const tenantId = tx.TenantId
    const txDate = tx.DateWib || getWibDateFromIso(tx.At)
    if (!tenantId || !txDate) {
      alert('Data stan atau tanggal transaksi tidak tersedia untuk pencairan.')
      return
    }
    const key = `${tenantId}-${txDate}`
    if (
      !window.confirm(
        `Ajukan pencairan dana stan "${tx.Tenant}" untuk tanggal ${txDate}? Payout akan menunggu konfirmasi tenant.`
      )
    )
      return
    try {
      setClaimingKey(key)
      const res = await api.finance.claimPayout(tenantId, txDate)
      await loadTransactions(page)
      alert(
        `Pengajuan pencairan ${res.receiptNo ? `(${res.receiptNo}) ` : ''}dibuat. Menunggu konfirmasi tenant.`
      )
    } catch (err) {
      alert(err instanceof Error ? err.message : 'Gagal mencairkan dana stan.')
    } finally {
      setClaimingKey(null)
    }
  }

  const colCount = isFinance ? 9 : 10

  return (
    <div className="space-y-6">
      {/* Header Bar */}
      <PageHeader
        periodLabel={`${total} Transaksi`}
        title="Audit Transaksi Voucher"
        subtitle="Riwayat lengkap penukaran voucher makan dosen & staf di seluruh stan kantin UPITRA."
        actions={
          <>
            {isFinance && (
              <button
                type="button"
                onClick={handleExport}
                disabled={exporting}
                className="min-h-[40px] inline-flex items-center gap-2 px-4 py-2 bg-emerald-600 hover:bg-emerald-700 disabled:opacity-60 text-white text-xs font-semibold rounded-xl shadow-card transition-colors cursor-pointer"
              >
                <FileDown className="w-4 h-4" strokeWidth={1.5} />
                <span>{exporting ? 'Mengunduh...' : 'Export Excel'}</span>
              </button>
            )}
            <button
              type="button"
              onClick={() => loadTransactions(page)}
              aria-label="Muat ulang transaksi"
              className="min-w-[40px] min-h-[40px] flex items-center justify-center bg-surface hover:bg-frame-bg text-ink-secondary hover:text-accent-text rounded-xl border border-line transition-colors cursor-pointer"
            >
              <RefreshCw className={`w-4 h-4 ${loading ? 'animate-spin' : ''}`} strokeWidth={1.5} />
            </button>
          </>
        }
      />

      {/* Filter Control Box */}
      <Card padding="sm" className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-3 text-xs">
        <div>
          <label className="block text-[11px] font-semibold uppercase tracking-wider text-ink-secondary mb-1.5">
            Dari Tanggal
          </label>
          <input
            type="date"
            value={dari}
            onChange={(e) => setDari(e.target.value)}
            className="w-full min-h-[40px] bg-subtle border border-line rounded-xl px-3 py-2 text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-accent/20 focus:border-accent"
          />
        </div>

        <div>
          <label className="block text-[11px] font-semibold uppercase tracking-wider text-ink-secondary mb-1.5">
            Sampai Tanggal
          </label>
          <input
            type="date"
            value={sampai}
            onChange={(e) => setSampai(e.target.value)}
            className="w-full min-h-[40px] bg-subtle border border-line rounded-xl px-3 py-2 text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-accent/20 focus:border-accent"
          />
        </div>

        <div>
          <label className="block text-[11px] font-semibold uppercase tracking-wider text-ink-secondary mb-1.5">
            Stan Kantin
          </label>
          <select
            value={selectedTenant}
            onChange={(e) => setSelectedTenant(Number(e.target.value))}
            className="w-full min-h-[40px] bg-subtle border border-line rounded-xl px-3 py-2 text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-accent/20 focus:border-accent"
          >
            <option value={0}>Semua Stan Kantin</option>
            {tenants.map((t) => (
              <option key={t.ID} value={t.ID}>
                {t.Name}
              </option>
            ))}
          </select>
        </div>

        <div>
          <label className="block text-[11px] font-semibold uppercase tracking-wider text-ink-secondary mb-1.5">
            Unit / Fakultas
          </label>
          <select
            value={selectedUnit}
            onChange={(e) => setSelectedUnit(e.target.value)}
            className="w-full min-h-[40px] bg-subtle border border-line rounded-xl px-3 py-2 text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-accent/20 focus:border-accent"
          >
            <option value="">Semua Unit / Fakultas</option>
            {units.map((u) => (
              <option key={u} value={u}>
                {u}
              </option>
            ))}
          </select>
        </div>

        <div>
          <label className="block text-[11px] font-semibold uppercase tracking-wider text-ink-secondary mb-1.5">
            Status Voucher
          </label>
          <select
            value={statusFilter}
            onChange={(e) => setStatusFilter(e.target.value)}
            className="w-full min-h-[40px] bg-subtle border border-line rounded-xl px-3 py-2 text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-accent/20 focus:border-accent"
          >
            <option value="">Semua Status</option>
            <option value="used">Terpakai</option>
            <option value="void">Dibatalkan</option>
          </select>
        </div>

        <div>
          <label className="block text-[11px] font-semibold uppercase tracking-wider text-ink-secondary mb-1.5">
            Status Pencairan
          </label>
          <select
            value={payoutFilter}
            onChange={(e) => setPayoutFilter(e.target.value)}
            className="w-full min-h-[40px] bg-subtle border border-line rounded-xl px-3 py-2 text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-accent/20 focus:border-accent"
          >
            <option value="">Semua Pencairan</option>
            <option value="unpaid">Belum diambil</option>
            <option value="pending">Menunggu konfirmasi</option>
            <option value="paid">Dicairkan</option>
          </select>
        </div>

        <div className="sm:col-span-2">
          <label className="block text-[11px] font-semibold uppercase tracking-wider text-ink-secondary mb-1.5">
            Cari Nama Penerima
          </label>
          <input
            type="search"
            value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)}
            placeholder="Ketik nama dosen / staf..."
            className="w-full min-h-[40px] bg-subtle border border-line rounded-xl px-3 py-2 text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-accent/20 focus:border-accent"
          />
        </div>
      </Card>

      {/* Summary Strip */}
      <Card padding="sm" className="space-y-3 text-xs">
        <div className="grid grid-cols-2 sm:grid-cols-4 gap-3">
          <div className="bg-subtle rounded-xl px-4 py-3">
            <div className="text-[10px] font-semibold uppercase tracking-wider text-ink-muted">
              Total Transaksi
            </div>
            <div className="text-lg font-bold text-ink tabular-nums">
              {summary?.total ?? total}
            </div>
          </div>
          <div className="bg-subtle rounded-xl px-4 py-3">
            <div className="text-[10px] font-semibold uppercase tracking-wider text-ink-muted">
              Total Nominal Terpakai
            </div>
            <div className="text-lg font-bold text-emerald-700 font-mono tabular-nums">
              {formatRupiah(summary?.totalAmount ?? 0)}
            </div>
          </div>
          <div className="bg-subtle rounded-xl px-4 py-3">
            <div className="text-[10px] font-semibold uppercase tracking-wider text-ink-muted">
              Voucher Dibatalkan
            </div>
            <div className="text-lg font-bold text-rose-700 tabular-nums">
              {summary?.voidCount ?? 0}
            </div>
          </div>
          <div className="bg-subtle rounded-xl px-4 py-3">
            <div className="text-[10px] font-semibold uppercase tracking-wider text-ink-muted">
              Jumlah Stan Terlibat
            </div>
            <div className="text-lg font-bold text-ink tabular-nums">
              {summary?.perTenant?.length ?? 0}
            </div>
          </div>
        </div>
        {summary?.perTenant && summary.perTenant.length > 0 && (
          <div className="flex flex-wrap gap-2">
            {summary.perTenant.map((t) => (
              <span
                key={t.id}
                className="inline-flex items-center gap-1.5 rounded-full bg-surface border border-line px-3 py-1 text-[11px] text-ink-secondary"
              >
                <span className="font-semibold text-ink">{t.name}</span>
                <span className="tabular-nums">{t.count} trx</span>
                <span className="font-mono text-emerald-700 tabular-nums">
                  {formatRupiah(t.amount)}
                </span>
                {t.voidCount > 0 && (
                  <span className="text-rose-700">{t.voidCount} batal</span>
                )}
              </span>
            ))}
          </div>
        )}
      </Card>

      {/* Transactions Table */}
      <Card padding="none" className="overflow-hidden">
        <div className="overflow-x-auto">
          <table className="w-full text-left border-collapse text-xs">
            <thead>
              <tr className="bg-subtle border-b border-line text-ink-secondary font-semibold uppercase tracking-wider text-[11px]">
                <th className="py-3.5 px-4">Waktu (WIB)</th>
                <th className="py-3.5 px-4">Penerima (Dosen / Staf)</th>
                <th className="py-3.5 px-4">Unit / Fakultas</th>
                <th className="py-3.5 px-4">Stan Kantin</th>
                <th className="py-3.5 px-4">Perangkat Kasir</th>
                <th className="py-3.5 px-4">Status</th>
                <th className="py-3.5 px-4">Menu Pesanan</th>
                <th className="py-3.5 px-4 text-right">Nominal Voucher</th>
                <th className="py-3.5 px-4">Status Pencairan</th>
                {!isFinance && <th className="py-3.5 px-4 text-right">Aksi</th>}
              </tr>
            </thead>
            <tbody className="divide-y divide-line">
              {loading ? (
                <tr>
                  <td colSpan={colCount} className="py-12 text-center text-ink-secondary">
                    <div className="inline-block w-6 h-6 border-2 border-accent border-t-transparent rounded-full animate-spin mb-2"></div>
                    <p>Memuat riwayat transaksi...</p>
                  </td>
                </tr>
              ) : transactions.length === 0 ? (
                <tr>
                  <td colSpan={colCount} className="py-12 text-center text-ink-secondary">
                    <ReceiptText className="w-8 h-8 mx-auto text-muted/50 mb-2" strokeWidth={1.5} />
                    <p className="font-semibold text-ink">
                      Tidak ada transaksi ditemukan pada rentang ini.
                    </p>
                  </td>
                </tr>
              ) : (
                transactions.map((tx, idx) => {
                  const timeWib = tx.TimeWib || formatWibTime(tx.At)
                  const payoutState = tx.PayoutStatus || 'unpaid'
                  return (
                    <tr
                      key={tx.ID ?? idx}
                      className={`hover:bg-accent-soft/50 transition-colors ${
                        idx % 2 === 1 ? 'bg-frame-bg/45' : 'bg-surface'
                      }`}
                    >
                      <td className="py-3.5 px-4 font-mono text-ink-secondary whitespace-nowrap">
                        <div className="text-ink font-medium">
                          {tx.DateWib
                            ? formatWibDate(`${tx.DateWib}T12:00:00+07:00`)
                            : formatWibDate(tx.At)}
                        </div>
                        <div className="text-[11px] text-ink-muted">
                          {timeWib === '-' ? '-' : `${timeWib} WIB`}
                        </div>
                      </td>

                      <td className="py-3.5 px-4">
                        <div className="font-bold text-ink">{tx.Staff}</div>
                      </td>

                      <td className="py-3.5 px-4 text-ink-secondary">{tx.Unit || '-'}</td>

                      <td className="py-3.5 px-4">
                        <StatusPill label={tx.Tenant} variant="blue" icon={Store} />
                      </td>

                      <td className="py-3.5 px-4 text-ink-secondary">
                        {tx.Device || '-'}
                      </td>

                      <td className="py-3.5 px-4">
                        {tx.Voided ? (
                          <div className="flex flex-col gap-1 items-start">
                            <StatusPill label="Dibatalkan" variant="bad" icon={XCircle} />
                            {tx.VoidReason && (
                              <span className="text-[10px] text-bad-text max-w-[200px] whitespace-normal">
                                {tx.VoidReason}
                              </span>
                            )}
                          </div>
                        ) : (
                          <StatusPill label="Terpakai" variant="good" icon={CheckCircle2} />
                        )}
                      </td>

                      <td className="py-3.5 px-4 text-ink-secondary">
                        {tx.Items ? (
                          <span>{tx.Items}</span>
                        ) : (
                          <span className="italic text-ink-muted">-</span>
                        )}
                      </td>

                      <td className="py-3.5 px-4 text-right whitespace-nowrap">
                        {tx.Voided ? (
                          <span className="inline-flex items-center px-2.5 py-0.5 rounded-full bg-bad-soft text-bad-text text-[11px] font-semibold font-mono line-through tabular-nums">
                            {formatRupiah(tx.Amount)}
                          </span>
                        ) : (
                          <span className="font-mono text-good-text font-bold text-sm tabular-nums">
                            {formatRupiah(tx.Amount)}
                          </span>
                        )}
                      </td>

                      <td className="py-3.5 px-4 whitespace-nowrap">
                        {payoutState === 'paid' ? (
                          <div className="flex flex-col gap-1 items-start">
                            <StatusPill label="Dicairkan" variant="good" icon={CheckCircle2} />
                            {tx.ReceiptNo && (
                              <span className="text-[10px] font-mono text-ink-muted">
                                {tx.ReceiptNo}
                              </span>
                            )}
                          </div>
                        ) : payoutState === 'pending' ? (
                          <StatusPill label="Menunggu konfirmasi" variant="cyan" icon={Clock} />
                        ) : (
                          <div className="flex flex-col gap-1.5 items-start">
                            <StatusPill label="Belum diambil" variant="warning" icon={Clock} />
                            {isFinance && !tx.Voided && tx.TenantId && (
                              <button
                                type="button"
                                onClick={() => handleClaimTx(tx)}
                                disabled={claimingKey !== null}
                                className="min-h-[32px] inline-flex items-center px-2.5 py-1 rounded-lg bg-emerald-600 hover:bg-emerald-700 disabled:opacity-50 disabled:cursor-not-allowed text-white text-[11px] font-semibold transition-colors cursor-pointer"
                              >
                                {claimingKey ===
                                `${tx.TenantId}-${tx.DateWib || getWibDateFromIso(tx.At)}`
                                  ? 'Memproses...'
                                  : 'Cairkan Dana'}
                              </button>
                            )}
                          </div>
                        )}
                      </td>

                      {!isFinance && (
                        <td className="py-3.5 px-4 text-right whitespace-nowrap">
                          {canVoid(tx) ? (
                            <button
                              type="button"
                              onClick={() => openVoidModal(tx)}
                              className="min-h-[36px] inline-flex items-center px-3 py-1.5 bg-rose-600 hover:bg-rose-700 text-white text-[11px] font-semibold rounded-lg transition-colors cursor-pointer"
                            >
                              Void
                            </button>
                          ) : (
                            <span className="text-ink-muted">-</span>
                          )}
                        </td>
                      )}
                    </tr>
                  )
                })
              )}
            </tbody>
          </table>
        </div>

        {/* Pagination Bar */}
        {pages > 1 && (
          <div className="px-6 py-3.5 bg-subtle border-t border-line flex items-center justify-between text-xs text-ink-secondary">
            <span>
              Menampilkan total <strong className="text-ink">{total}</strong> transaksi
            </span>
            <div className="flex items-center gap-2">
              <button
                type="button"
                disabled={page <= 1}
                onClick={() => loadTransactions(page - 1)}
                aria-label="Halaman sebelumnya"
                className="min-w-[40px] min-h-[40px] flex items-center justify-center rounded-xl bg-surface border border-line hover:bg-frame-bg disabled:opacity-30 text-ink cursor-pointer disabled:cursor-not-allowed"
              >
                <ChevronLeft className="w-4 h-4" strokeWidth={1.5} />
              </button>
              <span className="font-semibold text-ink px-2">
                Halaman {page} dari {pages}
              </span>
              <button
                type="button"
                disabled={page >= pages}
                onClick={() => loadTransactions(page + 1)}
                aria-label="Halaman berikutnya"
                className="min-w-[40px] min-h-[40px] flex items-center justify-center rounded-xl bg-surface border border-line hover:bg-frame-bg disabled:opacity-30 text-ink cursor-pointer disabled:cursor-not-allowed"
              >
                <ChevronRight className="w-4 h-4" strokeWidth={1.5} />
              </button>
            </div>
          </div>
        )}
      </Card>

      {voidTarget && (
        <div
          className="fixed inset-0 z-50 bg-slate-900/50 flex items-center justify-center p-4"
          role="dialog"
          aria-modal="true"
          aria-label="Void Voucher"
        >
          <div className="w-full max-w-md bg-surface rounded-2xl border border-line shadow-card p-5 space-y-4">
            <div>
              <h2 className="text-sm font-bold text-ink">Void Voucher</h2>
              <p className="text-xs text-ink-secondary mt-1">
                Voucher atas nama <strong className="text-ink">{voidTarget.Staff}</strong> (
                {formatRupiah(voidTarget.Amount)}) akan dibatalkan. Tindakan ini tidak dapat
                dibatalkan.
              </p>
            </div>
            <form onSubmit={handleVoidSubmit} className="space-y-3">
              <div>
                <label className="block text-[11px] font-semibold uppercase tracking-wider text-ink-secondary mb-1.5">
                  Alasan Void
                </label>
                <textarea
                  value={voidReason}
                  onChange={(e) => setVoidReason(e.target.value)}
                  rows={4}
                  maxLength={500}
                  placeholder="Tuliskan alasan void (minimal 5 karakter)..."
                  className="w-full bg-subtle border border-line rounded-xl px-3 py-2.5 text-xs text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-accent/20 focus:border-accent"
                />
                <div className="text-[10px] text-ink-muted mt-1 text-right">
                  {voidReason.trim().length}/500
                </div>
              </div>
              {voidError && (
                <div className="bg-rose-50 border border-rose-200 text-rose-700 text-[11px] p-3 rounded-xl">
                  {voidError}
                </div>
              )}
              <div className="flex items-center justify-end gap-2">
                <button
                  type="button"
                  onClick={closeVoidModal}
                  disabled={voidSubmitting}
                  className="min-h-[40px] px-4 py-2 rounded-xl border border-line bg-surface hover:bg-frame-bg text-ink text-xs font-semibold disabled:opacity-50 cursor-pointer"
                >
                  Batal
                </button>
                <button
                  type="submit"
                  disabled={voidSubmitting}
                  className="min-h-[40px] px-4 py-2 rounded-xl bg-rose-600 hover:bg-rose-700 text-white text-xs font-semibold disabled:opacity-50 cursor-pointer"
                >
                  {voidSubmitting ? 'Memproses...' : 'Konfirmasi Void'}
                </button>
              </div>
            </form>
          </div>
        </div>
      )}
    </div>
  )
}
