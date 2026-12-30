export type FocusTargetType =
  | 'pending_bank'
  | 'payout_pending'
  | 'payout_expired'
  | 'new_device'
  | 'new_tenant'
  | 'tenant'
  | 'payout'

export interface FocusTarget {
  type: FocusTargetType
  refId?: string
  tenantId?: number
}

const STORAGE_KEY = 'focusTarget'
export const FOCUS_TARGET_EVENT = 'app:focus-target'

export function setFocusTarget(target: FocusTarget): void {
  try {
    sessionStorage.setItem(STORAGE_KEY, JSON.stringify(target))
  } catch {
    /* sessionStorage mungkin diblokir */
  }
  window.dispatchEvent(new CustomEvent<FocusTarget>(FOCUS_TARGET_EVENT, { detail: target }))
}

export function peekFocusTarget(): FocusTarget | null {
  try {
    const raw = sessionStorage.getItem(STORAGE_KEY)
    if (!raw) return null
    const parsed = JSON.parse(raw) as FocusTarget
    if (!parsed || !parsed.type) return null
    return parsed
  } catch {
    return null
  }
}

export function clearFocusTarget(): void {
  try {
    sessionStorage.removeItem(STORAGE_KEY)
  } catch {
    /* ignore */
  }
}

export function highlightAndScroll(el: Element): void {
  el.scrollIntoView({ behavior: 'smooth', block: 'center' })
  el.classList.add('ring-2', 'ring-blue-500')
  window.setTimeout(() => {
    el.classList.remove('ring-2', 'ring-blue-500')
  }, 2000)
}
