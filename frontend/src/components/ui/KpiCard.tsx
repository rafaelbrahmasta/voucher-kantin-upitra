import React from 'react'
import { LucideIcon } from 'lucide-react'
import { Link } from 'react-router-dom'
import { ChangeBadge } from './ChangeBadge'

export interface KpiCardProps {
  label: string
  value: React.ReactNode
  unit?: string
  icon: LucideIcon
  iconClassName?: string
  changePercent?: number
  comparisonText?: string
  comparisonNode?: React.ReactNode
  badgeNode?: React.ReactNode
  invertChangeColor?: boolean
  to?: string
  className?: string
}

/**
 * Kartu KPI seragam Canteen UPITRA: putih, rounded-16, garis halus, angka tabular.
 */
export function KpiCard({
  label,
  value,
  unit,
  icon: Icon,
  iconClassName = 'bg-accent-soft text-accent-icon',
  changePercent,
  comparisonText,
  comparisonNode,
  badgeNode,
  invertChangeColor = false,
  to,
  className = '',
}: KpiCardProps) {
  const content = (
    <div
      className={`bg-surface rounded-[16px] border border-line shadow-sm p-5 h-full flex flex-col justify-between transition-all duration-150 ${
        to ? 'hover:shadow-card-hover hover:border-accent/50' : ''
      } ${className}`}
    >
      <div className="flex items-start justify-between gap-3">
        <span className="text-xs font-medium text-muted leading-snug">{label}</span>
        <span
          className={`w-8 h-8 rounded-[10px] flex items-center justify-center shrink-0 ${iconClassName}`}
          aria-hidden="true"
        >
          <Icon className="w-4 h-4" strokeWidth={1.75} />
        </span>
      </div>

      <div className="mt-3">
        <div className="flex items-baseline gap-1.5 flex-wrap">
          <span className="text-2xl sm:text-[26px] font-bold tracking-tight text-ink tabular-nums leading-tight">
            {value}
          </span>
          {unit && <span className="text-xs font-medium text-muted">{unit}</span>}
          {badgeNode}
        </div>

        {(comparisonNode !== undefined || changePercent !== undefined || comparisonText) && (
          <div className="mt-2.5 flex items-center gap-1.5 flex-wrap">
            {comparisonNode !== undefined ? (
              comparisonNode
            ) : changePercent !== undefined ? (
              <ChangeBadge
                percent={changePercent}
                comparison={comparisonText}
                invertColor={invertChangeColor}
              />
            ) : (
              <span className="text-[11px] text-muted">{comparisonText}</span>
            )}
          </div>
        )}
      </div>
    </div>
  )

  if (to) {
    return (
      <Link to={to} className="block h-full rounded-[16px] portal-focus">
        {content}
      </Link>
    )
  }

  return content
}
