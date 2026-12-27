import { ModelTrace } from './model-trace'
import { useLearner, getSession, answerItem, nextItem, endSession, prepareNextSession } from './actions'
import { router } from '@inertiajs/react'
import { useEffect, useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import { InlineError, errorMessage } from './inline-error'
import { ProgressHeader } from '@/components/progress-header'
import { ModelLabel } from '@/components/model-label'
import { RevealOverlay } from './reveal-overlay'
import { RevealedOptions } from '@/components/revealed-options'
import { QuestionScreen } from './question-screen'
import { toAnswer } from '@/components/question/to-answer'
import { Working } from '@/components/working'
import { stopSpeaking } from '@/lib/speech'
import { isAnswerReady } from '@learnquiz/api'
import type { Confidence, Reveal, SessionView } from '@learnquiz/api'
import { checkFailedMessage } from '@learnquiz/api/system-copy'

function isAnswerConflict(err: unknown): boolean {
  const e = err as { status?: number; message?: string }
  return (
    e?.status === 409 ||
    [
      'Already answered',
      'This session has ended',
      'That is not the current question',
      'This question has been retired',
    ].some((m) => e?.message?.includes(m))
  )
}

function isRetryableCheckError(err: unknown): boolean {
  const e = err as { status?: number; name?: string }
  if (typeof e?.status === 'number') return e.status >= 500
  return (
    (typeof navigator !== 'undefined' && navigator.onLine === false) ||
    err instanceof TypeError ||
    e?.name === 'AbortError' ||
    e?.name === 'TimeoutError'
  )
}

const draftKey = (sessionId: string, itemId: string) => `learnquiz:draft:${sessionId}:${itemId}`

function readDraft(key: string): { choice: string; confidence: Confidence | null } | null {
  try {
    const draft = JSON.parse(sessionStorage.getItem(key) ?? 'null')
    if (typeof draft?.choice !== 'string') return null
    return {
      choice: draft.choice.slice(0, 1000),
      confidence: ['sure', 'unsure', 'guess'].includes(draft.confidence) ? draft.confidence : null,
    }
  } catch {
    return null
  }
}

function writeDraft(key: string, choice: string, confidence: Confidence | null) {
  try {
    if (choice === '' && confidence === null) sessionStorage.removeItem(key)
    else sessionStorage.setItem(key, JSON.stringify({ choice, confidence }))
  } catch {}
}

let documentChecked = false
function openedFromHistory() {
  if (documentChecked) return false
  documentChecked = true
  const nav = performance.getEntriesByType?.('navigation')[0] as PerformanceNavigationTiming | undefined
  return nav?.type === 'back_forward'
}

export default function Play({ initial }: { initial: SessionView }) {
  const { branding } = useLearner()

  const [view, setView] = useState(initial)
  const [choice, setChoice] = useState('')
  const [confidence, setConfidence] = useState<Confidence | null>(null)
  const [reveal, setReveal] = useState<Reveal | null>(null)
  const [announcement, setAnnouncement] = useState('')
  const [busy, setBusy] = useState(false)

  const [loading, setLoading] = useState(true)

  const [error, setError] = useState<{ message: string; retry: () => void; ending?: boolean } | null>(null)
  const shownAt = useRef(Date.now())
  const questionHeading = useRef<HTMLHeadingElement>(null)

  const revealShowing = useRef(false)
  revealShowing.current = Boolean(reveal)

  const reportPending = useRef(false)

  const { item, progress } = view
  const placement = view.kind === 'placement'
  const ready =
    Boolean(item && isAnswerReady(item.format, toAnswer(item.format, choice), item.options.length)) &&
    confidence !== null

  useEffect(() => {
    prepareNextSession({ sessionId: initial.id }).catch(() => {})
  }, [initial.id])

  useEffect(() => {
    const heading = questionHeading.current

    if (heading && document.activeElement !== heading && heading.closest('form')?.contains(document.activeElement))
      return
    heading?.focus()
  }, [item?.id, progress.position])

  useEffect(() => {
    if (!initial.item) return
    const draft = readDraft(draftKey(initial.id, initial.item.id))
    if (!draft) return
    setChoice(draft.choice)
    setConfidence(draft.confidence)
  }, [initial])

  useEffect(() => {
    const reload = () => {
      if (revealShowing.current) return setLoading(false)
      void run(async () => {
        await resync()
        setLoading(false)
      })
    }
    if (openedFromHistory()) reload()
    else setLoading(false)
    const onPageShow = (e: PageTransitionEvent) => {
      if (!e.persisted) return

      if (revealShowing.current) return
      flushSync(() => setLoading(true))
      reload()
    }
    window.addEventListener('pageshow', onPageShow)
    return () => window.removeEventListener('pageshow', onPageShow)
  }, [])

  useEffect(() => {
    if (item && !reveal) writeDraft(draftKey(view.id, item.id), choice, confidence)
  }, [view.id, item, reveal, choice, confidence])

  async function run(fn: () => Promise<void>, message: (err: unknown) => string = errorMessage, ending = false) {
    setBusy(true)
    setError(null)
    try {
      await fn()
    } catch (err) {
      setError({ message: message(err), retry: () => run(fn, message, ending), ending })
    }
    setBusy(false)
  }

  const finish = () =>
    run(async () => {
      await endSession({ sessionId: view.id })
      router.visit(`/play/${encodeURIComponent(view.id)}/done${reportPending.current ? '?report=sent' : ''}`, {
        replace: true,
      })
    })

  const leave = () =>
    run(
      async () => {
        stopSpeaking()
        await endSession({ sessionId: view.id })
        router.visit('/today')
      },
      errorMessage,
      true,
    )

  async function resync() {
    const v = await getSession({ sessionId: view.id })
    setView(v)
    if (v.ended) return finish()
    const draft = v.item ? readDraft(draftKey(v.id, v.item.id)) : null
    setChoice(draft?.choice ?? '')
    setConfidence(draft?.confidence ?? null)
    setReveal(null)
    shownAt.current = Date.now()
  }

  function submitCheck() {
    if (!item || !ready || !confidence || busy || loading) return
    setAnnouncement('')
    const responseMs = Date.now() - shownAt.current
    stopSpeaking()
    void run(
      async () => {
        const answer = toAnswer(item.format, choice)
        try {
          setReveal(await answerItem({ sessionId: view.id, itemId: item.id, answer, confidence, responseMs }))
          writeDraft(draftKey(view.id, item.id), '', null)
        } catch (err) {
          if (!isAnswerConflict(err)) throw err

          try {
            await resync()
          } catch (syncErr) {
            setError({ message: errorMessage(syncErr), retry: () => void run(resync) })
          }
        }
      },
      (err) => (isRetryableCheckError(err) ? checkFailedMessage(true, 'device') : errorMessage(err)),
    )
  }

  const edit =
    <T,>(set: (value: T) => void) =>
    (value: T) => {
      setError(null)
      set(value)
    }

  function submitNext(why: string) {
    if (busy) return
    void run(async () => {
      const v = await nextItem({ sessionId: view.id, why: why || undefined })
      setView(v)
      if (v.ended) return finish()
      setChoice('')
      setConfidence(null)
      setReveal(null)
      shownAt.current = Date.now()
    })
  }

  function reportSent(why: string) {
    reportPending.current = true
    submitNext(why)
  }

  useEffect(() => {
    if (reveal || !reportPending.current) return
    reportPending.current = false
    setAnnouncement('Report sent')
  }, [reveal])

  const revealed = !view.ended && item && reveal ? { item, reveal } : null
  const answer = revealed ? toAnswer(revealed.item.format, choice) : null
  const displayProgress = view.ended ? progress : (reveal?.progress ?? progress)

  return (
    <main className="mx-auto flex min-h-dvh w-full max-w-xl flex-col px-4">
      <div inert={Boolean(revealed)} className="flex flex-1 flex-col">
        <ProgressHeader
          position={displayProgress.position}
          total={displayProgress.total}
          totalKnown={displayProgress.totalKnown}
          onEnd={leave}
          endDisabled={busy}
          readAloud={item && !reveal && !loading ? [item.stem, ...item.options.map((o) => o.text)] : null}
        />
        {!view.ended && item && !reveal ? (
          <QuestionScreen
            item={item}
            choice={choice}
            onChoice={edit(setChoice)}
            busy={busy}
            onEnd={leave}
            headingRef={questionHeading}
            loading={loading}
            confidence={confidence}
            onConfidence={edit(setConfidence)}
            canCheck={ready && !busy && !loading}
            error={error}
            onCheck={submitCheck}
          />
        ) : (
          <div className="mt-6 flex flex-1 flex-col gap-6 pb-6">
            {revealed && answer ? (
              <>
                <h1 className="text-title-2 text-ink">{revealed.item.stem}</h1>
                {revealed.item.options.length > 0 && (
                  <RevealedOptions item={revealed.item} answer={answer} reveal={revealed.reveal} />
                )}
                <ModelLabel model={revealed.item.generatedBy} />
              </>
            ) : (
              (view.ended || !item) &&
              !error && <Working label={placement ? 'Working out your level' : 'Wrapping up'} />
            )}
            {!revealed && error && <InlineError message={error.message} onRetry={error.retry} />}
            {!placement && <ModelTrace key={view.id} scope={{ scope: 'session', sessionId: view.id }} />}
          </div>
        )}
      </div>
      {revealed && answer && (
        <RevealOverlay
          reveal={revealed.reveal}
          item={revealed.item}
          answer={answer}
          hasCompany={Boolean(branding)}
          basics={view.basics === true}
          company={branding?.name ?? null}
          busy={busy}
          error={error?.message ?? null}
          onContinue={submitNext}
          onReportSent={reportSent}
        />
      )}
      <p role="status" className="sr-only">
        {announcement}
      </p>
    </main>
  )
}
