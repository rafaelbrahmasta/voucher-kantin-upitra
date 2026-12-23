import { useEffect, useId, useMemo, useState } from 'react'
import { createPortal } from 'react-dom'
import {
  dataUriToBlobUrl,
  detectMimeFromDataUri,
  extensionFromMime,
  isDataUri,
  sanitizeFilePart,
} from '../utils/dataUriToBlob'

export interface ProofModalProps {
  isOpen: boolean
  onClose: () => void
  proofData: string
  proofMime?: string
  referenceNo?: string
  transferDate?: string
}

export function ProofModal({
  isOpen,
  onClose,
  proofData,
  proofMime,
  referenceNo,
  transferDate,
}: ProofModalProps) {
  const titleId = useId()
  const [imgError, setImgError] = useState(false)

  const resolvedMime = useMemo(() => {
    if (proofMime && proofMime.trim()) return proofMime.trim().toLowerCase()
    return detectMimeFromDataUri(proofData, 'image/webp')
  }, [proofData, proofMime])

  const blobUrl = useMemo(() => {
    if (!isOpen || !proofData || !isDataUri(proofData)) return null
    return dataUriToBlobUrl(proofData, resolvedMime)
  }, [isOpen, proofData, resolvedMime])

  useEffect(() => {
    return () => {
      if (blobUrl) URL.revokeObjectURL(blobUrl)
    }
  }, [blobUrl])

  useEffect(() => {
    setImgError(false)
  }, [isOpen, proofData])

  useEffect(() => {
    if (!isOpen) return
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose()
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [isOpen, onClose])

  if (!isOpen) return null

  const displaySrc = blobUrl || proofData
  const fileExt = extensionFromMime(resolvedMime)
  const downloadName = `bukti-transfer-${sanitizeFilePart(referenceNo)}.${fileExt}`

  const modalContent = (
    <div
      className="fixed inset-0 z-[60] bg-black/50 backdrop-blur-[1px] flex items-center justify-center p-4"
      role="dialog"
      aria-modal="true"
      aria-labelledby={titleId}
      onClick={onClose}
    >
      <div
        className="bg-white rounded-2xl max-w-lg w-full max-h-[90vh] overflow-y-auto shadow-2xl border border-slate-200"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="px-5 py-4 border-b border-slate-200 flex items-center justify-between gap-3 sticky top-0 bg-white">
          <h3 id={titleId} className="font-bold text-base text-slate-900">
            Bukti Transfer
          </h3>
          <button
            type="button"
            onClick={onClose}
            aria-label="Tutup modal bukti transfer"
            className="w-8 h-8 rounded-lg flex items-center justify-center text-slate-500 hover:text-slate-800 hover:bg-slate-100 text-xl leading-none cursor-pointer"
          >
            ×
          </button>
        </div>

        <div className="p-5 space-y-3.5">
          {(referenceNo || transferDate) && (
            <div className="bg-slate-50 border border-slate-200 rounded-xl px-3.5 py-2.5 space-y-1 text-xs">
              {referenceNo && (
                <div className="flex justify-between gap-2">
                  <span className="text-slate-600">No. Referensi</span>
                  <span className="font-mono font-semibold text-slate-900 break-all text-right">
                    {referenceNo}
                  </span>
                </div>
              )}
              {transferDate && (
                <div className="flex justify-between gap-2">
                  <span className="text-slate-600">Tanggal</span>
                  <span className="font-semibold text-slate-900 text-right">
                    {transferDate}
                  </span>
                </div>
              )}
            </div>
          )}

          <div className="border border-slate-200 rounded-xl overflow-hidden bg-slate-50 flex items-center justify-center min-h-[160px]">
            {proofData && !imgError ? (
              <img
                src={displaySrc}
                alt="Bukti transfer"
                className="w-full h-auto"
                style={{ maxHeight: '60vh', objectFit: 'contain' }}
                onError={() => setImgError(true)}
              />
            ) : (
              <p className="p-6 text-xs text-slate-500 text-center">
                {imgError
                  ? 'Gambar bukti transfer tidak dapat ditampilkan di browser. Silakan unduh berkas di bawah.'
                  : 'Tidak ada bukti transfer.'}
              </p>
            )}
          </div>

          <div className="flex items-center gap-2 pt-1">
            {proofData && (
              <a
                href={displaySrc}
                download={downloadName}
                className="flex-1 min-h-[42px] inline-flex items-center justify-center gap-2 bg-[#4688BD] hover:bg-[#366E9B] text-white font-semibold py-2.5 px-4 rounded-xl text-xs transition-colors"
              >
                <svg
                  className="w-4 h-4 shrink-0"
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="2"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                  aria-hidden="true"
                >
                  <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" />
                  <polyline points="7 10 12 15 17 10" />
                  <line x1="12" y1="15" x2="12" y2="3" />
                </svg>
                <span>Download Bukti</span>
              </a>
            )}
            <button
              type="button"
              onClick={onClose}
              className="min-h-[42px] px-4 py-2.5 rounded-xl border border-slate-200 bg-white hover:bg-slate-50 text-slate-700 font-semibold text-xs transition-colors cursor-pointer"
            >
              Tutup
            </button>
          </div>
        </div>
      </div>
    </div>
  )

  if (typeof document === 'undefined') return modalContent
  return createPortal(modalContent, document.body)
}
