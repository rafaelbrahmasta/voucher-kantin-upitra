import React, { useState } from 'react'

export interface WeekdayBarItem {
  label: string
  value: number
}

export interface WeekdayBarsProps {
  data: WeekdayBarItem[]
  accentColor?: string
  mutedColor?: string
  height?: number
  formatValue?: (val: number) => string
  ariaLabel?: string
  emptyText?: string
}

/**
 * Grafik batang hari kerja (Sen–Jum); batang tertinggi memakai aksen penuh dengan label angka di atas.
 */
export function WeekdayBars({
  data,
  accentColor = 'var(--accent)',
  mutedColor = 'var(--line)',
  height = 148,
  formatValue = (v) => v.toLocaleString('id-ID'),
  ariaLabel = 'Grafik hari paling ramai',
  emptyText = 'Belum ada aktivitas mingguan.',
}: WeekdayBarsProps) {
  const [hoverIdx, setHoverIdx] = useState<number | null>(null)

  if (!data || data.length === 0) {
    return (
      <div
        className="flex items-center justify-center rounded-xl bg-frame-bg/60 border border-dashed border-line text-xs text-muted px-4 text-center"
        style={{ height }}
      >
        {emptyText}
      </div>
    )
  }

  const width = 300
  const pad = { top: 24, right: 8, bottom: 24, left: 8 }
  const innerW = width - pad.left - pad.right
  const innerH = height - pad.top - pad.bottom

  const maxVal = Math.max(...data.map((d) => d.value), 1)
  let peakIdx = 0
  data.forEach((d, idx) => {
    if (d.value > data[peakIdx].value) peakIdx = idx
  })

  const slotW = innerW / data.length
  const barW = Math.min(28, slotW * 0.56)

  return (
    <svg
      viewBox={`0 0 ${width} ${height}`}
      className="w-full h-auto overflow-visible select-none"
      role="img"
      aria-label={ariaLabel}
      onMouseLeave={() => setHoverIdx(null)}
    >
      {data.map((d, i) => {
        const isPeak = i === peakIdx && d.value > 0
        const isHover = hoverIdx === i
        const barH = Math.max(d.value > 0 ? 10 : 4, (d.value / maxVal) * innerH)
        const x = pad.left + i * slotW + (slotW - barW) / 2
        const y = pad.top + innerH - barH

        return (
          <g
            key={`${d.label}-${i}`}
            onMouseEnter={() => setHoverIdx(i)}
            className="cursor-default"
          >
            <rect
              x={pad.left + i * slotW}
              y={0}
              width={slotW}
              height={height}
              fill="transparent"
            />
            {(isPeak || isHover) && (
              <text
                x={x + barW / 2}
                y={y - 7}
                textAnchor="middle"
                fill="var(--ink)"
                fontSize="11"
                fontWeight="700"
              >
                {formatValue(d.value)}
              </text>
            )}
            <rect
              x={x}
              y={y}
              width={barW}
              height={barH}
              rx="6"
              fill={isPeak ? accentColor : isHover ? 'var(--accent-soft)' : mutedColor}
            />
            <text
              x={x + barW / 2}
              y={height - 6}
              textAnchor="middle"
              fill={isPeak || isHover ? 'var(--ink)' : 'var(--muted)'}
              fontSize="11"
              fontWeight={isPeak ? '700' : '500'}
            >
              {d.label}
            </text>
            <title>
              {d.label}: {formatValue(d.value)}
            </title>
          </g>
        )
      })}
    </svg>
  )
}
