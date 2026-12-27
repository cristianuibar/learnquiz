import { router } from '@inertiajs/react'
import { useEffect, useState, type ReactNode } from 'react'

export const id = encodeURIComponent
export const date = (time: number | null) => (time ? new Date(time).toLocaleDateString() : '—')
export type Shell = {
  orgId: string
  slug: string
  name: string
  role: 'owner' | 'admin' | null
  logoUrl: string | null
  readOnly: boolean
}
export type Scope = { shell: Shell; base: string; api: string }
export type Named = { id: string; name: string }
export function useRefresh(active: boolean) {
  useEffect(() => {
    if (!active) return
    const handle = setInterval(() => {
      if (document.visibilityState === 'visible' && !document.querySelector('.portal form:focus-within'))
        router.reload({ only: ['data'] })
    }, 10000)
    return () => clearInterval(handle)
  }, [active])
}

export function Action({
  children,
  run,
  label,
  danger = false,
  confirm: warning,
}: {
  children?: ReactNode
  run: (fields: FormData) => Promise<void | string | false>
  label: string
  danger?: boolean
  confirm?: string
}) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  return (
    <form
      onSubmit={async (e) => {
        e.preventDefault()
        if (busy || (warning && !window.confirm(warning))) return
        const fields = new FormData(e.currentTarget)
        setBusy(true)
        setError('')
        try {
          const url = await run(fields)
          if (url === false) return
          router.visit(url || location.href, { preserveScroll: !url, replace: !url })
        } catch (err) {
          setError(err instanceof Error ? err.message : 'Could not save your changes.')
        } finally {
          setBusy(false)
        }
      }}
    >
      <fieldset disabled={busy}>
        {children}
        {error && <p role="alert">{error}</p>}
        <button className={danger ? 'danger' : ''}>{busy ? 'Working…' : label}</button>
      </fieldset>
    </form>
  )
}

export async function write<T = void>(path: string, method = 'POST', data: object = {}): Promise<T> {
  const multipart = data instanceof FormData
  const response = await fetch(path, {
    method,
    headers: {
      Accept: 'application/json',
      'X-Requested-With': 'XMLHttpRequest',
      ...(!multipart && { 'Content-Type': 'application/json' }),
    },
    body: multipart ? data : JSON.stringify(data),
  })
  if (response.status === 401) throw new Error('Your session expired. Sign in again.')
  const result = await response.json().catch(() => {
    throw new Error('Could not read the response. Refresh to check the result.')
  })
  if (!response.ok) throw new Error(result?.error || 'Could not save your changes.')
  return result
}
