export function isDataUri(value?: string | null): value is string {
  return Boolean(value && value.startsWith('data:'))
}

export function detectMimeFromDataUri(dataUri: string, fallbackMime = 'image/webp'): string {
  if (fallbackMime && fallbackMime.trim() && !dataUri.startsWith('data:')) {
    return fallbackMime.trim().toLowerCase()
  }
  const match = dataUri.match(/^data:([^;,]+)[;,]/i)
  if (match?.[1]) return match[1].trim().toLowerCase()
  return fallbackMime.trim().toLowerCase() || 'image/webp'
}

export function extensionFromMime(mime: string): string {
  const m = mime.toLowerCase()
  if (m.includes('png')) return 'png'
  if (m.includes('jpeg') || m.includes('jpg')) return 'jpg'
  if (m.includes('gif')) return 'gif'
  if (m.includes('webp')) return 'webp'
  return 'webp'
}

export function sanitizeFilePart(raw?: string): string {
  const cleaned = (raw || '')
    .trim()
    .replace(/[<>:"/\\|?*\x00-\x1f]+/g, '-')
    .replace(/\s+/g, '-')
    .replace(/-+/g, '-')
    .replace(/^-|-$/g, '')
  return cleaned || 'unknown'
}

export function dataUriToBlob(dataUri: string, fallbackMime = 'image/webp'): Blob | null {
  try {
    const commaIdx = dataUri.indexOf(',')
    if (commaIdx === -1) return null
    const header = dataUri.slice(0, commaIdx)
    const payload = dataUri.slice(commaIdx + 1)
    const mimeMatch = header.match(/^data:([^;,]+)/i)
    const mime = mimeMatch?.[1]?.trim().toLowerCase() || fallbackMime

    if (/;base64$/i.test(header)) {
      const normalized = payload.replace(/\s+/g, '')
      const binary = atob(normalized)
      const bytes = new Uint8Array(binary.length)
      for (let i = 0; i < binary.length; i++) {
        bytes[i] = binary.charCodeAt(i)
      }
      return new Blob([bytes], { type: mime })
    }

    const decoded = decodeURIComponent(payload)
    return new Blob([decoded], { type: mime })
  } catch {
    return null
  }
}

/**
 * Mengonversi data URI base64 menjadi Blob URL agar gambar besar tampil stabil di <img>
 * dan link download tidak terpotong batas panjang URL.
 * Pemanggil wajib memanggil URL.revokeObjectURL(url) saat tidak dipakai.
 */
export function dataUriToBlobUrl(dataUri: string, fallbackMime = 'image/webp'): string | null {
  if (!dataUri || !isDataUri(dataUri)) return null
  const blob = dataUriToBlob(dataUri, fallbackMime)
  if (!blob) return null
  return URL.createObjectURL(blob)
}
