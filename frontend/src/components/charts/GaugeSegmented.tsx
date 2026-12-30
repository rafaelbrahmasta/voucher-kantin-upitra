import React from 'react'

export interface GaugeSegmentedProps {
  /** Nilai persentase 0–100 */
  percent: number
  /** Keterangan di bawah angka persen */
  caption?: string
  /** Jumlah segmen garis di busur setengah lingkaran */
  segments?: number
  filledColor?: string
  emptyColor?: string
  ariaLabel?: string
}

/**
 * Gauge setengah lingkaran bersegmen SVG murni (tanpa library eksternal).
 */
export function GaugeSegmented({
  percent,
  caption,
  segments = 24,
  filledColor = 'var(--good)',
  emptyColor = 'var(--line)',
  ariaLabel,
}: GaugeSegmentedProps) {
  const clamped = Math.max(0, Math.min(100, percent))
  const filledCount = Math.round((clamped / 100) * segments)

  const cx = 130
  const cy = 114
  const rInner = 74
  const rOuter = 94

  const ticks = Array.from({ length: segments }, (_, i) => {
    // 180 derajat (kiri) menuju 0 derajat (kanan)
    const angleDeg = 180 - (i / (segments - 1)) * 180
    const rad = (angleDeg * Math.PI) / 180
    const x1 = cx + Math.cos(rad) * rInner
    const y1 = cy - Math.sin(rad) * rInner
    const x2 = cx + Math.cos(rad) * rOuter
    const y2 = cy - Math.sin(rad) * rOuter
    const isFilled = i < filledCount && clamped > 0
    return { i, x1, y1, x2, y2, isFilled }
  })

  return (
    <div className="flex flex-col items-center">
      <svg
        viewBox="0 0 260 128"
        className="w-full max-w-[260px] h-auto overflow-visible select-none"
        role="img"
        aria-label={ariaLabel || `Realisasi ${Math.round(clamped)} persen`}
      >
        {ticks.map((t) => (
          <line
            key={t.i}
            x1={t.x1}
            y1={t.y1}
            x2={t.x2}
            y2={t.y2}
            stroke={t.isFilled ? filledColor : emptyColor}
            strokeWidth="4.5"
            strokeLinecap="round"
          />
        ))}
        <text
          x={cx}
          y={cy - 18}
          textAnchor="middle"
          fill="var(--ink)"
          fontSize="30"
          fontWeight="800"
          style={{ fontVariantNumeric: 'tabular-nums' }}
        >
          {Math.round(clamped)}%
        </text>
        {caption && (
          <text
            x={cx}
            y={cy + 4}
            textAnchor="middle"
            fill="var(--muted)"
            fontSize="11.5"
            fontWeight="500"
          >
            {caption}
          </text>
        )}
      </svg>
    </div>
  )
}
