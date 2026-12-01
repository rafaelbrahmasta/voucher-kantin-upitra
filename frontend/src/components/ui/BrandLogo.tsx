import React from 'react'

export type BrandLogoSize = 'sm' | 'md' | 'lg'

export interface BrandLogoProps {
  size?: BrandLogoSize
  className?: string
  /** Optional official logo asset path once placed in frontend/public/ */
  src?: string
}

const sizeMap: Record<BrandLogoSize, { px: number; textClass: string; radiusClass: string }> = {
  sm: { px: 40, textClass: 'text-base', radiusClass: 'rounded-xl' },
  md: { px: 72, textClass: 'text-2xl', radiusClass: 'rounded-2xl' },
  lg: { px: 88, textClass: 'text-3xl', radiusClass: 'rounded-2xl' },
}

/**
 * Logo resmi UPITRA.
 * TODO: Letakkan file logo resmi (mis. frontend/public/logo-upitra.svg atau logo-upitra.png)
 * lalu teruskan via prop `src="/logo-upitra.png"` atau atur sebagai default src.
 * Saat ini menggunakan placeholder netral kotak biru rounded berinisial "U"
 * karena file logo resmi belum ditemukan di workspace.
 */
export function BrandLogo({ size = 'sm', className = '', src }: BrandLogoProps) {
  const { px, textClass, radiusClass } = sizeMap[size]

  if (src) {
    return (
      <img
        src={src}
        alt="Logo UPITRA"
        width={px}
        height={px}
        className={`object-contain shrink-0 ${className}`}
        style={{ width: px, height: px }}
      />
    )
  }

  return (
    <div
      role="img"
      aria-label="Logo UPITRA"
      title="Logo UPITRA (Placeholder)"
      style={{ width: px, height: px }}
      className={`bg-brand-blue text-white font-extrabold flex items-center justify-center shrink-0 shadow-card select-none ${radiusClass} ${textClass} ${className}`}
    >
      U
    </div>
  )
}
