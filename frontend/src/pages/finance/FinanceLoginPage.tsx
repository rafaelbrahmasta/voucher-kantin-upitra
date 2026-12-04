import React, { useState } from 'react'
import { ArrowRight, Lock, User, ArrowLeft } from 'lucide-react'
import { useNavigate, Link } from 'react-router-dom'
import { api } from '../../services/api'
import { BrandLogo, Card, Badge } from '../../components/ui'

export default function FinanceLoginPage() {
  const navigate = useNavigate()
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState('')

  const handleLogin = async (e: React.FormEvent) => {
    e.preventDefault()
    if (!password.trim()) {
      setError('Password wajib diisi')
      return
    }

    try {
      setLoading(true)
      setError('')
      await api.auth.login('finance', username, password)
      navigate('/finance')
    } catch (err: any) {
      const message = err?.message || ''
      if (err?.status === 403 && /kata sandi.*dinonaktifkan/i.test(message)) {
        setError(
          'Login kata sandi sedang dinonaktifkan. Silakan gunakan tombol "Masuk dengan Akun Microsoft UPITRA" di bawah.'
        )
      } else {
        setError(message || 'Gagal masuk sebagai Biro Keuangan')
      }
    } finally {
      setLoading(false)
    }
  }

  const handleMicrosoftLogin = () => {
    const apiBase = (import.meta.env.VITE_API_URL || '').replace(/\/+$/, '')
    window.location.href = `${apiBase}/auth/microsoft?role=finance`
  }

  return (
    <div className="min-h-screen bg-canvas flex flex-col justify-between text-ink font-sans p-4">
      {/* Top Bar */}
      <div className="max-w-md w-full mx-auto pt-6 flex items-center justify-between">
        <Link
          to="/"
          className="min-h-[40px] inline-flex items-center gap-1.5 text-xs font-semibold text-ink-secondary hover:text-brand-blue transition-colors"
        >
          <ArrowLeft className="w-4 h-4" strokeWidth={1.5} />
          <span>Kembali ke Beranda</span>
        </Link>
        <Badge tone="amber">Biro Keuangan</Badge>
      </div>

      {/* Main Login Card */}
      <Card padding="lg" className="max-w-md w-full mx-auto my-8">
        <div className="text-center mb-6">
          <div className="flex justify-center mb-4">
            <BrandLogo variant="full" size="lg" />
          </div>
          <h1 className="text-2xl font-extrabold text-ink tracking-tight">Portal Biro Keuangan</h1>
          <p className="text-xs text-ink-secondary mt-1">
            Canteen UPITRA · Audit &amp; Pencairan Subsidi
          </p>
        </div>

        {error && (
          <div className="mb-5 p-3.5 rounded-xl bg-rose-50 border border-rose-200 text-rose-700 text-xs font-medium">
            {error}
          </div>
        )}

        <form onSubmit={handleLogin} className="space-y-4">
          <div>
            <label className="block text-xs font-semibold text-ink mb-1.5">
              Username / Akun Keuangan
            </label>
            <div className="relative">
              <User
                className="w-4 h-4 text-ink-muted absolute left-3.5 top-1/2 -translate-y-1/2"
                strokeWidth={1.5}
              />
              <input
                type="text"
                required
                value={username}
                onChange={(e) => setUsername(e.target.value)}
                placeholder="admin.finance"
                className="w-full min-h-[44px] pl-10 pr-4 py-2.5 bg-subtle border border-line rounded-xl text-xs font-medium text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue transition-colors font-mono"
              />
            </div>
          </div>

          <div>
            <label className="block text-xs font-semibold text-ink mb-1.5">
              Kata Sandi (Password)
            </label>
            <div className="relative">
              <Lock
                className="w-4 h-4 text-ink-muted absolute left-3.5 top-1/2 -translate-y-1/2"
                strokeWidth={1.5}
              />
              <input
                type="password"
                required
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                placeholder="••••••••"
                className="w-full min-h-[44px] pl-10 pr-4 py-2.5 bg-subtle border border-line rounded-xl text-xs font-medium text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20 focus:border-brand-blue transition-colors font-mono"
              />
            </div>
          </div>

          <button
            type="submit"
            disabled={loading}
            className="w-full min-h-[44px] flex items-center justify-center gap-2 py-2.5 px-4 rounded-xl bg-brand-gold hover:bg-brand-gold-hover text-white text-xs font-semibold shadow-card transition-colors disabled:opacity-50 mt-2 cursor-pointer"
          >
            <span>{loading ? 'Memverifikasi Sandi...' : 'Masuk ke Portal Keuangan'}</span>
            <ArrowRight className="w-4 h-4" strokeWidth={1.5} />
          </button>
        </form>

        <div className="relative flex items-center justify-center my-6">
          <div className="border-t border-line w-full"></div>
          <span className="bg-surface px-3 text-[11px] text-ink-muted uppercase tracking-widest font-semibold">
            atau SSO
          </span>
        </div>

        <button
          type="button"
          onClick={handleMicrosoftLogin}
          className="w-full min-h-[44px] flex items-center justify-center gap-3 py-2.5 px-4 rounded-xl bg-surface hover:bg-slate-50 border border-line text-ink text-xs font-semibold transition-colors cursor-pointer"
        >
          <svg className="w-4 h-4 shrink-0" viewBox="0 0 21 21" aria-hidden="true">
            <rect x="1" y="1" width="9" height="9" fill="#f25022" />
            <rect x="11" y="1" width="9" height="9" fill="#7fba00" />
            <rect x="1" y="11" width="9" height="9" fill="#00a4ef" />
            <rect x="11" y="11" width="9" height="9" fill="#ffb900" />
          </svg>
          <span>Masuk dengan Akun Microsoft UPITRA</span>
        </button>

        <div className="mt-7 pt-5 border-t border-slate-100 text-center text-[11px] text-ink-secondary">
          Hak akses dibatasi untuk staf Biro Keuangan &amp; Pimpinan UPITRA.
        </div>
      </Card>

      <div className="text-center text-xs text-ink-muted pb-4 font-medium">
        © 2026 Universitas Pignatelli Triputra
      </div>
    </div>
  )
}
