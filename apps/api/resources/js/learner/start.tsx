import { useEffect, useRef, useState } from 'react'
import { router, Link, usePage } from '@inertiajs/react'
import { useLearner, post, errorMessage } from './actions'
import { Working } from '@/components/working'
import { authenticate } from '../auth'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import { MAX_SOURCE_TEXT_CHARS } from '@/lib/limits'

type Topic = { topicId: string; status: 'generating' | 'ready' | 'failed' }

const NEW_TOPICS_UNAVAILABLE = 'Creating new topics is unavailable right now. Your existing topics still work.'
const phaseLabel = { idle: '', curriculum: 'Building your curriculum', questions: 'Writing your first questions' }

export default function Start() {
  const {
    auth: { user },
    data: { available },
  } = useLearner<{ available: boolean }>()
  const search = new URL(usePage().url, location.origin).searchParams
  const created = useRef<{ key: string; topic: Topic }>(undefined)
  const active = useRef(true)
  useEffect(() => {
    active.current = true
    return () => {
      active.current = false
    }
  }, [])
  const [topic, setTopic] = useState(search.get('topic') ?? '')
  const [goal, setGoal] = useState('')
  const [sourceText, setSourceText] = useState('')
  const [status, setStatus] = useState<keyof typeof phaseLabel>('idle')
  const [error, setError] = useState('')

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!available || status !== 'idle') return
    setStatus('curriculum')
    setError('')
    try {
      if (!user) await authenticate('guest')
      if (!active.current) return
      const key = JSON.stringify([topic.trim(), goal.trim(), sourceText.trim()])
      if (created.current?.key !== key) {
        const result = await post<Topic>('topic', {
          topic: topic.trim(),
          goal: goal.trim() || undefined,
          sourceText: sourceText.trim() || undefined,
        })
        created.current = { key, topic: result }
      }
      const pending = created.current
      const { topicId } = pending.topic
      const deadline = Date.now() + 10 * 60_000
      while (pending.topic.status === 'generating') {
        if (Date.now() >= deadline)
          throw new Error('Your topic is still being prepared. Try again to check its progress.')
        await new Promise((resolve) => setTimeout(resolve, 3000))
        if (!active.current) return
        pending.topic = await post<Topic>('topic-status', { topicId })
      }
      if (!active.current) return
      if (pending.topic.status !== 'ready') {
        created.current = undefined
        throw new Error('We couldn’t build this topic. Try again.')
      }
      setStatus('questions')
      const { sessionId } = await post<{ sessionId: string }>('placement', { topicId })
      if (active.current) router.visit('/play/' + encodeURIComponent(sessionId))
    } catch (err) {
      setError(errorMessage(err, "Couldn't set up your topic. Check your connection and try again."))
      setStatus('idle')
    }
  }

  return (
    <main className="mx-auto w-full max-w-xl px-4 pt-8 pb-16">
      {status === 'idle' && (
        <div className="mb-8 flex items-baseline justify-between gap-4">
          <h1 className="text-title-1 text-ink">What do you want to learn?</h1>
          <span className="shrink-0 text-sm font-medium text-muted-foreground">1 of 2</span>
        </div>
      )}
      {status === 'idle' ? (
        <form className="flex flex-col gap-6" onSubmit={submit}>
          <div className="flex flex-col gap-2">
            <Label htmlFor="topic">Topic</Label>
            <Input
              id="topic"
              value={topic}
              onChange={(e) => setTopic(e.target.value)}
              minLength={2}
              maxLength={200}
              required
              autoFocus
            />
          </div>
          <div className="flex flex-col gap-2">
            <Label htmlFor="goal">Goal (optional)</Label>
            <Input id="goal" value={goal} onChange={(e) => setGoal(e.target.value)} maxLength={300} />
          </div>
          <div className="flex flex-col gap-2">
            <Label htmlFor="source">Paste your material (optional)</Label>
            <Textarea
              id="source"
              className="min-h-32"
              value={sourceText}
              onChange={(e) => setSourceText(e.target.value)}
              maxLength={MAX_SOURCE_TEXT_CHARS}
            />
          </div>
          {error && (
            <p role="alert" className="text-sm font-medium text-wrong">
              {error}
            </p>
          )}
          {!available && (
            <p id="start-unavailable" role="status" className="text-body text-ink-muted">
              {NEW_TOPICS_UNAVAILABLE}
            </p>
          )}
          <Button
            type="submit"
            disabled={!available}
            aria-describedby={available ? undefined : 'start-unavailable'}
            className="w-full px-6 sm:w-auto sm:self-end"
          >
            Find my level
          </Button>
        </form>
      ) : (
        <Working label={phaseLabel[status]} />
      )}
      {user && (
        <Link className="mt-4 inline-block text-label text-brand" href="/me">
          My progress
        </Link>
      )}
    </main>
  )
}
