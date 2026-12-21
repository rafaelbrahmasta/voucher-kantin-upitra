import React, { useCallback, useEffect, useState } from 'react'
import {
  ShieldCheck,
  Wallet,
  Store,
  Plus,
  Edit2,
  Power,
  KeyRound,
  RefreshCw,
  X,
  CheckCircle2,
  AlertCircle,
  Loader2,
  UserCog,
} from 'lucide-react'
import { api } from '../../services/api'
import { PortalAccount } from '../../types'
import { Card, Badge, PageHeader } from '../../components/ui'
import AdminTenantsPage from './AdminTenantsPage'

type TabKey = 'admin' | 'finance' | 'stans'

export default function AdminAccountsPage() {
  const [tab, setTab] = useState<TabKey>('admin')
  const [accounts, setAccounts] = useState<PortalAccount[]>([])
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [toast, setToast] = useState('')
  const [currentUserId, setCurrentUserId] = useState<number | null>(null)

  // Modal Create / Edit / Reset Password
  const [modalOpen, setModalOpen] = useState(false)
  const [editing, setEditing] = useState<PortalAccount | null>(null)
  const [saving, setSaving] = useState(false)
  const [formError, setFormError] = useState('')
  const [form, setForm] = useState({
    username: '',
    display_name: '',
    password: '',
    role: 'admin' as 'admin' | 'finance',
    is_active: true,
  })

  // Modal konfirmasi nonaktifkan / aktifkan
  const [confirmTarget, setConfirmTarget] = useState<{
    account: PortalAccount
    action: 'deactivate' | 'activate'
  } | null>(null)
  const [confirmBusy, setConfirmBusy] = useState(false)

  const showToast = (msg: string) => {
    setToast(msg)
    setTimeout(() => setToast(''), 3500)
  }

  const loadAccounts = useCallback(async () => {
    try {
      setLoading(true)
      setError('')
      const [accRes, meRes] = await Promise.all([
        api.admin.getAccounts(),
        api.auth.me().catch(() => null),
      ])
      setAccounts(accRes.accounts || [])
      if (meRes?.userId) setCurrentUserId(meRes.userId)
    } catch (err: any) {
      setError(err?.message || 'Gagal memuat daftar akun.')
    } finally {
      setLoading(false)
    }
  }, [])

  useEffect(() => {
    void loadAccounts()
  }, [loadAccounts])

  const openCreateModal = (defaultRole: 'admin' | 'finance') => {
    setEditing(null)
    setFormError('')
    setForm({
      username: '',
      display_name: '',
      password: '',
      role: defaultRole,
      is_active: true,
    })
    setModalOpen(true)
  }

  const openEditModal = (acc: PortalAccount) => {
    setEditing(acc)
    setFormError('')
    setForm({
      username: acc.username,
      display_name: acc.display_name,
      password: '',
      role: acc.role === 'finance' ? 'finance' : 'admin',
      is_active: acc.is_active,
    })
    setModalOpen(true)
  }

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    setFormError('')
    if (!form.display_name.trim()) {
      setFormError('Nama tampilan wajib diisi.')
      return
    }
    if (!editing && form.username.trim().length < 3) {
      setFormError('Username minimal 3 karakter.')
      return
    }
    if (!editing && form.password.length < 8) {
      setFormError('Password minimal 8 karakter.')
      return
    }
    if (editing && form.password.length > 0 && form.password.length < 8) {
      setFormError('Password baru minimal 8 karakter (kosongkan jika tidak direset).')
      return
    }

    setSaving(true)
    try {
      if (editing) {
        await api.admin.updateAccount(editing.id, {
          display_name: form.display_name.trim(),
          role: form.role,
          password: form.password.length > 0 ? form.password : undefined,
          is_active: form.is_active,
        })
        showToast(
          form.password.length > 0
            ? `Akun ${editing.username} diperbarui dan password berhasil direset.`
            : `Akun ${editing.username} berhasil diperbarui.`
        )
      } else {
        await api.admin.createAccount({
          username: form.username.trim(),
          display_name: form.display_name.trim(),
          password: form.password,
          role: form.role,
          is_active: form.is_active,
        })
        showToast(`Akun ${form.username.trim()} berhasil ditambahkan.`)
      }
      setModalOpen(false)
      await loadAccounts()
    } catch (err: any) {
      setFormError(err?.message || 'Gagal menyimpan data akun.')
    } finally {
      setSaving(false)
    }
  }

  const handleConfirmToggle = async () => {
    if (!confirmTarget) return
    setConfirmBusy(true)
    try {
      if (confirmTarget.action === 'deactivate') {
        await api.admin.deactivateAccount(confirmTarget.account.id)
        showToast(`Akun ${confirmTarget.account.username} berhasil dinonaktifkan.`)
      } else {
        await api.admin.updateAccount(confirmTarget.account.id, {
          display_name: confirmTarget.account.display_name,
          is_active: true,
        })
        showToast(`Akun ${confirmTarget.account.username} berhasil diaktifkan kembali.`)
      }
      setConfirmTarget(null)
      await loadAccounts()
    } catch (err: any) {
      setError(err?.message || 'Gagal mengubah status akun.')
      setConfirmTarget(null)
    } finally {
      setConfirmBusy(false)
    }
  }

  const adminAccounts = accounts.filter((a) => a.role === 'admin')
  const financeAccounts = accounts.filter((a) => a.role === 'finance')
  const visibleAccounts = tab === 'admin' ? adminAccounts : financeAccounts

  return (
    <div className="space-y-6">
      <PageHeader
        periodLabel="Manajemen Akses"
        periodTone="blue"
        title="Kelola Akun"
        subtitle="Kelola akun Admin IT, akun Biro Keuangan, serta akun dan perangkat stan kantin."
        actions={
          tab !== 'stans' ? (
            <>
              <button
                type="button"
                onClick={() => void loadAccounts()}
                aria-label="Muat ulang daftar akun"
                className="min-w-[40px] min-h-[40px] flex items-center justify-center rounded-xl border border-line bg-surface hover:bg-slate-50 text-ink-secondary cursor-pointer"
              >
                <RefreshCw className={`w-4 h-4 ${loading ? 'animate-spin' : ''}`} />
              </button>
              <button
                type="button"
                onClick={() => openCreateModal(tab)}
                className="min-h-[40px] px-4 rounded-xl bg-[#4688BD] hover:bg-[#366E9B] text-white text-xs font-semibold inline-flex items-center gap-1.5 shadow-xs cursor-pointer"
              >
                <Plus className="w-4 h-4" />
                <span>Tambah Akun {tab === 'admin' ? 'Admin IT' : 'Finance'}</span>
              </button>
            </>
          ) : undefined
        }
      />

      {toast && (
        <div className="p-3.5 rounded-xl bg-emerald-50 border border-emerald-200 text-emerald-800 text-xs font-semibold flex items-center gap-2">
          <CheckCircle2 className="w-4 h-4 text-emerald-600 shrink-0" />
          <span>{toast}</span>
        </div>
      )}

      {error && (
        <div className="p-3.5 rounded-xl bg-rose-50 border border-rose-200 text-rose-700 text-xs font-semibold flex items-center gap-2">
          <AlertCircle className="w-4 h-4 shrink-0" />
          <span>{error}</span>
        </div>
      )}

      {/* Tabs */}
      <div className="flex flex-wrap items-center gap-2 border-b border-line pb-3">
        {[
          { key: 'admin' as TabKey, label: 'Akun Admin IT', icon: ShieldCheck, count: adminAccounts.length },
          { key: 'finance' as TabKey, label: 'Akun Admin Finance', icon: Wallet, count: financeAccounts.length },
          { key: 'stans' as TabKey, label: 'Akun Stan / Kasir', icon: Store },
        ].map(({ key, label, icon: Icon, count }) => {
          const active = tab === key
          return (
            <button
              key={key}
              type="button"
              onClick={() => setTab(key)}
              className={`min-h-[42px] px-4 rounded-xl text-xs font-semibold inline-flex items-center gap-2 border transition-colors cursor-pointer ${
                active
                  ? 'bg-[#4688BD] border-[#4688BD] text-white shadow-xs'
                  : 'bg-surface border-line text-muted hover:text-ink hover:bg-frame-bg'
              }`}
            >
              <Icon className="w-4 h-4 shrink-0" />
              <span>{label}</span>
              {count !== undefined && (
                <span
                  className={`px-2 py-0.5 rounded-full text-[11px] tabular-nums ${
                    active ? 'bg-white/20 text-white' : 'bg-slate-100 text-slate-600'
                  }`}
                >
                  {count}
                </span>
              )}
            </button>
          )
        })}
      </div>

      {/* Konten Tab */}
      {tab === 'stans' ? (
        <AdminTenantsPage embedded />
      ) : (
        <Card padding="none" className="overflow-hidden">
          <div className="overflow-x-auto">
            <table className="w-full text-left border-collapse text-xs">
              <thead>
                <tr className="bg-subtle border-b border-line text-[11px] font-semibold uppercase tracking-wider text-ink-secondary">
                  <th className="py-3.5 px-4">Username</th>
                  <th className="py-3.5 px-4">Nama Tampilan</th>
                  <th className="py-3.5 px-4">Role</th>
                  <th className="py-3.5 px-4">Status</th>
                  <th className="py-3.5 px-4 text-right">Aksi</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-slate-100">
                {loading ? (
                  <tr>
                    <td colSpan={5} className="py-12 text-center text-muted">
                      <Loader2 className="w-5 h-5 animate-spin mx-auto mb-2 text-[#4688BD]" />
                      Memuat daftar akun...
                    </td>
                  </tr>
                ) : visibleAccounts.length === 0 ? (
                  <tr>
                    <td colSpan={5} className="py-12 text-center text-muted">
                      <UserCog className="w-8 h-8 mx-auto text-slate-300 mb-2" />
                      Belum ada akun pada kategori ini.
                    </td>
                  </tr>
                ) : (
                  visibleAccounts.map((acc) => {
                    const isSelf = currentUserId === acc.id
                    return (
                      <tr key={acc.id} className="hover:bg-subtle/70 transition-colors">
                        <td className="py-3.5 px-4 font-mono font-semibold text-ink">
                          {acc.username}
                          {isSelf && (
                            <span className="ml-2 text-[10px] font-sans font-semibold px-2 py-0.5 rounded-full bg-blue-50 text-brand-blue">
                              Anda
                            </span>
                          )}
                        </td>
                        <td className="py-3.5 px-4 font-semibold text-ink">{acc.display_name}</td>
                        <td className="py-3.5 px-4">
                          <Badge tone={acc.role === 'admin' ? 'blue' : 'amber'}>
                            {acc.role === 'admin' ? 'Admin IT' : 'Admin Finance'}
                          </Badge>
                        </td>
                        <td className="py-3.5 px-4">
                          <Badge tone={acc.is_active ? 'emerald' : 'rose'} dot>
                            {acc.is_active ? 'Aktif' : 'Nonaktif'}
                          </Badge>
                        </td>
                        <td className="py-3.5 px-4 text-right whitespace-nowrap">
                          <div className="inline-flex items-center gap-1.5">
                            <button
                              type="button"
                              onClick={() => openEditModal(acc)}
                              className="min-h-[34px] px-2.5 rounded-lg border border-line bg-surface hover:bg-blue-50 text-ink hover:text-brand-blue font-semibold inline-flex items-center gap-1 cursor-pointer"
                            >
                              <Edit2 className="w-3.5 h-3.5" />
                              <span>Edit / Reset</span>
                            </button>
                            <button
                              type="button"
                              disabled={isSelf && acc.is_active}
                              title={
                                isSelf && acc.is_active
                                  ? 'Tidak dapat menonaktifkan akun sendiri'
                                  : acc.is_active
                                    ? 'Nonaktifkan akun'
                                    : 'Aktifkan akun'
                              }
                              onClick={() =>
                                setConfirmTarget({
                                  account: acc,
                                  action: acc.is_active ? 'deactivate' : 'activate',
                                })
                              }
                              className={`min-h-[34px] px-2.5 rounded-lg border font-semibold inline-flex items-center gap-1 ${
                                isSelf && acc.is_active
                                  ? 'border-slate-200 bg-slate-100 text-slate-400 cursor-not-allowed'
                                  : acc.is_active
                                    ? 'border-rose-200 bg-rose-50 hover:bg-rose-100 text-rose-700 cursor-pointer'
                                    : 'border-emerald-200 bg-emerald-50 hover:bg-emerald-100 text-emerald-700 cursor-pointer'
                              }`}
                            >
                              <Power className="w-3.5 h-3.5" />
                              <span>{acc.is_active ? 'Nonaktifkan' : 'Aktifkan'}</span>
                            </button>
                          </div>
                        </td>
                      </tr>
                    )
                  })
                )}
              </tbody>
            </table>
          </div>
        </Card>
      )}

      {/* Modal Tambah / Edit / Reset Password */}
      {modalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-slate-900/50 backdrop-blur-[1px]"
          onClick={() => setModalOpen(false)}
        >
          <div
            className="w-full max-w-md bg-surface rounded-[20px] border border-line shadow-2xl overflow-hidden"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="px-5 py-4 border-b border-line flex items-center justify-between">
              <div className="flex items-center gap-2">
                <KeyRound className="w-4 h-4 text-[#4688BD]" />
                <h3 className="text-sm font-bold text-ink">
                  {editing ? `Edit Akun: ${editing.username}` : 'Tambah Akun Baru'}
                </h3>
              </div>
              <button
                type="button"
                onClick={() => setModalOpen(false)}
                className="w-8 h-8 rounded-lg flex items-center justify-center text-muted hover:text-ink hover:bg-frame-bg cursor-pointer"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <form onSubmit={handleSubmit} className="p-5 space-y-4 text-xs">
              {formError && (
                <div className="p-3 rounded-xl bg-rose-50 border border-rose-200 text-rose-700 font-medium">
                  {formError}
                </div>
              )}

              <div>
                <label className="block font-semibold text-ink mb-1">Username</label>
                <input
                  type="text"
                  required
                  disabled={Boolean(editing)}
                  value={form.username}
                  onChange={(e) => setForm((f) => ({ ...f, username: e.target.value }))}
                  placeholder="mis. admin.baru atau finance.budi"
                  className="w-full min-h-[40px] px-3 rounded-xl border border-line bg-subtle text-ink disabled:opacity-60 font-mono focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20"
                />
              </div>

              <div>
                <label className="block font-semibold text-ink mb-1">Nama Tampilan</label>
                <input
                  type="text"
                  required
                  value={form.display_name}
                  onChange={(e) => setForm((f) => ({ ...f, display_name: e.target.value }))}
                  placeholder="Nama lengkap petugas"
                  className="w-full min-h-[40px] px-3 rounded-xl border border-line bg-subtle text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20"
                />
              </div>

              <div>
                <label className="block font-semibold text-ink mb-1">
                  {editing ? 'Reset Password (opsional)' : 'Password'}
                </label>
                <input
                  type="password"
                  required={!editing}
                  minLength={editing ? 0 : 8}
                  value={form.password}
                  onChange={(e) => setForm((f) => ({ ...f, password: e.target.value }))}
                  placeholder={editing ? 'Kosongkan bila tidak ingin mengubah' : 'Minimal 8 karakter'}
                  className="w-full min-h-[40px] px-3 rounded-xl border border-line bg-subtle text-ink focus:bg-surface focus:outline-none focus:ring-2 focus:ring-brand-blue/20"
                />
                <p className="text-[11px] text-muted mt-1">
                  Disimpan dengan hash aman Argon2id (tidak pernah disimpan plaintext).
                </p>
              </div>

              <div className="grid grid-cols-2 gap-3">
                <div>
                  <label className="block font-semibold text-ink mb-1">Role</label>
                  <select
                    value={form.role}
                    disabled={editing?.id === currentUserId}
                    onChange={(e) =>
                      setForm((f) => ({ ...f, role: e.target.value as 'admin' | 'finance' }))
                    }
                    className="w-full min-h-[40px] px-3 rounded-xl border border-line bg-subtle text-ink disabled:opacity-60 focus:bg-surface focus:outline-none"
                  >
                    <option value="admin">Admin IT</option>
                    <option value="finance">Admin Finance</option>
                  </select>
                </div>
                <div>
                  <label className="block font-semibold text-ink mb-1">Status Aktif</label>
                  <select
                    value={form.is_active ? 'true' : 'false'}
                    disabled={editing?.id === currentUserId}
                    onChange={(e) =>
                      setForm((f) => ({ ...f, is_active: e.target.value === 'true' }))
                    }
                    className="w-full min-h-[40px] px-3 rounded-xl border border-line bg-subtle text-ink disabled:opacity-60 focus:bg-surface focus:outline-none"
                  >
                    <option value="true">Aktif</option>
                    <option value="false">Nonaktif</option>
                  </select>
                </div>
              </div>

              <div className="flex items-center gap-2.5 pt-2">
                <button
                  type="button"
                  onClick={() => setModalOpen(false)}
                  className="flex-1 min-h-[42px] rounded-xl border border-line bg-surface hover:bg-frame-bg text-ink font-semibold cursor-pointer"
                >
                  Batal
                </button>
                <button
                  type="submit"
                  disabled={saving}
                  className="flex-1 min-h-[42px] rounded-xl bg-[#4688BD] hover:bg-[#366E9B] text-white font-semibold inline-flex items-center justify-center gap-1.5 cursor-pointer disabled:opacity-50"
                >
                  {saving && <Loader2 className="w-4 h-4 animate-spin" />}
                  <span>{saving ? 'Menyimpan...' : 'Simpan Akun'}</span>
                </button>
              </div>
            </form>
          </div>
        </div>
      )}

      {/* Modal Konfirmasi Nonaktifkan / Aktifkan */}
      {confirmTarget && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-slate-900/50 backdrop-blur-[1px]"
          onClick={() => setConfirmTarget(null)}
        >
          <div
            className="w-full max-w-sm bg-surface rounded-[20px] border border-line shadow-2xl p-5 space-y-4 text-center"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="w-11 h-11 rounded-2xl bg-amber-50 text-amber-600 mx-auto flex items-center justify-center">
              <Power className="w-5 h-5" />
            </div>
            <div>
              <h3 className="text-sm font-bold text-ink">Apakah Anda yakin?</h3>
              <p className="text-xs text-muted mt-1 leading-relaxed">
                {confirmTarget.action === 'deactivate'
                  ? `Akun "${confirmTarget.account.username}" akan dinonaktifkan dan sesi login aktifnya langsung dicabut.`
                  : `Akun "${confirmTarget.account.username}" akan diaktifkan kembali sehingga dapat login.`}
              </p>
            </div>
            <div className="flex gap-2.5">
              <button
                type="button"
                onClick={() => setConfirmTarget(null)}
                className="flex-1 min-h-[40px] rounded-xl border border-line bg-surface hover:bg-frame-bg text-xs font-semibold text-ink cursor-pointer"
              >
                Batal
              </button>
              <button
                type="button"
                disabled={confirmBusy}
                onClick={() => void handleConfirmToggle()}
                className={`flex-1 min-h-[40px] rounded-xl text-xs font-semibold text-white cursor-pointer disabled:opacity-50 ${
                  confirmTarget.action === 'deactivate'
                    ? 'bg-rose-600 hover:bg-rose-700'
                    : 'bg-emerald-600 hover:bg-emerald-700'
                }`}
              >
                {confirmBusy
                  ? 'Memproses...'
                  : confirmTarget.action === 'deactivate'
                    ? 'Ya, Nonaktifkan'
                    : 'Ya, Aktifkan'}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  )
}
