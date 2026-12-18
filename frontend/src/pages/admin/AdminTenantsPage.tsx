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
} from 'lucide-react'
import { useNavigate } from 'react-router-dom'
import { api } from '../../services/api'
import { Tenant } from '../../types'
import { Card, Badge, PageHeader } from '../../components/ui'

export default function AdminTenantsPage() {
  const navigate = useNavigate()
  const [tenants, setTenants] = useState<Tenant[]>([])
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
  })

  // Pairing Code Modal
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
    loadTenants()
  }, [])

  const loadTenants = async () => {
    try {
      setLoading(true)
      const res = await api.admin.getTenants()
      setTenants(res.tenants || [])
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
      loadTenants()
    } catch (err: any) {
      setErrorMessage(err.message || 'Gagal menyimpan stan kantin')
    } finally {
      setSubmitting(false)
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
      loadTenants()
    } catch (err: any) {
      alert(err.message || 'Gagal memutuskan HP')
    }
  }

  const handleDelete = async (id: number, name: string) => {
    if (!window.confirm(`Hapus permanen stan "${name}"? Pastikan tidak ada transaksi aktif.`)) return
    try {
      await api.admin.deleteTenant(id)
      showToast('Stan kantin berhasil dihapus')
      loadTenants()
    } catch (err: any) {
      setInfoModal({
        title: 'Tidak Dapat Menghapus Stan Kantin',
        message: err.message || 'Gagal menghapus stan kantin',
      })
    }
  }

  return (
    <div className="space-y-6">
      {/* Toast Notification */}
      {toastMessage && (
        <div className="fixed top-20 right-6 z-50 bg-emerald-600 text-white px-4 py-3 rounded-xl shadow-lg flex items-center gap-2.5">
          <CheckCircle2 className="w-5 h-5" strokeWidth={1.5} />
          <span className="text-xs font-semibold">{toastMessage}</span>
        </div>
      )}

      {/* Header Bar */}
      <PageHeader
        periodLabel={`${tenants.length} Stan Terdaftar`}
        title="Manajemen Stan Kantin"
        subtitle="Kelola stan makanan & minuman mitra UPITRA, koneksi scanner HP kasir, dan rekening pencairan."
        actions={
          <>
            <button
              type="button"
              onClick={() => handleOpenModal()}
              className="min-h-[40px] inline-flex items-center justify-center gap-2 bg-brand-blue hover:bg-brand-blue-hover text-white text-xs font-semibold px-4 py-2 rounded-xl shadow-card transition-colors cursor-pointer"
            >
              <Plus className="w-4 h-4" strokeWidth={1.5} />
              <span>Tambah Stan Kantin</span>
            </button>
            <button
              type="button"
              onClick={loadTenants}
              aria-label="Muat ulang daftar stan"
              className="min-w-[40px] min-h-[40px] flex items-center justify-center bg-surface hover:bg-slate-50 text-ink-secondary hover:text-brand-blue rounded-xl border border-line transition-colors cursor-pointer"
            >
              <RefreshCw className={`w-4 h-4 ${loading ? 'animate-spin' : ''}`} strokeWidth={1.5} />
            </button>
          </>
        }
      />

      {/* Tenant Cards Grid */}
      <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-5">
        {loading ? (
          <div className="col-span-full py-16 text-center text-ink-secondary">
            <div className="inline-block w-8 h-8 border-2 border-brand-blue border-t-transparent rounded-full animate-spin mb-3"></div>
            <p className="text-xs">Memuat daftar stan kantin...</p>
          </div>
        ) : tenants.length === 0 ? (
          <Card padding="lg" className="col-span-full py-16 text-center text-ink-secondary">
            <Store className="w-10 h-10 mx-auto text-slate-300 mb-2" strokeWidth={1.5} />
            <p className="text-sm font-semibold text-ink">Belum ada stan kantin terdaftar</p>
            <p className="text-xs text-ink-muted mt-1">
              Klik tombol &quot;Tambah Stan Kantin&quot; untuk mendaftarkan stan baru.
            </p>
          </Card>
        ) : (
          tenants.map((t) => (
            <Card
              key={t.id}
              hoverable
              padding="md"
              className="flex flex-col justify-between group cursor-pointer"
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
                {/* Top Badge & Title */}
                <div className="flex items-start justify-between gap-3 mb-3">
                  <div className="min-w-0">
                    <span className="text-[11px] font-semibold uppercase tracking-wider px-2.5 py-0.5 rounded-md bg-blue-50 text-brand-blue border border-blue-100 inline-block">
                      {t.stall || 'Stan Umum'}
                    </span>
                    <h3 className="font-bold text-base text-ink mt-2 group-hover:text-brand-blue transition-colors truncate">
                      {t.name}
                    </h3>
                  </div>
                  <Badge tone={t.active ? 'emerald' : 'slate'} dot>
                    {t.active ? 'Aktif' : 'Tutup'}
                  </Badge>
                </div>

                {/* Info Fields */}
                <div className="space-y-2.5 text-xs text-ink-secondary py-3.5 border-y border-slate-100 my-3">
                  <div className="flex items-center gap-2">
                    <User className="w-4 h-4 text-ink-muted shrink-0" strokeWidth={1.5} />
                    <span>
                      Pemilik: <strong className="text-ink">{t.owner || '-'}</strong>
                    </span>
                  </div>
                  <div className="flex items-center gap-2">
                    <CreditCard className="w-4 h-4 text-ink-muted shrink-0" strokeWidth={1.5} />
                    <span>
                      Rekening:{' '}
                      <strong className="font-mono text-ink">
                        {t.bank_name} {t.bank_account}
                      </strong>
                    </span>
                  </div>
                  <div className="flex items-center gap-2">
                    <Smartphone className="w-4 h-4 text-ink-muted shrink-0" strokeWidth={1.5} />
                    <span>
                      Perangkat Kasir:{' '}
                      {t.has_device ? (
                        <span className="text-emerald-700 font-semibold">Terhubung</span>
                      ) : (
                        <span className="text-ink-muted italic">Belum terhubung</span>
                      )}
                    </span>
                  </div>
                </div>
              </div>

              {/* Action Buttons */}
              <div
                className="space-y-2.5 pt-1"
                onClick={(e) => e.stopPropagation()}
                onKeyDown={(e) => e.stopPropagation()}
              >
                <div className="grid grid-cols-2 gap-2">
                  <button
                    type="button"
                    onClick={() => handleIssueCode(t.id, t.name)}
                    className="min-h-[40px] flex items-center justify-center gap-1.5 py-2 px-3 rounded-xl bg-blue-50 hover:bg-blue-100 text-brand-blue border border-blue-200 text-xs font-semibold transition-colors cursor-pointer"
                  >
                    <KeyRound className="w-3.5 h-3.5" strokeWidth={1.5} />
                    <span>Kode Pairing</span>
                  </button>

                  <button
                    type="button"
                    onClick={() => handleRevokeDevice(t.id, t.name)}
                    disabled={!t.has_device}
                    className="min-h-[40px] flex items-center justify-center gap-1.5 py-2 px-3 rounded-xl bg-subtle hover:bg-slate-100 text-ink-secondary border border-line text-xs font-semibold transition-colors disabled:opacity-40 cursor-pointer disabled:cursor-not-allowed"
                  >
                    <Unplug className="w-3.5 h-3.5" strokeWidth={1.5} />
                    <span>Putus HP</span>
                  </button>
                </div>

                <div className="flex items-center justify-end gap-2 pt-1">
                  <button
                    type="button"
                    onClick={() => handleOpenModal(t)}
                    aria-label={`Ubah stan ${t.name}`}
                    title="Ubah stan"
                    className="min-w-[40px] min-h-[40px] flex items-center justify-center rounded-xl bg-subtle hover:bg-blue-50 text-ink-secondary hover:text-brand-blue border border-line transition-colors cursor-pointer"
                  >
                    <Edit2 className="w-4 h-4" strokeWidth={1.5} />
                  </button>
                  <button
                    type="button"
                    onClick={() => handleDelete(t.id, t.name)}
                    aria-label={`Hapus stan ${t.name}`}
                    title="Hapus stan"
                    className="min-w-[40px] min-h-[40px] flex items-center justify-center rounded-xl bg-rose-50 hover:bg-rose-100 text-rose-700 border border-rose-200 transition-colors cursor-pointer"
                  >
                    <Trash2 className="w-4 h-4" strokeWidth={1.5} />
                  </button>
                </div>
              </div>
            </Card>
          ))
        )}
      </div>

      {/* Modal Tambah / Edit Stan */}
      {isModalOpen && (
        <div className="fixed inset-0 z-50 bg-slate-900/50 backdrop-blur-sm flex items-center justify-center p-4">
          <div className="bg-surface border border-line rounded-2xl max-w-md w-full shadow-2xl overflow-hidden">
            <div className="flex items-center justify-between px-6 py-4 border-b border-line bg-subtle">
              <h3 className="font-bold text-sm text-ink flex items-center gap-2">
                <Store className="w-4 h-4 text-brand-blue" strokeWidth={1.5} />
                <span>{editingTenant ? `Ubah Stan: ${editingTenant.name}` : 'Tambah Stan Kantin Baru'}</span>
              </h3>
              <button
                type="button"
                onClick={() => setIsModalOpen(false)}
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

              <div className="p-3 bg-blue-50 border border-blue-200/80 rounded-xl text-[11px] text-blue-900 leading-relaxed">
                <strong>Catatan Kode Pairing:</strong> Anda tidak perlu mengetik kode di form ini. Setelah stan ditambahkan, klik tombol <strong>&quot;Kode Pairing&quot;</strong> pada kartu stan untuk menghasilkan kode kasir.
              </div>

              <div>
                <label className="block text-xs font-semibold text-ink mb-1.5">
                  Nama Stan / Warung <span className="text-rose-500">*</span>
                </label>
                <input
                  type="text"
                  required
                  value={formData.name}
                  onChange={(e) => setFormData({ ...formData, name: e.target.value })}
                  placeholder="Contoh: Kantin Mbak Siti / Soto Ayam Barokah"
                  className="w-full min-h-[42px] bg-subtle border border-line rounded-xl px-3.5 py-2 text-xs text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue font-medium"
                />
              </div>

              <div className="grid grid-cols-2 gap-3">
                <div>
                  <label className="block text-xs font-semibold text-ink mb-1.5">
                    Nomor / Lokasi Stan
                  </label>
                  <input
                    type="text"
                    value={formData.stall}
                    onChange={(e) => setFormData({ ...formData, stall: e.target.value })}
                    placeholder="Stan 01 / Pujasera"
                    className="w-full min-h-[42px] bg-subtle border border-line rounded-xl px-3.5 py-2 text-xs text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue font-medium"
                  />
                </div>

                <div>
                  <label className="block text-xs font-semibold text-ink mb-1.5">
                    Nama Pemilik / Pengelola
                  </label>
                  <input
                    type="text"
                    value={formData.owner}
                    onChange={(e) => setFormData({ ...formData, owner: e.target.value })}
                    placeholder="Siti Rahayu"
                    className="w-full min-h-[42px] bg-subtle border border-line rounded-xl px-3.5 py-2 text-xs text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue font-medium"
                  />
                </div>
              </div>

              <div className="grid grid-cols-2 gap-3">
                <div>
                  <label className="block text-xs font-semibold text-ink mb-1.5">Bank</label>
                  <input
                    type="text"
                    value={formData.bank_name}
                    onChange={(e) => setFormData({ ...formData, bank_name: e.target.value })}
                    placeholder="BCA / Mandiri / BRI"
                    className="w-full min-h-[42px] bg-subtle border border-line rounded-xl px-3.5 py-2 text-xs text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue font-medium"
                  />
                </div>

                <div>
                  <label className="block text-xs font-semibold text-ink mb-1.5">
                    Nomor Rekening
                  </label>
                  <input
                    type="text"
                    value={formData.bank_account}
                    onChange={(e) => setFormData({ ...formData, bank_account: e.target.value })}
                    placeholder="1234567890"
                    className="w-full min-h-[42px] bg-subtle border border-line rounded-xl px-3.5 py-2 text-xs text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue font-mono font-bold"
                  />
                </div>
              </div>

              <div>
                <label className="min-h-[44px] flex items-center gap-2.5 p-3 rounded-xl bg-subtle border border-line cursor-pointer hover:bg-blue-50/40 transition-colors">
                  <input
                    type="checkbox"
                    checked={formData.active}
                    onChange={(e) => setFormData({ ...formData, active: e.target.checked })}
                    className="rounded border-slate-300 text-brand-blue focus:ring-brand-blue w-4 h-4 cursor-pointer"
                  />
                  <span className="text-xs font-semibold text-ink">Stan Beroperasi Aktif</span>
                </label>
              </div>

              <div className="flex items-center justify-end gap-2.5 pt-4 border-t border-slate-100">
                <button
                  type="button"
                  onClick={() => setIsModalOpen(false)}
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
                    : editingTenant
                    ? 'Simpan Perubahan'
                    : 'Tambahkan Stan'}
                </button>
              </div>
            </form>
          </div>
        </div>
      )}

      {/* Modal Kode Pairing HP Kasir */}
      {pairingModal.open && (
        <div className="fixed inset-0 z-50 bg-slate-900/50 backdrop-blur-sm flex items-center justify-center p-4">
          <div className="bg-surface border border-line rounded-2xl max-w-sm w-full p-6 text-center shadow-2xl">
            <div className="w-12 h-12 rounded-2xl bg-blue-50 text-brand-blue mx-auto flex items-center justify-center mb-4 border border-blue-100">
              <KeyRound className="w-6 h-6" strokeWidth={1.5} />
            </div>

            <h3 className="font-bold text-lg text-ink">Kode Pairing HP Kasir</h3>
            <p className="text-xs text-brand-blue font-semibold mt-1">{pairingModal.tenantName}</p>

            <div className="my-5 p-5 rounded-2xl bg-blue-50/70 border border-blue-200">
              <div className="font-mono text-3xl font-extrabold text-brand-blue tracking-widest select-all">
                {pairingModal.code}
              </div>
              <p className="text-xs text-ink-secondary mt-2.5 leading-relaxed">
                Buka <strong>/scan/masuk</strong> di HP kasir, lalu masukkan kode aktivasi di atas.
              </p>
            </div>

            <button
              type="button"
              onClick={() => setPairingModal({ open: false, tenantName: '', code: '' })}
              className="w-full min-h-[42px] py-2.5 rounded-xl bg-brand-blue hover:bg-brand-blue-hover text-white text-xs font-semibold transition-colors cursor-pointer"
            >
              Selesai & Tutup
            </button>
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
                  Sistem menjaga <strong>integritas riwayat transaksi dan pencairan dana</strong>. Stan yang sudah memiliki transaksi tidak boleh dihapus agar rekapitulasi audit keuangan tetap akurat.
                </p>
                <p className="pt-1">
                  <strong>Solusi:</strong> Nonaktifkan stan melalui menu edit (centang status stan).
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
    </div>
  )
}
