import React, { useCallback, useEffect, useState } from 'react'
import { useSearchParams } from 'react-router-dom'
import {
  AlertTriangle,
  ArrowDown,
  ArrowUp,
  ArrowUpDown,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  Edit3,
  FileDown,
  FileSpreadsheet,
  Filter,
  IdCard,
  Loader2,
  Mail,
  Plus,
  Power,
  RefreshCw,
  RotateCcw,
  Search,
  ShieldAlert,
  Users,
  X,
} from 'lucide-react'
import { Badge, Card, PageHeader, StatCard } from '../../components/ui'
import { EmailImportModal } from '../../components/employees/EmailImportModal'
import { EmployeeEditModal } from '../../components/employees/EmployeeEditModal'
import { EmployeeImportModal } from '../../components/employees/EmployeeImportModal'
import { employeesApi } from '../../services/employeesApi'
import {
  Employee,
  EmployeeCategory,
  EmployeeFiltersResponse,
  EmployeeSummaryResponse,
} from '../../types/employees'

type TabKey = '' | EmployeeCategory

const KATEGORI_LABEL: Record<EmployeeCategory, string> = {
  dosen_tetap: 'Dosen Tetap',
  dosen_tidak_tetap: 'Dosen Tidak Tetap',
  tendik: 'Tendik',
}

