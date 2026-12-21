import React, { useEffect, useState } from 'react'
import { NavLink } from 'react-router-dom'
import { ChevronDown, LogOut, LucideIcon, Menu, Search, X } from 'lucide-react'
import { BrandLogo } from './BrandLogo'
import { CommandSearchItem, CommandSearchModal } from './CommandSearchModal'

export interface AppShellNavItem {
  to: string
  label: string
  icon: LucideIcon
  end?: boolean
  badge?: string | number
  badgeVariant?: 'accent' | 'warning' | 'neutral'
}

export interface AppShellNavGroup {
  id: string
  title?: string
  collapsible?: boolean
  defaultOpen?: boolean
  items: AppShellNavItem[]
}

export interface AppShellProps {
  theme: 'admin' | 'finance'
  systemSubtitle?: string
  topbarTitle?: string
  navGroups: AppShellNavGroup[]
  /** Item menu khusus yang selalu ditempatkan paling bawah pojok kiri (mis. Kelola Akun) */
  bottomAccountItem?: AppShellNavItem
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
  commandItems?: CommandSearchItem[]
  children: React.ReactNode
}

/**
 * Kerangka utama Canteen UPITRA dengan navigasi bawah + tombol hamburger bottom sheet
 * yang rapi di layar desktop lebar (1920x1080) maupun layar kecil.
 * Tombol Keluar selalu berada di header kanan dekat avatar pengguna.
 */
