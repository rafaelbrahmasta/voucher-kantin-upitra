import React, { useEffect, useState } from 'react'
import {
  Store,
  Plus,
  Smartphone,
  KeyRound,
  Unplug,
  Edit2,
  Trash2,
  CheckCircle2,
  CreditCard,
  User,
  X,
  AlertCircle,
  RefreshCw,
  Copy,
  Power,
  QrCode,
  Wifi,
  WifiOff,
  Clock,
} from 'lucide-react'
import { useNavigate } from 'react-router-dom'
import { QRCodeSVG } from 'qrcode.react'
import { api } from '../../services/api'
import { MasterDeviceInfo, MasterPairingInfo, Tenant } from '../../types'
import { Card, Badge, PageHeader } from '../../components/ui'
import { StatusPill } from '../../components/ui/StatusPill'
import { dataUriToBlobUrl, isDataUri } from '../../utils/dataUriToBlob'
import {
  FOCUS_TARGET_EVENT,
  FocusTarget,
  clearFocusTarget,
  highlightAndScroll,
  peekFocusTarget,
} from '../../utils/focusTarget'

function TenantCardAvatar({ tenant }: { tenant: Tenant }) {
  const [imgError, setImgError] = useState(false)
  const rawData = tenant.logo_data || tenant.logoData || null
  const [blobUrl, setBlobUrl] = useState<string | null>(null)

  useEffect(() => {
    setImgError(false)
    if (!rawData || !isDataUri(rawData)) {
      setBlobUrl(null)
      return
    }
    const url = dataUriToBlobUrl(rawData)
    setBlobUrl(url)
    return () => {
      if (url) URL.revokeObjectURL(url)
    }
  }, [rawData])

  const src =
    blobUrl ||
    (rawData && !isDataUri(rawData)
      ? rawData
      : tenant.has_logo
        ? `/api/tenants/${tenant.id}/avatar`
        : null)
  if (!src || imgError) {
    return (
      <div className="w-11 h-11 rounded-[12px] bg-[#DBEAFE] text-[#1D4ED8] border border-[#BFDBFE] flex items-center justify-center shrink-0">
        <Store className="w-5 h-5" strokeWidth={2} />
      </div>
    )
  }
  return (
    <img
      src={src}
      alt={tenant.name}
      onError={() => setImgError(true)}
      className="w-11 h-11 rounded-[12px] object-cover border border-[#CBD5E1] shrink-0 bg-white"
    />
  )
}

const formatDateTimeWib = (iso: string | null | undefined) => {
  if (!iso) return '-'
  const d = new Date(iso)
  if (Number.isNaN(d.getTime())) return iso
  return (
    new Intl.DateTimeFormat('id-ID', {
      timeZone: 'Asia/Jakarta',
      day: '2-digit',
      month: 'short',
      hour: '2-digit',
      minute: '2-digit',
      hour12: false,
    }).format(d) + ' WIB'
  )
}

