import { useState } from 'react'
import { post } from './actions'
import { InlineError, errorMessage } from './inline-error'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from '@/components/ui/dialog'

type Scope = { scope: 'session'; sessionId: string } | { scope: 'topic'; topicId: string }
type Trace = {
  totalCostUsd: number
  planning: { planner: string; steps: { reason: string }[] } | null
  calls: {
    id: string
    purpose: string
    model: string
    ok: boolean
    latencyMs: number
    promptTokens: number
    completionTokens: number
    reasoningTokens: number
    costUsd: number | null
  }[]
}
const usd = (cost: number | null) =>
  cost === null
    ? 'Unknown'
    : cost.toLocaleString('en-US', {
        style: 'currency',
        currency: 'USD',
        minimumFractionDigits: 2,
        maximumFractionDigits: 8,
      })

export function ModelTrace({ scope, variant = 'secondary' }: { scope: Scope; variant?: 'secondary' | 'link' }) {
  const [trace, setTrace] = useState<Trace | null>(null)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)

  async function refresh() {
    setBusy(true)
    setError('')
    setTrace(null)
    try {
      setTrace(await post<Trace>('trace', scope))
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Dialog
      onOpenChange={(open) => {
        if (open) void refresh()
      }}
    >
      <DialogTrigger asChild>
        <Button variant={variant} className={variant === 'link' ? 'self-start' : 'mt-4 px-6'}>
          Show model trace
        </Button>
      </DialogTrigger>
      <DialogContent className="top-0 right-0 left-auto flex h-dvh max-w-full translate-x-0 translate-y-0 flex-col gap-6 overflow-y-auto rounded-none max-md:top-0 max-md:h-dvh max-md:max-h-none max-md:rounded-none md:max-w-xl">
        <DialogHeader className="pr-10 text-left">
          <DialogTitle>Model trace</DialogTitle>
          <DialogDescription>
            {scope.scope === 'session'
              ? 'Every model call made for this session, including question generation and retries.'
              : 'Calls used to generate this topic and its questions, including retries.'}
          </DialogDescription>
        </DialogHeader>
        {busy && <p role="status">Loading model calls…</p>}
        {error && <InlineError message={error} onRetry={() => void refresh()} />}
        {trace && (
          <>
            <p className="text-lg font-semibold tabular-nums">
              {scope.scope === 'session' ? 'Session total' : 'Generation total'}: {usd(trace.totalCostUsd)}
            </p>
            <p className="text-sm text-ink-muted">
              USD costs are the logged estimates. Totals include priced calls only. Output tokens include reasoning
              tokens.
            </p>
            {trace.planning && (
              <section aria-label="Session plan">
                <h2 className="font-semibold">{trace.planning.planner}</h2>
                <ol className="mt-3 list-decimal space-y-2 pl-5 text-sm">
                  {trace.planning.steps.map((step, i) => (
                    <li key={i}>{step.reason}</li>
                  ))}
                </ol>
              </section>
            )}
            {trace.calls.length === 0 ? (
              <p>No model calls recorded for this {scope.scope}.</p>
            ) : (
              <ol className="flex flex-col gap-4">
                {trace.calls.map((call) => (
                  <li key={call.id} className="rounded-lg border p-4">
                    <div className="flex flex-wrap justify-between gap-2 font-medium">
                      <span>{call.purpose.replaceAll('_', ' ')}</span>
                      <span>{call.ok ? 'Succeeded' : 'Failed'}</span>
                    </div>
                    <p className="mt-1 break-words text-sm text-ink-muted">{call.model}</p>
                    <dl className="mt-3 grid grid-cols-2 gap-x-4 gap-y-1 text-sm tabular-nums">
                      <dt>Latency</dt>
                      <dd className="text-right">{call.latencyMs.toLocaleString()} ms</dd>
                      <dt>Input tokens</dt>
                      <dd className="text-right">{call.promptTokens.toLocaleString()}</dd>
                      <dt>Output tokens</dt>
                      <dd className="text-right">{call.completionTokens.toLocaleString()}</dd>
                      <dt>Reasoning tokens</dt>
                      <dd className="text-right">{call.reasoningTokens.toLocaleString()}</dd>
                      <dt>Cost (USD)</dt>
                      <dd className="text-right">{usd(call.costUsd)}</dd>
                    </dl>
                  </li>
                ))}
              </ol>
            )}
          </>
        )}
      </DialogContent>
    </Dialog>
  )
}