export function AppShell({
  theme,
  systemSubtitle,
  topbarTitle,
  navGroups,
  bottomAccountItem,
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
  commandItems,
  children,
}: AppShellProps) {
  const [menuSheetOpen, setMenuSheetOpen] = useState(false)
  const [commandOpen, setCommandOpen] = useState(false)
  const [openGroups, setOpenGroups] = useState<Record<string, boolean>>(() => {
    const initial: Record<string, boolean> = {}
    navGroups.forEach((g) => {
      initial[g.id] = g.defaultOpen !== false
    })
    return initial
  })

  const hasCommandSearch = Array.isArray(commandItems) && commandItems.length > 0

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
    if (!menuSheetOpen) return
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setMenuSheetOpen(false)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [menuSheetOpen])

  const toggleGroup = (id: string) => {
    setOpenGroups((prev) => ({ ...prev, [id]: !prev[id] }))
  }

  const hasSearch = typeof onSearchChange === 'function'
  const allFlatItems: AppShellNavItem[] = navGroups.flatMap((g) => g.items)
  const dockQuickItems = allFlatItems.slice(0, 4)

  const renderNavLink = (item: AppShellNavItem) => {
    const Icon = item.icon
    return (
      <NavLink
        key={item.to}
        to={item.to}
        end={item.end}
        onClick={() => setMenuSheetOpen(false)}
        className={({ isActive }) =>
          `group flex items-center gap-3 px-3.5 py-2.5 rounded-[12px] text-sm transition-colors duration-150 portal-focus ${
            isActive
              ? 'bg-accent-soft text-accent-text font-semibold'
              : 'text-muted hover:text-ink hover:bg-frame-bg font-medium'
          }`
        }
      >
        {({ isActive }) => (
          <>
            <Icon
              className={`w-[18px] h-[18px] shrink-0 ${
                isActive ? 'text-accent-icon' : 'text-muted group-hover:text-ink'
              }`}
              strokeWidth={1.75}
              aria-hidden="true"
            />
            <span className="flex-1 truncate leading-tight">{item.label}</span>
            {item.badge !== undefined && item.badge !== '' && (
              <span
                className={`text-[11px] font-semibold px-2 py-0.5 rounded-full tabular-nums shrink-0 ${
                  item.badgeVariant === 'warning'
                    ? 'bg-warn-soft text-warn-text'
                    : item.badgeVariant === 'accent'
                      ? 'bg-accent-soft text-accent-text'
                      : 'bg-slate-100 text-slate-700'
                }`}
              >
                {item.badge}
              </span>
            )}
          </>
        )}
      </NavLink>
    )
  }

  return (
    <div
      data-theme={theme}
      className="min-h-screen app-bg-canvas xl:p-4 text-ink antialiased"
    >
      {/* Bingkai mengambang penuh lebar (tanpa sidebar kiri permanen) */}
      <div className="min-h-screen xl:min-h-[calc(100vh-2rem)] bg-frame-bg xl:rounded-[24px] xl:shadow-frame overflow-hidden flex flex-col border border-black/5">
        {/* Topbar */}
        <header className="h-[72px] bg-surface border-b border-line px-4 sm:px-6 flex items-center justify-between gap-4 shrink-0 sticky top-0 z-30">
          {/* Brand + Judul Halaman */}
          <div className="flex items-center gap-3 min-w-0 shrink-0">
            <BrandLogo variant="mark" size="sm" className="w-9 h-9" />
            <div className="min-w-0 leading-tight">
              <div className="text-[15px] font-bold tracking-tight text-ink truncate">
                Canteen <span className="text-accent-text">UPITRA</span>
              </div>
              <div className="text-[11px] text-muted truncate hidden sm:block">
                {topbarTitle || systemSubtitle || 'Portal Manajemen'}
              </div>
            </div>
          </div>

          {/* Search Global / Input */}
          <div className="flex-1 flex items-center justify-center min-w-0 max-w-md mx-auto">
            {hasCommandSearch && !hasSearch && (
              <button
                type="button"
                onClick={() => setCommandOpen(true)}
                className={`w-full h-10 px-3.5 rounded-[12px] text-xs sm:text-sm text-muted border border-line/80 transition-colors flex items-center justify-between gap-2 cursor-pointer portal-focus ${
                  theme === 'finance'
                    ? 'bg-accent-soft hover:border-accent/50'
                    : 'bg-frame-bg hover:bg-surface hover:border-accent/40'
                }`}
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
                  className={`w-full h-10 pl-10 pr-4 rounded-[12px] text-sm text-ink placeholder:text-muted border border-transparent transition-colors focus:outline-none focus:ring-2 ${
                    theme === 'finance'
                      ? 'bg-accent-soft focus:bg-surface focus:border-accent/50 focus:ring-accent/30'
                      : 'bg-frame-bg focus:bg-surface focus:border-accent/50 focus:ring-accent/25'
                  }`}
                />
              </form>
            )}
          </div>

          {/* Avatar + Nama + Keluar (selalu konsisten di kanan atas) */}
          <div className="flex items-center gap-2.5 sm:gap-3 shrink-0">
            <div className="flex items-center gap-2.5 pl-1">
              <div
                className={`w-9 h-9 rounded-full flex items-center justify-center text-xs font-bold shrink-0 ${
                  theme === 'finance'
                    ? 'bg-[#FFA500] text-[#1F2430]'
                    : 'bg-[#4688BD] text-white'
                }`}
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

        {/* Area Konten Utama (ruang bawah aman untuk bar navigasi bawah) */}
        <main className="flex-1 p-4 sm:p-6 pb-28 min-w-0 overflow-x-hidden max-w-[1600px] w-full mx-auto">
          {children}
        </main>
      </div>

      {/* Bottom Sheet Menu Lengkap (dibuka lewat ikon Hamburger di pojok bawah kiri) */}
      {menuSheetOpen && (
        <div
          className="fixed inset-0 z-50 flex items-end justify-start bg-slate-900/40 backdrop-blur-[1px]"
          role="dialog"
          aria-modal="true"
          aria-label="Menu navigasi utama"
          onClick={() => setMenuSheetOpen(false)}
        >
          <div
            className="w-full sm:w-[420px] sm:ml-4 sm:mb-20 max-h-[82vh] bg-surface rounded-t-[24px] sm:rounded-[20px] border border-line shadow-2xl flex flex-col overflow-hidden"
            onClick={(e) => e.stopPropagation()}
          >
            {/* Header sheet */}
            <div className="px-5 py-4 border-b border-line/70 flex items-center justify-between gap-3 shrink-0">
              <div className="flex items-center gap-2.5 min-w-0">
                <BrandLogo variant="mark" size="sm" className="w-8 h-8" />
                <div className="min-w-0">
                  <div className="text-sm font-bold text-ink leading-tight truncate">
                    Menu Canteen UPITRA
                  </div>
                  {systemSubtitle && (
                    <div className="text-[11px] text-muted truncate">{systemSubtitle}</div>
                  )}
                </div>
              </div>
              <button
                type="button"
                onClick={() => setMenuSheetOpen(false)}
                aria-label="Tutup menu"
                className="w-9 h-9 rounded-[10px] flex items-center justify-center text-muted hover:text-ink hover:bg-frame-bg cursor-pointer portal-focus"
              >
                <X className="w-5 h-5" />
              </button>
            </div>

            {/* Daftar grup menu */}
            <nav
              aria-label="Daftar menu lengkap"
              className="flex-1 overflow-y-auto px-4 py-4 space-y-5"
            >
              {navGroups.map((group) => {
                const isOpen = openGroups[group.id] !== false
                return (
                  <div key={group.id} className="space-y-1">
                    {group.title &&
                      (group.collapsible ? (
                        <button
                          type="button"
                          onClick={() => toggleGroup(group.id)}
                          aria-expanded={isOpen}
                          className="w-full px-3 py-1.5 flex items-center justify-between text-[11px] font-semibold uppercase tracking-wider text-muted hover:text-ink rounded-lg transition-colors cursor-pointer portal-focus"
                        >
                          <span>{group.title}</span>
                          <ChevronDown
                            className={`w-3.5 h-3.5 transition-transform duration-150 ${
                              isOpen ? '' : '-rotate-90'
                            }`}
                            aria-hidden="true"
                          />
                        </button>
                      ) : (
                        <div className="px-3 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-muted">
                          {group.title}
                        </div>
                      ))}
                    {isOpen && <div className="space-y-1">{group.items.map(renderNavLink)}</div>}
                  </div>
                )
              })}

              {sidebarFooter && <div className="pt-2">{sidebarFooter}</div>}
            </nav>

            {/* Footer sheet: Kelola Akun (pojok kiri bawah) + Keluar */}
            <div className="px-4 py-3.5 border-t border-line bg-surface-alt/70 flex items-center justify-between gap-2 shrink-0">
              {bottomAccountItem ? (
                <div className="flex-1 min-w-0">{renderNavLink(bottomAccountItem)}</div>
              ) : (
                <div className="flex-1" />
              )}
              {onLogout && (
                <button
                  type="button"
                  onClick={() => {
                    setMenuSheetOpen(false)
                    onLogout()
                  }}
                  className="h-10 px-3.5 rounded-[12px] border border-line bg-surface hover:bg-bad-soft hover:border-bad/30 text-muted hover:text-bad-text text-xs font-semibold inline-flex items-center gap-1.5 transition-colors cursor-pointer shrink-0"
                >
                  <LogOut className="w-4 h-4" strokeWidth={1.75} />
                  <span>Keluar</span>
                </button>
              )}
            </div>
          </div>
        </div>
      )}

      {/* Dock Navigasi Bawah (Responsif desktop 1920x1080 & mobile) */}
      <nav
        aria-label="Navigasi bawah"
        className="fixed bottom-0 left-0 right-0 z-40 pointer-events-none px-3 pb-3 sm:px-5 sm:pb-4"
      >
        <div className="pointer-events-auto max-w-4xl mx-auto bg-surface/95 backdrop-blur-md border border-line rounded-[18px] shadow-[0_8px_30px_rgba(21,27,45,0.12)] px-2 py-2 flex items-center justify-between gap-2">
          {/* Pojok Kiri Bawah: Hamburger Icon + pintasan Kelola Akun */}
          <div className="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              onClick={() => setMenuSheetOpen((prev) => !prev)}
              aria-expanded={menuSheetOpen}
              aria-label="Buka semua menu navigasi"
              className={`min-h-[44px] px-3.5 rounded-[12px] inline-flex items-center gap-2 text-xs font-bold transition-colors cursor-pointer portal-focus ${
                menuSheetOpen
                  ? theme === 'finance'
                    ? 'bg-[#FFA500] text-[#1F2430]'
                    : 'bg-[#4688BD] text-white'
                  : 'bg-frame-bg hover:bg-accent-soft text-ink'
              }`}
            >
              {menuSheetOpen ? (
                <X className="w-5 h-5" strokeWidth={2} />
              ) : (
                <Menu className="w-5 h-5" strokeWidth={2} />
              )}
              <span>Menu</span>
            </button>

            {bottomAccountItem && (() => {
              const Icon = bottomAccountItem.icon
              return (
                <NavLink
                  to={bottomAccountItem.to}
                  className={({ isActive }) =>
                    `hidden sm:inline-flex min-h-[44px] px-3 rounded-[12px] items-center gap-2 text-xs font-semibold transition-colors portal-focus whitespace-nowrap ${
                      isActive
                        ? 'bg-accent-soft text-accent-text'
                        : 'text-muted hover:text-ink hover:bg-frame-bg'
                    }`
                  }
                >
                  <Icon className="w-4 h-4 shrink-0" strokeWidth={1.75} aria-hidden="true" />
                  <span>{bottomAccountItem.label}</span>
                </NavLink>
              )
            })()}
          </div>

          {/* Pintasan cepat menu utama di desktop/tablet */}
          <div className="hidden md:flex items-center gap-1 min-w-0 overflow-x-auto">
            {dockQuickItems.map((item) => {
              const Icon = item.icon
              return (
                <NavLink
                  key={item.to}
                  to={item.to}
                  end={item.end}
                  className={({ isActive }) =>
                    `min-h-[40px] px-3 rounded-[10px] inline-flex items-center gap-1.5 text-xs font-semibold transition-colors whitespace-nowrap portal-focus ${
                      isActive
                        ? theme === 'finance'
                          ? 'bg-[#FFA500] text-[#1F2430]'
                          : 'bg-[#4688BD] text-white'
                        : 'text-muted hover:text-ink hover:bg-frame-bg'
                    }`
                  }
                >
                  <Icon className="w-4 h-4 shrink-0" strokeWidth={1.75} aria-hidden="true" />
                  <span>{item.label}</span>
                </NavLink>
              )
            })}
          </div>

          {/* Kanan: Aksi cari cepat mobile / info ringkas */}
          <div className="flex items-center gap-1.5 shrink-0">
            {hasCommandSearch && (
              <button
                type="button"
                onClick={() => setCommandOpen(true)}
                aria-label="Cari cepat"
                className="min-h-[44px] px-3 rounded-[12px] bg-frame-bg hover:bg-accent-soft text-muted hover:text-ink inline-flex items-center gap-1.5 text-xs font-semibold transition-colors cursor-pointer"
              >
                <Search className="w-4 h-4" strokeWidth={1.75} />
                <span className="hidden lg:inline">Cari</span>
              </button>
            )}
          </div>
        </div>
      </nav>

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