export default function AdminTenantsPage({ embedded = false }: { embedded?: boolean } = {}) {
  const navigate = useNavigate()
  const [tenants, setTenants] = useState<Tenant[]>([])
  const [masterPairing, setMasterPairing] = useState<MasterPairingInfo | null>(null)
  const [masterDevices, setMasterDevices] = useState<MasterDeviceInfo[]>([])
  const [generatingMaster, setGeneratingMaster] = useState(false)
  const [revokingMasterId, setRevokingMasterId] = useState<number | null>(null)
  const [clearingRevoked, setClearingRevoked] = useState(false)
  const [clearRevokedModalOpen, setClearRevokedModalOpen] = useState(false)
  const [copiedMaster, setCopiedMaster] = useState(false)
  const [loading, setLoading] = useState(true)

  // Modal State
  const [isModalOpen, setIsModalOpen] = useState(false)
  const [editingTenant, setEditingTenant] = useState<Tenant | null>(null)
  const [formData, setFormData] = useState({
    name: '',
    stall: '',
    owner: '',
    bank_name: '',
    bank_account: '',
    active: true,
    description: '',
    menu_category: '',
    open_hours: '10:00 – 16:00 WIB',
    contact_phone: '',
  })

  // Pairing Code Modal (cadangan per-stan)
  const [pairingModal, setPairingModal] = useState<{ open: boolean; tenantName: string; code: string }>({
    open: false,
    tenantName: '',
    code: '',
  })

  const [submitting, setSubmitting] = useState(false)
  const [errorMessage, setErrorMessage] = useState('')
  const [toastMessage, setToastMessage] = useState('')
  const [infoModal, setInfoModal] = useState<{ title: string; message: string } | null>(null)

  useEffect(() => {
    loadAll()
  }, [])

  useEffect(() => {
    const applyFocus = (target: FocusTarget | null) => {
      if (!target) return
      let el: Element | null = null
      if (target.type === 'new_device') {
        el = target.refId ? document.getElementById(`device-row-${target.refId}`) : null
      } else if (target.type === 'pending_bank') {
        el =
          (target.refId ? document.getElementById(`tenant-row-${target.refId}`) : null) ||
          document.querySelector('[data-pending-bank="true"]')
      } else if (target.type === 'new_tenant' || target.type === 'tenant') {
        el = target.refId ? document.getElementById(`tenant-row-${target.refId}`) : null
      }
      if (el) {
        highlightAndScroll(el)
        clearFocusTarget()
      }
    }

    if (!loading && (tenants.length > 0 || masterDevices.length > 0)) {
      applyFocus(peekFocusTarget())
    }

    const onFocusEvent = (ev: Event) => {
      const detail = (ev as CustomEvent<FocusTarget>).detail
      window.setTimeout(() => applyFocus(detail), 50)
    }
    window.addEventListener(FOCUS_TARGET_EVENT, onFocusEvent)
    return () => {
      window.removeEventListener(FOCUS_TARGET_EVENT, onFocusEvent)
    }
  }, [loading, tenants, masterDevices])

  const loadAll = async () => {
    try {
      setLoading(true)
      const [tenRes, mpRes, devRes] = await Promise.all([
        api.admin.getTenants(),
        api.admin.getMasterPairing().catch(() => null),
        api.admin.getMasterDevices().catch(() => null),
      ])
      setTenants(tenRes.tenants || [])
      if (mpRes) setMasterPairing(mpRes)
      if (devRes?.devices) setMasterDevices(devRes.devices)
    } catch (err: any) {
      setErrorMessage(err.message || 'Gagal memuat daftar stan kantin')
    } finally {
      setLoading(false)
    }
  }

  const showToast = (msg: string) => {
    setToastMessage(msg)
    setTimeout(() => setToastMessage(''), 3500)
  }

  const handleGenerateMasterPairing = async () => {
    if (
      masterPairing?.configured &&
      !window.confirm(
        'Generate ulang Master Pairing Code? Kode lama akan langsung tidak berlaku untuk pairing perangkat baru. Perangkat yang sudah terhubung tetap aktif kecuali diputus paksa.'
      )
    ) {
      return
    }
    try {
      setGeneratingMaster(true)
      const res = await api.admin.generateMasterPairing()
      setMasterPairing(res)
      showToast('Master Pairing Code baru berhasil dibuat')
    } catch (err: any) {
      alert(err.message || 'Gagal membuat ulang Master Pairing Code')
    } finally {
      setGeneratingMaster(false)
    }
  }

  const handleCopyMasterCode = () => {
    if (!masterPairing?.formattedCode) return
    navigator.clipboard.writeText(masterPairing.formattedCode)
    setCopiedMaster(true)
    setTimeout(() => setCopiedMaster(false), 2000)
  }

  const handleRevokeMasterDevice = async (device: MasterDeviceInfo) => {
    if (
      !window.confirm(
        `Putuskan paksa perangkat "${device.label}"? Sesi perangkat tersebut akan langsung tidak berlaku.`
      )
    ) {
      return
    }
    try {
      setRevokingMasterId(device.id)
      await api.admin.revokeMasterDevice(device.id)
      showToast(`Perangkat "${device.label}" berhasil diputus paksa`)
      await loadAll()
    } catch (err: any) {
      alert(err.message || 'Gagal memutus perangkat')
    } finally {
      setRevokingMasterId(null)
    }
  }

  const handleOpenModal = (tenant?: Tenant) => {
    setErrorMessage('')
    if (tenant) {
      setEditingTenant(tenant)
      setFormData({
        name: tenant.name || '',
        stall: tenant.stall || '',
        owner: tenant.owner || '',
        bank_name: tenant.bank_name || '',
        bank_account: tenant.bank_account || '',
        active: tenant.active ?? true,
        description: tenant.description || '',
        menu_category: tenant.menu_category || '',
        open_hours: tenant.open_hours || '10:00 – 16:00 WIB',
        contact_phone: tenant.contact_phone || '',
      })
    } else {
      setEditingTenant(null)
      setFormData({
        name: '',
        stall: '',
        owner: '',
        bank_name: 'BCA',
        bank_account: '',
        active: true,
        description: '',
        menu_category: '',
        open_hours: '10:00 – 16:00 WIB',
        contact_phone: '',
      })
    }
    setIsModalOpen(true)
  }

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    setSubmitting(true)
    setErrorMessage('')

    try {
      if (editingTenant) {
        await api.admin.updateTenant(editingTenant.id, formData)
        showToast('Data stan kantin berhasil diperbarui')
      } else {
        await api.admin.createTenant(formData)
        showToast('Stan kantin baru berhasil ditambahkan')
      }
      setIsModalOpen(false)
      await loadAll()
    } catch (err: any) {
      setErrorMessage(err.message || 'Gagal menyimpan stan kantin')
    } finally {
      setSubmitting(false)
    }
  }

  const handleToggleActive = async (t: Tenant) => {
    const actionLabel = t.active ? 'tangguhkan (suspend)' : 'aktifkan kembali'
    if (!window.confirm(`Yakin ingin men-${actionLabel} stan "${t.name}"?`)) return
    try {
      const res = await api.admin.toggleTenant(t.id)
      showToast(
        res.active
          ? `Stan "${t.name}" berhasil diaktifkan kembali`
          : `Stan "${t.name}" berhasil ditangguhkan`
      )
      await loadAll()
    } catch (err: any) {
      alert(err.message || 'Gagal mengubah status stan')
    }
  }

  const handleIssueCode = async (id: number, name: string) => {
    try {
      const res = await api.admin.issueCode(id)
      setPairingModal({
        open: true,
        tenantName: name,
        code: res.code,
      })
    } catch (err: any) {
      alert(err.message || 'Gagal membuat kode pairing')
    }
  }

  const handleRevokeDevice = async (id: number, name: string) => {
    if (!window.confirm(`Putus semua koneksi HP kasir untuk stan "${name}"?`)) return
    try {
      await api.admin.revokeDevices(id)
      showToast('Koneksi HP stan berhasil diputus')
      await loadAll()
    } catch (err: any) {
      alert(err.message || 'Gagal memutuskan HP')
    }
  }

  const handleDelete = async (id: number, name: string) => {
    if (!window.confirm(`Hapus permanen stan "${name}"? Pastikan tidak ada transaksi aktif.`)) return
    try {
      await api.admin.deleteTenant(id)
      showToast('Stan kantin berhasil dihapus')
      await loadAll()
    } catch (err: any) {
      setInfoModal({
        title: 'Tidak Dapat Menghapus Stan Kantin',
        message: err.message || 'Gagal menghapus stan kantin',
      })
    }
  }

  const activeDevices = masterDevices.filter((d) => !d.revoked_at)
  const revokedDevicesCount = masterDevices.length - activeDevices.length

  const handleClearRevokedDevices = async () => {
    try {
      setClearingRevoked(true)
      const res = await api.admin.clearRevokedMasterDevices()
      setClearRevokedModalOpen(false)
      showToast(`${res.deleted} perangkat dicabut berhasil dibersihkan`)
      await loadAll()
    } catch (err: any) {
      alert(err.message || 'Gagal membersihkan perangkat dicabut')
    } finally {
      setClearingRevoked(false)
    }
  }

  return (
    <div className="space-y-6">
      {/* Toast Notification */}
      {toastMessage && (
        <div className="fixed top-20 right-6 z-50 bg-good text-white px-4 py-3 rounded-xl shadow-lg flex items-center gap-2.5">
          <CheckCircle2 className="w-5 h-5" strokeWidth={1.75} />
          <span className="text-xs font-semibold">{toastMessage}</span>
        </div>
      )}

      {/* Header Bar */}
      {embedded ? (
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="text-xs font-semibold text-muted">
            {tenants.length} Stan Terdaftar — kelola stan, reset kode pairing, dan status aktif/nonaktif
          </div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => handleOpenModal()}
              className="min-h-[38px] inline-flex items-center justify-center gap-2 bg-accent hover:bg-accent-hover text-white text-xs font-semibold px-3.5 py-2 rounded-[12px] shadow-xs transition-colors cursor-pointer"
            >
              <Plus className="w-4 h-4" strokeWidth={1.75} />
              <span>Tambah stan kantin</span>
            </button>
            <button
              type="button"
              onClick={loadAll}
              aria-label="Muat ulang daftar stan"
              className="min-w-[38px] min-h-[38px] flex items-center justify-center bg-surface hover:bg-frame-bg text-muted hover:text-ink rounded-[12px] border border-line transition-colors cursor-pointer"
            >
              <RefreshCw className={`w-4 h-4 ${loading ? 'animate-spin' : ''}`} strokeWidth={1.75} />
            </button>
          </div>
        </div>
      ) : (
        <PageHeader
          periodLabel={`${tenants.length} Stan Terdaftar`}
          title="Manajemen Stan & Master Pairing"
          subtitle="Kelola Master Pairing Code global, pantau perangkat kasir online/offline, dan kendalikan seluruh stan kantin UPITRA."
          actions={
            <>
              <button
                type="button"
                onClick={() => handleOpenModal()}
                className="min-h-[40px] inline-flex items-center justify-center gap-2 bg-accent hover:bg-accent-hover text-white text-xs font-semibold px-4 py-2 rounded-[12px] shadow-xs transition-colors cursor-pointer"
              >
                <Plus className="w-4 h-4" strokeWidth={1.75} />
                <span>Tambah stan kantin</span>
              </button>
              <button
                type="button"
                onClick={loadAll}
                aria-label="Muat ulang daftar stan"
                className="min-w-[40px] min-h-[40px] flex items-center justify-center bg-surface hover:bg-frame-bg text-muted hover:text-ink rounded-[12px] border border-line transition-colors cursor-pointer"
              >
                <RefreshCw className={`w-4 h-4 ${loading ? 'animate-spin' : ''}`} strokeWidth={1.75} />
              </button>
            </>
          }
        />
      )}

      {/* Panel Master Pairing Code Global + Monitoring Perangkat */}
      <div className="grid grid-cols-1 lg:grid-cols-5 gap-5">
        {/* Kiri: Master Pairing Code Global */}
        <Card padding="lg" className="lg:col-span-2 flex flex-col justify-between gap-4">
          <div className="space-y-3">
            <div className="flex items-start justify-between gap-2">
              <div className="flex items-center gap-2.5">
                <div className="w-9 h-9 rounded-[10px] bg-accent-soft text-accent-icon flex items-center justify-center shrink-0">
                  <QrCode className="w-5 h-5" strokeWidth={1.75} />
                </div>
                <div>
                  <h3 className="text-sm font-bold text-ink">Master Pairing Code</h3>
                  <p className="text-[11px] text-muted">
                    1 kode global untuk semua stan kantin
                  </p>
                </div>
              </div>
              {masterPairing?.configured && (
                <Badge tone="blue">v{masterPairing.codeVersion}</Badge>
              )}
            </div>

            {masterPairing?.configured && masterPairing.formattedCode ? (
              <div className="p-4 rounded-[14px] bg-accent-soft/70 border border-accent/25 flex flex-col sm:flex-row items-center gap-4">
                <div className="bg-surface p-2 rounded-[12px] border border-line shrink-0">
                  <QRCodeSVG
                    value={masterPairing.qrPayload || masterPairing.formattedCode}
                    size={96}
                  />
                </div>
                <div className="min-w-0 text-center sm:text-left space-y-2 flex-1">
                  <div className="text-[10px] font-semibold uppercase tracking-wider text-accent-text">
                    Kode aktif
                  </div>
                  <div className="font-mono text-xl sm:text-2xl font-extrabold tracking-widest text-ink select-all">
                    {masterPairing.formattedCode}
                  </div>
                  <div className="flex flex-wrap justify-center sm:justify-start gap-2">
                    <button
                      type="button"
                      onClick={handleCopyMasterCode}
                      className="min-h-[34px] px-3 rounded-[10px] bg-surface hover:bg-frame-bg border border-line text-xs font-semibold text-ink inline-flex items-center gap-1.5 cursor-pointer"
                    >
                      <Copy className="w-3.5 h-3.5" />
                      <span>{copiedMaster ? 'Tersalin' : 'Salin kode'}</span>
                    </button>
                  </div>
                  <div className="text-[10px] text-muted">
                    Diperbarui: {formatDateTimeWib(masterPairing.updatedAt)}
                  </div>
                </div>
              </div>
            ) : (
              <div className="p-5 rounded-[14px] bg-frame-bg border border-dashed border-line text-center text-xs text-muted">
                Belum ada Master Pairing Code aktif. Klik tombol di bawah untuk membuat kode pertama.
              </div>
            )}
          </div>

          <div className="space-y-2">
            <button
              type="button"
              onClick={handleGenerateMasterPairing}
              disabled={generatingMaster}
              className="w-full min-h-[40px] px-4 rounded-[12px] bg-accent hover:bg-accent-hover disabled:opacity-50 text-white text-xs font-semibold inline-flex items-center justify-center gap-2 transition-colors cursor-pointer"
            >
              <RefreshCw className={`w-4 h-4 ${generatingMaster ? 'animate-spin' : ''}`} />
              <span>
                {generatingMaster
                  ? 'Membuat kode...'
                  : masterPairing?.configured
                    ? 'Generate ulang Master Code'
                    : 'Buat Master Pairing Code'}
              </span>
            </button>
            <p className="text-[11px] text-muted leading-relaxed">
              Generate ulang langsung menonaktifkan kode lama. Perangkat kasir yang sudah terpairing tetap aktif sampai diputus paksa.
            </p>
          </div>
        </Card>

        {/* Kanan: Daftar Perangkat Master Online / Offline */}
        <Card padding="lg" className="lg:col-span-3 space-y-3 overflow-hidden">
          <div className="flex items-center justify-between gap-2 flex-wrap">
            <div className="flex items-center gap-2.5">
              <div className="w-9 h-9 rounded-[10px] bg-good-soft text-good-text flex items-center justify-center shrink-0">
                <Smartphone className="w-5 h-5" strokeWidth={1.75} />
              </div>
              <div>
                <h3 className="text-sm font-bold text-ink">Perangkat kasir terpusat</h3>
                <p className="text-[11px] text-muted">
                  Status online/offline dan waktu aktif terakhir perangkat Master Pairing
                </p>
              </div>
            </div>
            <div className="flex items-center gap-2 flex-wrap">
              <Badge tone={activeDevices.length > 0 ? 'emerald' : 'slate'}>
                {activeDevices.length} aktif
              </Badge>
              {revokedDevicesCount > 0 && (
                <button
                  type="button"
                  onClick={() => setClearRevokedModalOpen(true)}
                  disabled={clearingRevoked}
                  className="min-h-[32px] px-3 rounded-[10px] bg-[#FEF2F2] hover:bg-[#DC2626] text-[#DC2626] hover:text-white border border-[#FCA5A5] hover:border-[#DC2626] text-[11px] font-semibold inline-flex items-center gap-1.5 transition-colors disabled:opacity-50 cursor-pointer portal-focus"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                  <span>Bersihkan Perangkat Dicabut</span>
                </button>
              )}
            </div>
          </div>

          {masterDevices.length === 0 ? (
            <div className="py-10 rounded-[14px] bg-frame-bg/60 border border-dashed border-line text-center text-xs text-muted px-4">
              Belum ada perangkat kasir yang terhubung memakai Master Pairing Code. Buka <strong>/scan/masuk</strong> lalu masukkan kode di samping.
            </div>
          ) : (
            <div className="overflow-x-auto -mx-2 px-2">
              <table className="w-full text-left border-collapse text-xs">
                <thead>
                  <tr className="text-[10px] font-semibold uppercase tracking-wider text-muted border-b border-line">
                    <th className="py-2.5 px-2">Perangkat</th>
                    <th className="py-2.5 px-2">Stan aktif</th>
                    <th className="py-2.5 px-2">Status</th>
                    <th className="py-2.5 px-2">Terakhir aktif</th>
                    <th className="py-2.5 px-2 text-right">Aksi</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-line/60">
                  {masterDevices.slice(0, 10).map((d) => (
                    <tr key={d.id} id={`device-row-${d.id}`} className="hover:bg-frame-bg/40">
                      <td className="py-2.5 px-2">
                        <div className="font-semibold text-ink">{d.label}</div>
                        <div className="text-[10px] text-muted font-mono">{d.ip || '-'}</div>
                      </td>
                      <td className="py-2.5 px-2 text-ink">
                        {d.current_tenant_name || (
                          <span className="text-muted italic">Belum memilih stan</span>
                        )}
                      </td>
                      <td className="py-2.5 px-2">
                        {d.revoked_at ? (
                          <StatusPill label="Dicabut" variant="bad" icon={Unplug} />
                        ) : d.online ? (
                          <StatusPill label="Online" variant="good" icon={Wifi} />
                        ) : (
                          <StatusPill label="Offline" variant="neutral" icon={WifiOff} />
                        )}
                      </td>
                      <td className="py-2.5 px-2 text-muted whitespace-nowrap">
                        <span className="inline-flex items-center gap-1">
                          <Clock className="w-3 h-3" aria-hidden="true" />
                          {formatDateTimeWib(d.last_seen_at)}
                        </span>
                      </td>
                      <td className="py-2.5 px-2 text-right">
                        {!d.revoked_at ? (
                          <button
                            type="button"
                            onClick={() => handleRevokeMasterDevice(d)}
                            disabled={revokingMasterId === d.id}
                            className="min-h-[32px] px-2.5 rounded-[8px] bg-[#FEF2F2] hover:bg-[#DC2626] text-[#DC2626] hover:text-white border border-[#FCA5A5] hover:border-[#DC2626] text-[11px] font-semibold inline-flex items-center gap-1 transition-colors disabled:opacity-50 cursor-pointer portal-focus"
                          >
                            <Unplug className="w-3 h-3" />
                            <span>Putus paksa</span>
                          </button>
                        ) : (
                          <span className="text-[11px] text-muted">-</span>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </Card>
      </div>

      {/* Tenant Cards Grid */}
      <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-5">
        {loading ? (
          <div className="col-span-full py-16 text-center text-muted">
            <div className="inline-block w-8 h-8 border-2 border-accent border-t-transparent rounded-full animate-spin mb-3" />
            <p className="text-xs">Memuat daftar stan kantin...</p>
          </div>
        ) : tenants.length === 0 ? (
          <Card padding="lg" className="col-span-full py-16 text-center text-muted">
            <Store className="w-10 h-10 mx-auto text-muted/50 mb-2" strokeWidth={1.5} />
            <p className="text-sm font-semibold text-ink">Belum ada stan kantin terdaftar</p>
            <p className="text-xs text-muted mt-1">
              Klik tombol &quot;Tambah stan kantin&quot; untuk mendaftarkan stan baru.
            </p>
          </Card>
        ) : (
          tenants.map((t) => (
            <Card
              key={t.id}
              id={`tenant-row-${t.id}`}
              data-pending-bank={t.bank_change_pending ? 'true' : undefined}
              hoverable
              padding="md"
              className="flex flex-col justify-between group cursor-pointer border-[#CBD5E1] shadow-sm hover:border-[#1D4ED8]/60 portal-focus"
              role="button"
              tabIndex={0}
              onClick={() => navigate(`/admin/stan/${t.id}`)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' || e.key === ' ') {
                  e.preventDefault()
                  navigate(`/admin/stan/${t.id}`)
                }
              }}
            >
              <div>
                <div className="flex items-start justify-between gap-3 mb-3">
                  <div className="flex items-center gap-3 min-w-0">
                    <TenantCardAvatar tenant={t} />
                    <div className="min-w-0">
                      <span className="text-[10px] font-semibold uppercase tracking-wider px-2 py-0.5 rounded-md bg-[#DBEAFE] text-[#1E40AF] inline-block">
                        {t.stall || 'Stan Umum'}
                      </span>
                      <h3 className="font-bold text-base text-[#0F172A] mt-1 group-hover:text-[#1D4ED8] transition-colors truncate">
                        {t.name}
                      </h3>
                    </div>
                  </div>
                  <div className="flex flex-col items-end gap-1.5">
                    <StatusPill
                      label={t.active ? 'Aktif' : 'Ditangguhkan'}
                      variant={t.active ? 'good' : 'neutral'}
                    />
                    {t.is_open === false && (
                      <StatusPill
                        label="Tutup Sementara"
                        variant="warning"
                        title="Stan sedang ditutup sementara oleh kasir"
                      />
                    )}
                  </div>
                </div>

                {t.bank_change_pending && (
                  <div className="mb-2 px-2.5 py-1.5 rounded-[10px] bg-warn-soft text-warn-text text-[11px] font-semibold">
                    Perubahan rekening menunggu verifikasi Biro Keuangan
                  </div>
                )}

                <div className="space-y-2 text-xs text-muted py-3 border-y border-line/70 my-3">
                  <div className="flex items-center gap-2">
                    <User className="w-4 h-4 text-muted shrink-0" strokeWidth={1.75} />
                    <span>
                      Pemilik: <strong className="text-ink">{t.owner || '-'}</strong>
                    </span>
                  </div>
                  <div className="flex items-center gap-2">
                    <CreditCard className="w-4 h-4 text-muted shrink-0" strokeWidth={1.75} />
                    <span>
                      Rekening:{' '}
                      <strong className="font-mono text-ink">
                        {t.bank_name || '-'} {t.bank_account || '-'}
                      </strong>
                    </span>
                  </div>
                  <div className="flex items-center gap-2">
                    <Smartphone className="w-4 h-4 text-muted shrink-0" strokeWidth={1.75} />
                    <span>
                      Perangkat:{' '}
                      {t.has_device ? (
                        <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-[#D1FAE5] border border-[#6EE7B7] text-[#065F46] text-[11px] font-bold">
                          <CheckCircle2 className="w-3 h-3" strokeWidth={2} aria-hidden="true" />
                          Terhubung
                        </span>
                      ) : (
                        <span className="inline-flex items-center px-2 py-0.5 rounded-full bg-slate-100 border border-slate-200 text-slate-500 text-[11px] font-medium">
                          Belum terhubung
                        </span>
                      )}
                    </span>
                  </div>
                </div>
              </div>

              {/* Action Buttons */}
              <div
                className="space-y-2 pt-1"
                onClick={(e) => e.stopPropagation()}
                onKeyDown={(e) => e.stopPropagation()}
              >
                <div className="grid grid-cols-2 gap-2">
                  <button
                    type="button"
                    onClick={() => handleIssueCode(t.id, t.name)}
                    className="min-h-[38px] flex items-center justify-center gap-1.5 py-2 px-2.5 rounded-[10px] bg-[#1D4ED8] hover:bg-[#1E40AF] active:bg-[#1E3A8A] text-white border border-[#1D4ED8] shadow-sm text-xs font-semibold transition-colors cursor-pointer portal-focus"
                  >
                    <KeyRound className="w-3.5 h-3.5" strokeWidth={2} />
                    <span>Kode stan</span>
                  </button>

                  <button
                    type="button"
                    onClick={() => handleRevokeDevice(t.id, t.name)}
                    disabled={!t.has_device}
                    className={`min-h-[38px] flex items-center justify-center gap-1.5 py-2 px-2.5 rounded-[10px] border text-xs font-semibold transition-colors cursor-pointer portal-focus ${
                      t.has_device
                        ? 'bg-slate-800 hover:bg-slate-700 text-white border-slate-800'
                        : 'bg-slate-100 text-slate-400 border-slate-200 cursor-not-allowed'
                    }`}
                  >
                    <Unplug className="w-3.5 h-3.5" strokeWidth={1.75} />
                    <span>Putus HP</span>
                  </button>
                </div>

                <div className="flex items-center justify-between gap-2 pt-1">
                  <button
                    type="button"
                    onClick={() => handleToggleActive(t)}
                    className={`min-h-[38px] px-3 rounded-[10px] text-xs font-semibold inline-flex items-center gap-1.5 border shadow-sm transition-colors cursor-pointer portal-focus ${
                      t.active
                        ? 'bg-[#FFF7ED] hover:bg-[#F97316] text-[#C2410C] hover:text-white border-[#F97316]'
                        : 'bg-[#D1FAE5] hover:bg-[#059669] text-[#065F46] hover:text-white border-[#059669]'
                    }`}
                  >
                    <Power className="w-3.5 h-3.5" strokeWidth={2} />
                    <span>{t.active ? 'Tangguhkan' : 'Aktifkan'}</span>
                  </button>

                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => handleOpenModal(t)}
                      aria-label={`Ubah stan ${t.name}`}
                      title="Ubah profil stan"
                      className="min-w-[38px] min-h-[38px] flex items-center justify-center rounded-[10px] bg-white text-slate-700 border border-slate-300 hover:bg-blue-50 hover:text-[#1D4ED8] hover:border-[#1D4ED8] transition-colors cursor-pointer portal-focus"
                    >
                      <Edit2 className="w-4 h-4" strokeWidth={1.75} />
                    </button>
                    <button
                      type="button"
                      onClick={() => handleDelete(t.id, t.name)}
                      aria-label={`Hapus stan ${t.name}`}
                      title="Hapus stan"
                      className="min-w-[38px] min-h-[38px] flex items-center justify-center rounded-[10px] bg-[#FEF2F2] hover:bg-[#DC2626] text-[#DC2626] hover:text-white border border-[#FCA5A5] hover:border-[#DC2626] transition-colors cursor-pointer portal-focus"
                    >
                      <Trash2 className="w-4 h-4" strokeWidth={1.75} />
                    </button>
                  </div>
                </div>
              </div>
            </Card>
          ))
        )}
      </div>

      {/* Modal Tambah / Edit Stan */}
      {isModalOpen && (
        <div className="fixed inset-0 z-50 bg-slate-900/50 backdrop-blur-[1px] flex items-center justify-center p-4 overflow-y-auto">
          <div className="bg-surface border border-line rounded-[18px] max-w-lg w-full my-auto shadow-2xl overflow-hidden">
            <div className="flex items-center justify-between px-6 py-4 border-b border-line bg-surface-alt">
              <h3 className="font-bold text-sm text-ink flex items-center gap-2">
                <Store className="w-4 h-4 text-accent" strokeWidth={1.75} />
                <span>{editingTenant ? `Ubah stan: ${editingTenant.name}` : 'Tambah stan kantin baru'}</span>
              </h3>
              <button
                type="button"
                onClick={() => setIsModalOpen(false)}
                aria-label="Tutup modal"
                className="w-9 h-9 flex items-center justify-center text-muted hover:text-ink rounded-lg hover:bg-frame-bg cursor-pointer"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <form onSubmit={handleSubmit} className="p-6 space-y-3.5 max-h-[78vh] overflow-y-auto">
              {errorMessage && (
                <div className="p-3 rounded-xl bg-bad-soft border border-bad/25 text-bad-text text-xs flex items-center gap-2">
                  <AlertCircle className="w-4 h-4 shrink-0" />
                  <span>{errorMessage}</span>
                </div>
              )}

              <div>
                <label className="block text-xs font-semibold text-ink mb-1">
                  Nama stan / warung <span className="text-bad">*</span>
                </label>
                <input
                  type="text"
                  required
                  value={formData.name}
                  onChange={(e) => setFormData({ ...formData, name: e.target.value })}
                  placeholder="mis. Ayam Gunting / Bakso Mas Budi"
                  className="w-full min-h-[40px] bg-frame-bg border border-line rounded-xl px-3.5 text-xs text-ink focus:bg-surface focus:outline-none focus:border-accent"
                />
              </div>

              <div className="grid grid-cols-2 gap-3">
                <div>
                  <label className="block text-xs font-semibold text-ink mb-1">Nomor / lokasi</label>
                  <input
                    type="text"
                    value={formData.stall}
                    onChange={(e) => setFormData({ ...formData, stall: e.target.value })}
                    placeholder="Stan 01 / Pujasera"
                    className="w-full min-h-[40px] bg-frame-bg border border-line rounded-xl px-3.5 text-xs text-ink focus:bg-surface focus:outline-none focus:border-accent"
                  />
                </div>
                <div>
                  <label className="block text-xs font-semibold text-ink mb-1">Nama pemilik</label>
                  <input
                    type="text"
                    value={formData.owner}
                    onChange={(e) => setFormData({ ...formData, owner: e.target.value })}
                    placeholder="Siti Rahayu"
                    className="w-full min-h-[40px] bg-frame-bg border border-line rounded-xl px-3.5 text-xs text-ink focus:bg-surface focus:outline-none focus:border-accent"
                  />
                </div>
              </div>

              <div className="grid grid-cols-2 gap-3">
                <div>
                  <label className="block text-xs font-semibold text-ink mb-1">Kategori menu</label>
                  <input
                    type="text"
                    value={formData.menu_category}
                    onChange={(e) => setFormData({ ...formData, menu_category: e.target.value })}
                    placeholder="Makanan Berat / Minuman"
                    className="w-full min-h-[40px] bg-frame-bg border border-line rounded-xl px-3.5 text-xs text-ink focus:bg-surface focus:outline-none focus:border-accent"
                  />
                </div>
                <div>
                  <label className="block text-xs font-semibold text-ink mb-1">Jam operasional</label>
                  <input
                    type="text"
                    value={formData.open_hours}
                    onChange={(e) => setFormData({ ...formData, open_hours: e.target.value })}
                    placeholder="10:00 – 16:00 WIB"
                    className="w-full min-h-[40px] bg-frame-bg border border-line rounded-xl px-3.5 text-xs text-ink focus:bg-surface focus:outline-none focus:border-accent"
                  />
                </div>
              </div>

              <div className="grid grid-cols-2 gap-3">
                <div>
                  <label className="block text-xs font-semibold text-ink mb-1">Kontak / WhatsApp</label>
                  <input
                    type="text"
                    value={formData.contact_phone}
                    onChange={(e) => setFormData({ ...formData, contact_phone: e.target.value })}
                    placeholder="0812-xxxx-xxxx"
                    className="w-full min-h-[40px] bg-frame-bg border border-line rounded-xl px-3.5 text-xs text-ink focus:bg-surface focus:outline-none focus:border-accent"
                  />
                </div>
                <div>
                  <label className="block text-xs font-semibold text-ink mb-1">Deskripsi singkat</label>
                  <input
                    type="text"
                    value={formData.description}
                    onChange={(e) => setFormData({ ...formData, description: e.target.value })}
                    placeholder="Info menu unggulan stan"
                    className="w-full min-h-[40px] bg-frame-bg border border-line rounded-xl px-3.5 text-xs text-ink focus:bg-surface focus:outline-none focus:border-accent"
                  />
                </div>
              </div>

              <div className="grid grid-cols-2 gap-3">
                <div>
                  <label className="block text-xs font-semibold text-ink mb-1">Bank / e-wallet</label>
                  <input
                    type="text"
                    value={formData.bank_name}
                    onChange={(e) => setFormData({ ...formData, bank_name: e.target.value })}
                    placeholder="BCA / Mandiri / GoPay"
                    className="w-full min-h-[40px] bg-frame-bg border border-line rounded-xl px-3.5 text-xs text-ink focus:bg-surface focus:outline-none focus:border-accent"
                  />
                </div>
                <div>
                  <label className="block text-xs font-semibold text-ink mb-1">Nomor rekening</label>
                  <input
                    type="text"
                    value={formData.bank_account}
                    onChange={(e) => setFormData({ ...formData, bank_account: e.target.value })}
                    placeholder="1234567890"
                    className="w-full min-h-[40px] bg-frame-bg border border-line rounded-xl px-3.5 text-xs text-ink font-mono font-semibold focus:bg-surface focus:outline-none focus:border-accent"
                  />
                </div>
              </div>

              <label className="min-h-[42px] flex items-center gap-2.5 p-3 rounded-xl bg-frame-bg border border-line cursor-pointer">
                <input
                  type="checkbox"
                  checked={formData.active}
                  onChange={(e) => setFormData({ ...formData, active: e.target.checked })}
                  className="rounded border-line text-accent w-4 h-4 cursor-pointer"
                />
                <span className="text-xs font-semibold text-ink">Stan beroperasi aktif</span>
              </label>

              <div className="flex items-center justify-end gap-2 pt-3 border-t border-line">
                <button
                  type="button"
                  onClick={() => setIsModalOpen(false)}
                  className="min-h-[40px] px-4 rounded-xl text-xs font-semibold text-muted hover:text-ink bg-frame-bg border border-line cursor-pointer"
                >
                  Batal
                </button>
                <button
                  type="submit"
                  disabled={submitting}
                  className="min-h-[40px] px-5 rounded-xl text-xs font-semibold text-white bg-accent hover:bg-accent-hover disabled:opacity-50 cursor-pointer"
                >
                  {submitting
                    ? 'Menyimpan...'
                    : editingTenant
                      ? 'Simpan perubahan'
                      : 'Tambahkan stan'}
                </button>
              </div>
            </form>
          </div>
        </div>
      )}

      {/* Modal Kode Pairing Per-Stan (Cadangan) */}
      {pairingModal.open && (
        <div className="fixed inset-0 z-50 bg-slate-900/50 backdrop-blur-[1px] flex items-center justify-center p-4">
          <div className="bg-surface border border-line rounded-[18px] max-w-sm w-full p-6 text-center shadow-2xl">
            <div className="w-12 h-12 rounded-2xl bg-accent-soft text-accent-icon mx-auto flex items-center justify-center mb-4">
              <KeyRound className="w-6 h-6" strokeWidth={1.75} />
            </div>
            <h3 className="font-bold text-lg text-ink">Kode pairing cadangan stan</h3>
            <p className="text-xs text-accent-text font-semibold mt-1">{pairingModal.tenantName}</p>
            <div className="my-5 p-5 rounded-2xl bg-accent-soft border border-accent/25">
              <div className="font-mono text-3xl font-extrabold text-ink tracking-widest select-all">
                {pairingModal.code}
              </div>
              <p className="text-xs text-muted mt-2.5 leading-relaxed">
                Berlaku 15 menit (sekali pakai). Untuk pairing seluruh stan sekaligus, gunakan <strong>Master Pairing Code</strong>.
              </p>
            </div>
            <button
              type="button"
              onClick={() => setPairingModal({ open: false, tenantName: '', code: '' })}
              className="w-full min-h-[42px] rounded-xl bg-accent hover:bg-accent-hover text-white text-xs font-semibold cursor-pointer"
            >
              Selesai & tutup
            </button>
          </div>
        </div>
      )}

      {/* Modal Konfirmasi Bersihkan Perangkat Dicabut */}
      {clearRevokedModalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-slate-900/50 backdrop-blur-[1px]"
          onClick={() => {
            if (!clearingRevoked) setClearRevokedModalOpen(false)
          }}
        >
          <div
            className="w-full max-w-sm bg-surface rounded-[20px] border border-line shadow-2xl p-5 space-y-4 text-center"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="w-11 h-11 rounded-2xl bg-[#FEF2F2] text-[#DC2626] mx-auto flex items-center justify-center">
              <Trash2 className="w-5 h-5" />
            </div>
            <div>
              <h3 className="text-sm font-bold text-ink">Konfirmasi Hapus Perangkat</h3>
              <p className="text-xs text-muted mt-1 leading-relaxed">
                Yakin hapus {revokedDevicesCount} perangkat revoked?
              </p>
            </div>
            <div className="flex gap-2.5">
              <button
                type="button"
                onClick={() => setClearRevokedModalOpen(false)}
                disabled={clearingRevoked}
                className="flex-1 min-h-[40px] rounded-xl border border-line bg-surface hover:bg-frame-bg text-xs font-semibold text-ink cursor-pointer disabled:opacity-50"
              >
                Batal
              </button>
              <button
                type="button"
                onClick={() => void handleClearRevokedDevices()}
                disabled={clearingRevoked}
                className="flex-1 min-h-[40px] rounded-xl text-xs font-semibold text-white bg-[#DC2626] hover:bg-[#B91C1C] cursor-pointer disabled:opacity-50"
              >
                {clearingRevoked ? 'Membersihkan...' : 'Ya, Hapus'}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Info Modal */}
      {infoModal && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-slate-900/50 backdrop-blur-[1px]">
          <div className="bg-surface rounded-[18px] max-w-md w-full shadow-2xl border border-line p-6 space-y-4">
            <div className="w-12 h-12 rounded-2xl bg-warn-soft flex items-center justify-center text-warn-text mx-auto">
              <AlertCircle className="w-6 h-6" />
            </div>
            <h3 className="text-base font-bold text-ink text-center">{infoModal.title}</h3>
            <div className="bg-warn-soft rounded-xl p-3.5 text-xs text-warn-text whitespace-pre-line">
              {infoModal.message}
            </div>
            <p className="text-xs text-muted">
              Stan yang memiliki riwayat transaksi tidak dapat dihapus demi integritas audit keuangan. Gunakan tombol <strong>Tangguhkan</strong> untuk menonaktifkan stan sementara.
            </p>
            <button
              type="button"
              onClick={() => setInfoModal(null)}
              className="w-full min-h-[40px] rounded-xl text-xs font-semibold text-white bg-ink hover:bg-ink/85 cursor-pointer"
            >
              Saya mengerti
            </button>
          </div>
        </div>
      )}
    </div>
  )
}
