import React, { useState, useEffect } from 'react'
import { useNavigate, Link } from 'react-router-dom'
import { ArrowRight, Loader2, KeyRound, Store, ArrowLeft } from 'lucide-react'
import { api } from '../../services/api'
import { BrandLogo, Card, Badge } from '../../components/ui'

export default function KasirLoginPage() {
  const navigate = useNavigate()
  const [code, setCode] = useState('')
  const [error, setError] = useState('')
  const [loading, setLoading] = useState(false)
  const [tenantList, setTenantList] = useState<Array<{ id: number; name: string; stall: string }>>([])
  const [loadingTenants, setLoadingTenants] = useState(false)

  useEffect(() => {
    loadTenants()
  }, [])

  const loadTenants = async () => {
    try {
      setLoadingTenants(true)
      const res = await api.kasir.getTenants()
      setTenantList(res.tenants || [])
    } catch (err) {
      console.error('Failed to load tenants', err)
    } finally {
      setLoadingTenants(false)
    }
  }

  // Format input: kode pairing 10 karakter dengan strip setelah 5 karakter (contoh: 7M4QX-P8RTK)
  const handleCodeChange = (val: string) => {
    const clean = val.replace(/[^a-zA-Z0-9]/g, '').toUpperCase().slice(0, 10)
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
      if (res.ok) {
        localStorage.setItem(
          'upitra_kasir_session',
          JSON.stringify({
            authenticated: true,
            role: 'tenant',
            tenantId: res.tenant_id,
            stall: res.stall || 'Stan Kantin',
          })
        )
        navigate('/scan')
      } else {
        setError(
          res.error ||
            'Kode pairing tidak valid atau sudah kedaluwarsa. Minta kode baru dari Admin IT.'
        )
      }
    } catch (err: any) {
      setError(
        err.message || 'Gagal terhubung ke server. Pastikan HP terhubung ke jaringan kampus.'
      )
    } finally {
      setLoading(false)
    }
  }

  const handleQuickLogin = async (tenantId: number, stallName: string) => {
    setLoading(true)
    setError('')
    try {
      const res = await api.kasir.pair({ tenant_id: tenantId })
      if (res.ok) {
        localStorage.setItem(
          'upitra_kasir_session',
          JSON.stringify({
            authenticated: true,
            role: 'tenant',
            tenantId: res.tenant_id || tenantId,
            stall: res.stall || stallName,
          })
        )
        navigate('/scan')
      } else {
        setError(res.error || 'Gagal menghubungkan ke stan kantin')
      }
    } catch (err: any) {
      setError(err.message || 'Gagal menghubungkan ke stan kantin')
    } finally {
      setLoading(false)
    }
  }

  return (
    <div className="min-h-screen bg-canvas flex flex-col justify-between p-4 font-sans text-ink">
      {/* Top Bar */}
      <div className="max-w-md w-full mx-auto pt-6 flex items-center justify-between">
        <Link
          to="/"
          className="min-h-[40px] inline-flex items-center gap-1.5 text-xs font-semibold text-ink-secondary hover:text-brand-blue transition-colors"
        >
          <ArrowLeft className="w-4 h-4" strokeWidth={1.5} />
          <span>Beranda UPITRA</span>
        </Link>
        <Badge tone="emerald">Portal Kasir Kantin</Badge>
      </div>

      {/* Main Card */}
      <Card padding="lg" className="w-full max-w-sm mx-auto my-8">
        <div className="text-center mb-6">
          <div className="flex justify-center mb-4">
            <BrandLogo variant="full" size="lg" />
          </div>
          <h1 className="text-xl font-extrabold text-ink">Hubungkan Kasir Stan</h1>
          <p className="text-xs text-ink-secondary mt-1">Canteen UPITRA</p>
        </div>

        {error && (
          <div className="mb-4 bg-rose-50 border border-rose-200 rounded-xl px-4 py-3 text-xs text-rose-700 font-medium">
            {error}
          </div>
        )}

        {/* Form Input Kode Pairing */}
        <form onSubmit={handleSubmit} className="space-y-4">
          <div>
            <label className="block text-xs font-semibold text-ink mb-2">
              Masukkan Kode Pairing dari Admin IT
            </label>
            <input
              type="text"
              value={code}
              onChange={(e) => handleCodeChange(e.target.value)}
              placeholder="XXXXX-XXXXX"
              maxLength={11}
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
              Buka menu <strong>Admin IT &gt; Stan Kantin</strong> lalu klik tombol{' '}
              <strong>&quot;Kode Pairing&quot;</strong> pada stan yang bersangkutan untuk
              mendapatkan 10 karakter kode aktivasi.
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
                <span>Aktifkan Scanner</span>
                <ArrowRight className="w-4 h-4" strokeWidth={1.5} />
              </>
            )}
          </button>
        </form>

        {/* Quick Select for Trial / Uji Coba Langsung */}
        {!loadingTenants && tenantList.length > 0 && (
          <div className="mt-6 pt-5 border-t border-slate-100 text-center">
            <span className="text-[11px] font-semibold text-ink-muted uppercase tracking-wider block mb-2.5">
              Atau Pilih Stan Langsung (Trial / Uji Coba):
            </span>
            <div className="space-y-2">
              {tenantList.map((t) => (
                <button
                  key={t.id}
                  type="button"
                  onClick={() => handleQuickLogin(t.id, t.name)}
                  disabled={loading}
                  className="w-full min-h-[44px] py-2.5 px-3 rounded-xl bg-subtle hover:bg-blue-50 border border-line hover:border-blue-200 text-ink text-xs font-semibold transition-colors flex items-center justify-between cursor-pointer group"
                >
                  <div className="flex items-center gap-2.5 text-left min-w-0">
                    <Store className="w-4 h-4 text-brand-blue shrink-0" strokeWidth={1.5} />
                    <div className="min-w-0">
                      <div className="font-bold leading-tight truncate">{t.name}</div>
                      {t.stall && (
                        <div className="text-[11px] text-ink-muted font-normal truncate">
                          {t.stall}
                        </div>
                      )}
                    </div>
                  </div>
                  <span className="text-[11px] bg-surface group-hover:bg-brand-blue group-hover:text-white text-brand-blue px-2.5 py-1 rounded-lg border border-line group-hover:border-brand-blue font-semibold transition-colors shrink-0">
                    Buka Scanner →
                  </span>
                </button>
              ))}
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
