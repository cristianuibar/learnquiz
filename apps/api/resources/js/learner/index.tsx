import { Link, router, usePage } from '@inertiajs/react'
import { useEffect, useRef, useState } from 'react'
import { loadingTitle, slowAfterMs, startSlow } from '@learnquiz/api/system-copy'
import type { SessionView } from '@learnquiz/api'
import { Working } from '@/components/working'
import { getSession, endSession, post, useLearner, type PushSettings } from './actions'
import { InlineError, errorMessage } from './inline-error'
import { QuickSession, goneState } from './quick-session'
import { PushOptIn } from './push-opt-in'
import Start from './start'
import Today from './today'
import Profile from './profile'
import Settings from './settings'
import Flag from './flag'
import Guest from './guest'
import Path from './path'
import Unit from './unit'
import Welcome from './welcome'
import Play from './play'
import Done from './done'

type Data = { summary?: unknown; sessionId?: string; itemId?: string; unitId?: string; push?: PushSettings }
type Loaded =
  | { status: 'question'; view: SessionView }
  | { status: 'answered' | 'unavailable' }
  | { status: 'redirect'; url: string }

async function openSession({ sessionId, itemId }: Data, search: URLSearchParams): Promise<Loaded> {
  if (!sessionId && !itemId) {
    const start = search.get('start')
    const topicId = search.get('topicId')
    if (!topicId || (start !== 'placement' && start !== 'session')) throw new Error('Choose a topic to start.')
    const session = await post<{ sessionId: string }>(start === 'placement' ? start : 'start', {
      topicId,
      unitId: search.get('unitId') || undefined,
    })
    return { status: 'redirect', url: '/play/' + encodeURIComponent(session.sessionId) }
  }
  try {
    if (itemId) {
      const session = await post<{ sessionId: string }>('quick', { itemId, pushId: search.get('pushId') || undefined })
      sessionId = session.sessionId
    }
    if (!sessionId) throw new Error('Session not found.')
    const view = await getSession({ sessionId })
    if (!view.ended && view.item) return { status: 'question', view }
    if (itemId) return { status: (await endSession({ sessionId })).total ? 'answered' : 'unavailable' }
    return { status: 'redirect', url: '/play/' + encodeURIComponent(view.id) + '/done' }
  } catch (error) {
    const status = itemId && goneState(error)
    if (status) return { status }
    throw error
  }
}

function Session({ data, search }: { data: Data; search: URLSearchParams }) {
  const request = useRef<Promise<Loaded> | null>(null)
  const [result, setResult] = useState<Loaded>()
  const [error, setError] = useState('')
  const [attempt, setAttempt] = useState(0)
  const [slow, setSlow] = useState(false)
  useEffect(() => {
    let active = true
    const stop = router.on('start', () => {
      active = false
    })
    const timer = setTimeout(
      () => setSlow(true),
      slowAfterMs(search.get('start') === 'placement' ? 'placement' : 'session'),
    )
    request.current ??= openSession(data, search)
    request.current.then(
      (value) => {
        clearTimeout(timer)
        if (!active) return
        if (value.status === 'redirect') router.visit(value.url, { replace: true })
        else setResult(value)
      },
      (err) => {
        clearTimeout(timer)
        if (active) setError(errorMessage(err))
      },
    )
    return () => {
      active = false
      clearTimeout(timer)
      stop()
    }
  }, [attempt, data, search])
  if (result?.status === 'question' && !data.itemId) return <Play key={result.view.id} initial={result.view} />
  if (result && result.status !== 'redirect') return <QuickSession {...result} />
  return (
    <main className="mx-auto flex max-w-xl flex-col gap-6 px-4 py-10">
      <h1 className="text-title-2 text-ink">{loadingTitle}</h1>
      {error ? (
        <InlineError
          message={error}
          onRetry={() => {
            request.current = null
            setError('')
            setSlow(false)
            setAttempt((n) => n + 1)
          }}
        />
      ) : (
        <Working label={slow ? startSlow : 'Getting your questions ready'} />
      )}
      <Link href="/today" className="text-label text-brand">
        Back to Today
      </Link>
    </main>
  )
}

export default function Learner() {
  const { url } = usePage()
  const { data } = useLearner<Data>()
  const page = new URL(url, location.origin)
  const path = page.pathname.replace(/\/$/, '')
  switch (path) {
    case '/start':
      return <Start />
    case '/today':
      return <Today />
    case '/me':
      return <Guest />
    case '/me/profile':
      return <Profile />
    case '/me/settings':
      return <Settings />
    case '/me/flag':
      return <Flag />
    case '/welcome':
      return <Welcome />
    case '/opt-in':
      return data.push && <PushOptIn {...data.push} />
  }
  if (path.startsWith('/t/')) return data.unitId ? <Unit /> : <Path />
  if (data.summary) return <Done />
  return <Session key={url} data={data} search={page.searchParams} />
}
