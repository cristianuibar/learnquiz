// @vitest-environment happy-dom
import { act } from 'react'
import { createRoot } from 'react-dom/client'
import { createMemoryHistory, createRootRoute, createRoute, createRouter, Outlet, RouterProvider, useParams } from '@tanstack/react-router'
import { PortalProvider } from '@/components/portal/portal-context'
import { afterEach, expect, it, vi } from 'vitest'
import { Route as roleDetailRoute } from '@/routes/org.$slug.roles_.$roleId'
import { previewRetireRoleDocument, removeRoleDocument, retireRoleDocument, uploadRoleDocument } from '@/server/role-documents'
import { retryConceptGeneration } from '@/server/curriculum'
import { updateRole } from '@/server/org'
import { getRoleDetail, updateRoleConcept } from '@/server/role-detail'

vi.mock('@/server/role-detail', () => ({ getRoleDetail: vi.fn(), updateRoleConcept: vi.fn() }))
vi.mock('@/server/curriculum', () => ({ generateRoleCurriculum: vi.fn(), retryConceptGeneration: vi.fn() }))
vi.mock('@/server/role-documents', () => ({ uploadRoleDocument: vi.fn(), retireRoleDocument: vi.fn(), previewRetireRoleDocument: vi.fn(), removeRoleDocument: vi.fn() }))
vi.mock('@/server/org', () => ({ updateRole: vi.fn(), createRole: vi.fn() }))
vi.mock('@tanstack/react-start', () => ({ useServerFn: (fn: unknown) => fn }))

// The portal layout provides the link context; screens are rendered under it here.
function PortalRoot() {
  const { slug } = useParams({ strict: false })
  return <PortalProvider slug={slug ?? ''} base="org" readOnly={false}><Outlet /></PortalProvider>
}

type Doc = { id: string; title: string; kind: string; version: number; createdAt: number; status: string; error: string | null; sizeBytes: number | null; pageCount: number | null; chars: number; uploaderName: string | null }
const pdf: Doc = { id: 'd1', title: 'Till handbook', kind: 'pdf', version: 2, createdAt: Date.UTC(2026, 9, 28), status: 'ready', error: null, sizeBytes: 1000, pageCount: 18, chars: 9000, uploaderName: 'Dana Whitaker' }
const pasted: Doc = { ...pdf, id: 'd2', title: 'Closing notes', kind: 'text', version: 1, createdAt: Date.UTC(2026, 10, 2), pageCount: null, chars: 6240 }
const concept = (id: string, name: string, genStatus: string, over: Record<string, unknown> = {}) => ({ id, name, summary: `About ${name}`, critical: false, genStatus, genError: null, questionCount: genStatus === 'ready' ? 4 : 0, ...over })
const concepts = [concept('c1', 'Cash float', 'ready'), concept('c2', 'Card reader', 'generating')]

function makeDetail(over: { status?: string; documents?: Doc[]; units?: unknown[]; readOnly?: boolean; generationPaused?: boolean; questionsPaused?: boolean } = {}) {
  return {
    org: { slug: 'x', name: 'Acme' },
    readOnly: over.readOnly ?? false,
    generationPaused: over.generationPaused ?? false,
    questionsPaused: over.questionsPaused ?? over.generationPaused ?? false,
    role: { id: 'r1', name: 'Cashier', benchmark: 0.85, onboardingDays: 30, topicId: 't1', topicStatus: over.status ?? 'draft', people: 3, liveQuestions: 12, criticalQuestions: 5 },
    documents: over.documents ?? [],
    units: over.units ?? [],
  }
}

async function renderDetail(detail: ReturnType<typeof makeDetail>) {
  vi.mocked(getRoleDetail).mockResolvedValue(detail as never)
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true })
  const rootRoute = createRootRoute({ component: PortalRoot })
  const page = createRoute({ getParentRoute: () => rootRoute, path: '/org/$slug/roles/$roleId', loader: roleDetailRoute.options.loader as (ctx: { params: { slug: string; roleId: string } }) => ReturnType<typeof getRoleDetail>, component: roleDetailRoute.options.component })
  const router = createRouter({ routeTree: rootRoute.addChildren([page]), history: createMemoryHistory({ initialEntries: ['/org/x/roles/r1'] }) })
  const container = document.createElement('div')
  document.body.appendChild(container)
  const root = createRoot(container)
  await act(async () => { await router.load(); root.render(<RouterProvider router={router} />) })
  const button = (name: string) => [...container.querySelectorAll('button')].find((b) => b.textContent === name || b.getAttribute('aria-label') === name)
  const status = () => container.querySelector('[role="status"]')!.textContent
  const cleanup = async () => {
    await act(async () => root.unmount())
    container.remove()
  }
  return { container, button, cleanup, router, status }
}

