import React, { useEffect, useRef, useState } from 'react'
import { useNavigate, Link } from 'react-router-dom'
import {
  ArrowLeft,
  ArrowRight,
  AlertCircle,
  Loader2,
  LogOut,
  MapPin,
  RefreshCw,
  Store,
} from 'lucide-react'
import { api } from '../../services/api'
import { ScanTenantOption } from '../../types'
import { Badge, BrandLogo, Card } from '../../components/ui'

const API_BASE = (import.meta.env.VITE_API_URL || '').replace(/\/+$/, '') + '/api'
const FETCH_TIMEOUT_MS = 5000

function TenantLogo({ tenant }: { tenant: ScanTenantOption }) {
  const [imgError, setImgError] = useState(false)
  if (!tenant.has_logo || imgError) {
    return (
      <div className="w-12 h-12 rounded-xl bg-blue-50 text-blue-600 border border-blue-100 flex items-center justify-center shrink-0">
        <Store className="w-6 h-6" strokeWidth={1.75} aria-hidden="true" />
      </div>
    )
  }
  return (
    <img
      src={`${API_BASE}/tenants/${tenant.id}/avatar`}
      alt={tenant.name}
      width={48}
      height={48}
      onError={() => setImgError(true)}
      className="w-12 h-12 rounded-xl object-cover border border-line shrink-0 bg-subtle"
    />
  )
}

