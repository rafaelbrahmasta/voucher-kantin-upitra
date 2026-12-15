import React, { useCallback, useEffect, useState } from 'react'
import { RefreshCw, Search, Ticket } from 'lucide-react'
import { api } from '../../services/api'
import { VoucherHistoryItem } from '../../types'
import { Card, Badge, BadgeTone, PageHeader } from '../../components/ui'

const statusMeta: Record<string, { label: string; tone: BadgeTone }> = {
  issued: { label: 'Terbit', tone: 'emerald' },
  used: { label: 'Terpakai', tone: 'emerald' },
  void: { label: 'Dibatalkan', tone: 'rose' },
  expired: { label: 'Kedaluwarsa', tone: 'rose' },
}

export default function AdminVoucherPage() {
  const [vouchers, setVouchers] = useState<VoucherHistoryItem[]>([])
  const [loading, setLoading] = useState(true)
  const [search, setSearch] = useState('')
  const [status, setStatus] = useState('')
  const [tanggal, setTanggal] = useState('')

  const loadVouchers = useCallback(async () => {
    try {
      setLoading(true)
      const data = await api.admin.getVouchers({
        status: status || undefined,
        q: search.trim() || undefined,
        tanggal: tanggal || undefined,
      })
      setVouchers(Array.isArray(data) ? data : [])
    } catch (err) {
      console.error('Gagal memuat riwayat voucher', err)
      setVouchers([])
    } finally {
      setLoading(false)
    }
  }, [search, status, tanggal])

  useEffect(() => {
    loadVouchers()
  }, [loadVouchers])

  const formatRupiah = (val: number) =>
    new Intl.NumberFormat('id-ID', {
      style: 'currency',
      currency: 'IDR',
      maximumFractionDigits: 0,
    }).format(val)

  const formatTanggal = (val: string) => {
    const d = new Date(val)
    if (Number.isNaN(d.getTime())) return val
    return d.toLocaleDateString('id-ID', {
      day: 'numeric',
      month: 'short',
      year: 'numeric',
    })
  }

  return (
    <div className="space-y-6">
      <PageHeader
        periodLabel={`${vouchers.length} Voucher`}
        title="Riwayat Voucher"
        subtitle="Daftar voucher makan dosen & staf yang telah diterbitkan beserta status penggunaannya."
        actions={
          <button
            type="button"
            onClick={loadVouchers}
            aria-label="Muat ulang riwayat voucher"
            className="min-w-[40px] min-h-[40px] flex items-center justify-center bg-surface hover:bg-slate-50 text-ink-secondary hover:text-brand-blue rounded-xl border border-line transition-colors cursor-pointer"
          >
            <RefreshCw className={`w-4 h-4 ${loading ? 'animate-spin' : ''}`} strokeWidth={1.5} />
          </button>
        }
      />

      <Card padding="sm" className="grid grid-cols-1 sm:grid-cols-3 gap-3 text-xs">
        <div>
          <label className="block text-[11px] font-semibold uppercase tracking-wider text-ink-secondary mb-1.5">
            Cari Penerima
          </label>
          <div className="relative">
            <Search className="w-4 h-4 text-ink-muted absolute left-3 top-1/2 -translate-y-1/2" strokeWidth={1.5} />
            <input
              type="text"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="Nama staf..."
              className="w-full min-h-[40px] bg-subtle border border-line rounded-xl pl-9 pr-3 py-2 text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
            />
          </div>
        </div>

        <div>
          <label className="block text-[11px] font-semibold uppercase tracking-wider text-ink-secondary mb-1.5">
            Status
          </label>
          <select
            value={status}
            onChange={(e) => setStatus(e.target.value)}
            className="w-full min-h-[40px] bg-subtle border border-line rounded-xl px-3 py-2 text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
          >
            <option value="">Semua Status</option>
            <option value="issued">Terbit</option>
            <option value="used">Terpakai</option>
            <option value="void">Dibatalkan</option>
            <option value="expired">Kedaluwarsa</option>
          </select>
        </div>

        <div>
          <label className="block text-[11px] font-semibold uppercase tracking-wider text-ink-secondary mb-1.5">
            Tanggal Voucher
          </label>
          <input
            type="date"
            value={tanggal}
            onChange={(e) => setTanggal(e.target.value)}
            className="w-full min-h-[40px] bg-subtle border border-line rounded-xl px-3 py-2 text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
          />
        </div>
      </Card>

      <Card padding="none" className="overflow-hidden">
        <div className="overflow-x-auto">
          <table className="w-full text-left border-collapse text-xs">
            <thead>
              <tr className="bg-subtle border-b border-line text-ink-secondary font-semibold uppercase tracking-wider text-[11px]">
                <th className="py-3.5 px-4">ID Voucher</th>
                <th className="py-3.5 px-4">Penerima (Dosen / Staf)</th>
                <th className="py-3.5 px-4">Tanggal Terbit</th>
                <th className="py-3.5 px-4 text-right">Nominal</th>
                <th className="py-3.5 px-4">Status</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-slate-100">
              {loading ? (
                <tr>
                  <td colSpan={5} className="py-12 text-center text-ink-secondary">
                    <div className="inline-block w-6 h-6 border-2 border-brand-blue border-t-transparent rounded-full animate-spin mb-2"></div>
                    <p>Memuat riwayat voucher...</p>
                  </td>
                </tr>
              ) : vouchers.length === 0 ? (
                <tr>
                  <td colSpan={5} className="py-12 text-center text-ink-secondary">
                    <Ticket className="w-8 h-8 mx-auto text-slate-300 mb-2" strokeWidth={1.5} />
                    <p className="font-semibold text-ink">Belum ada voucher ditemukan.</p>
                  </td>
                </tr>
              ) : (
                vouchers.map((v) => {
                  const meta = statusMeta[v.status] || { label: v.status, tone: 'slate' as BadgeTone }
                  return (
                    <tr key={v.id} className="hover:bg-subtle/80 transition-colors">
                      <td className="py-3.5 px-4 font-mono font-semibold text-ink-secondary whitespace-nowrap">
                        #{v.id}
                      </td>
                      <td className="py-3.5 px-4">
                        <div className="font-bold text-ink">{v.staff_name}</div>
                      </td>
                      <td className="py-3.5 px-4 text-ink-secondary whitespace-nowrap">
                        {formatTanggal(v.created_at)}
                      </td>
                      <td className="py-3.5 px-4 text-right whitespace-nowrap">
                        <span className="font-mono text-emerald-700 font-bold text-sm tabular-nums">
                          {formatRupiah(v.amount)}
                        </span>
                      </td>
                      <td className="py-3.5 px-4">
                        <Badge tone={meta.tone} dot>
                          {meta.label}
                        </Badge>
                      </td>
                    </tr>
                  )
                })
              )}
            </tbody>
          </table>
        </div>
      </Card>
    </div>
  )
}
