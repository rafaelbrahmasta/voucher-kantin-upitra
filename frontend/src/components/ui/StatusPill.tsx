import React from 'react'
import {
  CheckCircle2,
  XCircle,
  Clock,
  AlertTriangle,
  Wifi,
  WifiOff,
  Info,
  LucideIcon,
} from 'lucide-react'

export type StatusPillVariant =
  | 'good'
  | 'bad'
  | 'cyan'
  | 'warning'
  | 'accent'
  | 'blue'
  | 'neutral'
  | 'solid-orange'
  | 'solid-cyan'
  | 'solid-blue'

const variantStyles: Record<
  StatusPillVariant,
  { container: string; icon: LucideIcon }
> = {
  good: {
    container: 'bg-good-soft text-good-text border border-good-border font-bold',
    icon: CheckCircle2,
  },
  bad: {
    container: 'bg-bad-soft text-bad-text border border-bad-border',
    icon: XCircle,
  },
  cyan: {
    container: 'bg-cyan-soft text-cyan-text border border-cyan/30',
    icon: Info,
  },
  warning: {
    container: 'bg-warn-soft text-warn-text border border-warn-border',
    icon: Clock,
  },
  accent: {
    container: 'bg-accent-soft text-accent-text border border-accent/30',
    icon: Clock,
  },
  blue: {
    container: 'bg-accent-soft text-accent-text border border-accent/30',
    icon: Wifi,
  },
  neutral: {
    container: 'bg-slate-100 text-slate-600 border border-slate-200',
    icon: AlertTriangle,
  },
  'solid-orange': {
    // Teks putih tebal di atas oranye solid
    container: 'bg-warn text-white border border-[#EA580C]',
    icon: Clock,
  },
  'solid-cyan': {
    // Teks cyan gelap di atas cyan lembut (kontras tinggi)
    container: 'bg-cyan-soft text-cyan-text border border-cyan/30',
    icon: WifiOff,
  },
  'solid-blue': {
    // Teks putih di atas warna aksen tema
    container: 'bg-accent text-white border border-accent-hover',
    icon: CheckCircle2,
  },
}

export interface StatusPillProps {
  label: string
  variant?: StatusPillVariant
  icon?: LucideIcon
  title?: string
  className?: string
}

/**
 * Pil status aksesibel: selalu memuat ikon + teks (tidak pernah warna saja).
 */
export function StatusPill({
  label,
  variant = 'neutral',
  icon,
  title,
  className = '',
}: StatusPillProps) {
  const cfg = variantStyles[variant]
  const Icon = icon ?? cfg.icon
  return (
    <span
      title={title}
      className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full text-[11px] font-semibold whitespace-nowrap ${cfg.container} ${className}`}
    >
      <Icon className="w-3.5 h-3.5 shrink-0" strokeWidth={1.75} aria-hidden="true" />
      <span>{label}</span>
    </span>
  )
}
