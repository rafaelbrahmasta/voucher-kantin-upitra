import React, { useEffect, useState } from 'react'
import { useNavigate, Link } from 'react-router-dom'
import {
  ArrowRight,
  Loader2,
  KeyRound,
  ArrowLeft,
  Store,
  LogOut,
  CheckCircle2,
  RefreshCw,
} from 'lucide-react'
import { api } from '../../services/api'
import { ScanTenantOption } from '../../types'
import { BrandLogo, Card, Badge } from '../../components/ui'

type Step = 'code' | 'select_stall'

export default function KasirLoginPage() {
  const navigate = useNavigate()
  const [step, setStep] = useState<Step>('code')
  const [code, setCode] = useState('')
  const [error, setError] = useState('')
  const [loading, setLoading] = useState(false)
  const [checkingSession, setCheckingSession] = useState(true)
  const [tenants, setTenants] = useState<ScanTenantOption[]>([])
  const [selectingId, setSelectingId] = useState<number | null>(null)
  const [activeStall, setActiveStall] = useState<{ tenantId: number; stall: string } | null>(null)
  const [masterPaired, setMasterPaired] = useState(false)

  const loadSelectableTenants = async () => {
    const res = await api.kasir.getSelectableTenants()
    setTenants(res.tenants || [])
  }

  useEffect(() => {
    let active = true
    const init = async () => {
      try {
        const [meRes] = await Promise.allSettled([api.kasir.me()])
        if (!active) return
        if (meRes.status === 'fulfilled') {
          const me = meRes.value
          if (me.authenticated && me.role === 'tenant' && me.tenantId) {
            setActiveStall({
              tenantId: me.tenantId,
              stall: me.stall || me.displayName || 'Stan Kantin',
            })
          }
          if (me.masterPaired) {
            setMasterPaired(true)
          }
        }
      } finally {
        if (active) setCheckingSession(false)
      }
    }
    void init()
    return () => {
      active = false
    }
  }, [])

  // Format input: kode pairing 10 karakter dengan strip setelah 5 karakter (contoh: 7M4QX-P8RTK)
  const handleCodeChange = (val: string) => {
    const cleanedRaw = val.toUpperCase().replace(/^UPM1:/, '').replace(/[^A-Z0-9]/g, '')
    const clean = cleanedRaw.slice(0, 10)
    if (clean.length <= 5) {
      setCode(clean)
    } else {
      setCode(clean.slice(0, 5) + '-' + clean.slice(5))
    }
  }

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    const normalized = code.replace(/[^a-zA-Z0-9]/g, '')
    if (normalized.length !== 10) {
      setError('Kode pairing harus 10 karakter (format: XXXXX-XXXXX)')
      return
    }
    setLoading(true)
    setError('')
    try {
      const res = await api.kasir.pair({ code: normalized })
      if (!res.ok) {
        setError(
          res.error ||
            'Kode pairing tidak valid atau sudah kedaluwarsa. Minta kode baru dari Admin IT.'
        )
        return
      }
      if (res.mode === 'master') {
        setCode('')
        navigate('/scan/tenant-select', { replace: true })
        return
      }
      localStorage.setItem(
        'upitra_kasir_session',
        JSON.stringify({
          authenticated: true,
          role: 'tenant',
          tenantId: res.tenant_id,
          stall: res.stall || 'Stan Kantin',
        })
      )
      window.location.assign('/scan')
    } catch (err: any) {
      setError(
        err.message || 'Gagal terhubung ke server. Pastikan perangkat terhubung ke jaringan kampus.'
      )
    } finally {
      setLoading(false)
    }
  }

  const handleSelectTenant = async (t: ScanTenantOption) => {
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
      navigate('/scan')
    } catch (err: any) {
      setError(err.message || 'Gagal memilih stan kantin.')
    } finally {
      setSelectingId(null)
    }
  }

  const handleUnpairDevice = async () => {
    setLoading(true)
    setError('')
    try {
      localStorage.removeItem('upitra_kasir_session')
      await api.kasir.logout('all')
      setActiveStall(null)
      setTenants([])
      setStep('code')
    } catch (err: any) {
      setError(err.message || 'Gagal memutus pairing perangkat.')
    } finally {
      setLoading(false)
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
        <div className="flex items-center gap-1.5">
          <Badge tone="emerald">Portal Kasir Kantin</Badge>
        </div>
      </div>

      {/* Main Card */}
      <Card padding="lg" className="w-full max-w-md mx-auto my-8">
        <div className="text-center mb-6">
          <div className="flex justify-center mb-4">
            <BrandLogo variant="full" size="lg" />
          </div>
          <h1 className="text-xl font-extrabold text-ink">
            {step === 'select_stall' ? 'Pilih Stan Kantin' : 'Hubungkan Perangkat Kasir'}
          </h1>
          <p className="text-xs text-ink-secondary mt-1">
            {step === 'select_stall'
              ? 'Perangkat sudah terverifikasi Master Pairing Code'
              : 'Canteen UPITRA'}
          </p>
        </div>

        {error && (
          <div className="mb-4 bg-rose-50 border border-rose-200 rounded-xl px-4 py-3 text-xs text-rose-700 font-medium">
            {error}
          </div>
        )}

        {checkingSession ? (
          <div className="py-10 flex items-center justify-center gap-2 text-xs text-ink-secondary">
            <Loader2 className="w-4 h-4 animate-spin text-brand-blue" />
            <span>Memeriksa status pairing perangkat...</span>
          </div>
        ) : step === 'select_stall' ? (
          <div className="space-y-3">
            {activeStall && (
              <button
                type="button"
                onClick={() => navigate('/scan')}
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
                Stan aktif ({tenants.length})
              </span>
              <button
                type="button"
                onClick={() => void loadSelectableTenants()}
                className="inline-flex items-center gap-1 text-[11px] font-semibold text-brand-blue hover:underline cursor-pointer"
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
              <div className="space-y-2 max-h-[340px] overflow-y-auto pr-0.5">
                {tenants.map((t) => {
                  const busy = selectingId === t.id
                  const isCurrent = activeStall?.tenantId === t.id
                  return (
                    <button
                      key={t.id}
                      type="button"
                      disabled={selectingId !== null}
                      onClick={() => void handleSelectTenant(t)}
                      className={`w-full p-3 rounded-xl border text-left flex items-center gap-3 transition-colors cursor-pointer disabled:opacity-50 ${
                        isCurrent
                          ? 'bg-blue-50/70 border-brand-blue'
                          : 'bg-surface border-line hover:bg-subtle hover:border-brand-blue/50'
                      }`}
                    >
                      {t.has_logo ? (
                        <img
                          src={`/api/tenants/${t.id}/avatar`}
                          alt={t.name}
                          className="w-11 h-11 rounded-xl object-cover border border-line shrink-0 bg-subtle"
                        />
                      ) : (
                        <div className="w-11 h-11 rounded-xl bg-blue-50 text-brand-blue flex items-center justify-center shrink-0">
                          <Store className="w-5 h-5" strokeWidth={1.75} />
                        </div>
                      )}
                      <div className="flex-1 min-w-0">
                        <div className="text-sm font-bold text-ink truncate">{t.name}</div>
                        <div className="text-[11px] text-ink-secondary truncate">
                          {t.stall || 'Kantin UPITRA'}
                          {t.menu_category ? ` · ${t.menu_category}` : ''}
                        </div>
                      </div>
                      {busy ? (
                        <Loader2 className="w-4 h-4 animate-spin text-brand-blue shrink-0" />
                      ) : (
                        <ArrowRight className="w-4 h-4 text-ink-muted shrink-0" />
                      )}
                    </button>
                  )
                })}
              </div>
            )}

            <button
              type="button"
              disabled={loading}
              onClick={() => void handleUnpairDevice()}
              className="w-full min-h-[42px] mt-2 flex items-center justify-center gap-2 py-2 px-4 rounded-xl border border-line bg-surface hover:bg-rose-50 hover:border-rose-200 text-xs font-semibold text-ink-secondary hover:text-rose-700 transition-colors cursor-pointer disabled:opacity-40"
            >
              <LogOut className="w-3.5 h-3.5" />
              <span>Ganti perangkat / putus pairing</span>
            </button>
          </div>
        ) : (
          <form onSubmit={handleSubmit} className="space-y-4">
            {activeStall && (
              <button
                type="button"
                onClick={() => navigate('/scan')}
                className="w-full min-h-[42px] flex items-center justify-between gap-2 px-4 py-2 rounded-xl bg-emerald-50 border border-emerald-200 text-emerald-800 text-xs font-semibold hover:bg-emerald-100 transition-colors cursor-pointer"
              >
                <span className="truncate">Buka scanner {activeStall.stall}</span>
                <ArrowRight className="w-4 h-4 shrink-0" />
              </button>
            )}

            {masterPaired && (
              <button
                type="button"
                onClick={() => navigate('/scan/tenant-select')}
                className="w-full min-h-[42px] flex items-center justify-between gap-2 px-4 py-2 rounded-xl bg-blue-50 border border-blue-200 text-blue-800 text-xs font-semibold hover:bg-blue-100 transition-colors cursor-pointer"
              >
                <span className="truncate">Perangkat sudah terpairing · Pilih Stan Kasir</span>
                <ArrowRight className="w-4 h-4 shrink-0" />
              </button>
            )}

            <div>
              <label className="block text-xs font-semibold text-ink mb-2">
                Masukkan Master Pairing Code (atau kode stan)
              </label>
              <input
                type="text"
                value={code}
                onChange={(e) => handleCodeChange(e.target.value)}
                placeholder="XXXXX-XXXXX"
                maxLength={16}
                className="w-full min-h-[48px] bg-subtle border border-line text-ink text-center text-2xl font-mono tracking-widest rounded-xl px-4 py-3 focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue placeholder:text-slate-300 uppercase font-extrabold"
                autoComplete="off"
                autoFocus
                spellCheck={false}
              />
              <div className="mt-3 p-3 bg-blue-50/70 rounded-xl border border-blue-100 text-[11px] text-ink-secondary leading-relaxed text-left">
                <div className="flex items-center gap-1.5 font-bold text-brand-blue mb-1">
                  <KeyRound className="w-3.5 h-3.5" strokeWidth={1.5} />
                  <span>Petunjuk Kasir:</span>
                </div>
                Buka menu <strong>Admin IT &gt; Stan Kantin</strong> lalu lihat{' '}
                <strong>Master Pairing Code</strong> global untuk menghubungkan perangkat ke
                semua stan aktif sekaligus.
              </div>
            </div>

            <button
              type="submit"
              disabled={loading || code.replace(/[^a-zA-Z0-9]/g, '').length !== 10}
              className="w-full min-h-[44px] flex items-center justify-center gap-2 py-2.5 px-4 rounded-xl bg-brand-blue hover:bg-brand-blue-hover text-white text-xs font-semibold shadow-card transition-colors disabled:opacity-40 cursor-pointer"
            >
              {loading ? (
                <>
                  <Loader2 className="w-4 h-4 animate-spin" strokeWidth={1.5} />
                  <span>Memverifikasi Kode...</span>
                </>
              ) : (
                <>
                  <span>Hubungkan Perangkat</span>
                  <ArrowRight className="w-4 h-4" strokeWidth={1.5} />
                </>
              )}
            </button>
          </form>
        )}
      </Card>

      <div className="text-center text-xs text-ink-muted pb-4 font-medium">
        © 2026 Universitas Pignatelli Triputra
      </div>
    </div>
  )
}
