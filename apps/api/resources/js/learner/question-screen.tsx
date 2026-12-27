import type { ComponentType, Ref } from 'react'
import { ChoiceGroup } from '@/components/choice-group'
import { ClozeQuestion } from './cloze-question'
import { DiagramImage } from '@/components/question/diagram-image'
import { ErrorRow } from '@/components/question/error-row'
import { InlineError } from './inline-error'
import { MultiQuestion } from './multi-question'
import { OrderQuestion } from './order-question'
import { QuestionDock } from './question-dock'
import { ShortQuestion } from './short-question'
import { UnsupportedQuestion } from './unsupported-question'
import type { Confidence, ItemFormat, ItemView } from '@learnquiz/api'

export type QuestionProps = {
  item: ItemView
  choice: string
  onChoice: (choice: string) => void
  busy: boolean
  onEnd: () => void
}

function McqQuestion({ item, choice, onChoice }: QuestionProps) {
  return (
    <div className="flex flex-col gap-3">
      {item.image && <DiagramImage key={item.image.src} image={item.image} />}
      <ChoiceGroup
        name="answer"
        legend={item.stem}
        legendClassName="sr-only"
        options={item.options}
        value={choice}
        onChange={onChoice}
        className="flex flex-col gap-3"
      />
    </div>
  )
}

const FORMATS: Record<ItemFormat, ComponentType<QuestionProps>> = {
  mcq: McqQuestion,
  cloze: ClozeQuestion,
  short: ShortQuestion,
  multi: MultiQuestion,
  order: OrderQuestion,
}

export function QuestionScreen({
  headingRef,
  loading,
  confidence,
  onConfidence,
  canCheck,
  error,
  onCheck,
  ...props
}: QuestionProps & {
  headingRef: Ref<HTMLHeadingElement>
  loading: boolean
  confidence: Confidence | null
  onConfidence: (c: Confidence) => void
  canCheck: boolean
  error: { message: string; retry: () => void; ending?: boolean } | null
  onCheck: () => void
}) {
  const Body = FORMATS[props.item.format] ?? UnsupportedQuestion
  const answerable = Body !== UnsupportedQuestion

  const locked = loading || props.busy

  const failedCheck = error && !error.ending ? error : null
  return (
    <>
      <form
        id="play"
        className="mt-2 flex flex-1 flex-col gap-6 pb-6"
        onSubmit={(e) => {
          e.preventDefault()
          onCheck()
        }}
      >
        <h1 ref={headingRef} tabIndex={-1} className="text-title-2 text-ink">
          {props.item.stem}
        </h1>
        <fieldset disabled={locked} aria-busy={locked} className="flex min-w-0 flex-col gap-6">
          <Body {...props} busy={locked} />
        </fieldset>
      </form>
      {answerable ? (
        <QuestionDock
          confidence={confidence}
          onConfidence={onConfidence}
          locked={locked}
          canCheck={canCheck}
          error={failedCheck?.message ?? null}
          onRetry={failedCheck?.retry ?? onCheck}
          endError={error?.ending ? error : null}
        />
      ) : (
        error && (
          <div className="sticky bottom-0 -mx-4 border-t border-border bg-surface-page px-4 pt-3 pb-[max(0.75rem,env(safe-area-inset-bottom))]">
            {error.ending ? (
              <InlineError message={error.message} onRetry={error.retry} />
            ) : (
              <ErrorRow message={error.message} />
            )}
          </div>
        )
      )}
    </>
  )
}
