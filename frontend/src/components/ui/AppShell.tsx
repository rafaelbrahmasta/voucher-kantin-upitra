import React, { useEffect, useRef, useState } from 'react'
import { NavLink } from 'react-router-dom'
import { LogOut, LucideIcon, Menu, Search, X } from 'lucide-react'
import { BrandLogo } from './BrandLogo'
import { CommandSearchItem, CommandSearchModal } from './CommandSearchModal'

export interface AppShellNavItem {
  to: string
  label: string
  icon: LucideIcon
  end?: boolean
  badge?: string | number
  badgeVariant?: 'accent' | 'warning' | 'neutral' | 'danger'
  secondaryBadge?: string | number
  secondaryBadgeVariant?: 'warning' | 'danger'
}

export interface AppShellNavGroup {
  id: string
  title?: string
  items: AppShellNavItem[]
}

export interface AppShellProps {
  theme: 'admin' | 'finance'
  systemSubtitle?: string
  topbarTitle?: string
  navGroups: AppShellNavGroup[]
  sidebarFooter?: React.ReactNode
  searchValue?: string
  onSearchChange?: (val: string) => void
  onSearchSubmit?: (val: string) => void
  searchPlaceholder?: string
  userName: string
  userRole: string
  userInitials: string
  onLogout?: () => void
  showLogoutInTopbar?: boolean
  topbarActions?: React.ReactNode
  commandItems?: CommandSearchItem[]
  children: React.ReactNode
}

const SIDEBAR_COLLAPSED_KEY = 'canteen-sidebar-collapsed'

/**
 * Kerangka utama Canteen UPITRA dengan sidebar kiri tetap (desktop) yang dapat
 * diciutkan dan laci kiri (mobile). Hanya area konten yang di-scroll sehingga
 * sidebar selalu terlihat. Tombol Keluar berada di header kanan.
 */
