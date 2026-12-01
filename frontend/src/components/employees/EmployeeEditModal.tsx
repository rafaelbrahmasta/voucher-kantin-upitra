import React, { useEffect, useState } from 'react'
import { AlertTriangle, CheckCircle2, Loader2, Save, X } from 'lucide-react'
import { Badge } from '../ui'
import { employeesApi } from '../../services/employeesApi'
import {
  Employee,
  EmployeeCategory,
  EmployeeFiltersResponse,
} from '../../types/employees'

interface EmployeeEditModalProps {
  mode: 'create' | 'edit'
  employee: Employee | null
  filters: EmployeeFiltersResponse | null
  defaultKategori?: EmployeeCategory
  onClose: () => void
  onSaved: (emp: Employee, message: string) => void
}

export function EmployeeEditModal({
  mode,
  employee,
  filters,
  defaultKategori = 'tendik',
  onClose,
  onSaved,
}: EmployeeEditModalProps) {
  const [namaLengkap, setNamaLengkap] = useState('')
  const [kategori, setKategori] = useState<EmployeeCategory>(defaultKategori)
  const [unitKerja, setUnitKerja] = useState('')
  const [fakultas, setFakultas] = useState('')
  const [prodi, setProdi] = useState('')
  const [jabFung, setJabFung] = useState('')
  const [jabStruk, setJabStruk] = useState('')
  const [nidn, setNidn] = useState('')
  const [email, setEmail] = useState('')
  const [isActive, setIsActive] = useState(true)
  const [nidnPinjam, setNidnPinjam] = useState(false)
  const [perluTinjauan, setPerluTinjauan] = useState(false)
  const [catatanStatus, setCatatanStatus] = useState('')
  const [reason, setReason] = useState('')

  const [saving, setSaving] = useState(false)
  const [error, setError] = useState('')

  useEffect(() => {
    if (mode === 'edit' && employee) {
      setNamaLengkap(employee.nama_lengkap)
      setKategori(employee.kategori)
      setUnitKerja(employee.unit_kerja || '')
      setFakultas(employee.fakultas || '')
      setProdi(employee.prodi || '')
      setJabFung(employee.jabatan_fungsional || '')
      setJabStruk(employee.jabatan_struktural || '')
      setNidn(employee.nidn || '')
      setEmail(employee.email || '')
      setIsActive(employee.is_active)
      setNidnPinjam(employee.nidn_pinjam)
      setPerluTinjauan(employee.perlu_tinjauan)
      setCatatanStatus(employee.catatan_status || '')
      setReason('')
    } else {
      setNamaLengkap('')
      setKategori(defaultKategori)
      setUnitKerja('')
      setFakultas('')
      setProdi('')
      setJabFung('')
      setJabStruk('')
      setNidn('')
      setEmail('')
      setIsActive(true)
      setNidnPinjam(false)
      setPerluTinjauan(false)
      setCatatanStatus('')
      setReason('')
    }
    setError('')
  }, [mode, employee, defaultKategori])

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [onClose])

  const prodiOptions =
    fakultas && filters?.prodi_per_fakultas?.[fakultas]
      ? filters.prodi_per_fakultas[fakultas]
      : filters?.prodi || []

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    setError('')

    if (!namaLengkap.trim()) {
      setError('Nama lengkap wajib diisi.')
      return
    }
    if (mode === 'edit' && !reason.trim()) {
      setError('Alasan perubahan wajib diisi untuk catatan audit.')
      return
    }

    try {
      setSaving(true)
      if (mode === 'create') {
        const res = await employeesApi.create({
          nama_lengkap: namaLengkap.trim(),
          kategori,
          unit_kerja: unitKerja.trim(),
          fakultas: fakultas.trim(),
          prodi: prodi.trim(),
          jabatan_fungsional: jabFung.trim(),
          jabatan_struktural: jabStruk.trim(),
          nidn: nidn.trim() || null,
          email: email.trim() || null,
          is_active: isActive,
          nidn_pinjam: nidnPinjam,
          perlu_tinjauan: perluTinjauan,
          catatan_status: catatanStatus.trim(),
        })
        onSaved(res.employee, `Pegawai ${res.employee.nama_lengkap} berhasil ditambahkan.`)
      } else if (employee) {
        const res = await employeesApi.patch(employee.id, {
          nama_lengkap: namaLengkap.trim(),
          kategori,
          unit_kerja: unitKerja.trim(),
          fakultas: fakultas.trim(),
          prodi: prodi.trim(),
          jabatan_fungsional: jabFung.trim(),
          jabatan_struktural: jabStruk.trim(),
          nidn: nidn.trim(),
          email: email.trim(),
          is_active: isActive,
          nidn_pinjam: nidnPinjam,
          perlu_tinjauan: perluTinjauan,
          catatan_status: catatanStatus.trim(),
          reason: reason.trim(),
        })
        onSaved(res.employee, `Data ${res.employee.nama_lengkap} berhasil diperbarui.`)
      }
    } catch (err: any) {
      setError(err.message || 'Gagal menyimpan data pegawai.')
    } finally {
      setSaving(false)
    }
  }

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-slate-900/50 backdrop-blur-sm">
      <div className="bg-surface rounded-2xl max-w-2xl w-full max-h-[92vh] shadow-2xl border border-line flex flex-col overflow-hidden">
        {/* Header */}
        <div className="px-6 py-4 border-b border-line flex items-center justify-between gap-3 shrink-0 bg-subtle/60">
          <div className="min-w-0">
            <div className="flex items-center gap-2 flex-wrap">
              <h2 className="text-base font-bold text-ink">
                {mode === 'create' ? 'Tambah Data Pegawai' : 'Edit & Tinjauan Data Pegawai'}
              </h2>
              {mode === 'edit' && employee?.perlu_tinjauan && (
                <Badge tone="amber" dot>
                  Perlu tinjauan
                </Badge>
              )}
              {mode === 'edit' && employee?.nidn_pinjam && (
                <Badge tone="indigo">Pinjam NIDN</Badge>
              )}
            </div>
            {mode === 'edit' && employee && (
              <p className="text-[11px] text-ink-muted font-mono mt-0.5 truncate">
                ID #{employee.id} · Key: {employee.source_key}
              </p>
            )}
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Tutup modal"
            className="w-9 h-9 rounded-xl flex items-center justify-center text-ink-secondary hover:bg-slate-100 transition-colors cursor-pointer"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Form Body */}
        <form onSubmit={handleSubmit} className="flex-1 overflow-y-auto p-6 space-y-5">
          {error && (
            <div className="p-3.5 rounded-xl bg-rose-50 border border-rose-200 text-rose-700 text-xs font-medium flex items-start gap-2.5">
              <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
              <span>{error}</span>
            </div>
          )}

          {mode === 'edit' && employee?.perlu_tinjauan && employee.catatan_status && (
            <div className="p-3.5 rounded-xl bg-amber-50 border border-amber-200 text-amber-900 text-xs">
              <div className="font-bold mb-0.5">Catatan Status Saat Ini:</div>
              <p className="leading-relaxed">{employee.catatan_status}</p>
            </div>
          )}

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-4">
            <div className="sm:col-span-2">
              <label className="block text-xs font-semibold text-ink mb-1.5">
                Nama Lengkap & Gelar <span className="text-rose-500">*</span>
              </label>
              <input
                type="text"
                value={namaLengkap}
                onChange={(e) => setNamaLengkap(e.target.value)}
                required
                placeholder="Contoh: Dr. Budi Santoso, M.Kom."
                className="w-full px-3.5 py-2.5 rounded-xl border border-line bg-surface text-sm text-ink focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
              />
            </div>

            <div>
              <label className="block text-xs font-semibold text-ink mb-1.5">
                Kategori Pegawai <span className="text-rose-500">*</span>
              </label>
              <select
                value={kategori}
                onChange={(e) => setKategori(e.target.value as EmployeeCategory)}
                className="w-full px-3.5 py-2.5 rounded-xl border border-line bg-surface text-sm text-ink focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
              >
                <option value="dosen_tetap">Dosen Tetap</option>
                <option value="dosen_tidak_tetap">Dosen Tidak Tetap</option>
                <option value="tendik">Tenaga Kependidikan (Tendik)</option>
              </select>
            </div>

            <div>
              <label className="block text-xs font-semibold text-ink mb-1.5">NIDN / NIP / ID</label>
              <input
                type="text"
                value={nidn}
                onChange={(e) => setNidn(e.target.value)}
                placeholder="Kosongkan jika belum punya"
                className="w-full px-3.5 py-2.5 rounded-xl border border-line bg-surface text-sm text-ink font-mono focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
              />
            </div>

            <div>
              <label className="block text-xs font-semibold text-ink mb-1.5">Email Kampus</label>
              <input
                type="email"
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                placeholder="nama@upitra.ac.id"
                className="w-full px-3.5 py-2.5 rounded-xl border border-line bg-surface text-sm text-ink focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
              />
            </div>

            <div>
              <label className="block text-xs font-semibold text-ink mb-1.5">
                Unit Kerja <span className="text-[11px] font-normal text-ink-muted">(Tendik / Biro)</span>
              </label>
              <input
                type="text"
                list="unit-kerja-suggestions"
                value={unitKerja}
                onChange={(e) => setUnitKerja(e.target.value)}
                placeholder="Contoh: BAUK, Biro Akademik, Perpustakaan"
                className="w-full px-3.5 py-2.5 rounded-xl border border-line bg-surface text-sm text-ink focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
              />
              <datalist id="unit-kerja-suggestions">
                {(filters?.unit_kerja || []).map((uk) => (
                  <option key={uk} value={uk} />
                ))}
              </datalist>
            </div>

            <div>
              <label className="block text-xs font-semibold text-ink mb-1.5">Fakultas</label>
              <input
                type="text"
                list="fakultas-suggestions"
                value={fakultas}
                onChange={(e) => setFakultas(e.target.value)}
                placeholder="Kosongkan untuk tendik non-fakultas"
                className="w-full px-3.5 py-2.5 rounded-xl border border-line bg-surface text-sm text-ink focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
              />
              <datalist id="fakultas-suggestions">
                {(filters?.fakultas || []).map((f) => (
                  <option key={f} value={f} />
                ))}
              </datalist>
            </div>

            <div>
              <label className="block text-xs font-semibold text-ink mb-1.5">Program Studi</label>
              <input
                type="text"
                list="prodi-suggestions"
                value={prodi}
                onChange={(e) => setProdi(e.target.value)}
                placeholder="Contoh: S1 Informatika"
                className="w-full px-3.5 py-2.5 rounded-xl border border-line bg-surface text-sm text-ink focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
              />
              <datalist id="prodi-suggestions">
                {prodiOptions.map((p) => (
                  <option key={p} value={p} />
                ))}
              </datalist>
            </div>

            <div>
              <label className="block text-xs font-semibold text-ink mb-1.5">
                Jabatan Fungsional
              </label>
              <input
                type="text"
                list="jabfung-suggestions"
                value={jabFung}
                onChange={(e) => setJabFung(e.target.value)}
                placeholder="Lektor / Asisten Ahli / Tenaga Pengajar"
                className="w-full px-3.5 py-2.5 rounded-xl border border-line bg-surface text-sm text-ink focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
              />
              <datalist id="jabfung-suggestions">
                {(filters?.jabatan_fungsional || [])
                  .filter((j) => j !== 'Belum ada')
                  .map((j) => (
                    <option key={j} value={j} />
                  ))}
              </datalist>
            </div>

            <div>
              <label className="block text-xs font-semibold text-ink mb-1.5">
                Jabatan Struktural
              </label>
              <input
                type="text"
                value={jabStruk}
                onChange={(e) => setJabStruk(e.target.value)}
                placeholder="Contoh: Kaprodi, Staf Administrasi"
                className="w-full px-3.5 py-2.5 rounded-xl border border-line bg-surface text-sm text-ink focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
              />
            </div>
          </div>

          {/* Toggles */}
          <div className="grid grid-cols-1 sm:grid-cols-3 gap-3 p-4 rounded-xl bg-subtle border border-line">
            <label className="flex items-start gap-2.5 cursor-pointer select-none">
              <input
                type="checkbox"
                checked={isActive}
                onChange={(e) => setIsActive(e.target.checked)}
                className="mt-0.5 rounded border-slate-300 text-brand-blue focus:ring-brand-blue"
              />
              <div>
                <div className="text-xs font-bold text-ink">Status Aktif</div>
                <div className="text-[11px] text-ink-muted">Berhak terima voucher</div>
              </div>
            </label>

            <label className="flex items-start gap-2.5 cursor-pointer select-none">
              <input
                type="checkbox"
                checked={nidnPinjam}
                onChange={(e) => setNidnPinjam(e.target.checked)}
                className="mt-0.5 rounded border-slate-300 text-indigo-600 focus:ring-indigo-500"
              />
              <div>
                <div className="text-xs font-bold text-ink">Pinjam NIDN</div>
                <div className="text-[11px] text-ink-muted">Tandai peminjam NIDN</div>
              </div>
            </label>

            <label className="flex items-start gap-2.5 cursor-pointer select-none">
              <input
                type="checkbox"
                checked={perluTinjauan}
                onChange={(e) => setPerluTinjauan(e.target.checked)}
                className="mt-0.5 rounded border-slate-300 text-amber-500 focus:ring-amber-500"
              />
              <div>
                <div className="text-xs font-bold text-ink">Perlu Tinjauan</div>
                <div className="text-[11px] text-ink-muted">Dikecualikan default massal</div>
              </div>
            </label>
          </div>

          <div>
            <label className="block text-xs font-semibold text-ink mb-1.5">Catatan Status</label>
            <input
              type="text"
              value={catatanStatus}
              onChange={(e) => setCatatanStatus(e.target.value)}
              placeholder="Catatan kepegawaian atau hasil konfirmasi"
              className="w-full px-3.5 py-2.5 rounded-xl border border-line bg-surface text-sm text-ink focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
            />
          </div>

          {mode === 'edit' && (
            <div className="p-4 rounded-xl bg-blue-50/60 border border-blue-200/80">
              <label className="block text-xs font-bold text-ink mb-1.5">
                Alasan Perubahan <span className="text-rose-500">*</span>
              </label>
              <input
                type="text"
                value={reason}
                onChange={(e) => setReason(e.target.value)}
                required
                placeholder="Contoh: Konfirmasi kepegawaian 27 Nov — aktif di prodi S1 Fisioterapi"
                className="w-full px-3.5 py-2.5 rounded-xl border border-blue-200 bg-surface text-sm text-ink focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
              />
              <p className="text-[11px] text-ink-secondary mt-1">
                Dicatat otomatis beserta identitas Admin &amp; waktu ke tabel <span className="font-mono">audit_log</span>.
              </p>
            </div>
          )}

          {/* Footer actions */}
          <div className="pt-3 border-t border-line flex items-center justify-end gap-2.5">
            <button
              type="button"
              onClick={onClose}
              className="min-h-[40px] px-4 py-2 rounded-xl border border-line bg-surface hover:bg-slate-50 text-xs font-semibold text-ink-secondary cursor-pointer"
            >
              Batal
            </button>
            <button
              type="submit"
              disabled={saving}
              className="min-h-[40px] inline-flex items-center gap-2 px-5 py-2 rounded-xl bg-brand-blue hover:bg-brand-blue-hover text-white text-xs font-semibold shadow-card disabled:opacity-50 cursor-pointer"
            >
              {saving ? (
                <Loader2 className="w-4 h-4 animate-spin" />
              ) : mode === 'create' ? (
                <CheckCircle2 className="w-4 h-4" />
              ) : (
                <Save className="w-4 h-4" />
              )}
              <span>{saving ? 'Menyimpan...' : mode === 'create' ? 'Tambah Pegawai' : 'Simpan Perubahan'}</span>
            </button>
          </div>
        </form>
      </div>
    </div>
  )
}
