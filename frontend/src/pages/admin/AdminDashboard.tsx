import React, { useEffect, useState } from 'react'
import {
  Ticket,
  CheckCircle2,
  Clock,
  Store,
  Users,
  Receipt,
  Calendar,
  RefreshCw,
  ArrowUpRight,
  Send,
  Loader2,
  QrCode,
  Eye,
  X,
  Copy,
  Printer,
  TrendingUp,
  GraduationCap,
  Briefcase,
  ShieldAlert,
  Building2,
} from 'lucide-react'
import { Link } from 'react-router-dom'
import { api } from '../../services/api'
import { employeesApi } from '../../services/employeesApi'
import { isSessionUnauthorized } from '../../services/authSession'
import { AdminSummaryData } from '../../types'
import { EmployeeSummaryResponse } from '../../types/employees'
import {
  Card,
  Badge,
  StatCard,
  ProgressList,
  DistributionGrid,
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

export default function AdminDashboard() {
  const [data, setData] = useState<AdminSummaryData | null>(null)
  const [empSummary, setEmpSummary] = useState<EmployeeSummaryResponse | null>(null)
  const [loading, setLoading] = useState(true)
  const [issuing, setIssuing] = useState(false)
  const [issueResult, setIssueResult] = useState<{
    message: string
    details: string[]
    failed_count?: number
  } | null>(null)
  const [date, setDate] = useState(() => new Date().toISOString().split('T')[0])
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

  const copyShortCode = (code: string) => {
    navigator.clipboard.writeText(code)
    setCopied(true)
    setTimeout(() => setCopied(false), 2000)
  }

  useEffect(() => {
    loadSummary(date)
  }, [date])

  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setPreviewModalOpen(false)
    }
    if (previewModalOpen) {
      window.addEventListener('keydown', handleKeyDown)
    }
    return () => window.removeEventListener('keydown', handleKeyDown)
  }, [previewModalOpen])

  // Auto-polling live setiap 5 detik khusus hari ini
  useEffect(() => {
    const todayStr = new Intl.DateTimeFormat('en-CA', { timeZone: 'Asia/Jakarta' }).format(
      new Date()
    )
    if (date !== todayStr) return

    const interval = setInterval(() => {
      if (isSessionUnauthorized()) {
        clearInterval(interval)
        return
      }
      loadSummary(date, true)
    }, 5000)

    return () => clearInterval(interval)
  }, [date])

  const loadSummary = async (selectedDate: string, silent = false) => {
    try {
      if (!silent) setLoading(true)
      const [res, empRes] = await Promise.all([
        api.admin.getSummary(selectedDate),
        employeesApi.summary().catch(() => null),
      ])
      setData(res)
      if (empRes) setEmpSummary(empRes)
    } catch (err) {
      console.error('Failed to load summary', err)
    } finally {
      if (!silent) setLoading(false)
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
      loadSummary(date)
    } catch (err: any) {
      alert(err.message || 'Gagal menerbitkan voucher')
    } finally {
      setIssuing(false)
    }
  }

  const formatRupiah = (val: number) => {
    return new Intl.NumberFormat('id-ID', {
      style: 'currency',
      currency: 'IDR',
      maximumFractionDigits: 0,
    }).format(val)
  }

  const today = new Date()
  const maxTenantUsage = data?.tenantsUsage?.length
    ? Math.max(...data.tenantsUsage.map((x) => x.Count), 1)
    : 1

  const tenantProgressItems = (data?.tenantsUsage || []).map((t, idx) => ({
    label: t.Name,
    valueText: `${t.Count} voucher`,
    secondaryText: `(${formatRupiah(t.Amount)})`,
    percent: Math.round((t.Count / maxTenantUsage) * 100),
    barColorClass: ['bg-brand-blue', 'bg-brand-indigo', 'bg-brand-emerald', 'bg-blue-500'][
      idx % 4
    ],
  }))

  const issuedTotal = data?.sum.Issued || 0
  const usedTotal = data?.sum.Used || 0
  const unusedTotal = data?.unused || 0
  const usedPct = data?.pct || 0
  const unusedPct = issuedTotal > 0 ? Math.max(0, 100 - usedPct) : 0
  const activeStaffPct =
    data?.totalStaff && data.totalStaff > 0
      ? Math.round(((data.activeStaff || 0) / data.totalStaff) * 100)
      : 0

  const quotaProgressItems =
    issuedTotal > 0 || (data?.totalStaff || 0) > 0
      ? [
          {
            label: 'Sudah Terpakai',
            valueText: `${usedTotal} lembar`,
            secondaryText: `(${usedPct}%)`,
            percent: usedPct,
            barColorClass: 'bg-brand-blue',
          },
          {
            label: 'Sisa Belum Dipakai',
            valueText: `${unusedTotal} lembar`,
            secondaryText: `(${unusedPct}%)`,
            percent: unusedPct,
            barColorClass: 'bg-brand-indigo',
          },
          {
            label: 'Staf Penerima Aktif',
            valueText: `${data?.activeStaff || 0} orang`,
            secondaryText: `(${activeStaffPct}%)`,
            percent: activeStaffPct,
            barColorClass: 'bg-brand-emerald',
          },
        ]
      : []

  const tenantDistributionItems = (data?.tenantsUsage || []).map((t) => ({
    label: t.Name,
    count: t.Count,
  }))

  const maxFakTotal = empSummary?.per_fakultas?.length
    ? Math.max(...empSummary.per_fakultas.map((x) => x.total), 1)
    : 1

  const fakultasProgressItems = (empSummary?.per_fakultas || []).map((f, idx) => ({
    label: f.fakultas,
    valueText: `${f.aktif} aktif`,
    secondaryText: `/ ${f.total} total`,
    percent: Math.round((f.total / maxFakTotal) * 100),
    barColorClass: ['bg-brand-blue', 'bg-brand-indigo', 'bg-brand-emerald', 'bg-amber-500'][
      idx % 4
    ],
  }))

  const jabfungDistributionItems = (empSummary?.per_jabatan_fungsional || []).map((j) => ({
    label: j.jabatan,
    count: j.count,
  }))

  return (
    <div className="space-y-6">
      {/* ── Hero Card ── */}
      <PageHeader
        dateLabel={formatTanggalIndo(today)}
        periodLabel="Tahun Akademik 2025/2026"
        title="Dashboard Voucher Kantin"
        subtitle="Ringkasan penerbitan voucher, penukaran per stan kantin, dan status penerima hari ini."
        actions={
          <>
            <div className="min-h-[40px] flex items-center gap-2 bg-subtle border border-line px-3 py-2 rounded-xl">
              <Calendar className="w-4 h-4 text-brand-blue shrink-0" strokeWidth={1.5} />
              <input
                type="date"
                value={date}
                onChange={(e) => setDate(e.target.value)}
                aria-label="Pilih tanggal ringkasan"
                className="bg-transparent text-xs text-ink font-semibold focus:outline-none cursor-pointer"
              />
            </div>

            <button
              type="button"
              onClick={() => loadSummary(date)}
              aria-label="Muat ulang ringkasan"
              title="Muat Ulang"
              className="min-w-[40px] min-h-[40px] flex items-center justify-center bg-surface hover:bg-slate-50 text-ink-secondary hover:text-brand-blue rounded-xl border border-line transition-colors cursor-pointer"
            >
              <RefreshCw
                className={`w-4 h-4 ${loading ? 'animate-spin' : ''}`}
                strokeWidth={1.5}
              />
            </button>

            <button
              type="button"
              onClick={handleIssueVouchers}
              disabled={issuing}
              className="min-h-[40px] inline-flex items-center gap-2 px-4 py-2 rounded-xl bg-brand-blue hover:bg-brand-blue-hover text-white text-xs font-semibold shadow-card transition-colors disabled:opacity-50 cursor-pointer"
            >
              {issuing ? (
                <Loader2 className="w-4 h-4 animate-spin" strokeWidth={1.5} />
              ) : (
                <Send className="w-4 h-4" strokeWidth={1.5} />
              )}
              <span>{issuing ? 'Menerbitkan...' : 'Terbitkan Manual'}</span>
            </button>

            <button
              type="button"
              onClick={handleOpenPreview}
              className="min-h-[40px] inline-flex items-center gap-2 px-4 py-2 rounded-xl bg-brand-gold hover:bg-brand-gold-hover text-white text-xs font-semibold shadow-card transition-colors cursor-pointer"
            >
              <Eye className="w-4 h-4" strokeWidth={1.5} />
              <span>Preview Voucher</span>
            </button>

            <Link
              to="/admin/transaksi"
              className="min-h-[40px] inline-flex items-center gap-2 px-4 py-2 rounded-xl bg-surface hover:bg-slate-50 text-ink border border-line text-xs font-semibold transition-colors"
            >
              <Receipt className="w-4 h-4 text-ink-secondary" strokeWidth={1.5} />
              <span>Daftar Transaksi</span>
            </Link>
          </>
        }
      />

      {/* ── 4 KPI Stat Cards ── */}
      <div className="grid grid-cols-1 sm:grid-cols-2 xl:grid-cols-4 gap-4">
        <StatCard
          highlighted
          label="Total Voucher Terbit"
          value={issuedTotal}
          unit="lembar"
          icon={Ticket}
          iconTone="blue"
          footerText={`Kuota: ${formatRupiah(issuedTotal * 5000)}`}
          footerTo="/admin/staf"
        />

        <StatCard
          label="Sudah Terpakai"
          value={usedTotal}
          unit="lembar"
          badge={{ text: `${usedPct}% Realisasi`, tone: 'emerald' }}
          icon={CheckCircle2}
          iconTone="emerald"
          footerText={`Nominal: ${formatRupiah(data?.sum.Nominal || 0)}`}
          footerTo="/admin/transaksi"
        />

        <StatCard
          label="Sisa Belum Dipakai"
          value={unusedTotal}
          unit="lembar"
          icon={Clock}
          iconTone="amber"
          footerText="Berlaku 10:00 – 16:00 WIB"
          footerTo="/admin/staf"
        />

        <StatCard
          label="Ekosistem Kampus"
          value={data?.totalTenants || 0}
          unit="stan"
          icon={Store}
          iconTone="indigo"
          footerText={`${data?.activeStaff || 0} staf aktif dari ${data?.totalStaff || 0}`}
          footerTo="/admin/tenant"
        />
      </div>

      {/* ── Ringkasan Master Pegawai (SimPeg) + Alert Perlu Tinjauan ── */}
      {empSummary && (
        <div className="space-y-4">
          {empSummary.perlu_tinjauan > 0 && (
            <Card
              padding="sm"
              className="border-amber-200 bg-amber-50/70 flex flex-col sm:flex-row sm:items-center justify-between gap-3"
            >
              <div className="flex items-center gap-3">
                <div className="w-10 h-10 rounded-xl bg-amber-100 border border-amber-200 text-amber-700 flex items-center justify-center shrink-0">
                  <ShieldAlert className="w-5 h-5" strokeWidth={1.5} />
                </div>
                <div>
                  <div className="flex items-center gap-2 flex-wrap">
                    <span className="text-xs font-bold text-amber-950">
                      {empSummary.perlu_tinjauan} pegawai perlu tinjauan
                    </span>
                    <Badge tone="amber" dot>
                      Konfirmasi Kepegawaian
                    </Badge>
                  </div>
                  <p className="text-xs text-amber-900/80 mt-0.5">
                    Termasuk catatan status khusus, peminjaman NIDN, konflik prodi/fakultas, atau nama kembar yang perlu diverifikasi sebelum voucher massal.
                  </p>
                </div>
              </div>
              <Link
                to="/admin/pegawai?perlu_tinjauan=true"
                className="min-h-[40px] shrink-0 inline-flex items-center gap-1.5 px-4 py-2 rounded-xl bg-amber-600 hover:bg-amber-700 text-white text-xs font-semibold shadow-card transition-colors"
              >
                <span>Tinjau Sekarang</span>
                <ArrowUpRight className="w-4 h-4" strokeWidth={1.5} />
              </Link>
            </Card>
          )}

          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-4">
            <StatCard
              label="Dosen Aktif"
              value={empSummary.dosen_aktif}
              unit="dosen"
              badge={{
                text: `${empSummary.per_kategori.dosen_tetap} tetap · ${empSummary.per_kategori.dosen_tidak_tetap} DTT`,
                tone: 'blue',
              }}
              icon={GraduationCap}
              iconTone="blue"
              footerText={`${empSummary.dosen_non_aktif} dosen nonaktif`}
              footerTo="/admin/pegawai?kategori=dosen_tetap&is_active=true"
            />
            <StatCard
              label="Tendik Aktif"
              value={empSummary.tendik_aktif}
              unit="tendik"
              badge={
                empSummary.per_kategori.tendik === 0
                  ? { text: 'Belum Diimpor', tone: 'slate' }
                  : { text: `${empSummary.tendik_non_aktif} nonaktif`, tone: 'emerald' }
              }
              icon={Briefcase}
              iconTone="emerald"
              footerText={`${empSummary.per_kategori.tendik} tendik terdaftar`}
              footerTo="/admin/pegawai?kategori=tendik"
            />
            <StatCard
              label="Perlu Tinjauan"
              value={empSummary.perlu_tinjauan}
              unit="orang"
              badge={{ text: `${empSummary.nidn_pinjam} pinjam NIDN`, tone: 'amber' }}
              icon={ShieldAlert}
              iconTone="amber"
              footerText="Lihat daftar perlu tinjauan"
              footerTo="/admin/pegawai?perlu_tinjauan=true"
            />
            <StatCard
              label="Master Data Pegawai"
              value={empSummary.total}
              unit="record"
              icon={Users}
              iconTone="indigo"
              footerText="Kelola & import Excel/CSV"
              footerTo="/admin/pegawai"
            />
          </div>

          <div className="grid grid-cols-1 lg:grid-cols-2 gap-6">
            <ProgressList
              title="Pegawai per Fakultas"
              subtitle="Sebaran dosen & staf per fakultas (SimPeg)"
              icon={Building2}
              items={fakultasProgressItems}
              emptyIcon={Building2}
              emptyText="Belum ada data fakultas pegawai."
              footer={
                <>
                  <span>Total Pegawai Aktif:</span>
                  <span className="font-bold text-ink">{empSummary.aktif} orang</span>
                </>
              }
            />

            <DistributionGrid
              title="Distribusi Jabatan Fungsional"
              subtitle="Komposisi jabatan akademik dosen"
              icon={GraduationCap}
              items={jabfungDistributionItems}
              emptyIcon={GraduationCap}
              emptyText="Belum ada data jabatan fungsional."
              footer={
                <>
                  <span>Total Dosen Terdaftar:</span>
                  <span className="font-bold text-ink">
                    {empSummary.per_kategori.dosen_tetap +
                      empSummary.per_kategori.dosen_tidak_tetap}{' '}
                    dosen
                  </span>
                </>
              }
            />
          </div>
        </div>
      )}

      {/* ── Auto-Scheduler Notice Banner ── */}
      <Card padding="sm" className="flex flex-col sm:flex-row items-start sm:items-center justify-between gap-3">
        <div className="flex items-center gap-3">
          <div className="w-10 h-10 rounded-xl bg-emerald-50 border border-emerald-100 text-emerald-600 flex items-center justify-center shrink-0">
            <Clock className="w-5 h-5" strokeWidth={1.5} />
          </div>
          <div>
            <div className="flex items-center gap-2 flex-wrap">
              <span className="text-xs font-bold text-ink">Jadwal Auto-Terbit Harian</span>
              <Badge tone="emerald">OTOMATIS (10:00 WIB)</Badge>
            </div>
            <p className="text-xs text-ink-secondary mt-0.5">
              Backend otomatis menerbitkan voucher setiap hari kerja (Senin–Jumat) pukul 10:00 WIB dengan token QR & nomor kode unik setiap hari.
            </p>
          </div>
        </div>
        <button
          type="button"
          onClick={handleOpenPreview}
          className="min-h-[40px] shrink-0 inline-flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-surface hover:bg-blue-50 text-brand-blue border border-line hover:border-blue-200 text-xs font-semibold transition-colors cursor-pointer"
        >
          <QrCode className="w-4 h-4" strokeWidth={1.5} />
          <span>Lihat Contoh Voucher</span>
        </button>
      </Card>

      {/* ── 3-column Lower Breakdown Section (matches SimPeg UPITRA) ── */}
      <div className="grid grid-cols-1 lg:grid-cols-3 gap-6">
        <ProgressList
          title="Klaim per Stan Kantin"
          subtitle="Realisasi penukaran voucher per mitra"
          icon={Store}
          items={tenantProgressItems}
          emptyIcon={TrendingUp}
          emptyText="Belum ada transaksi penukaran voucher di stan kantin pada tanggal ini."
          footer={
            <>
              <span>Subsidi per lembar:</span>
              <span className="font-bold text-brand-blue font-mono">Rp 5.000 / hari kerja</span>
            </>
          }
        />

        <ProgressList
          title="Proporsi Kuota & Penerima"
          subtitle="Status pemakaian voucher & staf aktif"
          icon={Users}
          items={quotaProgressItems}
          emptyIcon={Users}
          emptyText="Data kuota belum tersedia untuk tanggal ini."
          footer={
            <>
              <span>Total Penerima Terdaftar:</span>
              <span className="font-bold text-ink">{data?.totalStaff || 0} orang</span>
            </>
          }
        />

        <DistributionGrid
          title="Distribusi Stan Kantin"
          subtitle="Jumlah voucher diklaim per stan"
          icon={TrendingUp}
          items={tenantDistributionItems}
          emptyIcon={Store}
          emptyText="Belum ada distribusi klaim stan pada tanggal ini."
          footer={
            <>
              <span>Stan Mitra Aktif:</span>
              <span className="font-bold text-ink">{data?.totalTenants || 0} stan</span>
            </>
          }
        />
      </div>

      {/* ── Aktivitas per Stan ── */}
      <Card padding="lg">
        <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3 mb-5 pb-4 border-b border-slate-100">
          <div className="flex items-center gap-2.5">
            <div className="w-8 h-8 rounded-lg bg-blue-50 text-brand-blue flex items-center justify-center shrink-0">
              <Store className="w-4 h-4" strokeWidth={1.5} />
            </div>
            <div>
              <h3 className="font-bold text-base text-ink">Aktivitas per Stan</h3>
              <p className="text-xs text-ink-secondary">
                Scan dan nominal voucher hari ini serta bulan berjalan per stan kantin
              </p>
            </div>
          </div>
          <Link
            to="/admin/tenant"
            className="min-h-[40px] inline-flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-blue-50 hover:bg-blue-100 text-brand-blue text-xs font-semibold transition-colors"
          >
            <span>Kelola Stan</span>
            <ArrowUpRight className="w-4 h-4" strokeWidth={1.5} />
          </Link>
        </div>
        {data?.tenantActivity && data.tenantActivity.length > 0 ? (
          <div className="overflow-x-auto -mx-2 px-2">
            <table className="w-full text-left border-collapse">
              <thead>
                <tr className="text-[11px] uppercase tracking-wider text-ink-muted border-b border-slate-100">
                  <th className="py-3 px-3 font-semibold">Stan Kantin</th>
                  <th className="py-3 px-3 font-semibold text-right">Scan Hari Ini</th>
                  <th className="py-3 px-3 font-semibold text-right">Nominal Hari Ini</th>
                  <th className="py-3 px-3 font-semibold text-right">Scan Bulan Ini</th>
                  <th className="py-3 px-3 font-semibold text-right">Nominal Bulan Ini</th>
                  <th className="py-3 px-3 font-semibold text-right">Detail</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-slate-100">
                {data.tenantActivity.map((t) => (
                  <tr key={t.id} className="hover:bg-blue-50/40 transition-colors">
                    <td className="py-3.5 px-3">
                      <Link
                        to={`/admin/stan/${t.id}`}
                        className="font-semibold text-sm text-ink hover:text-brand-blue transition-colors"
                      >
                        {t.name}
                      </Link>
                    </td>
                    <td className="py-3.5 px-3 text-right font-mono text-xs text-ink">
                      {t.today_count}
                    </td>
                    <td className="py-3.5 px-3 text-right font-mono text-xs text-ink">
                      {formatRupiah(t.today_amount)}
                    </td>
                    <td className="py-3.5 px-3 text-right font-mono text-xs text-ink">
                      {t.month_count}
                    </td>
                    <td className="py-3.5 px-3 text-right font-mono text-xs font-semibold text-brand-blue">
                      {formatRupiah(t.month_amount)}
                    </td>
                    <td className="py-3.5 px-3 text-right">
                      <Link
                        to={`/admin/stan/${t.id}`}
                        className="inline-flex items-center gap-1 text-xs font-semibold text-brand-blue hover:underline"
                      >
                        <span>Lihat</span>
                        <ArrowUpRight className="w-3.5 h-3.5" strokeWidth={1.5} />
                      </Link>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ) : (
          <div className="py-10 text-center text-xs text-ink-secondary">
            Belum ada stan aktif untuk ditampilkan.
          </div>
        )}
      </Card>

      {/* ── Transaksi Terkini ── */}
      <Card padding="lg">
        <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3 mb-5 pb-4 border-b border-slate-100">
          <div className="flex items-center gap-2.5">
            <div className="w-8 h-8 rounded-lg bg-blue-50 text-brand-blue flex items-center justify-center shrink-0">
              <Receipt className="w-4 h-4" strokeWidth={1.5} />
            </div>
            <div>
              <h3 className="font-bold text-base text-ink">Transaksi Terkini</h3>
              <p className="text-xs text-ink-secondary">Penukaran voucher terbaru di stan kantin</p>
            </div>
          </div>

          <div className="flex items-center gap-2">
            <Link
              to="/admin/staf"
              className="min-h-[40px] inline-flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-surface hover:bg-slate-50 border border-line text-xs font-semibold text-ink transition-colors"
            >
              <Users className="w-4 h-4 text-ink-secondary" strokeWidth={1.5} />
              <span>Kelola Penerima</span>
            </Link>
            <Link
              to="/admin/transaksi"
              className="min-h-[40px] inline-flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-blue-50 hover:bg-blue-100 text-brand-blue text-xs font-semibold transition-colors"
            >
              <span>Lihat Semua</span>
              <ArrowUpRight className="w-4 h-4" strokeWidth={1.5} />
            </Link>
          </div>
        </div>

        {data?.recent && data.recent.length > 0 ? (
          <div className="divide-y divide-slate-100">
            {data.recent.slice(0, 5).map((tx, idx) => (
              <div
                key={idx}
                className="py-3 px-2 -mx-2 rounded-xl hover:bg-subtle transition-colors flex items-center justify-between gap-4 text-xs"
              >
                <div className="min-w-0">
                  <div className="font-bold text-ink truncate">{tx.Staff}</div>
                  <div className="text-[11px] text-ink-secondary flex items-center gap-2 mt-0.5 flex-wrap">
                    <span>{tx.Unit}</span>
                    <span className="text-ink-muted">•</span>
                    <span className="text-brand-blue font-semibold">{tx.Tenant}</span>
                  </div>
                </div>
                <div className="text-right shrink-0">
                  <div className="font-mono text-emerald-600 font-bold">
                    {formatRupiah(tx.Amount)}
                  </div>
                  <div className="text-[11px] text-ink-muted tabular-nums">
                    {new Date(tx.At).toLocaleTimeString('id-ID', {
                      hour: '2-digit',
                      minute: '2-digit',
                    })}{' '}
                    WIB
                  </div>
                </div>
              </div>
            ))}
          </div>
        ) : (
          <div className="py-10 text-center text-ink-muted text-xs">
            <Receipt className="w-8 h-8 mx-auto text-slate-200 mb-2" strokeWidth={1.5} />
            Belum ada transaksi pada tanggal ini.
          </div>
        )}
      </Card>

      {/* Modal Laporan Penerbitan Voucher */}
      {issueResult && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-slate-900/50 backdrop-blur-sm">
          <div className="bg-surface rounded-2xl max-w-lg w-full shadow-2xl border border-line overflow-hidden">
            <div className="p-6">
              <div className="w-12 h-12 rounded-2xl bg-blue-50 border border-blue-100 flex items-center justify-center text-brand-blue mb-4 mx-auto">
                <Ticket className="w-6 h-6" strokeWidth={1.5} />
              </div>
              <h3 className="text-base font-bold text-ink text-center mb-1">
                Hasil Penerbitan Voucher
              </h3>
              <p className="text-xs text-ink-secondary text-center mb-4 leading-relaxed font-medium">
                {issueResult.message}
              </p>
              {(issueResult.failed_count ?? 0) > 0 && (
                <div className="mb-3 px-3 py-2 bg-amber-50 border border-amber-200 rounded-xl text-xs font-semibold text-amber-800 flex items-center justify-center gap-1.5">
                  Ada {issueResult.failed_count} staf gagal diproses.
                </div>
              )}
              <div className="max-h-48 overflow-y-auto bg-subtle border border-line rounded-xl p-3 text-xs space-y-1 mb-5 font-mono text-ink">
                {issueResult.details.map((d, i) => (
                  <div key={i} className="py-0.5 border-b border-slate-200/60 last:border-0">
                    {d}
                  </div>
                ))}
              </div>
              <button
                type="button"
                onClick={() => setIssueResult(null)}
                className="w-full min-h-[42px] py-2.5 px-4 rounded-xl text-xs font-semibold text-white bg-brand-blue hover:bg-brand-blue-hover transition-colors cursor-pointer"
              >
                Tutup & Perbarui Ringkasan
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Modal Preview Voucher */}
      {previewModalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center p-3 sm:p-4 bg-slate-900/50 backdrop-blur-sm overflow-y-auto"
          onClick={() => setPreviewModalOpen(false)}
        >
          <style>{`
            @media print {
              body * { visibility: hidden !important; }
              #printable-preview-card, #printable-preview-card * { visibility: visible !important; }
              #printable-preview-card {
                position: fixed !important; left: 50% !important; top: 50% !important;
                transform: translate(-50%, -50%) !important; width: 340px !important;
                border: 2px dashed #2563EB !important; padding: 16px !important;
                background: white !important; box-shadow: none !important;
              }
            }
          `}</style>
          <div
            className="relative bg-surface rounded-2xl max-w-sm w-full my-auto shadow-2xl border border-line flex flex-col max-h-[90vh] overflow-hidden"
            onClick={(e) => e.stopPropagation()}
          >
            <button
              type="button"
              onClick={() => setPreviewModalOpen(false)}
              aria-label="Tutup preview voucher"
              className="absolute top-2.5 right-2.5 w-9 h-9 rounded-full bg-white/15 hover:bg-white/25 text-white flex items-center justify-center transition-colors z-50 cursor-pointer"
              title="Tutup (Esc)"
            >
              <X className="w-5 h-5" strokeWidth={1.5} />
            </button>
            <div className="bg-brand-blue px-5 py-3.5 pr-12 text-white flex items-center gap-2.5 shrink-0">
              <div className="w-8 h-8 rounded-lg bg-white/20 flex items-center justify-center font-extrabold text-xs">
                UP
              </div>
              <div>
                <h3 className="font-bold text-xs">Preview Voucher Dosen & Staf</h3>
                <p className="text-[11px] text-blue-100">Desain resmi yang dikirim ke email</p>
              </div>
            </div>
            <div className="p-4 overflow-y-auto space-y-3 bg-subtle">
              {previewLoading ? (
                <div className="py-12 text-center text-ink-secondary">
                  <Loader2 className="w-7 h-7 animate-spin mx-auto text-brand-blue mb-2" strokeWidth={1.5} />
                  <p className="text-xs font-semibold">Membuat preview voucher & QR Code...</p>
                </div>
              ) : previewData ? (
                <div className="space-y-3">
                  <div
                    id="printable-preview-card"
                    className="bg-surface border-2 border-dashed border-blue-300 rounded-2xl p-4 text-center shadow-card"
                  >
                    <div className="flex items-center justify-between border-b border-slate-100 pb-2.5 mb-2.5 text-xs">
                      <div className="text-left">
                        <span className="text-[10px] text-ink-muted font-semibold block uppercase tracking-wider">
                          Subsidi Kampus
                        </span>
                        <span className="font-extrabold text-brand-blue text-sm">Rp 5.000</span>
                      </div>
                      <div className="text-right">
                        <span className="text-[10px] text-ink-muted font-semibold block uppercase tracking-wider">
                          Jam Berlaku
                        </span>
                        <span className="font-bold text-ink text-xs">10.00 – 16.00 WIB</span>
                      </div>
                    </div>
                    <div className="bg-surface p-2 rounded-xl inline-block border border-line mb-1.5">
                      {previewData.qr_png_base64 ? (
                        <img
                          src={`data:image/png;base64,${previewData.qr_png_base64}`}
                          alt="QR Code Voucher"
                          className="w-36 h-36 mx-auto rounded-lg"
                        />
                      ) : (
                        <div className="w-36 h-36 flex items-center justify-center bg-slate-100 text-ink-muted text-xs rounded-lg">
                          QR Code
                        </div>
                      )}
                    </div>
                    <p className="text-[11px] font-semibold text-brand-blue mb-2.5">
                      Tunjukkan QR Code ke kamera kasir
                    </p>
                    <div className="bg-emerald-50 border border-emerald-200 rounded-xl p-2.5 text-center">
                      <span className="text-[10px] text-emerald-800 font-semibold block uppercase tracking-wider mb-0.5">
                        Nomor Kode Voucher (Manual)
                      </span>
                      <div className="flex items-center justify-center gap-2">
                        <span className="font-mono text-lg font-extrabold text-emerald-700 tracking-wider">
                          {previewData.short_code}
                        </span>
                        <button
                          type="button"
                          onClick={() => copyShortCode(previewData.short_code)}
                          aria-label="Salin kode voucher"
                          className="min-w-[32px] min-h-[32px] flex items-center justify-center hover:bg-emerald-100 rounded-lg text-emerald-700 transition-colors cursor-pointer"
                        >
                          <Copy className="w-3.5 h-3.5" strokeWidth={1.5} />
                        </button>
                      </div>
                      {copied && (
                        <span className="text-[10px] text-emerald-700 font-semibold block">
                          Berhasil disalin
                        </span>
                      )}
                    </div>
                    <div className="mt-2.5 text-[11px] text-ink-secondary border-t border-slate-100 pt-2 flex justify-between">
                      <span className="font-bold text-ink">{previewData.staff_name}</span>
                      <span>{previewData.unit}</span>
                    </div>
                  </div>
                  <div className="bg-emerald-50 border border-emerald-200 rounded-xl p-2.5 text-[11px] text-emerald-800 text-center">
                    <span className="font-semibold">Keamanan Kriptografis:</span> Kode & QR berbeda setiap hari dan diverifikasi real-time server.
                  </div>
                </div>
              ) : null}
            </div>
            <div className="p-3.5 bg-surface border-t border-line shrink-0 flex items-center gap-2.5">
              <button
                type="button"
                onClick={() => window.print()}
                className="flex-1 min-h-[40px] py-2 px-3 rounded-xl text-xs font-semibold text-brand-blue bg-blue-50 hover:bg-blue-100 border border-blue-200 transition-colors flex items-center justify-center gap-1.5 cursor-pointer"
              >
                <Printer className="w-4 h-4" strokeWidth={1.5} />
                <span>Cetak / Print</span>
              </button>
              <button
                type="button"
                onClick={() => setPreviewModalOpen(false)}
                className="flex-1 min-h-[40px] py-2 px-3 rounded-xl text-xs font-semibold text-white bg-ink hover:bg-slate-800 transition-colors cursor-pointer"
              >
                Tutup Preview
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  )
}
