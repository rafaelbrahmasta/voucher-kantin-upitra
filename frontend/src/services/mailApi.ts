import { EmailOutboxItem, MailOutboxResponse, MailStatusResponse } from '../types/mail'
import { handleUnauthorizedResponse } from './authSession'

const API_BASE = (import.meta.env.VITE_API_URL || '').replace(/\/+$/, '') + '/api'

async function reqJson<T>(path: string, options?: RequestInit): Promise<T> {
  const res = await fetch(`${API_BASE}${path}`, {
    credentials: 'include',
    headers: {
      'Content-Type': 'application/json',
      ...options?.headers,
    },
    ...options,
  })
  if (!res.ok) {
    if (res.status === 401) {
      handleUnauthorizedResponse(path)
    }
    const err = await res.json().catch(() => null)
    throw new Error(err?.error || err?.message || `Terjadi kesalahan (HTTP ${res.status})`)
  }
  return res.json()
}

export const mailApi = {
  getStatus(): Promise<MailStatusResponse> {
    return reqJson<MailStatusResponse>('/admin/mail/status')
  },

  sendTest(toEmail: string | null, confirmManual: boolean): Promise<{
    ok: boolean
    provider: string
    to_email: string
    graph_request_id: string | null
    message: string
  }> {
    return reqJson('/admin/mail/test', {
      method: 'POST',
      body: JSON.stringify({
        to_email: toEmail && toEmail.trim() ? toEmail.trim() : null,
        confirm_manual: confirmManual,
      }),
    })
  },

  getOutbox(params: {
    status?: string
    q?: string
    page?: number
    limit?: number
  }): Promise<MailOutboxResponse> {
    const qs = new URLSearchParams()
    if (params.status) qs.set('status', params.status)
    if (params.q) qs.set('q', params.q)
    if (params.page) qs.set('page', String(params.page))
    if (params.limit) qs.set('limit', String(params.limit))
    const suffix = qs.toString() ? `?${qs.toString()}` : ''
    return reqJson<MailOutboxResponse>(`/admin/mail/outbox${suffix}`)
  },

  retryOutboxItem(id: number): Promise<{
    ok: boolean
    item: EmailOutboxItem
    message: string
  }> {
    return reqJson(`/admin/mail/outbox/${id}/retry`, {
      method: 'POST',
    })
  },
}
