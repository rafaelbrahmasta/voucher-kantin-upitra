import React from 'react'
import { NavLink } from 'react-router-dom'
import { LucideIcon } from 'lucide-react'

export interface SidebarItemProps {
  to: string
  label: string
  icon: LucideIcon
  end?: boolean
  badge?: string | number
  badgeTone?: 'blue' | 'amber' | 'slate'
  onClick?: () => void
}

/**
 * Accessible sidebar navigation link with active solid-blue state and optional pill badge.
 */
export function SidebarItem({
  to,
  label,
  icon: Icon,
  end = false,
  badge,
  badgeTone = 'slate',
  onClick,
}: SidebarItemProps) {
  return (
    <NavLink
      to={to}
      end={end}
      onClick={onClick}
      className={({ isActive }) =>
        `flex items-center gap-3 px-3 min-h-[42px] py-2 rounded-lg text-sm font-medium transition-colors duration-150 ${
          isActive
            ? 'bg-brand-blue text-white font-semibold shadow-sm'
            : 'text-ink-secondary hover:text-ink hover:bg-slate-50'
        }`
      }
    >
      {({ isActive }) => {
        const pillStyle = isActive
          ? 'bg-white/20 text-white border-transparent'
          : badgeTone === 'amber'
          ? 'bg-amber-50 text-amber-700 border-amber-200/80'
          : badgeTone === 'blue'
          ? 'bg-blue-50 text-blue-700 border-blue-200/80'
          : 'bg-slate-100 text-slate-600 border-slate-200/80'

        return (
          <>
            <Icon
              className={`w-[18px] h-[18px] shrink-0 ${isActive ? 'text-white' : 'text-ink-muted'}`}
              strokeWidth={1.5}
            />
            <span className="flex-1 truncate leading-tight">{label}</span>
            {badge !== undefined && badge !== '' && (
              <span
                className={`text-[11px] font-semibold px-2 py-0.5 rounded-full border shrink-0 tabular-nums ${pillStyle}`}
              >
                {badge}
              </span>
            )}
          </>
        )
      }}
    </NavLink>
  )
}
