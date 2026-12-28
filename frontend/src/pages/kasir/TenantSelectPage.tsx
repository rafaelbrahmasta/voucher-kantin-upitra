import React, { useEffect, useState } from 'react'
import { useNavigate, Link } from 'react-router-dom'
import {
  ArrowLeft,
  ArrowRight,
  CheckCircle2,
  Loader2,
  LogOut,
  MapPin,
  RefreshCw,
  Store,
} from 'lucide-react'
import { api } from '../../services/api'
import { ScanTenantOption } from '../../types'
import { Badge, BrandLogo, Card } from '../../components/ui'

function TenantLogo({ tenant }: { tenant: ScanTenantOption }) {
  const [imgError, setImgError] = useState(false)
  if (!tenant.has_logo || imgError) {
    return (
      <div className="w-12 h-12 rounded-xl bg-blue-50 text-blue-600 border border-blue-100 flex items-center justify-center shrink-0">
        <Store className="w-6 h-6" strokeWidth={1.75} />
      </div>
    )
  }
  return (
    <img
      src={`/api/tenants/${tenant.id}/avatar`}
      alt={tenant.name}
      onError={() => setImgError(true)}
      className="w-12 h-12 rounded-xl object-cover border border-line shrink-0 bg-subtle"
    />
  )
}

