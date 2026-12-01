import React, { useCallback, useEffect, useState } from 'react'
import {
  AlertTriangle,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  Clock,
  Info,
  Loader2,
  Mail,
  RefreshCw,
  RotateCcw,
  Search,
  Send,
  ShieldCheck,
  XCircle,
} from 'lucide-react'
import { Badge, Card, PageHeader, StatCard } from '../../components/ui'
import { mailApi } from '../../services/mailApi'
import { EmailOutboxItem, MailStatusResponse, OutboxStatus } from '../../types/mail'

export default function AdminMailPage() {
  const [statusData, setStatusData] = useState<MailStatusResponse | null>(null)
  const [items, setItems] = useState<EmailOutboxItem[]>([])
  const [total, setTotal] = useState(0)
  const [page, setPage] = useState(1)
  const [totalPages, setTotalPages] = useState(1)
  const [filterStatus, setFilterStatus] = useState<string>('')
  const [searchText, setSearchText] = useState('')
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')

  // Form Tes Kirim Email
  const [testEmail, setTestEmail] = useState('')
  const [confirmManual, setConfirmManual] = useState(false)
  const [sendingTest, setSendingTest] = useState(false)
  const [testResult, setTestResult] = useState<{
    ok: boolean
    message: string
  } | null>(null)

  // Kirim ulang failed
  const [retryingId, setRetryingId] = useState<number | null>(null)
  const [toast, setToast] = useState('')

  const loadAll = useCallback(async () => {
    try {
      setLoading(true)
      setError('')
      const [stRes, outRes] = await Promise.all([
        mailApi.getStatus(),
        mailApi.getOutbox({
          status: filterStatus || undefined,
          q: searchText.trim() || undefined,
          page,
          limit: 25,
        }),
      ])
      setStatusData(stRes)
      setItems(outRes.items || [])
      setTotal(outRes.total || 0)
      setTotalPages(outRes.totalPages || 1)
      if (stRes.admin_email) {
        setTestEmail((prev) => prev || stRes.admin_email || '')
      }
    } catch (err: any) {
      setError(err.message || 'Gagal memuat status pengiriman email.')
    } finally {
      setLoading(false)
    }
  }, [filterStatus, searchText, page])

  useEffect(() => {
    loadAll()
  }, [loadAll])

  const handleSendTest = async (e: React.FormEvent) => {
    e.preventDefault()
    setTestResult(null)
    try {
      setSendingTest(true)
      const res = await mailApi.sendTest(testEmail, confirmManual)
      setTestResult({
        ok: true,
        message: `Email uji berhasil diproses ke ${res.to_email} (${res.provider}): ${res.message}`,
      })
      loadAll()
    } catch (err: any) {
      setTestResult({
        ok: false,
        message: err.message || 'Gagal mengirim email uji.',
      })
    } finally {
      setSendingTest(false)
    }
  }

  const handleRetryItem = async (item: EmailOutboxItem) => {
    if (
      !window.confirm(
        `Kirim ulang email outbox #${item.id} ke alamat ${item.to_email}?`
      )
    ) {
      return
    }
    try {
      setRetryingId(item.id)
      const res = await mailApi.retryOutboxItem(item.id)
      setToast(res.message)
      setTimeout(() => setToast(''), 4000)
      loadAll()
    } catch (err: any) {
      alert(err.message || 'Gagal menjadwalkan ulang email outbox.')
    } finally {
      setRetryingId(null)
    }
  }

  const getProviderBadge = () => {
    if (!statusData) return { text: 'Memuat...', tone: 'slate' as const }
    if (!statusData.config_valid) {
      return { text: `Error Konfigurasi (${statusData.provider})`, tone: 'rose' as const }
    }
    if (statusData.provider === 'graph' && statusData.configured) {
      return { text: 'Aktif · Microsoft Graph', tone: 'emerald' as const }
    }
    if (statusData.provider === 'dry_run') {
      return { text: 'Mode Uji (Dry-Run)', tone: 'amber' as const }
    }
    return { text: `Lokal (${statusData.provider})`, tone: 'amber' as const }
  }

  const renderOutboxStatusBadge = (st: OutboxStatus, provider: string) => {
    switch (st) {
      case 'sent':
        return (
          <Badge tone="emerald" dot>
            {provider === 'dry_run' ? 'Simulasi dry-run' : 'Diterima server email'}
          </Badge>
        )
      case 'pending':
        return (
          <Badge tone="blue" dot>
            Menunggu kirim
          </Badge>
        )
      case 'sending':
        return (
          <Badge tone="indigo" dot>
            Sedang dikirim
          </Badge>
        )
      case 'failed':
        return (
          <Badge tone="rose" dot>
            Gagal
          </Badge>
        )
      case 'skipped':
        return (
          <Badge tone="slate">
            Dilewati
          </Badge>
        )
    }
  }

  const provBadge = getProviderBadge()
  const isManualEmail =
    Boolean(testEmail.trim()) &&
    statusData?.admin_email?.toLowerCase() !== testEmail.trim().toLowerCase()

  return (
    <div className="space-y-6">
      <PageHeader
        periodLabel="Email & Microsoft Graph"
        periodTone={provBadge.tone === 'emerald' ? 'emerald' : 'amber'}
        title="Status Email & Antrean Outbox"
        subtitle="Pantau mode pengiriman (Dry-Run / Microsoft Graph API), uji kirim email admin, dan lacak antrean email voucher tanpa menampilkan token/kode sensitif."
        actions={
          <button
            type="button"
            onClick={loadAll}
            className="min-h-[40px] inline-flex items-center gap-2 px-4 py-2 rounded-xl bg-surface hover:bg-slate-50 border border-line text-xs font-semibold text-ink cursor-pointer"
          >
            <RefreshCw className={`w-4 h-4 ${loading ? 'animate-spin' : ''}`} />
            <span>Muat Ulang</span>
          </button>
        }
      />

      {toast && (
        <div className="p-3.5 rounded-xl bg-emerald-50 border border-emerald-200 text-emerald-800 text-xs font-semibold flex items-center gap-2">
          <CheckCircle2 className="w-4 h-4 text-emerald-600 shrink-0" />
          <span>{toast}</span>
        </div>
      )}

      {error && (
        <div className="p-4 rounded-xl bg-rose-50 border border-rose-200 text-rose-700 text-xs flex items-center gap-2.5">
          <AlertTriangle className="w-4 h-4 shrink-0" />
          <span>{error}</span>
        </div>
      )}

      {/* Status Provider Card + Honest 202 Notice */}
      <Card padding="lg" className="space-y-4">
        <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3">
          <div className="flex items-center gap-3">
            <div
              className={`w-10 h-10 rounded-xl border flex items-center justify-center shrink-0 ${
                provBadge.tone === 'emerald'
                  ? 'bg-emerald-50 border-emerald-200 text-emerald-600'
                  : provBadge.tone === 'rose'
                  ? 'bg-rose-50 border-rose-200 text-rose-600'
                  : 'bg-amber-50 border-amber-200 text-amber-600'
              }`}
            >
              <Mail className="w-5 h-5" />
            </div>
            <div>
              <div className="flex items-center gap-2 flex-wrap">
                <h2 className="text-base font-bold text-ink">Status Mail Provider</h2>
                <Badge tone={provBadge.tone} dot>
                  {provBadge.text}
                </Badge>
              </div>
              <p className="text-xs text-ink-secondary mt-0.5">
                Pengirim:{' '}
                <span className="font-mono font-semibold text-ink">
                  {statusData?.config_summary.sender || '(Belum diatur — Mode Dry-Run)'}
                </span>{' '}
                · Rate Limit: {statusData?.config_summary.rate_per_minute ?? 20}/menit · Maks
                percobaan: {statusData?.config_summary.max_attempts ?? 5}x · Retensi body:{' '}
                {statusData?.config_summary.retention_days ?? 30} hari
              </p>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2 text-[11px]">
            <Badge
              tone={statusData?.config_summary.auto_issue_enabled ? 'emerald' : 'slate'}
            >
              Auto-Scheduler:{' '}
              {statusData?.config_summary.auto_issue_enabled ? 'Aktif' : 'Nonaktif (Aman)'}
            </Badge>
            <Badge
              tone={statusData?.config_summary.tenant_id_configured ? 'blue' : 'slate'}
            >
              Tenant ID: {statusData?.config_summary.tenant_id_configured ? 'Ada' : 'Kosong'}
            </Badge>
            <Badge
              tone={statusData?.config_summary.client_secret_configured ? 'blue' : 'slate'}
            >
              Secret: {statusData?.config_summary.client_secret_configured ? 'Ada' : 'Kosong'}
            </Badge>
          </div>
        </div>

        <div className="p-3.5 rounded-xl bg-blue-50/70 border border-blue-200/80 text-xs text-blue-950 flex items-start gap-2.5">
          <Info className="w-4 h-4 text-brand-blue shrink-0 mt-0.5" />
          <div className="leading-relaxed">
            <span className="font-bold">Catatan Makna Status 202:</span>{' '}
            {statusData?.status_notice ||
              "Status 'Diterima server email' berarti server Microsoft 365 mengembalikan HTTP 202 Accepted untuk mengirim pesan, bukan bukti email pasti masuk inbox penerima."}
          </div>
        </div>
      </Card>

      {/* KPI Outbox 24 Jam Terakhir */}
      <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-4">
        <StatCard
          label="Antrean Aktif (24 Jam)"
          value={
            (statusData?.counts_24h.pending ?? 0) +
            (statusData?.counts_24h.sending ?? 0)
          }
          unit="pesan"
          badge={{
            text: `${statusData?.counts_24h.sending ?? 0} sedang kirim`,
            tone: 'blue',
          }}
          icon={Clock}
          iconTone="blue"
          footerText="Pending / diproses worker outbox"
        />
        <StatCard
          label="Diterima Server (24 Jam)"
          value={statusData?.counts_24h.sent ?? 0}
          unit="pesan"
          icon={CheckCircle2}
          iconTone="emerald"
          footerText="Diterima server email / dry-run"
        />
        <StatCard
          label="Gagal Permanen (24 Jam)"
          value={statusData?.counts_24h.failed ?? 0}
          unit="pesan"
          badge={
            (statusData?.counts_24h.failed ?? 0) > 0
              ? { text: 'Perlu Cek', tone: 'rose' }
              : { text: '0 Gagal', tone: 'emerald' }
          }
          icon={XCircle}
          iconTone="amber"
          footerText="Dapat dikirim ulang manual"
        />
        <StatCard
          label="Dilewati (24 Jam)"
          value={statusData?.counts_24h.skipped ?? 0}
          unit="pesan"
          icon={AlertTriangle}
          iconTone="slate"
          footerText="Alamat email kosong / tidak valid"
        />
      </div>

      {/* Tes Kirim Email + Error Summary */}
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-6">
        <Card padding="lg" className="space-y-4">
          <div className="flex items-center gap-2.5">
            <div className="w-8 h-8 rounded-lg bg-blue-50 text-brand-blue flex items-center justify-center">
              <Send className="w-4 h-4" />
            </div>
            <div>
              <h3 className="text-sm font-bold text-ink">Tes Kirim Email (Admin Only)</h3>
              <p className="text-[11px] text-ink-secondary">
                Mengirim teks tetap tanpa data voucher · Maksimal 5 tes / jam / admin
              </p>
            </div>
          </div>

          <form onSubmit={handleSendTest} className="space-y-3">
            <div>
              <label className="block text-xs font-semibold text-ink mb-1">
                Alamat Email Tujuan Uji
              </label>
              <input
                type="email"
                value={testEmail}
                onChange={(e) => setTestEmail(e.target.value)}
                placeholder={
                  statusData?.admin_email || 'Masukkan alamat email domain diizinkan'
                }
                className="w-full px-3.5 py-2 rounded-xl border border-line bg-subtle/50 text-xs text-ink font-mono focus:outline-none focus:bg-surface focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
              />
              <p className="text-[11px] text-ink-muted mt-1">
                Domain uji diizinkan:{' '}
                <span className="font-mono font-semibold">
                  {statusData?.config_summary.test_allowed_domains.length
                    ? statusData.config_summary.test_allowed_domains.join(', ')
                    : statusData?.admin_email
                    ? `Hanya ${statusData.admin_email}`
                    : '(MAIL_TEST_ALLOWED_DOMAINS belum diisi)'}
                </span>
              </p>
            </div>

            {isManualEmail && (
              <label className="flex items-start gap-2.5 p-3 rounded-xl bg-amber-50/70 border border-amber-200 cursor-pointer text-xs text-amber-950">
                <input
                  type="checkbox"
                  checked={confirmManual}
                  onChange={(e) => setConfirmManual(e.target.checked)}
                  className="mt-0.5 rounded border-amber-400 text-amber-600 focus:ring-amber-500"
                />
                <span>
                  Saya mengonfirmasi alamat tujuan uji manual ini sudah benar dan diizinkan.
                </span>
              </label>
            )}

            {testResult && (
              <div
                className={`p-3 rounded-xl border text-xs font-medium ${
                  testResult.ok
                    ? 'bg-emerald-50 border-emerald-200 text-emerald-800'
                    : 'bg-rose-50 border-rose-200 text-rose-700'
                }`}
              >
                {testResult.message}
              </div>
            )}

            <button
              type="submit"
              disabled={sendingTest || (isManualEmail && !confirmManual)}
              className="min-h-[40px] inline-flex items-center gap-2 px-4 py-2 rounded-xl bg-brand-blue hover:bg-brand-blue-hover text-white text-xs font-semibold shadow-card disabled:opacity-50 cursor-pointer"
            >
              {sendingTest ? (
                <Loader2 className="w-4 h-4 animate-spin" />
              ) : (
                <Send className="w-4 h-4" />
              )}
              <span>{sendingTest ? 'Mengirim Uji...' : 'Kirim Email Uji'}</span>
            </button>
          </form>
        </Card>

        <Card padding="lg" className="space-y-4">
          <div className="flex items-center gap-2.5">
            <div className="w-8 h-8 rounded-lg bg-amber-50 text-amber-600 flex items-center justify-center">
              <ShieldCheck className="w-4 h-4" />
            </div>
            <div>
              <h3 className="text-sm font-bold text-ink">Ringkasan Error &amp; Catatan Outbox</h3>
              <p className="text-[11px] text-ink-secondary">
                Error terkelompok (tanpa kredensial/token rahasia)
              </p>
            </div>
          </div>

          {!statusData?.error_summary?.length ? (
            <div className="py-8 text-center text-xs text-ink-muted">
              Tidak ada error atau pesan dilewati di antrean outbox saat ini.
            </div>
          ) : (
            <div className="space-y-2 max-h-[220px] overflow-y-auto">
              {statusData.error_summary.map((es, idx) => (
                <div
                  key={idx}
                  className="p-3 rounded-xl border border-line bg-subtle/60 flex items-start justify-between gap-3 text-xs"
                >
                  <div className="min-w-0">
                    <span className="font-mono text-[10px] uppercase font-bold text-ink-muted">
                      [{es.status}]
                    </span>
                    <div className="text-ink break-words mt-0.5">{es.error}</div>
                  </div>
                  <Badge tone="rose" className="shrink-0">
                    {es.count}x
                  </Badge>
                </div>
              ))}
            </div>
          )}
        </Card>
      </div>

      {/* Outbox Table */}
      <Card padding="none" className="overflow-hidden">
        <div className="px-5 py-4 border-b border-line flex flex-col md:flex-row md:items-center justify-between gap-3 bg-subtle/40">
          <div className="flex flex-wrap items-center gap-1.5">
            {[
              { key: '', label: 'Semua' },
              { key: 'pending', label: 'Menunggu' },
              { key: 'sending', label: 'Mengirim' },
              { key: 'sent', label: 'Diterima Server' },
              { key: 'failed', label: 'Gagal' },
              { key: 'skipped', label: 'Dilewati' },
            ].map((tab) => (
              <button
                key={tab.key || 'all'}
                type="button"
                onClick={() => {
                  setFilterStatus(tab.key)
                  setPage(1)
                }}
                className={`px-3 py-1.5 rounded-xl text-xs font-semibold border transition-colors cursor-pointer ${
                  filterStatus === tab.key
                    ? 'bg-brand-blue text-white border-brand-blue'
                    : 'bg-surface text-ink-secondary border-line hover:text-ink'
                }`}
              >
                {tab.label}
              </button>
            ))}
          </div>

          <div className="relative w-full md:w-64">
            <Search className="w-4 h-4 text-ink-muted absolute left-3 top-1/2 -translate-y-1/2" />
            <input
              type="text"
              value={searchText}
              onChange={(e) => {
                setSearchText(e.target.value)
                setPage(1)
              }}
              placeholder="Cari email atau error..."
              className="w-full pl-9 pr-3 py-1.5 rounded-xl border border-line bg-surface text-xs text-ink focus:outline-none focus:ring-2 focus:ring-brand-blue/20"
            />
          </div>
        </div>

        <div className="overflow-x-auto">
          <table className="w-full text-left border-collapse text-xs">
            <thead className="bg-subtle/80 border-b border-line text-[11px] uppercase tracking-wider text-ink-secondary">
              <tr>
                <th className="py-3 px-4">Penerima &amp; Subjek</th>
                <th className="py-3 px-3">Provider</th>
                <th className="py-3 px-3">Status</th>
                <th className="py-3 px-3">Percobaan</th>
                <th className="py-3 px-3">Keterangan / Request ID</th>
                <th className="py-3 px-4 text-right">Aksi</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-slate-100">
              {items.length === 0 ? (
                <tr>
                  <td colSpan={6} className="py-10 text-center text-ink-muted">
                    Belum ada catatan email pada filter ini.
                  </td>
                </tr>
              ) : (
                items.map((item) => (
                  <tr key={item.id} className="hover:bg-subtle/40">
                    <td className="py-3 px-4">
                      <div className="font-mono font-bold text-ink">
                        {item.to_email || '(Tanpa email)'}
                      </div>
                      <div className="text-[11px] text-ink-secondary">{item.subject}</div>
                      {item.body_purged_at && (
                        <span className="text-[10px] text-ink-muted italic">
                          Body/QR sensitif sudah dibersihkan
                        </span>
                      )}
                    </td>
                    <td className="py-3 px-3 font-mono text-[11px]">{item.provider}</td>
                    <td className="py-3 px-3">
                      {renderOutboxStatusBadge(item.status, item.provider)}
                    </td>
                    <td className="py-3 px-3 font-mono tabular-nums">{item.attempts}x</td>
                    <td className="py-3 px-3 max-w-xs">
                      {item.last_error ? (
                        <div className="text-rose-700 break-words text-[11px]">
                          {item.last_error}
                        </div>
                      ) : item.graph_request_id ? (
                        <div className="font-mono text-[11px] text-ink-secondary truncate">
                          ID: {item.graph_request_id}
                        </div>
                      ) : (
                        <span className="text-ink-muted">-</span>
                      )}
                    </td>
                    <td className="py-3 px-4 text-right">
                      {item.status === 'failed' && (
                        <button
                          type="button"
                          disabled={retryingId === item.id}
                          onClick={() => handleRetryItem(item)}
                          className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-blue-50 hover:bg-blue-100 text-brand-blue border border-blue-200 text-[11px] font-semibold cursor-pointer disabled:opacity-50"
                        >
                          {retryingId === item.id ? (
                            <Loader2 className="w-3.5 h-3.5 animate-spin" />
                          ) : (
                            <RotateCcw className="w-3.5 h-3.5" />
                          )}
                          <span>Kirim Ulang</span>
                        </button>
                      )}
                    </td>
                  </tr>
                ))
              )}
            </tbody>
          </table>
        </div>

        <div className="px-4 py-3 border-t border-line bg-subtle/40 flex items-center justify-between text-xs text-ink-secondary">
          <div>
            Menampilkan {items.length} dari {total} entri · Halaman {page} / {totalPages}
          </div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={page <= 1}
              onClick={() => setPage((p) => Math.max(1, p - 1))}
              className="px-3 py-1 rounded-xl border border-line bg-surface hover:bg-slate-50 disabled:opacity-40 inline-flex items-center gap-1 font-semibold cursor-pointer"
            >
              <ChevronLeft className="w-4 h-4" />
              <span>Sebelumnya</span>
            </button>
            <button
              type="button"
              disabled={page >= totalPages}
              onClick={() => setPage((p) => p + 1)}
              className="px-3 py-1 rounded-xl border border-line bg-surface hover:bg-slate-50 disabled:opacity-40 inline-flex items-center gap-1 font-semibold cursor-pointer"
            >
              <span>Berikutnya</span>
              <ChevronRight className="w-4 h-4" />
            </button>
          </div>
        </div>
      </Card>
    </div>
  )
}
