export type OutboxStatus = 'pending' | 'sending' | 'sent' | 'failed' | 'skipped'

export interface MailStatusResponse {
  provider: string
  configured: boolean
  config_valid: boolean
  config_error: string | null
  config_summary: {
    sender: string | null
    sender_name: string
    tenant_id_configured: boolean
    client_id_configured: boolean
    client_secret_configured: boolean
    rate_per_minute: number
    max_attempts: number
    retention_days: number
    auto_issue_enabled: boolean
    dry_run_log: boolean
    helpdesk_configured: boolean
    test_allowed_domains: string[]
  }
  admin_email: string | null
  status_notice: string
  counts_24h: {
    pending: number
    sending: number
    sent: number
    failed: number
    skipped: number
    total: number
  }
  error_summary: Array<{
    status: string
    error: string
    count: number
  }>
}

export interface EmailOutboxItem {
  id: number
  employee_id: number | null
  staff_id: number | null
  voucher_id: number | null
  to_email: string
  subject: string
  status: OutboxStatus
  attempts: number
  last_error: string
  provider: string
  graph_request_id: string | null
  idempotency_key: string
  created_at: string
  sent_at: string | null
  next_attempt_at: string
  sending_started_at: string | null
  body_purged_at: string | null
}

export interface MailOutboxResponse {
  items: EmailOutboxItem[]
  total: number
  page: number
  limit: number
  totalPages: number
  error_summary: Array<{
    status: string
    error: string
    count: number
  }>
}
