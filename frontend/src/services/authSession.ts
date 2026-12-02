export const AUTH_EXPIRED_EVENT = 'vk:unauthorized'

let sessionUnauthorized = false

export function isSessionUnauthorized(): boolean {
  return sessionUnauthorized
}

export function resetSessionUnauthorized(): void {
  sessionUnauthorized = false
}

export function resolveLoginPath(requestPath?: string): '/admin/masuk' | '/finance/masuk' | null {
  if (typeof window !== 'undefined') {
    const pathname = window.location.pathname
    if (pathname.startsWith('/finance')) return '/finance/masuk'
    if (pathname.startsWith('/admin')) return '/admin/masuk'
    if (pathname.startsWith('/scan')) return null
  }
  if (requestPath) {
    if (requestPath.includes('/finance/')) return '/finance/masuk'
    if (requestPath.includes('/admin/') || requestPath.includes('/employees')) return '/admin/masuk'
  }
  return null
}

export function handleUnauthorizedResponse(requestPath?: string): void {
  if (typeof window === 'undefined') return
  const loginPath = resolveLoginPath(requestPath)
  if (!loginPath) return
  if (window.location.pathname === loginPath) return
  if (sessionUnauthorized) return

  sessionUnauthorized = true
  window.dispatchEvent(new CustomEvent(AUTH_EXPIRED_EVENT, { detail: { loginPath } }))
}
