import { useState, type FormEvent } from 'react'
import { Link, router } from '@inertiajs/react'
import { Eye, EyeOff } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { sitePath } from '@/lib/utils'

export async function authenticate(action: string, fields: Record<string, string> = {}) {
  const response = await fetch('/auth/' + action, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Requested-With': 'XMLHttpRequest', Accept: 'application/json' },
    body: JSON.stringify(fields),
  })
  if (response.ok || (action === 'logout' && response.status === 401)) {
    if (action !== 'forgot-password') router.clearHistory()
    return
  }
  if (response.status === 429) throw new Error('Too many requests. Try again in a minute.')
  if (response.status === 401) throw new Error('Check your email and password.')
  if (response.status === 409) throw new Error('This account already exists or your session changed. Try signing in.')
  if (response.status === 422)
    throw new Error(
      action === 'reset-password'
        ? 'Check your password or request a new reset link.'
        : 'Check your details and try again.',
    )
  throw new Error('This service is unavailable. Try again later.')
}

export function Home() {
  const [topic, setTopic] = useState('')
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  async function guest() {
    setBusy(true)
    try {
      await authenticate('guest')
      location.assign('/start?topic=' + encodeURIComponent(topic.trim()))
    } catch {
      setError('Could not start a guest session. Try again.')
      setBusy(false)
    }
  }
  return (
    <main className="mx-auto flex max-w-xl flex-col gap-8 px-4 py-16">
      <h1 className="text-4xl font-bold tracking-tight sm:text-5xl">Quiz it, until you learn it</h1>
      <form action="/start" className="flex flex-col gap-3 sm:flex-row">
        <Input
          name="topic"
          aria-label="What do you want to learn?"
          placeholder="What do you want to learn?"
          value={topic}
          onChange={(event) => setTopic(event.target.value)}
          maxLength={200}
        />
        <Button disabled={busy}>Start learning</Button>
      </form>
      <Button variant="secondary" disabled={busy} onClick={guest}>
        Continue as a guest
      </Button>
      {error && <p role="alert">{error}</p>}
      <Link href="/org/new" className="text-center font-semibold text-brand">
        Set up a company
      </Link>
    </main>
  )
}

export function Credentials() {
  const query = new URLSearchParams(location.search)
  const path = location.pathname.replace(/\/$/, '')
  const register = path === '/register' || (path === '/sign-in' && query.get('mode') === 'up')
  const forgot = path === '/forgot-password'
  const reset = path === '/reset-password'
  const title = register ? 'Create an account' : forgot ? 'Forgot password' : reset ? 'Reset password' : 'Sign in'
  const [busy, setBusy] = useState(false)
  const [notice, setNotice] = useState('')
  const [error, setError] = useState('')
  const [shown, setShown] = useState(false)
  const next = sitePath(query.get('redirect') ?? query.get('next')) ?? '/'
  query.delete('mode')
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const fields = Object.fromEntries(new FormData(event.currentTarget)) as Record<string, string>
    if (reset) fields.token = new URLSearchParams(location.hash.slice(1)).get('token') ?? ''
    setBusy(true)
    setError('')
    try {
      await authenticate(
        register ? 'register' : forgot ? 'forgot-password' : reset ? 'reset-password' : 'login',
        fields,
      )
      if (forgot) setNotice('If this email has an account, check your inbox for a reset link.')
      else if (reset) {
        history.replaceState(history.state, '', location.pathname)
        setNotice('Your password has been updated. Sign in with your new password.')
      } else {
        const url = new URL(next, location.origin)
        location.replace(url.origin === location.origin ? url : '/')
      }
    } catch (reason) {
      setError(reason instanceof TypeError ? 'Check your connection and try again.' : String((reason as Error).message))
    } finally {
      setBusy(false)
    }
  }
  return (
    <main className="mx-auto flex max-w-md flex-col gap-6 px-4 py-8">
      <h1 className="text-title-1">{title}</h1>
      {notice ? (
        <p role="status">{notice}</p>
      ) : (
        <form onSubmit={submit} className="grid gap-5">
          {register && (
            <label>
              Name
              <Input name="name" autoComplete="name" required maxLength={255} />
            </label>
          )}
          {!reset && (
            <label>
              Email
              <Input
                type="email"
                name="email"
                autoComplete="email"
                required
                maxLength={254}
                defaultValue={query.get('email') ?? ''}
              />
            </label>
          )}
          {!forgot && (
            <div>
              <label htmlFor="password">{reset ? 'New password' : 'Password'}</label>
              <div className="relative">
                <Input
                  id="password"
                  className="pr-14"
                  name="password"
                  type={shown ? 'text' : 'password'}
                  required
                  minLength={register || reset ? 8 : 1}
                  autoComplete={register || reset ? 'new-password' : 'current-password'}
                />
                <Button
                  type="button"
                  variant="ghost"
                  size="icon"
                  className="absolute inset-y-0 right-0"
                  aria-label={shown ? 'Hide password' : 'Show password'}
                  onClick={() => setShown(!shown)}
                >
                  {shown ? <EyeOff /> : <Eye />}
                </Button>
              </div>
            </div>
          )}
          {error && (
            <p role="alert" className="text-wrong">
              {error}
            </p>
          )}
          <Button disabled={busy}>{forgot ? 'Send reset link' : title}</Button>
        </form>
      )}
      <Link
        href={(register || forgot || reset ? '/sign-in?' : '/register?') + query}
        className="text-brand font-semibold"
      >
        {register || forgot || reset ? 'Sign in' : 'Create an account'}
      </Link>
      {!forgot && !reset && !register && (
        <Link href={'/forgot-password?' + query} className="text-brand">
          Forgot password?
        </Link>
      )}
    </main>
  )
}
