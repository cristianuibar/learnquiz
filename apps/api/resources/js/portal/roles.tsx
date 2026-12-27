import { Link } from '@inertiajs/react'
import { Action, date, id, write, useRefresh, type Named, type Scope } from './shared'
type Role = Named & { benchmark: number; onboardingDays: number; topicStatus: string }
type Summary = Role & {
  people?: number
  documents?: number
  peopleCount?: number
  documentCount?: number
  preparing: boolean
  conceptsReady: number
  conceptsTotal: number
  failedDocuments: number
  failedConcepts: number
}
export type RoleList = { roles: Summary[]; questionsPaused?: boolean }
type Document = {
  id: string
  title: string
  status: string
  version: number
  error: string | null
  pageCount: number | null
  chars: number
  uploaderName: string | null
  createdAt: number
}
type Concept = Named & {
  summary: string
  critical: boolean
  genStatus: string
  genError: string | null
  questionCount: number
}
export type RoleData = {
  role: Role & { people: number; liveQuestions: number; criticalQuestions: number }
  generationPaused: boolean
  questionsPaused: boolean
  documents: Document[]
  units: (Named & { summary: string; concepts: Concept[] })[]
}

function RoleForm({ api, base, role }: { api: string; base: string; role?: Role }) {
  return (
    <details className="card">
      <summary>{role ? 'Edit role' : 'Add role'}</summary>
      <Action
        label={role ? 'Save role' : 'Create role'}
        run={async (f) => {
          const result = await write<{ id: string }>(
            api + '/roles' + (role ? '/' + id(role.id) : ''),
            role ? 'PUT' : 'POST',
            {
              name: f.get('name'),
              benchmark: Number(f.get('benchmark')),
              onboardingDays: Number(f.get('onboardingDays')),
            },
          )
          return base + '/roles/' + id(result.id)
        }}
      >
        <div className="filters">
          <label>
            Role name
            <input name="name" required minLength={2} maxLength={80} defaultValue={role?.name} />
          </label>
          <label>
            Proficiency benchmark (%)
            <input
              type="number"
              name="benchmark"
              min={50}
              max={100}
              required
              defaultValue={Math.round((role?.benchmark ?? 0.85) * 100)}
            />
          </label>
          <label>
            Onboarding days
            <input
              name="onboardingDays"
              type="number"
              required
              min={1}
              max={365}
              defaultValue={role?.onboardingDays ?? 30}
            />
          </label>
        </div>
      </Action>
    </details>
  )
}

export function Roles({ content, base, api, shell }: Scope & { content: RoleList }) {
  useRefresh(content.roles.some((r) => r.preparing))
  return (
    <main className="stack">
      <h1>Job roles</h1>
      {!shell.readOnly && <RoleForm api={api} base={base} />}
      {content.questionsPaused && <p role="status">Question generation is paused.</p>}
      <div className="grid-cards">
        {content.roles.map((r) => (
          <article key={r.id} className="card">
            <h2>
              <Link href={base + '/roles/' + id(r.id)}>{r.name}</Link>
            </h2>
            <p>
              {r.peopleCount} people · {r.documentCount} documents · {Math.round(r.benchmark * 100)}% in{' '}
              {r.onboardingDays} days
            </p>
            <p>
              {r.topicStatus} · {r.conceptsReady} of {r.conceptsTotal} concepts ready
            </p>
            {!!(r.failedConcepts || r.failedDocuments) && (
              <p role="alert">
                {r.failedConcepts} concepts and {r.failedDocuments} documents failed.
              </p>
            )}
            <Link href={base + '/questions?role=' + id(r.id)}>Review questions</Link>
          </article>
        ))}
      </div>
    </main>
  )
}

function Upload({ path, replaces }: { path: string; replaces?: Document }) {
  return (
    <details>
      <summary>{replaces ? 'Replace document' : 'Add document'}</summary>
      <Action
        label={replaces ? 'Replace' : 'Upload'}
        confirm={replaces ? 'Replace ' + replaces.title + ' and retire questions from this version?' : undefined}
        run={async (f) => {
          if (replaces) f.set('replacesId', replaces.id)
          if (!(f.get('file') as File)?.size) f.delete('file')
          await write(path, 'POST', f)
        }}
      >
        <label>
          Title
          <input name="title" maxLength={200} defaultValue={replaces?.title} />
        </label>
        <label>
          PDF (up to 10 MB)
          <input type="file" name="file" accept="application/pdf" />
        </label>
        <label>
          Or paste text
          <textarea name="text" maxLength={60000} />
        </label>
      </Action>
    </details>
  )
}