let cleanups: Array<() => Promise<void>> = []
async function mount(detail: ReturnType<typeof makeDetail>) {
  const view = await renderDetail(detail)
  cleanups.push(view.cleanup)
  return view
}
afterEach(async () => {
  for (const c of cleanups) await c()
  cleanups = []
  vi.unstubAllGlobals()
  vi.clearAllMocks()
  delete (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT
})

const nameOf = (el: Element, root: Element) => el.getAttribute('aria-labelledby')!.split(' ').map((id) => root.querySelector(`[id="${id}"]`)!.textContent).join(' ')
const unit = (list: unknown[]) => [{ id: 'u1', name: 'Opening', summary: 'Start of day', concepts: list }]

it('shows a role with its documents and concepts', async () => {
  const { container } = await mount(makeDetail({ status: 'generating', documents: [pdf], units: unit(concepts) }))
  expect(container.textContent).toContain('v2')
  expect(container.textContent).toContain('Cash float')
  expect(container.textContent).toContain('Card reader')
  expect(container.textContent).toContain('1 of 2 concepts ready')
  expect(container.textContent).toContain('Benchmark 85% · Onboarding 30 days · 3 people')
  expect(getRoleDetail).toHaveBeenCalledWith({ data: { slug: 'x', roleId: 'r1' } })
})

it('saves the Critical switch, named by its column header and concept', async () => {
  vi.mocked(updateRoleConcept).mockResolvedValue({ ok: true })
  const { container } = await mount(makeDetail({ status: 'ready', documents: [pdf], units: unit([concept('c1', 'Cash float', 'ready')]) }))
  const sw = container.querySelector('[role="switch"]')!
  expect(nameOf(sw, container)).toBe('Critical Cash float')
  const before = vi.mocked(getRoleDetail).mock.calls.length
  await act(async () => { (sw as HTMLElement).click() })
  expect(updateRoleConcept).toHaveBeenCalledWith({ data: { slug: 'x', conceptId: 'c1', critical: true } })
  await vi.waitFor(() => expect(vi.mocked(getRoleDetail).mock.calls.length).toBeGreaterThan(before))
})

it('keeps the last Critical choice when the switch is toggled on then off before the first save lands', async () => {
  // The server commits each write when its request finishes; the first request is the slow one.
  let persisted = false
  const finish: Array<() => void> = []
  vi.mocked(updateRoleConcept).mockImplementation(({ data }) => new Promise((resolve) => {
    finish.push(() => { persisted = (data as { critical: boolean }).critical; resolve({ ok: true }) })
  }))
  const { container } = await mount(makeDetail({ status: 'ready', documents: [pdf], units: unit([concept('c1', 'Cash float', 'ready')]) }))
  const sw = container.querySelector<HTMLElement>('[role="switch"]')!
  await act(async () => { sw.click() })
  await act(async () => { sw.click() })
  expect(sw.getAttribute('aria-checked')).toBe('false')
  // Finish whatever is in flight, newest first, until nothing is left.
  while (finish.length) await act(async () => { for (const done of finish.splice(0).reverse()) done() })
  expect(persisted).toBe(false)
  expect(vi.mocked(updateRoleConcept).mock.calls.map(([{ data }]) => (data as { critical: boolean }).critical)).toEqual([true, false])
  expect(sw.getAttribute('aria-checked')).toBe('false')
})

it('reloads the role when the last Critical save fails after an earlier one landed', async () => {
  const finish: Array<() => void> = []
  vi.mocked(updateRoleConcept).mockImplementation(({ data }) => new Promise((resolve, reject) => {
    finish.push(() => ((data as { critical: boolean }).critical ? resolve({ ok: true }) : reject(new Error('Save failed'))))
  }))
  const { container } = await mount(makeDetail({ status: 'ready', documents: [pdf], units: unit([concept('c1', 'Cash float', 'ready')]) }))
  const sw = container.querySelector<HTMLElement>('[role="switch"]')!
  await act(async () => { sw.click() })
  await act(async () => { sw.click() })
  const before = vi.mocked(getRoleDetail).mock.calls.length
  while (finish.length) await act(async () => { finish.shift()!() })
  expect(sw.getAttribute('aria-checked')).toBe('true')
  expect(container.textContent).toContain('Save failed')
  await vi.waitFor(() => expect(vi.mocked(getRoleDetail).mock.calls.length).toBeGreaterThan(before))
})

it('saves the edit form after the Critical toggles queued before it', async () => {
  const finish: Array<() => void> = []
  vi.mocked(updateRoleConcept).mockImplementation(() => new Promise((resolve) => { finish.push(() => resolve({ ok: true })) }))
  const { container, button } = await mount(makeDetail({ status: 'ready', documents: [pdf], units: unit([concept('c1', 'Cash float', 'ready')]) }))
  const sw = container.querySelector<HTMLElement>('[role="switch"]')!
  await act(async () => { sw.click() })
  await act(async () => { sw.click() })
  await act(async () => { button('Edit concept: Cash float')!.click() })
  const form = container.querySelector<HTMLFormElement>('form[aria-label="Edit concept: Cash float"]')!
  await act(async () => { form.querySelector<HTMLElement>('[role="switch"]')!.click() })
  await act(async () => { form.requestSubmit() })
  while (finish.length) await act(async () => { finish.shift()!() })
  expect(vi.mocked(updateRoleConcept).mock.calls.map(([{ data }]) => data)).toEqual([
    { slug: 'x', conceptId: 'c1', critical: true },
    { slug: 'x', conceptId: 'c1', critical: false },
    { slug: 'x', conceptId: 'c1', name: 'Cash float', summary: 'About Cash float', critical: true },
  ])
})

it('still sends a queued Critical toggle when the edit form save is rejected', async () => {
  // The server commits each Critical write when its request finishes and rejects the edit.
  let persisted = false
  const finish: Array<() => void> = []
  vi.mocked(updateRoleConcept).mockImplementation(({ data }) => new Promise((resolve, reject) => {
    const d = data as { critical: boolean; name?: string }
    finish.push(() => { if (d.name !== undefined) return reject(new Error('Name is required')); persisted = d.critical; resolve({ ok: true }) })
  }))
  const { container, button } = await mount(makeDetail({ status: 'ready', documents: [pdf], units: unit([concept('c1', 'Cash float', 'ready')]) }))
  const sw = () => container.querySelector<HTMLElement>('[role="switch"]')!
  await act(async () => { sw().click() })
  await act(async () => { sw().click() })
  await act(async () => { button('Edit concept: Cash float')!.click() })
  const form = container.querySelector<HTMLFormElement>('form[aria-label="Edit concept: Cash float"]')!
  await act(async () => { form.requestSubmit() })
  while (finish.length) await act(async () => { finish.shift()!() })
  expect(container.textContent).toContain('Name is required')
  await act(async () => { button('Cancel')!.click() })
  expect(sw().getAttribute('aria-checked')).toBe('false')
  expect(persisted).toBe(false)
})

// happy-dom applies no container queries, so this compares the narrow-list rules the header shares with the rows.
it('stacks the Questions and Critical headers with the concept rows below a 560px list', async () => {
  const { container } = await mount(makeDetail({ status: 'ready', documents: [pdf], units: unit([concept('c1', 'Cash float', 'ready')]) }))
  const narrow = (el: Element) => el.className.split(' ').filter((c) => c.startsWith('@max-[560px]:')).sort()
  const header = container.querySelector('[id$="-crit"]')!.parentElement!.parentElement!
  const row = container.querySelector('li li')!
  expect(narrow(header)).toEqual(narrow(row))
  expect(narrow(header)).toContain('@max-[560px]:grid-cols-1')
  expect(narrow(header.firstElementChild!)).toEqual(['@max-[560px]:hidden'])
  const questionsHeader = [...header.querySelectorAll('span')].find((s) => s.textContent === 'Questions')!
  expect(narrow(questionsHeader)).toEqual(narrow(row.children[1].firstElementChild!))
})

it('saves the edit form with a Critical value toggled before the page reloaded', async () => {
  vi.mocked(updateRoleConcept).mockResolvedValue({ ok: true })
  const { container, button } = await mount(makeDetail({ status: 'ready', documents: [pdf], units: unit([concept('c1', 'Cash float', 'ready')]) }))
  await act(async () => { (container.querySelector('[role="switch"]') as HTMLElement).click() })
  await act(async () => { button('Edit concept: Cash float')!.click() })
  const form = container.querySelector<HTMLFormElement>('form[aria-label="Edit concept: Cash float"]')!
  expect(form.querySelector('[role="switch"]')!.getAttribute('aria-checked')).toBe('true')
  await act(async () => { form.requestSubmit() })
  expect(updateRoleConcept).toHaveBeenLastCalledWith({ data: { slug: 'x', conceptId: 'c1', name: 'Cash float', summary: 'About Cash float', critical: true } })
})

it('disables Edit while a concept is queued, and moves focus into and out of the edit form', async () => {
  const { container, button } = await mount(makeDetail({ status: 'generating', documents: [pdf], units: unit([concept('c1', 'Cash float', 'ready'), concept('c2', 'Card reader', 'pending')]) }))
  expect(button('Edit concept: Card reader')!.hasAttribute('disabled')).toBe(true)
  await act(async () => { button('Edit concept: Cash float')!.click() })
  const form = container.querySelector('form[aria-label="Edit concept: Cash float"]')!
  expect(document.activeElement).toBe(form.querySelector('input'))
  expect((document.activeElement as HTMLInputElement).value).toBe('Cash float')
  await act(async () => { [...form.querySelectorAll('button')].find((b) => b.textContent === 'Cancel')!.click() })
  expect(document.activeElement).toBe(button('Edit concept: Cash float'))
})

it('announces build progress every five concepts and when the curriculum is ready', async () => {
  const build = (readyN: number, done = false) => {
    const list = Array.from({ length: 31 }, (_, i) => concept(`c${i}`, `Concept ${i}`, i < readyN ? 'ready' : 'pending'))
    return makeDetail({ status: done ? 'ready' : 'generating', documents: [pdf], units: unit(list) })
  }
  const { container, router, status } = await mount(build(10))
  expect(status()).toBe('10 of 31 concepts ready')
  const refresh = async (d: ReturnType<typeof makeDetail>) => {
    vi.mocked(getRoleDetail).mockResolvedValue(d as never)
    await act(() => router.invalidate())
  }
  for (const n of [11, 12, 13, 14]) {
    await refresh(build(n))
    expect(status()).toBe('10 of 31 concepts ready')
  }
  await refresh(build(15))
  expect(status()).toBe('15 of 31 concepts ready')
  expect(container.textContent).not.toContain('Curriculum ready ·')
  await refresh(build(31, true))
  expect(status()).toBe('31 of 31 concepts ready. Curriculum ready.')
  expect(container.textContent).toContain('Curriculum ready · 31 concepts')
  expect(container.textContent).toContain('31 concepts · 12 live questions · 5 critical questions')
})

it('does not announce or show completion when a curriculum publishes into a paused queue', async () => {
  const { container, router, status } = await mount(makeDetail({ status: 'generating', documents: [pdf], questionsPaused: true }))
  expect(status()).toBe('Finding concepts…')
  const pending = Array.from({ length: 16 }, (_, i) => concept(`c${i}`, `Concept ${i}`, 'pending'))
  vi.mocked(getRoleDetail).mockResolvedValue(makeDetail({ status: 'ready', documents: [pdf], questionsPaused: true, units: unit(pending) }) as never)
  await act(() => router.invalidate())
  expect(status()).toBe('0 of 16 concepts ready')
  expect(container.textContent).not.toContain('Curriculum ready')
})

it('announces finding concepts while a build has none yet, then the first count', async () => {
  const { router, status } = await mount(makeDetail({ status: 'generating', documents: [pdf] }))
  expect(status()).toBe('Finding concepts…')
  vi.mocked(getRoleDetail).mockResolvedValue(makeDetail({ status: 'generating', documents: [pdf], units: unit([concept('c1', 'Cash float', 'pending'), concept('c2', 'Card reader', 'pending')]) }) as never)
  await act(() => router.invalidate())
  expect(status()).toBe('0 of 2 concepts ready')
})

it('replaces finding concepts when a build fails before any concepts exist', async () => {
  const { router, status } = await mount(makeDetail({ status: 'generating', documents: [pdf] }))
  expect(status()).toBe('Finding concepts…')
  vi.mocked(getRoleDetail).mockResolvedValue(makeDetail({ status: 'failed', documents: [pdf] }) as never)
  await act(() => router.invalidate())
  expect(status()).toBe('Curriculum build failed. No concepts found.')
})

it('counts only ready concepts when a build ends with a failed concept', async () => {
  const build = (readyN: number, status: string, failedN = 0) => {
    const list = Array.from({ length: 31 }, (_, i) => concept(`c${i}`, `Concept ${i}`, i < readyN ? 'ready' : i < readyN + failedN ? 'failed' : 'pending'))
    return makeDetail({ status, documents: [pdf], units: unit(list) })
  }
  const { container, router, status } = await mount(build(29, 'generating'))
  vi.mocked(getRoleDetail).mockResolvedValue(build(29, 'ready', 2) as never)
  await act(() => router.invalidate())
  expect(status()).toBe('29 of 31 concepts ready. 2 concepts failed.')
  expect(container.textContent).toContain('Curriculum built · 29 of 31 concepts ready · 2 failed')
  expect(container.textContent).not.toContain('Curriculum ready')
})

it('retries a failed concept', async () => {
  vi.mocked(retryConceptGeneration).mockResolvedValue({ ok: true } as never)
  const { button } = await mount(makeDetail({ status: 'ready', documents: [pdf], units: unit([concept('c9', 'Safe drop', 'failed', { genError: 'No draft passed' })]) }))
  await act(async () => { button('Retry questions for Safe drop')!.click() })
  expect(retryConceptGeneration).toHaveBeenCalledWith({ data: { slug: 'x', conceptId: 'c9' } })
})

it('refreshes every 5 s while questions are queued, and not while the question queue is paused', async () => {
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] })
  try {
    const queued = unit([concept('c1', 'Cash float', 'ready'), concept('c2', 'Card reader', 'pending')])
    const reloads = async (detail: ReturnType<typeof makeDetail>) => {
      const view = await renderDetail(detail)
      const before = vi.mocked(getRoleDetail).mock.calls.length
      await act(async () => { await vi.advanceTimersByTimeAsync(10_000) })
      await view.cleanup()
      return vi.mocked(getRoleDetail).mock.calls.length - before
    }
    expect(await reloads(makeDetail({ status: 'ready', documents: [pdf], units: queued }))).toBe(2)
    expect(await reloads(makeDetail({ status: 'ready', documents: [pdf], units: queued, questionsPaused: true }))).toBe(0)
    expect(await reloads(makeDetail({ status: 'ready', documents: [pdf], units: queued, generationPaused: true }))).toBe(0)
  } finally {
    vi.useRealTimers()
  }
})

