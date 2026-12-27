import { createInertiaApp, Link, usePage } from '@inertiajs/react'
import type { Branding, SessionResponse } from '@learnquiz/api'
import { brandCss } from '@learnquiz/tokens'
import { House, Route, User } from 'lucide-react'
import { type ReactNode, useEffect, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { LearnQuizMark } from '@/components/learn-quiz-mark'
import { Button } from '@/components/ui/button'
import { authenticate, Credentials, Home } from './auth'
import './styles.css'

type Shared = {
  auth: SessionResponse
  branding: Branding | null
  flash: string | null
  data?: { latestTopicId?: string }
}

function Header({ auth, branding }: Pick<Shared, 'auth' | 'branding'>) {
  const [failed, setFailed] = useState(false)
  async function logout() {
    try {
      await authenticate('logout')
      location.replace('/')
    } catch {
      setFailed(true)
    }
  }
  return (
    <header className="mx-auto flex min-h-16 max-w-6xl flex-wrap items-center justify-between gap-3 px-4 py-2">
      <Link href={auth.user ? '/today' : '/'} className="flex items-center gap-2 text-lg font-bold">
        {branding?.logoUrl ? (
          <img src={branding.logoUrl} alt={branding.name} className="max-h-10 max-w-48" />
        ) : (
          <>
            <LearnQuizMark className="size-7" />
            Learn Quiz
          </>
        )}
      </Link>
      <nav aria-label="Account" className="flex flex-wrap items-center gap-4 text-label text-brand">
        {auth.user && !auth.user.isAnonymous ? (
          <>
            {auth.adminCompanies.map((company) => (
              <Link key={company.slug} href={'/org/' + encodeURIComponent(company.slug)}>
                {company.name}
              </Link>
            ))}
            {auth.user.role === 'admin' && <Link href="/admin">Staff</Link>}
            <Link href="/me/profile">{auth.user.name}</Link>
            <Button variant="ghost" onClick={logout}>
              Sign out
            </Button>
            {failed && <span role="alert">Sign out failed. Try again.</span>}
          </>
        ) : (
          <Link href="/sign-in">Sign in</Link>
        )}
      </nav>
    </header>
  )
}

function BottomNav({ path, topic }: { path: string; topic?: string }) {
  const tabs = [
    ['Today', House, topic ? '/today' : '/start', path === '/today'],
    ['Path', Route, topic && '/t/' + encodeURIComponent(topic) + '/path', path.startsWith('/t/')],
    ['Profile', User, '/me/profile', path.startsWith('/me')],
  ] as const
  return (
    <div className="h-[calc(4rem+env(safe-area-inset-bottom))]">
      <nav
        aria-label="Main"
        className="fixed inset-x-0 bottom-0 z-40 border-t border-border bg-surface-card pb-[env(safe-area-inset-bottom)]"
      >
        <div className="mx-auto grid h-16 max-w-xl grid-cols-3">
          {tabs.map(([name, Icon, href, active]) => {
            const label = (
              <>
                <span className={active ? 'rounded-full bg-brand-tint px-4 py-1' : 'py-1'}>
                  <Icon aria-hidden />
                </span>
                {name}
              </>
            )
            const classes =
              'flex flex-col items-center justify-center text-xs font-semibold ' +
              (active ? 'text-brand' : 'text-ink-muted')
            return href ? (
              <Link key={name} href={href} className={classes} aria-current={active ? 'page' : undefined}>
                {label}
              </Link>
            ) : (
              <span key={name} aria-disabled className={classes}>
                {label}
              </span>
            )
          })}
        </div>
      </nav>
    </div>
  )
}

function Layout({ children }: { children: ReactNode }) {
  const {
    props: { auth, branding, flash, data },
    url,
    component,
  } = usePage<Shared>()
  const path = new URL(url, location.origin).pathname.replace(/\/$/, '') || '/'
  const portal = /^\/(org|admin)(\/|$)/.test(path)
  const accent = !portal && branding?.accent
  useEffect(() => {
    if (!auth.user) return
    const renewal = new AbortController()
    const renew = () => {
      if (document.visibilityState === 'visible') {
        fetch('/auth/me', { signal: renewal.signal })
          .then((response) => {
            if (response.status === 401) location.reload()
          })
          .catch(() => {})
      }
    }
    renew()
    const timer = setInterval(renew, 3600000)
    return () => {
      renewal.abort()
      clearInterval(timer)
    }
  }, [auth.user?.id])
  useEffect(() => {
    const heading = document.querySelector('h1')
    if (heading) {
      heading.tabIndex = -1
      heading.focus({ preventScroll: true })
      document.title = heading.textContent + ' · Learn Quiz'
    }
  }, [path])
  return (
    <>
      {accent && <style>{brandCss(accent)}</style>}
      {(portal || ['/', '/start', '/me'].includes(path) || component === 'Credentials') && (
        <Header auth={auth} branding={portal ? null : branding} />
      )}
      {flash && (
        <p role="status" className="mx-auto max-w-xl px-4 py-2 text-brand">
          {flash}
        </p>
      )}
      {children}
      {auth.user && /^\/(today|t\/[^/]+\/path|me|me\/profile)$/.test(path) && (
        <BottomNav path={path} topic={data?.latestTopicId} />
      )}
    </>
  )
}

function ErrorPage() {
  const { error } = usePage<{ error: { status: number } }>().props
  return (
    <main className="mx-auto grid max-w-xl gap-6 px-4 py-16">
      <h1 className="text-title-1">
        {error.status === 403 ? 'Access denied' : error.status === 404 ? 'Page not found' : 'Could not load this page'}
      </h1>
      <Link className="text-brand" href="/">
        Back to Learn Quiz
      </Link>
    </main>
  )
}

createInertiaApp({
  async resolve(name) {
    const Page =
      name === 'Learner'
        ? (await import('./learner')).default
        : name === 'Portal'
          ? (await import('./portal')).default
          : name === 'Home'
            ? Home
            : name === 'Credentials'
              ? Credentials
              : ErrorPage
    return Object.assign(Page, { layout: Layout })
  },
  setup({ el, App, props }) {
    createRoot(el).render(<App {...props} />)
  },
})
navigator.serviceWorker?.register('/sw.js').catch(() => {})
