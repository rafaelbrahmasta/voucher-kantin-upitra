import React, { useEffect, useState } from 'react'
import { Outlet, useNavigate } from 'react-router-dom'
import {
  LayoutDashboard,
  HandCoins,
  ReceiptText,
} from 'lucide-react'
import { api } from '../../services/api'
import { AUTH_EXPIRED_EVENT, resetSessionUnauthorized } from '../../services/authSession'
import { AuthSession } from '../../types'
import { PortalShell } from '../../components/ui'

export default function FinanceLayout() {
  const navigate = useNavigate()
  const [session, setSession] = useState<AuthSession | null>(null)
  const [loading, setLoading] = useState(true)

  useEffect(() => {
    const onUnauthorized = () => {
      setSession(null)
      navigate('/finance/masuk', { replace: true })
    }
    window.addEventListener(AUTH_EXPIRED_EVENT, onUnauthorized)
    checkAuth()
    return () => {
      window.removeEventListener(AUTH_EXPIRED_EVENT, onUnauthorized)
    }
  }, [navigate])

  const checkAuth = async () => {
    try {
      const data = await api.auth.me()
      if (!data.authenticated || (data.role !== 'finance' && data.role !== 'admin')) {
        setSession(null)
        navigate('/finance/masuk', { replace: true })
      } else {
        resetSessionUnauthorized()
        setSession(data)
      }
    } catch (err) {
      setSession(null)
      navigate('/finance/masuk', { replace: true })
    } finally {
      setLoading(false)
    }
  }

  const handleLogout = async () => {
    try {
      await api.auth.logout()
      setSession(null)
      navigate('/finance/masuk', { replace: true })
    } catch (err) {
      console.error('Logout error', err)
    }
  }

  if (loading || !session) {
    return (
      <div className="min-h-screen bg-canvas flex items-center justify-center text-ink-secondary">
        <div className="flex flex-col items-center gap-3">
          <div className="w-10 h-10 border-4 border-brand-blue border-t-transparent rounded-full animate-spin"></div>
          <p className="text-sm font-medium text-ink-secondary">Memuat Portal Biro Keuangan...</p>
        </div>
      </div>
    )
  }

  const navItems = [
    { to: '/finance', label: 'Ringkasan Kas', icon: LayoutDashboard, end: true },
    { to: '/finance/pencairan', label: 'Rekap Pencairan Stan', icon: HandCoins, end: false, badge: '16:00 WIB', badgeTone: 'amber' as const },
    { to: '/finance/transaksi', label: 'Audit Transaksi', icon: ReceiptText, end: false },
  ]

  const categories = [
    { label: 'Voucher Terpotong', dotColorClass: 'bg-brand-emerald' },
    { label: 'Sisa Kuota', dotColorClass: 'bg-brand-blue' },
    { label: 'Menunggu Pencairan', dotColorClass: 'bg-brand-gold' },
  ]

  const initials = (session?.displayName || 'BK')
    .split(' ')
    .map((w) => w[0])
    .join('')
    .slice(0, 2)
    .toUpperCase()

  return (
    <PortalShell
      brandFirst="Canteen"
      brandSecond="UPITRA"
      brandVersion="v1.0"
      brandSubtitle="Portal Audit & Pencairan Keuangan"
      statusPills={[
        { label: 'PostgreSQL Aktif', tone: 'emerald' },
        { label: 'Live Sync Aktif', tone: 'blue' },
      ]}
      userName={session?.displayName || 'Biro Keuangan'}
      userEmail="finance@upitra.ac.id"
      userRoleLabel="Finance"
      userInitials={initials}
      navItems={navItems}
      categoriesTitle="Status Subsidi"
      categories={categories}
      onLogout={handleLogout}
    >
      <Outlet context={{ role: session.role }} />
    </PortalShell>
  )
}
