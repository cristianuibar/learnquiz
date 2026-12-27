import { Button } from '@/components/ui/button'
export { errorMessage } from './actions'

export function InlineError({ message, onRetry }: { message: string; onRetry: () => void }) {
  return (
    <div role="alert" className="flex flex-wrap items-center gap-3">
      <p className="text-sm font-medium text-ink">{message}</p>
      <Button variant="secondary" className="px-6" onClick={onRetry}>
        Try again
      </Button>
    </div>
  )
}
