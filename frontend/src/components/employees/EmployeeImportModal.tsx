import React, { useEffect, useState } from 'react'
import {
  AlertTriangle,
  CheckCircle2,
  FileDown,
  FileSpreadsheet,
  Loader2,
  Upload,
  X,
} from 'lucide-react'
import { Badge } from '../ui'
import { employeesApi } from '../../services/employeesApi'
import {
  EmployeeImportConfirmResponse,
  EmployeeImportPreviewResponse,
} from '../../types/employees'

interface EmployeeImportModalProps {
  onClose: () => void
  onImported: () => void
}

export function EmployeeImportModal({ onClose, onImported }: EmployeeImportModalProps) {
  const [selectedFile, setSelectedFile] = useState<File | null>(null)
  const [loadingPreview, setLoadingPreview] = useState(false)
  const [confirming, setConfirming] = useState(false)
  const [error, setError] = useState('')
  const [previewData, setPreviewData] = useState<EmployeeImportPreviewResponse | null>(null)
  const [reportData, setReportData] = useState<EmployeeImportConfirmResponse | null>(null)

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [onClose])

  const handleFileChange = async (file: File | null) => {
    setSelectedFile(file)
    setPreviewData(null)
    setReportData(null)
    setError('')
    if (!file) return

    try {
      setLoadingPreview(true)
      const res = await employeesApi.previewImport(file)
      setPreviewData(res)
    } catch (err: any) {
      setError(err.message || 'Gagal memproses pratinjau berkas.')
    } finally {
      setLoadingPreview(false)
    }
  }

  const handleConfirmImport = async () => {
    if (!selectedFile) return
    setError('')
    try {
      setConfirming(true)
      const res = await employeesApi.confirmImport(selectedFile)
      setReportData(res)
      onImported()
    } catch (err: any) {
      setError(err.message || 'Gagal menyimpan data import ke database.')
    } finally {
      setConfirming(false)
    }
  }

  const summary = previewData?.preview.summary
  const canConfirm =
    !!previewData &&
    !confirming &&
    !reportData &&
    (summary?.will_insert || 0) + (summary?.will_update || 0) + (summary?.will_merge || 0) > 0

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-slate-900/50 backdrop-blur-sm">
      <div className="bg-surface rounded-2xl max-w-4xl w-full max-h-[92vh] shadow-2xl border border-line flex flex-col overflow-hidden">
        {/* Header */}
        <div className="px-6 py-4 border-b border-line flex items-center justify-between gap-3 bg-subtle/60 shrink-0">
          <div className="flex items-center gap-3">
            <div className="w-9 h-9 rounded-xl bg-accent-soft border border-accent/20 text-accent-text flex items-center justify-center shrink-0">
              <FileSpreadsheet className="w-5 h-5" />
            </div>
            <div>
              <h2 className="text-base font-bold text-ink">Import Pegawai (Excel / CSV)</h2>
              <p className="text-xs text-ink-secondary">
                Pilih file &rarr; Pratinjau validasi per baris &rarr; Konfirmasi simpan
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Tutup modal"
            className="w-9 h-9 rounded-xl flex items-center justify-center text-ink-secondary hover:bg-frame-bg cursor-pointer"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Body */}
        <div className="flex-1 overflow-y-auto p-6 space-y-5">
          {/* File upload + download template */}
          <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3 p-4 rounded-2xl border border-dashed border-accent/30 bg-accent-soft/40">
            <div className="flex-1 min-w-0">
              <label className="block text-xs font-bold text-ink mb-1">
                Pilih File Pegawai (.xlsx atau .csv)
              </label>
              <input
                type="file"
                accept=".xlsx,.csv"
                onChange={(e) => handleFileChange(e.target.files?.[0] || null)}
                className="block w-full text-xs text-ink-secondary file:mr-3 file:py-2 file:px-4 file:rounded-xl file:border-0 file:text-xs file:font-semibold file:bg-accent file:text-white hover:file:bg-accent-hover file:cursor-pointer"
              />
              <p className="text-[11px] text-ink-muted mt-1.5">
                Isi data di sheet <span className="font-mono font-semibold">Data Tendik</span> (baris ke-2 dst). Sheet <span className="font-mono">Contoh</span> diabaikan &amp; baris contoh lama ditolak otomatis.
              </p>
            </div>

            <a
              href={employeesApi.getTemplateUrl()}
              download="template_tendik.xlsx"
              className="min-h-[40px] shrink-0 inline-flex items-center gap-2 px-4 py-2 rounded-xl bg-surface hover:bg-frame-bg border border-line text-xs font-semibold text-accent-text shadow-card transition-colors"
            >
              <FileDown className="w-4 h-4" />
              <span>Unduh Template Tendik</span>
            </a>
          </div>

          {error && (
            <div className="p-3.5 rounded-xl bg-rose-50 border border-rose-200 text-rose-700 text-xs font-medium flex items-start gap-2.5">
              <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
              <span>{error}</span>
            </div>
          )}

          {loadingPreview && (
            <div className="py-10 text-center space-y-2">
              <Loader2 className="w-7 h-7 animate-spin text-accent-text mx-auto" />
              <p className="text-xs font-medium text-ink-secondary">
                Memvalidasi dan menganalisis berkas...
              </p>
            </div>
          )}

          {/* Step 2: Preview table */}
          {previewData && !reportData && (
            <div className="space-y-4">
              <div className="grid grid-cols-2 sm:grid-cols-6 gap-2.5">
                <div className="p-3 rounded-xl border border-line bg-subtle">
                  <div className="text-[11px] text-ink-secondary">Dibaca</div>
                  <div className="text-lg font-extrabold text-ink tabular-nums">
                    {summary?.total_read ?? 0}
                  </div>
                </div>
                <div className="p-3 rounded-xl border border-accent/30 bg-accent-soft/50">
                  <div className="text-[11px] text-accent-text">Tambah Baru</div>
                  <div className="text-lg font-extrabold text-accent-text tabular-nums">
                    {summary?.will_insert ?? 0}
                  </div>
                </div>
                <div className="p-3 rounded-xl border border-indigo-200 bg-indigo-50/50">
                  <div className="text-[11px] text-indigo-700">Perbarui</div>
                  <div className="text-lg font-extrabold text-indigo-700 tabular-nums">
                    {summary?.will_update ?? 0}
                  </div>
                </div>
                <div className="p-3 rounded-xl border border-emerald-200 bg-emerald-50/50">
                  <div className="text-[11px] text-emerald-700">Gabung DB</div>
                  <div className="text-lg font-extrabold text-emerald-700 tabular-nums">
                    {summary?.will_merge ?? 0}
                  </div>
                </div>
                <div className="p-3 rounded-xl border border-amber-200 bg-amber-50/50">
                  <div className="text-[11px] text-amber-800">Peringatan</div>
                  <div className="text-lg font-extrabold text-amber-700 tabular-nums">
                    {summary?.warning_count ?? 0}
                  </div>
                </div>
                <div className="p-3 rounded-xl border border-rose-200 bg-rose-50/50">
                  <div className="text-[11px] text-rose-700">Ditolak / Error</div>
                  <div className="text-lg font-extrabold text-rose-700 tabular-nums">
                    {summary?.error_count ?? 0}
                  </div>
                </div>
              </div>

              {previewData.preview.rows.length === 0 ? (
                <div className="p-6 rounded-xl border border-line bg-subtle text-center text-xs text-ink-secondary">
                  Tidak ada baris data pegawai yang ditemukan di file ini. Pastikan data diisi pada sheet pertama (<span className="font-mono">Data Tendik</span>) mulai baris ke-2.
                </div>
              ) : (
                <div className="border border-line rounded-xl overflow-x-auto max-h-[340px]">
                  <table className="w-full text-left border-collapse text-xs">
                    <thead className="bg-subtle border-b border-line sticky top-0 z-10 text-[11px] uppercase tracking-wider text-ink-secondary">
                      <tr>
                        <th className="py-2.5 px-3">Baris</th>
                        <th className="py-2.5 px-3">Nama &amp; Email</th>
                        <th className="py-2.5 px-3">Kategori / Unit</th>
                        <th className="py-2.5 px-3">Aksi</th>
                        <th className="py-2.5 px-3">Validasi / Peringatan</th>
                      </tr>
                    </thead>
                    <tbody className="divide-y divide-line">
                      {previewData.preview.rows.map((r, i) => (
                        <tr key={i} className={r.action === 'error' ? 'bg-rose-50/40' : ''}>
                          <td className="py-2.5 px-3 font-mono text-ink-muted">#{r.row_no}</td>
                          <td className="py-2.5 px-3">
                            <div className="font-bold text-ink">{r.nama_lengkap || '-'}</div>
                            <div className="text-[11px] text-ink-secondary">
                              {r.email || <span className="italic text-ink-muted">Email belum ada</span>}
                              {r.nidn ? ` · ${r.nidn}` : ''}
                            </div>
                          </td>
                          <td className="py-2.5 px-3">
                            <div className="font-medium text-ink">{r.kategori}</div>
                            <div className="text-[11px] text-ink-secondary">
                              {r.unit_kerja || r.fakultas || '-'}
                              {r.prodi ? ` · ${r.prodi}` : ''}
                            </div>
                          </td>
                          <td className="py-2.5 px-3">
                            <Badge
                              tone={
                                r.action === 'error'
                                  ? 'rose'
                                  : r.action === 'merge_db'
                                  ? 'emerald'
                                  : r.action === 'update'
                                  ? 'indigo'
                                  : 'blue'
                              }
                            >
                              {r.action === 'insert'
                                ? 'Tambah'
                                : r.action === 'update'
                                ? 'Update'
                                : r.action === 'merge_db'
                                ? 'Gabung DB'
                                : 'Ditolak'}
                            </Badge>
                          </td>
                          <td className="py-2.5 px-3 space-y-1">
                            {r.errors.map((errMsg, ei) => (
                              <div key={ei} className="text-rose-700 font-semibold">
                                • {errMsg}
                              </div>
                            ))}
                            {r.warnings.map((wMsg, wi) => (
                              <div key={wi} className="text-amber-700 font-medium">
                                • {wMsg}
                              </div>
                            ))}
                            {r.errors.length === 0 && r.warnings.length === 0 && (
                              <span className="text-emerald-600 font-medium">Siap disimpan</span>
                            )}
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </div>
          )}

          {/* Step 3: Final Report */}
          {reportData && (
            <div className="space-y-4">
              <div className="p-4 rounded-xl bg-emerald-50 border border-emerald-200 flex items-start gap-3">
                <CheckCircle2 className="w-5 h-5 text-emerald-600 shrink-0 mt-0.5" />
                <div className="text-xs text-emerald-900">
                  <div className="font-bold text-sm">Import Data Selesai</div>
                  <p className="mt-0.5">
                    Berhasil menyimpan/memperbarui{' '}
                    <span className="font-bold">{reportData.report.imported}</span> pegawai
                    {reportData.report.merged_count > 0
                      ? `, ${reportData.report.merged_count} digabung lintas record`
                      : ''}
                    {reportData.report.skipped > 0
                      ? `, ${reportData.report.skipped} baris dilewati/ditolak`
                      : ''}
                    .
                  </p>
                </div>
              </div>

              {reportData.report.rejected_rows.length > 0 && (
                <div className="p-4 rounded-xl bg-rose-50 border border-rose-200 text-xs space-y-1">
                  <div className="font-bold text-rose-800">
                    Baris yang Ditolak ({reportData.report.rejected_rows.length}):
                  </div>
                  {reportData.report.rejected_rows.map((rr, idx) => (
                    <div key={idx} className="text-rose-700">
                      • {rr.reason}
                    </div>
                  ))}
                </div>
              )}

              {reportData.report.vokasi_records.length > 0 && (
                <div className="p-4 rounded-xl bg-amber-50 border border-amber-200 text-xs space-y-1">
                  <div className="font-bold text-amber-900">
                    Pegawai Fakultas Vokasi (Ditandai Perlu Tinjauan):
                  </div>
                  {reportData.report.vokasi_records.map((v, idx) => (
                    <div key={idx} className="text-amber-800">
                      • {v.nama} ({v.prodi || '-'}) — sheet {v.sheet_sumber}
                    </div>
                  ))}
                </div>
              )}
            </div>
          )}
        </div>

        {/* Footer */}
        <div className="px-6 py-4 border-t border-line bg-surface flex items-center justify-between gap-3 shrink-0">
          <div className="text-[11px] text-ink-muted">
            {previewData && !reportData
              ? `File: ${previewData.filename} (${previewData.preview.format.toUpperCase()})`
              : 'Data belum disimpan sebelum Anda menekan tombol Konfirmasi.'}
          </div>
          <div className="flex items-center gap-2.5">
            <button
              type="button"
              onClick={onClose}
              className="min-h-[40px] px-4 py-2 rounded-xl border border-line bg-surface hover:bg-frame-bg text-xs font-semibold text-ink-secondary cursor-pointer"
            >
              {reportData ? 'Tutup' : 'Batal'}
            </button>
            {!reportData && (
              <button
                type="button"
                disabled={!canConfirm}
                onClick={handleConfirmImport}
                className="min-h-[40px] inline-flex items-center gap-2 px-5 py-2 rounded-xl bg-accent hover:bg-accent-hover text-white text-xs font-semibold shadow-card disabled:opacity-50 cursor-pointer"
              >
                {confirming ? (
                  <Loader2 className="w-4 h-4 animate-spin" />
                ) : (
                  <Upload className="w-4 h-4" />
                )}
                <span>{confirming ? 'Menyimpan...' : 'Konfirmasi & Simpan Data'}</span>
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
  )
}
