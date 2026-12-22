import { readFileSync, readdirSync } from 'node:fs'
import { DatabaseSync } from 'node:sqlite'
import { drizzle } from 'drizzle-orm/sqlite-proxy'
import { afterAll, afterEach, beforeAll, beforeEach, expect, it, vi } from 'vitest'
import { getUnitProcedure } from './procedure'

const boundary = vi.hoisted(() => ({
  db: null as unknown,
  learnerId: 'learner' as string | null,
  env: { LLM_PROFILE: 'baseten', LLM_BASE_URL: 'https://model.test/v1', LLM_MODEL: 'muse-spark-1.3', JOB_MODELS: undefined, COMPANY_GENERATION_ENABLED: 'true' as string | undefined },
}))
vi.mock('@tanstack/react-start', () => ({
  createServerFn: () => ({ validator: () => ({ handler: (fn: unknown) => fn }) }),
  createServerOnlyFn: (fn: unknown) => fn,
}))
vi.mock('@/db', () => ({ getDb: () => boundary.db }))
vi.mock('@/server/env', () => ({ getEnv: () => boundary.env }))
vi.mock('@/server/session', () => ({
  getLearnerId: async () => boundary.learnerId,
  requireLearnerId: async () => {
    if (!boundary.learnerId) throw Object.assign(new Error('Sign in first'), { status: 401 })
    return boundary.learnerId
  },
}))

