import React from 'react'

export type BadgeTone = 'blue' | 'emerald' | 'amber' | 'rose' | 'slate' | 'indigo'

const toneClasses: Record<BadgeTone, string> = {
  blue: 'bg-accent-soft text-accent-text border-accent/30',
  emerald: 'bg-good-soft text-good-text border-good-border',
  amber: 'bg-warn-soft text-warn-text border-warn-border',
  rose: 'bg-bad-soft text-bad-text border-bad-border',
  slate: 'bg-slate-100 text-slate-600 border-slate-200',
  indigo: 'bg-cyan-soft text-cyan-text border-cyan/30',
}

const dotClasses: Record<BadgeTone, string> = {
  blue: 'bg-accent',
  emerald: 'bg-good',
  amber: 'bg-warn',
  rose: 'bg-bad',
  slate: 'bg-slate-400',
  indigo: 'bg-cyan',
}

export interface BadgeProps {
  children: React.ReactNode
  tone?: BadgeTone
  dot?: boolean
  className?: string
  title?: string
}

/**
 * Soft rounded-full badge for statuses, counts, and periods.
 */
export function Badge({ children, tone = 'blue', dot = false, className = '', title }: BadgeProps) {
  return (
    <span
      title={title}
      className={`inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full text-[11px] font-semibold border whitespace-nowrap ${toneClasses[tone]} ${className}`}
    >
      {dot && <span className={`w-2 h-2 rounded-full shrink-0 ${dotClasses[tone]}`} />}
      {children}
    </span>
  )
}

export interface StatusPillProps {
  label: string
  tone?: BadgeTone
  className?: string
}

/**
 * Clean top-bar system status pill with colored dot indicator.
 */
export function StatusPill({ label, tone = 'emerald', className = '' }: StatusPillProps) {
  return (
    <div
      className={`inline-flex items-center gap-2 px-3 py-1.5 rounded-full bg-surface border border-line text-xs font-medium text-ink shadow-card ${className}`}
    >
      <span className={`w-2 h-2 rounded-full shrink-0 ${dotClasses[tone]}`} />
      <span>{label}</span>
    </div>
  )
}
