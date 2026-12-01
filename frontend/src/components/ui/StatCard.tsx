import React from 'react'
import { ArrowRight, LucideIcon } from 'lucide-react'
import { Link } from 'react-router-dom'
import { Card } from './Card'
import { Badge, BadgeTone } from './Badge'

export interface StatCardProps {
  label: string
  value: React.ReactNode
  unit?: string
  badge?: { text: string; tone?: BadgeTone }
  icon: LucideIcon
  iconTone?: 'blue' | 'emerald' | 'amber' | 'indigo' | 'slate'
  footerText: React.ReactNode
  footerTo?: string
  footerIcon?: React.ReactNode
  highlighted?: boolean
  valueClassName?: string
}

const iconToneClasses: Record<NonNullable<StatCardProps['iconTone']>, string> = {
  blue: 'bg-blue-50 text-blue-600 border-blue-100',
  emerald: 'bg-emerald-50 text-emerald-600 border-emerald-100',
  amber: 'bg-amber-50 text-amber-600 border-amber-100',
  indigo: 'bg-indigo-50 text-indigo-600 border-indigo-100',
  slate: 'bg-slate-100 text-slate-600 border-slate-200',
}

/**
 * KPI statistic card matching the 4-column dashboard summary cards.
 */
export function StatCard({
  label,
  value,
  unit,
  badge,
  icon: Icon,
  iconTone = 'blue',
  footerText,
  footerTo,
  footerIcon,
  highlighted = false,
  valueClassName = 'text-ink',
}: StatCardProps) {
  const footerContent = (
    <div className="mt-4 pt-3 border-t border-slate-100 flex items-center justify-between gap-2 text-xs">
      <div className="text-ink-secondary font-medium truncate">{footerText}</div>
      {footerIcon ?? <ArrowRight className="w-3.5 h-3.5 text-ink-muted shrink-0" strokeWidth={1.5} />}
    </div>
  )

  return (
    <Card hoverable highlighted={highlighted} padding="md" className="flex flex-col justify-between">
      <div>
        <div className="flex items-start justify-between gap-3">
          <span className="text-[11px] font-semibold text-ink-secondary uppercase tracking-wider leading-snug">
            {label}
          </span>
          <div
            className={`w-9 h-9 rounded-xl border flex items-center justify-center shrink-0 ${iconToneClasses[iconTone]}`}
          >
            <Icon className="w-4 h-4" strokeWidth={1.5} />
          </div>
        </div>

        <div className="mt-3 flex items-baseline flex-wrap gap-x-2 gap-y-1">
          <span className={`text-3xl font-extrabold tracking-tight tabular-nums ${valueClassName}`}>
            {value}
          </span>
          {unit && <span className="text-sm font-medium text-ink-secondary">{unit}</span>}
          {badge && (
            <Badge tone={badge.tone ?? 'emerald'} className="ml-0.5 self-center">
              {badge.text}
            </Badge>
          )}
        </div>
      </div>

      {footerTo ? (
        <Link
          to={footerTo}
          className="block rounded-lg -mx-1 px-1 hover:bg-slate-50/80 transition-colors"
        >
          {footerContent}
        </Link>
      ) : (
        footerContent
      )}
    </Card>
  )
}
