import React, { useEffect, useState } from 'react'
import {
  Users,
  Search,
  Plus,
  Edit2,
  Trash2,
  CheckCircle2,
  XCircle,
  Mail,
  Building2,
  IdCard,
  AlertCircle,
  X,
  Power,
  RefreshCw,
  Ticket,
  Copy,
  QrCode,
  Loader2,
  Printer,
  FileDown,
  Clock,
} from 'lucide-react'
import { QRCodeSVG } from 'qrcode.react'
import { api } from '../../services/api'
import { isSessionUnauthorized } from '../../services/authSession'
import { Staff, StaffVoucherData } from '../../types'
import { Card, Badge, StatCard, PageHeader } from '../../components/ui'

export default function AdminStaffPage() {
  const [staffList, setStaffList] = useState<Staff[]>([])
  const [loading, setLoading] = useState(true)
  const [search, setSearch] = useState('')
  const [statusFilter, setStatusFilter] = useState<'all' | 'active' | 'inactive'>('all')
  const [voucherFilter, setVoucherFilter] = useState<'all' | 'issued' | 'used' | 'unissued'>('all')

  // Modal State
  const [isModalOpen, setIsModalOpen] = useState(false)
  const [editingStaff, setEditingStaff] = useState<Staff | null>(null)
  const [infoModal, setInfoModal] = useState<{ title: string; message: string } | null>(null)
  const [formData, setFormData] = useState({
    nip: '',
    name: '',
    email: '',
    unit: '',
    is_active: true,
  })
  const [submitting, setSubmitting] = useState(false)
  const [errorMessage, setErrorMessage] = useState('')
  const [successToast, setSuccessToast] = useState('')

  // Voucher Card Popup State
  const [selectedStaffVoucher, setSelectedStaffVoucher] = useState<StaffVoucherData | null>(null)
  const [voucherModalOpen, setVoucherModalOpen] = useState(false)
  const [loadingVoucherModal, setLoadingVoucherModal] = useState(false)
  const [voucherCopied, setVoucherCopied] = useState(false)
  const [issuingVoucherId, setIssuingVoucherId] = useState<number | null>(null)

  const handleViewVoucherCard = async (staff: Staff) => {
    try {
      setLoadingVoucherModal(true)
      setVoucherModalOpen(true)
      const data = await api.admin.getStaffVoucher(staff.id)
      setSelectedStaffVoucher(data)
    } catch (err: any) {
      alert(err.message || 'Gagal memuat kartu voucher')
      setVoucherModalOpen(false)
    } finally {
      setLoadingVoucherModal(false)
    }
  }

  const handleIssueVoucher = async (staff: Staff) => {
    setVoucherModalOpen(true)
    setLoadingVoucherModal(true)
    setSelectedStaffVoucher(null)
    setVoucherCopied(false)
    setIssuingVoucherId(staff.id)

    try {
      const res = await api.admin.issueVoucher(staff.id)
      const todayStr = new Intl.DateTimeFormat('en-CA', {
        timeZone: 'Asia/Jakarta',
      }).format(new Date())

      setSelectedStaffVoucher({
        staff_id: staff.id,
        staff_name: staff.name,
        staff_email: staff.email,
        unit: staff.unit || 'Umum',
        voucher_id: res.voucher_id,
        date_str: todayStr,
        amount: 5000,
        status: 'issued',
        email_sent: res.email_queued,
        short_code: res.short_code_plaintext,
        qr_payload: res.qr_payload_plaintext,
        qr_png_base64: '',
        valid_hours: '10.00 - 16.00 WIB',
      })
      showToast(
        `Voucher untuk ${staff.name} berhasil diterbitkan${
          res.email_queued ? ' dan masuk antrean email' : ''
        }`
      )
      loadStaff(search)
    } catch (err: any) {
      alert(err.message || 'Gagal menerbitkan voucher')
      setVoucherModalOpen(false)
    } finally {
      setLoadingVoucherModal(false)
      setIssuingVoucherId(null)
    }
  }

  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setVoucherModalOpen(false)
    }
    if (voucherModalOpen) {
      window.addEventListener('keydown', handleKeyDown)
    }
    return () => window.removeEventListener('keydown', handleKeyDown)
  }, [voucherModalOpen])

  useEffect(() => {
    loadStaff()
  }, [])

  // Auto-polling live setiap 6 detik agar status voucher staf real-time terupdate saat di-scan di kasir
  useEffect(() => {
    const interval = setInterval(() => {
      if (isSessionUnauthorized()) {
        clearInterval(interval)
        return
      }
      if (!search) {
        loadStaff('', true)
      }
    }, 6000)
    return () => clearInterval(interval)
  }, [search])

  const loadStaff = async (query = '', silent = false) => {
    try {
      if (!silent) setLoading(true)
      const data = await api.admin.getStaff(query)
      setStaffList(data.staff || [])
    } catch (err: any) {
      if (!silent) setErrorMessage(err.message || 'Gagal memuat daftar dosen & staf')
    } finally {
      if (!silent) setLoading(false)
    }
  }

  const handleSearch = (e: React.FormEvent) => {
    e.preventDefault()
    loadStaff(search)
  }

  const handleOpenModal = (staff?: Staff) => {
    setErrorMessage('')
    if (staff) {
      setEditingStaff(staff)
      setFormData({
        nip: staff.nip || '',
        name: staff.name,
        email: staff.email,
        unit: staff.unit || '',
        is_active: staff.is_active,
      })
    } else {
      setEditingStaff(null)
      setFormData({
        nip: '',
        name: '',
        email: '',
        unit: '',
        is_active: true,
      })
    }
    setIsModalOpen(true)
  }

  const handleCloseModal = () => {
    setIsModalOpen(false)
    setEditingStaff(null)
  }

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    setSubmitting(true)
    setErrorMessage('')

    try {
      if (editingStaff) {
        await api.admin.updateStaff(editingStaff.id, formData)
        showToast('Data dosen / staf berhasil diperbarui')
      } else {
        await api.admin.createStaff(formData)
        showToast('Dosen / staf baru berhasil ditambahkan')
      }
      handleCloseModal()
      loadStaff(search)
    } catch (err: any) {
      setErrorMessage(err.message || 'Gagal menyimpan data')
    } finally {
      setSubmitting(false)
    }
  }

  const [resendingId, setResendingId] = useState<number | null>(null)

  const handleResend = async (id: number, name: string, emailSent?: boolean) => {
    if (emailSent) {
      if (!window.confirm('QR lama akan tidak berlaku. Lanjutkan?')) {
        return
      }
    }

    try {
      setResendingId(id)
      const res = await api.admin.resendVoucher(id)
      showToast(
        res.message ||
          `Voucher baru (QR Code & Nomor Kode) untuk ${name} berhasil dibuat ulang dan dikirimkan`
      )
      loadStaff(search)
    } catch (err: any) {
      alert(err.message || 'Gagal mengirim ulang voucher')
    } finally {
      setResendingId(null)
    }
  }

  const handleToggle = async (id: number) => {
    try {
      await api.admin.toggleStaff(id)
      setStaffList((prev) =>
        prev.map((s) => (s.id === id ? { ...s, is_active: !s.is_active } : s))
      )
      showToast('Status keaktifan staf berhasil diperbarui')
    } catch (err: any) {
      alert(err.message || 'Gagal mengubah status staf')
    }
  }

  const handleDelete = async (id: number, name: string) => {
    if (!window.confirm(`Hapus permanen dosen/staf "${name}"?`)) return

    try {
      await api.admin.deleteStaff(id)
      setStaffList((prev) => prev.filter((s) => s.id !== id))
      showToast('Data dosen / staf berhasil dihapus')
    } catch (err: any) {
      setInfoModal({
        title: 'Tidak Dapat Menghapus Staf',
        message: err.message || 'Gagal menghapus data',
      })
    }
  }

  const showToast = (msg: string) => {
    setSuccessToast(msg)
    setTimeout(() => setSuccessToast(''), 3500)
  }

  const handleExportTodayVouchers = () => {
    const headers = [
      'No',
      'Nama Dosen/Staf',
      'NIP',
      'Email Kampus',
      'Unit/Fakultas',
      'Status Keaktifan',
      'Status Voucher Hari Ini',
      'Nomor Kode Voucher',
      'Status Email',
      'Waktu Ditukar',
      'Stan Kantin',
    ]
    const rows = staffList.map((s, idx) => [
      idx + 1,
      `"${s.name.replace(/"/g, '""')}"`,
      `"${s.nip || '-'}"`,
      `"${s.email}"`,
      `"${s.unit || '-'}"`,
      s.is_active ? 'Aktif' : 'Nonaktif',
      s.today_voucher_status === 'used'
        ? 'Sudah Ditukar'
        : s.today_voucher_status === 'issued'
        ? 'Siap Pakai'
        : 'Belum Terbit',
      `"${s.today_voucher_code || '-'}"`,
      s.today_voucher_email_sent ? 'Terkirim' : 'Belum Terkirim',
      s.today_voucher_used_at
        ? new Date(s.today_voucher_used_at).toLocaleTimeString('id-ID', {
            hour: '2-digit',
            minute: '2-digit',
            timeZone: 'Asia/Jakarta',
          }) + ' WIB'
        : '-',
      `"${s.today_tenant_name || '-'}"`,
    ])
    const csvContent = '\uFEFF' + [headers.join(','), ...rows.map((r) => r.join(','))].join('\n')
    const blob = new Blob([csvContent], { type: 'text/csv;charset=utf-8;' })
    const url = URL.createObjectURL(blob)
    const link = document.createElement('a')
    link.setAttribute('href', url)
    link.setAttribute(
      'download',
      `rekap-voucher-upitra-${new Date().toISOString().split('T')[0]}.csv`
    )
    document.body.appendChild(link)
    link.click()
    document.body.removeChild(link)
    showToast('Rekapan voucher hari ini berhasil diexport ke CSV!')
  }

  const filteredStaff = staffList.filter((s) => {
    if (statusFilter === 'active' && !s.is_active) return false
    if (statusFilter === 'inactive' && s.is_active) return false
    if (voucherFilter === 'issued' && s.today_voucher_status !== 'issued') return false
    if (voucherFilter === 'used' && s.today_voucher_status !== 'used') return false
    if (voucherFilter === 'unissued' && (s.today_voucher_id || !s.is_active)) return false
    return true
  })

  const totalCount = staffList.length
  const activeCount = staffList.filter((s) => s.is_active).length
  const issuedCount = staffList.filter((s) => s.today_voucher_status === 'issued').length
  const usedCount = staffList.filter((s) => s.today_voucher_status === 'used').length
  const unissuedCount = staffList.filter((s) => s.is_active && !s.today_voucher_id).length

  return (
    <div className="space-y-6">
      {/* Toast Notification */}
      {successToast && (
        <div className="fixed top-20 right-6 z-50 bg-emerald-600 text-white px-4 py-3 rounded-xl shadow-lg flex items-center gap-2.5">
          <CheckCircle2 className="w-5 h-5" strokeWidth={1.5} />
          <span className="text-xs font-semibold">{successToast}</span>
        </div>
      )}

      {/* Header Bar */}
      <PageHeader
        periodLabel={`${totalCount} Penerima`}
        title="Manajemen Dosen & Staf"
        subtitle="Kelola daftar penerima voucher makan harian Rp5.000 Universitas Pignatelli Triputra."
        actions={
          <>
            <button
              type="button"
              onClick={handleExportTodayVouchers}
              title="Download file CSV rekap data staf penerima voucher hari ini beserta nomor kode & statusnya"
              className="min-h-[40px] inline-flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-surface hover:bg-emerald-50 text-emerald-700 border border-line hover:border-emerald-200 text-xs font-semibold transition-colors cursor-pointer"
            >
              <FileDown className="w-4 h-4" strokeWidth={1.5} />
              <span>Export CSV Hari Ini</span>
            </button>
            <button
              type="button"
              onClick={() => handleOpenModal()}
              className="min-h-[40px] inline-flex items-center justify-center gap-2 bg-brand-blue hover:bg-brand-blue-hover text-white text-xs font-semibold px-4 py-2 rounded-xl shadow-card transition-colors cursor-pointer"
            >
              <Plus className="w-4 h-4" strokeWidth={1.5} />
              <span>Tambah Dosen / Staf</span>
            </button>
          </>
        }
      />

      {/* Metric Highlights (4 columns) */}
      <div className="grid grid-cols-1 sm:grid-cols-2 xl:grid-cols-4 gap-4">
        <StatCard
          highlighted
          label="Total Dosen & Staf"
          value={totalCount}
          unit="orang"
          icon={Users}
          iconTone="blue"
          footerText={`${activeCount} staf aktif`}
        />
        <StatCard
          label="Siap Digunakan"
          value={issuedCount}
          unit="voucher"
          icon={Ticket}
          iconTone="indigo"
          valueClassName="text-brand-blue"
          footerText="Sudah terbit & siap scan"
        />
        <StatCard
          label="Sudah Ditukar"
          value={usedCount}
          unit="voucher"
          icon={CheckCircle2}
          iconTone="emerald"
          valueClassName="text-emerald-700"
          footerText="Terklaim di stan kantin"
        />
        <StatCard
          label="Belum Terbit"
          value={unissuedCount}
          unit="staf"
          icon={Clock}
          iconTone="amber"
          valueClassName="text-amber-700"
          footerText="Auto-terbit pukul 10:00 WIB"
        />
      </div>

      {/* Search & Filter Bar */}
      <Card padding="sm" className="space-y-3">
        <div className="flex flex-col md:flex-row items-stretch md:items-center justify-between gap-3">
          <form onSubmit={handleSearch} className="relative flex-1">
            <Search
              className="w-4 h-4 text-ink-muted absolute left-3.5 top-1/2 -translate-y-1/2"
              strokeWidth={1.5}
            />
            <input
              type="text"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="Cari nama, NIP, email, atau unit..."
              className="w-full min-h-[40px] bg-subtle border border-line rounded-xl pl-10 pr-4 py-2 text-xs text-ink placeholder-ink-muted focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue focus:bg-surface transition-colors"
            />
          </form>

          <div className="flex items-center gap-2 flex-wrap">
            {/* Status Tabs */}
            <div className="flex items-center bg-subtle p-1 rounded-xl border border-line text-xs">
              <button
                type="button"
                onClick={() => setStatusFilter('all')}
                className={`min-h-[34px] px-3 py-1 rounded-lg font-semibold transition-colors cursor-pointer ${
                  statusFilter === 'all'
                    ? 'bg-brand-blue text-white'
                    : 'text-ink-secondary hover:text-ink'
                }`}
              >
                Semua ({totalCount})
              </button>
              <button
                type="button"
                onClick={() => setStatusFilter('active')}
                className={`min-h-[34px] px-3 py-1 rounded-lg font-semibold transition-colors cursor-pointer ${
                  statusFilter === 'active'
                    ? 'bg-emerald-600 text-white'
                    : 'text-ink-secondary hover:text-ink'
                }`}
              >
                Aktif ({activeCount})
              </button>
              <button
                type="button"
                onClick={() => setStatusFilter('inactive')}
                className={`min-h-[34px] px-3 py-1 rounded-lg font-semibold transition-colors cursor-pointer ${
                  statusFilter === 'inactive'
                    ? 'bg-rose-600 text-white'
                    : 'text-ink-secondary hover:text-ink'
                }`}
              >
                Nonaktif ({totalCount - activeCount})
              </button>
            </div>

            <button
              type="button"
              onClick={() => loadStaff(search)}
              aria-label="Muat ulang daftar staf"
              title="Refresh data"
              className="min-w-[40px] min-h-[40px] flex items-center justify-center bg-surface hover:bg-slate-50 text-ink-secondary rounded-xl border border-line transition-colors cursor-pointer"
            >
              <RefreshCw
                className={`w-4 h-4 ${loading ? 'animate-spin' : ''}`}
                strokeWidth={1.5}
              />
            </button>
          </div>
        </div>

        {/* Quick Filter Status Voucher Hari Ini */}
        <div className="flex flex-wrap items-center gap-2 pt-2.5 border-t border-slate-100 text-xs">
          <span className="text-[11px] text-ink-muted font-semibold uppercase tracking-wider mr-1">
            Filter Voucher Hari Ini:
          </span>
          <button
            type="button"
            onClick={() => setVoucherFilter('all')}
            className={`min-h-[34px] px-3 py-1 rounded-lg font-semibold transition-colors cursor-pointer ${
              voucherFilter === 'all'
                ? 'bg-ink text-white'
                : 'bg-subtle text-ink-secondary hover:bg-slate-200/70'
            }`}
          >
            Semua Voucher
          </button>
          <button
            type="button"
            onClick={() => setVoucherFilter('issued')}
            className={`min-h-[34px] px-3 py-1 rounded-lg font-semibold transition-colors cursor-pointer border ${
              voucherFilter === 'issued'
                ? 'bg-brand-blue border-brand-blue text-white'
                : 'bg-blue-50 text-brand-blue hover:bg-blue-100 border-blue-200'
            }`}
          >
            Siap Pakai ({issuedCount})
          </button>
          <button
            type="button"
            onClick={() => setVoucherFilter('used')}
            className={`min-h-[34px] px-3 py-1 rounded-lg font-semibold transition-colors cursor-pointer border ${
              voucherFilter === 'used'
                ? 'bg-emerald-600 border-emerald-600 text-white'
                : 'bg-emerald-50 text-emerald-700 hover:bg-emerald-100 border-emerald-200'
            }`}
          >
            Sudah Ditukar ({usedCount})
          </button>
          <button
            type="button"
            onClick={() => setVoucherFilter('unissued')}
            className={`min-h-[34px] px-3 py-1 rounded-lg font-semibold transition-colors cursor-pointer border ${
              voucherFilter === 'unissued'
                ? 'bg-brand-gold border-brand-gold text-white'
                : 'bg-amber-50 text-amber-800 hover:bg-amber-100 border-amber-200'
            }`}
          >
            Belum Terbit ({unissuedCount})
          </button>
        </div>
      </Card>

      {/* Staff Table */}
      <Card padding="none" className="overflow-hidden">
        <div className="overflow-x-auto">
          <table className="w-full text-left border-collapse text-xs">
            <thead>
              <tr className="bg-subtle border-b border-line text-ink-secondary font-semibold uppercase tracking-wider text-[11px]">
                <th className="py-3.5 px-4">Nama Lengkap & NIP</th>
                <th className="py-3.5 px-4">Email Kampus (Outlook)</th>
                <th className="py-3.5 px-4">Unit / Fakultas</th>
                <th className="py-3.5 px-4 text-center">Status Master</th>
                <th className="py-3.5 px-4 text-center">Voucher Hari Ini</th>
                <th className="py-3.5 px-4 text-right">Aksi</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-slate-100">
              {loading ? (
                <tr>
                  <td colSpan={6} className="py-12 text-center text-ink-secondary">
                    <div className="inline-block w-6 h-6 border-2 border-brand-blue border-t-transparent rounded-full animate-spin mb-2"></div>
                    <p>Memuat data dosen dan staf...</p>
                  </td>
                </tr>
              ) : filteredStaff.length === 0 ? (
                <tr>
                  <td colSpan={6} className="py-12 text-center text-ink-secondary">
                    <Users className="w-8 h-8 mx-auto text-slate-300 mb-2" strokeWidth={1.5} />
                    <p className="font-semibold text-ink">
                      Tidak ada data dosen atau staf ditemukan.
                    </p>
                    <p className="text-[11px] text-ink-muted mt-1">
                      Coba sesuaikan kata kunci pencarian atau tambah staf baru.
                    </p>
                  </td>
                </tr>
              ) : (
                filteredStaff.map((staff) => (
                  <tr key={staff.id} className="hover:bg-subtle/80 transition-colors group">
                    {/* Name & NIP */}
                    <td className="py-3.5 px-4">
                      <div className="font-bold text-ink text-sm group-hover:text-brand-blue transition-colors">
                        {staff.name}
                      </div>
                      <div className="flex items-center gap-1.5 text-ink-muted font-mono text-[11px] mt-0.5">
                        <IdCard className="w-3.5 h-3.5 text-ink-muted" strokeWidth={1.5} />
                        {staff.nip ? (
                          staff.nip
                        ) : (
                          <span className="italic text-ink-muted">Tanpa NIP</span>
                        )}
                      </div>
                    </td>

                    {/* Email */}
                    <td className="py-3.5 px-4 text-ink-secondary">
                      <div className="flex items-center gap-1.5 font-mono text-[11px]">
                        <Mail className="w-3.5 h-3.5 text-brand-blue shrink-0" strokeWidth={1.5} />
                        <span className="truncate max-w-[220px]" title={staff.email}>
                          {staff.email}
                        </span>
                      </div>
                    </td>

                    {/* Unit / Faculty */}
                    <td className="py-3.5 px-4 text-ink-secondary">
                      <div className="flex items-center gap-1.5">
                        <Building2 className="w-3.5 h-3.5 text-ink-muted shrink-0" strokeWidth={1.5} />
                        <span>
                          {staff.unit || <span className="italic text-ink-muted">Umum</span>}
                        </span>
                      </div>
                    </td>

                    {/* Status Master */}
                    <td className="py-3.5 px-4 text-center">
                      {staff.is_active ? (
                        <Badge tone="emerald">
                          <CheckCircle2 className="w-3 h-3" strokeWidth={1.5} />
                          <span>Aktif</span>
                        </Badge>
                      ) : (
                        <Badge tone="slate">
                          <XCircle className="w-3 h-3" strokeWidth={1.5} />
                          <span>Nonaktif</span>
                        </Badge>
                      )}
                    </td>

                    {/* Status Voucher Hari Ini */}
                    <td className="py-3.5 px-4 text-center">
                      {staff.today_voucher_status === 'used' ? (
                        <div className="flex flex-col items-center gap-1">
                          <Badge tone="emerald">
                            <CheckCircle2 className="w-3 h-3" strokeWidth={1.5} />
                            <span>Terpakai di Stan</span>
                          </Badge>
                          {staff.today_tenant_name && (
                            <span
                              className="text-[11px] text-ink-secondary font-medium truncate max-w-[140px]"
                              title={staff.today_tenant_name}
                            >
                              {staff.today_tenant_name}
                            </span>
                          )}
                          {staff.today_voucher_used_at && (
                            <span className="text-[10px] text-ink-muted font-mono">
                              {new Date(staff.today_voucher_used_at).toLocaleTimeString('id-ID', {
                                hour: '2-digit',
                                minute: '2-digit',
                                timeZone: 'Asia/Jakarta',
                              })}{' '}
                              WIB
                            </span>
                          )}
                          <div className="flex items-center justify-center gap-1.5 mt-0.5">
                            <span className="font-mono text-xs font-bold text-ink bg-subtle border border-line px-2 py-0.5 rounded-lg tracking-wider">
                              {staff.today_voucher_code || 'VOUCHER'}
                            </span>
                            <button
                              type="button"
                              onClick={() => handleViewVoucherCard(staff)}
                              title="Lihat detail kartu voucher & QR Code"
                              className="min-h-[32px] inline-flex items-center gap-1 bg-subtle hover:bg-slate-200/70 text-ink px-2.5 py-1 rounded-lg text-[11px] font-semibold border border-line transition-colors cursor-pointer"
                            >
                              <QrCode className="w-3.5 h-3.5" strokeWidth={1.5} />
                              <span>Lihat QR</span>
                            </button>
                          </div>
                        </div>
                      ) : staff.today_voucher_status === 'issued' ? (
                        <div className="flex flex-col items-center gap-1.5">
                          <div className="flex items-center justify-center gap-1.5">
                            <span className="font-mono text-xs font-bold text-brand-blue bg-blue-50 border border-blue-200 px-2 py-0.5 rounded-lg tracking-wider">
                              {staff.today_voucher_code || 'VOUCHER'}
                            </span>
                            <button
                              type="button"
                              onClick={() => {
                                navigator.clipboard.writeText(staff.today_voucher_code || '')
                                showToast(`Kode ${staff.today_voucher_code} disalin!`)
                              }}
                              aria-label="Salin kode voucher"
                              title="Salin Nomor Kode"
                              className="min-w-[32px] min-h-[32px] flex items-center justify-center hover:bg-blue-50 rounded-lg text-brand-blue transition-colors cursor-pointer"
                            >
                              <Copy className="w-3.5 h-3.5" strokeWidth={1.5} />
                            </button>
                            <button
                              type="button"
                              onClick={() => handleViewVoucherCard(staff)}
                              title="Lihat QR Code & Kartu Voucher Dosen/Staf ini"
                              className="min-h-[32px] inline-flex items-center gap-1 bg-brand-blue hover:bg-brand-blue-hover text-white px-2.5 py-1 rounded-lg text-[11px] font-semibold transition-colors cursor-pointer"
                            >
                              <QrCode className="w-3.5 h-3.5" strokeWidth={1.5} />
                              <span>Lihat QR</span>
                            </button>
                          </div>

                          <div className="flex items-center justify-center gap-1 text-[11px]">
                            {staff.today_voucher_email_sent ? (
                              <span
                                className="inline-flex items-center gap-1 text-brand-blue font-semibold"
                                title="Voucher aktif & sudah terkirim ke email dosen/staf"
                              >
                                <Ticket className="w-3.5 h-3.5" strokeWidth={1.5} />
                                <span>Terkirim ke Email</span>
                              </span>
                            ) : (
                              <Badge tone="amber" title="Email belum terkirim. Klik tombol refresh untuk kirim ulang">
                                <AlertCircle className="w-3 h-3" strokeWidth={1.5} />
                                <span>Email Tertunda</span>
                              </Badge>
                            )}
                            <button
                              type="button"
                              onClick={() =>
                                handleResend(staff.id, staff.name, staff.today_voucher_email_sent)
                              }
                              disabled={resendingId === staff.id}
                              aria-label="Kirim ulang email voucher"
                              title="Buat ulang token & kirim ulang email voucher"
                              className="min-w-[30px] min-h-[30px] flex items-center justify-center hover:bg-slate-100 rounded-lg text-ink-secondary hover:text-brand-blue transition-colors cursor-pointer disabled:opacity-50"
                            >
                              <RefreshCw
                                className={`w-3.5 h-3.5 ${
                                  resendingId === staff.id ? 'animate-spin text-brand-blue' : ''
                                }`}
                                strokeWidth={1.5}
                              />
                            </button>
                          </div>
                        </div>
                      ) : staff.is_active ? (
                        <button
                          type="button"
                          onClick={() => handleIssueVoucher(staff)}
                          disabled={issuingVoucherId === staff.id}
                          title={`Terbitkan voucher hari ini untuk ${staff.name}`}
                          className="min-h-[32px] inline-flex items-center gap-1.5 bg-brand-blue hover:bg-brand-blue-hover text-white px-3 py-1.5 rounded-lg text-[11px] font-semibold transition-colors disabled:opacity-50 cursor-pointer"
                        >
                          {issuingVoucherId === staff.id ? (
                            <Loader2 className="w-3.5 h-3.5 animate-spin" strokeWidth={1.5} />
                          ) : (
                            <Ticket className="w-3.5 h-3.5" strokeWidth={1.5} />
                          )}
                          <span>
                            {issuingVoucherId === staff.id
                              ? 'Menerbitkan...'
                              : 'Terbitkan Voucher'}
                          </span>
                        </button>
                      ) : (
                        <span className="text-slate-300 text-xs">-</span>
                      )}
                    </td>

                    {/* Actions */}
                    <td className="py-3.5 px-4 text-right">
                      <div className="flex items-center justify-end gap-1.5">
                        <button
                          type="button"
                          onClick={() => handleToggle(staff.id)}
                          aria-label={staff.is_active ? `Nonaktifkan ${staff.name}` : `Aktifkan ${staff.name}`}
                          title={staff.is_active ? 'Nonaktifkan voucher' : 'Aktifkan voucher'}
                          className={`min-w-[40px] min-h-[40px] flex items-center justify-center rounded-xl border transition-colors cursor-pointer ${
                            staff.is_active
                              ? 'bg-amber-50 text-amber-700 border-amber-200 hover:bg-amber-100'
                              : 'bg-emerald-50 text-emerald-700 border-emerald-200 hover:bg-emerald-100'
                          }`}
                        >
                          <Power className="w-4 h-4" strokeWidth={1.5} />
                        </button>

                        <button
                          type="button"
                          onClick={() => handleOpenModal(staff)}
                          aria-label={`Ubah data ${staff.name}`}
                          title="Ubah data"
                          className="min-w-[40px] min-h-[40px] flex items-center justify-center rounded-xl bg-blue-50 text-brand-blue border border-blue-200 hover:bg-blue-100 transition-colors cursor-pointer"
                        >
                          <Edit2 className="w-4 h-4" strokeWidth={1.5} />
                        </button>

                        <button
                          type="button"
                          onClick={() => handleDelete(staff.id, staff.name)}
                          aria-label={`Hapus data ${staff.name}`}
                          title="Hapus data"
                          className="min-w-[40px] min-h-[40px] flex items-center justify-center rounded-xl bg-rose-50 text-rose-700 border border-rose-200 hover:bg-rose-100 transition-colors cursor-pointer"
                        >
                          <Trash2 className="w-4 h-4" strokeWidth={1.5} />
                        </button>
                      </div>
                    </td>
                  </tr>
                ))
              )}
            </tbody>
          </table>
        </div>
      </Card>

      {/* Modal Tambah / Edit */}
      {isModalOpen && (
        <div className="fixed inset-0 z-50 bg-slate-900/50 backdrop-blur-sm flex items-center justify-center p-4">
          <div className="bg-surface border border-line rounded-2xl max-w-md w-full shadow-2xl overflow-hidden">
            <div className="flex items-center justify-between px-6 py-4 border-b border-line bg-subtle">
              <h3 className="font-bold text-sm text-ink flex items-center gap-2">
                <Users className="w-4 h-4 text-brand-blue" strokeWidth={1.5} />
                <span>
                  {editingStaff ? `Ubah Data: ${editingStaff.name}` : 'Tambah Dosen & Staf Baru'}
                </span>
              </h3>
              <button
                type="button"
                onClick={handleCloseModal}
                aria-label="Tutup modal"
                className="min-w-[40px] min-h-[40px] flex items-center justify-center text-ink-muted hover:text-ink rounded-xl hover:bg-slate-100 transition-colors cursor-pointer"
              >
                <X className="w-4 h-4" strokeWidth={1.5} />
              </button>
            </div>

            <form onSubmit={handleSubmit} className="p-6 space-y-4">
              {errorMessage && (
                <div className="p-3 rounded-xl bg-rose-50 border border-rose-200 text-rose-700 text-xs flex items-center gap-2">
                  <AlertCircle className="w-4 h-4 shrink-0" strokeWidth={1.5} />
                  <span>{errorMessage}</span>
                </div>
              )}

              <div>
                <label className="block text-xs font-semibold text-ink mb-1.5">
                  Nama Lengkap & Gelar <span className="text-rose-500">*</span>
                </label>
                <input
                  type="text"
                  required
                  value={formData.name}
                  onChange={(e) => setFormData({ ...formData, name: e.target.value })}
                  placeholder="Contoh: Dr. Rina Kusuma, M.Kom."
                  className="w-full min-h-[42px] bg-subtle border border-line rounded-xl px-3.5 py-2 text-xs text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
                />
              </div>

              <div>
                <label className="block text-xs font-semibold text-ink mb-1.5">
                  Email Kampus (Akun Microsoft 365) <span className="text-rose-500">*</span>
                </label>
                <input
                  type="email"
                  required
                  value={formData.email}
                  onChange={(e) => setFormData({ ...formData, email: e.target.value })}
                  placeholder="nama@upitra.ac.id atau nama@student.upitra.ac.id"
                  className="w-full min-h-[42px] bg-subtle border border-line rounded-xl px-3.5 py-2 text-xs text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue font-mono"
                />
                <p className="text-[11px] text-ink-muted mt-1">
                  Email ini menerima voucher QR code otomatis setiap pagi pukul 10.00 WIB.
                </p>
              </div>

              <div className="grid grid-cols-2 gap-3">
                <div>
                  <label className="block text-xs font-semibold text-ink mb-1.5">
                    NIP / Nomor Pegawai
                  </label>
                  <input
                    type="text"
                    value={formData.nip}
                    onChange={(e) => setFormData({ ...formData, nip: e.target.value })}
                    placeholder="UPITRA-001"
                    className="w-full min-h-[42px] bg-subtle border border-line rounded-xl px-3.5 py-2 text-xs text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue font-mono"
                  />
                </div>

                <div>
                  <label className="block text-xs font-semibold text-ink mb-1.5">
                    Unit / Fakultas
                  </label>
                  <input
                    type="text"
                    value={formData.unit}
                    onChange={(e) => setFormData({ ...formData, unit: e.target.value })}
                    placeholder="FTI / Rektorat"
                    className="w-full min-h-[42px] bg-subtle border border-line rounded-xl px-3.5 py-2 text-xs text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
                  />
                </div>
              </div>

              <div className="pt-1">
                <label className="flex items-start gap-3 p-3 rounded-xl bg-blue-50/60 border border-blue-100 cursor-pointer hover:bg-blue-50 transition-colors">
                  <input
                    type="checkbox"
                    checked={formData.is_active}
                    onChange={(e) => setFormData({ ...formData, is_active: e.target.checked })}
                    className="mt-0.5 rounded border-slate-300 text-brand-blue focus:ring-brand-blue w-4 h-4"
                  />
                  <div>
                    <span className="text-xs font-bold text-ink block">
                      Aktif Menerima Voucher
                    </span>
                    <span className="text-[11px] text-ink-secondary block mt-0.5">
                      Staf otomatis mendapatkan voucher Rp5.000 setiap hari kerja.
                    </span>
                  </div>
                </label>
              </div>

              <div className="flex items-center justify-end gap-2.5 pt-4 border-t border-slate-100">
                <button
                  type="button"
                  onClick={handleCloseModal}
                  className="min-h-[40px] px-4 py-2 rounded-xl text-xs font-semibold text-ink-secondary hover:text-ink bg-subtle hover:bg-slate-200/70 border border-line transition-colors cursor-pointer"
                >
                  Batal
                </button>
                <button
                  type="submit"
                  disabled={submitting}
                  className="min-h-[40px] px-5 py-2 rounded-xl text-xs font-semibold text-white bg-brand-blue hover:bg-brand-blue-hover transition-colors disabled:opacity-50 cursor-pointer"
                >
                  {submitting
                    ? 'Menyimpan...'
                    : editingStaff
                    ? 'Simpan Perubahan'
                    : 'Tambahkan Staf'}
                </button>
              </div>
            </form>
          </div>
        </div>
      )}

      {/* Info / Restriction Modal */}
      {infoModal && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-slate-900/50 backdrop-blur-sm">
          <div className="bg-surface rounded-2xl max-w-md w-full shadow-2xl border border-line overflow-hidden">
            <div className="p-6">
              <div className="w-12 h-12 rounded-2xl bg-amber-50 border border-amber-200 flex items-center justify-center text-amber-600 mb-4 mx-auto">
                <AlertCircle className="w-6 h-6" strokeWidth={1.5} />
              </div>

              <h3 className="text-base font-bold text-ink text-center mb-2">{infoModal.title}</h3>

              <div className="bg-amber-50 border border-amber-200 rounded-xl p-3.5 mb-4">
                <p className="text-xs text-amber-900 leading-relaxed text-left whitespace-pre-line">
                  {infoModal.message}
                </p>
              </div>

              <div className="text-xs text-ink-secondary space-y-1.5 mb-5 bg-subtle p-3.5 rounded-xl border border-line">
                <p className="font-semibold text-ink">Mengapa ini terjadi?</p>
                <p>
                  Sistem menjaga <strong>integritas audit laporan keuangan</strong>. Jika staf yang pernah memiliki riwayat voucher dihapus permanen, rekapitulasi dana akan kehilangan data pemilik transaksi.
                </p>
                <p className="pt-1">
                  <strong>Solusi:</strong> Klik tombol{' '}
                  <span className="inline-flex items-center px-1.5 py-0.5 rounded bg-slate-200 text-ink font-semibold text-[10px]">
                    Power (Nonaktifkan)
                  </span>{' '}
                  agar staf tidak menerima voucher baru lagi.
                </p>
              </div>

              <button
                type="button"
                onClick={() => setInfoModal(null)}
                className="w-full min-h-[42px] py-2.5 px-4 rounded-xl text-xs font-semibold text-white bg-ink hover:bg-slate-800 transition-colors cursor-pointer"
              >
                Saya Mengerti
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Modal Kartu Voucher Dosen & Tendik (QR Code & Serial Number) */}
      {voucherModalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center p-3 sm:p-4 bg-slate-900/50 backdrop-blur-sm overflow-y-auto"
          onClick={() => setVoucherModalOpen(false)}
        >
          <style>{`
            @media print {
              body * { visibility: hidden !important; }
              #printable-voucher-card, #printable-voucher-card * { visibility: visible !important; }
              #printable-voucher-card {
                position: fixed !important;
                left: 50% !important;
                top: 50% !important;
                transform: translate(-50%, -50%) !important;
                width: 340px !important;
                border: 2px dashed #2563EB !important;
                padding: 16px !important;
                background: white !important;
                box-shadow: none !important;
              }
            }
          `}</style>

          <div
            className="relative bg-surface rounded-2xl max-w-sm w-full my-auto shadow-2xl border border-line flex flex-col max-h-[90vh] overflow-hidden"
            onClick={(e) => e.stopPropagation()}
          >
            <button
              type="button"
              onClick={() => setVoucherModalOpen(false)}
              aria-label="Tutup kartu voucher"
              className="absolute top-2.5 right-2.5 w-9 h-9 rounded-full bg-white/15 hover:bg-white/25 text-white flex items-center justify-center transition-colors z-50 cursor-pointer"
              title="Tutup (Esc)"
            >
              <X className="w-5 h-5" strokeWidth={1.5} />
            </button>

            <div className="bg-brand-blue px-5 py-3.5 pr-12 text-white flex items-center justify-between shrink-0">
              <div className="flex items-center gap-2.5">
                <div className="w-8 h-8 rounded-lg bg-white/20 flex items-center justify-center font-extrabold text-xs">
                  UP
                </div>
                <div>
                  <h3 className="font-bold text-xs leading-tight">Voucher Dosen & Tendik</h3>
                  <p className="text-[11px] text-blue-100">Universitas Pignatelli Triputra</p>
                </div>
              </div>
            </div>

            <div className="p-4 overflow-y-auto space-y-3 bg-subtle">
              {loadingVoucherModal ? (
                <div className="py-12 text-center text-ink-secondary">
                  <Loader2 className="w-7 h-7 animate-spin mx-auto text-brand-blue mb-2" strokeWidth={1.5} />
                  <p className="text-xs font-semibold">Memuat kartu voucher & QR Code...</p>
                </div>
              ) : selectedStaffVoucher ? (
                <div className="space-y-3">
                  <div
                    id="printable-voucher-card"
                    className="bg-surface border-2 border-dashed border-blue-300 rounded-2xl p-4 text-center shadow-card"
                  >
                    <div className="flex items-center justify-between border-b border-slate-100 pb-2.5 mb-2.5 text-xs">
                      <div className="text-left">
                        <span className="text-[10px] text-ink-muted font-semibold block uppercase tracking-wider">
                          Subsidi Kampus
                        </span>
                        <span className="font-extrabold text-brand-blue text-sm">
                          Rp {selectedStaffVoucher.amount.toLocaleString('id-ID')}
                        </span>
                      </div>
                      <div className="text-right">
                        <span className="text-[10px] text-ink-muted font-semibold block uppercase tracking-wider">
                          Jam Berlaku
                        </span>
                        <span className="font-bold text-ink text-xs">
                          {selectedStaffVoucher.valid_hours}
                        </span>
                      </div>
                    </div>

                    <div className="bg-surface p-2 rounded-xl inline-block border border-line mb-1.5">
                      {selectedStaffVoucher.qr_payload ? (
                        <QRCodeSVG
                          value={selectedStaffVoucher.qr_payload}
                          size={144}
                          level="M"
                          className="w-36 h-36 mx-auto rounded-lg"
                        />
                      ) : selectedStaffVoucher.qr_png_base64 ? (
                        <img
                          src={`data:image/png;base64,${selectedStaffVoucher.qr_png_base64}`}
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
                      Tunjukkan QR Code ke kamera kasir stan
                    </p>

                    <div className="bg-emerald-50 border border-emerald-200 rounded-xl p-2.5 text-center">
                      <span className="text-[10px] text-emerald-800 font-semibold block uppercase tracking-wider mb-0.5">
                        Nomor Kode Voucher (Manual)
                      </span>
                      <div className="flex items-center justify-center gap-2">
                        <span className="font-mono text-lg font-extrabold text-emerald-700 tracking-wider">
                          {selectedStaffVoucher.short_code}
                        </span>
                        <button
                          type="button"
                          onClick={() => {
                            navigator.clipboard.writeText(selectedStaffVoucher.short_code)
                            setVoucherCopied(true)
                            setTimeout(() => setVoucherCopied(false), 2000)
                          }}
                          aria-label="Salin kode voucher"
                          className="min-w-[32px] min-h-[32px] flex items-center justify-center hover:bg-emerald-100 rounded-lg text-emerald-700 transition-colors cursor-pointer"
                          title="Salin Nomor Kode"
                        >
                          <Copy className="w-3.5 h-3.5" strokeWidth={1.5} />
                        </button>
                      </div>
                      {voucherCopied && (
                        <span className="text-[10px] text-emerald-700 font-semibold block">
                          Berhasil disalin
                        </span>
                      )}
                      <span className="text-[10px] text-emerald-700/80 block mt-0.5">
                        Kasir dapat menginput kode di atas jika kamera bermasalah
                      </span>
                    </div>

                    <div className="mt-2.5 text-[11px] text-ink-secondary border-t border-slate-100 pt-2 flex justify-between">
                      <span className="font-bold text-ink">{selectedStaffVoucher.staff_name}</span>
                      <span>{selectedStaffVoucher.unit || 'UPITRA'}</span>
                    </div>
                  </div>

                  <div className="bg-surface border border-line rounded-xl p-3 text-[11px] space-y-1.5 text-ink-secondary">
                    <div className="flex justify-between">
                      <span className="text-ink-muted">Nama Penerima:</span>
                      <span className="font-bold text-ink">{selectedStaffVoucher.staff_name}</span>
                    </div>
                    <div className="flex justify-between">
                      <span className="text-ink-muted">Email:</span>
                      <span className="font-mono text-ink text-[10px]">
                        {selectedStaffVoucher.staff_email}
                      </span>
                    </div>
                    <div className="flex justify-between">
                      <span className="text-ink-muted">Unit / Fakultas:</span>
                      <span className="font-medium text-ink">
                        {selectedStaffVoucher.unit || 'Umum'}
                      </span>
                    </div>
                    <div className="flex justify-between border-t border-slate-100 pt-1.5 mt-1.5">
                      <span className="text-ink-muted">Status Voucher:</span>
                      <span className="font-bold text-emerald-700">
                        {selectedStaffVoucher.status === 'used'
                          ? `Sudah Terpakai ${
                              selectedStaffVoucher.tenant_name
                                ? `di ${selectedStaffVoucher.tenant_name}`
                                : 'di Stan'
                            }`
                          : 'Aktif / Siap Pakai'}
                      </span>
                    </div>
                    {selectedStaffVoucher.status === 'used' && selectedStaffVoucher.used_at && (
                      <div className="flex justify-between text-[10px]">
                        <span className="text-ink-muted">Waktu Scan:</span>
                        <span className="font-mono text-ink-secondary">
                          {new Date(selectedStaffVoucher.used_at).toLocaleTimeString('id-ID', {
                            hour: '2-digit',
                            minute: '2-digit',
                            timeZone: 'Asia/Jakarta',
                          })}{' '}
                          WIB
                        </span>
                      </div>
                    )}
                  </div>

                  <div className="bg-emerald-50 border border-emerald-200 rounded-xl p-2.5 text-[11px] text-emerald-800 text-center">
                    <span className="font-semibold">Keamanan Kriptografis:</span> Kode & QR berbeda setiap hari & diverifikasi real-time server.
                  </div>
                </div>
              ) : null}
            </div>

            <div className="p-3.5 bg-surface border-t border-line shrink-0 flex items-center gap-2.5">
              <button
                type="button"
                onClick={() => window.print()}
                className="flex-1 min-h-[40px] py-2 px-3 rounded-xl text-xs font-semibold text-brand-blue bg-blue-50 hover:bg-blue-100 border border-blue-200 transition-colors flex items-center justify-center gap-1.5 cursor-pointer"
                title="Cetak kartu voucher fisik untuk staf"
              >
                <Printer className="w-4 h-4" strokeWidth={1.5} />
                <span>Cetak / Print Kartu</span>
              </button>
              <button
                type="button"
                onClick={() => setVoucherModalOpen(false)}
                className="flex-1 min-h-[40px] py-2 px-3 rounded-xl text-xs font-semibold text-white bg-ink hover:bg-slate-800 transition-colors cursor-pointer"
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