it('explains paused generation and offers no build or retry, while built concepts stay editable', async () => {
  const draft = await mount(makeDetail({ generationPaused: true, documents: [pdf] }))
  expect(draft.container.textContent).toContain('Training generation is paused.')
  expect(draft.container.textContent).toContain('Existing training, people and progress keep working.')
  expect(draft.button('Build curriculum')).toBeUndefined()
  const unused = { ...pasted, unused: true }
  const built = await mount(makeDetail({ generationPaused: true, status: 'ready', documents: [pdf, unused], units: unit([concept('c1', 'Cash float', 'ready'), concept('c9', 'Safe drop', 'failed')]) }))
  expect(built.button('Retry questions for Safe drop')).toBeUndefined()
  expect(built.button('Replace Till handbook')).toBeUndefined()
  expect(built.button('Replace Closing notes')).toBeDefined()
  expect(built.button('More actions for Closing notes')).toBeDefined()
  expect(built.container.textContent).toContain('Documents behind built training cannot be replaced or retired while generation is paused.')
  expect(built.container.textContent).toContain("Couldn't generate questions.")
  expect(built.container.querySelectorAll('[role="switch"]')).toHaveLength(2)
  expect(built.button('Edit concept: Cash float')).toBeDefined()
})

it('shows only the Critical chip when read-only', async () => {
  const { container, button } = await mount(makeDetail({ status: 'ready', readOnly: true, documents: [pdf], units: unit([concept('c1', 'Cash float', 'ready', { critical: true }), concept('c2', 'Card reader', 'failed')]) }))
  expect(container.querySelector('[role="switch"]')).toBeNull()
  expect(button('Edit concept: Cash float')).toBeUndefined()
  expect(button('Retry questions for Card reader')).toBeUndefined()
  expect(container.querySelector('li li')!.textContent).toContain('Critical')
})

