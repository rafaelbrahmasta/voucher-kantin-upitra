export type EmployeeCategory = 'dosen_tetap' | 'dosen_tidak_tetap' | 'tendik'

export interface Employee {
  id: number
  source_key: string
  nama_lengkap: string
  nama_ternormalisasi: string
  kategori: EmployeeCategory
  unit_kerja: string
  fakultas: string
  prodi: string
  jabatan_fungsional: string
  jabatan_struktural: string
  nidn: string | null
  email: string | null
  is_active: boolean
  nidn_pinjam: boolean
  perlu_tinjauan: boolean
  catatan_status: string
  created_at: string
  updated_at: string
}

export interface EmployeesListResponse {
  employees: Employee[]
  total: number
  page: number
  limit: number
  totalPages: number
  facets: {
    fakultas: string[]
    prodi: string[]
  }
}

export interface EmployeeFiltersResponse {
  fakultas: string[]
  prodi: string[]
  prodi_per_fakultas: Record<string, string[]>
  unit_kerja: string[]
  jabatan_fungsional: string[]
}

export interface EmployeeSummaryResponse {
  total: number
  aktif: number
  non_aktif: number
  dosen_aktif: number
  dosen_non_aktif: number
  tendik_aktif: number
  tendik_non_aktif: number
  perlu_tinjauan: number
  nidn_pinjam: number
  per_kategori: {
    dosen_tetap: number
    dosen_tidak_tetap: number
    tendik: number
  }
  per_fakultas: Array<{
    fakultas: string
    total: number
    aktif: number
  }>
  per_unit_kerja: Array<{
    unit_kerja: string
    total: number
    aktif: number
  }>
  per_jabatan_fungsional: Array<{
    jabatan: string
    count: number
  }>
}

export interface EmployeeCreatePayload {
  nama_lengkap: string
  kategori: EmployeeCategory
  unit_kerja?: string
  fakultas?: string
  prodi?: string
  jabatan_fungsional?: string
  jabatan_struktural?: string
  nidn?: string | null
  email?: string | null
  is_active?: boolean
  nidn_pinjam?: boolean
  perlu_tinjauan?: boolean
  catatan_status?: string
}

export interface EmployeePatchPayload {
  is_active?: boolean
  kategori?: EmployeeCategory
  nidn_pinjam?: boolean
  perlu_tinjauan?: boolean
  catatan_status?: string
  nama_lengkap?: string
  unit_kerja?: string
  fakultas?: string
  prodi?: string
  jabatan_fungsional?: string
  jabatan_struktural?: string
  nidn?: string | null
  email?: string | null
  reason?: string
}

export interface PreviewRow {
  row_no: number
  source_key: string
  nama_lengkap: string
  kategori: string
  unit_kerja: string
  fakultas: string
  prodi: string
  jabatan_fungsional: string
  nidn: string | null
  email: string | null
  is_active: boolean
  nidn_pinjam: boolean
  perlu_tinjauan: boolean
  catatan_status: string
  action: 'insert' | 'update' | 'merge_db' | 'error'
  errors: string[]
  warnings: string[]
}

export interface EmployeeImportPreviewResponse {
  ok: boolean
  filename: string
  preview: {
    format: string
    summary: {
      total_read: number
      valid_count: number
      will_insert: number
      will_update: number
      will_merge: number
      merged_in_file: number
      skipped: number
      error_count: number
      warning_count: number
      per_kategori: Record<string, number>
      per_fakultas: Record<string, number>
      per_unit_kerja: Record<string, number>
    }
    rows: PreviewRow[]
    merged_records: Array<{ nama: string; source_key: string; info: string }>
    skipped_reasons: string[]
  }
}

export interface EmployeeImportConfirmResponse {
  ok: boolean
  report: {
    total_read: number
    imported: number
    merged_count: number
    skipped: number
    skipped_reasons: string[]
    merged_records: Array<{ nama: string; source_key: string; info: string }>
    vokasi_records: Array<{ nama: string; prodi: string; sheet_sumber: string }>
    rejected_rows: Array<{ row_no: number; sheet: string; nama_lengkap: string; email?: string; reason: string }>
    per_kategori: Record<string, number>
    per_fakultas: Record<string, number>
  }
}

export interface EmailRowResult {
  row_no: number
  identifier: string
  email: string
  status: 'updated' | 'error' | 'ambiguous' | 'duplicate'
  employee_id?: number
  nama_lengkap?: string
  message: string
}

export interface EmployeeEmailImportResponse {
  ok: boolean
  report: {
    total_rows: number
    updated_count: number
    error_count: number
    ambiguous_count: number
    duplicate_count: number
    results: EmailRowResult[]
  }
}
