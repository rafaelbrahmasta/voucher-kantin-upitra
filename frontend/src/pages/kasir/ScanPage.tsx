import React, { useEffect, useRef, useState, useCallback } from 'react'
import {
  CheckCircle2,
  XCircle,
  AlertCircle,
  AlertTriangle,
  Clock,
  LogOut,
  ChevronRight,
  Loader2,
  RotateCcw,
  Keyboard,
  Camera,
  List,
  Wallet,
  Store,
  Search,
  Upload,
  Save,
  ArrowLeftRight,
  Phone,
  Clock3,
  ShieldCheck,
} from 'lucide-react'
import { api, ApiError } from '../../services/api'
import {
  ScanResult,
  TenantHistoryData,
  PayoutPending,
  TenantProfileData,
} from '../../types'
import { BrandLogo, Card, Badge } from '../../components/ui'
import { CommandSearchModal, CommandSearchItem } from '../../components/ui/CommandSearchModal'

// ─── Tipe tampilan utama ───────────────────────────────────────────────
type View = 'scan' | 'result' | 'history' | 'payout' | 'profile'
const MAX_IMAGE_SIZE_BYTES = 1_048_576

const NAMA_BULAN_ID = [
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

function getTodayWibParts(): { year: number; month: number; day: number } {
  const parts = new Intl.DateTimeFormat('en-CA', {
    timeZone: 'Asia/Jakarta',
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
  }).formatToParts(new Date())
  return {
    year: Number(parts.find((p) => p.type === 'year')?.value ?? 2026),
    month: Number(parts.find((p) => p.type === 'month')?.value ?? 1),
    day: Number(parts.find((p) => p.type === 'day')?.value ?? 1),
  }
}

function getCurrentMonthWib(): string {
  const { year, month } = getTodayWibParts()
  return `${String(year).padStart(4, '0')}-${String(month).padStart(2, '0')}`
}

function getTodayDateWib(): string {
  const { year, month, day } = getTodayWibParts()
  return `${String(year).padStart(4, '0')}-${String(month).padStart(2, '0')}-${String(day).padStart(2, '0')}`
}

function buildMonthOptionsWib(currentMonth: string, maxBack = 12): Array<{ value: string; label: string }> {
  const [yStr, mStr] = currentMonth.split('-')
  const baseYear = Number(yStr) || 2026
  const baseMonth = Number(mStr) || 1
  const out: Array<{ value: string; label: string }> = []
  for (let i = 0; i <= maxBack; i++) {
    const idx = baseYear * 12 + (baseMonth - 1) - i
    const yr = Math.floor(idx / 12)
    const moIdx = ((idx % 12) + 12) % 12
    const val = `${String(yr).padStart(4, '0')}-${String(moIdx + 1).padStart(2, '0')}`
    const nama = `${NAMA_BULAN_ID[moIdx]} ${yr}`
    out.push({ value: val, label: i === 0 ? `${nama} (Bulan Ini)` : nama })
  }
  return out
}

function formatWibDateHeader(dateStr: string): string {
  const [y, m, d] = dateStr.split('-').map(Number)
  if (!y || !m || !d) return dateStr
  return new Date(Date.UTC(y, m - 1, d, 12, 0, 0)).toLocaleDateString('id-ID', {
    weekday: 'long',
    day: 'numeric',
    month: 'short',
    year: 'numeric',
    timeZone: 'Asia/Jakarta',
  })
}

// ─── Format hitung mundur dari detik server ────────────────────────────
function formatCountdown(totalSeconds: number): string {
  const safe = Math.max(0, Math.floor(totalSeconds))
  const minutes = Math.floor(safe / 60)
  const seconds = safe % 60
  return `${String(minutes).padStart(2, '0')}:${String(seconds).padStart(2, '0')}`
}

// ─── Komponen kartu hasil scan ─────────────────────────────────────────
function ResultCard({
  result,
  onReset,
}: {
  result: ScanResult
  onReset: () => void
}) {
  const isOk = result.result === 'ok'
  const configs: Record<
    string,
    { icon: React.ReactNode; label: string; desc: string }
  > = {
    ok: {
      icon: <CheckCircle2 className="w-24 h-24 text-white" strokeWidth={2.2} aria-hidden="true" />,
      label: 'Voucher diterima',
      desc: `Rp${(result.amount ?? 0).toLocaleString('id-ID')} berhasil diklaim`,
    },
    invalid: {
      icon: <XCircle className="w-24 h-24 text-white" strokeWidth={2.2} aria-hidden="true" />,
      label: 'QR tidak valid',
      desc: result.message || 'Kode voucher tidak dikenali atau rusak',
    },
    used: {
      icon: <AlertTriangle className="w-24 h-24 text-white" strokeWidth={2.2} aria-hidden="true" />,
      label: 'Sudah digunakan',
      desc: 'Voucher ini sudah diklaim sebelumnya',
    },
    expired: {
      icon: <Clock className="w-24 h-24 text-white" strokeWidth={2.2} aria-hidden="true" />,
      label: 'Kedaluwarsa',
      desc: 'Voucher hari ini sudah tidak berlaku',
    },
    void: {
      icon: <XCircle className="w-24 h-24 text-white" strokeWidth={2.2} aria-hidden="true" />,
      label: 'Dibatalkan',
      desc: 'Voucher ini sudah dibatalkan',
    },
  }
  const cfg = configs[result.result] ?? configs.invalid

  return (
    <div
      role="alertdialog"
      aria-live="assertive"
      data-theme="kasir"
      className={`fixed inset-0 z-50 flex flex-col items-center justify-between p-6 text-white font-system ${
        isOk ? 'bg-[#1F9D6B]' : 'bg-[#E5484D]'
      }`}
    >
      <div className="pt-4 text-xs font-semibold uppercase tracking-widest text-white/90">
        {isOk ? 'Berhasil' : 'Ditolak'}
      </div>

      <div className="w-full max-w-sm flex flex-col items-center text-center gap-4 my-auto">
        <div className="w-32 h-32 rounded-full bg-white/15 flex items-center justify-center">
          {cfg.icon}
        </div>
        <div className="space-y-1.5">
          <h2 className="text-3xl font-extrabold tracking-tight leading-tight">
            {cfg.label}
          </h2>
          <p className="text-base font-medium text-white/95">{cfg.desc}</p>
        </div>

        {result.staff && (
          <div className="w-full bg-white text-[#151B2D] rounded-[16px] p-4 shadow-lg text-sm space-y-2 text-left mt-2">
            <div className="flex justify-between gap-3">
              <span className="text-[#5F6775]">Pemilik voucher</span>
              <span className="font-bold text-right">{result.staff}</span>
            </div>
            {result.unit && (
              <div className="flex justify-between gap-3">
                <span className="text-[#5F6775]">Unit / fakultas</span>
                <span className="font-medium text-right">{result.unit}</span>
              </div>
            )}
            {isOk && result.amount !== undefined && (
              <div className="flex justify-between gap-3 border-t border-slate-200 pt-2">
                <span className="text-[#5F6775] font-medium">Nilai voucher</span>
                <span className="font-extrabold text-[#146C49] tabular-nums">
                  Rp{result.amount.toLocaleString('id-ID')}
                </span>
              </div>
            )}
          </div>
        )}
      </div>

      <div className="w-full max-w-sm pb-2">
        <button
          type="button"
          onClick={onReset}
          autoFocus
          className={`w-full min-h-[56px] flex items-center justify-center gap-2.5 bg-white rounded-[16px] py-4 text-base font-extrabold shadow-lg active:scale-[0.99] transition-transform cursor-pointer ${
            isOk ? 'text-[#146C49]' : 'text-[#B42329]'
          }`}
        >
          <RotateCcw className="w-5 h-5" strokeWidth={2.2} aria-hidden="true" />
          <span>Pindai lagi</span>
        </button>
      </div>
    </div>
  )
}

// ─── Halaman utama Scanner ─────────────────────────────────────────────
function goToKasirLogin() {
  window.location.assign('/scan/masuk')
}

export default function ScanPage() {
  // State autentikasi & konfigurasi publik
  const [stallName, setStallName] = useState('')
  const [authLoading, setAuthLoading] = useState(true)
  const [voucherValidHours, setVoucherValidHours] = useState('10:00 – 16:00 WIB')
  const [canSwitchStall, setCanSwitchStall] = useState(false)
  const [searchOpen, setSearchOpen] = useState(false)

  // State profil stan kantin
  const [profile, setProfile] = useState<TenantProfileData | null>(null)
  const [profileLoading, setProfileLoading] = useState(false)
  const [profileSaving, setProfileSaving] = useState(false)
  const [profileMessage, setProfileMessage] = useState<{ tone: 'ok' | 'warn' | 'err'; text: string } | null>(null)
  const [profileForm, setProfileForm] = useState({
    name: '',
    description: '',
    menu_category: '',
    open_hours: '10:00 – 16:00 WIB',
    contact_phone: '',
    bank_name: '',
    bank_account: '',
  })
  const [logoPreview, setLogoPreview] = useState<string | null>(null)
  const [coverPreview, setCoverPreview] = useState<string | null>(null)
  const [uploadingKind, setUploadingKind] = useState<'logo' | 'cover' | null>(null)
  const [mediaVersion, setMediaVersion] = useState<number>(0)

  // State view & scan
  const [view, setView] = useState<View>('scan')
  const [manualCode, setManualCode] = useState('')
  const [inputMode, setInputMode] = useState<'camera' | 'manual'>('camera')
  const [scanning, setScanning] = useState(false)
  const [result, setResult] = useState<ScanResult | null>(null)

  // State riwayat bulanan (WIB)
  const [selectedMonth, setSelectedMonth] = useState<string>(() => getCurrentMonthWib())
  const [historyData, setHistoryData] = useState<TenantHistoryData | null>(null)
  const [historyLoading, setHistoryLoading] = useState(false)
  const [historyError, setHistoryError] = useState<string | null>(null)
  const [expandedDates, setExpandedDates] = useState<Record<string, boolean>>({})
  const selectedMonthRef = useRef(selectedMonth)
  selectedMonthRef.current = selectedMonth
  const historyReqIdRef = useRef(0)

  // State pencairan (payout)
  const [payoutPending, setPayoutPending] = useState<PayoutPending | null>(null)
  const [payoutLoaded, setPayoutLoaded] = useState(false)
  const [payoutError, setPayoutError] = useState<string | null>(null)
  const [payoutSubmitting, setPayoutSubmitting] = useState<'confirm' | 'dispute' | null>(null)
  const [disputeMode, setDisputeMode] = useState(false)
  const [disputeReason, setDisputeReason] = useState('')
  const [payoutResult, setPayoutResult] = useState<{
    status: 'confirmed' | 'disputed'
    receiptNo: string | null
    amount: number
  } | null>(null)
  const [remainingSeconds, setRemainingSeconds] = useState(0)

  const payoutFetchingRef = useRef(false)
  const countdownExpiredRef = useRef(false)

  // QR Scanner refs
  const videoRef = useRef<HTMLVideoElement>(null)
  const canvasRef = useRef<HTMLCanvasElement>(null)
  const streamRef = useRef<MediaStream | null>(null)
  const rafRef = useRef<number>(0)
  const scannerRef = useRef<boolean>(false)

  // Prioritaskan Web BarcodeDetector API; fallback dinamis import('jsqr') hanya jika tidak tersedia
  const barcodeDetectorRef = useRef<{
    detect: (source: ImageBitmapSource) => Promise<Array<{ rawValue?: string }>>
  } | null>(null)
  const detectingRef = useRef<boolean>(false)
  const jsqrRef = useRef<any>(null)
  const [scannerLoading, setScannerLoading] = useState(false)
  const [scannerError, setScannerError] = useState<string | null>(null)
  const [cameraActive, setCameraActive] = useState(false)

  // ── Cek autentikasi kasir & jam berlaku ─────────────────────────────
  useEffect(() => {
    checkAuth()
    return () => stopCamera()
  }, [])

  // Shortcut global Ctrl+K / Cmd+K
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        setSearchOpen((prev) => !prev)
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])

  const checkAuth = async () => {
    try {
      const [session, cfg] = await Promise.all([
        api.kasir.me(),
        api.config.get().catch(() => null),
      ])
      if (cfg && cfg.voucherValidHours && !cfg.demoMode) {
        setVoucherValidHours(cfg.voucherValidHours)
      }
      if (session.authenticated) {
        const name = session.stall || session.displayName || 'Stan Kantin'
        setStallName(name)
        setCanSwitchStall(Boolean(session.canSwitchStall || session.masterPaired))
        localStorage.setItem(
          'upitra_kasir_session',
          JSON.stringify({
            authenticated: true,
            role: 'tenant',
            tenantId: session.tenantId,
            stall: name,
          })
        )
        return
      }
      goToKasirLogin()
    } catch {
      goToKasirLogin()
    } finally {
      setAuthLoading(false)
    }
  }

  // ── Muat profil stan kantin ─────────────────────────────────────────
  const fetchProfile = useCallback(async () => {
    setProfileLoading(true)
    try {
      const res = await api.kasir.getProfile()
      const p = res.profile
      setProfile(p)
      setStallName(p.name)
      setProfileForm({
        name: p.name || '',
        description: p.description || '',
        menu_category: p.menuCategory || '',
        open_hours: p.openHours || '10:00 – 16:00 WIB',
        contact_phone: p.contactPhone || '',
        bank_name: p.bankName || '',
        bank_account: p.bankAccount || '',
      })
    } catch (err) {
      if (err instanceof ApiError && err.status === 401) {
        goToKasirLogin()
        return
      }
      setProfileMessage({
        tone: 'err',
        text: err instanceof Error ? err.message : 'Gagal memuat profil stan.',
      })
    } finally {
      setProfileLoading(false)
    }
  }, [])

  useEffect(() => {
    if (view === 'profile' && !authLoading) {
      void fetchProfile()
    }
  }, [view, authLoading, fetchProfile])

  // Bersihkan preview blob URL saat unmount / berubah
  useEffect(() => {
    return () => {
      if (logoPreview) URL.revokeObjectURL(logoPreview)
    }
  }, [logoPreview])
  useEffect(() => {
    return () => {
      if (coverPreview) URL.revokeObjectURL(coverPreview)
    }
  }, [coverPreview])

  // ── Muat riwayat bulanan stan ───────────────────────────────────────
  const fetchHistory = useCallback(async (month: string) => {
    const reqId = ++historyReqIdRef.current
    setHistoryLoading(true)
    setHistoryError(null)
    try {
      const res = await api.kasir.getHistory(month)
      if (reqId !== historyReqIdRef.current) return
      setHistoryData(res)
    } catch (err) {
      if (reqId !== historyReqIdRef.current) return
      if (err instanceof ApiError && err.status === 401) {
        goToKasirLogin()
        return
      }
      setHistoryError(
        err instanceof Error ? err.message : 'Gagal memuat riwayat transaksi bulanan.'
      )
    } finally {
      if (reqId === historyReqIdRef.current) {
        setHistoryLoading(false)
      }
    }
  }, [])

  // ── Muat ulang otomatis tab Riwayat: saat dibuka, fokus, 30s terlihat; stop saat tersembunyi ──
  useEffect(() => {
    if (view !== 'history' || authLoading) return

    let stopped = false
    let intervalId: number | undefined
    let lastTriggerAt = 0

    const stopPolling = () => {
      if (intervalId !== undefined) {
        window.clearInterval(intervalId)
        intervalId = undefined
      }
    }

    const startPolling = () => {
      stopPolling()
      if (stopped || document.hidden) return
      intervalId = window.setInterval(() => {
        if (!stopped && !document.hidden) {
          void fetchHistory(selectedMonthRef.current)
        }
      }, 30_000)
    }

    const triggerRefresh = (force: boolean) => {
      if (stopped || document.hidden) return
      const nowMs = Date.now()
      if (!force && nowMs - lastTriggerAt < 500) {
        startPolling()
        return
      }
      lastTriggerAt = nowMs
      void fetchHistory(selectedMonthRef.current)
      startPolling()
    }

    if (!document.hidden) {
      triggerRefresh(true)
    }

    const handleVisibility = () => {
      if (document.hidden) {
        stopPolling()
      } else {
        triggerRefresh(false)
      }
    }

    const handleFocus = () => {
      if (!document.hidden) {
        triggerRefresh(false)
      }
    }

    document.addEventListener('visibilitychange', handleVisibility)
    window.addEventListener('focus', handleFocus)

    return () => {
      stopped = true
      stopPolling()
      document.removeEventListener('visibilitychange', handleVisibility)
      window.removeEventListener('focus', handleFocus)
    }
  }, [view, authLoading, selectedMonth, fetchHistory])

  // ── Muat payout pending milik tenant (tanpa request bertumpuk) ───────
  const fetchPendingPayout = useCallback(async () => {
    if (payoutFetchingRef.current) return
    payoutFetchingRef.current = true
    try {
      const res = await api.kasir.getPendingPayout()
      const pending = res.pending ?? null
      setPayoutPending(pending)
      setRemainingSeconds(pending ? pending.remaining_seconds : 0)
      if (pending) {
        if (pending.remaining_seconds > 0) countdownExpiredRef.current = false
        setPayoutResult(null)
      }
      setPayoutError(null)
    } catch (err) {
      if (err instanceof ApiError && err.status === 401) {
        goToKasirLogin()
        return
      }
      if (err instanceof ApiError && err.status === 404) {
        setPayoutError('Data pencairan tidak ditemukan. Memuat ulang...')
      } else {
        setPayoutError(
          err instanceof Error ? err.message : 'Gagal memuat data pencairan.'
        )
      }
    } finally {
      payoutFetchingRef.current = false
      setPayoutLoaded(true)
    }
  }, [])

  // ── Polling 3 detik hanya saat tab Pencairan aktif & terlihat ────────
  useEffect(() => {
    if (view !== 'payout' || authLoading) return

    let stopped = false
    let intervalId: number | undefined

    const run = () => {
      if (stopped || document.hidden || payoutSubmitting !== null) return
      void fetchPendingPayout()
    }

    run()
    intervalId = window.setInterval(run, 3000)

    const handleVisibility = () => {
      if (!document.hidden) run()
    }
    document.addEventListener('visibilitychange', handleVisibility)

    return () => {
      stopped = true
      if (intervalId !== undefined) window.clearInterval(intervalId)
      document.removeEventListener('visibilitychange', handleVisibility)
    }
  }, [view, authLoading, payoutSubmitting, fetchPendingPayout])

  // ── Hitung mundur lokal, nilai server tetap sumber kebenaran ─────────
  useEffect(() => {
    if (view !== 'payout') return
    if (!payoutPending || payoutResult || payoutSubmitting) return

    if (remainingSeconds <= 0) {
      if (!countdownExpiredRef.current) {
        countdownExpiredRef.current = true
        void fetchPendingPayout()
      }
      return
    }

    const timeout = window.setTimeout(() => {
      setRemainingSeconds((prev) => Math.max(0, prev - 1))
    }, 1000)

    return () => window.clearTimeout(timeout)
  }, [view, payoutPending, payoutResult, payoutSubmitting, remainingSeconds, fetchPendingPayout])

  // ── Konfirmasi penerimaan dana ──────────────────────────────────────
  const handleConfirmPayout = async () => {
    if (!payoutPending || payoutSubmitting) return
    const { id, receipt_no, amount } = payoutPending
    setPayoutSubmitting('confirm')
    setPayoutError(null)
    try {
      const res = await api.kasir.confirmPayout(id)
      setPayoutResult({
        status: 'confirmed',
        receiptNo: res.receiptNo || receipt_no,
        amount: res.amount ?? amount,
      })
      setPayoutPending(null)
      setRemainingSeconds(0)
      setDisputeMode(false)
      setDisputeReason('')
      countdownExpiredRef.current = false
      await fetchPendingPayout()
    } catch (err) {
      if (err instanceof ApiError && err.status === 401) {
        goToKasirLogin()
        return
      }
      if (err instanceof ApiError && err.status === 409) {
        setPayoutError(
          'Pencairan sudah tidak berstatus pending atau sudah kedaluwarsa. Data dimuat ulang.'
        )
      } else if (err instanceof ApiError && err.status === 404) {
        setPayoutError('Pencairan tidak ditemukan untuk stan ini. Data dimuat ulang.')
      } else {
        setPayoutError(
          err instanceof Error ? err.message : 'Gagal mengonfirmasi pencairan.'
        )
      }
      await fetchPendingPayout()
    } finally {
      setPayoutSubmitting(null)
    }
  }

  // ── Kirim sanggahan (dispute) ───────────────────────────────────────
  const handleDisputePayout = async () => {
    if (!payoutPending || payoutSubmitting) return
    const reason = disputeReason.trim()
    if (!reason) {
      setPayoutError('Alasan sanggahan wajib diisi.')
      return
    }
    if (reason.length > 500) {
      setPayoutError('Alasan sanggahan maksimal 500 karakter.')
      return
    }

    const { id, receipt_no, amount } = payoutPending
    setPayoutSubmitting('dispute')
    setPayoutError(null)
    try {
      await api.kasir.disputePayout(id, reason)
      setPayoutResult({ status: 'disputed', receiptNo: receipt_no, amount })
      setPayoutPending(null)
      setRemainingSeconds(0)
      setDisputeMode(false)
      setDisputeReason('')
      countdownExpiredRef.current = false
      await fetchPendingPayout()
    } catch (err) {
      if (err instanceof ApiError && err.status === 401) {
        goToKasirLogin()
        return
      }
      if (err instanceof ApiError && err.status === 409) {
        setPayoutError(
          'Pencairan sudah tidak berstatus pending atau sudah kedaluwarsa. Data dimuat ulang.'
        )
      } else if (err instanceof ApiError && err.status === 404) {
        setPayoutError('Pencairan tidak ditemukan untuk stan ini. Data dimuat ulang.')
      } else {
        setPayoutError(
          err instanceof Error ? err.message : 'Gagal mengirim sanggahan.'
        )
      }
      await fetchPendingPayout()
    } finally {
      setPayoutSubmitting(null)
    }
  }

  // ── Muat pemindai: prioritas BarcodeDetector native, fallback dinamis jsQR ──
  const loadJsqrFallback = useCallback(async (): Promise<boolean> => {
    if (jsqrRef.current) return true
    setScannerLoading(true)
    setScannerError(null)
    try {
      const jsqrMod = await import('jsqr')
      jsqrRef.current = jsqrMod.default ?? jsqrMod
      return true
    } catch {
      setScannerError(
        'Gagal memuat pustaka pemindai QR (jaringan lambat atau tidak stabil). Periksa koneksi internet Anda, lalu klik Coba Lagi, muat ulang halaman, atau gunakan tombol Ketik Kode untuk memasukkan kode voucher secara manual.'
      )
      return false
    } finally {
      setScannerLoading(false)
    }
  }, [])

  const loadScannerLibs = useCallback(async (): Promise<boolean> => {
    if (barcodeDetectorRef.current || jsqrRef.current) return true

    const NativeDetector = (window as any).BarcodeDetector
    if (typeof NativeDetector === 'function') {
      try {
        const formats: string[] =
          typeof NativeDetector.getSupportedFormats === 'function'
            ? await NativeDetector.getSupportedFormats()
            : ['qr_code']
        if (formats.includes('qr_code')) {
          barcodeDetectorRef.current = new NativeDetector({ formats: ['qr_code'] })
          return true
        }
      } catch {
        // Fallback ke jsQR jika BarcodeDetector gagal diinisialisasi
      }
    }

    return loadJsqrFallback()
  }, [loadJsqrFallback])

  // ── Inisialisasi Kamera & QR Scanner (rear mobile + fallback webcam) ─
  const startCamera = useCallback(async () => {
    try {
      stopCamera()
      setScannerError(null)
      setCameraActive(false)
      if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) {
        setScannerError(
          'Kamera tidak tersedia pada browser ini. Gunakan HTTPS/localhost atau tab Ketik Kode.'
        )
        return
      }
      const ready = await loadScannerLibs()
      if (!ready) {
        return
      }
      let stream: MediaStream
      try {
        stream = await navigator.mediaDevices.getUserMedia({
          video: { facingMode: { ideal: 'environment' }, width: { ideal: 640 } },
        })
      } catch {
        // Fallback ke webcam default (laptop / desktop)
        stream = await navigator.mediaDevices.getUserMedia({ video: true })
      }
      streamRef.current = stream
      if (videoRef.current) {
        videoRef.current.srcObject = stream
        videoRef.current.setAttribute('playsinline', 'true')
        await videoRef.current.play()
        scannerRef.current = true
        setCameraActive(true)
        tick()
      }
    } catch (err: any) {
      setCameraActive(false)
      const msg =
        err?.name === 'NotAllowedError'
          ? 'Izin kamera ditolak oleh browser. Izinkan akses kamera lalu klik Coba Nyalakan Kamera, atau gunakan tab Ketik Kode.'
          : 'Kamera tidak ditemukan atau sedang dipakai aplikasi lain. Gunakan tab Ketik Kode di bawah.'
      setScannerError(msg)
    }
  }, [loadScannerLibs])

  const stopCamera = () => {
    scannerRef.current = false
    detectingRef.current = false
    setCameraActive(false)
    if (rafRef.current) {
      cancelAnimationFrame(rafRef.current)
    }
    if (streamRef.current) {
      streamRef.current.getTracks().forEach((t) => t.stop())
      streamRef.current = null
    }
  }

  // Loop pemindaian QR: prioritaskan native BarcodeDetector, fallback ke Canvas + jsQR
  const tick = () => {
    if (!scannerRef.current) return
    const video = videoRef.current
    if (video && video.readyState === video.HAVE_ENOUGH_DATA) {
      const detector = barcodeDetectorRef.current
      if (detector) {
        if (!detectingRef.current) {
          detectingRef.current = true
          detector
            .detect(video)
            .then((codes) => {
              detectingRef.current = false
              if (!scannerRef.current) return
              const val = codes.find((c) => c.rawValue)?.rawValue
              if (val) {
                handleScanPayload(val)
                return
              }
              rafRef.current = requestAnimationFrame(tick)
            })
            .catch(async () => {
              detectingRef.current = false
              barcodeDetectorRef.current = null
              const ok = await loadJsqrFallback()
              if (ok && scannerRef.current) {
                rafRef.current = requestAnimationFrame(tick)
              }
            })
          return
        }
      } else {
        const canvas = canvasRef.current
        const jsQR = jsqrRef.current
        if (canvas && jsQR) {
          canvas.width = video.videoWidth
          canvas.height = video.videoHeight
          const ctx = canvas.getContext('2d')
          if (ctx) {
            ctx.drawImage(video, 0, 0, canvas.width, canvas.height)
            const imgData = ctx.getImageData(0, 0, canvas.width, canvas.height)
            const qr = jsQR(imgData.data, imgData.width, imgData.height, {
              inversionAttempts: 'dontInvert',
            })
            if (qr && qr.data) {
              handleScanPayload(qr.data)
              return
            }
          }
        }
      }
    }
    rafRef.current = requestAnimationFrame(tick)
  }

  // Aktifkan / matikan kamera saat tab/mode berubah
  useEffect(() => {
    if (view === 'scan' && inputMode === 'camera' && !authLoading) {
      startCamera()
    } else {
      stopCamera()
    }
  }, [view, inputMode, authLoading, startCamera])

  // Daftarkan service worker hanya dari halaman /scan dengan scope '/scan'.
  // Tidak mendaftarkan untuk rute admin atau finance (halaman lain tidak memuat SW ini).
  // Service worker hanya berjalan di HTTPS atau localhost; pada http://IP-KAMPUS tidak aktif.
  // Halaman tetap berfungsi normal tanpa service worker (pendaftaran gagal diabaikan).
  useEffect(() => {
    if (typeof navigator === 'undefined' || !('serviceWorker' in navigator)) return
    const isSecure =
      location.protocol === 'https:' ||
      location.hostname === 'localhost' ||
      location.hostname === '127.0.0.1'
    if (!isSecure) return
    navigator.serviceWorker
      .register('/sw.js', { scope: '/scan' })
      .catch(() => {
        // Diabaikan: browser tanpa dukungan SW, konteks non-HTTPS, atau gagal lain.
        // Halaman scan tetap berfungsi normal tanpa service worker.
      })
  }, [])

  // ── Kirim payload scan ke server ────────────────────────────────────
  const handleScanPayload = async (payload: string) => {
    if (scanning) return
    setScanning(true)
    stopCamera()

    try {
      const res = await api.kasir.scanVoucher(payload)
      setResult(res)
      setView('result')
      if (res.result === 'ok') {
        void fetchHistory(selectedMonthRef.current)
      }
    } catch (err: any) {
      setResult({
        result: 'invalid',
        message: err.message || 'Gagal memproses voucher',
      })
      setView('result')
    } finally {
      setScanning(false)
    }
  }

  // ── Submit input kode manual ────────────────────────────────────────
  const handleManualSubmit = (e: React.FormEvent) => {
    e.preventDefault()
    if (!manualCode.trim()) return
    handleScanPayload(manualCode.trim())
  }

  // ── Reset scanner untuk scan berikutnya ─────────────────────────────
  const resetScan = () => {
    setResult(null)
    setManualCode('')
    setView('scan')
    if (inputMode === 'camera') {
      startCamera()
    }
  }

  // ── Simpan profil & rekening stan ───────────────────────────────────
  const handleSaveProfile = async (e: React.FormEvent) => {
    e.preventDefault()
    if (!profileForm.name.trim()) {
      setProfileMessage({ tone: 'err', text: 'Nama stan wajib diisi.' })
      return
    }
    setProfileSaving(true)
    setProfileMessage(null)
    try {
      const res = await api.kasir.updateProfile(profileForm)
      setProfile(res.profile)
      setStallName(res.profile.name)
      setProfileMessage(
        res.bankChangePending
          ? {
              tone: 'warn',
              text: 'Profil tersimpan. Perubahan rekening ditandai menunggu verifikasi Biro Keuangan sebelum pencairan.',
            }
          : { tone: 'ok', text: 'Profil stan berhasil disimpan.' }
      )
    } catch (err: any) {
      setProfileMessage({
        tone: 'err',
        text: err?.message || 'Gagal menyimpan profil stan.',
      })
    } finally {
      setProfileSaving(false)
    }
  }

  // ── Unggah logo / foto sampul stan (validasi <= 1 MB) ───────────────
  const handleImageUpload = async (kind: 'logo' | 'cover', file: File | null) => {
    if (!file) return
    if (file.size > MAX_IMAGE_SIZE_BYTES) {
      setProfileMessage({
        tone: 'err',
        text: `Ukuran file terlalu besar (${Math.round(file.size / 1024)} KB). Maksimal 1 MB.`,
      })
      return
    }
    if (!['image/png', 'image/jpeg', 'image/webp'].includes(file.type)) {
      setProfileMessage({
        tone: 'err',
        text: 'Format gambar harus PNG, JPG, atau WebP.',
      })
      return
    }

    const previewUrl = URL.createObjectURL(file)
    if (kind === 'logo') setLogoPreview(previewUrl)
    else setCoverPreview(previewUrl)

    setUploadingKind(kind)
    setProfileMessage(null)
    try {
      await api.kasir.uploadProfileImage(kind, file)
      setMediaVersion(Date.now())
      await fetchProfile()
      setProfileMessage({
        tone: 'ok',
        text: kind === 'logo' ? 'Foto profil/logo stan berhasil diperbarui.' : 'Foto sampul stan berhasil diperbarui.',
      })
      if (kind === 'logo') setLogoPreview(null)
      else setCoverPreview(null)
    } catch (err: any) {
      setProfileMessage({
        tone: 'err',
        text: err?.message || 'Gagal mengunggah gambar.',
      })
    } finally {
      setUploadingKind(null)
    }
  }

  // ── Ganti stan (hanya untuk perangkat Master Pairing) ───────────────
  const handleSwitchStall = async () => {
    try {
      localStorage.removeItem('upitra_kasir_session')
      await api.kasir.logout('stall')
    } finally {
      goToKasirLogin()
    }
  }

  // ── Logout kasir ────────────────────────────────────────────────────
  const handleLogout = async () => {
    try {
      localStorage.removeItem('upitra_kasir_session')
      await api.kasir.logout('all')
    } finally {
      goToKasirLogin()
    }
  }

  const kasirCommandItems: CommandSearchItem[] = [
    {
      id: 'tab-scan',
      label: 'Pindai QR Voucher',
      group: 'Navigasi Kasir',
      subtitle: 'Kamera & input kode manual',
      icon: Camera,
      onSelect: () => setView('scan'),
    },
    {
      id: 'tab-history',
      label: 'Riwayat Transaksi',
      group: 'Navigasi Kasir',
      subtitle: 'Rekap bulanan WIB',
      icon: List,
      onSelect: () => setView('history'),
    },
    {
      id: 'tab-payout',
      label: 'Pencairan Dana',
      group: 'Navigasi Kasir',
      subtitle: 'Konfirmasi pencairan dari Biro Keuangan',
      icon: Wallet,
      onSelect: () => setView('payout'),
    },
    {
      id: 'tab-profile',
      label: 'Profil Stan Kantin',
      group: 'Navigasi Kasir',
      subtitle: 'Identitas, foto, jam operasional & rekening',
      icon: Store,
      onSelect: () => setView('profile'),
    },
    ...(canSwitchStall
      ? [
          {
            id: 'act-switch-stall',
            label: 'Ganti Stan Kantin',
            group: 'Aksi Cepat',
            subtitle: 'Kembali ke pemilih stan Master Pairing',
            icon: ArrowLeftRight,
            onSelect: () => void handleSwitchStall(),
          },
        ]
      : []),
  ]

  const currentMonthWib = getCurrentMonthWib()
  const todayDateWib = getTodayDateWib()
  const monthOptions = buildMonthOptionsWib(currentMonthWib, 12)

  if (authLoading) {
    return (
      <div
        data-theme="kasir"
        className="min-h-screen bg-frame-bg flex items-center justify-center font-system text-muted"
      >
        <div className="flex items-center gap-3">
          <Loader2 className="w-5 h-5 animate-spin text-[#4688BD]" strokeWidth={1.75} />
          <span className="text-xs font-semibold">Memuat portal kasir UPITRA...</span>
        </div>
      </div>
    )
  }

  return (
    <div
      data-theme="kasir"
      className="min-h-screen bg-frame-bg text-ink font-system flex flex-col max-w-md mx-auto border-x border-line"
    >
      {/* ── Header ringkas mobile-first ── */}
      <header className="sticky top-0 z-30 bg-surface border-b border-line px-4 py-3">
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2.5 min-w-0">
            <BrandLogo variant="compact" size="sm" />
            <div className="min-w-0">
              <div className="flex items-center gap-1.5 min-w-0">
                <div className="text-sm font-bold text-ink leading-tight truncate">
                  {stallName}
                </div>
              </div>
              <div className="text-[11px] text-accent-text font-semibold">
                Kasir Canteen UPITRA
              </div>
            </div>
          </div>

          <div className="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              onClick={() => setSearchOpen(true)}
              aria-label="Cari cepat (Ctrl+K)"
              title="Pencarian cepat (Ctrl+K)"
              className="min-h-[40px] w-[40px] flex items-center justify-center text-muted hover:text-ink bg-surface hover:bg-frame-bg border border-line rounded-[12px] transition-colors cursor-pointer"
            >
              <Search className="w-4 h-4" strokeWidth={1.75} aria-hidden="true" />
            </button>
            <button
              type="button"
              onClick={handleLogout}
              className="min-h-[40px] flex items-center gap-1.5 text-xs text-muted hover:text-bad-text bg-surface hover:bg-bad-soft border border-line hover:border-bad/30 px-3 py-1.5 rounded-[12px] transition-colors font-semibold cursor-pointer"
            >
              <LogOut className="w-4 h-4" strokeWidth={1.75} aria-hidden="true" />
              <span>Keluar</span>
            </button>
          </div>
        </div>
      </header>

      {/* ── Main content (padding bawah untuk nav tab besar) ── */}
      <main className="flex-1 p-4 pb-24 space-y-4 overflow-y-auto">
        {/* Security & Operating Hours Banner */}
        <Card padding="sm" className="flex items-center justify-between gap-2 text-[11px]">
          <div className="flex items-center gap-2 min-w-0">
            <span className="w-2 h-2 rounded-full bg-brand-emerald shrink-0"></span>
            <span className="font-bold text-ink truncate">
              {voucherValidHours}
            </span>
          </div>
          <Badge tone="emerald">HMAC-SHA256</Badge>
        </Card>

        {/* ======= VIEW: SCAN ======= */}
        {(view === 'scan' || view === 'result') && (
          <>
            {view === 'scan' && (
              <>
                {window.location.protocol !== 'https:' &&
                  window.location.hostname !== 'localhost' &&
                  window.location.hostname !== '127.0.0.1' && (
                    <div className="bg-amber-50 border border-amber-200 text-amber-800 text-[11px] p-3 rounded-xl flex items-center gap-2">
                      <AlertCircle className="w-4 h-4 text-amber-600 shrink-0" strokeWidth={1.5} />
                      <span>
                        Akses HTTP: Browser HP membatasi kamera di HTTP. Buka via HTTPS atau
                        gunakan tab <b>Ketik Kode</b> di bawah.
                      </span>
                    </div>
                  )}

                {/* Error pemindai / kamera */}
                {scannerError && (
                  <div className="bg-rose-50 border border-rose-200 text-rose-700 text-[11px] p-3 rounded-xl flex items-start gap-2">
                    <AlertCircle className="w-4 h-4 text-rose-500 shrink-0 mt-0.5" strokeWidth={1.5} />
                    <div>
                      <span className="font-semibold">{scannerError}</span>
                      <button
                        type="button"
                        onClick={() => {
                          setScannerError(null)
                          barcodeDetectorRef.current = null
                          jsqrRef.current = null
                          setInputMode('camera')
                          void startCamera()
                        }}
                        className="mt-2 inline-flex items-center gap-1 text-xs text-brand-blue underline underline-offset-4 font-semibold hover:text-brand-blue-hover cursor-pointer"
                      >
                        Coba nyalakan kamera
                      </button>
                    </div>
                  </div>
                )}

                <div className="flex gap-2">
                  <button
                    type="button"
                    onClick={() => setInputMode('camera')}
                    className={`flex-1 min-h-[42px] flex items-center justify-center gap-2 py-2 rounded-xl text-xs font-semibold border transition-colors cursor-pointer ${
                      inputMode === 'camera'
                        ? 'bg-brand-blue border-brand-blue text-white'
                        : 'bg-surface border-line text-ink-secondary hover:bg-slate-50'
                    }`}
                  >
                    <Camera className="w-4 h-4" strokeWidth={1.5} />
                    <span>Kamera</span>
                  </button>
                  <button
                    type="button"
                    onClick={() => setInputMode('manual')}
                    className={`flex-1 min-h-[42px] flex items-center justify-center gap-2 py-2 rounded-xl text-xs font-semibold border transition-colors cursor-pointer ${
                      inputMode === 'manual'
                        ? 'bg-brand-blue border-brand-blue text-white'
                        : 'bg-surface border-line text-ink-secondary hover:bg-slate-50'
                    }`}
                  >
                    <Keyboard className="w-4 h-4" strokeWidth={1.5} />
                    <span>Ketik Kode</span>
                  </button>
                </div>

                {/* Kamera viewfinder */}
                {inputMode === 'camera' && (
                  <div className="relative rounded-2xl overflow-hidden bg-slate-900 aspect-square border border-line shadow-card">
                    <video
                      ref={videoRef}
                      className="w-full h-full object-cover"
                      muted
                      playsInline
                    />
                    <canvas ref={canvasRef} className="hidden" />

                    <div className="absolute inset-0 flex items-center justify-center pointer-events-none">
                      <div className="relative w-52 h-52">
                        <div className="absolute top-0 left-0 w-10 h-10 border-t-4 border-l-4 border-blue-400 rounded-tl-lg" />
                        <div className="absolute top-0 right-0 w-10 h-10 border-t-4 border-r-4 border-blue-400 rounded-tr-lg" />
                        <div className="absolute bottom-0 left-0 w-10 h-10 border-b-4 border-l-4 border-blue-400 rounded-bl-lg" />
                        <div className="absolute bottom-0 right-0 w-10 h-10 border-b-4 border-r-4 border-blue-400 rounded-br-lg" />
                        <div className="absolute left-2 right-2 top-1/2 h-0.5 bg-blue-400 animate-laser shadow-[0_0_12px_#60a5fa]" />
                      </div>
                    </div>

                    <div className="absolute bottom-3 left-0 right-0 flex justify-center">
                      {scanning ? (
                        <div className="flex items-center gap-2 bg-slate-900/80 backdrop-blur rounded-full px-4 py-1.5 text-xs text-blue-300 font-semibold">
                          <Loader2 className="w-3.5 h-3.5 animate-spin" strokeWidth={1.5} />
                          <span>Memproses voucher...</span>
                        </div>
                      ) : scannerLoading ? (
                        <div className="flex items-center gap-2 bg-slate-900/80 backdrop-blur rounded-full px-4 py-1.5 text-xs text-slate-200 font-medium">
                          <Loader2 className="w-3.5 h-3.5 animate-spin" strokeWidth={1.5} />
                          <span>Memuat pemindai QR...</span>
                        </div>
                      ) : (
                        <div className="bg-slate-900/80 backdrop-blur rounded-full px-4 py-1.5 text-xs text-slate-200 font-medium">
                          {cameraActive
                            ? 'Arahkan kamera ke QR code voucher'
                            : 'Menunggu izin kamera...'}
                        </div>
                      )}
                    </div>
                  </div>
                )}

                {/* Input kode manual */}
                {inputMode === 'manual' && (
                  <Card padding="sm">
                    <form onSubmit={handleManualSubmit} className="space-y-3">
                      <div>
                        <label className="block text-xs font-semibold text-ink mb-1">
                          Nomor Kode Voucher atau Teks QR
                        </label>
                        <p className="text-[11px] text-ink-secondary mb-2">
                          Masukkan Nomor Kode yang tertera di bawah gambar QR Code pada email staf
                          penerima.
                        </p>
                        <input
                          type="text"
                          value={manualCode}
                          onChange={(e) => setManualCode(e.target.value)}
                          placeholder="mis. UP-2026-X89K2P atau kode dari email"
                          className="w-full min-h-[44px] bg-subtle border border-line text-ink rounded-xl px-4 py-3 text-sm focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue font-mono font-bold"
                          autoComplete="off"
                          autoFocus
                        />
                      </div>
                      <button
                        type="submit"
                        disabled={!manualCode.trim() || scanning}
                        className="w-full min-h-[44px] flex items-center justify-center gap-2 bg-brand-blue hover:bg-brand-blue-hover disabled:opacity-40 text-white font-semibold rounded-xl py-2.5 text-xs shadow-card transition-colors cursor-pointer"
                      >
                        {scanning ? (
                          <Loader2 className="w-4 h-4 animate-spin" strokeWidth={1.5} />
                        ) : (
                          <ChevronRight className="w-4 h-4" strokeWidth={1.5} />
                        )}
                        <span>{scanning ? 'Memproses...' : 'Proses Voucher'}</span>
                      </button>
                    </form>
                  </Card>
                )}
              </>
            )}

            {/* Hasil scan */}
            {view === 'result' && result && <ResultCard result={result} onReset={resetScan} />}
          </>
        )}

        {/* ======= VIEW: RIWAYAT BULANAN ======= */}
        {view === 'history' && (
          <div className="space-y-4">
            {/* Pemilih Bulan (WIB) */}
            <Card padding="sm" className="flex items-center justify-between gap-3">
              <label
                htmlFor="history-month-select"
                className="text-xs font-bold text-ink shrink-0"
              >
                Bulan (WIB)
              </label>
              <select
                id="history-month-select"
                value={selectedMonth}
                onChange={(e) => setSelectedMonth(e.target.value)}
                className="flex-1 min-h-[40px] bg-subtle border border-line rounded-xl px-3 py-2 text-xs font-semibold text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue cursor-pointer"
              >
                {monthOptions.map((opt) => (
                  <option key={opt.value} value={opt.value}>
                    {opt.label}
                  </option>
                ))}
              </select>
            </Card>

            {historyError && (
              <div className="bg-rose-50 border border-rose-200 text-rose-700 text-[11px] p-3 rounded-xl flex items-start gap-2">
                <AlertCircle className="w-4 h-4 text-rose-500 shrink-0 mt-0.5" strokeWidth={1.5} />
                <span>{historyError}</span>
              </div>
            )}

            {/* Ringkasan Bulan */}
            <div className="grid grid-cols-3 gap-2.5">
              <Card padding="sm" className="text-center">
                <div className="text-2xl font-extrabold text-brand-blue tabular-nums">
                  {historyData?.count ?? 0}
                </div>
                <div className="text-[11px] text-ink-secondary font-medium mt-1">
                  Jumlah Scan
                </div>
              </Card>
              <Card padding="sm" className="text-center">
                <div className="text-base sm:text-lg font-extrabold text-emerald-700 font-mono tabular-nums leading-8">
                  Rp{(historyData?.total ?? 0).toLocaleString('id')}
                </div>
                <div className="text-[11px] text-ink-secondary font-medium mt-1">
                  Total Nominal
                </div>
              </Card>
              <Card padding="sm" className="text-center">
                <div className="text-2xl font-extrabold text-rose-600 tabular-nums">
                  {historyData?.void_count ?? 0}
                </div>
                <div className="text-[11px] text-ink-secondary font-medium mt-1">
                  Dibatalkan
                </div>
              </Card>
            </div>

            {/* Daftar Dikelompokkan per Tanggal */}
            <Card padding="sm" className="space-y-3">
              <div className="flex items-center justify-between border-b border-slate-100 pb-2">
                <span className="text-xs font-bold text-ink">Log Transaksi per Tanggal</span>
                {historyLoading ? (
                  <span className="inline-flex items-center gap-1 text-[11px] text-brand-blue font-medium">
                    <Loader2 className="w-3 h-3 animate-spin" strokeWidth={1.5} />
                    <span>Memuat...</span>
                  </span>
                ) : (
                  <Badge tone="slate">
                    {monthOptions.find((o) => o.value === selectedMonth)?.value ?? selectedMonth}
                  </Badge>
                )}
              </div>

              {historyLoading && !historyData ? (
                <div className="py-8 flex items-center justify-center gap-2 text-xs text-ink-secondary">
                  <Loader2 className="w-4 h-4 animate-spin text-brand-blue" strokeWidth={1.5} />
                  <span>Memuat riwayat bulan...</span>
                </div>
              ) : historyData && historyData.days.length > 0 ? (
                <div className="space-y-2.5">
                  {historyData.days.map((day, dayIdx) => {
                    const isOpen = expandedDates[day.date] ?? dayIdx === 0
                    const isTodayWib = day.date === todayDateWib
                    return (
                      <div
                        key={day.date}
                        className="border border-line rounded-xl overflow-hidden bg-surface"
                      >
                        <button
                          type="button"
                          aria-expanded={isOpen}
                          onClick={() =>
                            setExpandedDates((prev) => ({ ...prev, [day.date]: !isOpen }))
                          }
                          className="w-full px-3.5 py-2.5 bg-subtle/70 hover:bg-subtle flex items-center justify-between gap-2 text-left transition-colors cursor-pointer"
                        >
                          <div className="flex items-center gap-2 min-w-0">
                            <ChevronRight
                              className={`w-4 h-4 text-ink-secondary shrink-0 transition-transform ${
                                isOpen ? 'rotate-90' : ''
                              }`}
                              strokeWidth={1.5}
                            />
                            <div className="min-w-0">
                              <div className="flex items-center gap-1.5 flex-wrap">
                                <span className="text-xs font-bold text-ink">
                                  {formatWibDateHeader(day.date)}
                                </span>
                                {isTodayWib && <Badge tone="blue">Hari ini</Badge>}
                                {day.void_count > 0 && (
                                  <Badge tone="rose">{day.void_count} batal</Badge>
                                )}
                              </div>
                            </div>
                          </div>
                          <div className="text-right shrink-0">
                            <div className="text-xs font-bold text-ink tabular-nums">
                              {day.count} scan ·{' '}
                              <span className="text-emerald-700 font-mono">
                                Rp{day.total.toLocaleString('id')}
                              </span>
                            </div>
                          </div>
                        </button>

                        {isOpen && (
                          <div className="px-3.5 py-2 divide-y divide-slate-100">
                            {day.items.map((tx) => (
                              <div
                                key={tx.id}
                                className={`py-2 first:pt-1 last:pb-1 flex items-center justify-between gap-2 text-xs ${
                                  tx.voided ? 'opacity-75' : ''
                                }`}
                              >
                                <div className="min-w-0">
                                  <div
                                    className={`font-bold truncate ${
                                      tx.voided ? 'line-through text-ink-muted' : 'text-ink'
                                    }`}
                                  >
                                    {tx.staff_name}
                                  </div>
                                  <div className="text-[11px] text-ink-secondary flex items-center gap-1.5 flex-wrap">
                                    <span className={tx.voided ? 'line-through' : ''}>
                                      {tx.unit || 'UPITRA'}
                                    </span>
                                    {tx.voided && <Badge tone="rose">Dibatalkan</Badge>}
                                  </div>
                                </div>
                                <div className="text-right shrink-0">
                                  <div
                                    className={`font-bold font-mono tabular-nums ${
                                      tx.voided
                                        ? 'text-rose-600 line-through'
                                        : 'text-emerald-700'
                                    }`}
                                  >
                                    {tx.voided ? 'Rp' : '+Rp'}
                                    {tx.amount.toLocaleString('id')}
                                  </div>
                                  <div className="text-[10px] text-ink-muted font-mono tabular-nums">
                                    {tx.time_wib} WIB
                                  </div>
                                </div>
                              </div>
                            ))}
                          </div>
                        )}
                      </div>
                    )
                  })}
                </div>
              ) : (
                <div className="py-6 text-center text-xs text-ink-muted italic">
                  Belum ada voucher yang di-scan di stan ini pada bulan yang dipilih.
                </div>
              )}
            </Card>

            <div className="bg-blue-50/70 border border-blue-100 rounded-xl p-3 text-center text-[11px] text-blue-900 font-medium">
              Seluruh voucher sah masuk ke daftar pencairan kas stan setelah cut-off pukul 16:00 WIB.
            </div>
          </div>
        )}

        {/* ======= VIEW: PENCAIRAN ======= */}
        {view === 'payout' && (
          <div className="space-y-4">
            {payoutError && (
              <div className="bg-rose-50 border border-rose-200 text-rose-700 text-[11px] p-3 rounded-xl flex items-start gap-2">
                <AlertCircle className="w-4 h-4 text-rose-500 shrink-0 mt-0.5" strokeWidth={1.5} />
                <span>{payoutError}</span>
              </div>
            )}

            {payoutResult && (
              <Card
                padding="sm"
                className={
                  payoutResult.status === 'confirmed'
                    ? 'border-emerald-200 bg-emerald-50/70 space-y-2'
                    : 'border-amber-200 bg-amber-50/70 space-y-2'
                }
              >
                <div className="flex items-center gap-2">
                  {payoutResult.status === 'confirmed' ? (
                    <CheckCircle2 className="w-5 h-5 text-emerald-700" strokeWidth={1.5} />
                  ) : (
                    <AlertCircle className="w-5 h-5 text-amber-700" strokeWidth={1.5} />
                  )}
                  <span
                    className={`text-xs font-bold ${
                      payoutResult.status === 'confirmed' ? 'text-emerald-700' : 'text-amber-800'
                    }`}
                  >
                    {payoutResult.status === 'confirmed'
                      ? 'Penerimaan dana dikonfirmasi'
                      : 'Sanggahan berhasil dikirim'}
                  </span>
                </div>
                <div className="bg-surface rounded-xl border border-line p-3 text-xs space-y-1.5">
                  <div className="flex justify-between gap-2">
                    <span className="text-ink-secondary">Nomor Kuitansi</span>
                    <span className="font-mono font-bold text-ink break-all text-right">
                      {payoutResult.receiptNo || '-'}
                    </span>
                  </div>
                  <div className="flex justify-between gap-2 border-t border-slate-100 pt-1.5">
                    <span className="text-ink-secondary">Nominal</span>
                    <span className="font-bold text-ink tabular-nums">
                      Rp{payoutResult.amount.toLocaleString('id')}
                    </span>
                  </div>
                </div>
              </Card>
            )}

            {!payoutLoaded && !payoutPending ? (
              <Card padding="sm" className="flex items-center justify-center gap-2 py-8">
                <Loader2 className="w-4 h-4 animate-spin text-brand-blue" strokeWidth={1.5} />
                <span className="text-xs text-ink-secondary font-medium">
                  Memuat data pencairan...
                </span>
              </Card>
            ) : payoutPending ? (
              <Card padding="sm" className="space-y-4">
                <div className="flex items-center justify-between gap-2 border-b border-slate-100 pb-2">
                  <span className="text-xs font-bold text-ink">Pencairan Menunggu Konfirmasi</span>
                  <Badge tone="amber" dot>
                    Pending
                  </Badge>
                </div>

                <div className="space-y-2">
                  <div className="flex justify-between gap-2 text-xs">
                    <span className="text-ink-secondary">Nomor Kuitansi</span>
                    <span className="font-mono font-bold text-ink break-all text-right">
                      {payoutPending.receipt_no || 'menunggu konfirmasi'}
                    </span>
                  </div>
                  <div className="flex items-center justify-between gap-2 text-xs">
                    <span className="text-ink-secondary">Nominal</span>
                    <span className="text-xl font-extrabold text-emerald-700 font-mono tabular-nums">
                      Rp{payoutPending.amount.toLocaleString('id')}
                    </span>
                  </div>
                </div>

                {payoutPending.dates && payoutPending.dates.length > 0 && (
                  <div className="rounded-xl border border-line overflow-hidden">
                    <div className="bg-subtle px-3 py-2 text-[11px] font-semibold uppercase tracking-wider text-ink-secondary">
                      Rincian Tanggal Pencairan
                    </div>
                    <div className="divide-y divide-slate-100">
                      {payoutPending.dates.map((d) => (
                        <div
                          key={d.date}
                          className="flex items-center justify-between gap-2 px-3 py-2 text-[11px]"
                        >
                          <div>
                            <div className="font-semibold text-ink">
                              {new Intl.DateTimeFormat('id-ID', {
                                timeZone: 'Asia/Jakarta',
                                weekday: 'short',
                                day: 'numeric',
                                month: 'short',
                                year: 'numeric',
                              }).format(new Date(`${d.date}T12:00:00+07:00`))}
                            </div>
                            <div className="text-ink-muted">{d.voucher_count} voucher</div>
                          </div>
                          <span className="font-mono font-bold text-ink tabular-nums">
                            Rp{d.total_amount.toLocaleString('id')}
                          </span>
                        </div>
                      ))}
                    </div>
                  </div>
                )}

                <div className="rounded-xl border border-line bg-subtle p-3 flex items-center justify-between gap-2">
                  <div className="flex items-center gap-1.5 text-[11px] font-semibold text-ink-secondary">
                    <Clock className="w-3.5 h-3.5" strokeWidth={1.5} />
                    <span>Sisa waktu konfirmasi</span>
                  </div>
                  <span
                    className={`font-mono text-lg font-extrabold tabular-nums ${
                      remainingSeconds <= 0 ? 'text-rose-600' : 'text-ink'
                    }`}
                  >
                    {formatCountdown(remainingSeconds)}
                  </span>
                </div>
                {remainingSeconds <= 0 && (
                  <div className="text-[11px] text-rose-600 font-medium text-center">
                    Waktu habis. Sedang menyegarkan data dari server...
                  </div>
                )}

                <div className="bg-blue-50/70 border border-blue-100 rounded-xl p-3 text-[11px] text-blue-900">
                  Periksa kembali: kuitansi{' '}
                  <span className="font-mono font-bold">{payoutPending.receipt_no || 'menunggu konfirmasi'}</span>{' '}
                  dengan nominal{' '}
                  <span className="font-bold">Rp{payoutPending.amount.toLocaleString('id')}</span>.
                </div>

                {!disputeMode ? (
                  <div className="space-y-2">
                    <button
                      type="button"
                      onClick={handleConfirmPayout}
                      disabled={payoutSubmitting !== null || remainingSeconds <= 0}
                      className="w-full min-h-[44px] flex items-center justify-center gap-2 bg-brand-blue hover:bg-brand-blue-hover disabled:opacity-40 disabled:cursor-not-allowed text-white font-semibold rounded-xl py-2.5 text-xs shadow-card transition-colors cursor-pointer"
                    >
                      {payoutSubmitting === 'confirm' ? (
                        <Loader2 className="w-4 h-4 animate-spin" strokeWidth={1.5} />
                      ) : (
                        <CheckCircle2 className="w-4 h-4" strokeWidth={1.5} />
                      )}
                      <span>
                        {payoutSubmitting === 'confirm'
                          ? 'Memproses...'
                          : 'Terima, jumlah sesuai'}
                      </span>
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setDisputeMode(true)
                        setPayoutError(null)
                      }}
                      disabled={payoutSubmitting !== null || remainingSeconds <= 0}
                      className="w-full min-h-[44px] flex items-center justify-center gap-2 bg-surface hover:bg-rose-50 border border-line hover:border-rose-200 disabled:opacity-40 disabled:cursor-not-allowed text-rose-600 font-semibold rounded-xl py-2.5 text-xs transition-colors cursor-pointer"
                    >
                      <XCircle className="w-4 h-4" strokeWidth={1.5} />
                      <span>Jumlah tidak sesuai</span>
                    </button>
                  </div>
                ) : (
                  <div className="space-y-2">
                    <label
                      htmlFor="dispute-reason"
                      className="block text-xs font-semibold text-ink"
                    >
                      Alasan tidak sesuai <span className="text-rose-600">*</span>
                    </label>
                    <textarea
                      id="dispute-reason"
                      value={disputeReason}
                      onChange={(e) => setDisputeReason(e.target.value)}
                      maxLength={500}
                      rows={3}
                      required
                      autoFocus
                      disabled={payoutSubmitting === 'dispute'}
                      placeholder="mis. Nominal yang diterima tidak sesuai dengan kuitansi."
                      className="w-full bg-subtle border border-line text-ink rounded-xl px-3 py-2.5 text-xs focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue resize-none disabled:opacity-60"
                    />
                    <div className="flex justify-between text-[10px] text-ink-secondary">
                      <span>Wajib diisi, maksimal 500 karakter</span>
                      <span className="tabular-nums">{disputeReason.length}/500</span>
                    </div>
                    <div className="flex gap-2">
                      <button
                        type="button"
                        onClick={() => {
                          setDisputeMode(false)
                          setDisputeReason('')
                        }}
                        disabled={payoutSubmitting === 'dispute'}
                        className="flex-1 min-h-[44px] flex items-center justify-center bg-surface hover:bg-slate-50 border border-line disabled:opacity-40 text-ink-secondary font-semibold rounded-xl py-2.5 text-xs transition-colors cursor-pointer"
                      >
                        Batal
                      </button>
                      <button
                        type="button"
                        onClick={handleDisputePayout}
                        disabled={
                          payoutSubmitting !== null ||
                          remainingSeconds <= 0 ||
                          !disputeReason.trim()
                        }
                        className="flex-[2] min-h-[44px] flex items-center justify-center gap-2 bg-rose-600 hover:bg-rose-700 disabled:opacity-40 disabled:cursor-not-allowed text-white font-semibold rounded-xl py-2.5 text-xs shadow-card transition-colors cursor-pointer"
                      >
                        {payoutSubmitting === 'dispute' ? (
                          <Loader2 className="w-4 h-4 animate-spin" strokeWidth={1.5} />
                        ) : (
                          <XCircle className="w-4 h-4" strokeWidth={1.5} />
                        )}
                        <span>
                          {payoutSubmitting === 'dispute' ? 'Mengirim...' : 'Kirim Sanggahan'}
                        </span>
                      </button>
                    </div>
                  </div>
                )}
              </Card>
            ) : (
              <Card padding="sm" className="text-center space-y-2 py-10">
                <Wallet className="w-8 h-8 text-ink-muted mx-auto" strokeWidth={1.5} />
                <div className="text-xs font-semibold text-ink">
                  Belum ada pencairan yang menunggu konfirmasi
                </div>
                <div className="text-[11px] text-ink-secondary">
                  Data akan diperbarui otomatis selama tab ini terbuka.
                </div>
              </Card>
            )}
          </div>
        )}

        {/* ======= VIEW: PROFIL STAN KANTIN ======= */}
        {view === 'profile' && (
          <div className="space-y-4">
            {profileMessage && (
              <div
                className={`text-[11px] p-3 rounded-xl font-medium border ${
                  profileMessage.tone === 'ok'
                    ? 'bg-emerald-50 border-emerald-200 text-emerald-800'
                    : profileMessage.tone === 'warn'
                    ? 'bg-amber-50 border-amber-200 text-amber-900'
                    : 'bg-rose-50 border-rose-200 text-rose-700'
                }`}
              >
                {profileMessage.text}
              </div>
            )}

            {profileLoading && !profile ? (
              <Card padding="sm" className="flex items-center justify-center gap-2 py-10">
                <Loader2 className="w-4 h-4 animate-spin text-brand-blue" />
                <span className="text-xs text-ink-secondary">Memuat profil stan...</span>
              </Card>
            ) : profile ? (
              <>
                {/* Kartu pratinjau profil stan */}
                <Card padding="none" className="overflow-hidden">
                  <div className="relative h-28 bg-slate-200">
                    {coverPreview || profile.coverUrl ? (
                      <img
                        src={
                          coverPreview ||
                          `${profile.coverUrl}${mediaVersion ? `?t=${mediaVersion}` : ''}`
                        }
                        alt={`Sampul ${profile.name}`}
                        className="w-full h-full object-cover"
                      />
                    ) : (
                      <div className="w-full h-full bg-gradient-to-r from-[#4688BD] to-[#316796]" />
                    )}
                    <label className="absolute right-2.5 bottom-2.5 inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg bg-slate-900/75 text-white text-[11px] font-semibold cursor-pointer hover:bg-slate-900">
                      {uploadingKind === 'cover' ? (
                        <Loader2 className="w-3.5 h-3.5 animate-spin" />
                      ) : (
                        <Upload className="w-3.5 h-3.5" />
                      )}
                      <span>Ganti sampul</span>
                      <input
                        type="file"
                        accept="image/png,image/jpeg,image/webp"
                        className="hidden"
                        disabled={uploadingKind !== null}
                        onChange={(e) => {
                          const f = e.target.files?.[0] ?? null
                          e.target.value = ''
                          void handleImageUpload('cover', f)
                        }}
                      />
                    </label>
                  </div>

                  <div className="p-4 pt-0 -mt-8 relative flex flex-col gap-3">
                    <div className="flex items-end justify-between gap-3">
                      <div className="relative">
                        {logoPreview || profile.logoUrl ? (
                          <img
                            src={
                              logoPreview ||
                              `${profile.logoUrl}${mediaVersion ? `?t=${mediaVersion}` : ''}`
                            }
                            alt={profile.name}
                            className="w-16 h-16 rounded-2xl object-cover border-2 border-surface bg-surface shadow-sm"
                          />
                        ) : (
                          <div className="w-16 h-16 rounded-2xl border-2 border-surface bg-blue-50 text-brand-blue flex items-center justify-center shadow-sm">
                            <Store className="w-7 h-7" />
                          </div>
                        )}
                        <label
                          title="Unggah logo stan (maks 1 MB)"
                          className="absolute -right-1 -bottom-1 w-7 h-7 rounded-full bg-brand-blue text-white flex items-center justify-center shadow cursor-pointer hover:bg-brand-blue-hover"
                        >
                          {uploadingKind === 'logo' ? (
                            <Loader2 className="w-3.5 h-3.5 animate-spin" />
                          ) : (
                            <Upload className="w-3.5 h-3.5" />
                          )}
                          <input
                            type="file"
                            accept="image/png,image/jpeg,image/webp"
                            className="hidden"
                            disabled={uploadingKind !== null}
                            onChange={(e) => {
                              const f = e.target.files?.[0] ?? null
                              e.target.value = ''
                              void handleImageUpload('logo', f)
                            }}
                          />
                        </label>
                      </div>
                      <div className="flex flex-wrap justify-end gap-1.5 pb-1">
                        <Badge tone={profile.hasDevice ? 'emerald' : 'amber'}>
                          <ShieldCheck className="w-3 h-3 mr-1 inline" />
                          {profile.hasDevice ? 'Perangkat aktif' : 'Belum dipairing'}
                        </Badge>
                      </div>
                    </div>

                    <div>
                      <h2 className="text-base font-extrabold text-ink leading-tight">
                        {profile.name}
                      </h2>
                      <p className="text-[11px] text-ink-secondary mt-0.5">
                        {profile.stall || 'Kantin UPITRA'}
                        {profile.menuCategory ? ` · ${profile.menuCategory}` : ''}
                      </p>
                      <div className="mt-2 flex flex-wrap gap-3 text-[11px] text-ink-secondary">
                        <span className="inline-flex items-center gap-1">
                          <Clock3 className="w-3.5 h-3.5" />
                          {profile.openHours || '10:00 – 16:00 WIB'}
                        </span>
                        {profile.contactPhone && (
                          <span className="inline-flex items-center gap-1">
                            <Phone className="w-3.5 h-3.5" />
                            {profile.contactPhone}
                          </span>
                        )}
                      </div>
                      {profile.bankChangePending && (
                        <div className="mt-2.5 bg-amber-50 border border-amber-200 rounded-xl px-3 py-2 text-[11px] text-amber-900 font-medium">
                          Perubahan rekening sedang menunggu verifikasi Biro Keuangan sebelum dipakai untuk pencairan.
                        </div>
                      )}
                    </div>
                  </div>
                </Card>

                {/* Form edit profil & rekening */}
                <Card padding="sm">
                  <form onSubmit={handleSaveProfile} className="space-y-3">
                    <div className="text-xs font-bold text-ink border-b border-slate-100 pb-2">
                      Kelola Profil & Rekening Pencairan
                    </div>
                    <div>
                      <label className="block text-[11px] font-semibold text-ink mb-1">
                        Nama Stan
                      </label>
                      <input
                        type="text"
                        required
                        value={profileForm.name}
                        onChange={(e) => setProfileForm((f) => ({ ...f, name: e.target.value }))}
                        className="w-full min-h-[40px] bg-subtle border border-line rounded-xl px-3 py-2 text-xs text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20"
                      />
                    </div>
                    <div>
                      <label className="block text-[11px] font-semibold text-ink mb-1">
                        Deskripsi Singkat
                      </label>
                      <textarea
                        rows={2}
                        value={profileForm.description}
                        onChange={(e) =>
                          setProfileForm((f) => ({ ...f, description: e.target.value }))
                        }
                        placeholder="Menu andalan atau informasi stan"
                        className="w-full bg-subtle border border-line rounded-xl px-3 py-2 text-xs text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 resize-none"
                      />
                    </div>
                    <div className="grid grid-cols-2 gap-2.5">
                      <div>
                        <label className="block text-[11px] font-semibold text-ink mb-1">
                          Kategori Menu
                        </label>
                        <input
                          type="text"
                          value={profileForm.menu_category}
                          onChange={(e) =>
                            setProfileForm((f) => ({ ...f, menu_category: e.target.value }))
                          }
                          placeholder="Makanan berat / Minuman"
                          className="w-full min-h-[40px] bg-subtle border border-line rounded-xl px-3 py-2 text-xs text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20"
                        />
                      </div>
                      <div>
                        <label className="block text-[11px] font-semibold text-ink mb-1">
                          Jam Operasional
                        </label>
                        <input
                          type="text"
                          value={profileForm.open_hours}
                          onChange={(e) =>
                            setProfileForm((f) => ({ ...f, open_hours: e.target.value }))
                          }
                          placeholder="10:00 – 16:00 WIB"
                          className="w-full min-h-[40px] bg-subtle border border-line rounded-xl px-3 py-2 text-xs text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20"
                        />
                      </div>
                    </div>
                    <div>
                      <label className="block text-[11px] font-semibold text-ink mb-1">
                        Kontak / WhatsApp
                      </label>
                      <input
                        type="text"
                        value={profileForm.contact_phone}
                        onChange={(e) =>
                          setProfileForm((f) => ({ ...f, contact_phone: e.target.value }))
                        }
                        placeholder="0812xxxxxxxx"
                        className="w-full min-h-[40px] bg-subtle border border-line rounded-xl px-3 py-2 text-xs text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20"
                      />
                    </div>
                    <div className="grid grid-cols-2 gap-2.5 pt-1 border-t border-slate-100">
                      <div>
                        <label className="block text-[11px] font-semibold text-ink mb-1">
                          Bank / E-Wallet
                        </label>
                        <input
                          type="text"
                          value={profileForm.bank_name}
                          onChange={(e) =>
                            setProfileForm((f) => ({ ...f, bank_name: e.target.value }))
                          }
                          placeholder="BRI / BCA / DANA"
                          className="w-full min-h-[40px] bg-subtle border border-line rounded-xl px-3 py-2 text-xs text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20"
                        />
                      </div>
                      <div>
                        <label className="block text-[11px] font-semibold text-ink mb-1">
                          No. Rekening / E-Wallet
                        </label>
                        <input
                          type="text"
                          value={profileForm.bank_account}
                          onChange={(e) =>
                            setProfileForm((f) => ({ ...f, bank_account: e.target.value }))
                          }
                          placeholder="Nomor rekening"
                          className="w-full min-h-[40px] bg-subtle border border-line rounded-xl px-3 py-2 text-xs font-mono text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20"
                        />
                      </div>
                    </div>
                    <p className="text-[10px] text-ink-muted">
                      Foto logo/sampul berformat PNG, JPG, atau WebP maksimal 1 MB. Mengubah rekening akan memerlukan verifikasi Biro Keuangan.
                    </p>
                    <button
                      type="submit"
                      disabled={profileSaving}
                      className="w-full min-h-[44px] flex items-center justify-center gap-2 bg-brand-blue hover:bg-brand-blue-hover text-white font-semibold rounded-xl py-2.5 text-xs shadow-card transition-colors cursor-pointer disabled:opacity-50"
                    >
                      {profileSaving ? (
                        <Loader2 className="w-4 h-4 animate-spin" />
                      ) : (
                        <Save className="w-4 h-4" />
                      )}
                      <span>{profileSaving ? 'Menyimpan...' : 'Simpan Profil Stan'}</span>
                    </button>
                  </form>
                </Card>

                {canSwitchStall && (
                  <button
                    type="button"
                    onClick={() => void handleSwitchStall()}
                    className="w-full min-h-[42px] flex items-center justify-center gap-2 bg-surface hover:bg-blue-50 border border-line hover:border-brand-blue/40 rounded-xl py-2.5 text-xs font-semibold text-brand-blue transition-colors cursor-pointer"
                  >
                    <ArrowLeftRight className="w-4 h-4" />
                    <span>Ganti stan kantin</span>
                  </button>
                )}
              </>
            ) : (
              <Card padding="sm" className="text-center py-8 text-xs text-ink-muted">
                Profil stan belum tersedia.
              </Card>
            )}
          </div>
        )}
      </main>

      {/* ── Pencarian Global (Ctrl+K / Cmd+K) ── */}
      <CommandSearchModal
        open={searchOpen}
        onClose={() => setSearchOpen(false)}
        items={kasirCommandItems}
        placeholder="Cari menu kasir atau aksi cepat..."
        title="Pencarian cepat kasir"
      />

      {/* ── Navigasi tab bawah besar (mobile-first) ── */}
      <nav
        aria-label="Navigasi kasir"
        className="fixed bottom-0 left-1/2 -translate-x-1/2 w-full max-w-md z-30 bg-surface border-t border-line px-2 py-2 shadow-[0_-4px_16px_rgba(21,27,45,0.06)]"
      >
        <div className="grid grid-cols-4 gap-1">
          {[
            { id: 'scan', label: 'Pindai', icon: Camera },
            { id: 'history', label: 'Riwayat', icon: List },
            { id: 'payout', label: 'Pencairan', icon: Wallet },
            { id: 'profile', label: 'Profil', icon: Store },
          ].map(({ id, label, icon: Icon }) => {
            const active = view === id || (id === 'scan' && view === 'result')
            return (
              <button
                key={id}
                type="button"
                aria-current={active ? 'page' : undefined}
                onClick={() => setView(id as View)}
                className={`min-h-[56px] flex flex-col items-center justify-center gap-1 rounded-[14px] text-[11px] font-semibold transition-colors cursor-pointer ${
                  active
                    ? 'bg-[#4688BD] text-white shadow-xs'
                    : 'text-muted hover:text-ink hover:bg-frame-bg'
                }`}
              >
                <Icon className="w-5 h-5" strokeWidth={active ? 2.2 : 1.75} aria-hidden="true" />
                <span>{label}</span>
              </button>
            )
          })}
        </div>
      </nav>
    </div>
  )
}
