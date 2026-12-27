import { ModelTrace } from './model-trace'
import { useLearner } from './actions'
import type { TopicPath } from '@learnquiz/api'
import { useEffect } from 'react'
import { PathHeader } from '@/components/path/path-header'
import { UnitRow } from './unit-row'

export default function Path() {
  const { topic, units, preparing, company, benchmark, onboarding, mastery, nextUnitId } = useLearner<{
    path: TopicPath
  }>().data.path
  const hash = location.hash.slice(1)

  useEffect(() => {
    if (!hash.startsWith('unit-')) return
    const id = setTimeout(() => document.getElementById(hash)?.focus())
    return () => clearTimeout(id)
  }, [hash])
  return (
    <main className="mx-auto flex w-full max-w-2xl flex-col gap-6 px-4 pt-6 pb-6">
      <PathHeader title={topic.title} mastery={mastery} benchmark={benchmark} onboarding={onboarding} />
      {preparing ? (
        <p role="status" className="rounded-md bg-surface-sunken p-4 text-ink-muted">
          {company ? `Your training at ${company} is being prepared` : 'Your training is being prepared'}
        </p>
      ) : (
        <ol className="flex flex-col gap-2">
          {units.map((unit, index) => (
            <UnitRow
              key={unit.id}
              topicId={topic.id}
              unit={unit}
              index={index}
              isNext={unit.id === nextUnitId}
              benchmark={benchmark}
            />
          ))}
        </ol>
      )}

      <ModelTrace key={topic.id} scope={{ scope: 'topic', topicId: topic.id }} variant="link" />
    </main>
  )
}
