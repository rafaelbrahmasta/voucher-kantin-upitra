import React from 'react'
import { ArrowDownRight, ArrowUpRight, Minus } from 'lucide-react'

export interface ChangeBadgeProps {
  /** Perubahan persen (contoh: 12.4 atau -5.2) */
  percent: number
  /** Teks pembanding di samping pil (opsional) */
  comparison?: string
  /** Balik warna bila penurunan justru berarti baik */
  invertColor?: boolean
  className?: string
}

/**
 * Pil indikator perubahan naik/turun dengan ikon panah dan angka tabular.
 */
export function ChangeBadge({
  percent,
  comparison,
  invertColor = false,
  className = '',
}: ChangeBadgeProps) {
  const isZero = Math.abs(percent) < 0.05
  const isUp = percent > 0
  const isGood = invertColor ? !isUp : isUp

  const pillClasses = isZero
    ? 'bg-frame-bg text-ink-secondary'
    : isGood
      ? 'bg-good-soft text-good-text'
      : 'bg-bad-soft text-bad-text'

  const Icon = isZero ? Minus : isUp ? ArrowUpRight : ArrowDownRight
  const formatted = `${Math.abs(percent).toFixed(1).replace(/\.0$/, '')}%`

  return (
    <span className={`inline-flex items-center gap-1.5 flex-wrap ${className}`}>
      <span
        className={`inline-flex items-center gap-0.5 px-2 py-0.5 rounded-full text-[11px] font-semibold tabular-nums whitespace-nowrap ${pillClasses}`}
      >
        <Icon className="w-3 h-3 shrink-0" strokeWidth={2} aria-hidden="true" />
        <span>{isZero ? '0%' : `${isUp ? '+' : '-'}${formatted}`}</span>
      </span>
      {comparison && (
        <span className="text-[11px] text-muted leading-tight">{comparison}</span>
      )}
    </span>
  )
}
