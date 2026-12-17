import React, { useEffect, useState } from 'react'
import { useOutletContext } from 'react-router-dom'
import {
  HandCoins,
  Calendar,
  CreditCard,
  User,
  CheckCircle2,
  RefreshCw,
  Download,
  Clock,
  Ticket,
  Coins,
} from 'lucide-react'
import { api } from '../../services/api'
import { isSessionUnauthorized } from '../../services/authSession'
import { Card, Badge, StatCard, PageHeader } from '../../components/ui'

// Helper tanggal & jam zona waktu WIB (Asia/Jakarta, UTC+7) (B4)
const getWibDateStr = () => {
  return new Intl.DateTimeFormat('en-CA', {
    timeZone: 'Asia/Jakarta',
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
  }).format(new Date())
}

const getWibHour = () => {
  const hourStr = new Intl.DateTimeFormat('en-US', {
    timeZone: 'Asia/Jakarta',
    hour: 'numeric',
    hour12: false,
  }).format(new Date())
  return parseInt(hourStr, 10)
}

export default function FinancePayoutsPage() {
  const { role } = useOutletContext<{ role?: 'admin' | 'finance' | 'tenant' | '' }>() || {}
  const isAdmin = role === 'admin'
  const [data, setData] = useState<any>(null)
  const [loading, setLoading] = useState(true)
  const [date, setDate] = useState(() => getWibDateStr())
  const [claimingId, setClaimingId] = useState<number | null>(null)
  const [downloadingId, setDownloadingId] = useState<number | null>(null)
  const [successToast, setSuccessToast] = useState('')

  useEffect(() => {
    loadPayouts(date)
  }, [date])

  // Live Auto-Refresh Polling setiap 5 detik khusus hari ini
  useEffect(() => {
    const isToday = date === getWibDateStr()
    if (!isToday) return

    const interval = setInterval(() => {
      if (isSessionUnauthorized()) {
        clearInterval(interval)
        return
      }
      loadPayouts(date, true)
    }, 5000)

    return () => clearInterval(interval)
  }, [date])

  const loadPayouts = async (selectedDate: string, silent = false) => {
    try {
      if (!silent) setLoading(true)
      const res = await api.finance.getPayouts(selectedDate)
      setData(res)
    } catch (err) {
      console.error('Failed to load payouts', err)
    } finally {
      if (!silent) setLoading(false)
    }
  }

  const formatRupiah = (val: number) => {
    return new Intl.NumberFormat('id-ID', {
      style: 'currency',
      currency: 'IDR',
      maximumFractionDigits: 0,
    }).format(val || 0)
  }

  const handleMarkTransferred = async (id: number, name: string, amount: number) => {
    if (claimingId !== null) return
    if (!window.confirm(`Buat pengajuan pencairan kas sebesar ${formatRupiah(amount)} untuk "${name}"?`))
      return

    try {
      setClaimingId(id)
      const res = await api.finance.claimPayout(id, date)
      await loadPayouts(date, true)
      setSuccessToast(
        `Pengajuan pencairan ${res.receiptNo ? `(${res.receiptNo}) ` : ''}untuk ${name} dibuat — menunggu konfirmasi tenant`
      )
      setTimeout(() => setSuccessToast(''), 4000)
    } catch (err: any) {
      alert(err.message || 'Gagal menyimpan pencairan kas ke database')
      await loadPayouts(date, true)
    } finally {
      setClaimingId(null)
    }
  }

  const handleDownloadReceipt = async (payoutId: number, receiptNo?: string | null) => {
    if (!payoutId) {
      alert('Kuitansi belum tersedia karena data payout tidak ditemukan.')
      return
    }
    try {
      setDownloadingId(payoutId)
      const blob = await api.finance.downloadPayoutReceipt(payoutId)
      const url = URL.createObjectURL(blob)
      const link = document.createElement('a')
      link.href = url
      link.download = receiptNo
        ? `kuitansi-${receiptNo}.pdf`
        : `kuitansi-payout-${payoutId}.pdf`
      document.body.appendChild(link)
      link.click()
      link.remove()
      URL.revokeObjectURL(url)
    } catch (err: any) {
      alert(err?.message || 'Gagal mengunduh kuitansi PDF. Silakan coba lagi.')
    } finally {
      setDownloadingId(null)
    }
  }

  const todayStr = getWibDateStr()
  const isTodayBeforeClosing = date === todayStr && getWibHour() < 16

  return (
    <div className="space-y-6">
      {/* Toast Notification */}
      {successToast && (
        <div className="fixed top-20 right-6 z-50 bg-emerald-600 text-white px-4 py-3 rounded-xl shadow-lg flex items-center gap-2.5">
          <CheckCircle2 className="w-5 h-5" strokeWidth={1.5} />
          <span className="text-xs font-semibold">{successToast}</span>
        </div>
      )}

      {/* Info Pemisahan Tugas: Admin hanya dapat melihat laporan */}
      {isAdmin && (
        <div className="bg-slate-50 border border-line text-ink-secondary px-4 py-3.5 rounded-2xl text-xs shadow-card">
          <span className="font-semibold text-ink">Hanya Biro Keuangan yang dapat mencairkan</span>
        </div>
      )}

      {/* Warning Banner: Cut-off Waktu Pencairan Jam 16:00 */}
      {isTodayBeforeClosing && (
        <div className="bg-amber-50 border border-amber-200 text-amber-900 px-4 py-3.5 rounded-2xl flex items-start gap-3 text-xs shadow-card">
          <Clock className="w-5 h-5 text-amber-600 shrink-0 mt-0.5" strokeWidth={1.5} />
          <div>
            <span className="font-bold text-amber-950">Pencairan Hari Ini Dibuka Pukul 16:00 WIB</span>
            <p className="text-xs text-amber-800 mt-0.5 leading-relaxed">
              Untuk mencegah voucher kasir tertinggal sebelum operasional makan siang berakhir, pencairan kas transaksi hari ini diproses setelah pukul 16:00 WIB. Tanggal sebelumnya dapat dicairkan kapan saja.
            </p>
          </div>
        </div>
      )}

      {/* Header Bar */}
      <PageHeader
        periodLabel={data?.dateLabel || date}
        title="Rekap Pencairan Kas Stan Kantin"
        subtitle="Validasi klaim voucher makan harian untuk pencairan dana subsidi ke rekening bank mitra kantin UPITRA."
        actions={
          <>
            <div className="min-h-[40px] flex items-center gap-2 bg-subtle border border-line px-3 py-2 rounded-xl">
              <Calendar className="w-4 h-4 text-brand-blue shrink-0" strokeWidth={1.5} />
              <input
                type="date"
                value={date}
                onChange={(e) => setDate(e.target.value)}
                aria-label="Pilih tanggal pencairan"
                className="bg-transparent text-xs text-ink font-semibold focus:outline-none cursor-pointer"
              />
            </div>

            <button
              type="button"
              onClick={() => loadPayouts(date)}
              aria-label="Muat ulang rekap pencairan"
              className="min-w-[40px] min-h-[40px] flex items-center justify-center bg-surface hover:bg-slate-50 text-ink-secondary hover:text-brand-blue rounded-xl border border-line transition-colors cursor-pointer"
            >
              <RefreshCw className={`w-4 h-4 ${loading ? 'animate-spin' : ''}`} strokeWidth={1.5} />
            </button>
          </>
        }
      />

      {/* Summary KPI Cards */}
      <div className="grid grid-cols-1 sm:grid-cols-3 gap-4">
        <StatCard
          highlighted
          label="Total Voucher Diklaim"
          value={data?.totalCount || 0}
          unit="lembar"
          icon={Ticket}
          iconTone="blue"
          footerText="Voucher tervalidasi kasir"
        />

        <StatCard
          label="Total Dana Subsidi"
          value={formatRupiah(data?.totalAmount || 0)}
          icon={Coins}
          iconTone="amber"
          valueClassName="text-amber-700 font-mono text-2xl sm:text-[26px]"
          footerText="Nominal transfer ke mitra"
        />

        <StatCard
          label="Tanggal Operasional"
          value={data?.dateLabel || date}
          icon={Calendar}
          iconTone="emerald"
          valueClassName="text-ink text-xl sm:text-2xl"
          footerText={isTodayBeforeClosing ? 'Cut-off pukul 16:00 WIB' : 'Siap dicairkan'}
        />
      </div>

      {/* Payouts Table */}
      <Card padding="none" className="overflow-hidden">
        <div className="overflow-x-auto">
          <table className="w-full text-left border-collapse text-xs">
            <thead>
              <tr className="bg-subtle border-b border-line text-ink-secondary font-semibold uppercase tracking-wider text-[11px]">
                <th className="py-3.5 px-4">Stan & Lokasi</th>
                <th className="py-3.5 px-4">Pemilik Stan</th>
                <th className="py-3.5 px-4">Rekening Tujuan Pencairan</th>
                <th className="py-3.5 px-4 text-center">Voucher Sah</th>
                <th className="py-3.5 px-4 text-right">Nominal Pencairan</th>
                <th className="py-3.5 px-4 text-right">Status Kas</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-slate-100">
              {loading ? (
                <tr>
                  <td colSpan={6} className="py-12 text-center text-ink-secondary">
                    <div className="inline-block w-6 h-6 border-2 border-brand-blue border-t-transparent rounded-full animate-spin mb-2"></div>
                    <p>Memuat rekapitulasi pencairan kas...</p>
                  </td>
                </tr>
              ) : !data?.payouts || data.payouts.length === 0 ? (
                <tr>
                  <td colSpan={6} className="py-12 text-center text-ink-secondary">
                    <HandCoins className="w-8 h-8 mx-auto text-slate-300 mb-2" strokeWidth={1.5} />
                    <p className="font-semibold text-ink">
                      Belum ada klaim stan kantin pada tanggal ini.
                    </p>
                  </td>
                </tr>
              ) : (
                data.payouts.map((item: any) => {
                  const payoutStatus: 'pending' | 'transferred' | 'cancelled' | 'disputed' | null =
                    item.payoutStatus ?? (item.transferred ? 'transferred' : null)
                  return (
                    <tr key={item.id} className="hover:bg-subtle/80 transition-colors">
                      <td className="py-3.5 px-4">
                        <div className="font-bold text-ink text-sm">{item.name}</div>
                        <div className="text-[11px] text-ink-muted mt-0.5">
                          {item.stall || 'Pujasera'}
                        </div>
                      </td>

                      <td className="py-3.5 px-4 text-ink-secondary">
                        <div className="flex items-center gap-1.5">
                          <User className="w-3.5 h-3.5 text-ink-muted shrink-0" strokeWidth={1.5} />
                          <span>{item.owner || '-'}</span>
                        </div>
                      </td>

                      <td className="py-3.5 px-4 text-ink-secondary">
                        <div className="flex items-center gap-1.5 font-mono text-[11px]">
                          <CreditCard className="w-3.5 h-3.5 text-brand-blue shrink-0" strokeWidth={1.5} />
                          <span>
                            <strong className="text-ink">{item.bankName}</strong>{' '}
                            {item.bankAccount || '-'}
                          </span>
                        </div>
                      </td>

                      <td className="py-3.5 px-4 text-center">
                        {item.count > 0 ? (
                          <Badge tone="blue">{item.count} voucher</Badge>
                        ) : (
                          <span className="text-ink-muted font-normal">0</span>
                        )}
                      </td>

                      <td className="py-3.5 px-4 text-right whitespace-nowrap">
                        <span className="font-mono text-emerald-700 font-bold text-sm tabular-nums">
                          {formatRupiah(item.amount)}
                        </span>
                      </td>

                      <td className="py-3.5 px-4 text-right whitespace-nowrap">
                        {item.amount === 0 ? (
                          <span className="text-ink-muted italic text-[11px]">Nihil</span>
                        ) : payoutStatus === 'transferred' ? (
                          <div className="inline-flex flex-col items-end gap-1">
                            <Badge tone="emerald">
                              <CheckCircle2 className="w-3.5 h-3.5" strokeWidth={1.5} />
                              <span>Kas Dicairkan</span>
                            </Badge>
                            {item.receiptNo && (
                              <span className="text-[10px] font-mono text-ink-muted">
                                {item.receiptNo}
                              </span>
                            )}
                            {item.payoutId && (
                              <button
                                type="button"
                                onClick={() =>
                                  handleDownloadReceipt(item.payoutId, item.receiptNo)
                                }
                                disabled={downloadingId === item.payoutId}
                                title="Unduh kuitansi PDF pencairan"
                                className="min-h-[36px] inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-brand-blue hover:opacity-90 text-white font-semibold text-[11px] transition-colors disabled:opacity-50 disabled:cursor-not-allowed cursor-pointer"
                              >
                                <Download className="w-3.5 h-3.5" strokeWidth={1.5} />
                                <span>
                                  {downloadingId === item.payoutId
                                    ? 'Mengunduh...'
                                    : 'Unduh Kuitansi'}
                                </span>
                              </button>
                            )}
                          </div>
                        ) : payoutStatus === 'pending' ? (
                          <div className="inline-flex flex-col items-end gap-1">
                            <Badge tone="amber" dot>
                              <span>Menunggu konfirmasi tenant</span>
                            </Badge>
                            {item.receiptNo && (
                              <span className="text-[10px] font-mono text-ink-muted">
                                {item.receiptNo}
                              </span>
                            )}
                          </div>
                        ) : (
                          <div className="inline-flex flex-col items-end gap-1.5">
                            {payoutStatus === 'disputed' && (
                              <Badge
                                tone="rose"
                                title={item.disputeReason || 'Disanggah tenant'}
                              >
                                <span>Disanggah tenant</span>
                              </Badge>
                            )}
                            {payoutStatus === 'disputed' && item.disputeReason && (
                              <span className="text-[10px] text-rose-700 max-w-[220px] whitespace-normal text-right">
                                {item.disputeReason}
                              </span>
                            )}
                            {payoutStatus === 'cancelled' && (
                              <Badge
                                tone="slate"
                                title={item.cancelledReason || 'Payout sebelumnya dibatalkan'}
                              >
                                <span>Dibatalkan (lewat 15 mnt)</span>
                              </Badge>
                            )}
                            {isAdmin ? (
                              <span className="text-[11px] text-ink-muted italic text-right">
                                Hanya Biro Keuangan yang dapat mencairkan
                              </span>
                            ) : (
                              <button
                                type="button"
                                onClick={() => handleMarkTransferred(item.id, item.name, item.amount)}
                                disabled={isTodayBeforeClosing || claimingId === item.id}
                                title={
                                  isTodayBeforeClosing
                                    ? 'Pencairan hari ini baru dibuka setelah pukul 16:00 WIB'
                                    : 'Cairkan kas stan'
                                }
                                className="min-h-[40px] px-3.5 py-2 rounded-xl bg-brand-gold hover:bg-brand-gold-hover text-white font-semibold text-xs transition-colors disabled:opacity-50 disabled:cursor-not-allowed cursor-pointer"
                              >
                                {claimingId === item.id
                                  ? 'Memproses...'
                                  : isTodayBeforeClosing
                                    ? 'Tunggu 16:00 WIB'
                                    : payoutStatus === 'disputed' || payoutStatus === 'cancelled'
                                      ? 'Cairkan Ulang'
                                      : 'Cairkan Kas'}
                              </button>
                            )}
                          </div>
                        )}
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