export function AppShell({
  theme,
  systemSubtitle,
  topbarTitle,
  navGroups,
  sidebarFooter,
  searchValue,
  onSearchChange,
  onSearchSubmit,
  searchPlaceholder = 'Cari halaman atau stan...',
  userName,
  userRole,
  userInitials,
  onLogout,
  showLogoutInTopbar = true,
  topbarActions,
  commandItems,
  children,
}: AppShellProps) {
  const [collapsed, setCollapsed] = useState<boolean>(() => {
    try {
      return window.localStorage.getItem(SIDEBAR_COLLAPSED_KEY) === '1'
    } catch {
      return false
    }
  })
  const [mobileOpen, setMobileOpen] = useState(false)
  const [commandOpen, setCommandOpen] = useState(false)
  const mobileCloseRef = useRef<HTMLButtonElement>(null)

  const hasCommandSearch = Array.isArray(commandItems) && commandItems.length > 0
  const hasSearch = typeof onSearchChange === 'function'

  useEffect(() => {
    try {
      window.localStorage.setItem(SIDEBAR_COLLAPSED_KEY, collapsed ? '1' : '0')
    } catch {
      /* penyimpanan lokal tidak tersedia */
    }
  }, [collapsed])

  useEffect(() => {
    if (!hasCommandSearch) return
    const handleShortcut = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        setCommandOpen((prev) => !prev)
      }
    }
    window.addEventListener('keydown', handleShortcut)
    return () => window.removeEventListener('keydown', handleShortcut)
  }, [hasCommandSearch])

  useEffect(() => {
    if (!mobileOpen) return
    const previousOverflow = document.body.style.overflow
    document.body.style.overflow = 'hidden'
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setMobileOpen(false)
    }
    window.addEventListener('keydown', onKey)
    mobileCloseRef.current?.focus()
    return () => {
      document.body.style.overflow = previousOverflow
      window.removeEventListener('keydown', onKey)
    }
  }, [mobileOpen])

  const renderNavLink = (
    item: AppShellNavItem,
    iconOnly: boolean,
    onNavigate?: () => void,
    compact = false
  ) => {
    const Icon = item.icon
    const hasBadge = item.badge !== undefined && item.badge !== ''
    const hasSecondaryBadge =
      item.secondaryBadge !== undefined && item.secondaryBadge !== ''
    return (
      <NavLink
        key={item.to}
        to={item.to}
        end={item.end}
        title={iconOnly ? item.label : undefined}
        onClick={onNavigate}
        className={({ isActive }) =>
          `group relative flex items-center rounded-[12px] transition-colors duration-150 portal-focus ${
            compact ? 'gap-2.5 text-[13px]' : 'gap-3 text-sm'
          } ${
            iconOnly
              ? compact
                ? 'justify-center px-0 py-2'
                : 'justify-center px-0 py-2.5'
              : compact
                ? 'px-3 py-1.5 min-h-[34px]'
                : 'px-3.5 py-2.5'
          } ${
            isActive
              ? 'bg-accent-soft text-accent-text font-semibold'
              : 'text-muted hover:text-ink hover:bg-frame-bg font-medium'
          }`
        }
      >
        {({ isActive }) => (
          <>
            <span className="relative inline-flex shrink-0">
              <Icon
                className={`${compact ? 'w-[17px] h-[17px]' : 'w-[18px] h-[18px]'} ${
                  isActive ? 'text-accent' : 'text-muted group-hover:text-ink'
                }`}
                strokeWidth={1.75}
                aria-hidden="true"
              />
              {iconOnly && hasBadge && (
                <span
                  className={`absolute -top-1.5 -right-2 min-w-[16px] px-1 rounded-full text-[9px] font-bold leading-4 text-center tabular-nums ${
                    item.badgeVariant === 'danger'
                      ? 'bg-red-600 text-white'
                      : item.badgeVariant === 'warning'
                        ? 'bg-amber-400 text-amber-950'
                        : 'bg-accent text-accent-ink'
                  }`}
                >
                  {item.badge}
                </span>
              )}
              {iconOnly && hasSecondaryBadge && (
                <span className="absolute -bottom-1.5 -right-2 min-w-[16px] px-1 rounded-full bg-amber-400 text-amber-950 text-[9px] font-bold leading-4 text-center tabular-nums">
                  {item.secondaryBadge}
                </span>
              )}
            </span>
            {!iconOnly && <span className="flex-1 truncate leading-tight">{item.label}</span>}
            {!iconOnly && (hasBadge || hasSecondaryBadge) && (
              <span className="inline-flex items-center gap-1 shrink-0">
                {hasBadge && (
                  <span
                    className={`text-[11px] font-semibold px-2 py-0.5 rounded-full tabular-nums ${
                      item.badgeVariant === 'danger'
                        ? 'bg-red-600 text-white'
                        : item.badgeVariant === 'warning'
                          ? 'bg-amber-100 text-amber-800 border border-amber-300'
                          : item.badgeVariant === 'accent'
                            ? 'bg-accent-soft text-accent-text'
                            : 'bg-frame-bg text-muted'
                    }`}
                  >
                    {item.badge}
                  </span>
                )}
                {hasSecondaryBadge && (
                  <span
                    className={`text-[11px] font-semibold px-2 py-0.5 rounded-full tabular-nums ${
                      item.secondaryBadgeVariant === 'danger'
                        ? 'bg-red-600 text-white'
                        : 'bg-amber-100 text-amber-800 border border-amber-300'
                    }`}
                  >
                    {item.secondaryBadge}
                  </span>
                )}
              </span>
            )}
          </>
        )}
      </NavLink>
    )
  }

  const renderNavGroups = (iconOnly: boolean, onNavigate?: () => void, compact = false) => (
    <div className={compact ? 'space-y-2.5' : 'space-y-4'}>
      {navGroups.map((group) => (
        <div key={group.id} className={compact ? 'space-y-0.5' : 'space-y-1'}>
          {group.title &&
            (iconOnly ? (
              <div
                className={`mx-2 border-t border-line/70 ${compact ? 'my-1.5' : 'my-2'}`}
                aria-hidden="true"
              />
            ) : (
              <div
                className={`font-semibold uppercase tracking-wider text-muted ${
                  compact
                    ? 'px-3 pt-0.5 pb-1 text-[10px]'
                    : 'px-3.5 pt-1 pb-1.5 text-[11px]'
                }`}
              >
                {group.title}
              </div>
            ))}
          <div className={compact ? 'space-y-0.5' : 'space-y-1'}>
            {group.items.map((item) => renderNavLink(item, iconOnly, onNavigate, compact))}
          </div>
        </div>
      ))}
    </div>
  )

  const brandBlock = (
    <div className="flex items-center gap-2.5 min-w-0">
      <BrandLogo variant="mark" size="sm" className="w-9 h-9 shrink-0" />
      <div className="min-w-0 leading-tight">
        <div className="text-[15px] font-bold tracking-tight text-ink truncate">
          Canteen <span className="text-accent-text">UPITRA</span>
        </div>
        {systemSubtitle && (
          <div className="text-[11px] text-muted truncate">{systemSubtitle}</div>
        )}
      </div>
    </div>
  )

  return (
    <div data-theme={theme} className="relative min-h-screen text-ink">
      {/* Latar viewport penuh (fixed, tidak terpotong saat konten di-scroll) */}
      <div className="fixed inset-0 z-0 app-bg-canvas" aria-hidden="true" />

      {/* Bingkai setinggi viewport dikurangi margin; hanya konten yang di-scroll */}
      <div className="relative z-10 h-screen w-full p-0 lg:p-4 xl:p-6">
        <div className="mx-auto flex h-full w-full max-w-[1920px] overflow-hidden border border-[#E2E8F0] bg-frame-bg shadow-frame lg:rounded-[24px]">
          {/* Sidebar kiri tetap (desktop >= 1024px) */}
          <aside
            className={`hidden lg:flex lg:h-full lg:flex-col lg:shrink-0 border-r border-line bg-surface transition-[width] duration-200 ${
              collapsed ? 'w-[72px]' : 'w-[248px]'
            }`}
            aria-label="Sidebar navigasi"
          >
            <div className="h-[64px] shrink-0 border-b border-line/70 flex items-center justify-center px-3">
              {!collapsed ? (
                <div className="flex w-full items-center justify-between gap-2">
                  {brandBlock}
                  <button
                    type="button"
                    onClick={() => setCollapsed(true)}
                    aria-expanded={!collapsed}
                    aria-label="Ciutkan sidebar menjadi ikon saja"
                    title="Ciutkan sidebar"
                    className="w-9 h-9 shrink-0 rounded-[10px] flex items-center justify-center text-muted hover:text-ink hover:bg-frame-bg transition-colors cursor-pointer portal-focus"
                  >
                    <Menu className="w-5 h-5" strokeWidth={1.75} aria-hidden="true" />
                  </button>
                </div>
              ) : (
                <button
                  type="button"
                  onClick={() => setCollapsed(false)}
                  aria-expanded={!collapsed}
                  aria-label="Perluas sidebar"
                  title="Perluas sidebar"
                  className="w-10 h-10 rounded-[12px] flex items-center justify-center text-muted hover:text-ink hover:bg-frame-bg transition-colors cursor-pointer portal-focus"
                >
                  <Menu className="w-5 h-5" strokeWidth={1.75} aria-hidden="true" />
                </button>
              )}
            </div>

            <nav
              aria-label="Navigasi utama"
              className={`flex-1 overflow-y-auto py-2 ${collapsed ? 'px-2' : 'px-3'}`}
            >
              {renderNavGroups(collapsed, undefined, true)}
            </nav>

            {!collapsed && sidebarFooter && (
              <div className="shrink-0 border-t border-line/70 p-2.5">{sidebarFooter}</div>
            )}
          </aside>

          {/* Kolom konten: header tetap + area konten scroll */}
          <div className="flex min-w-0 flex-1 flex-col overflow-hidden">
            <header className="h-[72px] lg:h-[64px] shrink-0 bg-surface border-b border-line px-3 sm:px-6 flex items-center justify-between gap-3">
              <div className="flex items-center gap-2 min-w-0">
                <button
                  type="button"
                  onClick={() => setMobileOpen(true)}
                  aria-expanded={mobileOpen}
                  aria-controls="app-mobile-sidebar"
                  aria-label="Buka menu navigasi"
                  className="lg:hidden w-10 h-10 shrink-0 rounded-[12px] flex items-center justify-center text-ink hover:bg-frame-bg transition-colors cursor-pointer portal-focus"
                >
                  <Menu className="w-5 h-5" strokeWidth={1.75} aria-hidden="true" />
                </button>

                <div className="lg:hidden min-w-0">
                  <div className="text-[15px] font-bold tracking-tight text-ink truncate">
                    Canteen <span className="text-accent-text">UPITRA</span>
                  </div>
                  <div className="text-[11px] text-muted truncate">
                    {topbarTitle || systemSubtitle || 'Portal Manajemen'}
                  </div>
                </div>

                <div className="hidden lg:block min-w-0">
                  <div className="text-[15px] font-bold tracking-tight text-ink truncate">
                    {topbarTitle || systemSubtitle || 'Portal Manajemen'}
                  </div>
                  {topbarTitle && systemSubtitle && (
                    <div className="text-[11px] text-muted truncate">{systemSubtitle}</div>
                  )}
                </div>
              </div>

              {/* Pencarian global */}
              <div className="flex-1 flex items-center justify-center min-w-0 max-w-md mx-auto">
                {hasCommandSearch && !hasSearch && (
                  <button
                    type="button"
                    onClick={() => setCommandOpen(true)}
                    className="w-full h-10 px-3.5 rounded-[12px] text-xs sm:text-sm text-muted border border-line/80 transition-colors flex items-center justify-between gap-2 cursor-pointer portal-focus bg-frame-bg hover:bg-surface hover:border-accent/40"
                  >
                    <span className="inline-flex items-center gap-2 min-w-0 truncate">
                      <Search className="w-4 h-4 shrink-0" aria-hidden="true" />
                      <span className="truncate">{searchPlaceholder}</span>
                    </span>
                    <kbd className="hidden sm:inline-flex items-center px-1.5 py-0.5 rounded-md bg-surface border border-line text-[10px] font-mono text-muted shrink-0">
                      Ctrl+K
                    </kbd>
                  </button>
                )}

                {hasSearch && (
                  <form
                    onSubmit={(e) => {
                      e.preventDefault()
                      onSearchSubmit?.(searchValue || '')
                    }}
                    className="relative w-full"
                  >
                    <Search
                      className="w-4 h-4 text-muted absolute left-3.5 top-1/2 -translate-y-1/2 pointer-events-none"
                      aria-hidden="true"
                    />
                    <input
                      type="search"
                      value={searchValue ?? ''}
                      onChange={(e) => onSearchChange?.(e.target.value)}
                      placeholder={searchPlaceholder}
                      aria-label={searchPlaceholder}
                      className="w-full h-10 pl-10 pr-4 rounded-[12px] text-sm text-ink placeholder:text-muted border border-transparent transition-colors focus:outline-none focus:ring-2 bg-frame-bg focus:bg-surface focus:border-accent/50 focus:ring-accent/30"
                    />
                  </form>
                )}
              </div>

              {/* Avatar + Nama + Keluar */}
              <div className="flex items-center gap-2.5 sm:gap-3 shrink-0">
                <div className="flex items-center gap-2.5 pl-1">
                  <div
                    className="w-9 h-9 rounded-full flex items-center justify-center text-xs font-bold shrink-0 bg-accent text-accent-ink"
                    aria-hidden="true"
                  >
                    {userInitials}
                  </div>
                  <div className="hidden md:block leading-tight min-w-0">
                    <div className="text-sm font-semibold text-ink truncate max-w-[160px]">
                      {userName}
                    </div>
                    <div className="text-[11px] text-muted">{userRole}</div>
                  </div>
                </div>

                {topbarActions}
                {showLogoutInTopbar && onLogout && (
                  <button
                    type="button"
                    onClick={onLogout}
                    title="Keluar"
                    aria-label="Keluar"
                    className="h-9 px-3 rounded-[10px] border border-line bg-surface hover:bg-bad-soft hover:border-bad/30 hover:text-bad-text text-muted text-xs font-semibold inline-flex items-center gap-1.5 transition-colors cursor-pointer portal-focus"
                  >
                    <LogOut className="w-4 h-4" strokeWidth={1.75} aria-hidden="true" />
                    <span className="hidden sm:inline">Keluar</span>
                  </button>
                )}
              </div>
            </header>

            <main className="flex-1 overflow-y-auto min-w-0">
              <div className="mx-auto w-full max-w-[1600px] p-4 sm:p-6">{children}</div>
            </main>
          </div>
        </div>
      </div>

      {/* Laci sidebar kiri untuk mobile < 1024px */}
      {mobileOpen && (
        <div className="fixed inset-0 z-50 lg:hidden" role="dialog" aria-modal="true" aria-label="Menu navigasi">
          <div
            className="absolute inset-0 bg-slate-900/45 backdrop-blur-[1px]"
            onClick={() => setMobileOpen(false)}
            aria-hidden="true"
          />
          <div
            id="app-mobile-sidebar"
            className="relative h-full w-[280px] max-w-[85vw] bg-surface border-r border-line shadow-2xl flex flex-col"
          >
            <div className="h-[72px] shrink-0 border-b border-line/70 px-4 flex items-center justify-between gap-3">
              {brandBlock}
              <button
                ref={mobileCloseRef}
                type="button"
                onClick={() => setMobileOpen(false)}
                aria-label="Tutup menu navigasi"
                className="w-10 h-10 shrink-0 rounded-[10px] flex items-center justify-center text-muted hover:text-ink hover:bg-frame-bg transition-colors cursor-pointer portal-focus"
              >
                <X className="w-5 h-5" strokeWidth={1.75} aria-hidden="true" />
              </button>
            </div>

            <nav
              aria-label="Navigasi utama mobile"
              className="flex-1 overflow-y-auto px-3 py-4"
            >
              {renderNavGroups(false, () => setMobileOpen(false))}
            </nav>

            {sidebarFooter && (
              <div className="shrink-0 border-t border-line/70 p-3">{sidebarFooter}</div>
            )}
          </div>
        </div>
      )}

      {hasCommandSearch && (
        <CommandSearchModal
          open={commandOpen}
          onClose={() => setCommandOpen(false)}
          items={commandItems!}
          placeholder={searchPlaceholder}
        />
      )}
    </div>
  )
}
