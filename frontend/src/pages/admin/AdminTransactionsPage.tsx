import React, { useEffect, useState } from 'react'
import {
  ReceiptText,
  RefreshCw,
  ChevronLeft,
  ChevronRight,
  FileDown,
} from 'lucide-react'
import { useLocation } from 'react-router-dom'
import { api } from '../../services/api'
import { handleUnauthorizedResponse } from '../../services/authSession'
import { Transaction } from '../../types'
import { Card, Badge, PageHeader } from '../../components/ui'

export default function AdminTransactionsPage() {
  const [transactions, setTransactions] = useState<Transaction[]>([])
  const [loading, setLoading] = useState(true)
  const [total, setTotal] = useState(0)
  const [page, setPage] = useState(1)
  const [pages, setPages] = useState(1)
  const [exporting, setExporting] = useState(false)

  // Filter options
  const [units, setUnits] = useState<string[]>([])
  const [tenants, setTenants] = useState<Array<{ ID: number; Name: string }>>([])

  const todayStr = () => new Date().toISOString().split('T')[0]
  const [dari, setDari] = useState(todayStr)
  const [sampai, setSampai] = useState(todayStr)
  const [selectedTenant, setSelectedTenant] = useState<number>(0)
  const [selectedUnit, setSelectedUnit] = useState<string>('')

  // Deteksi apakah diakses dari /finance (untuk tampilkan tombol export)
  const location = useLocation()
  const isFinance = location.pathname.startsWith('/finance')

  useEffect(() => {
    loadTransactions(1)
  }, [dari, sampai, selectedTenant, selectedUnit])

  const loadTransactions = async (pageTarget = 1) => {
    try {
      setLoading(true)
      const getter = isFinance ? api.finance.getTransactions : api.admin.getTransactions
      const res = await getter({
        dari,
        sampai,
        tenant: selectedTenant || undefined,
        unit: selectedUnit || undefined,
        halaman: pageTarget,
      })
      setTransactions(res.transactions || [])
      setTotal(res.total || 0)
      setPage(res.page || 1)
      setPages(res.pages || 1)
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
              className="min-w-[40px] min-h-[40px] flex items-center justify-center bg-surface hover:bg-slate-50 text-ink-secondary hover:text-brand-blue rounded-xl border border-line transition-colors cursor-pointer"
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
            className="w-full min-h-[40px] bg-subtle border border-line rounded-xl px-3 py-2 text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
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
            className="w-full min-h-[40px] bg-subtle border border-line rounded-xl px-3 py-2 text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
          />
        </div>

        <div>
          <label className="block text-[11px] font-semibold uppercase tracking-wider text-ink-secondary mb-1.5">
            Stan Kantin
          </label>
          <select
            value={selectedTenant}
            onChange={(e) => setSelectedTenant(Number(e.target.value))}
            className="w-full min-h-[40px] bg-subtle border border-line rounded-xl px-3 py-2 text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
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
            className="w-full min-h-[40px] bg-subtle border border-line rounded-xl px-3 py-2 text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
          >
            <option value="">Semua Unit / Fakultas</option>
            {units.map((u) => (
              <option key={u} value={u}>
                {u}
              </option>
            ))}
          </select>
        </div>
      </Card>

      {/* Transactions Table */}
      <Card padding="none" className="overflow-hidden">
        <div className="overflow-x-auto">
          <table className="w-full text-left border-collapse text-xs">
            <thead>
              <tr className="bg-subtle border-b border-line text-ink-secondary font-semibold uppercase tracking-wider text-[11px]">
                <th className="py-3.5 px-4">Waktu</th>
                <th className="py-3.5 px-4">Penerima (Dosen / Staf)</th>
                <th className="py-3.5 px-4">Stan Kantin</th>
                <th className="py-3.5 px-4">Menu Pesanan</th>
                <th className="py-3.5 px-4 text-right">Nominal Voucher</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-slate-100">
              {loading ? (
                <tr>
                  <td colSpan={5} className="py-12 text-center text-ink-secondary">
                    <div className="inline-block w-6 h-6 border-2 border-brand-blue border-t-transparent rounded-full animate-spin mb-2"></div>
                    <p>Memuat riwayat transaksi...</p>
                  </td>
                </tr>
              ) : transactions.length === 0 ? (
                <tr>
                  <td colSpan={5} className="py-12 text-center text-ink-secondary">
                    <ReceiptText className="w-8 h-8 mx-auto text-slate-300 mb-2" strokeWidth={1.5} />
                    <p className="font-semibold text-ink">
                      Tidak ada transaksi ditemukan pada rentang ini.
                    </p>
                  </td>
                </tr>
              ) : (
                transactions.map((tx, idx) => (
                  <tr key={idx} className="hover:bg-subtle/80 transition-colors">
                    <td className="py-3.5 px-4 font-mono text-ink-secondary whitespace-nowrap">
                      <div className="text-ink font-medium">
                        {new Date(tx.At).toLocaleDateString('id-ID', {
                          day: 'numeric',
                          month: 'short',
                          year: 'numeric',
                        })}
                      </div>
                      <div className="text-[11px] text-ink-muted">
                        {new Date(tx.At).toLocaleTimeString('id-ID', {
                          hour: '2-digit',
                          minute: '2-digit',
                        })}{' '}
                        WIB
                      </div>
                    </td>

                    <td className="py-3.5 px-4">
                      <div className="font-bold text-ink">{tx.Staff}</div>
                      <div className="text-[11px] text-ink-secondary">{tx.Unit}</div>
                    </td>

                    <td className="py-3.5 px-4">
                      <Badge tone="blue">{tx.Tenant}</Badge>
                    </td>

                    <td className="py-3.5 px-4 text-ink-secondary">
                      {tx.Items ? (
                        <span>{tx.Items}</span>
                      ) : (
                        <span className="italic text-ink-muted">Klaim voucher makan harian</span>
                      )}
                    </td>

                    <td className="py-3.5 px-4 text-right whitespace-nowrap">
                      {tx.Voided ? (
                        <Badge tone="rose" className="line-through font-mono">
                          {formatRupiah(tx.Amount)} (Batal)
                        </Badge>
                      ) : (
                        <span className="font-mono text-emerald-700 font-bold text-sm tabular-nums">
                          {formatRupiah(tx.Amount)}
                        </span>
                      )}
                    </td>
                  </tr>
                ))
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
                className="min-w-[40px] min-h-[40px] flex items-center justify-center rounded-xl bg-surface border border-line hover:bg-slate-50 disabled:opacity-30 text-ink cursor-pointer disabled:cursor-not-allowed"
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
                className="min-w-[40px] min-h-[40px] flex items-center justify-center rounded-xl bg-surface border border-line hover:bg-slate-50 disabled:opacity-30 text-ink cursor-pointer disabled:cursor-not-allowed"
              >
                <ChevronRight className="w-4 h-4" strokeWidth={1.5} />
              </button>
            </div>
          </div>
        )}
      </Card>
    </div>
  )
}