export default function TenantSelectPage() {
  const navigate = useNavigate()
  const [loading, setLoading] = useState(true)
  const [tenants, setTenants] = useState<ScanTenantOption[]>([])
  const [error, setError] = useState('')
  const [selectingId, setSelectingId] = useState<number | null>(null)
  const [unpairing, setUnpairing] = useState(false)
  const fetchedOnceRef = useRef(false)

  const fetchTenants = async (force = false) => {
    if (!force && (fetchedOnceRef.current || tenants.length > 0)) return
    fetchedOnceRef.current = true
    setLoading(true)
    setError('')

    const controller = new AbortController()
    const timeoutId = window.setTimeout(() => controller.abort(), FETCH_TIMEOUT_MS)

    try {
      const res = await fetch(`${API_BASE}/scan/tenants`, {
        method: 'GET',
        credentials: 'include',
        headers: { 'Content-Type': 'application/json' },
        signal: controller.signal,
      })

      if (res.status === 401) {
        navigate('/scan/masuk', { replace: true })
        return
      }

      if (!res.ok) {
        throw new Error(`HTTP ${res.status}`)
      }

      const data = (await res.json()) as {
        tenants?: ScanTenantOption[]
        masterPaired?: boolean
      }
      setTenants(Array.isArray(data.tenants) ? data.tenants : [])
    } catch {
      setError('Gagal memuat, coba lagi')
    } finally {
      window.clearTimeout(timeoutId)
      setLoading(false)
    }
  }

  useEffect(() => {
    if (tenants.length > 0) return
    void fetchTenants()
  }, [])

  const handleRetry = () => {
    void fetchTenants(true)
  }

  const handleEnterTenant = async (t: ScanTenantOption) => {
    if (selectingId !== null || unpairing) return
    setSelectingId(t.id)
    setError('')

    const controller = new AbortController()
    const timeoutId = window.setTimeout(() => controller.abort(), FETCH_TIMEOUT_MS)

    try {
      const res = await fetch(`${API_BASE}/scan/select-tenant`, {
        method: 'POST',
        credentials: 'include',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ tenant_id: t.id }),
        signal: controller.signal,
      })

      const body = await res.json().catch(() => null)

      if (res.status === 401) {
        navigate('/scan/masuk', { replace: true })
        return
      }

      if (!res.ok || !body?.ok) {
        throw new Error(body?.error || 'Gagal memilih stan kantin.')
      }

      localStorage.setItem(
        'upitra_kasir_session',
        JSON.stringify({
          authenticated: true,
          role: 'tenant',
          tenantId: body.tenant_id ?? t.id,
          stall: body.stall || t.name,
        })
      )
      window.location.assign('/scan')
    } catch (err: any) {
      setError(err?.name === 'AbortError' ? 'Permintaan habis waktu, coba lagi.' : err?.message || 'Gagal masuk ke stan kantin.')
      setSelectingId(null)
    } finally {
      window.clearTimeout(timeoutId)
    }
  }

  const handleLogout = async () => {
    if (unpairing || selectingId !== null) return
    setUnpairing(true)
    try {
      localStorage.removeItem('upitra_kasir_session')
      await api.kasir.logout('all')
    } catch {
      /* abaikan error logout agar tetap kembali ke halaman masuk */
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
          <ArrowLeft className="w-4 h-4" strokeWidth={1.5} aria-hidden="true" />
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
            Canteen UPITRA · Pilih stan yang beroperasi
          </p>
        </div>

        {loading ? (
          <div className="py-10 flex flex-col items-center justify-center gap-2.5 text-xs text-ink-secondary">
            <Loader2 className="w-5 h-5 animate-spin text-blue-600" aria-hidden="true" />
            <span>Memuat daftar stan…</span>
          </div>
        ) : error && tenants.length === 0 ? (
          <div className="py-6 px-4 rounded-xl bg-rose-50 border border-rose-200 text-center space-y-3">
            <AlertCircle className="w-6 h-6 text-rose-600 mx-auto" aria-hidden="true" />
            <p className="text-xs font-semibold text-rose-800">{error}</p>
            <button
              type="button"
              onClick={handleRetry}
              className="min-h-[38px] px-4 py-2 rounded-xl bg-rose-600 hover:bg-rose-700 text-white text-xs font-bold inline-flex items-center gap-1.5 transition-colors cursor-pointer"
            >
              <RefreshCw className="w-3.5 h-3.5" aria-hidden="true" />
              <span>Coba Lagi</span>
            </button>
          </div>
        ) : (
          <div className="space-y-3">
            {error && (
              <div className="bg-rose-50 border border-rose-200 rounded-xl px-4 py-3 text-xs text-rose-700 font-medium">
                {error}
              </div>
            )}

            <div className="flex items-center justify-between pt-1">
              <span className="text-[11px] font-bold uppercase tracking-wider text-ink-secondary tabular-nums">
                Daftar Stan Aktif ({tenants.length})
              </span>
              <button
                type="button"
                onClick={handleRetry}
                className="inline-flex items-center gap-1 text-[11px] font-semibold text-blue-600 hover:underline cursor-pointer"
              >
                <RefreshCw className="w-3 h-3" aria-hidden="true" />
                <span>Muat ulang</span>
              </button>
            </div>

            {tenants.length === 0 ? (
              <div className="py-6 text-center text-xs text-ink-muted border border-dashed border-line rounded-xl">
                Tidak ada stan aktif
              </div>
            ) : (
              <div className="space-y-2.5 max-h-[380px] overflow-y-auto pr-0.5">
                {tenants.map((t) => {
                  const busy = selectingId === t.id
                  return (
                    <div
                      key={t.id}
                      className="p-3 rounded-xl border border-line bg-surface hover:border-blue-300 flex items-center gap-3 transition-colors"
                    >
                      <TenantLogo tenant={t} />
                      <div className="flex-1 min-w-0">
                        <div className="text-sm font-bold text-ink truncate">{t.name}</div>
                        <div className="text-[11px] text-ink-secondary flex items-center gap-1 truncate mt-0.5">
                          <MapPin className="w-3 h-3 shrink-0 text-ink-muted" aria-hidden="true" />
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
                          <Loader2 className="w-3.5 h-3.5 animate-spin" aria-hidden="true" />
                        ) : (
                          <>
                            <span>Masuk</span>
                            <ArrowRight className="w-3.5 h-3.5" aria-hidden="true" />
                          </>
                        )}
                      </button>
                    </div>
                  )
                })}
              </div>
            )}
          </div>
        )}

        {/* Footer: Keluar */}
        <div className="pt-2 border-t border-line">
          <button
            type="button"
            disabled={unpairing || selectingId !== null}
            onClick={() => void handleLogout()}
            className="w-full min-h-[42px] flex items-center justify-center gap-2 py-2 px-4 rounded-xl border border-line bg-surface hover:bg-rose-50 hover:border-rose-200 text-xs font-semibold text-ink-secondary hover:text-rose-700 transition-colors cursor-pointer disabled:opacity-40"
          >
            {unpairing ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" aria-hidden="true" />
            ) : (
              <LogOut className="w-3.5 h-3.5" aria-hidden="true" />
            )}
            <span>Keluar</span>
          </button>
        </div>
      </Card>

      <div className="text-center text-xs text-ink-muted pb-4 font-medium">
        © 2026 Universitas Pignatelli Triputra
      </div>
    </div>
  )
}
