import React, { useEffect, useState } from 'react'
import { AlertTriangle, CheckCircle2, Loader2, Mail, Upload, X } from 'lucide-react'
import { Badge } from '../ui'
import { employeesApi } from '../../services/employeesApi'
import { EmployeeEmailImportResponse } from '../../types/employees'

interface EmailImportModalProps {
  onClose: () => void
  onImported: () => void
}

export function EmailImportModal({ onClose, onImported }: EmailImportModalProps) {
  const [file, setFile] = useState<File | null>(null)
  const [submitting, setSubmitting] = useState(false)
  const [error, setError] = useState('')
  const [result, setResult] = useState<EmployeeEmailImportResponse | null>(null)

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [onClose])

  const handleUpload = async (e: React.FormEvent) => {
    e.preventDefault()
    if (!file) {
      setError('Pilih berkas Excel (.xlsx) atau CSV (.csv) terlebih dahulu.')
      return
    }
    setError('')
    try {
      setSubmitting(true)
      const res = await employeesApi.importEmails(file)
      setResult(res)
      if (res.report.updated_count > 0) {
        onImported()
      }
    } catch (err: any) {
      setError(err.message || 'Gagal memproses import email massal.')
    } finally {
      setSubmitting(false)
    }
  }

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-slate-900/50 backdrop-blur-sm">
      <div className="bg-surface rounded-2xl max-w-3xl w-full max-h-[90vh] shadow-2xl border border-line flex flex-col overflow-hidden">
        <div className="px-6 py-4 border-b border-line flex items-center justify-between gap-3 bg-subtle/60 shrink-0">
          <div className="flex items-center gap-3">
            <div className="w-9 h-9 rounded-xl bg-emerald-50 border border-emerald-100 text-emerald-600 flex items-center justify-center shrink-0">
              <Mail className="w-5 h-5" />
            </div>
            <div>
              <h2 className="text-base font-bold text-ink">Import Email Massal Pegawai</h2>
              <p className="text-xs text-ink-secondary">
                Unggah Excel/CSV berisi kolom <span className="font-mono">nidn</span> atau{' '}
                <span className="font-mono">nama_lengkap</span> dan <span className="font-mono">email</span>
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Tutup modal"
            className="w-9 h-9 rounded-xl flex items-center justify-center text-ink-secondary hover:bg-slate-100 cursor-pointer"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <form onSubmit={handleUpload} className="flex-1 overflow-y-auto p-6 space-y-5">
          {error && (
            <div className="p-3.5 rounded-xl bg-rose-50 border border-rose-200 text-rose-700 text-xs font-medium flex items-start gap-2.5">
              <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
              <span>{error}</span>
            </div>
          )}

          <div className="p-4 rounded-2xl border border-dashed border-emerald-200 bg-emerald-50/30">
            <label className="block text-xs font-bold text-ink mb-1.5">
              Pilih File Email (.xlsx / .csv)
            </label>
            <input
              type="file"
              accept=".xlsx,.csv"
              onChange={(e) => {
                setFile(e.target.files?.[0] || null)
                setResult(null)
                setError('')
              }}
              className="block w-full text-xs text-ink-secondary file:mr-3 file:py-2 file:px-4 file:rounded-xl file:border-0 file:text-xs file:font-semibold file:bg-emerald-600 file:text-white hover:file:bg-emerald-700 file:cursor-pointer"
            />
            <p className="text-[11px] text-ink-muted mt-1.5">
              Baris dengan nama kembar tanpa NIDN ditandai <span className="font-semibold">Ambigu</span> agar tidak salah menimpa, dan email ganda ditolak per baris.
            </p>
          </div>

          {result && (
            <div className="space-y-4">
              <div className="grid grid-cols-2 sm:grid-cols-5 gap-2.5">
                <div className="p-3 rounded-xl border border-line bg-subtle">
                  <div className="text-[11px] text-ink-secondary">Total Baris</div>
                  <div className="text-lg font-extrabold text-ink tabular-nums">
                    {result.report.total_rows}
                  </div>
                </div>
                <div className="p-3 rounded-xl border border-emerald-200 bg-emerald-50/50">
                  <div className="text-[11px] text-emerald-700">Diperbarui</div>
                  <div className="text-lg font-extrabold text-emerald-700 tabular-nums">
                    {result.report.updated_count}
                  </div>
                </div>
                <div className="p-3 rounded-xl border border-rose-200 bg-rose-50/50">
                  <div className="text-[11px] text-rose-700">Error</div>
                  <div className="text-lg font-extrabold text-rose-700 tabular-nums">
                    {result.report.error_count}
                  </div>
                </div>
                <div className="p-3 rounded-xl border border-amber-200 bg-amber-50/50">
                  <div className="text-[11px] text-amber-800">Ambigu</div>
                  <div className="text-lg font-extrabold text-amber-700 tabular-nums">
                    {result.report.ambiguous_count}
                  </div>
                </div>
                <div className="p-3 rounded-xl border border-indigo-200 bg-indigo-50/50">
                  <div className="text-[11px] text-indigo-700">Duplikat</div>
                  <div className="text-lg font-extrabold text-indigo-700 tabular-nums">
                    {result.report.duplicate_count}
                  </div>
                </div>
              </div>

              <div className="border border-line rounded-xl overflow-x-auto max-h-[300px]">
                <table className="w-full text-left border-collapse text-xs">
                  <thead className="bg-subtle border-b border-line sticky top-0 text-[11px] uppercase text-ink-secondary">
                    <tr>
                      <th className="py-2.5 px-3">Baris</th>
                      <th className="py-2.5 px-3">Identitas</th>
                      <th className="py-2.5 px-3">Email</th>
                      <th className="py-2.5 px-3">Status</th>
                      <th className="py-2.5 px-3">Keterangan</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-slate-100">
                    {result.report.results.map((r, i) => (
                      <tr key={i}>
                        <td className="py-2 px-3 font-mono text-ink-muted">#{r.row_no}</td>
                        <td className="py-2 px-3">
                          <div className="font-semibold text-ink">
                            {r.nama_lengkap || r.identifier || '-'}
                          </div>
                        </td>
                        <td className="py-2 px-3 font-mono text-[11px]">{r.email || '-'}</td>
                        <td className="py-2 px-3">
                          <Badge
                            tone={
                              r.status === 'updated'
                                ? 'emerald'
                                : r.status === 'ambiguous'
                                ? 'amber'
                                : r.status === 'duplicate'
                                ? 'indigo'
                                : 'rose'
                            }
                          >
                            {r.status === 'updated'
                              ? 'Berhasil'
                              : r.status === 'ambiguous'
                              ? 'Ambigu'
                              : r.status === 'duplicate'
                              ? 'Duplikat'
                              : 'Error'}
                          </Badge>
                        </td>
                        <td className="py-2 px-3 text-ink-secondary">{r.message}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </div>
          )}

          <div className="pt-3 border-t border-line flex items-center justify-end gap-2.5">
            <button
              type="button"
              onClick={onClose}
              className="min-h-[40px] px-4 py-2 rounded-xl border border-line bg-surface hover:bg-slate-50 text-xs font-semibold text-ink-secondary cursor-pointer"
            >
              Tutup
            </button>
            <button
              type="submit"
              disabled={!file || submitting}
              className="min-h-[40px] inline-flex items-center gap-2 px-5 py-2 rounded-xl bg-emerald-600 hover:bg-emerald-700 text-white text-xs font-semibold shadow-card disabled:opacity-50 cursor-pointer"
            >
              {submitting ? (
                <Loader2 className="w-4 h-4 animate-spin" />
              ) : result ? (
                <CheckCircle2 className="w-4 h-4" />
              ) : (
                <Upload className="w-4 h-4" />
              )}
              <span>{submitting ? 'Memproses...' : 'Proses Import Email'}</span>
            </button>
          </div>
        </form>
      </div>
    </div>
  )
}
