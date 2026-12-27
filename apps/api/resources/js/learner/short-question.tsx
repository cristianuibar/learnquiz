import { Textarea } from '@/components/ui/textarea'
import type { QuestionProps } from './question-screen'

export function ShortQuestion({ choice, onChoice, busy }: QuestionProps) {
  return (
    <Textarea
      aria-label="Your answer"
      placeholder="Type your answer"
      value={choice}
      maxLength={1000}
      disabled={busy}
      onChange={(event) => onChoice(event.target.value)}
    />
  )
}
