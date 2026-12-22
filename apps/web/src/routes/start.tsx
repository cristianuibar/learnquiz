import { useRef, useState } from 'react'
import { createFileRoute, useRouter } from '@tanstack/react-router'
import { useServerFn } from '@tanstack/react-start'
import { errorMessage } from '@/components/inline-error'
import { QuestionSkeleton } from '@/components/session-loading'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import { authClient } from '@/lib/auth-client'
import { MAX_SOURCE_TEXT_CHARS } from '@/lib/limits'
import { createTopic, NEW_TOPICS_UNAVAILABLE } from '@/server/curriculum'
import { canCreateTopic } from '@/server/topic-start'
import { startPlacement } from '@/server/play'

export const Route = createFileRoute('/start')({
  validateSearch: (search: Record<string, unknown>): { topic?: string } => ({
    topic: typeof search.topic === 'string' ? search.topic : undefined,
  }),
  loader: () => canCreateTopic(),
  component: Start,
})

const phaseLabel = { idle: '', curriculum: 'Building your curriculum', questions: 'Writing your first questions' }

function Start() {
  const { user } = Route.useRouteContext()
  const search = Route.useSearch()
  const available = Route.useLoaderData()
  const router = useRouter()
  const create = useServerFn(createTopic)
  const place = useServerFn(startPlacement)
  const created = useRef<{ key: string; topicId: string }>(undefined) // a retry after a failed placement reuses the topic
  const [topic, setTopic] = useState(search.topic ?? '')
  const [goal, setGoal] = useState('')
  const [sourceText, setSourceText] = useState('')
  const [status, setStatus] = useState<keyof typeof phaseLabel>('idle')
  const [error, setError] = useState('')

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!available) return
    setStatus('curriculum')
    setError('')
    try {
      if (!user) {
        const { error } = await authClient.signIn.anonymous()
        if (error) throw new Error(error.message ?? 'Could not sign in')
        await router.invalidate()
      }
      const key = JSON.stringify([topic.trim(), goal.trim(), sourceText.trim()])
      if (created.current?.key !== key) {
        const { topicId } = await create({
          data: {
            topic: topic.trim(),
            goal: goal.trim() || undefined,
            sourceText: sourceText.trim() || undefined,
          },
        })
        created.current = { key, topicId }
      }
      await router.invalidate()
      setStatus('questions')
      const { sessionId } = await place({ data: { topicId: created.current.topicId } })
      await router.navigate({ to: '/play/$sessionId', params: { sessionId } })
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
            <Input
              id="goal"
              value={goal}
              onChange={(e) => setGoal(e.target.value)}
              maxLength={300}
            />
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
            <p id="start-unavailable" role="status" className="text-body text-ink-muted">{NEW_TOPICS_UNAVAILABLE}</p>
          )}
          <Button type="submit" disabled={!available} aria-describedby={available ? undefined : 'start-unavailable'} className="w-full px-6 sm:w-auto sm:self-end">
            Find my level
          </Button>
        </form>
      ) : (
        <QuestionSkeleton />
      )}
      <p role="status" className="mt-6 text-center text-title-2 text-ink empty:sr-only">
        {phaseLabel[status]}
      </p>
    </main>
  )
}