export function RoleDetail({ content, api, base, shell }: Scope & { content: RoleData }) {
  const { role, documents, units, questionsPaused, generationPaused } = content
  const path = api + '/roles/' + id(role.id)
  const upload = '/api/org/' + id(shell.orgId) + '/roles/' + id(role.id) + '/documents'
  useRefresh(
    !generationPaused &&
      (role.topicStatus === 'generating' ||
        (!questionsPaused &&
          units.some((u) => u.concepts.some((c) => ['pending', 'generating'].includes(c.genStatus))))),
  )
  return (
    <main className="stack">
      <Link href={base + '/roles'}>All roles</Link>
      <h1>{role.name}</h1>
      <p>
        {role.people} people · {Math.round(role.benchmark * 100)}% benchmark in {role.onboardingDays} days ·{' '}
        {role.liveQuestions} questions ({role.criticalQuestions} critical)
      </p>
      {!shell.readOnly && <RoleForm api={api} base={base} role={role} />}
      <h2>Documents</h2>
      {!shell.readOnly && (
        <section className="card">
          <Upload path={upload} />
        </section>
      )}
      {!documents.length && <p>No documents yet.</p>}
      {documents.map((d) => {
        const doc = path + '/documents/' + id(d.id)
        return (
          <section key={d.id} className="card">
            <div className="row">
              <h3>
                {d.title} v{d.version}
              </h3>
              <span>{d.status}</span>
            </div>
            <p>
              {d.uploaderName} · {date(d.createdAt)} · {d.pageCount ? d.pageCount + ' pages · ' : ''}
              {d.chars.toLocaleString()} characters
            </p>
            {d.error && <p role="alert">{d.error}</p>}
            {!shell.readOnly && (
              <>
                <Upload path={upload} replaces={d} />
                {d.status === 'failed' ? (
                  <Action
                    label="Remove document"
                    danger
                    confirm={'Remove ' + d.title + '?'}
                    run={async () => {
                      await write(doc, 'DELETE')
                    }}
                  />
                ) : (
                  <Action
                    label="Retire document"
                    danger
                    run={async () => {
                      const preview = await write<{
                        questions: number
                        orphaned: number
                        alsoIn: { concept: string; document: string }[]
                      }>(doc + '/preview')
                      if (
                        !window.confirm(
                          'Retire ' +
                            d.title +
                            '? ' +
                            preview.questions +
                            ' questions will retire. ' +
                            preview.orphaned +
                            ' concepts have no other source.\n' +
                            preview.alsoIn.map((s) => s.concept + ' → ' + s.document).join('\n'),
                        )
                      )
                        return false
                      await write(doc + '/retire')
                    }}
                  />
                )}
              </>
            )}
          </section>
        )
      })}
      <div className="row">
        <h2>Curriculum · {role.topicStatus}</h2>
        <Link href={base + '/questions?role=' + id(role.id)}>Review questions</Link>
      </div>
      {generationPaused ? (
        <p role="status">Training generation is paused.</p>
      ) : (
        !shell.readOnly &&
        ['draft', 'failed'].includes(role.topicStatus) && (
          <Action
            label="Build curriculum"
            run={async () => {
              await write(path + '/curriculum')
            }}
          />
        )
      )}
      {questionsPaused && !generationPaused && <p>Question generation is paused.</p>}
      {units.map((u) => (
        <section className="card" key={u.id}>
          <h2>{u.name}</h2>
          <p>{u.summary}</p>
          {u.concepts.map((c) => (
            <article key={c.id} className="stack border-t pt-4">
              <h3>
                {c.name}
                {c.critical ? ' · Critical' : ''}
              </h3>
              <p>{c.summary}</p>
              <p className="muted">
                {c.genStatus} · {c.questionCount} questions {c.genError}
              </p>
              {!shell.readOnly && !questionsPaused && c.genStatus === 'failed' && (
                <Action
                  label="Retry generation"
                  run={async () => {
                    await write(path + '/concepts/' + id(c.id) + '/retry')
                  }}
                />
              )}
              {!shell.readOnly && (
                <details>
                  <summary>Edit concept</summary>
                  <Action
                    label="Save concept"
                    run={async (f) => {
                      await write(path + '/concepts/' + id(c.id), 'PATCH', {
                        name: f.get('name'),
                        summary: f.get('summary'),
                        critical: f.has('critical'),
                      })
                    }}
                  >
                    <label>
                      Name
                      <input name="name" required maxLength={80} defaultValue={c.name} />
                    </label>
                    <label>
                      Summary
                      <textarea name="summary" required maxLength={400} defaultValue={c.summary} />
                    </label>
                    <label>
                      <input type="checkbox" name="critical" defaultChecked={c.critical} />
                      Critical
                    </label>
                  </Action>
                </details>
              )}
            </article>
          ))}
        </section>
      ))}
    </main>
  )
}
