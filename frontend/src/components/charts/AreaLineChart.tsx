import React, { useId, useState } from 'react'

export interface AreaLinePoint {
  label: string
  current: number
  previous?: number
}

export interface AreaLineChartProps {
  data: AreaLinePoint[]
  currentLabel?: string
  previousLabel?: string
  accentColor?: string
  previousColor?: string
  height?: number
  formatValue?: (val: number) => string
  ariaLabel?: string
  emptyText?: string
}

/**
 * Grafik area + garis SVG murni dengan garis putus-putus periode sebelumnya dan tooltip hover.
 */
export function AreaLineChart({
  data,
  currentLabel = 'Periode ini',
  previousLabel = 'Periode sebelumnya',
  accentColor = 'var(--accent)',
  previousColor = 'var(--muted)',
  height = 200,
  formatValue = (v) => v.toLocaleString('id-ID'),
  ariaLabel = 'Grafik tren penukaran voucher',
  emptyText = 'Belum ada data tren untuk ditampilkan.',
}: AreaLineChartProps) {
  const gradId = useId().replace(/:/g, '')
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

  const width = 620
  const pad = { top: 18, right: 16, bottom: 30, left: 42 }
  const innerW = width - pad.left - pad.right
  const innerH = height - pad.top - pad.bottom

  const maxValRaw = Math.max(
    ...data.map((d) => Math.max(d.current, d.previous ?? 0)),
    1
  )
  const step = Math.ceil(maxValRaw / 3 / 10) * 10 || Math.ceil(maxValRaw / 3)
  const maxY = Math.max(step * 3, 3)
  const yTicks = [0, step, step * 2, maxY]

  const xAt = (i: number) =>
    data.length === 1
      ? pad.left + innerW / 2
      : pad.left + (i / (data.length - 1)) * innerW
  const yAt = (val: number) => pad.top + innerH - (val / maxY) * innerH

  const currentLine = data
    .map((d, i) => `${i === 0 ? 'M' : 'L'} ${xAt(i).toFixed(1)} ${yAt(d.current).toFixed(1)}`)
    .join(' ')
  const areaPath = `${currentLine} L ${xAt(data.length - 1).toFixed(1)} ${(pad.top + innerH).toFixed(1)} L ${xAt(0).toFixed(1)} ${(pad.top + innerH).toFixed(1)} Z`

  const hasPrev = data.some((d) => d.previous !== undefined)
  const prevLine = hasPrev
    ? data
        .map(
          (d, i) =>
            `${i === 0 ? 'M' : 'L'} ${xAt(i).toFixed(1)} ${yAt(d.previous ?? 0).toFixed(1)}`
        )
        .join(' ')
    : ''

  // Pilih maksimal 6 label X agar tidak bertabrakan
  const labelStride = Math.max(1, Math.ceil(data.length / 5))
  const hovered = hoverIdx !== null ? data[hoverIdx] : null

  return (
    <div className="relative w-full">
      <svg
        viewBox={`0 0 ${width} ${height}`}
        className="w-full h-auto overflow-visible select-none"
        role="img"
        aria-label={ariaLabel}
        onMouseLeave={() => setHoverIdx(null)}
      >
        <defs>
          <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor={accentColor} stopOpacity="0.24" />
            <stop offset="100%" stopColor={accentColor} stopOpacity="0.01" />
          </linearGradient>
        </defs>

        {/* Gridlines horizontal + label Y */}
        {yTicks.map((t) => (
          <g key={t}>
            <line
              x1={pad.left}
              y1={yAt(t)}
              x2={width - pad.right}
              y2={yAt(t)}
              stroke="var(--line)"
              strokeWidth="1"
              strokeDasharray={t === 0 ? undefined : '3 3'}
            />
            <text
              x={pad.left - 8}
              y={yAt(t) + 4}
              textAnchor="end"
              fill="var(--muted)"
              fontSize="11"
            >
              {t >= 1000 ? `${(t / 1000).toFixed(t % 1000 === 0 ? 0 : 1)}k` : t}
            </text>
          </g>
        ))}

        {/* Garis periode sebelumnya (putus-putus) */}
        {hasPrev && (
          <path
            d={prevLine}
            fill="none"
            stroke={previousColor}
            strokeWidth="1.75"
            strokeDasharray="4 4"
            strokeLinejoin="round"
            strokeLinecap="round"
          />
        )}

        {/* Area & garis saat ini */}
        <path d={areaPath} fill={`url(#${gradId})`} />
        <path
          d={currentLine}
          fill="none"
          stroke={accentColor}
          strokeWidth="2.25"
          strokeLinejoin="round"
          strokeLinecap="round"
        />

        {/* Label X */}
        {data.map((d, i) => {
          const show = i === 0 || i === data.length - 1 || i % labelStride === 0
          if (!show) return null
          return (
            <text
              key={`${d.label}-${i}`}
              x={xAt(i)}
              y={height - 8}
              textAnchor={i === 0 ? 'start' : i === data.length - 1 ? 'end' : 'middle'}
              fill="var(--muted)"
              fontSize="11"
            >
              {d.label}
            </text>
          )
        })}

        {/* Indikator hover */}
        {hoverIdx !== null && hovered && (
          <g pointerEvents="none">
            <line
              x1={xAt(hoverIdx)}
              y1={pad.top}
              x2={xAt(hoverIdx)}
              y2={pad.top + innerH}
              stroke={accentColor}
              strokeOpacity="0.4"
              strokeWidth="1"
              strokeDasharray="3 3"
            />
            {hovered.previous !== undefined && (
              <circle
                cx={xAt(hoverIdx)}
                cy={yAt(hovered.previous)}
                r="3.5"
                fill="var(--surface)"
                stroke="var(--muted)"
                strokeWidth="2"
              />
            )}
            <circle
              cx={xAt(hoverIdx)}
              cy={yAt(hovered.current)}
              r="4.5"
              fill={accentColor}
              stroke="var(--accent-ink)"
              strokeWidth="2"
            />
          </g>
        )}

        {/* Area tangkap pointer per titik */}
        {data.map((d, i) => {
          const sliceW = innerW / Math.max(data.length - 1, 1)
          const rectX = Math.max(pad.left, xAt(i) - sliceW / 2)
          return (
            <rect
              key={`hit-${i}`}
              x={rectX}
              y={pad.top}
              width={sliceW}
              height={innerH}
              fill="transparent"
              onMouseEnter={() => setHoverIdx(i)}
            />
          )
        })}
      </svg>

      {hoverIdx !== null && hovered && (
        <div
          className="absolute top-1 z-10 pointer-events-none bg-ink text-white text-[11px] rounded-lg px-2.5 py-1.5 shadow-lg whitespace-nowrap"
          style={{
            left: `${Math.min(Math.max((xAt(hoverIdx) / width) * 100, 12), 82)}%`,
            transform: 'translateX(-50%)',
          }}
        >
          <div className="font-semibold text-white/90 mb-0.5">{hovered.label}</div>
          <div className="flex items-center gap-1.5 tabular-nums">
            <span
              className="w-2 h-2 rounded-full shrink-0"
              style={{ backgroundColor: accentColor }}
            />
            <span>{currentLabel}:</span>
            <strong className="font-semibold">{formatValue(hovered.current)}</strong>
          </div>
          {hovered.previous !== undefined && (
            <div className="flex items-center gap-1.5 tabular-nums text-white/80">
              <span className="w-2 h-2 rounded-full bg-muted shrink-0" />
              <span>{previousLabel}:</span>
              <span>{formatValue(hovered.previous)}</span>
            </div>
          )}
        </div>
      )}
    </div>
  )
}
