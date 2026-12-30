import React, { useState } from 'react'

export interface DonutSegment {
  label: string
  value: number
  color: string
}

export interface DonutChartProps {
  data: DonutSegment[]
  /** 'horizontal' menampilkan titik legenda di bawah, 'vertical-percent' di samping kanan */
  legendLayout?: 'horizontal' | 'vertical-percent'
  showLegend?: boolean
  size?: number
  thickness?: number
  centerLabel?: string
  centerValue?: string
  centerValueClassName?: string
  formatValue?: (val: number) => string
  ariaLabel?: string
  emptyText?: string
}

/**
 * Grafik donut SVG murni dengan tooltip hover dan dua mode legenda.
 */
export function DonutChart({
  data,
  legendLayout = 'horizontal',
  showLegend = true,
  size = 140,
  thickness = 18,
  centerLabel,
  centerValue,
  centerValueClassName,
  formatValue = (v) => v.toLocaleString('id-ID'),
  ariaLabel = 'Grafik proporsi donat',
  emptyText = 'Belum ada data proporsi.',
}: DonutChartProps) {
  const [hoverIdx, setHoverIdx] = useState<number | null>(null)
  const clean = data.filter((d) => d.value > 0)
  const total = clean.reduce((sum, d) => sum + d.value, 0)

  if (total <= 0) {
    return (
      <div className="py-8 flex items-center justify-center rounded-xl bg-frame-bg/60 border border-dashed border-line text-xs text-muted px-4 text-center">
        {emptyText}
      </div>
    )
  }

  const radius = (size - thickness) / 2
  const circumference = 2 * Math.PI * radius
  const center = size / 2

  let cumulativeOffset = 0
  const arcs = clean.map((d, idx) => {
    const frac = d.value / total
    const len = frac * circumference
    const arc = {
      ...d,
      idx,
      percent: Math.round(frac * 1000) / 10,
      dasharray: `${Math.max(len - (clean.length > 1 ? 2 : 0), 0)} ${circumference}`,
      dashoffset: -cumulativeOffset,
    }
    cumulativeOffset += len
    return arc
  })

  const active = hoverIdx !== null ? arcs.find((a) => a.idx === hoverIdx) : null

  const chartEl = (
    <div className="relative shrink-0 mx-auto" style={{ width: size, height: size }}>
      <svg
        width={size}
        height={size}
        viewBox={`0 0 ${size} ${size}`}
        role="img"
        aria-label={ariaLabel}
        className="select-none"
        onMouseLeave={() => setHoverIdx(null)}
      >
        <circle
          cx={center}
          cy={center}
          r={radius}
          fill="none"
          stroke="var(--line)"
          strokeWidth={thickness}
        />
        <g transform={`rotate(-90 ${center} ${center})`}>
          {arcs.map((a) => (
            <circle
              key={`${a.label}-${a.idx}`}
              cx={center}
              cy={center}
              r={radius}
              fill="none"
              stroke={a.color}
              strokeWidth={hoverIdx === a.idx ? thickness + 3 : thickness}
              strokeDasharray={a.dasharray}
              strokeDashoffset={a.dashoffset}
              opacity={hoverIdx === null || hoverIdx === a.idx ? 1 : 0.45}
              className="transition-all duration-150 cursor-pointer"
              onMouseEnter={() => setHoverIdx(a.idx)}
            >
              <title>
                {a.label}: {formatValue(a.value)} ({a.percent}%)
              </title>
            </circle>
          ))}
        </g>
      </svg>

      {/* Angka tengah */}
      <div className="absolute inset-0 flex flex-col items-center justify-center pointer-events-none px-3 text-center">
        {active ? (
          <>
            <span className="text-sm font-bold text-ink tabular-nums leading-tight">
              {active.percent}%
            </span>
            <span className="text-[10px] text-muted truncate max-w-full leading-tight mt-0.5">
              {active.label}
            </span>
          </>
        ) : (
          <>
            {centerValue && (
              <span
                className={
                  centerValueClassName ||
                  'text-base font-extrabold text-gray-900 tabular-nums leading-tight'
                }
              >
                {centerValue}
              </span>
            )}
            {centerLabel && (
              <span className="text-[11px] text-gray-500 leading-tight mt-0.5">
                {centerLabel}
              </span>
            )}
          </>
        )}
      </div>
    </div>
  )

  if (!showLegend) {
    return chartEl
  }

  if (legendLayout === 'vertical-percent') {
    return (
      <div className="flex flex-col sm:flex-row items-center gap-4">
        {chartEl}
        <ul className="w-full space-y-2 text-xs min-w-0">
          {arcs.map((a) => (
            <li
              key={`leg-${a.label}-${a.idx}`}
              onMouseEnter={() => setHoverIdx(a.idx)}
              onMouseLeave={() => setHoverIdx(null)}
              className={`flex items-center justify-between gap-2 px-1.5 py-0.5 rounded-md transition-colors cursor-default ${
                hoverIdx === a.idx ? 'bg-frame-bg' : ''
              }`}
            >
              <span className="inline-flex items-center gap-2 min-w-0">
                <span
                  className="w-2.5 h-2.5 rounded-full shrink-0"
                  style={{ backgroundColor: a.color }}
                  aria-hidden="true"
                />
                <span className="text-muted truncate">{a.label}</span>
              </span>
              <span className="font-semibold text-ink tabular-nums shrink-0">
                {a.percent.toFixed(1).replace(/\.0$/, '')}%
              </span>
            </li>
          ))}
        </ul>
      </div>
    )
  }

  return (
    <div className="flex flex-col items-center gap-3.5">
      {chartEl}
      <div className="flex flex-wrap items-center justify-center gap-x-4 gap-y-1.5 text-xs">
        {arcs.map((a) => (
          <div
            key={`hleg-${a.label}-${a.idx}`}
            onMouseEnter={() => setHoverIdx(a.idx)}
            onMouseLeave={() => setHoverIdx(null)}
            className="inline-flex items-center gap-1.5 cursor-default"
          >
            <span
              className="w-2.5 h-2.5 rounded-full shrink-0"
              style={{ backgroundColor: a.color }}
              aria-hidden="true"
            />
            <span className="text-muted">{a.label}</span>
          </div>
        ))}
      </div>
    </div>
  )
}