export default function TenantSelectPage() {
  const navigate = useNavigate()
  const [loading, setLoading] = useState(true)
  const [tenants, setTenants] = useState<ScanTenantOption[]>([])
  const [selectingId, setSelectingId] = useState<number | null>(null)
  const [unpairing, setUnpairing] = useState(false)
  const [error, setError] = useState('')
  const [activeStall, setActiveStall] = useState<{ tenantId: number; stall: string } | null>(null)

  const loadTenants = async () => {
    const res = await api.kasir.getSelectableTenants()
    if (!res.masterPaired) {
      navigate('/scan/masuk', { replace: true })
      return
    }
    setTenants(res.tenants || [])
  }

  useEffect(() => {
    let active = true
    const init = async () => {
      try {
        const me = await api.kasir.me()
        if (!active) return
        if (!me.masterPaired) {
          if (me.authenticated && me.role === 'tenant') {
            window.location.assign('/scan')
            return
          }
          navigate('/scan/masuk', { replace: true })
          return
        }
        if (me.authenticated && me.role === 'tenant' && me.tenantId) {
          setActiveStall({
            tenantId: me.tenantId,
            stall: me.stall || me.displayName || 'Stan Kantin',
          })
        }
        await loadTenants()
      } catch {
        if (active) navigate('/scan/masuk', { replace: true })
      } finally {
        if (active) setLoading(false)
      }
    }
    void init()
    return () => {
      active = false
    }
  }, [navigate])

  const handleEnterTenant = async (t: ScanTenantOption) => {
    if (selectingId !== null || unpairing) return
    setSelectingId(t.id)
    setError('')
    try {
      const res = await api.kasir.selectTenant(t.id)
      localStorage.setItem(
        'upitra_kasir_session',
        JSON.stringify({
          authenticated: true,
          role: 'tenant',
          tenantId: res.tenant_id,
          stall: res.stall || t.name,
        })
      )
      window.location.assign('/scan')
    } catch (err: any) {
      setError(err?.message || 'Gagal masuk ke stan kantin.')
      setSelectingId(null)
    }
  }

  const handleDeviceLogout = async () => {
    if (unpairing || selectingId !== null) return
    setUnpairing(true)
    setError('')
    try {
      localStorage.removeItem('upitra_kasir_session')
      await api.kasir.logout('all')
    } finally {
      navigate('/scan/masuk', { replace: true })
    }
  }

  return (
    <div
      data-theme="kasir"
      className="min-h-screen bg-canvas flex flex-col justify-between p-4 font-system text-ink"
    >
      {/* Top Bar */}
      <div className="max-w-md w-full mx-auto pt-6 flex items-center justify-between gap-2">
        <Link
          to="/"
          className="min-h-[40px] inline-flex items-center gap-1.5 text-xs font-semibold text-ink-secondary hover:text-brand-blue transition-colors"
        >
          <ArrowLeft className="w-4 h-4" strokeWidth={1.5} />
          <span>Beranda UPITRA</span>
        </Link>
        <Badge tone="emerald">Perangkat Terpairing</Badge>
      </div>

      {/* Main Card */}
      <Card padding="lg" className="w-full max-w-md mx-auto my-6 space-y-4">
        <div className="text-center">
          <div className="flex justify-center mb-3">
            <BrandLogo variant="full" size="lg" />
          </div>
          <h1 className="text-xl font-extrabold text-ink">Pilih Stan Kasir</h1>
          <p className="text-xs text-ink-secondary mt-1">
            Canteen UPITRA · Sesi perangkat aktif
          </p>
        </div>

        {error && (
          <div className="bg-rose-50 border border-rose-200 rounded-xl px-4 py-3 text-xs text-rose-700 font-medium">
            {error}
          </div>
        )}

        {loading ? (
          <div className="py-10 flex items-center justify-center gap-2 text-xs text-ink-secondary">
            <Loader2 className="w-4 h-4 animate-spin text-blue-600" />
            <span>Memuat daftar stan kantin...</span>
          </div>
        ) : (
          <div className="space-y-3">
            {activeStall && (
              <button
                type="button"
                onClick={() => window.location.assign('/scan')}
                className="w-full min-h-[44px] flex items-center justify-between gap-2 px-4 py-2.5 rounded-xl bg-emerald-50 border border-emerald-200 text-emerald-800 text-xs font-semibold hover:bg-emerald-100 transition-colors cursor-pointer"
              >
                <span className="flex items-center gap-2 truncate">
                  <CheckCircle2 className="w-4 h-4 shrink-0" />
                  <span className="truncate">Lanjutkan sebagai {activeStall.stall}</span>
                </span>
                <ArrowRight className="w-4 h-4 shrink-0" />
              </button>
            )}

            <div className="flex items-center justify-between pt-1">
              <span className="text-[11px] font-bold uppercase tracking-wider text-ink-secondary">
                Daftar Stan Aktif ({tenants.length})
              </span>
              <button
                type="button"
                onClick={() => void loadTenants()}
                className="inline-flex items-center gap-1 text-[11px] font-semibold text-blue-600 hover:underline cursor-pointer"
              >
                <RefreshCw className="w-3 h-3" />
                <span>Muat ulang</span>
              </button>
            </div>

            {tenants.length === 0 ? (
              <div className="py-6 text-center text-xs text-ink-muted border border-dashed border-line rounded-xl">
                Belum ada stan kantin aktif. Hubungi Admin IT untuk mengaktifkan stan.
              </div>
            ) : (
              <div className="space-y-2.5 max-h-[380px] overflow-y-auto pr-0.5">
                {tenants.map((t) => {
                  const busy = selectingId === t.id
                  const isCurrent = activeStall?.tenantId === t.id
                  return (
                    <div
                      key={t.id}
                      className={`p-3 rounded-xl border flex items-center gap-3 transition-colors ${
                        isCurrent
                          ? 'bg-blue-50/70 border-blue-500'
                          : 'bg-surface border-line hover:border-blue-300'
                      }`}
                    >
                      <TenantLogo tenant={t} />
                      <div className="flex-1 min-w-0">
                        <div className="text-sm font-bold text-ink truncate">{t.name}</div>
                        <div className="text-[11px] text-ink-secondary flex items-center gap-1 truncate mt-0.5">
                          <MapPin className="w-3 h-3 shrink-0 text-ink-muted" />
                          <span className="truncate">
                            {t.stall || 'Pujasera UPITRA'}
                            {t.menu_category ? ` · ${t.menu_category}` : ''}
                          </span>
                        </div>
                      </div>
                      <button
                        type="button"
                        disabled={selectingId !== null || unpairing}
                        onClick={() => void handleEnterTenant(t)}
                        className="shrink-0 min-h-[38px] px-3.5 py-2 rounded-xl bg-blue-600 hover:bg-blue-700 text-white text-xs font-bold inline-flex items-center gap-1.5 transition-colors disabled:opacity-50 cursor-pointer"
                      >
                        {busy ? (
                          <Loader2 className="w-3.5 h-3.5 animate-spin" />
                        ) : (
                          <>
                            <span>Masuk</span>
                            <ArrowRight className="w-3.5 h-3.5" />
                          </>
                        )}
                      </button>
                    </div>
                  )
                })}
              </div>
            )}

            {/* Footer: Keluar dari Perangkat (putus pairing penuh) */}
            <div className="pt-2 border-t border-line">
              <button
                type="button"
                disabled={unpairing || selectingId !== null}
                onClick={() => void handleDeviceLogout()}
                className="w-full min-h-[42px] flex items-center justify-center gap-2 py-2 px-4 rounded-xl border border-line bg-surface hover:bg-rose-50 hover:border-rose-200 text-xs font-semibold text-ink-secondary hover:text-rose-700 transition-colors cursor-pointer disabled:opacity-40"
              >
                {unpairing ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <LogOut className="w-3.5 h-3.5" />
                )}
                <span>Keluar dari Perangkat</span>
              </button>
            </div>
          </div>
        )}
      </Card>

      <div className="text-center text-xs text-ink-muted pb-4 font-medium">
        © 2026 Universitas Pignatelli Triputra
      </div>
    </div>
  )
}