const graph = {
  nodes: [
    { id: 'n1', kind: 'step', label: 'Check stock', critical: false },
    { id: 'n2', kind: 'decision', label: 'Is stock available?', critical: false },
    { id: 'n3', kind: 'step', label: 'Pack and dispatch', critical: true },
  ],
  edges: [{ from: 'n1', to: 'n2', label: null }, { from: 'n2', to: 'n3', label: 'yes' }],
}
const fetchModel = vi.fn()
let raw: DatabaseSync
beforeAll(() => {
  raw = new DatabaseSync(':memory:')
  for (const file of readdirSync('drizzle').filter((f) => f.endsWith('.sql')).sort()) {
    raw.exec(readFileSync(`drizzle/${file}`, 'utf8').replaceAll('--> statement-breakpoint', ''))
  }
  const query = (sql: string, params: unknown[], method: string) => {
    const stmt = raw.prepare(sql)
    stmt.setReturnArrays(true)
    const args = params as (string | number | null)[]
    if (method === 'run') { stmt.run(...args); return { rows: [] } }
    return { rows: (method === 'get' ? stmt.get(...args) : stmt.all(...args)) as unknown[] }
  }
  boundary.db = drizzle(async (sql, params, method) => query(sql, params, method), async (batch) => batch.map((q) => query(q.sql, q.params, q.method)))
})
afterAll(() => raw.close())
const run = (sql: string, ...args: (string | number | null)[]) => raw.prepare(sql).run(...args)
beforeEach(() => {
  raw.exec('BEGIN')
  boundary.learnerId = 'learner'
  boundary.env.LLM_MODEL = 'muse-spark-1.3'
  boundary.env.COMPANY_GENERATION_ENABLED = 'true'
  fetchModel.mockReset().mockImplementation(async () => Response.json({ choices: [{ message: { content: JSON.stringify(graph) }, finish_reason: 'stop' }] }))
  vi.stubGlobal('fetch', fetchModel)
  run('INSERT INTO topics (id, learner_id, title, status, created_at) VALUES (?, ?, ?, ?, ?)', 'topic', 'learner', 'Northwind procedures', 'ready', 1)
  run('INSERT INTO units (id, topic_id, "order", name) VALUES (?, ?, ?, ?)', 'unit', 'topic', 0, 'Order handling')
  run('INSERT INTO sources (id, topic_id, kind, title, body_text, version, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)', 'src', 'topic', 'text', 'Dispatch SOP', 'Check stock. If available, pack and dispatch.', 3, 1)
  run('INSERT INTO concepts (id, topic_id, unit_id, "order", name, summary, source_id) VALUES (?, ?, ?, ?, ?, ?, ?)', 'c1', 'topic', 'unit', 0, 'Dispatch', 'Pack it.', 'src')
})
afterEach(() => {
  raw.exec('ROLLBACK')
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

it('generates the flowchart once with one model call and then serves the stored graph', async () => {
  const expected = { status: 'ready', graph, source: { title: 'Dispatch SOP', version: 3 } }
  expect(await getUnitProcedure({ data: { unitId: 'unit' } })).toEqual(expected)
  expect(await getUnitProcedure({ data: { unitId: 'unit' } })).toEqual(expected)
  expect(fetchModel).toHaveBeenCalledTimes(1)
  expect(raw.prepare('SELECT purpose, ok FROM model_calls').all()).toEqual([{ purpose: 'procedure', ok: 1 }])
  expect(raw.prepare('SELECT procedure_started_at AS s FROM units').get()).toEqual({ s: null })
})

it('regenerates when the source version changes', async () => {
  await getUnitProcedure({ data: { unitId: 'unit' } })
  run('UPDATE sources SET version = 4')
  expect(await getUnitProcedure({ data: { unitId: 'unit' } })).toMatchObject({ status: 'ready', source: { version: 4 } })
  expect(fetchModel).toHaveBeenCalledTimes(2)
})

it('returns null without a model call or claim when no concept has a usable source', async () => {
  run('UPDATE concepts SET source_id = NULL')
  expect(await getUnitProcedure({ data: { unitId: 'unit' } })).toBeNull()
  run('UPDATE concepts SET source_id = ?', 'src')
  run('UPDATE sources SET body_text = ?', '   ')
  expect(await getUnitProcedure({ data: { unitId: 'unit' } })).toBeNull()
  expect(fetchModel).not.toHaveBeenCalled()
  expect(raw.prepare('SELECT procedure_started_at AS s FROM units').get()).toEqual({ s: null })
})

it('serves only current flowcharts without claiming generation when no procedure model is available', async () => {
  boundary.env.LLM_MODEL = ''
  const changes = raw.prepare('SELECT total_changes() AS count')
  const before = changes.get()
  expect(await getUnitProcedure({ data: { unitId: 'unit' } })).toBeNull()
  expect(changes.get()).toEqual(before)

  run('UPDATE units SET procedure_json = ?', JSON.stringify({ sources: 'src@3', graph }))
  expect(await getUnitProcedure({ data: { unitId: 'unit' } })).toMatchObject({ status: 'ready', graph })
  run('UPDATE sources SET version = 4')
  expect(await getUnitProcedure({ data: { unitId: 'unit' } })).toBeNull()
  expect(fetchModel).not.toHaveBeenCalled()
})

it('refuses a learner without access', async () => {
  boundary.learnerId = 'other'
  await expect(getUnitProcedure({ data: { unitId: 'unit' } })).rejects.toMatchObject({ status: 404 })
  expect(fetchModel).not.toHaveBeenCalled()
})

it.each([401, 429, 503])('explains a procedure generation failure (%s), retains its source and technical log, and allows retry', async (status) => {
  fetchModel.mockResolvedValueOnce(new Response('Provider unavailable', { status }))
  await expect(getUnitProcedure({ data: { unitId: 'unit' } })).rejects.toMatchObject({
    status: 503,
    message: 'The procedure could not be prepared. Try again in a few minutes.',
  })
  expect(raw.prepare('SELECT body_text FROM sources').all())
    .toEqual([{ body_text: 'Check stock. If available, pack and dispatch.' }])
  expect(raw.prepare('SELECT ok, error FROM model_calls').all())
    .toEqual([{ ok: 0, error: `HTTP ${status}: Provider unavailable` }])
  expect(raw.prepare('SELECT procedure_started_at AS s FROM units').get()).toEqual({ s: null })
  expect(await getUnitProcedure({ data: { unitId: 'unit' } })).toMatchObject({ status: 'ready' })
})

it('keeps the claim while a slow model call is still retrying, then stores its graph', async () => {
  let reply!: (r: Response) => void
  fetchModel.mockImplementationOnce(() => new Promise<Response>((resolve) => { reply = resolve }))
  const start = Date.now()
  const clock = vi.spyOn(Date, 'now').mockReturnValue(start)
  const first = getUnitProcedure({ data: { unitId: 'unit' } })
  await vi.waitFor(() => expect(fetchModel).toHaveBeenCalledTimes(1))
  clock.mockReturnValue(start + 221_000)
  expect(await getUnitProcedure({ data: { unitId: 'unit' } })).toEqual({ status: 'pending' })
  expect(fetchModel).toHaveBeenCalledTimes(1)
  reply(Response.json({ choices: [{ message: { content: JSON.stringify(graph) }, finish_reason: 'stop' }] }))
  expect(await first).toMatchObject({ status: 'ready', graph })
  expect(raw.prepare('SELECT procedure_json IS NOT NULL AS stored, procedure_started_at AS s FROM units').get()).toEqual({ stored: 1, s: null })
})

it('takes over a claim left by a crashed request after ten minutes', async () => {
  run('UPDATE units SET procedure_started_at = ?', Date.now() - 10 * 60 * 1000 - 1)
  expect(await getUnitProcedure({ data: { unitId: 'unit' } })).toMatchObject({ status: 'ready' })
  expect(fetchModel).toHaveBeenCalledTimes(1)
})

it('returns 429 for a company topic over the company cap, with no model call', async () => {
  run('INSERT INTO organization (id, name, slug, created_at) VALUES (?, ?, ?, ?)', 'org', 'Northwind', 'northwind', 1)
  run('UPDATE topics SET org_id = ?', 'org')
  const log = raw.prepare('INSERT INTO model_calls (id, topic_id, purpose, model, latency_ms, ok, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)')
  for (let i = 0; i < 400; i++) log.run(`call-${i}`, 'topic', 'items', 'muse-spark-1.3', 1, 1, Date.now())
  await expect(getUnitProcedure({ data: { unitId: 'unit' } })).rejects.toMatchObject({ status: 429 })
  expect(fetchModel).not.toHaveBeenCalled()
})

it('serves a stored company flowchart and builds none while company generation is paused', async () => {
  run('INSERT INTO organization (id, name, slug, created_at) VALUES (?, ?, ?, ?)', 'org', 'Northwind', 'northwind', 1)
  run('UPDATE topics SET org_id = ?', 'org')
  const stored = await getUnitProcedure({ data: { unitId: 'unit' } })
  expect(stored).toMatchObject({ status: 'ready', source: { version: 3 } })
  boundary.env.COMPANY_GENERATION_ENABLED = undefined
  expect(await getUnitProcedure({ data: { unitId: 'unit' } })).toEqual(stored)
  run('UPDATE sources SET version = 4')
  expect(await getUnitProcedure({ data: { unitId: 'unit' } })).toBeNull()
  expect(fetchModel).toHaveBeenCalledTimes(1)
  expect(raw.prepare('SELECT procedure_started_at FROM units').get()).toEqual({ procedure_started_at: null })
})

it('builds no flowchart for a legacy role topic without a company while company generation is paused', async () => {
  run('INSERT INTO organization (id, name, slug, created_at) VALUES (?, ?, ?, ?)', 'org', 'Northwind', 'northwind', 1)
  run('INSERT INTO job_roles (id, org_id, name, created_at) VALUES (?, ?, ?, ?)', 'role', 'org', 'Dispatcher', 1)
  run('UPDATE topics SET job_role_id = ?, org_id = NULL', 'role')
  boundary.env.COMPANY_GENERATION_ENABLED = undefined
  expect(await getUnitProcedure({ data: { unitId: 'unit' } })).toBeNull()
  expect(fetchModel).not.toHaveBeenCalled()
})

it('sends the whole of a long role document, so steps past 20,000 characters reach the model', async () => {
  const steps = 'Lock out the press before clearing a jam.'
  run('UPDATE sources SET body_text = ?', `${'Company history. '.repeat(2_000)}${steps} ${'Appendix. '.repeat(2_000)}`)
  await getUnitProcedure({ data: { unitId: 'unit' } })
  const body = JSON.parse(fetchModel.mock.calls[0]![1].body as string) as { messages: { content: string }[] }
  expect(body.messages[1]!.content).toContain(steps)
})

it('builds from every document the unit cites and rebuilds when any of them is replaced', async () => {
  run('INSERT INTO sources (id, topic_id, kind, title, body_text, version, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)', 'lockout', 'topic', 'text', 'Lockout policy', 'Lock out the press before cleaning.', 1, 1)
  run('INSERT INTO concepts (id, topic_id, unit_id, "order", name, summary, source_id) VALUES (?, ?, ?, ?, ?, ?, ?)', 'c2', 'topic', 'unit', 1, 'Lockout', 'Lock it out.', 'lockout')
  expect(await getUnitProcedure({ data: { unitId: 'unit' } })).toMatchObject({ status: 'ready', source: { title: 'Dispatch SOP', version: 3 } })
  const prompt = (JSON.parse(fetchModel.mock.calls[0]![1].body as string) as { messages: { content: string }[] }).messages[1]!.content
  expect(prompt).toContain('Check stock. If available, pack and dispatch.')
  expect(prompt).toContain('Lock out the press before cleaning.')
  await getUnitProcedure({ data: { unitId: 'unit' } })
  expect(fetchModel).toHaveBeenCalledTimes(1)
  run('UPDATE sources SET version = 2 WHERE id = ?', 'lockout')
  await getUnitProcedure({ data: { unitId: 'unit' } })
  expect(fetchModel).toHaveBeenCalledTimes(2)
})

it('does not store or return the graph when the document is replaced during the model call, and rebuilds next time', async () => {
  fetchModel.mockImplementationOnce(async () => {
    run('INSERT INTO sources (id, topic_id, kind, title, body_text, version, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)', 'src-v4', 'topic', 'text', 'Dispatch SOP', 'Check stock. Weigh the parcel, then dispatch.', 4, 2)
    run('UPDATE sources SET retired_at = 2 WHERE id = ?', 'src')
    run('UPDATE concepts SET source_id = ?', 'src-v4')
    return Response.json({ choices: [{ message: { content: JSON.stringify(graph) }, finish_reason: 'stop' }] })
  })
  expect(await getUnitProcedure({ data: { unitId: 'unit' } })).toEqual({ status: 'pending' })
  expect(raw.prepare('SELECT procedure_json AS j, procedure_started_at AS s FROM units').get()).toEqual({ j: null, s: null })
  expect(await getUnitProcedure({ data: { unitId: 'unit' } })).toMatchObject({ status: 'ready', source: { version: 4 } })
  const prompt = (JSON.parse(fetchModel.mock.calls[1]![1].body as string) as { messages: { content: string }[] }).messages[1]!.content
  expect(prompt).toContain('Weigh the parcel')
})
