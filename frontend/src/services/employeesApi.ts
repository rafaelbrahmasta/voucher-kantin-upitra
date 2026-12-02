import {
  Employee,
  EmployeeCreatePayload,
  EmployeeEmailImportResponse,
  EmployeeFiltersResponse,
  EmployeeImportConfirmResponse,
  EmployeeImportPreviewResponse,
  EmployeePatchPayload,
  EmployeesListResponse,
  EmployeeSummaryResponse,
} from '../types/employees'
import { handleUnauthorizedResponse } from './authSession'

const API_BASE = (import.meta.env.VITE_API_URL || '').replace(/\/+$/, '') + '/api'

export interface EmployeesQueryParams {
  q?: string
  kategori?: string
  fakultas?: string
  prodi?: string
  unit_kerja?: string
  jabatan_fungsional?: string
  is_active?: string
  perlu_tinjauan?: string
  nidn_pinjam?: string
  has_email?: string
  sort_by?: string
  sort_dir?: string
  page?: number
  limit?: number
}

async function apiJson<T>(path: string, options?: RequestInit): Promise<T> {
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

async function apiUpload<T>(path: string, file: File): Promise<T> {
  const form = new FormData()
  form.append('file', file)
  const res = await fetch(`${API_BASE}${path}`, {
    method: 'POST',
    credentials: 'include',
    body: form,
  })
  if (!res.ok) {
    if (res.status === 401) {
      handleUnauthorizedResponse(path)
    }
    const err = await res.json().catch(() => null)
    throw new Error(err?.error || err?.message || `Upload gagal (HTTP ${res.status})`)
  }
  return res.json()
}

export const employeesApi = {
  list(params: EmployeesQueryParams): Promise<EmployeesListResponse> {
    const qs = new URLSearchParams()
    Object.entries(params).forEach(([k, v]) => {
      if (v !== undefined && v !== null && String(v).trim() !== '') {
        qs.set(k, String(v))
      }
    })
    const suffix = qs.toString() ? `?${qs.toString()}` : ''
    return apiJson<EmployeesListResponse>(`/employees${suffix}`)
  },

  filters(): Promise<EmployeeFiltersResponse> {
    return apiJson<EmployeeFiltersResponse>('/employees/filters')
  },

  summary(): Promise<EmployeeSummaryResponse> {
    return apiJson<EmployeeSummaryResponse>('/employees/summary')
  },

  create(payload: EmployeeCreatePayload): Promise<{ ok: boolean; employee: Employee }> {
    return apiJson<{ ok: boolean; employee: Employee }>('/employees', {
      method: 'POST',
      body: JSON.stringify(payload),
    })
  },

  patch(id: number, payload: EmployeePatchPayload): Promise<{ ok: boolean; employee: Employee }> {
    return apiJson<{ ok: boolean; employee: Employee }>(`/employees/${id}`, {
      method: 'PATCH',
      body: JSON.stringify(payload),
    })
  },

  previewImport(file: File): Promise<EmployeeImportPreviewResponse> {
    return apiUpload<EmployeeImportPreviewResponse>('/employees/import/preview', file)
  },

  confirmImport(file: File): Promise<EmployeeImportConfirmResponse> {
    return apiUpload<EmployeeImportConfirmResponse>('/employees/import?confirm=true', file)
  },

  importEmails(file: File): Promise<EmployeeEmailImportResponse> {
    return apiUpload<EmployeeEmailImportResponse>('/employees/emails/import', file)
  },

  getTemplateUrl(): string {
    return `${API_BASE}/employees/template`
  },
}
