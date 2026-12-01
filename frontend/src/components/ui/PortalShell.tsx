import React, { useState } from 'react'
import { Link } from 'react-router-dom'
import { LogOut, Menu, X } from 'lucide-react'
import { BrandLogo } from './BrandLogo'
import { SidebarItem, SidebarItemProps } from './SidebarItem'
import { StatusPill, BadgeTone } from './Badge'

export interface PortalCategory {
  label: string
  dotColorClass: string
}

export interface PortalShellProps {
  brandFirst: string
  brandSecond: string
  brandVersion?: string
  brandSubtitle: string
  brandLogoSrc?: string
  statusPills: Array<{ label: string; tone?: BadgeTone }>
  userName: string
  userEmail: string
  userRoleLabel: string
  userInitials: string
  navItems: Omit<SidebarItemProps, 'onClick'>[]
  categoriesTitle?: string
  categories: PortalCategory[]
  onLogout: () => void
  children: React.ReactNode
}

/**
 * Full-width top header + fixed-width left sidebar layout shell
 * modeled after the SimPeg UPITRA reference UI.
 */
export function PortalShell({
  brandFirst,
  brandSecond,
  brandVersion = 'v1.0',
  brandSubtitle,
  brandLogoSrc,
  statusPills,
  userName,
  userEmail,
  userRoleLabel,
  userInitials,
  navItems,
  categoriesTitle = 'Kategori',
  categories,
  onLogout,
  children,
}: PortalShellProps) {
  const [sidebarOpen, setSidebarOpen] = useState(false)

  const renderSidebarNav = () => (
    <div className="flex flex-col h-full py-5 px-3 overflow-y-auto">
      {/* Main menu group */}
      <div>
        <p className="text-[11px] font-semibold text-ink-muted uppercase tracking-widest px-3 mb-2.5">
          Menu Utama
        </p>
        <div className="space-y-1">
          {navItems.map((item) => (
            <SidebarItem
              key={item.to}
              {...item}
              onClick={() => setSidebarOpen(false)}
            />
          ))}
        </div>
      </div>

      {/* Category group */}
      {categories.length > 0 && (
        <div className="mt-6 pt-5 border-t border-slate-100">
          <p className="text-[11px] font-semibold text-ink-muted uppercase tracking-widest px-3 mb-2.5">
            {categoriesTitle}
          </p>
          <div className="space-y-1 px-3">
            {categories.map((cat) => (
              <div key={cat.label} className="flex items-center gap-2.5 py-1.5">
                <span className={`w-2 h-2 rounded-full shrink-0 ${cat.dotColorClass}`} />
                <span className="text-xs text-ink-secondary font-medium">{cat.label}</span>
              </div>
            ))}
          </div>
        </div>
      )}

      {/* Mobile-only account summary + logout inside drawer */}
      <div className="mt-auto pt-5 border-t border-slate-100 lg:hidden">
        <div className="px-2 py-2 flex items-center gap-3">
          <div className="w-9 h-9 rounded-full bg-brand-blue text-white flex items-center justify-center font-bold text-xs shrink-0">
            {userInitials}
          </div>
          <div className="min-w-0 flex-1">
            <div className="text-xs font-bold text-ink truncate">{userName}</div>
            <div className="text-[11px] text-ink-secondary truncate">{userEmail}</div>
          </div>
        </div>
      </div>
    </div>
  )

  return (
    <div className="min-h-screen bg-canvas flex flex-col font-sans text-ink">
      {/* ── Full-Width Top Header ── */}
      <header className="sticky top-0 z-30 h-16 bg-surface border-b border-line px-4 sm:px-6 flex items-center justify-between gap-4 shrink-0">
        {/* Left: mobile menu button + Brand */}
        <div className="flex items-center gap-3 min-w-0">
          <button
            type="button"
            onClick={() => setSidebarOpen(true)}
            aria-label="Buka menu navigasi"
            className="lg:hidden min-w-[40px] min-h-[40px] flex items-center justify-center rounded-xl text-ink-secondary hover:bg-slate-100 transition-colors"
          >
            <Menu className="w-5 h-5" strokeWidth={1.5} />
          </button>

          <Link to="/" className="flex items-center gap-3 group min-w-0">
            <BrandLogo variant="mark" size="sm" src={brandLogoSrc} />
            <div className="min-w-0">
              <div className="flex items-center gap-2">
                <span className="font-extrabold text-[15px] text-ink leading-tight truncate">
                  {brandFirst} <span className="text-brand-blue">{brandSecond}</span>
                </span>
                <span className="text-[10px] bg-slate-100 text-ink-secondary border border-line px-1.5 py-0.5 rounded-md font-semibold">
                  {brandVersion}
                </span>
              </div>
              <p className="text-[11px] text-ink-secondary font-medium leading-tight truncate mt-0.5 hidden sm:block">
                {brandSubtitle}
              </p>
            </div>
          </Link>
        </div>

        {/* Right: status pills + user info + logout */}
        <div className="flex items-center gap-3 shrink-0">
          <div className="hidden md:flex items-center gap-2.5">
            {statusPills.map((pill) => (
              <StatusPill key={pill.label} label={pill.label} tone={pill.tone} />
            ))}
          </div>

          <div className="hidden sm:flex items-center gap-2.5 pl-2 md:border-l md:border-line">
            <div className="w-9 h-9 rounded-full bg-brand-blue text-white flex items-center justify-center font-bold text-sm shrink-0">
              {userInitials}
            </div>
            <div className="min-w-0 max-w-[190px]">
              <div className="flex items-center gap-1.5">
                <span className="text-xs font-bold text-ink truncate">{userName}</span>
                <span className="text-[10px] bg-blue-50 text-brand-blue border border-blue-100 px-2 py-0.5 rounded-md font-semibold shrink-0">
                  {userRoleLabel}
                </span>
              </div>
              <div className="text-[11px] text-ink-muted truncate">{userEmail}</div>
            </div>
          </div>

          <button
            type="button"
            onClick={onLogout}
            className="min-h-[40px] inline-flex items-center gap-1.5 text-xs font-semibold text-ink-secondary hover:text-rose-600 bg-surface hover:bg-rose-50 border border-line hover:border-rose-200 px-3.5 py-2 rounded-xl transition-colors cursor-pointer"
          >
            <LogOut className="w-4 h-4" strokeWidth={1.5} />
            <span className="hidden sm:inline">Keluar</span>
          </button>
        </div>
      </header>

      {/* ── Body: Sidebar + Main Content ── */}
      <div className="flex-1 flex min-h-0">
        {/* Desktop Sidebar */}
        <aside className="hidden lg:flex flex-col w-[265px] shrink-0 bg-surface border-r border-line sticky top-16 h-[calc(100vh-4rem)]">
          {renderSidebarNav()}
        </aside>

        {/* Mobile Drawer Backdrop */}
        {sidebarOpen && (
          <div
            className="fixed inset-0 z-40 bg-slate-900/40 backdrop-blur-sm lg:hidden"
            onClick={() => setSidebarOpen(false)}
          />
        )}

        {/* Mobile Drawer */}
        <aside
          className={`fixed left-0 top-0 z-50 h-full w-[265px] bg-surface border-r border-line shadow-2xl transform transition-transform duration-300 lg:hidden flex flex-col ${
            sidebarOpen ? 'translate-x-0' : '-translate-x-full'
          }`}
        >
          <div className="h-16 px-4 border-b border-line flex items-center justify-between shrink-0">
            <div className="flex items-center gap-2.5 min-w-0">
              <BrandLogo variant="mark" size="sm" src={brandLogoSrc} />
              <span className="font-extrabold text-sm text-ink truncate">
                {brandFirst} <span className="text-brand-blue">{brandSecond}</span>
              </span>
            </div>
            <button
              type="button"
              onClick={() => setSidebarOpen(false)}
              aria-label="Tutup menu navigasi"
              className="min-w-[40px] min-h-[40px] flex items-center justify-center rounded-xl text-ink-secondary hover:bg-slate-100"
            >
              <X className="w-5 h-5" strokeWidth={1.5} />
            </button>
          </div>
          <div className="flex-1 overflow-y-auto">{renderSidebarNav()}</div>
        </aside>

        {/* Main Content + Footer */}
        <div className="flex-1 flex flex-col min-w-0">
          <main className="flex-1 p-4 sm:p-6 lg:p-8">{children}</main>
          <footer className="border-t border-line bg-surface px-6 py-3.5 text-center text-xs text-ink-muted">
            © 2026 Universitas Pignatelli Triputra · Sistem Voucher Kantin Digital
          </footer>
        </div>
      </div>
    </div>
  )
}
