import React, { Suspense, lazy } from 'react'
import { Routes, Route, Link } from 'react-router-dom'
import { Shield, Coins, QrCode, ArrowRight } from 'lucide-react'
import { BrandLogo, Card, Badge, StatusPill } from './components/ui'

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
const AdminTransactionsPage = lazy(() => import('./pages/admin/AdminTransactionsPage'))
const AdminLoginPage = lazy(() => import('./pages/admin/AdminLoginPage'))

// Finance Pages (dimuat secara lazy — tidak dimuat pada /scan atau /masuk)
const FinanceLayout = lazy(() => import('./pages/finance/FinanceLayout'))
const FinanceDashboard = lazy(() => import('./pages/finance/FinanceDashboard'))
const FinancePayoutsPage = lazy(() => import('./pages/finance/FinancePayoutsPage'))
const FinanceLoginPage = lazy(() => import('./pages/finance/FinanceLoginPage'))

// Kasir Pages (dimuat secara lazy — tidak menarik kode admin atau finance)
const ScanPage = lazy(() => import('./pages/kasir/ScanPage'))
const KasirLoginPage = lazy(() => import('./pages/kasir/KasirLoginPage'))

function HomePage() {
  return (
    <div className="min-h-screen bg-canvas text-ink flex flex-col justify-between font-sans">
      {/* Full-Width White Header */}
      <header className="sticky top-0 z-30 h-16 bg-surface border-b border-line px-4 sm:px-6 flex items-center">
        <div className="max-w-6xl w-full mx-auto flex items-center justify-between gap-4">
          <div className="flex items-center gap-3">
            <BrandLogo variant="mark" size="sm" />
            <div>
              <div className="flex items-center gap-2">
                <h1 className="font-extrabold text-ink text-base leading-tight">
                  Canteen <span className="text-brand-blue">UPITRA</span>
                </h1>
                <span className="text-[10px] bg-slate-100 text-ink-secondary border border-line px-1.5 py-0.5 rounded-md font-semibold">
                  v1.0
                </span>
              </div>
              <p className="text-[11px] text-ink-secondary font-medium leading-tight">
                Sistem Voucher Kantin Digital
              </p>
            </div>
          </div>

          <div className="flex items-center gap-2.5">
            <StatusPill label="Portal Kampus" tone="emerald" className="hidden sm:inline-flex" />
            <Badge tone="blue">10:00 – 16:00 WIB</Badge>
          </div>
        </div>
      </header>

      {/* Main Hero */}
      <main className="max-w-5xl w-full mx-auto px-4 sm:px-6 py-12 sm:py-16 flex-1 flex flex-col justify-center">
        <div className="text-center max-w-2xl mx-auto mb-12">
          <div className="mb-5 flex justify-center">
            <BrandLogo variant="full" size="md" />
          </div>
          <div className="mb-4 flex justify-center">
            <Badge tone="blue" dot>
              Subsidi Voucher Rp5.000 · Jam Berlaku 10:00 – 16:00 WIB
            </Badge>
          </div>
          <h2 className="text-3xl sm:text-4xl font-extrabold tracking-tight mb-4 text-ink leading-tight">
            Sistem Digital Voucher Kantin Kampus
          </h2>
          <p className="text-ink-secondary text-sm sm:text-base leading-relaxed">
            Portal terpadu untuk kasir stan kantin, manajemen data penerima voucher dosen & staf, serta audit realisasi anggaran subsidi kampus.
          </p>
        </div>

        {/* Portal Cards */}
        <div className="grid grid-cols-1 md:grid-cols-3 gap-6">
          {/* Card 1: Kasir */}
          <Link to="/scan" className="group block rounded-2xl focus-visible:outline-2">
            <Card hoverable padding="lg" className="h-full flex flex-col justify-between group-hover:border-emerald-300">
              <div>
                <div className="flex items-center justify-between mb-5">
                  <span className="text-[11px] font-semibold uppercase tracking-wider text-ink-secondary">
                    Operasional Stan
                  </span>
                  <div className="w-10 h-10 rounded-xl bg-emerald-50 border border-emerald-100 text-emerald-600 flex items-center justify-center">
                    <QrCode className="w-5 h-5" strokeWidth={1.5} />
                  </div>
                </div>
                <h3 className="font-bold text-lg mb-1.5 text-ink group-hover:text-emerald-700 transition-colors">
                  Kasir Stan Kantin
                </h3>
                <p className="text-xs text-ink-secondary leading-relaxed mb-6">
                  Scan QR voucher dosen/staf via kamera HP dan klaim pesanan menu makan/minum mitra kantin.
                </p>
              </div>
              <div className="pt-3 border-t border-slate-100 flex items-center justify-between text-xs font-semibold text-emerald-700 min-h-[32px]">
                <span>Buka Scanner</span>
                <ArrowRight className="w-4 h-4 group-hover:translate-x-1 transition-transform" strokeWidth={1.5} />
              </div>
            </Card>
          </Link>

          {/* Card 2: Admin Super IT */}
          <Link to="/admin" className="group block rounded-2xl focus-visible:outline-2">
            <Card hoverable highlighted padding="lg" className="h-full flex flex-col justify-between">
              <div>
                <div className="flex items-center justify-between mb-5">
                  <span className="text-[11px] font-semibold uppercase tracking-wider text-brand-blue">
                    Pengelola Sistem
                  </span>
                  <div className="w-10 h-10 rounded-xl bg-blue-50 border border-blue-100 text-brand-blue flex items-center justify-center">
                    <Shield className="w-5 h-5" strokeWidth={1.5} />
                  </div>
                </div>
                <h3 className="font-bold text-lg mb-1.5 text-ink group-hover:text-brand-blue transition-colors">
                  Admin Super IT
                </h3>
                <p className="text-xs text-ink-secondary leading-relaxed mb-6">
                  Kelola master data dosen & staf, penerbitan kuota voucher harian, dan stan kantin mitra.
                </p>
              </div>
              <div className="pt-3 border-t border-slate-100 flex items-center justify-between text-xs font-semibold text-brand-blue min-h-[32px]">
                <span>Masuk Portal IT</span>
                <ArrowRight className="w-4 h-4 group-hover:translate-x-1 transition-transform" strokeWidth={1.5} />
              </div>
            </Card>
          </Link>

          {/* Card 3: Biro Keuangan */}
          <Link to="/finance" className="group block rounded-2xl focus-visible:outline-2">
            <Card hoverable padding="lg" className="h-full flex flex-col justify-between group-hover:border-amber-300">
              <div>
                <div className="flex items-center justify-between mb-5">
                  <span className="text-[11px] font-semibold uppercase tracking-wider text-ink-secondary">
                    Audit & Pencairan
                  </span>
                  <div className="w-10 h-10 rounded-xl bg-amber-50 border border-amber-100 text-amber-600 flex items-center justify-center">
                    <Coins className="w-5 h-5" strokeWidth={1.5} />
                  </div>
                </div>
                <h3 className="font-bold text-lg mb-1.5 text-ink group-hover:text-amber-700 transition-colors">
                  Biro Keuangan
                </h3>
                <p className="text-xs text-ink-secondary leading-relaxed mb-6">
                  Audit realisasi subsidi voucher, ringkasan anggaran, dan validasi pencairan dana kasir stan.
                </p>
              </div>
              <div className="pt-3 border-t border-slate-100 flex items-center justify-between text-xs font-semibold text-amber-700 min-h-[32px]">
                <span>Buka Keuangan</span>
                <ArrowRight className="w-4 h-4 group-hover:translate-x-1 transition-transform" strokeWidth={1.5} />
              </div>
            </Card>
          </Link>
        </div>
      </main>

      {/* Footer */}
      <footer className="border-t border-line bg-surface px-6 py-4 text-center text-xs text-ink-muted">
        © 2026 Universitas Pignatelli Triputra · Sistem Voucher Kantin Digital
      </footer>
    </div>
  )
}