it('keeps Replace available and explains why the last readable document cannot be retired', async () => {
  vi.stubGlobal('XMLHttpRequest', FakeXhr)
  FakeXhr.instances = []
  const { container, button } = await mount(makeDetail({ status: 'ready', documents: [pdf, failed] }))
  expect(container.textContent).toContain('Keep at least one readable document. Use Replace to change the last document.')
  expect(button('More actions for Till handbook')).toBeUndefined()
  await act(async () => { button('Replace Till handbook')!.click() })
  await pickFile(container, new File(['%PDF'], 'correct-handbook.pdf', { type: 'application/pdf' }))
  expect(FakeXhr.instances).toHaveLength(1)
  expect((FakeXhr.instances[0]!.send.mock.calls[0]![0] as FormData).get('replacesId')).toBe('d1')
  expect(retireRoleDocument).not.toHaveBeenCalled()
})

it('retires a document after a confirmation that lists the consequences', async () => {
  vi.mocked(retireRoleDocument).mockResolvedValue({ ok: true })
  vi.mocked(previewRetireRoleDocument).mockResolvedValue({ questions: 38, alsoIn: [{ concept: 'Cash float', document: 'Picking SOP v3' }], orphaned: 2 })
  const { button } = await mount(makeDetail({ status: 'ready', documents: [pdf, pasted] }))
  const open = async () => {
    await act(async () => { button('More actions for Till handbook')!.click() })
    const item = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find((b) => b.textContent === 'Retire')!
    await act(async () => { item.click() })
  }
  await open()
  const dialog = document.querySelector<HTMLElement>('[role="dialog"]')!
  expect(dialog.textContent).toContain('Retire Till handbook?')
  expect(previewRetireRoleDocument).toHaveBeenCalledWith({ data: { slug: 'x', roleId: 'r1', sourceId: 'd1' } })
  const list = document.getElementById(dialog.getAttribute('aria-describedby')!)!
  expect(list.tagName).toBe('UL')
  const lines = [...list.querySelectorAll('li')].map((li) => li.textContent)
  expect(lines[0]).toBe('Its 38 questions leave play for everyone in Cashier.')
  expect(lines).toContain('Cash float is also in Picking SOP v3. New questions are generated from it and arrive as Unreviewed.')
  expect(lines).toContain('People keep their progress. Nothing is deleted.')
  expect(document.activeElement?.textContent).toBe('Cancel')
  await act(async () => { document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })) })
  await vi.waitFor(() => expect(document.querySelector('[role="dialog"]')).toBeNull())
  expect(retireRoleDocument).not.toHaveBeenCalled()
  await vi.waitFor(() => expect(document.activeElement).toBe(button('More actions for Till handbook')))

  const before = vi.mocked(getRoleDetail).mock.calls.length
  await open()
  const confirm = [...document.querySelectorAll('button')].find((b) => b.textContent === 'Retire document')!
  await act(async () => { confirm.click() })
  expect(retireRoleDocument).toHaveBeenCalledWith({ data: { slug: 'x', roleId: 'r1', sourceId: 'd1' } })
  await vi.waitFor(() => expect(vi.mocked(getRoleDetail).mock.calls.length).toBeGreaterThan(before))
})

it('names a single orphaned concept without a count', async () => {
  const lines = async (preview: { questions: number; alsoIn: { concept: string; document: string }[]; orphaned: number }) => {
    vi.mocked(previewRetireRoleDocument).mockResolvedValue(preview)
    const { button, cleanup } = await renderDetail(makeDetail({ status: 'ready', documents: [pdf, pasted] }))
    await act(async () => { button('More actions for Till handbook')!.click() })
    const item = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find((b) => b.textContent === 'Retire')!
    await act(async () => { item.click() })
    const dialog = document.querySelector<HTMLElement>('[role="dialog"]')!
    const text = [...document.getElementById(dialog.getAttribute('aria-describedby')!)!.querySelectorAll('li')].map((li) => li.textContent)
    await cleanup()
    return text
  }
  expect(await lines({ questions: 4, alsoIn: [], orphaned: 1 })).toContain('The Till handbook concept has no other source. It leaves training.')
  expect(await lines({ questions: 4, alsoIn: [{ concept: 'Cash float', document: 'Picking SOP v3' }], orphaned: 1 })).toContain('The other Till handbook concept has no other source. It leaves training.')
  expect(await lines({ questions: 4, alsoIn: [], orphaned: 2 })).toContain('The 2 Till handbook concepts have no other source. They leave training.')
})

