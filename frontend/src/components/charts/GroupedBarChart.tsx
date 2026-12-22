import React, { useState } from 'react'

export interface GroupedBarItem {
  label: string
  seriesA: number
  seriesB: number
}

export interface GroupedBarChartProps {
  data: GroupedBarItem[]
  labelA: string
  labelB: string
  colorA?: string
  colorB?: string
  height?: number
  formatValue?: (val: number) => string
  formatYTick?: (val: number) => string
  ariaLabel?: string
  emptyText?: string
}

/**
 * Grafik batang berkelompok dua seri SVG murni dengan legenda di bawah dan tooltip hover.
 */
export function GroupedBarChart({
  data,
  labelA,
  labelB,
  colorA = 'var(--accent)',
  colorB = 'var(--series-2)',
  height = 230,
  formatValue = (v) => v.toLocaleString('id-ID'),
  formatYTick = (v) => (v >= 1000 ? `${Math.round(v / 1000)}k` : String(v)),
  ariaLabel = 'Grafik batang berkelompok pencairan harian',
  emptyText = 'Belum ada data pencairan untuk periode ini.',
}: GroupedBarChartProps) {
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
  const pad = { top: 18, right: 14, bottom: 32, left: 54 }
  const innerW = width - pad.left - pad.right
  const innerH = height - pad.top - pad.bottom

  const maxRaw = Math.max(...data.map((d) => Math.max(d.seriesA, d.seriesB)), 1)
  const ticksCount = 4
  const roughStep = maxRaw / ticksCount
  const mag = Math.pow(10, Math.floor(Math.log10(Math.max(roughStep, 1))))
  const step = Math.ceil(roughStep / mag) * mag
  const maxY = step * ticksCount
  const yTicks = Array.from({ length: ticksCount + 1 }, (_, i) => i * step)

  const groupW = innerW / data.length
  const barW = Math.min(18, Math.max(8, groupW * 0.24))
  const gap = 6

  const yAt = (v: number) => pad.top + innerH - (v / maxY) * innerH
  const hovered = hoverIdx !== null ? data[hoverIdx] : null

  return (
    <div className="w-full space-y-3">
      <div className="relative">
        <svg
          viewBox={`0 0 ${width} ${height}`}
          className="w-full h-auto overflow-visible select-none"
          role="img"
          aria-label={ariaLabel}
          onMouseLeave={() => setHoverIdx(null)}
        >
          {/* Gridlines & sumbu Y */}
          {yTicks.map((t) => (
            <g key={t}>
              <line
                x1={pad.left}
                y1={yAt(t)}
                x2={width - pad.right}
                y2={yAt(t)}
                stroke="var(--line)"
                strokeWidth="1"
              />
              <text
                x={pad.left - 8}
                y={yAt(t) + 4}
                textAnchor="end"
                fill="var(--muted)"
                fontSize="11"
              >
                {formatYTick(t)}
              </text>
            </g>
          ))}

          {/* Kelompok batang */}
          {data.map((d, i) => {
            const centerX = pad.left + groupW * i + groupW / 2
            const xA = centerX - gap / 2 - barW
            const xB = centerX + gap / 2
            const hA = Math.max(d.seriesA > 0 ? 4 : 0, (d.seriesA / maxY) * innerH)
            const hB = Math.max(d.seriesB > 0 ? 4 : 0, (d.seriesB / maxY) * innerH)
            const isActive = hoverIdx === i

            return (
              <g
                key={`${d.label}-${i}`}
                onMouseEnter={() => setHoverIdx(i)}
                className="cursor-default"
              >
                <rect
                  x={pad.left + groupW * i + 2}
                  y={pad.top}
                  width={Math.max(groupW - 4, 4)}
                  height={innerH}
                  rx="8"
                  fill={isActive ? 'rgba(31, 36, 48, 0.04)' : 'transparent'}
                />
                <rect
                  x={xA}
                  y={pad.top + innerH - hA}
                  width={barW}
                  height={hA}
                  rx="5"
                  fill={colorA}
                  opacity={hoverIdx === null || isActive ? 1 : 0.65}
                />
                <rect
                  x={xB}
                  y={pad.top + innerH - hB}
                  width={barW}
                  height={hB}
                  rx="5"
                  fill={colorB}
                  opacity={hoverIdx === null || isActive ? 1 : 0.65}
                />
                <text
                  x={centerX}
                  y={height - 10}
                  textAnchor="middle"
                  fill={isActive ? 'var(--ink)' : 'var(--muted)'}
                  fontWeight={isActive ? 600 : 400}
                  fontSize="11"
                >
                  {d.label}
                </text>
              </g>
            )
          })}
        </svg>

        {hoverIdx !== null && hovered && (
          <div
            className="absolute top-1 z-10 pointer-events-none bg-ink text-white text-[11px] rounded-lg px-2.5 py-1.5 shadow-lg whitespace-nowrap"
            style={{
              left: `${Math.min(Math.max(((pad.left + groupW * hoverIdx + groupW / 2) / width) * 100, 14), 84)}%`,
              transform: 'translateX(-50%)',
            }}
          >
            <div className="font-semibold text-white/90 mb-0.5">{hovered.label}</div>
            <div className="flex items-center gap-1.5 tabular-nums">
              <span className="w-2 h-2 rounded-full shrink-0" style={{ backgroundColor: colorA }} />
              <span>{labelA}:</span>
              <strong className="font-semibold">{formatValue(hovered.seriesA)}</strong>
            </div>
            <div className="flex items-center gap-1.5 tabular-nums">
              <span className="w-2 h-2 rounded-full shrink-0" style={{ backgroundColor: colorB }} />
              <span>{labelB}:</span>
              <strong className="font-semibold">{formatValue(hovered.seriesB)}</strong>
            </div>
          </div>
        )}
      </div>

      {/* Legenda bawah */}
      <div className="flex items-center justify-center gap-6 text-xs text-muted flex-wrap">
        <div className="inline-flex items-center gap-2">
          <span
            className="w-2.5 h-2.5 rounded-full shrink-0"
            style={{ backgroundColor: colorA }}
            aria-hidden="true"
          />
          <span>{labelA}</span>
        </div>
        <div className="inline-flex items-center gap-2">
          <span
            className="w-2.5 h-2.5 rounded-full shrink-0"
            style={{ backgroundColor: colorB }}
            aria-hidden="true"
          />
          <span>{labelB}</span>
        </div>
      </div>
    </div>
  )
}
