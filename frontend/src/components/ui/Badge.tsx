import React from 'react'

export type BadgeTone = 'blue' | 'emerald' | 'amber' | 'rose' | 'slate' | 'indigo'

const toneClasses: Record<BadgeTone, string> = {
  blue: 'bg-blue-50 text-blue-700 border-blue-200/80',
  emerald: 'bg-emerald-50 text-emerald-700 border-emerald-200/80',
  amber: 'bg-amber-50 text-amber-800 border-amber-200/80',
  rose: 'bg-rose-50 text-rose-700 border-rose-200/80',
  slate: 'bg-slate-100 text-slate-600 border-slate-200/80',
  indigo: 'bg-indigo-50 text-indigo-700 border-indigo-200/80',
}

const dotClasses: Record<BadgeTone, string> = {
  blue: 'bg-blue-500',
  emerald: 'bg-emerald-500',
  amber: 'bg-amber-500',
  rose: 'bg-rose-500',
  slate: 'bg-slate-400',
  indigo: 'bg-indigo-500',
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