it('keeps the old row live while a replacement uploads', async () => {
  vi.stubGlobal('XMLHttpRequest', FakeXhr)
  FakeXhr.instances = []
  const { container, button } = await mount(makeDetail({ status: 'draft', documents: [pdf, pasted] }))
  await act(async () => { button('Replace Till handbook')!.click() })
  const file = new File(['%PDF'], 'handbook.pdf', { type: 'application/pdf' })
  Object.defineProperty(file, 'size', { value: 2.5 * MB })
  await pickFile(container, file)
  expect(FakeXhr.instances).toHaveLength(1)
  const xhr = FakeXhr.instances[0]!
  await act(async () => { xhr.upload.onprogress!({ loaded: 1.6 * MB, total: 2.5 * MB }) })
  const rows = container.querySelectorAll('ul[aria-label^="Documents for"] > li')
  expect(rows).toHaveLength(2)
  expect(rows[0]!.textContent).toContain('Till handbook')
  expect(rows[0]!.textContent).toContain('v2 stays live until v3 is ready.')
  expect(rows[0]!.textContent).toContain('1.6 of 2.5 MB')
  expect(container.querySelector('[role="progressbar"]')!.getAttribute('aria-label')).toBe('Uploading Till handbook v3')
  expect(rows[1]!.textContent).toContain('Closing notes')
  expect(button('Cancel upload')!.getAttribute('aria-disabled')).toBeNull()
  await act(async () => { xhr.upload.onload?.() })
  expect(button('Cancel upload')!.getAttribute('aria-disabled')).toBe('true')
})

const failed: Doc = { ...pdf, id: 'd3', title: 'Scanned SOP', version: 1, status: 'failed', error: 'No selectable text found. This looks like a scan.', pageCount: null, sizeBytes: 3.1 * 1048576, chars: 0 }

// A scan uploaded before the build stays listed once the curriculum is ready.
it.each(['draft', 'ready'])('shows an extraction failure with its recovery actions (%s curriculum)', async (status) => {
  vi.mocked(removeRoleDocument).mockResolvedValue({ ok: true })
  vi.mocked(uploadRoleDocument).mockResolvedValue({ sourceId: '0-0-0-0-4', topicId: 't1', r2Key: null, chars: 24, version: 1, status: 'ready' })
  const { container, button } = await mount(makeDetail({ status, documents: [failed] }))
  expect(container.textContent).toContain('Extraction failed')
  expect(container.textContent).toContain('No selectable text found. This looks like a scan.')
  expect(container.textContent).toContain('PDF · 3.1 MB · Oct 28, 2026 · Dana Whitaker')
  expect(button('Replace file Scanned SOP')).toBeTruthy()
  const paste = button('Paste text instead')!
  expect(paste.getAttribute('aria-expanded')).toBe('false')
  await act(async () => { paste.click() })
  expect(paste.getAttribute('aria-expanded')).toBe('true')
  const text = container.querySelector<HTMLTextAreaElement>('#rd-paste-text')!
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!.call(text, 'Count the till at close.')
    text.dispatchEvent(new Event('input', { bubbles: true }))
  })
  await act(async () => { button('Add text')!.click() })
  expect(vi.mocked(uploadRoleDocument).mock.calls[0]![0].data.get('replacesId')).toBe('d3')
  expect(paste.getAttribute('aria-expanded')).toBe('false')
  await act(async () => { button('More actions for Scanned SOP')!.click() })
  const remove = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find((b) => b.textContent === 'Remove')!
  await act(async () => { remove.click() })
  expect(removeRoleDocument).toHaveBeenCalledWith({ data: { slug: 'x', roleId: 'r1', sourceId: 'd3' } })
})

it('offers no Build curriculum while the only document failed', async () => {
  const { button } = await mount(makeDetail({ documents: [failed] }))
  expect(button('Build curriculum')).toBeUndefined()
})

it('shows the drop zone and no file list for an empty role', async () => {
  const { container, button } = await mount(makeDetail())
  expect(container.textContent).toContain('Drop a PDF here')
  expect(button('Upload PDF')).toBeTruthy()
  expect(container.querySelector('ul[aria-label^="Documents for"]')).toBeNull()
  expect(container.textContent).toContain('Add a document to build the curriculum.')
})

it('shows the page and pasted-text meta on file rows', async () => {
  const { container } = await mount(makeDetail({ documents: [pasted, pdf] }))
  expect(container.textContent).toContain('PDF · 18 pages · Oct 28, 2026 · Dana Whitaker')
  expect(container.textContent).toContain('Pasted text · 6,240 characters · Nov 2, 2026 · Dana Whitaker')
})

class FakeXhr {
  static instances: FakeXhr[] = []
  upload: { onprogress: ((e: { loaded: number; total: number }) => void) | null; onload: (() => void) | null } = { onprogress: null, onload: null }
  onload: (() => void | Promise<void>) | null = null
  onerror: (() => void) | null = null
  status = 0
  responseText = ''
  withCredentials = false
  open = vi.fn()
  send = vi.fn()
  abort = vi.fn()
  constructor() { FakeXhr.instances.push(this) }
}

async function pickFile(container: HTMLElement, file: File) {
  const input = container.querySelector<HTMLInputElement>('input[type="file"]')!
  Object.defineProperty(input, 'files', { value: [file], configurable: true })
  await act(async () => { input.dispatchEvent(new Event('change', { bubbles: true })) })
}
const statusText = (container: HTMLElement) => container.querySelector('[role="status"]')!.textContent
const MB = 1048576

