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
    container: 'bg-good-soft text-good-text',
    icon: CheckCircle2,
  },
  bad: {
    container: 'bg-bad-soft text-bad-text',
    icon: XCircle,
  },
  cyan: {
    container: 'bg-cyan-soft text-cyan-text',
    icon: Info,
  },
  warning: {
    container: 'bg-warn-soft text-warn-text',
    icon: Clock,
  },
  accent: {
    container: 'bg-accent-soft text-accent-text',
    icon: Clock,
  },
  blue: {
    container: 'bg-[#EAF2F8] text-[#2B6291]',
    icon: Wifi,
  },
  neutral: {
    container: 'bg-slate-100 text-slate-700',
    icon: AlertTriangle,
  },
  'solid-orange': {
    // Wajib teks gelap di atas #FFA500 (kontras ~7.86:1)
    container: 'bg-[#FFA500] text-[#1F2430]',
    icon: Clock,
  },
  'solid-cyan': {
    // Wajib teks gelap di atas #83D7EA (kontras ~9.51:1)
    container: 'bg-[#83D7EA] text-[#1F2430]',
    icon: WifiOff,
  },
  'solid-blue': {
    // Teks putih di atas #4688BD sesuai aturan tema admin
    container: 'bg-[#4688BD] text-white',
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
