import { Link, router } from '@inertiajs/react'
import { useState } from 'react'
import type { ItemPayload } from '@/lib/llm/schemas'
import { QuestionEditor } from './question-editor'
import { Action, id, date, write, type Named, type Scope } from './shared'

type Source = { title: string; version: number }
type Flag = {
  id: string
  reporterId: string
  reporterName: string
  createdAt: number
  label: string
  note: string | null
  attempt: null | { answer: string; confidence: string }
}
export type Question = {
  id: string
  flags: Flag[]
  sourceId: string | null
  source: Source | null
  status: string
  payload: ItemPayload
  reviewedAt: number | null
  reviewerName: string | null
  check: { reasons: string[] } | null
}
export type Review = {
  role: Named | null
  roles: Named[]
  sources: (Source & { id: string })[]
  units: (Named & { concepts: (Named & { critical: boolean; questions: Question[] })[] })[]
  unreviewed: number
}

function Item({
  q,
  base,
  api,
  shell,
  sources,
  open,
}: Scope & { q: Question; sources: Review['sources']; open: boolean }) {
  const [editing, setEditing] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const path = api + '/questions/' + id(q.id) + '/review'
  const p = q.payload
  return (
    <details className="card" open={open}>
      <summary>
        {p.stem} · {q.status}
        {q.flags.length ? ' · Flagged' : ''}
        {q.reviewedAt ? ' · Approved' : ''}
      </summary>
      {editing ? (
        <QuestionEditor
          question={q}
          sources={sources}
          busy={busy}
          error={error}
          onCancel={() => setEditing(false)}
          onSave={async (payload, sourceId) => {
            setBusy(true)
            setError('')
            try {
              await write(path, 'POST', { action: 'edit', payload, sourceId })
              setEditing(false)
              router.reload()
            } catch (e) {
              setError(e instanceof Error ? e.message : 'Save failed.')
            } finally {
              setBusy(false)
            }
          }}
        />
      ) : (
        <div className="stack">
          <p className="muted">
            {p.format} · Difficulty {p.difficulty}
            {q.reviewedAt ? ' · ' + q.reviewerName + ' · ' + date(q.reviewedAt) : ''}
          </p>
          {'image' in p && p.image != null && (
            <img className="max-w-sm" alt="Question illustration" src={'/media/items/' + id(q.id)} />
          )}
          {p.options.map((o) => (
            <div key={o.id}>
              <strong>
                {o.id}. {o.text} {o.is_correct ? '✓ Correct' : ''}
              </strong>
              <p>{o.feedback}</p>
            </div>
          ))}
          {!!p.accepted_answers.length && <p>Accepted answers · {p.accepted_answers.join(', ')}</p>}
          {p.model_answer && <p>{p.model_answer}</p>}
          <p>{p.explanation}</p>
          {p.source_quote && (
            <blockquote>
              “{p.source_quote}”{' '}
              {q.source && (
                <cite>
                  {q.source.title} v{q.source.version}
                </cite>
              )}
            </blockquote>
          )}
          {!!q.check?.reasons.length && <p>{q.check.reasons.join(', ')}</p>}
          {q.flags.map((f) => (
            <div className="card" key={f.id}>
              <Link href={base + '/people/' + id(f.reporterId)}>
                {f.reporterName} · {date(f.createdAt)}
              </Link>
              <p>
                {f.label} {f.note}
              </p>
              {f.attempt && (
                <p>
                  {f.attempt.answer} · {f.attempt.confidence}
                </p>
              )}
            </div>
          ))}
          {!shell.readOnly && q.status !== 'retired' && (
            <div className="actions">
              <Action
                label="Approve"
                run={async () => {
                  await write(path, 'POST', { action: 'approve' })
                }}
              />
              <button onClick={() => setEditing(true)}>Edit question</button>
              <Action
                label="Retire"
                danger
                confirm="Retire this question from training?"
                run={async () => {
                  await write(path, 'POST', { action: 'retire' })
                }}
              />
            </div>
          )}
        </div>
      )}
    </details>
  )
}

export function Questions({ content, ...scope }: Scope & { content: Review }) {
  const search = new URLSearchParams(location.search)
  const status = search.get('status')
  const query = search.get('q')?.toLowerCase() ?? ''
  const selected = search.get('item')
  const rows = content.units.flatMap((u) =>
    u.concepts.flatMap((c) =>
      c.questions.flatMap((q) => {
        const flagged = q.flags.length > 0 || q.status === 'reported'
        if (selected && q.id !== selected) return []
        if (search.has('unreviewed') && (q.reviewedAt || q.status !== 'active' || flagged)) return []
        if (search.has('flagged') && !flagged) return []
        if (search.has('critical') && !c.critical) return []
        if (status && (status === 'live' ? !['active', 'reported'].includes(q.status) : status !== q.status)) return []
        if (!(q.payload.stem + ' ' + c.name + ' ' + u.name).toLowerCase().includes(query)) return []
        return (
          <article className="stack" key={q.id}>
            <p className="muted">
              {u.name} · {c.name}
              {c.critical ? ' · Critical' : ''}
            </p>
            <Item {...scope} q={q} sources={content.sources} open={!!selected} />
          </article>
        )
      }),
    ),
  )
  return (
    <main className="stack">
      <h1>Questions</h1>
      <form className="card">
        <div className="filters">
          <label>
            Role
            <select name="role" defaultValue={content.role?.id}>
              {content.roles.map((r) => (
                <option key={r.id} value={r.id}>
                  {r.name}
                </option>
              ))}
            </select>
          </label>
          <label>
            Search questions
            <input type="search" name="q" defaultValue={search.get('q') ?? ''} />
          </label>
          <label>
            Status
            <select name="status" defaultValue={status ?? ''}>
              <option value="">All statuses</option>
              <option value="live">Live</option>
              <option value="retired">Retired</option>
              <option value="rejected">Rejected</option>
            </select>
          </label>
        </div>
        <div className="actions">
          {['unreviewed', 'flagged', 'critical'].map((k) => (
            <label key={k}>
              <input type="checkbox" name={k} value="1" defaultChecked={search.has(k)} />
              {k}
            </label>
          ))}
          <button>Filter</button>
          <Link href={scope.base + '/questions' + (content.role ? '?role=' + id(content.role.id) : '')}>
            Clear filters
          </Link>
        </div>
      </form>
      <p role="status">
        {rows.length} questions shown · {content.unreviewed} unreviewed
      </p>
      {rows}
    </main>
  )
}