it.each([
  [10 * MB + 1, 'just over 10 MB'],
  [11 * MB, '11.0 MB'],
])('rejects a %i-byte PDF before sending anything and keeps focus where it was', async (size, displayedSize) => {
  vi.stubGlobal('XMLHttpRequest', FakeXhr)
  FakeXhr.instances = []
  const { container, button } = await mount(makeDetail())
  button('Upload PDF')!.focus()
  const focused = document.activeElement
  const file = new File(['x'], 'Forklift manual.pdf', { type: 'application/pdf' })
  Object.defineProperty(file, 'size', { value: size })
  await pickFile(container, file)
  expect(FakeXhr.instances).toHaveLength(0)
  expect(container.querySelector('[role="alert"]')!.textContent).toBe(`Forklift manual.pdf wasn't uploaded. It's ${displayedSize}; the limit is 10 MB. Split it or export a smaller PDF.`)
  expect(document.activeElement).toBe(focused)
  await act(async () => { button('Dismiss')!.click() })
  expect(container.querySelector('[role="alert"]')).toBeNull()
})

it('posts the PDF with progress, announcing only at quarter steps', async () => {
  vi.stubGlobal('XMLHttpRequest', FakeXhr)
  FakeXhr.instances = []
  const { container, button } = await mount(makeDetail({ documents: [pdf] }))
  const file = new File(['%PDF'], 'sop.pdf', { type: 'application/pdf' })
  Object.defineProperty(file, 'size', { value: 2.4 * MB })
  await pickFile(container, file)
  const xhr = FakeXhr.instances[0]!
  expect(xhr.open).toHaveBeenCalledWith('POST', '/api/org/x/roles/r1/documents')
  expect(xhr.withCredentials).toBe(true)
  expect((xhr.send.mock.calls[0]![0] as FormData).get('file')).toBe(file)
  const progress = async (pct: number) => act(async () => { xhr.upload.onprogress!({ loaded: (pct / 100) * 2.4 * MB, total: 2.4 * MB }) })
  await progress(10)
  expect(statusText(container)).toBe('')
  await progress(30)
  expect(statusText(container)).toBe('Uploading sop.pdf, 25%')
  await progress(40)
  expect(statusText(container)).toBe('Uploading sop.pdf, 25%')
  await progress(55)
  expect(statusText(container)).toBe('Uploading sop.pdf, 50%')
  const bar = container.querySelector('[role="progressbar"]')!
  expect(bar.getAttribute('aria-valuetext')).toBe('1.3 of 2.4 MB')
  const build = button('Build curriculum')!
  expect(build.hasAttribute('disabled')).toBe(true)
  expect(build.getAttribute('data-variant')).not.toBe('accent')
})

it('cancels an upload in flight and removes its row', async () => {
  vi.stubGlobal('XMLHttpRequest', FakeXhr)
  FakeXhr.instances = []
  const { container, button } = await mount(makeDetail())
  await pickFile(container, new File(['%PDF'], 'sop.pdf', { type: 'application/pdf' }))
  expect(container.querySelector('[role="progressbar"]')).not.toBeNull()
  await act(async () => { button('Cancel upload')!.click() })
  expect(FakeXhr.instances[0]!.abort).toHaveBeenCalled()
  expect(container.querySelector('[role="progressbar"]')).toBeNull()
  expect(container.querySelector('[role="alert"]')).toBeNull()
})

it('keeps an upload whose body was sent when Cancel is pressed, and shows the stored document', async () => {
  vi.stubGlobal('XMLHttpRequest', FakeXhr)
  FakeXhr.instances = []
  const { container, button } = await mount(makeDetail())
  await pickFile(container, new File(['%PDF'], 'sop.pdf', { type: 'application/pdf' }))
  const xhr = FakeXhr.instances[0]!
  await act(async () => { xhr.upload.onload?.() })
  expect(button('Cancel upload')!.getAttribute('aria-disabled')).toBe('true')
  await act(async () => { button('Cancel upload')!.click() })
  expect(xhr.abort).not.toHaveBeenCalled()
  expect(container.querySelector('[role="progressbar"]')).not.toBeNull()
  vi.mocked(getRoleDetail).mockResolvedValue(makeDetail({ documents: [{ ...pdf, id: 'new1', title: 'sop' }] }) as never)
  xhr.status = 200
  xhr.responseText = JSON.stringify({ sourceId: 'new1', topicId: 't1', r2Key: 'k', chars: 10, version: 1 })
  await act(async () => { await xhr.onload!() })
  await vi.waitFor(() => expect(container.querySelector('[role="progressbar"]')).toBeNull())
  expect(button('Replace sop')).not.toBeNull()
})

it('swaps the uploading row for the new document, announces it and moves focus to Replace', async () => {
  vi.stubGlobal('XMLHttpRequest', FakeXhr)
  FakeXhr.instances = []
  const { container, button } = await mount(makeDetail())
  await pickFile(container, new File(['%PDF'], 'sop.pdf', { type: 'application/pdf' }))
  button('Cancel upload')!.focus()
  const added: Doc = { ...pdf, id: 'new1', title: 'sop' }
  vi.mocked(getRoleDetail).mockResolvedValue(makeDetail({ documents: [added] }) as never)
  const before = vi.mocked(getRoleDetail).mock.calls.length
  const xhr = FakeXhr.instances[0]!
  xhr.status = 200
  xhr.responseText = JSON.stringify({ sourceId: 'new1', topicId: 't1', r2Key: 'k', chars: 10, version: 1 })
  await act(async () => { await xhr.onload!() })
  await vi.waitFor(() => expect(vi.mocked(getRoleDetail).mock.calls.length).toBeGreaterThan(before))
  await vi.waitFor(() => expect(container.querySelector('[role="progressbar"]')).toBeNull())
  expect(container.textContent).toContain('sop')
  expect(statusText(container)).toBe('sop.pdf uploaded. 1 document ready.')
  expect(document.activeElement).toBe(button('Replace sop'))
})

it('moves focus to the Documents heading when a repaired scan on a paused built role offers no Replace', async () => {
  vi.stubGlobal('XMLHttpRequest', FakeXhr)
  FakeXhr.instances = []
  const { container, button } = await mount(makeDetail({ status: 'ready', generationPaused: true, documents: [pdf, failed] }))
  await act(async () => { button('Replace file Scanned SOP')!.click() })
  await pickFile(container, new File(['%PDF'], 'scanned-sop.pdf', { type: 'application/pdf' }))
  button('Cancel upload')!.focus()
  vi.mocked(getRoleDetail).mockResolvedValue(makeDetail({ status: 'ready', generationPaused: true, documents: [pdf, { ...pdf, id: 'new3', title: 'Scanned SOP', version: 1 }] }) as never)
  const xhr = FakeXhr.instances[0]!
  xhr.status = 200
  xhr.responseText = JSON.stringify({ sourceId: 'new3', topicId: 't1', r2Key: 'k', chars: 10, version: 1 })
  await act(async () => { await xhr.onload!() })
  await vi.waitFor(() => expect(container.querySelector('[role="progressbar"]')).toBeNull())
  expect(statusText(container)).toBe('scanned-sop.pdf uploaded. 2 documents ready.')
  expect(button('Replace Scanned SOP')).toBeUndefined()
  expect(document.activeElement).toBe(container.querySelector('#rd-documents-h'))
})

