import { ModelTrace } from './model-trace'
import { useLearner, prepareNextSession } from './actions'
import { Link, usePage } from '@inertiajs/react'
import type { SummaryView } from '@learnquiz/api'
import { useEffect, useState } from 'react'
import { ModelLabel } from '@/components/model-label'
import { CoachLine, MasteryMoved, MistakesDisclosure, RewardChips, scoreLine } from './session-summary'
import { StartButton } from './start-button'
import { Button } from '@/components/ui/button'

export default function Done() {
  const { summary: s, optIn } = useLearner<{ summary: SummaryView; optIn?: boolean }>().data
  const placed = s.kind === 'placement' && s.level !== null
  const reportSent = new URL(usePage().url, location.origin).searchParams.get('report') === 'sent'
  const [announcement, setAnnouncement] = useState('')

  useEffect(() => setAnnouncement(reportSent ? 'Report sent' : ''), [reportSent])
  useEffect(() => {
    if (placed) prepareNextSession({ sessionId: s.sessionId }).catch(() => {})
  }, [placed, s.sessionId])
  return (
    <main className="mx-auto flex min-h-dvh w-full max-w-xl flex-col gap-8 px-4 pt-8">
      <p role="status" className="sr-only">
        {announcement}
      </p>
      <div className="flex flex-col gap-4">
        <div className="flex flex-col gap-1">
          <h1 tabIndex={-1} className="text-title-1 text-ink">
            {placed ? `You're at level ${s.level} of 5` : 'Session done'}
          </h1>
          <p className="text-body-lg text-ink-muted tabular-nums">{scoreLine(s)}</p>
        </div>
        {placed && s.levelLine && <p className="text-body-lg text-ink">{s.levelLine}</p>}
        {placed && s.levelLine && <ModelLabel model={s.levelLineModel} />}
        {s.kind === 'placement' && s.endedEarly && (
          <p className="text-ink-muted">Placement stopped early: it had enough answers to place you.</p>
        )}
        {s.kind !== 'placement' && <RewardChips xp={s.xp} streak={s.streak} />}
        {s.nextLine && <CoachLine>{s.nextLine}</CoachLine>}
      </div>
      <MasteryMoved rows={s.masteryMoved} benchmark={s.benchmark} />
      <MistakesDisclosure mistakes={s.mistakes} />
      <ModelTrace key={s.sessionId} scope={{ scope: 'session', sessionId: s.sessionId }} variant="link" />

      <div className="sticky bottom-0 -mx-4 mt-auto flex flex-col gap-1 border-t border-border bg-surface-page px-4 pt-3 pb-[max(0.75rem,env(safe-area-inset-bottom))]">
        <Button asChild size="lg" className="w-full">
          <Link href={optIn ? '/opt-in' : '/today'}>Continue</Link>
        </Button>
        <StartButton topicId={s.topicId} variant="link" className="self-center">
          Another session
        </StartButton>
      </div>
    </main>
  )
}
