import React, { useEffect, useState } from 'react'
import { useOutletContext, useSearchParams } from 'react-router-dom'
import {
  HandCoins,
  Calendar,
  CreditCard,
  User,
  CheckCircle2,
  XCircle,
  RefreshCw,
  Download,
  Clock,
  Ticket,
  Coins,
  X,
  Landmark,
  AlertTriangle,
  History,
  Copy,
  FileDown,
  Paperclip,
  Trash2,
} from 'lucide-react'
import { api } from '../../services/api'
import { ALLOWED_IMAGE_TYPES, compressImageFile } from '../../services/imageCompression'
import { isSessionUnauthorized } from '../../services/authSession'
import {
  FinanceLedgerResponse,
  FinanceTenantBreakdownResponse,
  FinanceTenantDetailData,
  FinanceTenantPayoutHistoryItem,
} from '../../types'
import { Card, Badge, PageHeader } from '../../components/ui'
import { KpiCard } from '../../components/ui/KpiCard'
import { StatusPill } from '../../components/ui/StatusPill'
import { ProofModal } from '../../components/ProofModal'
import type { FinanceOutletContext } from './FinanceLayout'
import {
  FOCUS_TARGET_EVENT,
  FocusTarget,
  clearFocusTarget,
  highlightAndScroll,
  peekFocusTarget,
} from '../../utils/focusTarget'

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

const formatDateLabel = (dateStr: string) => {
  const d = new Date(`${dateStr}T12:00:00+07:00`)
  if (Number.isNaN(d.getTime())) return dateStr
  return new Intl.DateTimeFormat('id-ID', {
    timeZone: 'Asia/Jakarta',
    weekday: 'short',
    day: 'numeric',
    month: 'short',
    year: 'numeric',
  }).format(d)
}

const formatDateTimeWib = (iso: string | null | undefined) => {
  if (!iso) return '-'
  const d = new Date(iso)
  if (Number.isNaN(d.getTime())) return '-'
  return new Intl.DateTimeFormat('id-ID', {
    timeZone: 'Asia/Jakarta',
    day: 'numeric',
    month: 'short',
    year: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  }).format(d) + ' WIB'
}

const formatCountdown = (seconds: number) => {
  const s = Math.max(0, Math.floor(seconds))
  const m = Math.floor(s / 60)
  const r = s % 60
  return `${String(m).padStart(2, '0')}:${String(r).padStart(2, '0')}`
}

const historyStatusLabel = (status: string) => {
  switch (status) {
    case 'transferred':
    case 'confirmed':
      return 'Cair'
    case 'pending':
      return 'Menunggu konfirmasi'
    case 'disputed':
      return 'Disanggah'
    case 'cancelled':
      return 'Dibatalkan'
    default:
      return status
  }
}

const historyStatusTone = (
  status: string
): 'emerald' | 'amber' | 'rose' | 'slate' => {
  if (status === 'transferred' || status === 'confirmed') return 'emerald'
  if (status === 'pending') return 'amber'
  if (status === 'disputed') return 'rose'
  return 'slate'
}