it('leaves focus where the user moved it while a paused-role repair reloads', async () => {
  vi.stubGlobal('XMLHttpRequest', FakeXhr)
  FakeXhr.instances = []
  const { container, button } = await mount(makeDetail({ status: 'ready', generationPaused: true, documents: [pdf, failed] }))
  await act(async () => { button('Replace file Scanned SOP')!.click() })
  await pickFile(container, new File(['%PDF'], 'scanned-sop.pdf', { type: 'application/pdf' }))
  button('Cancel upload')!.focus()
  let reload!: (v: unknown) => void
  vi.mocked(getRoleDetail).mockReturnValue(new Promise((r) => { reload = r }) as never)
  const xhr = FakeXhr.instances[0]!
  xhr.status = 200
  xhr.responseText = JSON.stringify({ sourceId: 'new3', topicId: 't1', r2Key: 'k', chars: 10, version: 1 })
  await act(async () => { void xhr.onload!() })
  const review = [...container.querySelectorAll('a')].find((a) => a.textContent === 'Review questions')!
  review.focus()
  await act(async () => { reload(makeDetail({ status: 'ready', generationPaused: true, documents: [pdf, { ...pdf, id: 'new3', title: 'Scanned SOP', version: 1 }] })) })
  await vi.waitFor(() => expect(container.querySelector('[role="progressbar"]')).toBeNull())
  expect(statusText(container)).toBe('scanned-sop.pdf uploaded. 2 documents ready.')
  expect(document.activeElement).toBe(review)
})

it('explains the shared text and PDF limit without trimming over-limit pasted text', async () => {
  const { container, button } = await mount(makeDetail({ documents: [pdf] }))
  await act(async () => { button('Paste text')!.click() })
  const area = container.querySelector<HTMLTextAreaElement>('#rd-paste textarea')!
  const setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!
  await act(async () => {
    setter.call(area, 'a'.repeat(60001))
    area.dispatchEvent(new Event('input', { bubbles: true }))
  })
  const error = document.getElementById(area.getAttribute('aria-describedby')!)!
  expect(error.textContent).toBe('60,001 / 60,000 characters. Shorten or split the document. The 60,000-character limit also applies to extracted PDF text.')
  expect(button('Add text')!.hasAttribute('disabled')).toBe(true)
  expect(area.value.length).toBe(60001)
})

it('keeps a reopened paste panel and its draft when an earlier cancelled add finishes', async () => {
  let finish!: (v: unknown) => void
  vi.mocked(uploadRoleDocument).mockReturnValue(new Promise((r) => { finish = r }) as never)
  const { container, button } = await mount(makeDetail({ documents: [pdf] }))
  const setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!
  const type = async (value: string) => {
    const area = container.querySelector<HTMLTextAreaElement>('#rd-paste textarea')!
    await act(async () => {
      setter.call(area, value)
      area.dispatchEvent(new Event('input', { bubbles: true }))
    })
  }
  await act(async () => { button('Paste text')!.click() })
  await type('First notes')
  await act(async () => { button('Add text')!.click() })
  await act(async () => { button('Cancel')!.click() })
  await act(async () => { button('Paste text')!.click() })
  await type('Second draft')
  const before = vi.mocked(getRoleDetail).mock.calls.length
  await act(async () => { finish({}) })
  await vi.waitFor(() => expect(vi.mocked(getRoleDetail).mock.calls.length).toBeGreaterThan(before))
  expect(container.querySelector<HTMLTextAreaElement>('#rd-paste textarea')?.value).toBe('Second draft')
})

it.each([
  ['empty', makeDetail(), 'Upload PDF'],
  ['ready to build', makeDetail({ documents: [pdf] }), 'Build curriculum'],
  ['ready', makeDetail({ status: 'ready', documents: [pdf] }), 'Review questions'],
])('has exactly one accent button in the %s state', async (_name, detail, label) => {
  const { container } = await mount(detail)
  const accents = container.querySelectorAll('[data-variant="accent"]')
  expect(accents).toHaveLength(1)
  expect(accents[0]!.textContent).toBe(label)
})

it('shows no editing controls when read-only', async () => {
  const { container, button } = await mount(makeDetail({ status: 'ready', readOnly: true, documents: [pdf] }))
  expect(container.textContent).toContain('Till handbook')
  expect(button('Replace Till handbook')).toBeUndefined()
  expect(button('More actions for Till handbook')).toBeUndefined()
  expect(container.querySelector('[data-variant="accent"]')).toBeNull()
})

it('links Review questions to the questions of this role', async () => {
  const { container } = await mount(makeDetail({ status: 'ready', documents: [pdf] }))
  const link = [...container.querySelectorAll('a')].find((a) => a.textContent === 'Review questions')!
  expect(link.getAttribute('href')).toBe('/org/x/questions?role=r1')
})

it.each(['pending', 'generating'])('hides the header Review questions while a concept is %s', async (genStatus) => {
  const { container } = await mount(makeDetail({ status: 'ready', documents: [pdf], units: unit([concept('c1', 'Cash float', 'ready'), concept('c2', 'Card reader', genStatus)]) }))
  expect([...container.querySelectorAll('a')].filter((a) => a.textContent === 'Review questions')).toHaveLength(0)
  expect(container.querySelector('[data-variant="accent"]')).toBeNull()
})

it('shows the header Review questions once every concept is ready or failed', async () => {
  const { container } = await mount(makeDetail({ status: 'ready', documents: [pdf], units: unit([concept('c1', 'Cash float', 'ready'), concept('c2', 'Card reader', 'failed')]) }))
  const links = [...container.querySelectorAll('a')].filter((a) => a.textContent === 'Review questions')
  expect(links).toHaveLength(1)
  expect(links[0]!.getAttribute('href')).toBe('/org/x/questions?role=r1')
  expect(container.querySelectorAll('[data-variant="accent"]')).toHaveLength(1)
})

