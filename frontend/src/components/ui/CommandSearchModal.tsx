import React, { useEffect, useMemo, useRef, useState } from 'react'
import { Search, X, CornerDownLeft, LucideIcon } from 'lucide-react'

export interface CommandSearchItem {
  id: string
  label: string
  group: string
  subtitle?: string
  keywords?: string
  icon?: LucideIcon
  onSelect: () => void
}

export interface CommandSearchModalProps {
  open: boolean
  onClose: () => void
  items: CommandSearchItem[]
  placeholder?: string
  title?: string
}

/**
 * Pencarian global ringan (Ctrl+K / Cmd+K) tanpa dependensi eksternal.
 * Dipakai di Admin Super IT, Finance, dan Kasir.
 */
export function CommandSearchModal({
  open,
  onClose,
  items,
  placeholder = 'Ketik nama halaman, fitur, atau stan kantin...',
  title = 'Pencarian cepat',
}: CommandSearchModalProps) {
  const [query, setQuery] = useState('')
  const [activeIndex, setActiveIndex] = useState(0)
  const inputRef = useRef<HTMLInputElement>(null)

  useEffect(() => {
    if (open) {
      setQuery('')
      setActiveIndex(0)
      const t = window.setTimeout(() => inputRef.current?.focus(), 20)
      return () => window.clearTimeout(t)
    }
  }, [open])

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase()
    if (!q) return items
    return items.filter((it) => {
      const hay = `${it.label} ${it.group} ${it.subtitle || ''} ${it.keywords || ''}`.toLowerCase()
      return hay.includes(q)
    })
  }, [items, query])

  useEffect(() => {
    setActiveIndex(0)
  }, [query])

  useEffect(() => {
    if (!open) return
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault()
        onClose()
      } else if (e.key === 'ArrowDown') {
        e.preventDefault()
        setActiveIndex((idx) => (filtered.length > 0 ? (idx + 1) % filtered.length : 0))
      } else if (e.key === 'ArrowUp') {
        e.preventDefault()
        setActiveIndex((idx) =>
          filtered.length > 0 ? (idx - 1 + filtered.length) % filtered.length : 0
        )
      } else if (e.key === 'Enter' && filtered[activeIndex]) {
        e.preventDefault()
        filtered[activeIndex].onSelect()
        onClose()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [open, filtered, activeIndex, onClose])

  if (!open) return null

  // Kelompokkan hasil sesuai group
  const groups: Array<{ group: string; entries: Array<{ item: CommandSearchItem; flatIndex: number }> }> = []
  const map = new Map<string, Array<{ item: CommandSearchItem; flatIndex: number }>>()
  filtered.forEach((item, flatIndex) => {
    const list = map.get(item.group) || []
    list.push({ item, flatIndex })
    map.set(item.group, list)
  })
  map.forEach((entries, group) => groups.push({ group, entries }))

  return (
    <div
      className="fixed inset-0 z-[70] bg-slate-900/50 backdrop-blur-[1px] flex items-start justify-center p-4 pt-16 sm:pt-24"
      role="dialog"
      aria-modal="true"
      aria-label={title}
      onClick={onClose}
    >
      <div
        className="w-full max-w-lg bg-surface rounded-[18px] border border-line shadow-2xl overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Bar input */}
        <div className="flex items-center gap-3 px-4 py-3 border-b border-line">
          <Search className="w-4 h-4 text-muted shrink-0" aria-hidden="true" />
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={placeholder}
            aria-label={placeholder}
            className="flex-1 bg-transparent text-sm text-ink placeholder:text-muted focus:outline-none"
          />
          <button
            type="button"
            onClick={onClose}
            aria-label="Tutup pencarian"
            className="w-7 h-7 rounded-lg flex items-center justify-center text-muted hover:text-ink hover:bg-frame-bg cursor-pointer"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Daftar hasil */}
        <div className="max-h-[56vh] overflow-y-auto p-2 space-y-3">
          {filtered.length === 0 ? (
            <div className="py-10 text-center text-xs text-muted">
              Tidak ada halaman, fitur, atau stan yang cocok dengan &ldquo;{query}&rdquo;.
            </div>
          ) : (
            groups.map(({ group, entries }) => (
              <div key={group} className="space-y-1">
                <div className="px-3 pt-1 text-[10px] font-semibold uppercase tracking-wider text-muted">
                  {group}
                </div>
                {entries.map(({ item, flatIndex }) => {
                  const Icon = item.icon
                  const active = flatIndex === activeIndex
                  return (
                    <button
                      key={item.id}
                      type="button"
                      onMouseEnter={() => setActiveIndex(flatIndex)}
                      onClick={() => {
                        item.onSelect()
                        onClose()
                      }}
                      className={`w-full px-3 py-2.5 rounded-[12px] flex items-center gap-3 text-left transition-colors cursor-pointer ${
                        active ? 'bg-accent-soft text-accent-text' : 'text-ink hover:bg-frame-bg'
                      }`}
                    >
                      {Icon && (
                        <Icon
                          className={`w-4 h-4 shrink-0 ${
                            active ? 'text-accent-icon' : 'text-muted'
                          }`}
                          strokeWidth={1.75}
                          aria-hidden="true"
                        />
                      )}
                      <div className="flex-1 min-w-0">
                        <div className="text-sm font-semibold truncate">{item.label}</div>
                        {item.subtitle && (
                          <div className="text-[11px] text-muted truncate">{item.subtitle}</div>
                        )}
                      </div>
                      {active && (
                        <CornerDownLeft className="w-3.5 h-3.5 text-accent-icon shrink-0" aria-hidden="true" />
                      )}
                    </button>
                  )
                })}
              </div>
            ))
          )}
        </div>

        {/* Footer shortcut */}
        <div className="px-4 py-2 border-t border-line bg-surface-alt flex items-center justify-between text-[11px] text-muted">
          <span>Gunakan ↑ ↓ untuk memilih, Enter untuk membuka</span>
          <span className="font-mono">Esc</span>
        </div>
      </div>
    </div>
  )
}
