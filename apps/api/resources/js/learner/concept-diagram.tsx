import { generateConceptDiagram, type DiagramResult } from './actions'
import { useEffect, useState } from 'react'
import { errorMessage } from './inline-error'
import { Button } from '@/components/ui/button'

export function ConceptDiagram({ conceptId }: { conceptId: string }) {
  const [result, setResult] = useState<DiagramResult | null>(null)
  const [error, setError] = useState('')
  const [retry, setRetry] = useState(0)
  useEffect(() => {
    let active = true
    setResult(null)
    setError('')
    generateConceptDiagram({ conceptId }).then(
      (value) => {
        if (active) setResult(value)
      },
      (err: unknown) => {
        if (active) setError(errorMessage(err, 'The diagram could not be loaded.'))
      },
    )
    return () => {
      active = false
    }
  }, [conceptId, generateConceptDiagram, retry])

  if (result?.status === 'disabled') return null
  if (result?.status === 'unavailable')
    return (
      <p role="status" className="mt-4 text-sm text-muted-foreground">
        Diagrams are unavailable for now.
      </p>
    )
  return (
    <div className="mt-4">
      {result?.status === 'ready' ? (
        <img
          src={result.image.src}
          alt={result.image.alt}
          width={1024}
          height={1024}
          className="h-auto w-full rounded-md border bg-white"
          onError={() => setError('The diagram could not be loaded.')}
        />
      ) : (
        !error && (
          <p role="status" className="text-sm text-muted-foreground">
            Loading diagram…
          </p>
        )
      )}
      {error && (
        <p role="alert" className="text-sm text-wrong">
          {error}
        </p>
      )}
      {error && (
        <Button variant="secondary" className="mt-2" onClick={() => setRetry((n) => n + 1)}>
          Retry diagram
        </Button>
      )}
    </div>
  )
}
