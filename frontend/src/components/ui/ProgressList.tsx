import React from 'react'
import { LucideIcon } from 'lucide-react'
import { Card } from './Card'

export interface ProgressRowItem {
  label: string
  valueText: string
  secondaryText?: string
  percent: number
  barColorClass?: string
}

export interface ProgressListProps {
  title: string
  subtitle?: string
  icon?: LucideIcon
  items: ProgressRowItem[]
  emptyIcon?: LucideIcon
  emptyText?: string
  footer?: React.ReactNode
  headerAction?: React.ReactNode
}

const defaultColors = [
  'bg-accent',
  'bg-brand-indigo',
  'bg-brand-emerald',
  'bg-accent',
]

/**
 * Reusable progress bar breakdown card matching the lower dashboard cards.
 */
export function ProgressList({
  title,
  subtitle,
  icon: Icon,
  items,
  emptyIcon: EmptyIcon,
  emptyText = 'Belum ada data tersedia.',
  footer,
  headerAction,
}: ProgressListProps) {
  return (
    <Card hoverable padding="lg" className="flex flex-col justify-between h-full">
      <div>
        <div className="flex items-start justify-between gap-3 mb-5">
          <div>
            <h3 className="text-base font-bold text-ink leading-snug">{title}</h3>
            {subtitle && <p className="text-xs text-ink-secondary mt-0.5">{subtitle}</p>}
          </div>
          {headerAction ? (
            headerAction
          ) : Icon ? (
            <div className="w-8 h-8 rounded-lg bg-accent-soft/80 text-accent-text flex items-center justify-center shrink-0">
              <Icon className="w-4 h-4" strokeWidth={1.5} />
            </div>
          ) : null}
        </div>

        {items.length > 0 ? (
          <div className="space-y-4">
            {items.map((item, idx) => (
              <div key={idx} className="space-y-1.5">
                <div className="flex items-center justify-between gap-2 text-xs">
                  <span className="font-semibold text-ink uppercase tracking-wide text-[11px] truncate">
                    {item.label}
                  </span>
                  <div className="text-right shrink-0 tabular-nums">
                    <span className="font-bold text-ink">{item.valueText}</span>
                    {item.secondaryText && (
                      <span className="text-ink-muted ml-1 font-medium">{item.secondaryText}</span>
                    )}
                  </div>
                </div>
                <div className="w-full bg-frame-bg rounded-full h-2 overflow-hidden">
                  <div
                    className={`${
                      item.barColorClass ?? defaultColors[idx % defaultColors.length]
                    } h-2 rounded-full transition-all duration-500`}
                    style={{ width: `${Math.min(100, Math.max(0, item.percent))}%` }}
                  />
                </div>
              </div>
            ))}
          </div>
        ) : (
          <div className="py-10 text-center text-ink-muted text-xs">
            {EmptyIcon && <EmptyIcon className="w-8 h-8 mx-auto text-muted/30 mb-2" strokeWidth={1.5} />}
            <p>{emptyText}</p>
          </div>
        )}
      </div>

      {footer && (
        <div className="mt-5 pt-4 border-t border-line flex items-center justify-between text-xs text-ink-secondary">
          {footer}
        </div>
      )}
    </Card>
  )
}

export interface DistributionChipItem {
  label: string
  count: number | string
}

export interface DistributionGridProps {
  title: string
  subtitle?: string
  icon?: LucideIcon
  items: DistributionChipItem[]
  emptyIcon?: LucideIcon
  emptyText?: string
  footer?: React.ReactNode
}

/**
 * 2-column distribution chip card (matching "Distribusi Golongan" in reference).
 */
export function DistributionGrid({
  title,
  subtitle,
  icon: Icon,
  items,
  emptyIcon: EmptyIcon,
  emptyText = 'Belum ada distribusi data.',
  footer,
}: DistributionGridProps) {
  return (
    <Card hoverable padding="lg" className="flex flex-col justify-between h-full">
      <div>
        <div className="flex items-start justify-between gap-3 mb-5">
          <div>
            <h3 className="text-base font-bold text-ink leading-snug">{title}</h3>
            {subtitle && <p className="text-xs text-ink-secondary mt-0.5">{subtitle}</p>}
          </div>
          {Icon && (
            <div className="w-8 h-8 rounded-lg bg-accent-soft/80 text-accent-text flex items-center justify-center shrink-0">
              <Icon className="w-4 h-4" strokeWidth={1.5} />
            </div>
          )}
        </div>

        {items.length > 0 ? (
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
            {items.map((item, idx) => (
              <div
                key={idx}
                className="flex items-center justify-between gap-2 px-3.5 py-2.5 rounded-xl border border-line bg-subtle/60 hover:border-accent/30 hover:bg-accent-soft/30 transition-colors"
              >
                <span className="text-xs font-medium text-ink truncate" title={item.label}>
                  {item.label}
                </span>
                <span className="px-2 py-0.5 rounded-md bg-accent-soft text-accent-text font-bold text-xs tabular-nums shrink-0">
                  {item.count}
                </span>
              </div>
            ))}
          </div>
        ) : (
          <div className="py-10 text-center text-ink-muted text-xs">
            {EmptyIcon && <EmptyIcon className="w-8 h-8 mx-auto text-muted/30 mb-2" strokeWidth={1.5} />}
            <p>{emptyText}</p>
          </div>
        )}
      </div>

      {footer && (
        <div className="mt-5 pt-4 border-t border-line flex items-center justify-between text-xs text-ink-secondary">
          {footer}
        </div>
      )}
    </Card>
  )
}
