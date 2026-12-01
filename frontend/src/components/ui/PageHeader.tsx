import React from 'react'
import { Calendar } from 'lucide-react'
import { Card } from './Card'
import { Badge, BadgeTone } from './Badge'

export interface PageHeaderProps {
  title: string
  subtitle?: string
  dateLabel?: string
  periodLabel?: string
  periodTone?: BadgeTone
  extraMeta?: React.ReactNode
  actions?: React.ReactNode
}

/**
 * Hero page header card matching the SimPeg UPITRA dashboard top banner.
 */
export function PageHeader({
  title,
  subtitle,
  dateLabel,
  periodLabel,
  periodTone = 'blue',
  extraMeta,
  actions,
}: PageHeaderProps) {
  return (
    <Card padding="lg">
      <div className="flex flex-col lg:flex-row lg:items-center justify-between gap-4">
        <div className="flex-1 min-w-0">
          {(dateLabel || periodLabel || extraMeta) && (
            <div className="flex items-center gap-2 mb-2 flex-wrap">
              {dateLabel && (
                <div className="inline-flex items-center gap-1.5 text-xs text-ink-secondary font-medium">
                  <Calendar className="w-3.5 h-3.5 text-ink-muted" strokeWidth={1.5} />
                  <span>{dateLabel}</span>
                </div>
              )}
              {dateLabel && periodLabel && <span className="text-ink-muted text-xs">•</span>}
              {periodLabel && <Badge tone={periodTone}>{periodLabel}</Badge>}
              {extraMeta}
            </div>
          )}

          <h1 className="text-2xl sm:text-[28px] font-extrabold text-ink tracking-tight leading-tight">
            {title}
          </h1>

          {subtitle && (
            <p className="text-sm text-ink-secondary mt-1.5 leading-relaxed max-w-2xl">
              {subtitle}
            </p>
          )}
        </div>

        {actions && (
          <div className="flex flex-wrap items-center gap-2.5 shrink-0">{actions}</div>
        )}
      </div>
    </Card>
  )
}
