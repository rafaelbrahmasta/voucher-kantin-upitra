export const MAX_IMAGE_SIZE_BYTES = 5 * 1024 * 1024
export const ALLOWED_IMAGE_TYPES = ['image/png', 'image/jpeg', 'image/webp']

const MAX_IMAGE_DIMENSION = 1600
const SKIP_COMPRESS_BYTES = 512 * 1024
const QUALITY_STEPS = [0.85, 0.75, 0.65, 0.55, 0.45]

function loadImage(file: File): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const url = URL.createObjectURL(file)
    const img = new Image()
    img.onload = () => {
      URL.revokeObjectURL(url)
      resolve(img)
    }
    img.onerror = () => {
      URL.revokeObjectURL(url)
      reject(new Error('Gagal membaca gambar.'))
    }
    img.src = url
  })
}

function canvasToBlob(canvas: HTMLCanvasElement, type: string, quality: number): Promise<Blob | null> {
  return new Promise((resolve) => canvas.toBlob(resolve, type, quality))
}

function renameForMime(originalName: string, mime: string): string {
  const base = originalName.replace(/\.[^.]+$/, '') || 'gambar'
  if (mime === 'image/webp') return `${base}.webp`
  if (mime === 'image/jpeg') return `${base}.jpg`
  if (mime === 'image/png') return `${base}.png`
  return originalName
}

export async function compressImageFile(
  file: File,
  maxBytes: number = MAX_IMAGE_SIZE_BYTES
): Promise<File> {
  if (!ALLOWED_IMAGE_TYPES.includes(file.type)) return file

  let img: HTMLImageElement
  try {
    img = await loadImage(file)
  } catch {
    return file
  }

  const width = img.naturalWidth
  const height = img.naturalHeight
  if (!width || !height) return file

  const maxSide = Math.max(width, height)
  const needsResize = maxSide > MAX_IMAGE_DIMENSION
  const needsShrink = file.size > maxBytes
  if (!needsResize && !needsShrink && file.size <= SKIP_COMPRESS_BYTES) return file

  const outputType = file.type === 'image/jpeg' ? 'image/jpeg' : 'image/webp'
  const canvas = document.createElement('canvas')
  const ctx = canvas.getContext('2d')
  if (!ctx) return file

  let scale = Math.min(1, MAX_IMAGE_DIMENSION / maxSide)
  let bestBlob: Blob | null = null

  for (let round = 0; round < 4; round++) {
    canvas.width = Math.max(1, Math.round(width * scale))
    canvas.height = Math.max(1, Math.round(height * scale))
    ctx.clearRect(0, 0, canvas.width, canvas.height)
    if (outputType === 'image/jpeg') {
      ctx.fillStyle = '#ffffff'
      ctx.fillRect(0, 0, canvas.width, canvas.height)
    }
    ctx.drawImage(img, 0, 0, canvas.width, canvas.height)

    for (const quality of QUALITY_STEPS) {
      const blob = await canvasToBlob(canvas, outputType, quality)
      if (!blob) continue
      if (!bestBlob || blob.size < bestBlob.size) bestBlob = blob
      if (blob.size <= maxBytes) {
        if (blob.size >= file.size && !needsShrink) return file
        return new File([blob], renameForMime(file.name, blob.type || outputType), {
          type: blob.type || outputType,
          lastModified: Date.now(),
        })
      }
    }

    scale *= 0.75
  }

  if (bestBlob && bestBlob.size < file.size) {
    return new File([bestBlob], renameForMime(file.name, bestBlob.type || outputType), {
      type: bestBlob.type || outputType,
      lastModified: Date.now(),
    })
  }
  return file
}