export default function App() {
  return (
    <Routes>
      <Route path="/" element={<HomePage />} />

      {/* Admin IT Routes (lazy) */}
      <Route path="/admin/masuk" element={<Suspense fallback={<Fallback />}><AdminLoginPage /></Suspense>} />
      <Route path="/admin" element={<Suspense fallback={<Fallback />}><AdminLayout /></Suspense>}>
        <Route index element={<Suspense fallback={<Fallback />}><AdminDashboard /></Suspense>} />
        <Route path="pegawai" element={<Suspense fallback={<Fallback />}><AdminEmployeesPage /></Suspense>} />
        <Route path="staf" element={<Suspense fallback={<Fallback />}><AdminStaffPage /></Suspense>} />
        <Route path="email" element={<Suspense fallback={<Fallback />}><AdminMailPage /></Suspense>} />
        <Route path="tenant" element={<Suspense fallback={<Fallback />}><AdminTenantsPage /></Suspense>} />
        <Route path="transaksi" element={<Suspense fallback={<Fallback />}><AdminTransactionsPage /></Suspense>} />
      </Route>

      {/* Finance Routes (lazy) */}
      <Route path="/finance/masuk" element={<Suspense fallback={<Fallback />}><FinanceLoginPage /></Suspense>} />
      <Route path="/finance" element={<Suspense fallback={<Fallback />}><FinanceLayout /></Suspense>}>
        <Route index element={<Suspense fallback={<Fallback />}><FinanceDashboard /></Suspense>} />
        <Route path="pencairan" element={<Suspense fallback={<Fallback />}><FinancePayoutsPage /></Suspense>} />
        <Route path="payouts" element={<Suspense fallback={<Fallback />}><FinancePayoutsPage /></Suspense>} />
        <Route path="transaksi" element={<Suspense fallback={<Fallback />}><AdminTransactionsPage /></Suspense>} />
      </Route>

      {/* Kasir / Scanner Routes (lazy) */}
      <Route path="/scan/masuk" element={<Suspense fallback={<Fallback />}><KasirLoginPage /></Suspense>} />
      <Route path="/scan" element={<Suspense fallback={<Fallback />}><ScanPage /></Suspense>} />

      {/* Fallback route */}
      <Route path="*" element={<HomePage />} />
    </Routes>
  )
}