const dialogField = (text: string) => [...document.querySelectorAll<HTMLLabelElement>('[role="dialog"] label')].find((l) => l.textContent?.startsWith(text))!.control as HTMLInputElement
const type = async (input: HTMLInputElement, value: string) => {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(input, value)
    input.dispatchEvent(new Event('input', { bubbles: true }))
  })
}

it('edits the role in a dialog, then shows the new details and returns focus to Edit role', async () => {
  vi.mocked(updateRole).mockResolvedValue({ id: 'r1' } as never)
  const { container, button } = await mount(makeDetail())
  const edit = button('Edit role')!
  await act(async () => { edit.focus(); edit.click() })
  expect(document.querySelector('[role="dialog"]')!.textContent).toContain('Edit role')
  expect(dialogField('Name').value).toBe('Cashier')
  expect(dialogField('Benchmark').value).toBe('85')
  expect(dialogField('Onboarding period').value).toBe('30')
  expect(document.activeElement).toBe(dialogField('Name'))
  const updated = makeDetail()
  updated.role = { ...updated.role, name: 'Head cashier', benchmark: 0.9 }
  vi.mocked(getRoleDetail).mockResolvedValue(updated as never)
  await type(dialogField('Name'), 'Head cashier')
  await type(dialogField('Benchmark'), '90')
  await act(async () => { document.querySelector<HTMLFormElement>('[role="dialog"] form')!.requestSubmit() })
  expect(updateRole).toHaveBeenCalledWith({ data: { slug: 'x', roleId: 'r1', name: 'Head cashier', benchmark: 90, onboardingDays: 30 } })
  await vi.waitFor(() => {
    expect(document.querySelector('[role="dialog"]')).toBeNull()
    expect(document.activeElement).toBe(button('Edit role'))
  })
  expect(container.querySelector('h1')!.textContent).toBe('Head cashier')
  expect(container.textContent).toContain('Benchmark 90%')
  expect([...container.querySelectorAll('[role="status"]')].map((el) => el.textContent)).toContain('Role saved.')
})

it('announces a role save during PDF progress and completion', async () => {
  vi.stubGlobal('XMLHttpRequest', FakeXhr)
  FakeXhr.instances = []
  vi.mocked(updateRole).mockResolvedValue({ id: 'r1' } as never)
  const { container, button } = await mount(makeDetail())
  const announcements = () => [...container.querySelectorAll('[role="status"]')].map((el) => el.textContent)
  await pickFile(container, new File(['%PDF'], 'sop.pdf', { type: 'application/pdf' }))
  const xhr = FakeXhr.instances[0]!
  await act(async () => { xhr.upload.onprogress!({ loaded: 1, total: 4 }) })
  expect(announcements()).toContain('Uploading sop.pdf, 25%')
  await act(async () => { button('Edit role')!.click() })
  await type(dialogField('Name'), 'Head cashier')
  await act(async () => { document.querySelector<HTMLFormElement>('[role="dialog"] form')!.requestSubmit() })
  expect(updateRole).toHaveBeenCalledWith({ data: { slug: 'x', roleId: 'r1', name: 'Head cashier', benchmark: 85, onboardingDays: 30 } })
  await vi.waitFor(() => expect(document.querySelector('[role="dialog"]')).toBeNull())
  expect(announcements()).toContain('Role saved.')
  await act(async () => { xhr.upload.onprogress!({ loaded: 2, total: 4 }) })
  expect(announcements()).toContain('Uploading sop.pdf, 50%')
  expect(announcements()).toContain('Role saved.')
  vi.mocked(getRoleDetail).mockResolvedValue(makeDetail({ documents: [{ ...pdf, id: 'new1', title: 'sop' }] }) as never)
  xhr.status = 200
  xhr.responseText = JSON.stringify({ sourceId: 'new1', topicId: 't1', r2Key: 'k', chars: 10, version: 1 })
  await act(async () => { await xhr.onload!() })
  expect(announcements()).toContain('sop.pdf uploaded. 1 document ready.')
  expect(announcements()).toContain('Role saved.')
})

it('returns focus to Edit role when the dialog is cancelled', async () => {
  const { button } = await mount(makeDetail())
  const edit = button('Edit role')!
  await act(async () => { edit.focus(); edit.click() })
  const cancel = [...document.querySelectorAll('[role="dialog"] button')].find((b) => b.textContent === 'Cancel') as HTMLElement
  await act(async () => { cancel.click() })
  await vi.waitFor(() => {
    expect(document.querySelector('[role="dialog"]')).toBeNull()
    expect(document.activeElement).toBe(edit)
  })
})

it('keeps a reopened role draft when an earlier cancelled save finishes', async () => {
  let finishSave!: (value: { id: string }) => void
  vi.mocked(updateRole).mockReturnValueOnce(new Promise((resolve) => { finishSave = resolve }) as never)
  const { container, button, router } = await mount(makeDetail())
  const updated = makeDetail()
  updated.role = { ...updated.role, name: 'Head cashier' }
  vi.mocked(getRoleDetail).mockResolvedValue(updated as never)
  const reloaded = vi.spyOn(router, 'invalidate')
  await act(async () => { button('Edit role')!.click() })
  await type(dialogField('Name'), 'Head cashier')
  await act(async () => { document.querySelector<HTMLFormElement>('[role="dialog"] form')!.requestSubmit() })
  expect(updateRole).toHaveBeenCalledWith({ data: { slug: 'x', roleId: 'r1', name: 'Head cashier', benchmark: 85, onboardingDays: 30 } })
  const cancel = [...document.querySelectorAll<HTMLElement>('[role="dialog"] button')].find((b) => b.textContent === 'Cancel')!
  await act(async () => { cancel.click() })
  await act(async () => { button('Edit role')!.click() })
  await type(dialogField('Name'), 'Second draft')
  dialogField('Name').focus()
  await act(async () => { finishSave({ id: 'r1' }) })
  await reloaded.mock.results[0]!.value
  expect(container.querySelector('h1')!.textContent).toBe('Head cashier')
  expect(document.querySelector('[role="dialog"]')).not.toBeNull()
  expect(dialogField('Name').value).toBe('Second draft')
  expect(document.activeElement).toBe(dialogField('Name'))
})

it('offers no Edit role when read-only', async () => {
  const { button } = await mount(makeDetail({ readOnly: true }))
  expect(button('Edit role')).toBeUndefined()
})
