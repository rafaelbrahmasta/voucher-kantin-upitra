import React, { useCallback, useEffect, useMemo, useState } from 'react'
import {
  RefreshCw,
  Search,
  Ticket,
  Eye,
  X,
  Copy,
  Check,
  Printer,
  AlertTriangle,
  Loader2,
  Mail,
} from 'lucide-react'
import { QRCodeSVG } from 'qrcode.react'
import { api } from '../../services/api'
import { RevealedVoucherQr, VoucherHistoryItem } from '../../types'
import { Card, Badge, BadgeTone, PageHeader } from '../../components/ui'

const PAGE_SIZE = 10

const statusMeta: Record<string, { label: string; tone: BadgeTone }> = {
  issued: { label: 'Belum Dipakai', tone: 'emerald' },
  used: { label: 'Terpakai', tone: 'blue' },
  void: { label: 'Void', tone: 'rose' },
  expired: { label: 'Expired', tone: 'slate' },
}

const STATUS_PILLS: Array<{ value: string; label: string }> = [
  { value: '', label: 'Semua' },
  { value: 'issued', label: 'Belum Dipakai' },
  { value: 'used', label: 'Terpakai' },
  { value: 'void', label: 'Void' },
  { value: 'expired', label: 'Expired' },
]

export default function AdminVoucherPage() {
  const [vouchers, setVouchers] = useState<VoucherHistoryItem[]>([])
  const [loading, setLoading] = useState(true)
  const [search, setSearch] = useState('')
  const [status, setStatus] = useState('')
  const [tanggal, setTanggal] = useState('')
  const [page, setPage] = useState(1)

  // Modal Reveal QR
  const [qrModalOpen, setQrModalOpen] = useState(false)
  const [qrLoading, setQrLoading] = useState(false)
  const [qrError, setQrError] = useState('')
  const [revealed, setRevealed] = useState<RevealedVoucherQr | null>(null)
  const [selectedVoucher, setSelectedVoucher] = useState<VoucherHistoryItem | null>(null)
  const [copied, setCopied] = useState(false)

  const loadVouchers = useCallback(async () => {
    try {
      setLoading(true)
      const data = await api.admin.getVouchers({
        tanggal: tanggal || undefined,
      })
      setVouchers(Array.isArray(data) ? data : [])
    } catch (err) {
      console.error('Gagal memuat riwayat voucher', err)
      setVouchers([])
    } finally {
      setLoading(false)
    }
  }, [tanggal])

  useEffect(() => {
    loadVouchers()
  }, [loadVouchers])

  // Reset ke halaman 1 setiap kali filter/pencarian/tanggal berubah
  useEffect(() => {
    setPage(1)
  }, [search, status, tanggal])

  const statusCounts = useMemo(() => {
    const counts: Record<string, number> = {
      '': vouchers.length,
      issued: 0,
      used: 0,
      void: 0,
      expired: 0,
    }
    for (const v of vouchers) {
      if (counts[v.status] !== undefined) {
        counts[v.status] += 1
      }
    }
    return counts
  }, [vouchers])

  const filteredVouchers = useMemo(() => {
    const q = search.trim().toLowerCase()
    return vouchers.filter((v) => {
      if (status && v.status !== status) return false
      if (!q) return true
      const extra = v as VoucherHistoryItem & { unit?: string; short_code?: string }
      const hay = [
        v.staff_name || '',
        extra.unit || '',
        extra.short_code || '',
        String(v.id),
        `#${v.id}`,
      ]
        .join(' ')
        .toLowerCase()
      return hay.includes(q)
    })
  }, [vouchers, status, search])

  const totalFiltered = filteredVouchers.length
  const totalPages = Math.max(1, Math.ceil(totalFiltered / PAGE_SIZE))
  const safePage = Math.min(page, totalPages)
  const startIdx = (safePage - 1) * PAGE_SIZE
  const paginatedVouchers = filteredVouchers.slice(startIdx, startIdx + PAGE_SIZE)
  const showFrom = totalFiltered === 0 ? 0 : startIdx + 1
  const showTo = Math.min(startIdx + PAGE_SIZE, totalFiltered)

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') closeQrModal()
    }
    if (qrModalOpen) window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [qrModalOpen])

  const openRevealModal = async (v: VoucherHistoryItem) => {
    setSelectedVoucher(v)
    setRevealed(null)
    setQrError('')
    setCopied(false)
    setQrModalOpen(true)
    setQrLoading(true)
    try {
      const res = await api.admin.revealVoucherQr(v.id)
      setRevealed(res)
      void loadVouchers()
    } catch (err: any) {
      setQrError(err?.message || 'Gagal membuat ulang QR voucher.')
    } finally {
      setQrLoading(false)
    }
  }

  const closeQrModal = () => {
    setQrModalOpen(false)
    setRevealed(null)
    setQrError('')
    setSelectedVoucher(null)
    setCopied(false)
  }

  const handleCopyCode = async (code: string) => {
    try {
      await navigator.clipboard.writeText(code)
      setCopied(true)
      setTimeout(() => setCopied(false), 2000)
    } catch {
      setCopied(false)
    }
  }

  const formatRupiah = (val: number) =>
    new Intl.NumberFormat('id-ID', {
      style: 'currency',
      currency: 'IDR',
      maximumFractionDigits: 0,
    }).format(val)

  const formatTanggal = (val: string) => {
    if (/^\d{4}-\d{2}-\d{2}$/.test(val)) {
      const [y, m, d] = val.split('-').map(Number)
      return new Date(Date.UTC(y, m - 1, d, 12, 0, 0)).toLocaleDateString('id-ID', {
        day: 'numeric',
        month: 'short',
        year: 'numeric',
        timeZone: 'Asia/Jakarta',
      })
    }
    const dt = new Date(val)
    if (Number.isNaN(dt.getTime())) return val
    return dt.toLocaleDateString('id-ID', {
      day: 'numeric',
      month: 'short',
      year: 'numeric',
      timeZone: 'Asia/Jakarta',
    })
  }

  return (
    <div className="space-y-6">
      <PageHeader
        periodLabel={`${vouchers.length} Voucher`}
        title="Riwayat Voucher"
        subtitle="Daftar voucher makan dosen & staf beserta status penggunaannya dan penerbitan ulang QR aman."
        actions={
          <button
            type="button"
            onClick={loadVouchers}
            aria-label="Muat ulang riwayat voucher"
            className="min-w-[40px] min-h-[40px] flex items-center justify-center bg-surface hover:bg-frame-bg text-ink-secondary hover:text-accent-text rounded-xl border border-line transition-colors cursor-pointer"
          >
            <RefreshCw className={`w-4 h-4 ${loading ? 'animate-spin' : ''}`} strokeWidth={1.5} />
          </button>
        }
      />

      <Card padding="sm" className="space-y-3 text-xs">
        <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
          <div className="sm:col-span-2">
            <label className="block text-[11px] font-semibold uppercase tracking-wider text-ink-secondary mb-1.5">
              Cari Penerima / Kode Voucher
            </label>
            <div className="relative">
              <Search
                className="w-4 h-4 text-ink-muted absolute left-3 top-1/2 -translate-y-1/2"
                strokeWidth={1.5}
              />
              <input
                type="text"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder="Cari nama pegawai atau kode voucher..."
                className="w-full min-h-[40px] bg-subtle border border-line rounded-xl pl-9 pr-3 py-2 text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-accent/20 focus:border-accent"
              />
            </div>
          </div>

          <div>
            <label className="block text-[11px] font-semibold uppercase tracking-wider text-ink-secondary mb-1.5">
              Tanggal Voucher
            </label>
            <input
              type="date"
              value={tanggal}
              onChange={(e) => setTanggal(e.target.value)}
              className="w-full min-h-[40px] bg-subtle border border-line rounded-xl px-3 py-2 text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-accent/20 focus:border-accent"
            />
          </div>
        </div>

        {/* Pill Filter Status */}
        <div className="flex flex-wrap items-center gap-2 pt-1">
          {STATUS_PILLS.map((pill) => {
            const active = status === pill.value
            const count = statusCounts[pill.value] ?? 0
            return (
              <button
                key={pill.value || 'all'}
                type="button"
                onClick={() => setStatus(pill.value)}
                className={`px-3 py-1.5 rounded-full border text-xs font-semibold transition-colors cursor-pointer inline-flex items-center gap-1.5 ${
                  active
                    ? 'bg-blue-600 border-blue-600 text-white shadow-sm'
                    : 'bg-white border-gray-200 text-gray-700 hover:bg-blue-50 hover:border-blue-300'
                }`}
              >
                <span>{pill.label}</span>
                <span
                  className={`px-1.5 py-0.5 rounded-full text-[10px] font-bold tabular-nums ${
                    active ? 'bg-white/20 text-white' : 'bg-gray-100 text-gray-600'
                  }`}
                >
                  {count}
                </span>
              </button>
            )
          })}
        </div>
      </Card>

      <Card padding="none" className="overflow-hidden">
        <div className="overflow-x-auto">
          <table className="w-full text-left border-collapse text-xs">
            <thead>
              <tr className="bg-subtle border-b border-line text-ink-secondary font-semibold uppercase tracking-wider text-[11px]">
                <th className="py-3.5 px-4">ID</th>
                <th className="py-3.5 px-4">Penerima</th>
                <th className="py-3.5 px-4">Tanggal</th>
                <th className="py-3.5 px-4 text-right">Nominal</th>
                <th className="py-3.5 px-4">Status</th>
                <th className="py-3.5 px-4 text-right">Aksi</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-line">
              {loading ? (
                <tr>
                  <td colSpan={6} className="py-12 text-center text-ink-secondary">
                    <div className="inline-block w-6 h-6 border-2 border-accent border-t-transparent rounded-full animate-spin mb-2"></div>
                    <p>Memuat riwayat voucher...</p>
                  </td>
                </tr>
              ) : paginatedVouchers.length === 0 ? (
                <tr>
                  <td colSpan={6} className="py-12 text-center text-ink-secondary">
                    <Ticket className="w-8 h-8 mx-auto text-muted/50 mb-2" strokeWidth={1.5} />
                    <p className="font-semibold text-ink">Tidak ada voucher sesuai filter</p>
                    {(search || status || tanggal) && (
                      <button
                        type="button"
                        onClick={() => {
                          setSearch('')
                          setStatus('')
                          setTanggal('')
                        }}
                        className="mt-2 px-3 py-1.5 rounded-lg border border-blue-200 bg-blue-50 text-blue-700 hover:bg-blue-100 text-[11px] font-semibold cursor-pointer"
                      >
                        Reset filter
                      </button>
                    )}
                  </td>
                </tr>
              ) : (
                paginatedVouchers.map((v) => {
                  const meta = statusMeta[v.status] || {
                    label: v.status,
                    tone: 'slate' as BadgeTone,
                  }
                  const canReveal = v.status === 'issued'
                  return (
                    <tr key={v.id} className="hover:bg-subtle/80 transition-colors">
                      <td className="py-3.5 px-4 font-mono font-semibold text-ink-secondary whitespace-nowrap">
                        #{v.id}
                      </td>
                      <td className="py-3.5 px-4">
                        <div className="font-bold text-ink">{v.staff_name}</div>
                        {v.void_reason && (
                          <div className="text-[11px] text-rose-600 mt-0.5 truncate max-w-[220px]">
                            Alasan: {v.void_reason}
                          </div>
                        )}
                      </td>
                      <td className="py-3.5 px-4 text-ink-secondary whitespace-nowrap">
                        {formatTanggal(v.voucher_date || v.created_at)}
                      </td>
                      <td className="py-3.5 px-4 text-right whitespace-nowrap">
                        <span className="font-mono text-emerald-700 font-bold text-sm tabular-nums">
                          {formatRupiah(v.amount)}
                        </span>
                      </td>
                      <td className="py-3.5 px-4 whitespace-nowrap">
                        <Badge tone={meta.tone} dot>
                          {meta.label}
                        </Badge>
                      </td>
                      <td className="py-3.5 px-4 text-right whitespace-nowrap">
                        <button
                          type="button"
                          disabled={!canReveal}
                          title={
                            canReveal
                              ? 'Buat ulang QR baru & kirim ulang email penerima'
                              : 'Voucher sudah dipakai/dibatalkan'
                          }
                          onClick={() => void openRevealModal(v)}
                          className={`min-h-[34px] px-3 rounded-xl text-[11px] font-semibold inline-flex items-center gap-1.5 border transition-colors ${
                            canReveal
                              ? 'bg-surface border-line text-accent-text hover:bg-accent-soft hover:border-accent/40 cursor-pointer'
                              : 'bg-frame-bg border-line text-muted cursor-not-allowed'
                          }`}
                        >
                          <Eye className="w-3.5 h-3.5" strokeWidth={1.75} />
                          <span>Lihat QR</span>
                        </button>
                      </td>
                    </tr>
                  )
                })
              )}
            </tbody>
          </table>
        </div>

        {/* Pagination */}
        {!loading && totalFiltered > 0 && (
          <div className="px-4 py-3 border-t border-line bg-subtle/40 flex flex-wrap items-center justify-between gap-3 text-xs">
            <div className="text-ink-secondary tabular-nums">
              Menampilkan <strong className="text-ink">{showFrom}-{showTo}</strong> dari{' '}
              <strong className="text-ink">{totalFiltered}</strong> voucher
            </div>
            <div className="flex items-center gap-1.5 flex-wrap">
              <button
                type="button"
                disabled={safePage <= 1}
                onClick={() => setPage((p) => Math.max(1, p - 1))}
                className="px-2.5 py-1.5 rounded-lg border border-gray-200 bg-white text-gray-700 hover:bg-blue-50 disabled:opacity-40 disabled:cursor-not-allowed font-semibold cursor-pointer"
              >
                « Prev
              </button>
              {Array.from({ length: totalPages }, (_, idx) => idx + 1)
                .filter((p) => {
                  if (totalPages <= 7) return true
                  return p === 1 || p === totalPages || Math.abs(p - safePage) <= 1
                })
                .map((p, idx, arr) => {
                  const prev = arr[idx - 1]
                  const showEllipsis = prev !== undefined && p - prev > 1
                  return (
                    <React.Fragment key={p}>
                      {showEllipsis && (
                        <span className="px-1 text-gray-400">…</span>
                      )}
                      <button
                        type="button"
                        onClick={() => setPage(p)}
                        className={`min-w-[32px] px-2.5 py-1.5 rounded-lg border font-semibold tabular-nums transition-colors cursor-pointer ${
                          p === safePage
                            ? 'bg-blue-600 border-blue-600 text-white'
                            : 'bg-white border-gray-200 text-gray-700 hover:bg-blue-50'
                        }`}
                      >
                        {p}
                      </button>
                    </React.Fragment>
                  )
                })}
              <button
                type="button"
                disabled={safePage >= totalPages}
                onClick={() => setPage((p) => Math.min(totalPages, p + 1))}
                className="px-2.5 py-1.5 rounded-lg border border-gray-200 bg-white text-gray-700 hover:bg-blue-50 disabled:opacity-40 disabled:cursor-not-allowed font-semibold cursor-pointer"
              >
                Next »
              </button>
            </div>
          </div>
        )}
      </Card>

      {/* Modal Lihat / Regenerasi QR Voucher */}
      {qrModalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-slate-900/55 backdrop-blur-[1px] overflow-y-auto"
          onClick={closeQrModal}
        >
          <style>{`
            @media print {
              body * { visibility: hidden !important; }
              #printable-voucher-qr-card, #printable-voucher-qr-card * { visibility: visible !important; }
              #printable-voucher-qr-card {
                position: fixed !important; left: 50% !important; top: 50% !important;
                transform: translate(-50%, -50%) !important; width: 340px !important;
                border: 2px dashed var(--accent) !important; padding: 18px !important;
                background: white !important; box-shadow: none !important;
              }
            }
          `}</style>
          <div
            className="relative bg-surface rounded-[20px] max-w-md w-full my-auto shadow-2xl border border-line overflow-hidden flex flex-col max-h-[92vh]"
            onClick={(e) => e.stopPropagation()}
          >
            {/* Header */}
            <div className="bg-accent px-5 py-4 text-white flex items-center justify-between gap-3 shrink-0">
              <div className="min-w-0">
                <h3 className="text-sm font-bold truncate">
                  Voucher #{selectedVoucher?.id} - {revealed?.staffName || selectedVoucher?.staff_name}
                </h3>
                <p className="text-[11px] text-white/85 truncate mt-0.5">
                  {revealed?.unit || 'QR Code Voucher Kantin UPITRA'}
                </p>
              </div>
              <button
                type="button"
                onClick={closeQrModal}
                aria-label="Tutup modal QR"
                className="w-8 h-8 rounded-full bg-surface/15 hover:bg-surface/25 flex items-center justify-center shrink-0 cursor-pointer"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            {/* Body */}
            <div className="p-5 overflow-y-auto space-y-4 bg-frame-bg">
              <div className="bg-amber-50 border border-amber-200 rounded-xl px-3.5 py-2.5 flex items-start gap-2.5 text-[11px] text-amber-900 leading-relaxed">
                <AlertTriangle className="w-4 h-4 text-amber-600 shrink-0 mt-0.5" />
                <span>
                  QR lama akan tidak berlaku. Voucher baru dikirim ke email penerima.
                </span>
              </div>

              {qrLoading ? (
                <div className="py-12 text-center text-muted">
                  <Loader2 className="w-7 h-7 animate-spin mx-auto text-accent mb-2" />
                  <p className="text-xs font-medium">
                    Membuat ulang token & QR aman (tanpa menyimpan plaintext di DB)...
                  </p>
                </div>
              ) : qrError ? (
                <div className="bg-rose-50 border border-rose-200 rounded-xl p-4 text-xs text-rose-700 font-medium text-center">
                  {qrError}
                </div>
              ) : revealed ? (
                <div
                  id="printable-voucher-qr-card"
                  className="bg-surface rounded-[16px] border-2 border-dashed border-accent/60 p-5 text-center shadow-xs space-y-4"
                >
                  {/* QR Besar di Tengah */}
                  <div className="flex flex-col items-center gap-2">
                    <div className="bg-surface p-3 rounded-2xl border border-line inline-block">
                      <QRCodeSVG
                        value={revealed.qrPayload}
                        size={200}
                        level="M"
                        includeMargin={false}
                      />
                    </div>
                    <p className="text-[11px] font-medium text-muted">
                      Tunjukkan QR ini ke kamera kasir stan kantin
                    </p>
                  </div>

                  {/* Kode Manual + Tombol Salin */}
                  <div className="bg-emerald-50 border border-emerald-200 rounded-xl p-3">
                    <div className="text-[10px] font-semibold uppercase tracking-wider text-emerald-700 mb-1">
                      Kode Manual
                    </div>
                    <div className="flex items-center justify-center gap-2">
                      <span className="font-mono text-2xl font-extrabold tracking-widest text-emerald-900">
                        {revealed.shortCode}
                      </span>
                      <button
                        type="button"
                        onClick={() => void handleCopyCode(revealed.shortCode)}
                        className="min-h-[34px] px-2.5 rounded-lg bg-surface border border-emerald-300 text-emerald-800 hover:bg-emerald-100 text-[11px] font-semibold inline-flex items-center gap-1 cursor-pointer"
                      >
                        {copied ? <Check className="w-3.5 h-3.5" /> : <Copy className="w-3.5 h-3.5" />}
                        <span>{copied ? 'Disalin' : 'Salin'}</span>
                      </button>
                    </div>
                  </div>

                  {/* Info Voucher */}
                  <div className="grid grid-cols-2 gap-2 text-left text-xs border-t border-line pt-3">
                    <div>
                      <span className="text-[10px] text-muted block">Nominal</span>
                      <span className="font-bold text-ink tabular-nums">
                        {formatRupiah(revealed.amount)}
                      </span>
                    </div>
                    <div>
                      <span className="text-[10px] text-muted block">Tanggal</span>
                      <span className="font-semibold text-ink">
                        {formatTanggal(revealed.voucherDate)}
                      </span>
                    </div>
                    <div>
                      <span className="text-[10px] text-muted block">Jam Berlaku</span>
                      <span className="font-semibold text-ink">{revealed.validHours}</span>
                    </div>
                    <div>
                      <span className="text-[10px] text-muted block">Status</span>
                      <Badge tone="emerald" dot>
                        Terbit
                      </Badge>
                    </div>
                  </div>

                  <div className="text-[11px] text-muted flex items-center justify-center gap-1.5 pt-1 border-t border-line/60">
                    <Mail className="w-3.5 h-3.5 text-accent-text shrink-0" />
                    <span className="truncate">
                      {revealed.emailQueued
                        ? `Email baru masuk antrean ke ${revealed.staffEmail}`
                        : `Email tidak valid/kosong (${revealed.staffEmail || '-'})`}
                    </span>
                  </div>
                </div>
              ) : null}
            </div>

            {/* Footer */}
            <div className="p-4 bg-surface border-t border-line flex items-center gap-2.5 shrink-0">
              <button
                type="button"
                disabled={!revealed}
                onClick={() => window.print()}
                className="flex-1 min-h-[42px] px-3 rounded-[12px] text-xs font-semibold text-accent-text bg-accent-soft hover:bg-accent-soft disabled:opacity-40 inline-flex items-center justify-center gap-1.5 transition-colors cursor-pointer"
              >
                <Printer className="w-4 h-4" />
                <span>Cetak / Print Kartu</span>
              </button>
              <button
                type="button"
                onClick={closeQrModal}
                className="flex-1 min-h-[42px] px-3 rounded-[12px] text-xs font-semibold text-white bg-ink hover:bg-ink/85 transition-colors cursor-pointer"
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
