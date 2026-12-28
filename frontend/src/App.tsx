import React, { Suspense, lazy } from 'react'
import { Routes, Route } from 'react-router-dom'

const Fallback = () => (
  <div className="min-h-screen bg-canvas flex items-center justify-center font-sans text-ink-secondary">
    <div className="flex items-center gap-3">
      <div className="w-5 h-5 border-2 border-brand-blue border-t-transparent rounded-full animate-spin" />
      <span className="text-xs font-semibold">Memuat halaman...</span>
    </div>
  </div>
)

// Admin IT Pages (dimuat secara lazy — tidak dimuat pada /scan atau /masuk)
const AdminLayout = lazy(() => import('./pages/admin/AdminLayout'))
const AdminDashboard = lazy(() => import('./pages/admin/AdminDashboard'))
const AdminEmployeesPage = lazy(() => import('./pages/admin/AdminEmployeesPage'))
const AdminStaffPage = lazy(() => import('./pages/admin/AdminStaffPage'))
const AdminMailPage = lazy(() => import('./pages/admin/AdminMailPage'))
const AdminTenantsPage = lazy(() => import('./pages/admin/AdminTenantsPage'))
const AdminTenantDetailPage = lazy(() => import('./pages/admin/AdminTenantDetailPage'))
const AdminTransactionsPage = lazy(() => import('./pages/admin/AdminTransactionsPage'))
const AdminVoucherPage = lazy(() => import('./pages/admin/AdminVoucherPage'))
const AdminAccountsPage = lazy(() => import('./pages/admin/AdminAccountsPage'))
const AdminLoginPage = lazy(() => import('./pages/admin/AdminLoginPage'))

// Finance Pages (dimuat secara lazy — tidak dimuat pada /scan atau /masuk)
const FinanceLayout = lazy(() => import('./pages/finance/FinanceLayout'))
const FinanceDashboard = lazy(() => import('./pages/finance/FinanceDashboard'))
const FinancePayoutsPage = lazy(() => import('./pages/finance/FinancePayoutsPage'))
const FinanceAccountsPage = lazy(() => import('./pages/finance/FinanceAccountsPage'))
const FinanceLoginPage = lazy(() => import('./pages/finance/FinanceLoginPage'))

// Kasir Pages (dimuat secara lazy — tidak menarik kode admin atau finance)
const ScanPage = lazy(() => import('./pages/kasir/ScanPage'))
const KasirLoginPage = lazy(() => import('./pages/kasir/KasirLoginPage'))
const TenantSelectPage = lazy(() => import('./pages/kasir/TenantSelectPage'))

// Halaman beranda (dimuat secara lazy — tidak dimuat pada /scan atau /scan/masuk)
const HomePage = lazy(() => import('./pages/home/HomePage'))

export default function App() {
  return (
    <Routes>
      <Route path="/" element={<Suspense fallback={<Fallback />}><HomePage /></Suspense>} />

      {/* Admin IT Routes (lazy) */}
      <Route path="/admin/masuk" element={<Suspense fallback={<Fallback />}><AdminLoginPage /></Suspense>} />
      <Route path="/admin" element={<Suspense fallback={<Fallback />}><AdminLayout /></Suspense>}>
        <Route index element={<Suspense fallback={<Fallback />}><AdminDashboard /></Suspense>} />
        <Route path="pegawai" element={<Suspense fallback={<Fallback />}><AdminEmployeesPage /></Suspense>} />
        <Route path="staf" element={<Suspense fallback={<Fallback />}><AdminStaffPage /></Suspense>} />
        <Route path="email" element={<Suspense fallback={<Fallback />}><AdminMailPage /></Suspense>} />
        <Route path="tenant" element={<Suspense fallback={<Fallback />}><AdminTenantsPage /></Suspense>} />
        <Route path="stan/:id" element={<Suspense fallback={<Fallback />}><AdminTenantDetailPage /></Suspense>} />
        <Route path="transaksi" element={<Suspense fallback={<Fallback />}><AdminTransactionsPage /></Suspense>} />
        <Route path="voucher" element={<Suspense fallback={<Fallback />}><AdminVoucherPage /></Suspense>} />
        <Route path="vouchers" element={<Suspense fallback={<Fallback />}><AdminVoucherPage /></Suspense>} />
        <Route path="akun" element={<Suspense fallback={<Fallback />}><AdminAccountsPage /></Suspense>} />
      </Route>

      {/* Finance Routes (lazy) */}
      <Route path="/finance/masuk" element={<Suspense fallback={<Fallback />}><FinanceLoginPage /></Suspense>} />
      <Route path="/finance" element={<Suspense fallback={<Fallback />}><FinanceLayout /></Suspense>}>
        <Route index element={<Suspense fallback={<Fallback />}><FinanceDashboard /></Suspense>} />
        <Route path="pencairan" element={<Suspense fallback={<Fallback />}><FinancePayoutsPage /></Suspense>} />
        <Route path="payouts" element={<Suspense fallback={<Fallback />}><FinancePayoutsPage /></Suspense>} />
        <Route path="transaksi" element={<Suspense fallback={<Fallback />}><AdminTransactionsPage /></Suspense>} />
        <Route path="akun" element={<Suspense fallback={<Fallback />}><FinanceAccountsPage /></Suspense>} />
      </Route>

      {/* Kasir / Scanner Routes (lazy) */}
      <Route path="/scan/masuk" element={<Suspense fallback={<Fallback />}><KasirLoginPage /></Suspense>} />
      <Route path="/scan/tenant-select" element={<Suspense fallback={<Fallback />}><TenantSelectPage /></Suspense>} />
      <Route path="/scan" element={<Suspense fallback={<Fallback />}><ScanPage /></Suspense>} />

      {/* Fallback route */}
      <Route path="*" element={<Suspense fallback={<Fallback />}><HomePage /></Suspense>} />
    </Routes>
  )
}
