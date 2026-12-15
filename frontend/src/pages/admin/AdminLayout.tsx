import React, { useEffect, useState } from 'react'
import { Outlet, useNavigate } from 'react-router-dom'
import {
  Users,
  IdCard,
  Mail,
  Store,
  ReceiptText,
  Ticket,
  LayoutDashboard,
} from 'lucide-react'
import { api } from '../../services/api'
import { employeesApi } from '../../services/employeesApi'
import { AUTH_EXPIRED_EVENT, resetSessionUnauthorized } from '../../services/authSession'
import { AuthSession } from '../../types'
import { PortalShell } from '../../components/ui'

export default function AdminLayout() {
  const navigate = useNavigate()
  const [session, setSession] = useState<AuthSession | null>(null)
  const [loading, setLoading] = useState(true)
  const [reviewCount, setReviewCount] = useState<number>(0)

  useEffect(() => {
    const onUnauthorized = () => {
      setSession(null)
      setReviewCount(0)
      navigate('/admin/masuk', { replace: true })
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
      if (!data.authenticated || data.role !== 'admin') {
        setSession(null)
        setReviewCount(0)
        navigate('/admin/masuk', { replace: true })
      } else {
        resetSessionUnauthorized()
        setSession(data)
        employeesApi
          .summary()
          .then((sum) => setReviewCount(sum.perlu_tinjauan || 0))
          .catch(() => {})
      }
    } catch (err) {
      setSession(null)
      setReviewCount(0)
      navigate('/admin/masuk', { replace: true })
    } finally {
      setLoading(false)
    }
  }

  const handleLogout = async () => {
    try {
      await api.auth.logout()
      setSession(null)
      setReviewCount(0)
      navigate('/admin/masuk', { replace: true })
    } catch (err) {
      console.error('Logout error', err)
    }
  }

  if (loading || !session) {
    return (
      <div className="min-h-screen bg-canvas flex items-center justify-center text-ink-secondary">
        <div className="flex flex-col items-center gap-3">
          <div className="w-10 h-10 border-4 border-brand-blue border-t-transparent rounded-full animate-spin"></div>
          <p className="text-sm font-medium text-ink-secondary">Memuat Portal Admin IT...</p>
        </div>
      </div>
    )
  }

  const navItems = [
    { to: '/admin', label: 'Dashboard', icon: LayoutDashboard, end: true, badge: '10:00 WIB', badgeTone: 'amber' as const },
    {
      to: '/admin/pegawai',
      label: 'Data Pegawai',
      icon: IdCard,
      end: false,
      badge: reviewCount > 0 ? `${reviewCount} tinjau` : undefined,
      badgeTone: 'amber' as const,
    },
    { to: '/admin/staf', label: 'Dosen & Staf', icon: Users, end: false },
    { to: '/admin/email', label: 'Status Email', icon: Mail, end: false },
    { to: '/admin/tenant', label: 'Stan Kantin', icon: Store, end: false },
    { to: '/admin/voucher', label: 'Riwayat Voucher', icon: Ticket, end: false },
    { to: '/admin/transaksi', label: 'Riwayat Transaksi', icon: ReceiptText, end: false },
  ]

  const categories = [
    { label: 'Dosen Tetap', dotColorClass: 'bg-brand-blue' },
    { label: 'Tenaga Kependidikan', dotColorClass: 'bg-brand-emerald' },
    { label: 'Dosen Tidak Tetap', dotColorClass: 'bg-brand-gold' },
  ]

  const initials = (session?.displayName || 'AD')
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
      brandSubtitle="Sistem Voucher Kantin Digital"
      statusPills={[
        { label: 'PostgreSQL Aktif', tone: 'emerald' },
        { label: 'Rust Backend (Axum)', tone: 'blue' },
      ]}
      userName={session?.displayName || 'Administrator IT'}
      userEmail="admin@upitra.ac.id"
      userRoleLabel="Admin IT"
      userInitials={initials}
      navItems={navItems}
      categoriesTitle="Kategori Penerima"
      categories={categories}
      onLogout={handleLogout}
    >
      <Outlet />
    </PortalShell>
  )
}
