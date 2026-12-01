import React from 'react'

export interface CardProps extends React.HTMLAttributes<HTMLDivElement> {
  /** Adds subtle lift/shadow on hover */
  hoverable?: boolean
  /** Highlights the card with a crisp primary blue border */
  highlighted?: boolean
  /** Padding preset */
  padding?: 'none' | 'sm' | 'md' | 'lg'
}

const paddingMap = {
  none: '',
  sm: 'p-4',
  md: 'p-5',
  lg: 'p-6',
}

/**
 * Reusable white surface card matching the SimPeg UPITRA visual system.
 */
export function Card({
  children,
  className = '',
  hoverable = false,
  highlighted = false,
  padding = 'lg',
  ...rest
}: CardProps) {
  return (
    <div
      className={`bg-surface rounded-2xl border shadow-card transition-all duration-200 ${
        highlighted ? 'border-blue-300/90' : 'border-line'
      } ${hoverable ? 'hover:shadow-card-hover hover:border-blue-200' : ''} ${
        paddingMap[padding]
      } ${className}`}
      {...rest}
    >
      {children}
    </div>
  )
}