export default function AdminEmployeesPage() {
  const [searchParams, setSearchParams] = useSearchParams()

  // URL-synced filters
  const qParam = searchParams.get('q') || ''
  const kategoriParam = (searchParams.get('kategori') || '') as TabKey
  const fakultasParam = searchParams.get('fakultas') || ''
  const prodiParam = searchParams.get('prodi') || ''
  const unitKerjaParam = searchParams.get('unit_kerja') || ''
  const jabFungParam = searchParams.get('jabatan_fungsional') || ''
  const isActiveParam = searchParams.get('is_active') || ''
  const hasEmailParam = searchParams.get('has_email') || ''
  const perluTinjauanParam = searchParams.get('perlu_tinjauan') || ''
  const nidnPinjamParam = searchParams.get('nidn_pinjam') || ''
  const sortByParam = searchParams.get('sort_by') || ''
  const sortDirParam = (searchParams.get('sort_dir') || 'asc').toLowerCase()
  const pageParam = Math.max(1, Number(searchParams.get('page') || '1') || 1)
  const limitParam = 25

  const [searchDraft, setSearchDraft] = useState(qParam)
  useEffect(() => {
    setSearchDraft(qParam)
  }, [qParam])

  // Data states
  const [employees, setEmployees] = useState<Employee[]>([])
  const [total, setTotal] = useState(0)
  const [totalPages, setTotalPages] = useState(1)
  const [summary, setSummary] = useState<EmployeeSummaryResponse | null>(null)
  const [filtersMeta, setFiltersMeta] = useState<EmployeeFiltersResponse | null>(null)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [toast, setToast] = useState('')

  // Modals
  const [editModal, setEditModal] = useState<{
    open: boolean
    mode: 'create' | 'edit'
    employee: Employee | null
  }>({ open: false, mode: 'edit', employee: null })
  const [importModalOpen, setImportModalOpen] = useState(false)
  const [emailModalOpen, setEmailModalOpen] = useState(false)

  // Confirm active toggle modal
  const [toggleTarget, setToggleTarget] = useState<Employee | null>(null)
  const [toggleReason, setToggleReason] = useState('')
  const [toggling, setToggling] = useState(false)
  const [toggleError, setToggleError] = useState('')

  const updateParams = useCallback(
    (updates: Record<string, string | null>, resetPage = true) => {
      const next = new URLSearchParams(searchParams)
      Object.entries(updates).forEach(([k, v]) => {
        if (v === null || v === '') next.delete(k)
        else next.set(k, v)
      })
      if (resetPage && updates.page === undefined) {
        next.delete('page')
      }
      setSearchParams(next, { replace: true })
    },
    [searchParams, setSearchParams]
  )

  // Debounce search input -> URL `q`
  useEffect(() => {
    const t = setTimeout(() => {
      if (searchDraft !== qParam) {
        updateParams({ q: searchDraft.trim() || null })
      }
    }, 280)
    return () => clearTimeout(t)
  }, [searchDraft, qParam, updateParams])

  const loadMetadata = useCallback(async () => {
    try {
      const [sumRes, filRes] = await Promise.all([employeesApi.summary(), employeesApi.filters()])
      setSummary(sumRes)
      setFiltersMeta(filRes)
    } catch (err) {
      console.error('Gagal memuat ringkasan & opsi filter pegawai:', err)
    }
  }, [])

  const loadList = useCallback(async () => {
    try {
      setLoading(true)
      setError('')
      const res = await employeesApi.list({
        q: qParam || undefined,
        kategori: kategoriParam || undefined,
        fakultas: fakultasParam || undefined,
        prodi: prodiParam || undefined,
        unit_kerja: unitKerjaParam || undefined,
        jabatan_fungsional: jabFungParam || undefined,
        is_active: isActiveParam || undefined,
        has_email: hasEmailParam || undefined,
        perlu_tinjauan: perluTinjauanParam || undefined,
        nidn_pinjam: nidnPinjamParam || undefined,
        sort_by: sortByParam || undefined,
        sort_dir: sortByParam ? sortDirParam : undefined,
        page: pageParam,
        limit: limitParam,
      })
      setEmployees(res.employees || [])
      setTotal(res.total || 0)
      setTotalPages(res.totalPages || 1)
    } catch (err: any) {
      setError(err.message || 'Gagal memuat daftar pegawai.')
    } finally {
      setLoading(false)
    }
  }, [
    qParam,
    kategoriParam,
    fakultasParam,
    prodiParam,
    unitKerjaParam,
    jabFungParam,
    isActiveParam,
    hasEmailParam,
    perluTinjauanParam,
    nidnPinjamParam,
    sortByParam,
    sortDirParam,
    pageParam,
  ])

  useEffect(() => {
    loadMetadata()
  }, [loadMetadata])

  useEffect(() => {
    loadList()
  }, [loadList])

  const showToast = (msg: string) => {
    setToast(msg)
    setTimeout(() => setToast(''), 4000)
  }

  const handleSort = (col: string) => {
    if (sortByParam === col) {
      updateParams({
        sort_by: col,
        sort_dir: sortDirParam === 'asc' ? 'desc' : 'asc',
      })
    } else {
      updateParams({ sort_by: col, sort_dir: 'asc' })
    }
  }

  const renderSortIcon = (col: string) => {
    if (sortByParam !== col) {
      return <ArrowUpDown className="w-3.5 h-3.5 text-ink-muted/70 shrink-0" />
    }
    return sortDirParam === 'asc' ? (
      <ArrowUp className="w-3.5 h-3.5 text-brand-blue shrink-0" />
    ) : (
      <ArrowDown className="w-3.5 h-3.5 text-brand-blue shrink-0" />
    )
  }

  const handleOpenToggleConfirm = (e: React.MouseEvent, emp: Employee) => {
    e.stopPropagation()
    setToggleTarget(emp)
    setToggleReason(
      emp.is_active
        ? 'Dinonaktifkan oleh Admin melalui daftar pegawai'
        : 'Diaktifkan kembali oleh Admin melalui daftar pegawai'
    )
    setToggleError('')
  }

  const handleConfirmToggle = async (e: React.FormEvent) => {
    e.preventDefault()
    if (!toggleTarget) return
    if (!toggleReason.trim()) {
      setToggleError('Alasan perubahan status wajib diisi.')
      return
    }
    try {
      setToggling(true)
      setToggleError('')
      const nextActive = !toggleTarget.is_active
      await employeesApi.patch(toggleTarget.id, {
        is_active: nextActive,
        reason: toggleReason.trim(),
      })
      const label = nextActive ? 'diaktifkan' : 'dinonaktifkan'
      const name = toggleTarget.nama_lengkap
      setToggleTarget(null)
      await Promise.all([loadList(), loadMetadata()])
      showToast(`${name} berhasil ${label}.`)
    } catch (err: any) {
      setToggleError(err.message || 'Gagal mengubah status aktif pegawai.')
    } finally {
      setToggling(false)
    }
  }

  const resetAllFilters = () => {
    setSearchDraft('')
    setSearchParams(kategoriParam ? { kategori: kategoriParam } : {}, { replace: true })
  }

  const hasActiveFilters = Boolean(
    qParam ||
      fakultasParam ||
      prodiParam ||
      unitKerjaParam ||
      jabFungParam ||
      isActiveParam ||
      hasEmailParam ||
      perluTinjauanParam ||
      nidnPinjamParam
  )

  const handleFakultasChange = (val: string) => {
    if (!val) {
      updateParams({ fakultas: null, prodi: null })
      return
    }
    const allowedProdis = filtersMeta?.prodi_per_fakultas?.[val] || []
    const keepProdi = prodiParam && allowedProdis.includes(prodiParam) ? prodiParam : null
    updateParams({ fakultas: val, prodi: keepProdi })
  }

  const handleProdiChange = (val: string) => {
    if (!val) {
      updateParams({ prodi: null })
      return
    }
    if (val.includes(':::')) {
      const [chosenFak, chosenProdi] = val.split(':::')
      updateParams({ fakultas: chosenFak || null, prodi: chosenProdi || null })
      return
    }
    updateParams({ prodi: val })
  }

  const isTendikEmptyState =
    kategoriParam === 'tendik' &&
    !loading &&
    employees.length === 0 &&
    !hasActiveFilters &&
    (summary?.per_kategori.tendik ?? 0) === 0

  const prodiSelectValue = fakultasParam
    ? prodiParam
    : prodiParam
    ? (() => {
        const matchedFak = Object.entries(filtersMeta?.prodi_per_fakultas || {}).find(([, list]) =>
          list.includes(prodiParam)
        )?.[0]
        return matchedFak ? `${matchedFak}:::${prodiParam}` : prodiParam
      })()
    : ''

  return (
    <div className="space-y-6">
      {/* Header */}
      <PageHeader
        periodLabel="SimPeg UPITRA"
        periodTone="blue"
        title="Master Data Pegawai"
        subtitle="Kelola data dosen tetap, dosen tidak tetap, dan tenaga kependidikan beserta verifikasi status & email kampus."
        actions={
          <>
            <a
              href={employeesApi.getTemplateUrl()}
              download="template_tendik.xlsx"
              className="min-h-[40px] inline-flex items-center gap-2 px-3.5 py-2 rounded-xl bg-surface hover:bg-slate-50 border border-line text-xs font-semibold text-ink transition-colors"
            >
              <FileDown className="w-4 h-4 text-brand-blue" strokeWidth={1.5} />
              <span>Template Tendik</span>
            </a>

            <button
              type="button"
              onClick={() => setImportModalOpen(true)}
              className="min-h-[40px] inline-flex items-center gap-2 px-3.5 py-2 rounded-xl bg-surface hover:bg-blue-50 border border-line hover:border-blue-200 text-xs font-semibold text-brand-blue transition-colors cursor-pointer"
            >
              <FileSpreadsheet className="w-4 h-4" strokeWidth={1.5} />
              <span>Import Excel/CSV</span>
            </button>

            <button
              type="button"
              onClick={() => setEmailModalOpen(true)}
              className="min-h-[40px] inline-flex items-center gap-2 px-3.5 py-2 rounded-xl bg-surface hover:bg-emerald-50 border border-line hover:border-emerald-200 text-xs font-semibold text-emerald-700 transition-colors cursor-pointer"
            >
              <Mail className="w-4 h-4" strokeWidth={1.5} />
              <span>Import Email</span>
            </button>

            <button
              type="button"
              onClick={() =>
                setEditModal({
                  open: true,
                  mode: 'create',
                  employee: null,
                })
              }
              className="min-h-[40px] inline-flex items-center gap-2 px-4 py-2 rounded-xl bg-brand-blue hover:bg-brand-blue-hover text-white text-xs font-semibold shadow-card transition-colors cursor-pointer"
            >
              <Plus className="w-4 h-4" strokeWidth={1.5} />
              <span>Tambah Pegawai</span>
            </button>
          </>
        }
      />

      {toast && (
        <div className="p-3.5 rounded-xl bg-emerald-50 border border-emerald-200 text-emerald-800 text-xs font-semibold flex items-center gap-2 shadow-card">
          <CheckCircle2 className="w-4 h-4 text-emerald-600 shrink-0" />
          <span>{toast}</span>
        </div>
      )}

      {/* KPI Stat Cards */}
      <div className="grid grid-cols-1 sm:grid-cols-2 xl:grid-cols-4 gap-4">
        <StatCard
          highlighted
          label="Total Pegawai"
          value={summary?.total ?? '—'}
          unit="orang"
          icon={Users}
          iconTone="blue"
          footerText={`${summary?.per_kategori.dosen_tetap ?? 0} tetap · ${summary?.per_kategori.dosen_tidak_tetap ?? 0} DTT · ${summary?.per_kategori.tendik ?? 0} tendik`}
        />
        <StatCard
          label="Pegawai Aktif"
          value={summary?.aktif ?? '—'}
          unit="orang"
          badge={
            summary
              ? {
                  text: `${summary.non_aktif} nonaktif`,
                  tone: summary.non_aktif > 0 ? 'slate' : 'emerald',
                }
              : undefined
          }
          icon={CheckCircle2}
          iconTone="emerald"
          footerText={`${summary?.dosen_aktif ?? 0} dosen aktif · ${summary?.tendik_aktif ?? 0} tendik aktif`}
        />
        <StatCard
          label="Perlu Tinjauan"
          value={summary?.perlu_tinjauan ?? '—'}
          unit="record"
          badge={
            summary && summary.perlu_tinjauan > 0
              ? { text: 'Cek Manual', tone: 'amber' }
              : { text: 'Bersih', tone: 'emerald' }
          }
          icon={ShieldAlert}
          iconTone="amber"
          footerText="Klik untuk filter perlu tinjauan"
          footerTo="/admin/pegawai?perlu_tinjauan=true"
        />
        <StatCard
          label="Pinjam NIDN"
          value={summary?.nidn_pinjam ?? '—'}
          unit="dosen"
          icon={IdCard}
          iconTone="indigo"
          footerText="Sementara kategori DTT"
          footerTo="/admin/pegawai?nidn_pinjam=true"
        />
      </div>

      {/* Category Tabs */}
      <div className="flex flex-wrap items-center gap-2 border-b border-line pb-3">
        {(
          [
            { key: '', label: 'Semua', count: summary?.total },
            { key: 'dosen_tetap', label: 'Dosen Tetap', count: summary?.per_kategori.dosen_tetap },
            {
              key: 'dosen_tidak_tetap',
              label: 'Dosen Tidak Tetap',
              count: summary?.per_kategori.dosen_tidak_tetap,
            },
            { key: 'tendik', label: 'Tendik', count: summary?.per_kategori.tendik },
          ] as Array<{ key: TabKey; label: string; count?: number }>
        ).map((tab) => {
          const active = kategoriParam === tab.key
          return (
            <button
              key={tab.key || 'all'}
              type="button"
              onClick={() => updateParams({ kategori: tab.key || null })}
              className={`min-h-[40px] inline-flex items-center gap-2 px-4 py-2 rounded-xl text-xs font-semibold transition-all cursor-pointer border ${
                active
                  ? 'bg-brand-blue text-white border-brand-blue shadow-card'
                  : 'bg-surface text-ink-secondary border-line hover:text-ink hover:bg-slate-50'
              }`}
            >
              <span>{tab.label}</span>
              {tab.count !== undefined && (
                <span
                  className={`px-2 py-0.5 rounded-full text-[11px] tabular-nums ${
                    active ? 'bg-white/20 text-white' : 'bg-slate-100 text-ink-secondary'
                  }`}
                >
                  {tab.count}
                </span>
              )}
            </button>
          )
        })}
      </div>

      {/* Filter Bar */}
      <Card padding="md" className="space-y-3">
        <div className="flex items-center justify-between gap-3 flex-wrap">
          <div className="flex items-center gap-2 text-xs font-bold text-ink">
            <Filter className="w-4 h-4 text-brand-blue" />
            <span>Filter &amp; Pencarian Pegawai</span>
          </div>
          <div className="flex items-center gap-2">
            {hasActiveFilters && (
              <button
                type="button"
                onClick={resetAllFilters}
                className="inline-flex items-center gap-1.5 text-xs font-semibold text-rose-600 hover:text-rose-700 px-2.5 py-1 rounded-lg hover:bg-rose-50 transition-colors cursor-pointer"
              >
                <RotateCcw className="w-3.5 h-3.5" />
                <span>Reset Filter</span>
              </button>
            )}
            <button
              type="button"
              onClick={() => {
                loadList()
                loadMetadata()
              }}
              className="inline-flex items-center gap-1.5 text-xs font-semibold text-ink-secondary hover:text-brand-blue px-2.5 py-1 rounded-lg hover:bg-slate-50 transition-colors cursor-pointer"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${loading ? 'animate-spin' : ''}`} />
              <span>Muat Ulang</span>
            </button>
          </div>
        </div>

        <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-3">
          {/* Search */}
          <div className="relative">
            <Search className="w-4 h-4 text-ink-muted absolute left-3 top-1/2 -translate-y-1/2" />
            <input
              type="text"
              value={searchDraft}
              onChange={(e) => setSearchDraft(e.target.value)}
              placeholder="Cari nama, NIDN, prodi, unit..."
              className="w-full pl-9 pr-3 py-2 rounded-xl border border-line bg-subtle/50 text-xs text-ink focus:outline-none focus:bg-surface focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
            />
          </div>

          {/* Fakultas */}
          <select
            value={fakultasParam}
            onChange={(e) => handleFakultasChange(e.target.value)}
            aria-label="Filter Fakultas"
            className="w-full px-3 py-2 rounded-xl border border-line bg-subtle/50 text-xs text-ink focus:outline-none focus:bg-surface focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
          >
            <option value="">Semua Fakultas</option>
            {(filtersMeta?.fakultas || []).map((f) => (
              <option key={f} value={f}>
                {f}
              </option>
            ))}
          </select>

          {/* Prodi dinamis grouped by fakultas */}
          <select
            value={prodiSelectValue}
            onChange={(e) => handleProdiChange(e.target.value)}
            aria-label="Filter Program Studi"
            className="w-full px-3 py-2 rounded-xl border border-line bg-subtle/50 text-xs text-ink focus:outline-none focus:bg-surface focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
          >
            <option value="">
              {fakultasParam ? `Semua Prodi (${fakultasParam})` : 'Semua Program Studi'}
            </option>
            {fakultasParam
              ? (filtersMeta?.prodi_per_fakultas?.[fakultasParam] || []).map((p) => (
                  <option key={p} value={p}>
                    {p}
                  </option>
                ))
              : Object.entries(filtersMeta?.prodi_per_fakultas || {}).map(([fakName, prodis]) => (
                  <optgroup key={fakName} label={fakName}>
                    {prodis.map((p) => (
                      <option key={`${fakName}:::${p}`} value={`${fakName}:::${p}`}>
                        {p}
                      </option>
                    ))}
                  </optgroup>
                ))}
          </select>

          {/* Unit Kerja (untuk Tendik) */}
          <select
            value={unitKerjaParam}
            onChange={(e) => updateParams({ unit_kerja: e.target.value || null })}
            aria-label="Filter Unit Kerja"
            className="w-full px-3 py-2 rounded-xl border border-line bg-subtle/50 text-xs text-ink focus:outline-none focus:bg-surface focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
          >
            <option value="">Semua Unit Kerja (Tendik)</option>
            {(filtersMeta?.unit_kerja || []).map((u) => (
              <option key={u} value={u}>
                {u}
              </option>
            ))}
          </select>

          {/* Jabatan Fungsional */}
          <select
            value={jabFungParam}
            onChange={(e) => updateParams({ jabatan_fungsional: e.target.value || null })}
            aria-label="Filter Jabatan Fungsional"
            className="w-full px-3 py-2 rounded-xl border border-line bg-subtle/50 text-xs text-ink focus:outline-none focus:bg-surface focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
          >
            <option value="">Semua Jabatan Fungsional</option>
            {(filtersMeta?.jabatan_fungsional || ['Belum ada']).map((jf) => {
              const val = jf.toLowerCase() === 'belum ada' ? 'kosong' : jf
              return (
                <option key={jf} value={val}>
                  {jf}
                </option>
              )
            })}
          </select>

          {/* Status Aktif */}
          <select
            value={isActiveParam}
            onChange={(e) => updateParams({ is_active: e.target.value || null })}
            aria-label="Filter Status Aktif"
            className="w-full px-3 py-2 rounded-xl border border-line bg-subtle/50 text-xs text-ink focus:outline-none focus:bg-surface focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
          >
            <option value="">Semua Status Aktif</option>
            <option value="true">Aktif Saja</option>
            <option value="false">Nonaktif Saja</option>
          </select>

          {/* Status Email */}
          <select
            value={hasEmailParam}
            onChange={(e) => updateParams({ has_email: e.target.value || null })}
            aria-label="Filter Email"
            className="w-full px-3 py-2 rounded-xl border border-line bg-subtle/50 text-xs text-ink focus:outline-none focus:bg-surface focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
          >
            <option value="">Semua Status Email</option>
            <option value="true">Email Sudah Ada</option>
            <option value="false">Email Belum Ada</option>
          </select>

          {/* Quick checkbox toggles */}
          <div className="flex items-center gap-3 px-3 py-2 rounded-xl border border-line bg-subtle/50">
            <label className="inline-flex items-center gap-2 text-xs font-medium text-ink cursor-pointer select-none">
              <input
                type="checkbox"
                checked={perluTinjauanParam === 'true'}
                onChange={(e) =>
                  updateParams({ perlu_tinjauan: e.target.checked ? 'true' : null })
                }
                className="rounded border-slate-300 text-amber-500 focus:ring-amber-500"
              />
              <span>Perlu tinjauan</span>
            </label>
            <label className="inline-flex items-center gap-2 text-xs font-medium text-ink cursor-pointer select-none">
              <input
                type="checkbox"
                checked={nidnPinjamParam === 'true'}
                onChange={(e) => updateParams({ nidn_pinjam: e.target.checked ? 'true' : null })}
                className="rounded border-slate-300 text-indigo-600 focus:ring-indigo-500"
              />
              <span>Pinjam NIDN</span>
            </label>
          </div>
        </div>
      </Card>

      {/* Error State */}
      {error && (
        <div className="p-4 rounded-2xl bg-rose-50 border border-rose-200 flex items-center justify-between gap-4">
          <div className="flex items-center gap-3 text-xs text-rose-800">
            <AlertTriangle className="w-5 h-5 text-rose-600 shrink-0" />
            <span>{error}</span>
          </div>
          <button
            type="button"
            onClick={loadList}
            className="px-3 py-1.5 rounded-xl bg-surface border border-rose-200 text-xs font-semibold text-rose-700 hover:bg-rose-100 cursor-pointer shrink-0"
          >
            Coba Lagi
          </button>
        </div>
      )}

      {/* Tendik Empty State vs Data Table */}
      {isTendikEmptyState ? (
        <Card padding="lg" className="text-center py-12 space-y-4">
          <div className="w-12 h-12 rounded-2xl bg-blue-50 border border-blue-100 text-brand-blue flex items-center justify-center mx-auto">
            <Users className="w-6 h-6" strokeWidth={1.5} />
          </div>
          <div className="max-w-md mx-auto space-y-1.5">
            <h3 className="text-base font-bold text-ink">
              Belum ada data tendik. Unduh template &amp; import.
            </h3>
            <p className="text-xs text-ink-secondary">
              Silakan unduh berkas template Excel tendik terbaru, isi data pada sheet{' '}
              <span className="font-mono font-semibold">Data Tendik</span>, lalu unggah melalui tombol Import Excel.
            </p>
          </div>
          <div className="flex flex-wrap items-center justify-center gap-3 pt-2">
            <a
              href={employeesApi.getTemplateUrl()}
              download="template_tendik.xlsx"
              className="min-h-[40px] inline-flex items-center gap-2 px-4 py-2 rounded-xl border border-line bg-surface hover:bg-slate-50 text-xs font-semibold text-brand-blue"
            >
              <FileDown className="w-4 h-4" />
              <span>Unduh Template Tendik</span>
            </a>
            <button
              type="button"
              onClick={() => setImportModalOpen(true)}
              className="min-h-[40px] inline-flex items-center gap-2 px-4 py-2 rounded-xl bg-brand-blue hover:bg-brand-blue-hover text-white text-xs font-semibold cursor-pointer"
            >
              <FileSpreadsheet className="w-4 h-4" />
              <span>Import Excel / CSV</span>
            </button>
          </div>
        </Card>
      ) : (
        <Card padding="none" className="overflow-hidden">
          <div className="overflow-x-auto">
            <table className="w-full text-left border-collapse text-xs">
              <thead className="bg-subtle/80 border-b border-line text-[11px] font-semibold uppercase tracking-wider text-ink-secondary">
                <tr>
                  <th className="py-3.5 px-4">
                    <button
                      type="button"
                      onClick={() => handleSort('nama_lengkap')}
                      className="inline-flex items-center gap-1.5 hover:text-ink cursor-pointer uppercase"
                    >
                      <span>Nama &amp; NIDN/ID</span>
                      {renderSortIcon('nama_lengkap')}
                    </button>
                  </th>
                  <th className="py-3.5 px-3">
                    <button
                      type="button"
                      onClick={() => handleSort('kategori')}
                      className="inline-flex items-center gap-1.5 hover:text-ink cursor-pointer uppercase"
                    >
                      <span>Kategori</span>
                      {renderSortIcon('kategori')}
                    </button>
                  </th>
                  <th className="py-3.5 px-3">
                    <button
                      type="button"
                      onClick={() =>
                        handleSort(kategoriParam === 'tendik' ? 'unit_kerja' : 'fakultas')
                      }
                      className="inline-flex items-center gap-1.5 hover:text-ink cursor-pointer uppercase"
                    >
                      <span>Unit / Fakultas &amp; Prodi</span>
                      {renderSortIcon(kategoriParam === 'tendik' ? 'unit_kerja' : 'fakultas')}
                    </button>
                  </th>
                  <th className="py-3.5 px-3">
                    <button
                      type="button"
                      onClick={() => handleSort('jabatan_fungsional')}
                      className="inline-flex items-center gap-1.5 hover:text-ink cursor-pointer uppercase"
                    >
                      <span>Jabatan</span>
                      {renderSortIcon('jabatan_fungsional')}
                    </button>
                  </th>
                  <th className="py-3.5 px-3">Email</th>
                  <th className="py-3.5 px-3">
                    <button
                      type="button"
                      onClick={() => handleSort('is_active')}
                      className="inline-flex items-center gap-1.5 hover:text-ink cursor-pointer uppercase"
                    >
                      <span>Status</span>
                      {renderSortIcon('is_active')}
                    </button>
                  </th>
                  <th className="py-3.5 px-4 text-right">Aksi</th>
                </tr>
              </thead>

              <tbody className="divide-y divide-slate-100">
                {loading ? (
                  Array.from({ length: 8 }).map((_, idx) => (
                    <tr key={idx} className="animate-pulse">
                      <td className="py-3.5 px-4">
                        <div className="h-3.5 bg-slate-200 rounded w-44 mb-1.5" />
                        <div className="h-2.5 bg-slate-100 rounded w-24" />
                      </td>
                      <td className="py-3.5 px-3">
                        <div className="h-5 bg-slate-100 rounded-full w-24" />
                      </td>
                      <td className="py-3.5 px-3">
                        <div className="h-3 bg-slate-200 rounded w-36 mb-1" />
                        <div className="h-2.5 bg-slate-100 rounded w-28" />
                      </td>
                      <td className="py-3.5 px-3">
                        <div className="h-3 bg-slate-100 rounded w-24" />
                      </td>
                      <td className="py-3.5 px-3">
                        <div className="h-5 bg-slate-100 rounded-full w-28" />
                      </td>
                      <td className="py-3.5 px-3">
                        <div className="h-5 bg-slate-100 rounded-full w-20" />
                      </td>
                      <td className="py-3.5 px-4 text-right">
                        <div className="h-7 bg-slate-100 rounded-lg w-20 ml-auto" />
                      </td>
                    </tr>
                  ))
                ) : employees.length === 0 ? (
                  <tr>
                    <td colSpan={7} className="py-12 px-4 text-center text-ink-muted">
                      Tidak ada data pegawai yang cocok dengan filter yang dipilih.
                    </td>
                  </tr>
                ) : (
                  employees.map((emp) => (
                    <tr
                      key={emp.id}
                      onClick={() => setEditModal({ open: true, mode: 'edit', employee: emp })}
                      className="hover:bg-blue-50/35 transition-colors cursor-pointer group"
                    >
                      <td className="py-3 px-4">
                        <div className="font-bold text-ink group-hover:text-brand-blue transition-colors">
                          {emp.nama_lengkap}
                        </div>
                        <div className="text-[11px] text-ink-muted font-mono mt-0.5">
                          {emp.nidn || 'Tanpa NIDN/ID'}
                        </div>
                      </td>

                      <td className="py-3 px-3">
                        <div className="flex flex-wrap items-center gap-1">
                          <Badge
                            tone={
                              emp.kategori === 'dosen_tetap'
                                ? 'blue'
                                : emp.kategori === 'tendik'
                                ? 'emerald'
                                : 'amber'
                            }
                          >
                            {KATEGORI_LABEL[emp.kategori] || emp.kategori}
                          </Badge>
                          {emp.nidn_pinjam && <Badge tone="indigo">Pinjam NIDN</Badge>}
                        </div>
                      </td>

                      <td className="py-3 px-3">
                        <div className="font-medium text-ink">
                          {emp.unit_kerja || emp.fakultas || '-'}
                        </div>
                        <div className="text-[11px] text-ink-secondary">
                          {emp.prodi || (emp.unit_kerja && emp.fakultas ? emp.fakultas : '')}
                        </div>
                      </td>

                      <td className="py-3 px-3">
                        <div className="text-ink font-medium">
                          {emp.jabatan_fungsional || (
                            <span className="text-ink-muted italic">Belum ada</span>
                          )}
                        </div>
                        {emp.jabatan_struktural && (
                          <div className="text-[11px] text-ink-secondary truncate max-w-[180px]">
                            {emp.jabatan_struktural}
                          </div>
                        )}
                      </td>

                      <td className="py-3 px-3">
                        {emp.email ? (
                          <span className="text-ink font-mono text-[11px]">{emp.email}</span>
                        ) : (
                          <Badge tone="slate">Email belum ada</Badge>
                        )}
                      </td>

                      <td className="py-3 px-3">
                        <div className="flex flex-col items-start gap-1">
                          <Badge tone={emp.is_active ? 'emerald' : 'rose'} dot>
                            {emp.is_active ? 'Aktif' : 'Nonaktif'}
                          </Badge>
                          {emp.perlu_tinjauan && (
                            <Badge tone="amber" title={emp.catatan_status || 'Perlu tinjauan admin'}>
                              Perlu tinjauan
                            </Badge>
                          )}
                          {emp.catatan_status && (
                            <span
                              title={emp.catatan_status}
                              className="text-[10px] text-ink-muted truncate max-w-[180px]"
                            >
                              {emp.catatan_status}
                            </span>
                          )}
                        </div>
                      </td>

                      <td className="py-3 px-4 text-right">
                        <div
                          className="inline-flex items-center justify-end gap-1.5"
                          onClick={(e) => e.stopPropagation()}
                        >
                          <button
                            type="button"
                            onClick={(e) => handleOpenToggleConfirm(e, emp)}
                            title={emp.is_active ? 'Nonaktifkan pegawai' : 'Aktifkan pegawai'}
                            className={`px-2.5 py-1.5 rounded-lg border text-[11px] font-semibold inline-flex items-center gap-1 transition-colors cursor-pointer ${
                              emp.is_active
                                ? 'border-rose-200 bg-rose-50/70 text-rose-700 hover:bg-rose-100'
                                : 'border-emerald-200 bg-emerald-50/70 text-emerald-700 hover:bg-emerald-100'
                            }`}
                          >
                            <Power className="w-3.5 h-3.5" />
                            <span className="hidden sm:inline">
                              {emp.is_active ? 'Nonaktifkan' : 'Aktifkan'}
                            </span>
                          </button>
                          <button
                            type="button"
                            onClick={() => setEditModal({ open: true, mode: 'edit', employee: emp })}
                            aria-label={`Edit ${emp.nama_lengkap}`}
                            className="p-1.5 rounded-lg border border-line bg-surface hover:bg-blue-50 text-ink-secondary hover:text-brand-blue transition-colors cursor-pointer"
                          >
                            <Edit3 className="w-3.5 h-3.5" />
                          </button>
                        </div>
                      </td>
                    </tr>
                  ))
                )}
              </tbody>
            </table>
          </div>

          {/* Pagination Footer */}
          <div className="px-4 py-3 border-t border-line bg-subtle/40 flex flex-col sm:flex-row sm:items-center justify-between gap-3 text-xs text-ink-secondary">
            <div>
              Menampilkan <span className="font-bold text-ink">{employees.length}</span> dari{' '}
              <span className="font-bold text-ink">{total}</span> pegawai · Halaman{' '}
              <span className="font-bold text-ink">{pageParam}</span> / {totalPages}
            </div>
            <div className="flex items-center gap-2">
              <button
                type="button"
                disabled={pageParam <= 1 || loading}
                onClick={() => updateParams({ page: String(pageParam - 1) }, false)}
                className="min-h-[34px] px-3 py-1 rounded-xl border border-line bg-surface hover:bg-slate-50 disabled:opacity-40 inline-flex items-center gap-1 font-semibold cursor-pointer"
              >
                <ChevronLeft className="w-4 h-4" />
                <span>Sebelumnya</span>
              </button>
              <button
                type="button"
                disabled={pageParam >= totalPages || loading}
                onClick={() => updateParams({ page: String(pageParam + 1) }, false)}
                className="min-h-[34px] px-3 py-1 rounded-xl border border-line bg-surface hover:bg-slate-50 disabled:opacity-40 inline-flex items-center gap-1 font-semibold cursor-pointer"
              >
                <span>Berikutnya</span>
                <ChevronRight className="w-4 h-4" />
              </button>
            </div>
          </div>
        </Card>
      )}

      {/* Confirmation dialog for active toggle */}
      {toggleTarget && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-slate-900/50 backdrop-blur-sm">
          <form
            onSubmit={handleConfirmToggle}
            className="bg-surface rounded-2xl max-w-md w-full shadow-2xl border border-line overflow-hidden"
          >
            <div className="px-5 py-4 border-b border-line flex items-center justify-between bg-subtle/60">
              <h3 className="text-sm font-bold text-ink">
                Konfirmasi Ubah Status Pegawai
              </h3>
              <button
                type="button"
                onClick={() => setToggleTarget(null)}
                className="p-1.5 rounded-lg hover:bg-slate-100 text-ink-secondary cursor-pointer"
              >
                <X className="w-4 h-4" />
              </button>
            </div>
            <div className="p-5 space-y-4 text-xs">
              <p className="text-ink-secondary leading-relaxed">
                Anda akan mengubah status aktif untuk{' '}
                <span className="font-bold text-ink">{toggleTarget.nama_lengkap}</span> menjadi{' '}
                <span
                  className={`font-bold ${
                    toggleTarget.is_active ? 'text-rose-600' : 'text-emerald-600'
                  }`}
                >
                  {toggleTarget.is_active ? 'NONAKTIF' : 'AKTIF'}
                </span>
                .
              </p>
              {toggleError && (
                <div className="p-3 rounded-xl bg-rose-50 border border-rose-200 text-rose-700 font-medium">
                  {toggleError}
                </div>
              )}
              <div>
                <label className="block font-semibold text-ink mb-1.5">
                  Alasan Perubahan <span className="text-rose-500">*</span>
                </label>
                <input
                  type="text"
                  value={toggleReason}
                  onChange={(e) => setToggleReason(e.target.value)}
                  required
                  className="w-full px-3.5 py-2 rounded-xl border border-line bg-surface text-xs text-ink focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue"
                />
              </div>
            </div>
            <div className="px-5 py-3.5 border-t border-line flex items-center justify-end gap-2">
              <button
                type="button"
                onClick={() => setToggleTarget(null)}
                className="min-h-[38px] px-4 py-1.5 rounded-xl border border-line text-xs font-semibold text-ink-secondary hover:bg-slate-50 cursor-pointer"
              >
                Batal
              </button>
              <button
                type="submit"
                disabled={toggling}
                className={`min-h-[38px] px-4 py-1.5 rounded-xl text-xs font-semibold text-white inline-flex items-center gap-1.5 cursor-pointer disabled:opacity-50 ${
                  toggleTarget.is_active
                    ? 'bg-rose-600 hover:bg-rose-700'
                    : 'bg-emerald-600 hover:bg-emerald-700'
                }`}
              >
                {toggling && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
                <span>Ya, {toggleTarget.is_active ? 'Nonaktifkan' : 'Aktifkan'}</span>
              </button>
            </div>
          </form>
        </div>
      )}

      {/* Edit / Create Modal */}
      {editModal.open && (
        <EmployeeEditModal
          mode={editModal.mode}
          employee={editModal.employee}
          filters={filtersMeta}
          defaultKategori={kategoriParam || 'tendik'}
          onClose={() => setEditModal({ open: false, mode: 'edit', employee: null })}
          onSaved={(_, msg) => {
            setEditModal({ open: false, mode: 'edit', employee: null })
            loadList()
            loadMetadata()
            showToast(msg)
          }}
        />
      )}

      {/* Excel Import Modal */}
      {importModalOpen && (
        <EmployeeImportModal
          onClose={() => setImportModalOpen(false)}
          onImported={() => {
            loadList()
            loadMetadata()
            showToast('Import data pegawai selesai.')
          }}
        />
      )}

      {/* Bulk Email Import Modal */}
      {emailModalOpen && (
        <EmailImportModal
          onClose={() => setEmailModalOpen(false)}
          onImported={() => {
            loadList()
            loadMetadata()
            showToast('Pembaruan email massal selesai diproses.')
          }}
        />
      )}
    </div>
  )
}