export default function FinancePayoutsPage() {
  const outletCtx = useOutletContext<FinanceOutletContext>() || {}
  const role = outletCtx.role
  const demoMode = Boolean(outletCtx.demoMode)
  const isAdmin = role === 'admin'
  const [searchParams] = useSearchParams()
  const [activeTab, setActiveTab] = useState<'payouts' | 'breakdown' | 'ledger'>('payouts')
  const [data, setData] = useState<any>(null)
  const [loading, setLoading] = useState(true)
  const [date, setDate] = useState(() => getWibDateStr())
  const [claimingId, setClaimingId] = useState<number | null>(null)
  const [downloadingId, setDownloadingId] = useState<number | null>(null)
  const [verifyingBankId, setVerifyingBankId] = useState<number | null>(null)
  const [cancellingPayoutId, setCancellingPayoutId] = useState<number | null>(null)
  const [approvingManualId, setApprovingManualId] = useState<number | null>(null)
  const [successToast, setSuccessToast] = useState('')
  const [confirmTarget, setConfirmTarget] = useState<
    | {
        kind: 'manual'
        payoutId: number
        tenantId?: number
        tenantName: string
        amount: number
        bankName?: string
        bankAccount?: string
        ownerName?: string
      }
    | {
        kind: 'claim'
        tenantId: number
        tenantName: string
        amount: number
        bankName?: string
        bankAccount?: string
        ownerName?: string
      }
    | null
  >(null)
  const [confirmStep, setConfirmStep] = useState<1 | 2>(1)
  const [confirmChecks, setConfirmChecks] = useState({
    transferred: false,
    amountMatch: false,
  })
  const [confirmRef, setConfirmRef] = useState('')
  const [confirmNote, setConfirmNote] = useState('')
  const [confirmDate, setConfirmDate] = useState(() => getWibDateStr())
  const [confirmProof, setConfirmProof] = useState<{
    dataUrl: string
    mime: string
    name: string
  } | null>(null)
  const [confirmProofError, setConfirmProofError] = useState('')
  const [confirmDragOver, setConfirmDragOver] = useState(false)
  const [confirmSubmitting, setConfirmSubmitting] = useState(false)
  const [confirmSuccess, setConfirmSuccess] = useState<{
    tenantName: string
    amount: number
    referenceNo: string
    completedAt: string
  } | null>(null)
  const proofInputRef = React.useRef<HTMLInputElement | null>(null)
  const [proofModal, setProofModal] = useState<{
    proofData: string
    referenceNo?: string
    transferDate?: string
  } | null>(null)
  const CONFIRM_MAX_PROOF_BYTES = 2 * 1024 * 1024

  // State Rincian per Stan & Log Keuangan / Buku Besar
  const [periodMode, setPeriodMode] = useState<'day' | 'week' | 'month' | 'range'>('month')
  const [rangeStart, setRangeStart] = useState(() => getWibDateStr())
  const [rangeEnd, setRangeEnd] = useState(() => getWibDateStr())
  const [breakdownData, setBreakdownData] = useState<FinanceTenantBreakdownResponse | null>(null)
  const [breakdownLoading, setBreakdownLoading] = useState(false)
  const [ledgerData, setLedgerData] = useState<FinanceLedgerResponse | null>(null)
  const [ledgerLoading, setLedgerLoading] = useState(false)

  // Panel rincian per stan
  const [selectedTenantId, setSelectedTenantId] = useState<number | null>(null)
  const [detail, setDetail] = useState<FinanceTenantDetailData | null>(null)
  const [detailLoading, setDetailLoading] = useState(false)
  const [detailError, setDetailError] = useState<string | null>(null)
  const [selectedDates, setSelectedDates] = useState<string[]>([])
  const [claimingMulti, setClaimingMulti] = useState(false)
  const [pendingAction, setPendingAction] = useState<'reset' | 'cancel' | null>(null)
  const [nowTick, setNowTick] = useState(() => Date.now())
  const [detailFetchedAt, setDetailFetchedAt] = useState(() => Date.now())
  const pendingPanelFocusRef = React.useRef<{
    payoutId?: string
    tenantId?: number
  } | null>(null)

  useEffect(() => {
    loadPayouts(date)
    if (selectedTenantId !== null) {
      void loadDetail(selectedTenantId, date, { resetSelection: true })
    }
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
      const pendingCount =
        res.pendingBankChangesCount ??
        (res.payouts || []).filter((p) => p.bankChangePending).length
      const expiredPendingCount =
        res.expiredPendingCount ??
        (res.payouts || []).filter((p) => p.isExpiredPending).length
      window.dispatchEvent(
        new CustomEvent('finance-pending-bank', { detail: { count: pendingCount } })
      )
      window.dispatchEvent(
        new CustomEvent('finance-pending-expired', {
          detail: { count: expiredPendingCount },
        })
      )
    } catch (err) {
      console.error('Failed to load payouts', err)
    } finally {
      if (!silent) setLoading(false)
    }
  }

  // Hitung mundur pending berjalan tiap detik selama panel terbuka.
  useEffect(() => {
    if (!detail?.pending) return
    const interval = setInterval(() => setNowTick(Date.now()), 1000)
    return () => clearInterval(interval)
  }, [detail?.pending])

  // Segarkan detail stan tiap 5 detik untuk tanggal hari ini.
  useEffect(() => {
    if (selectedTenantId === null || date !== getWibDateStr()) return
    const interval = setInterval(() => {
      if (isSessionUnauthorized()) {
        clearInterval(interval)
        return
      }
      void loadDetail(selectedTenantId, date, { silent: true })
    }, 5000)
    return () => clearInterval(interval)
  }, [selectedTenantId, date])

  const candidateDateList = (d: FinanceTenantDetailData): string[] => {
    const list = d.arrears.map((a) => a.date)
    if (d.today.count > 0 && !list.includes(d.date)) list.push(d.date)
    return list
  }

  const loadDetail = async (
    tenantId: number,
    selectedDate: string,
    opts?: { silent?: boolean; resetSelection?: boolean }
  ) => {
    try {
      if (!opts?.silent) setDetailLoading(true)
      setDetailError(null)
      const res = await api.finance.getTenantDetail(tenantId, selectedDate)
      setDetail(res)
      setDetailFetchedAt(Date.now())
      setNowTick(Date.now())
      if (!opts?.silent || opts?.resetSelection) {
        const candidates = candidateDateList(res)
        const todayStr = getWibDateStr()
        const beforeCutoff =
          res.date === todayStr && getWibHour() < 16
        setSelectedDates(
          candidates.filter((d) => !(d === res.date && beforeCutoff))
        )
      }
    } catch (err: any) {
      if (!opts?.silent) {
        setDetail(null)
        setDetailError(err?.message || 'Gagal memuat rincian stan.')
      }
    } finally {
      if (!opts?.silent) setDetailLoading(false)
    }
  }

  const selectTenant = (tenantId: number) => {
    setSelectedTenantId(tenantId)
    setDetail(null)
    setSelectedDates([])
    setDetailError(null)
    void loadDetail(tenantId, date, { resetSelection: true })
  }

  const closeDetail = () => {
    setSelectedTenantId(null)
    setDetail(null)
    setDetailError(null)
    setSelectedDates([])
  }

  useEffect(() => {
    const qTenant = Number(searchParams.get('tenant'))
    if (qTenant > 0 && !Number.isNaN(qTenant)) {
      selectTenant(qTenant)
    }
  }, [searchParams])

  const loadBreakdownAndLedger = async () => {
    const params =
      periodMode === 'range'
        ? { mode: periodMode, dari: rangeStart, sampai: rangeEnd }
        : { mode: periodMode, tanggal: date }
    if (activeTab === 'breakdown') {
      try {
        setBreakdownLoading(true)
        const res = await api.finance.getTenantBreakdown(params)
        setBreakdownData(res)
      } catch (err) {
        console.error('Failed to load breakdown', err)
      } finally {
        setBreakdownLoading(false)
      }
    } else if (activeTab === 'ledger') {
      try {
        setLedgerLoading(true)
        const res = await api.finance.getLedger(params)
        setLedgerData(res)
      } catch (err) {
        console.error('Failed to load ledger', err)
      } finally {
        setLedgerLoading(false)
      }
    }
  }

  useEffect(() => {
    if (activeTab !== 'payouts') {
      void loadBreakdownAndLedger()
    }
  }, [activeTab, periodMode, date, rangeStart, rangeEnd])

  const handleVerifyBank = async (tenantId: number, tenantName: string) => {
    if (!window.confirm(`Verifikasi dan setujui perubahan rekening bank stan "${tenantName}"?`)) return
    try {
      setVerifyingBankId(tenantId)
      await api.finance.verifyBank(tenantId)
      setSuccessToast(`Rekening "${tenantName}" telah diverifikasi`)
      setTimeout(() => setSuccessToast(''), 3500)
      await loadPayouts(date, true)
      if (selectedTenantId === tenantId) {
        await loadDetail(tenantId, date, { silent: true })
      }
    } catch (err: any) {
      alert(err?.message || 'Gagal memverifikasi rekening.')
    } finally {
      setVerifyingBankId(null)
    }
  }

  const handleRejectBank = async (tenantId: number, tenantName: string) => {
    if (!window.confirm(`Tolak dan batalkan perubahan rekening bank stan "${tenantName}"?`)) return
    try {
      setVerifyingBankId(tenantId)
      await api.finance.rejectBank(tenantId)
      setSuccessToast(`Rekening "${tenantName}" telah ditolak`)
      setTimeout(() => setSuccessToast(''), 3500)
      await loadPayouts(date, true)
      if (selectedTenantId === tenantId) {
        await loadDetail(tenantId, date, { silent: true })
      }
    } catch (err: any) {
      alert(err?.message || 'Gagal menolak rekening.')
    } finally {
      setVerifyingBankId(null)
    }
  }

  const isPendingApprovalStatus = (status: string | null | undefined) =>
    status === 'pending' || status === 'pending_approval' || status === 'diajukan'

  const handleApprovePendingPayout = (tenantId: number) => {
    selectTenant(tenantId)
    window.setTimeout(() => {
      document
        .getElementById('tenant-detail-panel')
        ?.scrollIntoView({ behavior: 'smooth', block: 'start' })
    }, 100)
  }

  const buildDefaultTransferNote = (dateStr: string) => {
    const months = ['Jan', 'Feb', 'Mar', 'Apr', 'Mei', 'Jun', 'Jul', 'Agu', 'Sep', 'Okt', 'Nov', 'Des']
    const [yStr, mStr] = (dateStr || getWibDateStr()).split('-')
    const mIdx = Math.max(0, Math.min(11, (parseInt(mStr, 10) || 1) - 1))
    return `Pencairan voucher ${months[mIdx]} ${yStr || '2026'}`
  }

  const buildSuggestedRef = (dateStr: string) => {
    const compact = (dateStr || getWibDateStr()).replace(/-/g, '')
    const transferredCount = Array.isArray(data?.payouts)
      ? data.payouts.filter((p: any) => p.payoutStatus === 'transferred' || p.transferred).length
      : 0
    return `TRX-${compact}-${String(transferredCount + 1).padStart(3, '0')}`
  }

  const openConfirmPayout = (
    target:
      | {
          kind: 'manual'
          payoutId: number
          tenantId?: number
          tenantName: string
          amount: number
          bankName?: string
          bankAccount?: string
          ownerName?: string
        }
      | {
          kind: 'claim'
          tenantId: number
          tenantName: string
          amount: number
          bankName?: string
          bankAccount?: string
          ownerName?: string
        }
  ) => {
    const matchedRow = Array.isArray(data?.payouts)
      ? data.payouts.find(
          (p: any) =>
            (target.kind === 'claim' && p.id === target.tenantId) ||
            (target.kind === 'manual' &&
              (p.payoutId === target.payoutId ||
                (target.tenantId && p.id === target.tenantId))) ||
            p.name === target.tenantName
        )
      : null
    const matchedDetail =
      detail &&
      ((target.kind === 'claim' && detail.tenant.id === target.tenantId) ||
        (target.kind === 'manual' && detail.pending?.id === target.payoutId) ||
        detail.tenant.name === target.tenantName)
        ? detail.tenant
        : null

    const todayWib = getWibDateStr()
    setConfirmTarget({
      ...target,
      bankName: target.bankName || matchedRow?.bankName || matchedDetail?.bankName || '-',
      bankAccount: target.bankAccount || matchedRow?.bankAccount || matchedDetail?.bankAccount || '-',
      ownerName: target.ownerName || matchedRow?.owner || matchedDetail?.owner || target.tenantName,
    })
    setConfirmSuccess(null)
    setConfirmStep(1)
    setConfirmChecks({ transferred: false, amountMatch: false })
    setConfirmRef(buildSuggestedRef(todayWib))
    setConfirmNote(buildDefaultTransferNote(date || todayWib))
    setConfirmDate(todayWib)
    setConfirmProof(null)
    setConfirmProofError('')
    setConfirmDragOver(false)
  }

  const closeConfirmPayout = () => {
    if (confirmSubmitting) return
    setConfirmTarget(null)
    setConfirmSuccess(null)
    setConfirmStep(1)
    setConfirmDragOver(false)
  }

  const handleConfirmProofChange = async (file: File | null) => {
    setConfirmProofError('')
    if (!file) {
      setConfirmProof(null)
      return
    }
    if (!ALLOWED_IMAGE_TYPES.includes(file.type)) {
      setConfirmProof(null)
      setConfirmProofError('Format bukti harus PNG, JPG/JPEG, atau WebP.')
      return
    }
    try {
      const compressed = await compressImageFile(file, CONFIRM_MAX_PROOF_BYTES)
      if (compressed.size > CONFIRM_MAX_PROOF_BYTES) {
        setConfirmProof(null)
        setConfirmProofError('Ukuran bukti transfer melebihi 2 MB.')
        return
      }
      const dataUrl = await new Promise<string>((resolve, reject) => {
        const reader = new FileReader()
        reader.onload = () => resolve(String(reader.result || ''))
        reader.onerror = () => reject(new Error('Gagal membaca berkas bukti.'))
        reader.readAsDataURL(compressed)
      })
      if (!dataUrl.startsWith('data:image/')) {
        setConfirmProof(null)
        setConfirmProofError('Berkas bukti bukan gambar yang valid.')
        return
      }
      setConfirmProof({
        dataUrl,
        mime: compressed.type || file.type,
        name: compressed.name || file.name,
      })
    } catch (err: any) {
      setConfirmProof(null)
      setConfirmProofError(err?.message || 'Gagal memproses bukti transfer.')
    }
  }

  const submitConfirmPayout = async () => {
    if (!confirmTarget || confirmSubmitting) return
    if (!confirmChecks.transferred || !confirmChecks.amountMatch) {
      alert('Harap centang seluruh pernyataan konfirmasi terlebih dahulu.')
      return
    }
    const ref = confirmRef.trim()
    if (!ref) {
      alert('Nomor referensi transfer wajib diisi.')
      return
    }
    if (!confirmDate) {
      alert('Tanggal transfer wajib diisi.')
      return
    }
    if (!confirmProof) {
      setConfirmProofError('Bukti transfer wajib diunggah sebelum mengirim.')
      return
    }
    setConfirmSubmitting(true)
    let claimedPayoutId: number | null =
      confirmTarget.kind === 'manual' ? confirmTarget.payoutId : null
    try {
      if (confirmTarget.kind === 'manual') {
        setApprovingManualId(confirmTarget.payoutId)
      } else {
        setClaimingId(confirmTarget.tenantId)
        const claimed = await api.finance.claimPayout(confirmTarget.tenantId, date)
        claimedPayoutId = claimed.payoutId
      }
      if (!claimedPayoutId) throw new Error('Data payout tidak ditemukan.')
      await api.finance.approveManual(claimedPayoutId, {
        reference_no: ref,
        transfer_date: confirmDate,
        proof_data: confirmProof.dataUrl,
        proof_mime: confirmProof.mime,
      })
      const completedAt = formatDateTimeWib(new Date().toISOString()).replace(/\./g, ':')
      setConfirmSuccess({
        tenantName: confirmTarget.tenantName,
        amount: confirmTarget.amount,
        referenceNo: ref,
        completedAt,
      })
      setConfirmStep(2)
      setSuccessToast(`Dana berhasil ditransfer ke ${confirmTarget.tenantName}`)
      setTimeout(() => setSuccessToast(''), 4000)
      await loadPayouts(date, true)
      if (selectedTenantId !== null) {
        await loadDetail(selectedTenantId, date, { silent: true })
      }
    } catch (err: any) {
      alert(
        err?.message ||
          `Gagal mengonfirmasi pencairan untuk "${confirmTarget.tenantName}".`
      )
      await loadPayouts(date, true)
      if (selectedTenantId !== null) {
        await loadDetail(selectedTenantId, date, { silent: true })
      }
    } finally {
      setConfirmSubmitting(false)
      setApprovingManualId(null)
      setClaimingId(null)
    }
  }

  const handleApproveManual = (
    payoutId: number,
    tenantName: string,
    amount?: number,
    extra?: { tenantId?: number; bankName?: string; bankAccount?: string; ownerName?: string }
  ) => {
    openConfirmPayout({
      kind: 'manual',
      payoutId,
      tenantId: extra?.tenantId,
      tenantName,
      amount: amount ?? detail?.pending?.amount ?? 0,
      bankName: extra?.bankName,
      bankAccount: extra?.bankAccount,
      ownerName: extra?.ownerName,
    })
  }

  const handleRejectPendingPayout = async (
    payoutId: number | null | undefined,
    tenantName: string
  ) => {
    if (!payoutId) {
      alert('Data payout tidak ditemukan.')
      return
    }
    const reason = window.prompt(
      `Tolak / batalkan pencairan pending untuk "${tenantName}". Tulis alasan:`,
      'Ditolak Biro Keuangan.'
    )
    if (reason === null) return
    if (!reason.trim()) {
      alert('Alasan penolakan wajib diisi.')
      return
    }
    try {
      setCancellingPayoutId(payoutId)
      await api.finance.cancelPayout(payoutId, reason.trim())
      setSuccessToast(`Pencairan "${tenantName}" telah ditolak`)
      setTimeout(() => setSuccessToast(''), 3500)
      await loadPayouts(date, true)
      if (selectedTenantId !== null) {
        await loadDetail(selectedTenantId, date, { silent: true })
      }
    } catch (err: any) {
      alert(err?.message || 'Gagal menolak pencairan.')
    } finally {
      setCancellingPayoutId(null)
    }
  }

  const handleCopySummary = () => {
    if (!breakdownData) return
    const lines = [
      `Ringkasan Keuangan Canteen UPITRA (${breakdownData.dari} s/d ${breakdownData.sampai})`,
      `Total Voucher Masuk: ${breakdownData.totals.voucherCount}`,
      `Nominal Kotor: ${formatRupiah(breakdownData.totals.grossAmount)}`,
      `Potongan / Koreksi: ${formatRupiah(breakdownData.totals.adjustmentAmount)}`,
      `Siap Cair: ${formatRupiah(breakdownData.totals.readyAmount)}`,
      `Sudah Dicairkan: ${formatRupiah(breakdownData.totals.paidAmount)}`,
      `Menunggu Konfirmasi: ${formatRupiah(breakdownData.totals.pendingAmount)}`,
      `Belum Diambil: ${formatRupiah(breakdownData.totals.unclaimedAmount)}`,
      '--- Per Stan ---',
      ...breakdownData.tenants.map(
        (t) =>
          `${t.name}: ${t.voucherCount} vcr | Kotor ${formatRupiah(t.grossAmount)} | Potongan ${formatRupiah(t.adjustmentAmount)} | Cair ${formatRupiah(t.paidAmount)} | Pending ${formatRupiah(t.pendingAmount)} | Belum ${formatRupiah(t.unclaimedAmount)}`
      ),
    ]
    navigator.clipboard.writeText(lines.join('\n'))
    setSuccessToast('Ringkasan keuangan berhasil disalin')
    setTimeout(() => setSuccessToast(''), 3000)
  }

  const handleExportBreakdownCsv = () => {
    if (!breakdownData) return
    const esc = (s: string | number) => `"${String(s).replace(/"/g, '""')}"`
    const header = [
      'Stan',
      'Lokasi',
      'Voucher Masuk',
      'Nominal Kotor (Rp)',
      'Potongan/Koreksi (Rp)',
      'Siap Cair (Rp)',
      'Sudah Dicairkan (Rp)',
      'Menunggu Konfirmasi (Rp)',
      'Belum Diambil (Rp)',
    ].join(',')
    const rows = breakdownData.tenants.map((t) =>
      [
        esc(t.name),
        esc(t.stall),
        t.voucherCount,
        t.grossAmount,
        t.adjustmentAmount,
        t.readyAmount,
        t.paidAmount,
        t.pendingAmount,
        t.unclaimedAmount,
      ].join(',')
    )
    const csv = '\uFEFF' + [header, ...rows].join('\r\n')
    const blob = new Blob([csv], { type: 'text/csv;charset=utf-8;' })
    const url = URL.createObjectURL(blob)
    const link = document.createElement('a')
    link.href = url
    link.download = `rincian-stan-${breakdownData.dari}-sd-${breakdownData.sampai}.csv`
    link.click()
    URL.revokeObjectURL(url)
  }

  const handleExportLedgerCsv = () => {
    if (!ledgerData) return
    const esc = (s: string | number | null | undefined) =>
      `"${String(s ?? '').replace(/"/g, '""')}"`
    const header = ['Waktu (WIB)', 'Aksi', 'No. Kuitansi', 'Stan', 'Nominal (Rp)', 'Petugas', 'Catatan'].join(',')
    const rows = ledgerData.entries.map((e) =>
      [
        esc(formatDateTimeWib(e.timestamp)),
        esc(e.label),
        esc(e.receiptNo || '-'),
        esc(e.tenantName || '-'),
        e.amount ?? '',
        esc(e.officer),
        esc(e.note),
      ].join(',')
    )
    const csv = '\uFEFF' + [header, ...rows].join('\r\n')
    const blob = new Blob([csv], { type: 'text/csv;charset=utf-8;' })
    const url = URL.createObjectURL(blob)
    const link = document.createElement('a')
    link.href = url
    link.download = `buku-besar-keuangan-${ledgerData.dari}-sd-${ledgerData.sampai}.csv`
    link.click()
    URL.revokeObjectURL(url)
  }

  const detailTodayStr = detail?.date || date
  const detailIsToday = detailTodayStr === getWibDateStr()
  const detailBeforeCutoff = !demoMode && detailIsToday && getWibHour() < 16

  const toggleDate = (d: string) => {
    const isTodayCandidate = detail ? d === detail.date : false
    if (isTodayCandidate && detailBeforeCutoff) return
    setSelectedDates((prev) =>
      prev.includes(d) ? prev.filter((x) => x !== d) : [...prev, d]
    )
  }

  const selectedTotalAmount = detail
    ? selectedDates.reduce((sum, d) => {
        if (d === detail.date) return sum + detail.today.amount
        const ar = detail.arrears.find((a) => a.date === d)
        return sum + (ar ? ar.amount : 0)
      }, 0)
    : 0

  const handleClaimSelected = async () => {
    if (!selectedTenantId || !detail || claimingMulti) return
    if (selectedDates.length === 0) return
    const name = detail.tenant.name
    if (
      !window.confirm(
        `Bayar tunai ${formatRupiah(selectedTotalAmount)} untuk "${name}" pada ${selectedDates.length} tanggal (${selectedDates
          .map(formatDateLabel)
          .join(', ')})?`
      )
    )
      return
    try {
      setClaimingMulti(true)
      const res = await api.finance.claimPayoutDates(
        selectedTenantId,
        selectedDates
      )
      await loadPayouts(date, true)
      await loadDetail(selectedTenantId, date, {
        silent: true,
        resetSelection: true,
      })
      setSuccessToast(
        `Pengajuan pencairan ${res.receiptNo ? `(${res.receiptNo}) ` : ''}untuk ${name} dibuat — menunggu konfirmasi tenant`
      )
      setTimeout(() => setSuccessToast(''), 4000)
    } catch (err: any) {
      alert(err?.message || 'Gagal membuat pengajuan pencairan kas.')
      await loadPayouts(date, true)
      await loadDetail(selectedTenantId, date, {
        silent: true,
        resetSelection: true,
      })
    } finally {
      setClaimingMulti(false)
    }
  }

  const formatRupiah = (val: number) => {
    return new Intl.NumberFormat('id-ID', {
      style: 'currency',
      currency: 'IDR',
      maximumFractionDigits: 0,
    }).format(val || 0)
  }

  const handleMarkTransferred = (
    id: number,
    name: string,
    amount: number,
    extra?: { bankName?: string; bankAccount?: string; ownerName?: string }
  ) => {
    if (claimingId !== null) return
    openConfirmPayout({
      kind: 'claim',
      tenantId: id,
      tenantName: name,
      amount,
      bankName: extra?.bankName,
      bankAccount: extra?.bankAccount,
      ownerName: extra?.ownerName,
    })
  }

  const handleResetPendingTimer = async () => {
    if (!detail?.pending || !selectedTenantId || pendingAction) return
    if (
      !window.confirm(
        `Atur ulang waktu konfirmasi 15 menit untuk payout "${detail.tenant.name}"?`
      )
    )
      return
    try {
      setPendingAction('reset')
      await api.finance.resetPayoutTimer(detail.pending.id)
      await loadPayouts(date, true)
      await loadDetail(selectedTenantId, date, { silent: true })
      setSuccessToast('Waktu konfirmasi payout diatur ulang menjadi 15 menit.')
      setTimeout(() => setSuccessToast(''), 4000)
    } catch (err: any) {
      alert(err?.message || 'Gagal mengatur ulang waktu payout.')
    } finally {
      setPendingAction(null)
    }
  }

  const handleCancelPending = async () => {
    if (!detail?.pending || !selectedTenantId || pendingAction) return
    const reason = window.prompt(
      `Tandai payout "${detail.tenant.name}" kedaluwarsa / batalkan. Tulis alasan:`,
      'Payout kedaluwarsa (lewat batas waktu konfirmasi).'
    )
    if (reason === null) return
    if (!reason.trim()) {
      alert('Alasan pembatalan wajib diisi.')
      return
    }
    try {
      setPendingAction('cancel')
      await api.finance.cancelPayout(detail.pending.id, reason.trim())
      await loadPayouts(date, true)
      await loadDetail(selectedTenantId, date, { silent: true })
      setSuccessToast('Payout pending ditandai kedaluwarsa / dibatalkan.')
      setTimeout(() => setSuccessToast(''), 4000)
    } catch (err: any) {
      alert(err?.message || 'Gagal membatalkan payout pending.')
    } finally {
      setPendingAction(null)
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
  const isTodayBeforeClosing = !demoMode && date === todayStr && getWibHour() < 16
  const pendingRemaining = detail?.pending
    ? Math.max(
        0,
        detail.pending.remaining_seconds -
          Math.floor((nowTick - detailFetchedAt) / 1000)
      )
    : 0
  const detailCandidates = detail ? candidateDateList(detail) : []

  const payoutList: any[] = data?.payouts || []
  const pendingBankCount =
    data?.pendingBankChangesCount ??
    payoutList.filter((item) => item.bankChangePending).length
  const pendingApprovalCount = payoutList.filter((item) =>
    isPendingApprovalStatus(
      item.payoutStatus ?? (item.transferred ? 'transferred' : null)
    )
  ).length
  const expiredPendingCount =
    data?.expiredPendingCount ??
    payoutList.filter((item) => item.isExpiredPending).length
  const detailPendingExpired = Boolean(
    detail?.pending &&
      (detail.pending.is_expired ||
        detail.pending.isExpiredPending ||
        pendingRemaining <= 0)
  )
  const detailPendingVoucherCount =
    detail?.pending?.dates?.reduce((sum, d) => sum + (d.voucher_count || 0), 0) || 0

  const scrollToPayoutList = () => {
    const target =
      document.querySelector('[data-pending-bank="true"]') ||
      document.getElementById('payouts-list')
    target?.scrollIntoView({ behavior: 'smooth', block: 'start' })
  }

  const scrollToExpiredPayouts = () => {
    const target =
      document.querySelector('[data-expired-pending="true"]') ||
      document.getElementById('payouts-list')
    target?.scrollIntoView({ behavior: 'smooth', block: 'start' })
  }

  const highlightBluePanel = (el: Element) => {
    el.scrollIntoView({ behavior: 'smooth', block: 'center' })
    el.classList.add('ring-4', 'ring-blue-400')
    window.setTimeout(() => {
      el.classList.remove('ring-4', 'ring-blue-400')
    }, 2500)
  }

  const clearStoredFocus = () => {
    clearFocusTarget()
    try {
      sessionStorage.removeItem('focusPayout')
      sessionStorage.removeItem('focusPayoutTenant')
    } catch {
      /* ignore */
    }
  }

  const scrollToItem = (payoutId?: string | number, explicitTenantId?: number) => {
    setActiveTab('payouts')
    const pidStr = payoutId !== undefined && payoutId !== null ? String(payoutId) : undefined
    const matchedRow =
      pidStr && Array.isArray(data?.payouts)
        ? data.payouts.find((p: any) => String(p.payoutId || '') === pidStr)
        : null
    const targetTenantId = explicitTenantId ?? (matchedRow?.id ? Number(matchedRow.id) : undefined)

    if (targetTenantId) {
      pendingPanelFocusRef.current = { payoutId: pidStr, tenantId: targetTenantId }
      if (selectedTenantId !== targetTenantId) {
        selectTenant(targetTenantId)
      } else {
        window.setTimeout(() => {
          const panelEl =
            (pidStr ? document.getElementById(`payout-panel-${pidStr}`) : null) ||
            document.getElementById(`stan-panel-${targetTenantId}`) ||
            document.getElementById('tenant-detail-panel') ||
            document.getElementById(`tenant-row-${targetTenantId}`)
          if (panelEl) {
            highlightBluePanel(panelEl)
            pendingPanelFocusRef.current = null
            clearStoredFocus()
          }
        }, 250)
      }
      return true
    }

    if (pidStr) {
      const rowEl =
        document.getElementById(`payout-row-${pidStr}`) ||
        document.querySelector(`[data-payout-id="${pidStr}"]`)
      if (rowEl) {
        highlightBluePanel(rowEl)
        clearStoredFocus()
        return true
      }
    }
    return false
  }

  // Setelah detail stan terbuka & selesai render, scroll dan beri highlight biru 2.5 detik
  useEffect(() => {
    const req = pendingPanelFocusRef.current
    if (!req || detailLoading || !detail) return
    if (req.tenantId && detail.tenant.id !== req.tenantId) return
    const timer = window.setTimeout(() => {
      const el =
        (req.payoutId ? document.getElementById(`payout-panel-${req.payoutId}`) : null) ||
        document.getElementById(`stan-panel-${detail.tenant.id}`) ||
        document.getElementById('tenant-detail-panel')
      if (el) {
        highlightBluePanel(el)
        pendingPanelFocusRef.current = null
        clearStoredFocus()
      }
    }, 300)
    return () => window.clearTimeout(timer)
  }, [detail, detailLoading])

  useEffect(() => {
    const applyFocus = (target: FocusTarget | null) => {
      let focusPayoutId: string | null = null
      let focusPayoutTenant: number | undefined
      try {
        focusPayoutId = sessionStorage.getItem('focusPayout')
        const tRaw = sessionStorage.getItem('focusPayoutTenant')
        if (tRaw && Number(tRaw) > 0) focusPayoutTenant = Number(tRaw)
      } catch {
        /* ignore */
      }

      if (focusPayoutId) {
        if (scrollToItem(focusPayoutId, focusPayoutTenant ?? target?.tenantId)) return
      }

      if (!target) return
      if (target.tenantId) {
        if (
          scrollToItem(
            target.type === 'pending_bank' ? undefined : target.refId,
            target.tenantId
          )
        ) {
          return
        }
      }

      let el: Element | null = null
      if (target.type === 'pending_bank') {
        el =
          (target.refId ? document.getElementById(`tenant-row-${target.refId}`) : null) ||
          document.querySelector('[data-pending-bank="true"]')
      } else if (target.type === 'payout_expired') {
        el =
          (target.refId
            ? document.querySelector(`[data-payout-id="${target.refId}"]`)
            : null) || document.querySelector('[data-expired-pending="true"]')
      } else if (target.type === 'payout_pending') {
        el =
          (target.refId
            ? document.querySelector(`[data-payout-id="${target.refId}"]`)
            : null) || document.querySelector('[data-payout-status="pending"]')
      } else if (target.type === 'payout' && target.refId) {
        el = document.querySelector(`[data-payout-id="${target.refId}"]`)
      } else if (target.type === 'tenant' && target.refId) {
        el = document.getElementById(`tenant-row-${target.refId}`)
      }
      if (el) {
        highlightAndScroll(el)
        clearStoredFocus()
      }
    }

    if (!loading && Array.isArray(data?.payouts) && data.payouts.length > 0) {
      applyFocus(peekFocusTarget())
    }

    const onFocusEvent = (ev: Event) => {
      const detailEv = (ev as CustomEvent<FocusTarget>).detail
      window.setTimeout(() => applyFocus(detailEv), 50)
    }
    window.addEventListener(FOCUS_TARGET_EVENT, onFocusEvent)
    return () => {
      window.removeEventListener(FOCUS_TARGET_EVENT, onFocusEvent)
    }
  }, [loading, data])

  return (
    <div className="space-y-6">
      {/* Toast Notification */}
      {successToast && (
        <div className="fixed top-20 right-6 z-50 bg-emerald-600 text-white px-4 py-3 rounded-xl shadow-lg flex items-center gap-2.5">
          <CheckCircle2 className="w-5 h-5" strokeWidth={1.5} />
          <span className="text-xs font-semibold">{successToast}</span>
        </div>
      )}

      {/* Banner notifikasi item yang menunggu proses */}
      {pendingBankCount > 0 && (
        <div className="bg-red-600 text-white px-4 py-3.5 rounded-2xl flex flex-wrap items-center justify-between gap-3 text-xs shadow-card">
          <div className="flex items-start gap-2.5">
            <AlertTriangle className="w-5 h-5 shrink-0 mt-0.5" strokeWidth={1.5} />
            <div>
              <div className="font-bold text-sm">
                🔴 {pendingBankCount} STAN MENUNGGU VERIFIKASI REKENING
              </div>
              <div className="text-white/90 mt-0.5">
                Ada perubahan rekening yang perlu Anda proses.
              </div>
            </div>
          </div>
          <button
            type="button"
            onClick={scrollToPayoutList}
            className="min-h-[36px] px-4 py-2 rounded-xl bg-white text-red-700 font-bold text-xs hover:bg-red-50 transition-colors cursor-pointer"
          >
            Lihat Semua
          </button>
        </div>
      )}

      {pendingApprovalCount > 0 && (
        <div className="bg-orange-50 border border-orange-300 text-orange-800 px-4 py-3.5 rounded-2xl flex flex-wrap items-center justify-between gap-3 text-xs shadow-card">
          <div className="flex items-start gap-2.5">
            <Clock className="w-5 h-5 shrink-0 mt-0.5 text-orange-600" strokeWidth={1.5} />
            <div>
              <div className="font-bold text-sm">
                🟠 {pendingApprovalCount} PENCAIRAN MENUNGGU APPROVE
              </div>
              <div className="text-orange-700 mt-0.5">
                Ada pengajuan pencairan yang perlu ditindaklanjuti.
              </div>
            </div>
          </div>
          <button
            type="button"
            onClick={scrollToPayoutList}
            className="min-h-[36px] px-4 py-2 rounded-xl bg-orange-500 text-white font-bold text-xs hover:bg-orange-600 transition-colors cursor-pointer"
          >
            Lihat Semua
          </button>
        </div>
      )}

      {/* Info Pemisahan Tugas: Admin hanya dapat melihat laporan */}
      {isAdmin && (
        <div className="bg-frame-bg border border-line text-ink-secondary px-4 py-3.5 rounded-2xl text-xs shadow-card">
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

      {/* Sub-Navigasi Tab Finance */}
      <div className="flex flex-wrap items-center gap-2">
        {[
          { id: 'payouts', label: 'Rekap pencairan' },
          { id: 'breakdown', label: 'Rincian per stan' },
          { id: 'ledger', label: 'Buku besar / log keuangan' },
        ].map((t) => (
          <button
            key={t.id}
            type="button"
            onClick={() => setActiveTab(t.id as 'payouts' | 'breakdown' | 'ledger')}
            className={`min-h-[40px] px-4 rounded-[12px] text-xs font-semibold border transition-colors cursor-pointer ${
              activeTab === t.id
                ? 'bg-accent border-accent text-accent-ink'
                : 'bg-surface border-line text-muted hover:text-ink hover:bg-accent-soft'
            }`}
          >
            <span className="inline-flex items-center gap-1.5">
              <span>{t.label}</span>
              {t.id === 'payouts' && pendingBankCount > 0 && (
                <span className="inline-flex items-center justify-center min-w-[18px] h-[18px] px-1 rounded-full bg-red-600 text-white text-[10px] font-bold">
                  {pendingBankCount}
                </span>
              )}
            </span>
          </button>
        ))}
      </div>

      {activeTab !== 'payouts' && (
        <Card padding="sm" className="flex flex-wrap items-center justify-between gap-3 text-xs">
          <div className="flex flex-wrap items-center gap-1.5">
            {(
              [
                { id: 'day', label: 'Harian' },
                { id: 'week', label: 'Mingguan' },
                { id: 'month', label: 'Bulanan' },
                { id: 'range', label: 'Rentang kustom' },
              ] as const
            ).map((m) => (
              <button
                key={m.id}
                type="button"
                onClick={() => setPeriodMode(m.id)}
                className={`min-h-[36px] px-3 rounded-[10px] font-semibold border cursor-pointer ${
                  periodMode === m.id
                    ? 'bg-accent-soft border-accent/50 text-accent-text'
                    : 'bg-surface border-line text-muted hover:text-ink'
                }`}
              >
                {m.label}
              </button>
            ))}

            {periodMode === 'range' ? (
              <div className="flex items-center gap-2 ml-1">
                <input
                  type="date"
                  value={rangeStart}
                  onChange={(e) => setRangeStart(e.target.value)}
                  className="min-h-[36px] px-2.5 rounded-[10px] bg-frame-bg border border-line text-ink font-semibold"
                />
                <span className="text-muted">s/d</span>
                <input
                  type="date"
                  value={rangeEnd}
                  onChange={(e) => setRangeEnd(e.target.value)}
                  className="min-h-[36px] px-2.5 rounded-[10px] bg-frame-bg border border-line text-ink font-semibold"
                />
              </div>
            ) : (
              <input
                type="date"
                value={date}
                onChange={(e) => setDate(e.target.value)}
                aria-label="Tanggal acuan periode"
                className="min-h-[36px] px-2.5 rounded-[10px] bg-frame-bg border border-line text-ink font-semibold ml-1"
              />
            )}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {activeTab === 'breakdown' && (
              <>
                <button
                  type="button"
                  onClick={handleCopySummary}
                  disabled={!breakdownData}
                  className="min-h-[36px] px-3 rounded-[10px] bg-surface hover:bg-frame-bg border border-line text-ink font-semibold inline-flex items-center gap-1.5 disabled:opacity-40 cursor-pointer"
                >
                  <Copy className="w-3.5 h-3.5" />
                  <span>Salin ringkasan</span>
                </button>
                <button
                  type="button"
                  onClick={handleExportBreakdownCsv}
                  disabled={!breakdownData}
                  className="min-h-[36px] px-3 rounded-[10px] bg-accent hover:bg-accent-hover text-accent-ink font-semibold inline-flex items-center gap-1.5 disabled:opacity-40 cursor-pointer"
                >
                  <FileDown className="w-3.5 h-3.5" />
                  <span>Export CSV</span>
                </button>
              </>
            )}
            {activeTab === 'ledger' && (
              <button
                type="button"
                onClick={handleExportLedgerCsv}
                disabled={!ledgerData}
                className="min-h-[36px] px-3 rounded-[10px] bg-accent hover:bg-accent-hover text-accent-ink font-semibold inline-flex items-center gap-1.5 disabled:opacity-40 cursor-pointer"
              >
                <FileDown className="w-3.5 h-3.5" />
                <span>Export CSV</span>
              </button>
            )}
          </div>
        </Card>
      )}

      {activeTab === 'breakdown' && (
        <div className="space-y-4">
          {breakdownData && (
            <div className="grid grid-cols-2 lg:grid-cols-4 gap-3">
              <KpiCard
                label="Nominal kotor"
                value={formatRupiah(breakdownData.totals.grossAmount)}
                icon={Ticket}
                iconClassName="bg-accent-soft text-accent"
                comparisonText={`${breakdownData.totals.voucherCount} voucher masuk`}
              />
              <KpiCard
                label="Potongan / koreksi"
                value={formatRupiah(breakdownData.totals.adjustmentAmount)}
                icon={AlertTriangle}
                iconClassName="bg-bad-soft text-bad-text"
                comparisonText={`Periode ${breakdownData.dari} s/d ${breakdownData.sampai}`}
              />
              <KpiCard
                label="Siap cair"
                value={formatRupiah(breakdownData.totals.readyAmount)}
                icon={Coins}
                iconClassName="bg-cyan-soft text-cyan-text"
                comparisonText="Belum diajukan pencairan"
              />
              <KpiCard
                label="Sudah dicairkan"
                value={formatRupiah(breakdownData.totals.paidAmount)}
                icon={CheckCircle2}
                iconClassName="bg-good-soft text-good-text"
                comparisonText={`Pending: ${formatRupiah(breakdownData.totals.pendingAmount)}`}
              />
            </div>
          )}

          <Card padding="none" className="overflow-hidden">
            <div className="overflow-x-auto">
              <table className="w-full text-left border-collapse text-xs">
                <thead>
                  <tr className="bg-surface-alt border-b border-line text-muted font-semibold uppercase tracking-wider text-[11px]">
                    <th className="py-3.5 px-4">Stan</th>
                    <th className="py-3.5 px-3 text-right">Voucher</th>
                    <th className="py-3.5 px-3 text-right">Kotor</th>
                    <th className="py-3.5 px-3 text-right">Potongan</th>
                    <th className="py-3.5 px-3 text-right">Siap cair</th>
                    <th className="py-3.5 px-3 text-right">Dicairkan</th>
                    <th className="py-3.5 px-3 text-right">Menunggu</th>
                    <th className="py-3.5 px-4 text-right">Belum diambil</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-line/60">
                  {breakdownLoading ? (
                    <tr>
                      <td colSpan={8} className="py-12 text-center text-muted">
                        Memuat rincian transaksi per stan...
                      </td>
                    </tr>
                  ) : !breakdownData || breakdownData.tenants.length === 0 ? (
                    <tr>
                      <td colSpan={8} className="py-12 text-center text-muted">
                        Belum ada data rincian pada periode ini.
                      </td>
                    </tr>
                  ) : (
                    breakdownData.tenants.map((t, idx) => (
                      <tr
                        key={t.id}
                        className={idx % 2 === 1 ? 'bg-frame-bg/45' : 'bg-surface'}
                      >
                        <td className="py-3 px-4">
                          <div className="font-semibold text-ink">{t.name}</div>
                          {t.isOpen === false && (
                            <StatusPill label="Tutup Sementara" variant="warning" />
                          )}
                          <div className="text-[11px] text-muted">{t.stall || '-'}</div>
                        </td>
                        <td className="py-3 px-3 text-right tabular-nums font-semibold text-ink">
                          {t.voucherCount}
                        </td>
                        <td className="py-3 px-3 text-right tabular-nums font-mono text-ink">
                          {formatRupiah(t.grossAmount)}
                        </td>
                        <td className="py-3 px-3 text-right tabular-nums font-mono text-bad-text">
                          {formatRupiah(t.adjustmentAmount)}
                        </td>
                        <td className="py-3 px-3 text-right tabular-nums font-mono text-cyan-text font-semibold">
                          {formatRupiah(t.readyAmount)}
                        </td>
                        <td className="py-3 px-3 text-right tabular-nums font-mono text-good-text font-semibold">
                          {formatRupiah(t.paidAmount)}
                        </td>
                        <td className="py-3 px-3 text-right tabular-nums font-mono text-warn-text">
                          {formatRupiah(t.pendingAmount)}
                        </td>
                        <td className="py-3 px-4 text-right tabular-nums font-mono text-ink font-semibold">
                          {formatRupiah(t.unclaimedAmount)}
                        </td>
                      </tr>
                    ))
                  )}
                </tbody>
              </table>
            </div>
          </Card>
        </div>
      )}

      {activeTab === 'ledger' && (
        <Card padding="none" className="overflow-hidden">
          <div className="overflow-x-auto">
            <table className="w-full text-left border-collapse text-xs">
              <thead>
                <tr className="bg-surface-alt border-b border-line text-muted font-semibold uppercase tracking-wider text-[11px]">
                  <th className="py-3.5 px-4">Waktu (WIB)</th>
                  <th className="py-3.5 px-3">Aktivitas</th>
                  <th className="py-3.5 px-3">No. kuitansi</th>
                  <th className="py-3.5 px-3">Stan</th>
                  <th className="py-3.5 px-3 text-right">Nominal</th>
                  <th className="py-3.5 px-3">Petugas</th>
                  <th className="py-3.5 px-4">Catatan</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-line/60">
                {ledgerLoading ? (
                  <tr>
                    <td colSpan={7} className="py-12 text-center text-muted">
                      Memuat buku besar keuangan...
                    </td>
                  </tr>
                ) : !ledgerData || ledgerData.entries.length === 0 ? (
                  <tr>
                    <td colSpan={7} className="py-12 text-center text-muted">
                      Belum ada catatan aktivitas keuangan pada periode ini.
                    </td>
                  </tr>
                ) : (
                  ledgerData.entries.map((entry, idx) => (
                    <tr
                      key={entry.id}
                      className={idx % 2 === 1 ? 'bg-frame-bg/45' : 'bg-surface'}
                    >
                      <td className="py-3 px-4 font-mono text-[11px] text-muted whitespace-nowrap">
                        {formatDateTimeWib(entry.timestamp)}
                      </td>
                      <td className="py-3 px-3 whitespace-nowrap">
                        <StatusPill
                          label={entry.label}
                          variant={
                            entry.action === 'PAYOUT_CONFIRM' ||
                            entry.action === 'TENANT_BANK_VERIFIED'
                              ? 'good'
                              : entry.action === 'PAYOUT_DISPUTE' ||
                                  entry.action === 'PAYOUT_ADJUST'
                                ? 'bad'
                                : entry.action === 'PAYOUT_CLAIM'
                                  ? 'cyan'
                                  : 'neutral'
                          }
                        />
                      </td>
                      <td className="py-3 px-3 font-mono text-[11px] text-ink whitespace-nowrap">
                        {entry.receiptNo || '-'}
                      </td>
                      <td className="py-3 px-3 font-medium text-ink whitespace-nowrap">
                        {entry.tenantName || '-'}
                      </td>
                      <td className="py-3 px-3 text-right font-mono font-semibold text-ink tabular-nums whitespace-nowrap">
                        {entry.amount !== null ? formatRupiah(entry.amount) : '-'}
                      </td>
                      <td className="py-3 px-3 text-muted whitespace-nowrap">{entry.officer}</td>
                      <td className="py-3 px-4 text-muted max-w-[260px] whitespace-normal">
                        {entry.note || '-'}
                      </td>
                    </tr>
                  ))
                )}
              </tbody>
            </table>
          </div>
        </Card>
      )}

      {activeTab === 'payouts' && (
        <>

      {/* Header Bar */}
      <PageHeader
        periodLabel={data?.dateLabel || date}
        title="Rekap Pencairan Kas Stan Kantin"
        subtitle="Validasi klaim voucher makan harian untuk pencairan dana subsidi ke rekening bank mitra kantin UPITRA."
        actions={
          <>
            <div className="min-h-[40px] flex items-center gap-2 bg-subtle border border-line px-3 py-2 rounded-xl">
              <Calendar className="w-4 h-4 text-accent shrink-0" strokeWidth={1.5} />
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
              className="min-w-[40px] min-h-[40px] flex items-center justify-center bg-surface hover:bg-frame-bg text-ink-secondary hover:text-accent rounded-xl border border-line transition-colors cursor-pointer"
            >
              <RefreshCw className={`w-4 h-4 ${loading ? 'animate-spin' : ''}`} strokeWidth={1.5} />
            </button>
          </>
        }
      />

      {/* Banner pencairan pending yang sudah melewati batas konfirmasi kasir */}
      {expiredPendingCount > 0 && (
        <div className="bg-amber-100 border border-amber-400 text-amber-900 px-4 py-4 rounded-2xl flex flex-wrap items-center justify-between gap-3 text-xs shadow-card">
          <div className="flex items-start gap-3">
            <span className="text-3xl leading-none shrink-0" aria-hidden="true">
              ⚠️
            </span>
            <div>
              <div className="font-bold text-sm">
                {expiredPendingCount} PENCAIRAN BELUM DIKONFIRMASI KASIR
              </div>
              <div className="text-amber-800 mt-1 leading-relaxed">
                Kasir tidak mengonfirmasi dalam batas waktu.
                <br />
                Silakan periksa dan setujui manual jika dana sudah cair.
              </div>
            </div>
          </div>
          <button
            type="button"
            onClick={scrollToExpiredPayouts}
            className="min-h-[36px] px-4 py-2 rounded-xl bg-amber-500 hover:bg-amber-600 text-white font-bold text-xs transition-colors cursor-pointer"
          >
            Lihat Semua
          </button>
        </div>
      )}

      {/* Summary KPI Cards */}
      <div className="grid grid-cols-1 sm:grid-cols-3 gap-4">
        <KpiCard
          label="Total voucher diklaim"
          value={(data?.totalCount || 0).toLocaleString('id-ID')}
          unit="lembar"
          icon={Ticket}
          iconClassName="bg-accent-soft text-accent"
          comparisonText="Voucher tervalidasi kasir"
        />

        <KpiCard
          label="Total dana subsidi"
          value={formatRupiah(data?.totalAmount || 0)}
          icon={Coins}
          iconClassName="bg-accent-soft text-accent"
          comparisonText="Nominal pencairan ke mitra"
        />

        <KpiCard
          label="Tanggal operasional"
          value={data?.dateLabel || date}
          icon={Calendar}
          iconClassName="bg-good-soft text-good-text"
          comparisonText={isTodayBeforeClosing ? 'Cut-off pukul 16:00 WIB' : 'Siap dicairkan'}
        />
      </div>

      {/* Distribusi Pencairan per Stan (CSS Vertical Bar Chart, read-only dari data tabel) */}
      {Array.isArray(data?.payouts) && data.payouts.length > 0 && (() => {
        const chartRows = [...data.payouts]
          .map((item: any) => ({
            id: item.id,
            name: String(item.name || '-'),
            amount: Number(item.amount || 0),
          }))
          .sort((a, b) => b.amount - a.amount || a.name.localeCompare(b.name, 'id'))
        const maxAmount = Math.max(...chartRows.map((r) => r.amount), 0)
        const safeMax = maxAmount > 0 ? maxAmount : 1
        return (
          <div className="bg-white border border-gray-200 rounded-xl shadow-sm p-4 space-y-3">
            <div className="flex flex-wrap items-baseline justify-between gap-2 pb-2 border-b border-gray-100">
              <h3 className="text-sm font-bold text-gray-900">
                📊 Distribusi Pencairan per Stan
              </h3>
              <span className="text-[11px] text-gray-500">
                Tanggal terpilih: {data?.dateLabel || date}
              </span>
            </div>
            <div className="overflow-x-auto pb-1">
              <div className="min-w-max sm:min-w-0">
                {/* Area batang vertikal + sumbu X */}
                <div className="flex items-end justify-around gap-3 h-48 pt-6 px-2 border-b border-gray-300">
                  {chartRows.map((row, idx) => {
                    const heightPct =
                      row.amount > 0
                        ? Math.max((row.amount / safeMax) * 100, 6)
                        : 0
                    const isTop = row.amount > 0 && idx === 0
                    return (
                      <div
                        key={row.id}
                        title={`${row.name}: ${row.amount > 0 ? formatRupiah(row.amount) : 'belum ada transaksi'}`}
                        className="flex flex-col items-center justify-end flex-1 min-w-[72px] h-full"
                      >
                        <span
                          className={`text-xs font-semibold mb-1 tabular-nums whitespace-nowrap ${
                            row.amount > 0 ? 'text-blue-700' : 'text-gray-400 font-medium'
                          }`}
                        >
                          {row.amount > 0 ? formatRupiah(row.amount) : 'Rp 0'}
                        </span>
                        <div className="w-full flex-1 flex items-end justify-center">
                          {row.amount > 0 ? (
                            <div
                              style={{ height: `${heightPct}%` }}
                              className={`w-10 rounded-t-md transition-all duration-500 ${
                                isTop ? 'bg-blue-600' : 'bg-blue-500'
                              }`}
                            />
                          ) : (
                            <div className="w-10 h-1 rounded-t bg-gray-200 transition-all duration-500" />
                          )}
                        </div>
                      </div>
                    )
                  })}
                </div>
                {/* Label nama stan di bawah sumbu X */}
                <div className="flex items-start justify-around gap-3 pt-2 px-2">
                  {chartRows.map((row) => (
                    <div
                      key={row.id}
                      className="flex flex-col items-center flex-1 min-w-[72px] text-center"
                    >
                      <span
                        className="text-xs text-gray-600 leading-tight w-20 line-clamp-2 break-words"
                        title={row.name}
                      >
                        {row.name}
                      </span>
                      {row.amount <= 0 && (
                        <span className="text-[10px] text-gray-400 italic mt-0.5 leading-tight">
                          belum ada transaksi
                        </span>
                      )}
                    </div>
                  ))}
                </div>
              </div>
            </div>
          </div>
        )
      })()}

      {/* Payouts Table */}
      <Card padding="none" id="payouts-list" className="overflow-hidden scroll-mt-4">
        <div className="overflow-x-auto">
          <table className="w-full text-left border-collapse text-xs">
            <thead>
              <tr className="bg-subtle border-b border-line text-ink-secondary font-semibold uppercase tracking-wider text-[11px]">
                <th className="py-3.5 px-4">Stan & Lokasi</th>
                <th className="py-3.5 px-4">Pemilik Stan</th>
                <th className="py-3.5 px-4">Rekening Tujuan Pencairan</th>
                <th className="py-3.5 px-4 text-center">Voucher Sah</th>
                <th className="py-3.5 px-4 text-right">Nominal Pencairan</th>
                <th className="py-3.5 px-4 text-right min-w-[260px] w-[260px] whitespace-nowrap">Status Kas</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-line">
              {loading ? (
                <tr>
                  <td colSpan={6} className="py-12 text-center text-ink-secondary">
                    <div className="inline-block w-6 h-6 border-2 border-accent border-t-transparent rounded-full animate-spin mb-2"></div>
                    <p>Memuat rekapitulasi pencairan kas...</p>
                  </td>
                </tr>
              ) : !data?.payouts || data.payouts.length === 0 ? (
                <tr>
                  <td colSpan={6} className="py-12 text-center text-ink-secondary">
                    <HandCoins className="w-8 h-8 mx-auto text-muted/50 mb-2" strokeWidth={1.5} />
                    <p className="font-semibold text-ink">
                      Belum ada klaim stan kantin pada tanggal ini.
                    </p>
                  </td>
                </tr>
              ) : (
                data.payouts.map((item: any, idx: number) => {
                  const payoutStatus: 'pending' | 'transferred' | 'cancelled' | 'disputed' | null =
                    item.payoutStatus ?? (item.transferred ? 'transferred' : null)
                  const isExpiredPending = Boolean(item.isExpiredPending)
                  return (
                    <tr
                      key={item.id}
                      id={`tenant-row-${item.id}`}
                      data-payout-id={item.payoutId || undefined}
                      data-payout-status={payoutStatus || undefined}
                      data-pending-bank={item.bankChangePending ? 'true' : undefined}
                      data-expired-pending={isExpiredPending ? 'true' : undefined}
                      onClick={() => selectTenant(item.id)}
                      className={`hover:bg-accent-soft/55 transition-colors cursor-pointer ${
                        isExpiredPending
                          ? `border-l-4 border-amber-500 bg-amber-50 hover:bg-amber-100/70 ${
                              selectedTenantId === item.id ? 'ring-1 ring-amber-300' : ''
                            }`
                          : item.bankChangePending
                            ? `border-l-4 border-red-500 bg-red-50 hover:bg-red-100/70 ${
                                selectedTenantId === item.id ? 'ring-1 ring-red-300' : ''
                              }`
                            : isPendingApprovalStatus(payoutStatus) && item.amount > 0
                              ? `border-l-4 border-orange-500 bg-orange-50 hover:bg-orange-100/70 ${
                                  selectedTenantId === item.id ? 'ring-1 ring-orange-300' : ''
                                }`
                              : selectedTenantId === item.id
                                ? 'bg-accent-soft/75'
                                : idx % 2 === 1
                                  ? 'bg-frame-bg/45'
                                  : 'bg-surface'
                      }`}
                    >
                      <td className="py-3.5 px-4">
                        <div className="font-bold text-ink text-sm">{item.name}</div>
                        {item.isOpen === false && (
                          <div className="mt-1">
                            <StatusPill label="Tutup Sementara" variant="warning" />
                          </div>
                        )}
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
                        <div className="space-y-1">
                          <div className="flex items-center gap-1.5 font-mono text-[11px]">
                            <CreditCard className="w-3.5 h-3.5 text-accent shrink-0" strokeWidth={1.5} />
                            <span>
                              <strong className="text-ink">{item.bankName}</strong>{' '}
                              {item.bankAccount || '-'}
                            </span>
                          </div>
                          {item.bankChangePending && (
                            <div className="flex items-center gap-1.5 flex-wrap">
                              <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[11px] font-semibold bg-red-100 text-red-700 border border-red-300">
                                <AlertTriangle className="w-3 h-3" strokeWidth={1.5} />
                                Rekening baru
                              </span>
                            </div>
                          )}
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

                      <td className="min-w-[260px] w-[260px] p-3 text-right align-top">
                        {item.bankChangePending && (
                          <div className="flex items-center justify-end gap-2 mb-1.5">
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation()
                                handleVerifyBank(item.id, item.name)
                              }}
                              disabled={verifyingBankId === item.id}
                              title="Verifikasi rekening"
                              aria-label={`Verifikasi rekening ${item.name}`}
                              className="min-w-[30px] min-h-[30px] inline-flex items-center justify-center rounded-lg bg-green-600 hover:bg-green-700 text-white transition-colors disabled:opacity-50 cursor-pointer"
                            >
                              {verifyingBankId === item.id ? (
                                <RefreshCw className="w-3.5 h-3.5 animate-spin" />
                              ) : (
                                <CheckCircle2 className="w-4 h-4" strokeWidth={2} />
                              )}
                            </button>
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation()
                                handleRejectBank(item.id, item.name)
                              }}
                              disabled={verifyingBankId === item.id}
                              title="Tolak perubahan rekening"
                              aria-label={`Tolak perubahan rekening ${item.name}`}
                              className="min-w-[30px] min-h-[30px] inline-flex items-center justify-center rounded-lg bg-red-600 hover:bg-red-700 text-white transition-colors disabled:opacity-50 cursor-pointer"
                            >
                              <XCircle className="w-4 h-4" strokeWidth={2} />
                            </button>
                          </div>
                        )}
                        {isExpiredPending ? (
                          <div className="flex items-center justify-end gap-1.5 mb-1.5 flex-wrap">
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation()
                                void handleApproveManual(item.payoutId, item.name, item.amount, {
                                  tenantId: item.id,
                                  bankName: item.bankName,
                                  bankAccount: item.bankAccount,
                                  ownerName: item.owner,
                                })
                              }}
                              disabled={
                                !item.payoutId ||
                                approvingManualId === item.payoutId
                              }
                              className="min-h-[28px] px-2.5 py-1 rounded-lg bg-green-600 hover:bg-green-700 text-white text-[10px] font-semibold inline-flex items-center gap-1 disabled:opacity-50 cursor-pointer"
                            >
                              <CheckCircle2 className="w-3 h-3" />
                              {approvingManualId === item.payoutId
                                ? 'Memproses...'
                                : '✅ Setujui Manual'}
                            </button>
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation()
                                void handleRejectPendingPayout(
                                  item.payoutId,
                                  item.name
                                )
                              }}
                              disabled={cancellingPayoutId === item.payoutId}
                              className="min-h-[28px] px-2.5 py-1 rounded-lg bg-red-600 hover:bg-red-700 text-white text-[10px] font-semibold inline-flex items-center gap-1 disabled:opacity-50 cursor-pointer"
                            >
                              <XCircle className="w-3 h-3" />
                              {cancellingPayoutId === item.payoutId
                                ? 'Memproses...'
                                : '❌ Batalkan'}
                            </button>
                          </div>
                        ) : isPendingApprovalStatus(payoutStatus) && item.amount > 0 ? (
                          <div className="flex items-center justify-end gap-1.5 mb-1.5">
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation()
                                handleApprovePendingPayout(item.id)
                              }}
                              className="min-h-[28px] px-2.5 py-1 rounded-lg bg-green-600 hover:bg-green-700 text-white text-[10px] font-semibold inline-flex items-center gap-1 cursor-pointer"
                            >
                              <CheckCircle2 className="w-3 h-3" />
                              Approve
                            </button>
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation()
                                void handleRejectPendingPayout(
                                  item.payoutId,
                                  item.name
                                )
                              }}
                              disabled={cancellingPayoutId === item.payoutId}
                              className="min-h-[28px] px-2.5 py-1 rounded-lg bg-red-600 hover:bg-red-700 text-white text-[10px] font-semibold inline-flex items-center gap-1 disabled:opacity-50 cursor-pointer"
                            >
                              <XCircle className="w-3 h-3" />
                              {cancellingPayoutId === item.payoutId ? 'Memproses...' : 'Tolak'}
                            </button>
                          </div>
                        ) : null}
                        {item.amount === 0 ? (
                          <span className="text-gray-400 italic text-xs">
                            Belum ada transaksi
                          </span>
                        ) : payoutStatus === 'transferred' ? (
                          <div className="flex flex-col items-end gap-2">
                            <span className="inline-flex items-center gap-1 bg-green-100 text-green-700 px-3 py-1 rounded-full text-xs font-medium whitespace-nowrap">
                              ✅ Kas dicairkan
                            </span>
                            {item.receiptNo && (
                              <span className="text-xs text-gray-500 whitespace-nowrap">
                                Kwitansi:
                                <span className="font-mono font-semibold text-gray-700 ml-1">
                                  {item.receiptNo}
                                </span>
                              </span>
                            )}
                            {item.payoutId && (
                              <button
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation()
                                  handleDownloadReceipt(item.payoutId, item.receiptNo)
                                }}
                                disabled={downloadingId === item.payoutId}
                                title="Unduh kuitansi PDF pencairan"
                                className="inline-flex items-center justify-center gap-1.5 bg-orange-500 hover:bg-orange-600 text-white px-3 py-1.5 rounded-lg text-xs font-medium transition-colors w-full disabled:opacity-50 disabled:cursor-not-allowed cursor-pointer whitespace-nowrap"
                              >
                                <Download className="w-3.5 h-3.5 shrink-0" strokeWidth={1.75} />
                                <span>
                                  {downloadingId === item.payoutId
                                    ? 'Mengunduh...'
                                    : 'Unduh kuitansi'}
                                </span>
                              </button>
                            )}
                          </div>
                        ) : payoutStatus === 'pending' ? (
                          <div className="flex flex-col items-end gap-2">
                            {isExpiredPending ? (
                              <>
                                <span className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full text-[11px] font-semibold bg-amber-100 text-amber-700 border border-amber-300">
                                  <AlertTriangle className="w-3 h-3" strokeWidth={1.5} />
                                  ⚠️ Belum Dikonfirmasi Kasir
                                </span>
                                <span className="text-[11px] font-bold text-red-600">
                                  Batas waktu: Habis
                                </span>
                              </>
                            ) : (
                              <div className="flex flex-col items-end gap-1.5">
                                <StatusPill
                                  label="Menunggu konfirmasi"
                                  variant="cyan"
                                  icon={Clock}
                                />
                                {item.receiptNo && (
                                  <span className="text-[11px] font-mono text-ink-muted">
                                    Kwitansi: {item.receiptNo}
                                  </span>
                                )}
                              </div>
                            )}
                          </div>
                        ) : (
                          <div className="inline-flex flex-col items-end gap-1.5">
                            {payoutStatus === 'disputed' && (
                              <StatusPill
                                label="Disanggah tenant"
                                variant="bad"
                                icon={AlertTriangle}
                                title={item.disputeReason || 'Disanggah tenant'}
                              />
                            )}
                            {payoutStatus === 'disputed' && item.disputeReason && (
                              <span className="text-[10px] text-rose-700 max-w-[220px] whitespace-normal text-right">
                                {item.disputeReason}
                              </span>
                            )}
                            {payoutStatus === 'cancelled' && (
                              <StatusPill
                                label="Dibatalkan (lewat 15 mnt)"
                                variant="neutral"
                                title={item.cancelledReason || 'Payout sebelumnya dibatalkan'}
                              />
                            )}
                            {isAdmin ? (
                              <span className="text-[11px] text-ink-muted italic text-right">
                                Hanya Biro Keuangan yang dapat mencairkan
                              </span>
                            ) : (
                              <button
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation()
                                  handleMarkTransferred(item.id, item.name, item.amount, {
                                    bankName: item.bankName,
                                    bankAccount: item.bankAccount,
                                    ownerName: item.owner,
                                  })
                                }}
                                disabled={isTodayBeforeClosing || claimingId === item.id}
                                title={
                                  isTodayBeforeClosing
                                    ? 'Pencairan hari ini baru dibuka setelah pukul 16:00 WIB'
                                    : 'Cairkan kas stan'
                                }
                                className="min-h-[40px] px-3.5 py-2 rounded-xl bg-accent hover:bg-accent-hover text-accent-ink font-semibold text-xs transition-colors disabled:opacity-50 disabled:cursor-not-allowed cursor-pointer"
                              >
                                {claimingId === item.id
                                  ? 'Memproses...'
                                  : isTodayBeforeClosing
                                    ? 'Tunggu 16:00 WIB'
                                    : payoutStatus === 'disputed' || payoutStatus === 'cancelled'
                                      ? 'Cairkan ulang'
                                      : 'Cairkan kas'}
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

      {/* Panel Rincian Stan */}
      {selectedTenantId !== null && (
        <Card
          padding="sm"
          id="tenant-detail-panel"
          data-stan-panel={selectedTenantId}
          className="space-y-5 scroll-mt-4 transition-all"
        >
          {detailLoading && !detail ? (
            <div className="py-10 text-center text-xs text-ink-secondary">
              <div className="inline-block w-6 h-6 border-2 border-accent border-t-transparent rounded-full animate-spin mb-2"></div>
              <p>Memuat rincian stan...</p>
            </div>
          ) : detailError && !detail ? (
            <div className="flex items-center justify-between gap-3 py-3 text-xs text-rose-700">
              <span>{detailError}</span>
              <button
                type="button"
                onClick={closeDetail}
                className="min-h-[36px] px-3 rounded-xl border border-line bg-surface text-ink font-semibold cursor-pointer"
              >
                Tutup
              </button>
            </div>
          ) : detail ? (
            <>
              <div
                id={`stan-panel-${detail.tenant.id}`}
                className={`flex items-start justify-between gap-3 ${
                  detail.tenant.bankChangePending ? 'border-b-2 border-red-500 pb-3' : ''
                }`}
              >
                <div>
                  <div className="text-sm font-bold text-ink flex items-center gap-2 flex-wrap">
                    {detail.tenant.name}
                    {detail.tenant.active ? (
                      <Badge tone="emerald">Aktif</Badge>
                    ) : (
                      <Badge tone="slate">Nonaktif</Badge>
                    )}
                    {detail.tenant.isOpen === false && (
                      <Badge tone="amber">Tutup Sementara</Badge>
                    )}
                    {detail.tenant.bankChangePending && (
                      <span className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full text-[11px] font-semibold bg-red-100 text-red-700 border border-red-300">
                        <AlertTriangle className="w-3 h-3" strokeWidth={1.5} />
                        Rekening perlu verifikasi
                      </span>
                    )}
                  </div>
                  <div className="text-[11px] text-ink-secondary mt-0.5">
                    {detail.tenant.stall || 'Pujasera'} • Pemilik: {detail.tenant.owner || '-'}
                  </div>
                </div>
                <button
                  type="button"
                  onClick={closeDetail}
                  aria-label="Tutup rincian stan"
                  className="min-w-[36px] min-h-[36px] flex items-center justify-center rounded-xl border border-line bg-surface hover:bg-frame-bg text-ink-secondary cursor-pointer"
                >
                  <X className="w-4 h-4" strokeWidth={1.5} />
                </button>
              </div>

              <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 text-xs">
                <div
                  className={`rounded-xl px-4 py-3 flex items-start gap-2 ${
                    detail.tenant.bankChangePending
                      ? 'bg-red-50 border border-red-200'
                      : 'bg-subtle'
                  }`}
                >
                  <Landmark
                    className={`w-4 h-4 shrink-0 mt-0.5 ${
                      detail.tenant.bankChangePending ? 'text-red-600' : 'text-accent'
                    }`}
                    strokeWidth={1.5}
                  />
                  <div className="min-w-0 flex-1">
                    <div className="text-[10px] font-semibold uppercase tracking-wider text-ink-muted">
                      Rekening Tujuan
                    </div>
                    {detail.tenant.bankChangePending ? (
                      <div className="space-y-1.5 mt-1">
                        {(detail.tenant.oldBankName || detail.tenant.oldBankAccount) && (
                          <div className="font-mono text-gray-400 line-through">
                            {detail.tenant.oldBankName || '-'}{' '}
                            {detail.tenant.oldBankAccount || '-'}
                          </div>
                        )}
                        <div className="bg-yellow-100 border border-yellow-300 rounded-lg px-2 py-1.5">
                          <div className="text-[9px] font-bold uppercase tracking-wider text-amber-800">
                            Menunggu Verifikasi
                          </div>
                          <div className="font-mono font-semibold text-ink">
                            {detail.tenant.bankName || '-'}{' '}
                            {detail.tenant.bankAccount || '-'}
                          </div>
                        </div>
                      </div>
                    ) : (
                      <div className="font-mono font-semibold text-ink">
                        {detail.tenant.bankName || '-'} {detail.tenant.bankAccount || '-'}
                      </div>
                    )}
                    {detail.tenant.bankChangedAt && (
                      <div className="text-[10px] text-ink-muted mt-0.5">
                        Diubah: {formatDateTimeWib(detail.tenant.bankChangedAt)}
                      </div>
                    )}
                  </div>
                </div>
                <div className="bg-subtle rounded-xl px-4 py-3">
                  <div className="text-[10px] font-semibold uppercase tracking-wider text-ink-muted">
                    Total Bulan {detail.month.month}
                  </div>
                  <div className="font-semibold text-ink">
                    {detail.month.count} voucher •{' '}
                    <span className="font-mono text-emerald-700">
                      {formatRupiah(detail.month.total)}
                    </span>
                  </div>
                  <div className="text-[10px] text-ink-muted mt-0.5">
                    {detail.month.voidCount} voucher dibatalkan
                  </div>
                </div>
              </div>

              {detail.tenant.bankChangePending && (
                <div className="flex flex-row items-center gap-2 flex-wrap">
                  <button
                    type="button"
                    onClick={() => handleVerifyBank(detail.tenant.id, detail.tenant.name)}
                    disabled={verifyingBankId === detail.tenant.id}
                    className="min-h-[40px] px-4 py-2 rounded-xl bg-green-600 hover:bg-green-700 text-white font-semibold text-xs inline-flex items-center gap-2 transition-colors disabled:opacity-50 cursor-pointer"
                  >
                    {verifyingBankId === detail.tenant.id ? (
                      <RefreshCw className="w-4 h-4 animate-spin" />
                    ) : (
                      <CheckCircle2 className="w-4 h-4" strokeWidth={2} />
                    )}
                    <span>
                      {verifyingBankId === detail.tenant.id
                        ? 'Memproses...'
                        : 'Verifikasi Rekening'}
                    </span>
                  </button>
                  <button
                    type="button"
                    onClick={() => handleRejectBank(detail.tenant.id, detail.tenant.name)}
                    disabled={verifyingBankId === detail.tenant.id}
                    className="min-h-[40px] px-4 py-2 rounded-xl bg-red-600 hover:bg-red-700 text-white font-semibold text-xs inline-flex items-center gap-2 transition-colors disabled:opacity-50 cursor-pointer"
                  >
                    <XCircle className="w-4 h-4" strokeWidth={2} />
                    <span>Tolak Perubahan</span>
                  </button>
                </div>
              )}

              {/* Pending payout + countdown */}
              {detail.pending && (
                <div
                  id={`payout-panel-${detail.pending.id}`}
                  className={`rounded-2xl border px-4 py-3 space-y-2 text-xs transition-all ${
                    detailPendingExpired
                      ? 'border-amber-400 bg-amber-100'
                      : 'border-amber-200 bg-amber-50'
                  }`}
                >
                  <div className="flex items-center justify-between gap-2 flex-wrap">
                    <div className="flex items-center gap-2">
                      <Badge tone="amber" dot>
                        {detailPendingExpired
                          ? '⚠️ Belum Dikonfirmasi Kasir'
                          : 'Menunggu konfirmasi tenant'}
                      </Badge>
                      <span className="font-mono font-bold text-ink">
                        {formatRupiah(detail.pending.amount)}
                      </span>
                    </div>
                    <div
                      className={`flex items-center gap-1.5 font-mono font-bold tabular-nums ${
                        detailPendingExpired ? 'text-red-600' : 'text-amber-900'
                      }`}
                    >
                      <Clock className="w-3.5 h-3.5" strokeWidth={1.5} />
                      {detailPendingExpired
                        ? 'Batas waktu: Habis'
                        : formatCountdown(pendingRemaining)}
                    </div>
                  </div>
                  {detailPendingExpired && (
                    <div className="rounded-xl bg-amber-50 border border-amber-300 px-3 py-2 space-y-1">
                      <div className="text-[11px] font-semibold text-amber-900">
                        Kasir tidak konfirmasi dalam 15 menit
                      </div>
                      <div className="text-[11px] text-amber-800">
                        {formatRupiah(detail.pending.amount)} ·{' '}
                        {detailPendingVoucherCount} voucher
                        {detail.pending.dates.length > 0 &&
                          ` · ${detail.pending.dates
                            .map((d) => formatDateLabel(d.date))
                            .join(', ')}`}
                      </div>
                    </div>
                  )}
                  <div className="text-[11px] text-amber-800">
                    Diajukan {formatDateTimeWib(detail.pending.created_at)}
                    {detail.pending.dates.length > 0 && (
                      <span>
                        {' '}
                        • {detail.pending.dates.length} tanggal:{' '}
                        {detail.pending.dates.map((d) => formatDateLabel(d.date)).join(', ')}
                      </span>
                    )}
                  </div>
                  {detailPendingExpired && (
                    <button
                      type="button"
                      onClick={() =>
                        void handleApproveManual(detail.pending!.id, detail.tenant.name, detail.pending!.amount, {
                          tenantId: detail.tenant.id,
                          bankName: detail.tenant.bankName,
                          bankAccount: detail.tenant.bankAccount,
                          ownerName: detail.tenant.owner,
                        })
                      }
                      disabled={approvingManualId === detail.pending.id}
                      className="w-full min-h-[46px] px-4 py-2.5 rounded-xl bg-green-600 hover:bg-green-700 text-white font-bold text-xs inline-flex items-center justify-center gap-2 transition-colors disabled:opacity-50 cursor-pointer"
                    >
                      <CheckCircle2 className="w-4 h-4" strokeWidth={2} />
                      {approvingManualId === detail.pending.id
                        ? 'Memproses...'
                        : '✅ SETUJUI MANUAL & TANDAI CAIR'}
                    </button>
                  )}
                  {!isAdmin && (
                    <div className="flex flex-wrap gap-2 pt-1">
                      {!detailPendingExpired && (
                        <button
                          type="button"
                          onClick={handleResetPendingTimer}
                          disabled={pendingAction !== null}
                          className="min-h-[36px] px-3 py-1.5 rounded-xl bg-surface hover:bg-frame-bg border border-amber-300 text-amber-900 font-semibold text-[11px] transition-colors disabled:opacity-50 disabled:cursor-not-allowed cursor-pointer"
                        >
                          {pendingAction === 'reset'
                            ? 'Memproses...'
                            : 'Reset waktu 15 menit'}
                        </button>
                      )}
                      <button
                        type="button"
                        onClick={handleCancelPending}
                        disabled={pendingAction !== null}
                        className="min-h-[36px] px-3 py-1.5 rounded-xl bg-surface hover:bg-rose-50 border border-rose-300 text-rose-700 font-semibold text-[11px] transition-colors disabled:opacity-50 disabled:cursor-not-allowed cursor-pointer"
                      >
                        {pendingAction === 'cancel' ? 'Memproses...' : 'Batalkan'}
                      </button>
                    </div>
                  )}
                </div>
              )}

              {/* Tunggakan + pilih tanggal bayar tunai */}
              <div className="space-y-2">
                <div className="flex items-center justify-between gap-2">
                  <h3 className="text-xs font-bold text-ink">Tunggakan & Pembayaran Tunai</h3>
                  <span className="text-[11px] text-ink-secondary">
                    Tunggakan {detail.arrearsTotalCount} voucher •{' '}
                    <span className="font-mono text-ink">
                      {formatRupiah(detail.arrearsTotalAmount)}
                    </span>
                  </span>
                </div>

                {detailCandidates.length === 0 ? (
                  <div className="text-[11px] text-ink-muted italic bg-subtle rounded-xl px-4 py-3">
                    Tidak ada tunggakan maupun transaksi pada tanggal ini.
                  </div>
                ) : (
                  <div className="rounded-2xl border border-line overflow-hidden divide-y divide-line">
                    {detailCandidates.map((d) => {
                      const ar = detail.arrears.find((a) => a.date === d)
                      const isTodayRow = !ar && d === detail.date
                      const count = ar ? ar.count : detail.today.count
                      const amount = ar ? ar.amount : detail.today.amount
                      const disabled = d === detail.date && detailBeforeCutoff
                      const checked = selectedDates.includes(d)
                      return (
                        <label
                          key={d}
                          className={`flex items-center justify-between gap-3 px-4 py-2.5 text-xs ${
                            disabled
                              ? 'bg-frame-bg opacity-70 cursor-not-allowed'
                              : 'hover:bg-subtle/70 cursor-pointer'
                          }`}
                        >
                          <span className="flex items-center gap-2.5">
                            <input
                              type="checkbox"
                              checked={checked}
                              disabled={disabled}
                              onChange={() => toggleDate(d)}
                              className="w-4 h-4 accent-accent cursor-pointer disabled:cursor-not-allowed"
                            />
                            <span>
                              <span className="font-semibold text-ink block">
                                {formatDateLabel(d)}
                              </span>
                              <span className="text-[10px] text-ink-muted">
                                {isTodayRow ? 'Hari ini' : 'Tunggakan'} • {count} voucher
                                {disabled ? ' • dibuka pukul 16:00 WIB' : ''}
                              </span>
                            </span>
                          </span>
                          <span className="font-mono font-bold text-emerald-700 tabular-nums whitespace-nowrap">
                            {formatRupiah(amount)}
                          </span>
                        </label>
                      )
                    })}
                  </div>
                )}

                {isAdmin ? (
                  <div className="text-[11px] text-ink-muted italic">
                    Hanya Biro Keuangan yang dapat mencairkan dana.
                  </div>
                ) : (
                  <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
                    <div className="text-[11px] text-ink-secondary">
                      {selectedDates.length} tanggal dipilih •{' '}
                      <span className="font-mono font-bold text-ink">
                        {formatRupiah(selectedTotalAmount)}
                      </span>
                      {detail.pending && (
                        <span className="text-amber-700">
                          {' '}
                          • selesaikan payout pending terlebih dahulu
                        </span>
                      )}
                    </div>
                    <button
                      type="button"
                      onClick={handleClaimSelected}
                      disabled={
                        claimingMulti ||
                        selectedDates.length === 0 ||
                        selectedDates.length > 31 ||
                        !!detail.pending
                      }
                      className="min-h-[40px] px-4 py-2 rounded-xl bg-accent hover:bg-accent-hover text-accent-ink font-semibold text-xs transition-colors disabled:opacity-50 disabled:cursor-not-allowed cursor-pointer"
                    >
                      {claimingMulti
                        ? 'Memproses...'
                        : `Bayar Tunai (${selectedDates.length} tanggal)`}
                    </button>
                  </div>
                )}
              </div>

              {/* Riwayat Pencairan Stan */}
              <div className="space-y-2">
                <h3 className="text-xs font-bold text-ink flex items-center gap-1.5">
                  <History className="w-3.5 h-3.5 text-ink-secondary" strokeWidth={1.5} />
                  Riwayat Pencairan
                </h3>
                {detail.history.length === 0 ? (
                  <div className="text-[11px] text-ink-muted italic bg-subtle rounded-xl px-4 py-3">
                    Belum ada riwayat pencairan untuk stan ini.
                  </div>
                ) : (
                  <div className="space-y-2">
                    {detail.history.map((h: FinanceTenantPayoutHistoryItem) => (
                      <div
                        key={h.id}
                        className="rounded-2xl border border-line px-4 py-3 text-xs space-y-1.5"
                      >
                        <div className="flex items-center justify-between gap-2 flex-wrap">
                          <div className="flex items-center gap-2 flex-wrap">
                            <Badge tone={historyStatusTone(h.status)}>
                              {historyStatusLabel(h.status)}
                            </Badge>
                            <span className="font-mono font-bold text-emerald-700">
                              {formatRupiah(h.amount)}
                            </span>
                            {h.receipt_no && (
                              <span className="font-mono text-[10px] text-ink-muted">
                                {h.receipt_no}
                              </span>
                            )}
                          </div>
                          {(h.receipt_no || h.status === 'transferred' || h.status === 'confirmed') && (
                            <button
                              type="button"
                              onClick={() => handleDownloadReceipt(h.id, h.receipt_no)}
                              disabled={downloadingId === h.id}
                              className="min-h-[32px] inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-accent hover:opacity-90 text-white font-semibold text-[10px] disabled:opacity-50 cursor-pointer"
                            >
                              <Download className="w-3 h-3" strokeWidth={1.5} />
                              {downloadingId === h.id ? 'Mengunduh...' : 'Kuitansi'}
                            </button>
                          )}
                        </div>
                        <div className="text-[11px] text-ink-secondary">
                          Diajukan {formatDateTimeWib(h.created_at)}
                          {h.confirmed_at && ` • Dikonfirmasi ${formatDateTimeWib(h.confirmed_at)}`}
                          {(h.officer || h.created_by) &&
                            ` • Petugas: ${h.officer || h.created_by}`}
                          {h.adjustment_amount !== 0 && (
                            <span>
                              {' '}
                              • Penyesuaian {formatRupiah(h.adjustment_amount)}
                              {h.adjustment_note ? ` (${h.adjustment_note})` : ''}
                            </span>
                          )}
                        </div>
                        {h.dates.length > 0 && (
                          <div className="text-[11px] text-ink-secondary">
                            Tanggal dicakup: {h.dates.map((d) => formatDateLabel(d.date)).join(', ')}
                          </div>
                        )}
                        {(h.reference_no || h.referenceNo || h.transfer_date || h.transferDate || h.proof_url || h.proofUrl) && (
                          <div className="text-[11px] text-ink-secondary flex flex-wrap items-center gap-1.5">
                            {h.reference_no || h.referenceNo ? (
                              <span>No. Ref: {h.reference_no || h.referenceNo}</span>
                            ) : null}
                            {(h.reference_no || h.referenceNo) && (h.transfer_date || h.transferDate) ? (
                              <span>·</span>
                            ) : null}
                            {h.transfer_date || h.transferDate ? (
                              <span>Tanggal: {formatDateLabel(String(h.transfer_date || h.transferDate))}</span>
                            ) : null}
                            {(h.proof_url || h.proofUrl) ? (
                              <>
                                <span>·</span>
                                <button
                                  type="button"
                                  onClick={() =>
                                    setProofModal({
                                      proofData: String(h.proof_url || h.proofUrl),
                                      referenceNo: h.reference_no || h.referenceNo || undefined,
                                      transferDate:
                                        h.transfer_date || h.transferDate
                                          ? formatDateLabel(String(h.transfer_date || h.transferDate))
                                          : undefined,
                                    })
                                  }
                                  className="text-accent underline font-semibold hover:opacity-80 cursor-pointer"
                                >
                                  Lihat Bukti
                                </button>
                              </>
                            ) : null}
                          </div>
                        )}
                        {h.dispute_reason && (
                          <div className="text-[11px] text-rose-700">
                            Sanggahan: {h.dispute_reason}
                          </div>
                        )}
                        {h.cancelled_reason && (
                          <div className="text-[11px] text-ink-muted">
                            Alasan batal: {h.cancelled_reason}
                          </div>
                        )}
                      </div>
                    ))}
                  </div>
                )}
              </div>
            </>
          ) : null}
        </Card>
      )}
        </>
      )}

      {/* Modal Transfer Dana ke Stan (2 langkah: Form Transfer Bank -> Konfirmasi Sukses) */}
      {confirmTarget && (
        <div
          className="fixed inset-0 z-50 bg-black/50 backdrop-blur-sm flex items-center justify-center p-4"
          role="dialog"
          aria-modal="true"
          aria-labelledby="confirm-payout-title"
        >
          <div className="w-full max-w-md bg-white rounded-2xl shadow-xl border border-gray-200 overflow-hidden max-h-[92vh] flex flex-col">
            <div className="px-5 py-4 border-b border-gray-200 flex items-start justify-between gap-3 bg-white">
              <div>
                <h3 id="confirm-payout-title" className="text-sm font-bold text-gray-900">
                  {confirmStep === 2 && confirmSuccess
                    ? '✅ Transfer Berhasil'
                    : '💳 Transfer Dana ke Stan'}
                </h3>
                <p className="text-[11px] text-gray-500 mt-0.5">
                  {confirmStep === 2 && confirmSuccess
                    ? `Dana telah dicatat cair untuk ${confirmSuccess.tenantName}`
                    : 'Konfirmasi pencairan voucher ke rekening stan'}
                </p>
              </div>
              <button
                type="button"
                onClick={closeConfirmPayout}
                disabled={confirmSubmitting}
                aria-label="Tutup"
                className="min-w-[32px] min-h-[32px] inline-flex items-center justify-center rounded-lg hover:bg-gray-100 text-gray-500 disabled:opacity-50 cursor-pointer"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            {confirmStep === 2 && confirmSuccess ? (
              <div className="px-5 py-6 flex flex-col items-center text-center gap-4 overflow-y-auto animate-scan-pop">
                <div className="w-20 h-20 rounded-full bg-green-100 border-2 border-green-300 flex items-center justify-center animate-scan-pop">
                  <CheckCircle2 className="w-12 h-12 text-green-600" strokeWidth={2.4} />
                </div>
                <div className="space-y-1">
                  <div className="text-lg font-extrabold text-gray-900">Transfer Berhasil</div>
                  <div className="text-2xl font-extrabold text-blue-600 tabular-nums">
                    {formatRupiah(confirmSuccess.amount)}
                  </div>
                </div>
                <div className="w-full rounded-xl bg-gray-50 border border-gray-200 p-4 text-xs space-y-2 text-left">
                  <div className="flex justify-between gap-2">
                    <span className="text-gray-500">Stan Penerima</span>
                    <span className="font-bold text-gray-900 text-right">{confirmSuccess.tenantName}</span>
                  </div>
                  <div className="flex justify-between gap-2">
                    <span className="text-gray-500">No. Referensi</span>
                    <span className="font-mono font-bold text-gray-900 text-right">
                      {confirmSuccess.referenceNo}
                    </span>
                  </div>
                  <div className="flex justify-between gap-2">
                    <span className="text-gray-500">Waktu</span>
                    <span className="font-semibold text-gray-800 text-right tabular-nums">
                      {confirmSuccess.completedAt}
                    </span>
                  </div>
                </div>
                <button
                  type="button"
                  onClick={closeConfirmPayout}
                  className="w-full min-h-[44px] px-4 py-2.5 rounded-xl bg-blue-600 hover:bg-blue-700 text-white font-bold text-xs transition-colors cursor-pointer"
                >
                  Selesai
                </button>
              </div>
            ) : (
              <div className="px-5 py-4 space-y-3.5 overflow-y-auto">
                {/* Kartu Dari (Rekening Operasional UPITRA) */}
                <div className="bg-gray-50 border border-gray-200 rounded-lg p-3 flex items-start gap-3">
                  <div className="w-9 h-9 rounded-lg bg-white border border-gray-200 flex items-center justify-center shrink-0 text-gray-700">
                    <Landmark className="w-4 h-4" strokeWidth={1.75} />
                  </div>
                  <div className="min-w-0 text-xs space-y-0.5">
                    <div className="text-[10px] font-semibold uppercase tracking-wider text-gray-400">
                      Dari
                    </div>
                    <div className="font-bold text-gray-900">Rekening Operasional UPITRA</div>
                    <div className="font-mono text-[11px] text-gray-600">
                      BCA 1234567890 (a.n. UPITRA)
                    </div>
                  </div>
                </div>

                {/* Kartu Ke (Rekening Stan) */}
                <div className="bg-blue-50 border border-blue-200 rounded-lg p-3 flex items-start gap-3">
                  <div className="w-9 h-9 rounded-lg bg-white border border-blue-200 flex items-center justify-center shrink-0 text-blue-600">
                    <CreditCard className="w-4 h-4" strokeWidth={1.75} />
                  </div>
                  <div className="min-w-0 text-xs space-y-0.5">
                    <div className="text-[10px] font-semibold uppercase tracking-wider text-blue-600">
                      Ke
                    </div>
                    <div className="font-bold text-gray-900 truncate">{confirmTarget.tenantName}</div>
                    <div className="font-mono text-[11px] font-semibold text-blue-900">
                      {confirmTarget.bankName || '-'} {confirmTarget.bankAccount || '-'}
                    </div>
                    <div className="text-[11px] text-blue-800">
                      a.n. {confirmTarget.ownerName || confirmTarget.tenantName}
                    </div>
                  </div>
                </div>

                {/* Nominal Transfer */}
                <div className="rounded-lg border border-gray-200 bg-white px-3.5 py-2.5 flex items-center justify-between gap-2">
                  <span className="text-xs font-semibold text-gray-600">Nominal Transfer</span>
                  <span className="text-xl font-extrabold text-blue-600 font-mono tabular-nums">
                    {formatRupiah(confirmTarget.amount)}
                  </span>
                </div>

                {/* Berita Transfer */}
                <div className="space-y-1">
                  <label className="block text-xs font-semibold text-gray-700" htmlFor="confirm-note">
                    Berita Transfer <span className="text-gray-400 font-normal">(opsional)</span>
                  </label>
                  <input
                    id="confirm-note"
                    type="text"
                    value={confirmNote}
                    onChange={(e) => setConfirmNote(e.target.value)}
                    maxLength={120}
                    placeholder="Pencairan voucher Des 2026"
                    className="w-full min-h-[38px] px-3 py-2 rounded-lg border border-gray-200 bg-white text-xs text-gray-900 focus:outline-none focus:ring-2 focus:ring-blue-500/30 focus:border-blue-600"
                  />
                </div>

                {/* Upload Bukti Transfer (Drag & drop atau klik) */}
                <div className="space-y-1.5">
                  <label className="block text-xs font-semibold text-gray-700">
                    Upload Bukti Transfer <span className="text-rose-600">*</span>
                  </label>
                  <input
                    ref={proofInputRef}
                    id="confirm-proof"
                    type="file"
                    accept="image/png,image/jpeg,image/webp"
                    onChange={(e) => {
                      const f = e.target.files?.[0] ?? null
                      void handleConfirmProofChange(f)
                    }}
                    className="hidden"
                  />
                  {!confirmProof ? (
                    <div
                      role="button"
                      tabIndex={0}
                      onClick={() => proofInputRef.current?.click()}
                      onKeyDown={(e) => {
                        if (e.key === 'Enter' || e.key === ' ') {
                          e.preventDefault()
                          proofInputRef.current?.click()
                        }
                      }}
                      onDragOver={(e) => {
                        e.preventDefault()
                        setConfirmDragOver(true)
                      }}
                      onDragLeave={() => setConfirmDragOver(false)}
                      onDrop={(e) => {
                        e.preventDefault()
                        setConfirmDragOver(false)
                        const f = e.dataTransfer.files?.[0] ?? null
                        void handleConfirmProofChange(f)
                      }}
                      className={`rounded-lg border-2 border-dashed p-4 text-center cursor-pointer transition-colors ${
                        confirmDragOver
                          ? 'border-blue-600 bg-blue-50'
                          : 'border-gray-300 bg-gray-50 hover:border-blue-400 hover:bg-blue-50/40'
                      }`}
                    >
                      <Paperclip className="w-5 h-5 mx-auto text-blue-600 mb-1" strokeWidth={1.75} />
                      <div className="text-xs font-semibold text-gray-800">
                        Upload Bukti Transfer 📎
                      </div>
                      <div className="text-[11px] text-gray-500 mt-0.5">
                        Drag &amp; drop atau klik untuk pilih file (PNG/JPG/WebP, max 2MB)
                      </div>
                    </div>
                  ) : (
                    <div className="rounded-lg border border-gray-200 overflow-hidden bg-gray-50">
                      <img
                        src={confirmProof.dataUrl}
                        alt="Pratinjau bukti transfer"
                        className="w-full max-h-36 object-contain bg-white"
                      />
                      <div className="px-3 py-2 flex items-center justify-between gap-2 border-t border-gray-200">
                        <span className="text-[11px] text-gray-600 truncate">
                          {confirmProof.name}
                        </span>
                        <button
                          type="button"
                          onClick={() => {
                            setConfirmProof(null)
                            setConfirmProofError('')
                            if (proofInputRef.current) proofInputRef.current.value = ''
                          }}
                          className="shrink-0 inline-flex items-center gap-1 px-2.5 py-1 rounded-md bg-white border border-gray-300 hover:bg-rose-50 hover:border-rose-300 text-rose-600 text-[11px] font-semibold cursor-pointer"
                        >
                          <Trash2 className="w-3 h-3" />
                          <span>Hapus</span>
                        </button>
                      </div>
                    </div>
                  )}
                  {confirmProofError && (
                    <div className="text-[11px] text-rose-600">{confirmProofError}</div>
                  )}
                </div>

                {/* No. Referensi & Tanggal Transfer */}
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
                  <div className="space-y-1">
                    <label className="block text-xs font-semibold text-gray-700" htmlFor="confirm-ref">
                      No. Referensi <span className="text-rose-600">*</span>
                    </label>
                    <input
                      id="confirm-ref"
                      type="text"
                      value={confirmRef}
                      onChange={(e) => setConfirmRef(e.target.value)}
                      maxLength={120}
                      placeholder="TRX-20261228-001"
                      className="w-full min-h-[38px] px-3 py-2 rounded-lg border border-gray-200 bg-white font-mono text-xs text-gray-900 focus:outline-none focus:ring-2 focus:ring-blue-500/30 focus:border-blue-600"
                    />
                  </div>
                  <div className="space-y-1">
                    <label className="block text-xs font-semibold text-gray-700" htmlFor="confirm-date">
                      Tanggal Transfer <span className="text-rose-600">*</span>
                    </label>
                    <input
                      id="confirm-date"
                      type="date"
                      value={confirmDate}
                      onChange={(e) => setConfirmDate(e.target.value)}
                      className="w-full min-h-[38px] px-3 py-2 rounded-lg border border-gray-200 bg-white text-xs text-gray-900 focus:outline-none focus:ring-2 focus:ring-blue-500/30 focus:border-blue-600"
                    />
                  </div>
                </div>

                {/* Checklist Konfirmasi */}
                <div className="space-y-2 pt-1 border-t border-gray-100">
                  <label className="flex items-start gap-2.5 text-xs text-gray-700 cursor-pointer">
                    <input
                      type="checkbox"
                      checked={confirmChecks.transferred}
                      onChange={(e) =>
                        setConfirmChecks((prev) => ({ ...prev, transferred: e.target.checked }))
                      }
                      className="mt-0.5 w-4 h-4 accent-blue-600 cursor-pointer"
                    />
                    <span>Saya yakin data penerima sudah benar</span>
                  </label>
                  <label className="flex items-start gap-2.5 text-xs text-gray-700 cursor-pointer">
                    <input
                      type="checkbox"
                      checked={confirmChecks.amountMatch}
                      onChange={(e) =>
                        setConfirmChecks((prev) => ({ ...prev, amountMatch: e.target.checked }))
                      }
                      className="mt-0.5 w-4 h-4 accent-blue-600 cursor-pointer"
                    />
                    <span>Nominal sesuai dengan voucher yang dicairkan</span>
                  </label>
                </div>

                {/* Tombol Aksi */}
                <div className="flex justify-end gap-2 pt-2 border-t border-gray-100">
                  <button
                    type="button"
                    onClick={closeConfirmPayout}
                    disabled={confirmSubmitting}
                    className="min-h-[40px] px-4 py-2 rounded-xl border border-gray-300 bg-white hover:bg-gray-50 text-gray-700 font-semibold text-xs disabled:opacity-50 cursor-pointer"
                  >
                    Batal
                  </button>
                  <button
                    type="button"
                    onClick={() => void submitConfirmPayout()}
                    disabled={
                      confirmSubmitting ||
                      !confirmChecks.transferred ||
                      !confirmChecks.amountMatch ||
                      !confirmRef.trim() ||
                      !confirmDate ||
                      !confirmProof
                    }
                    className="min-h-[40px] px-4 py-2 rounded-xl bg-blue-600 hover:bg-blue-700 text-white font-bold text-xs inline-flex items-center gap-1.5 disabled:opacity-50 disabled:cursor-not-allowed cursor-pointer"
                  >
                    <CheckCircle2 className="w-4 h-4" strokeWidth={2} />
                    {confirmSubmitting ? 'Memproses...' : 'Transfer Sekarang'}
                  </button>
                </div>
              </div>
            )}
          </div>
        </div>
      )}
      <ProofModal
        isOpen={proofModal !== null}
        onClose={() => setProofModal(null)}
        proofData={proofModal?.proofData ?? ''}
        referenceNo={proofModal?.referenceNo}
        transferDate={proofModal?.transferDate}
      />
    </div>
  )
}
