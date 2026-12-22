import React from 'react'

export type BrandLogoVariant = 'full' | 'mark' | 'compact'
export type BrandLogoSize = 'sm' | 'md' | 'lg'

export interface BrandLogoProps {
  variant?: BrandLogoVariant
  size?: BrandLogoSize
  className?: string
  src?: string
}

const variantConfig: Record<
  BrandLogoVariant,
  {
    defaultSrc: string
    loading: 'lazy' | 'eager'
    sizes: Record<BrandLogoSize, { width: number; height: number; className: string }>
  }
> = {
  full: {
    defaultSrc: '/logo-canteen-upitra-full.png',
    loading: 'lazy',
    sizes: {
      sm: { width: 112, height: 95, className: 'w-28 h-auto aspect-[436/370]' },
      md: { width: 160, height: 136, className: 'w-40 h-auto aspect-[436/370]' },
      lg: { width: 200, height: 170, className: 'w-44 sm:w-[200px] h-auto aspect-[436/370]' },
    },
  },
  mark: {
    defaultSrc: '/logo-canteen-upitra-mark.png',
    loading: 'lazy',
    sizes: {
      sm: { width: 40, height: 40, className: 'w-10 h-10' },
      md: { width: 56, height: 56, className: 'w-14 h-14' },
      lg: { width: 72, height: 72, className: 'w-[72px] h-[72px]' },
    },
  },
  compact: {
    defaultSrc: '/logo-canteen-upitra-compact.png',
    loading: 'eager',
    sizes: {
      sm: { width: 40, height: 40, className: 'w-10 h-10' },
      md: { width: 48, height: 48, className: 'w-12 h-12' },
      lg: { width: 64, height: 64, className: 'w-16 h-16' },
    },
  },
}

/**
 * Komponen tunggal logo resmi Canteen UPITRA (Universitas Pignatelli Triputra).
 * Varian:
 * - "full": logo lengkap transparan (untuk halaman beranda & login)
 * - "mark": hanya lambang transparan (untuk header & sidebar)
 * - "compact": ringan <= 128px transparan eager-load (untuk halaman scan kasir)
 */
export function BrandLogo({
  variant = 'mark',
  size = 'sm',
  className = '',
  src,
}: BrandLogoProps) {
  const cfg = variantConfig[variant]
  const dim = cfg.sizes[size]

  // Untuk halaman kasir (/scan), gunakan SVG inline agar nol request gambar PNG/JPG eksternal.
  if (variant === 'compact' && !src) {
    return (
      <svg
        viewBox="0 0 40 40"
        width={dim.width}
        height={dim.height}
        role="img"
        aria-label="Canteen UPITRA"
        className={`shrink-0 select-none ${dim.className} ${className}`}
      >
        <rect x="2" y="2" width="36" height="36" rx="10" fill="var(--accent)" />
        <path
          d="M11 20a9 9 0 0 0 18 0H11Z"
          fill="var(--accent-ink)"
        />
        <rect x="13" y="29.5" width="14" height="2.5" rx="1.25" fill="var(--brand-gold)" />
        <circle cx="20" cy="13" r="3.2" fill="var(--brand-gold)" />
      </svg>
    )
  }

  return (
    <img
      src={src || cfg.defaultSrc}
      alt="Canteen UPITRA"
      width={dim.width}
      height={dim.height}
      loading={cfg.loading}
      className={`object-contain shrink-0 max-w-full bg-transparent select-none ${dim.className} ${className}`}
    />
  )
}
