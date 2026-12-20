// @vitest-environment happy-dom
import { act } from 'react'
import { createRoot } from 'react-dom/client'
import { type AnyRootRoute, createMemoryHistory, createRootRoute, createRoute, createRouter, Outlet, RouterProvider } from '@tanstack/react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { todayFixtureNow, todayFixtures, todayView, type Today } from '@learnquiz/api/today'
import { offlineBody } from '@learnquiz/api/system-copy'
import { Route as todayRoute } from '@/routes/today'
import { startSession } from '@/server/play'
import { getToday } from '@/server/today'

vi.mock('@tanstack/react-start', () => ({ useServerFn: (fn: unknown) => fn }))
vi.mock('@/server/play', () => ({ startPlacement: vi.fn(), startSession: vi.fn() }))
vi.mock('@/server/today', () => ({ getToday: vi.fn() }))

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true })
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(todayFixtureNow)
  vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(true)
})

afterEach(() => {
  vi.useRealTimers()
  vi.restoreAllMocks()
  vi.resetAllMocks()
  delete (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT
})

async function renderToday(today: Today) {
  vi.mocked(getToday).mockResolvedValue(today)
  const rootRoute: AnyRootRoute = createRootRoute({
    beforeLoad: () => ({ user: { id: 'learner', name: 'Learner', isAnonymous: false } }),
    component: Outlet,
  })
  const route = createRoute({
    getParentRoute: () => rootRoute,
    path: '/today',
    beforeLoad: todayRoute.options.beforeLoad,
    loader: todayRoute.options.loader,
    errorComponent: todayRoute.options.errorComponent,
    component: todayRoute.options.component,
  })
  const stub = (path: string, text: string) => createRoute({ getParentRoute: () => rootRoute, path, component: () => <h1>{text}</h1> })
  const play = createRoute({ getParentRoute: () => rootRoute, path: '/play/$sessionId', component: () => <p>Playing</p> })
  const router = createRouter({
    routeTree: rootRoute.addChildren([route, stub('/start', 'Start page'), stub('/me/profile', 'Profile page'), stub('/play/loading', 'Preparing'), play]),
    history: createMemoryHistory({ initialEntries: ['/today'] }),
  })
  const container = document.createElement('div')
  document.body.appendChild(container)
  const root = createRoot(container)
  await act(async () => { await router.load(); root.render(<RouterProvider router={router} />) })
  return {
    container,
    router,
    buttons: () => [...container.querySelectorAll('button')],
    async cleanup() {
      await act(async () => root.unmount())
      container.remove()
    },
  }
}

const buildingNote = 'Play unlocks as soon as your first questions are ready. This page updates on its own, so you can come back later.'

const playButton = (buttons: HTMLButtonElement[]) => buttons.find((b) => b.textContent?.trim().startsWith('Play'))

describe('Today fixtures', () => {
  it.each(['first', 'normal', 'basics', 'building', 'done'] as const)('renders %s', async (name) => {
    const today = todayFixtures[name]
    const view = todayView(today, todayFixtureNow)
    const { container, buttons, cleanup } = await renderToday(today)
    try {
      expect(container.querySelector('h1')?.textContent).toBe('Today')
      expect(container.querySelector('h2')?.textContent).toBe(view.hero.kind === 'empty' ? '' : view.hero.title)
      if (view.hero.kind === 'done') {
        expect(container.textContent).toContain('Next reviews tomorrow')
        expect(buttons().some((b) => b.textContent?.trim() === 'Practice anyway')).toBe(true)
        expect(playButton(buttons())).toBeUndefined()
      } else if (view.hero.kind !== 'empty') {
        const play = playButton(buttons())!
        expect(play.textContent?.trim()).toBe(view.hero.play.label)
        expect(play.getAttribute('aria-label')).toBe(view.hero.play.accessibleLabel)
        expect(play.hasAttribute('disabled')).toBe(view.hero.play.disabled)
      }
      for (const quest of view.quests) expect(container.textContent).toContain(quest.label)
      const role = container.querySelector<HTMLAnchorElement>('a[href="/me/profile"]')!
      expect(role.getAttribute('aria-label')).toBe(view.role!.accessibleLabel)
    } finally {
      await cleanup()
    }
  })

  it.each([
    { name: 'first', title: 'Your first session', play: 'Play · 5 min' },
    { name: 'normal', title: '4 reviews, then Picking', play: 'Play · 5 min' },
    { name: 'done', title: 'Done for today', play: 'Practice anyway' },
  ] as const)('shows literal copy for $name', async ({ name, title, play }) => {
    const { container, cleanup } = await renderToday(todayFixtures[name])
    try {
      expect(container.querySelector('h2')?.textContent).toBe(title)
      expect(container.textContent).toContain(play)
    } finally {
      await cleanup()
    }
  })

  it('shows building progress', async () => {
    const { container, cleanup } = await renderToday(todayFixtures.building)
    try {
      expect(container.querySelector('[role=progressbar]')?.getAttribute('aria-valuetext')).toBe('28 of 42 topics ready')
      expect(container.querySelector('[role=status]')?.textContent).toBe('28 of 42 topics ready')
    } finally {
      await cleanup()
    }
  })

  it('shows preparing without Play', async () => {
    const { container, buttons, cleanup } = await renderToday(todayFixtures.preparing)
    try {
      expect(playButton(buttons())).toBeUndefined()
      expect(container.textContent).toContain('Building your questions')
      expect(container.textContent).toContain(buildingNote)
    } finally {
      await cleanup()
    }
  })

  it('shows preparing without a count as no questions ready yet', async () => {
    const { container, cleanup } = await renderToday({ ...todayFixtures.preparing, role: { ...todayFixtures.preparing.role!, building: null } })
    try {
      expect(container.querySelector('[role=status]')?.textContent).toBe('No questions are ready yet')
      expect(container.querySelector('[role=progressbar][aria-label="Questions ready"]')).toBeNull()
      expect(container.textContent).toContain(buildingNote)
    } finally {
      await cleanup()
    }
  })

  it('explains a disabled Play while questions build', async () => {
    const building = todayFixtures.building
    const { container, buttons, cleanup } = await renderToday({ ...building, plan: { ...building.plan!, playable: false } })
    try {
      const play = playButton(buttons())!
      expect(play.hasAttribute('disabled')).toBe(true)
      const described = container.querySelector(`[id="${play.getAttribute('aria-describedby')}"]`)
      expect(described?.textContent).toBe(buildingNote)
    } finally {
      await cleanup()
    }
  })

  it('links learners without a role to Start', async () => {
    const { container, cleanup } = await renderToday({ ...todayFixtures.normal, role: null })
    try {
      const link = [...container.querySelectorAll('a')].find((a) => a.textContent?.trim() === 'Learn something new')!
      expect(link.getAttribute('href')).toBe('/start')
      expect(container.querySelector('a[href="/me/profile"]')).toBeNull()
    } finally {
      await cleanup()
    }
  })

  it('redirects to Start without a topic or role', async () => {
    const { router, cleanup } = await renderToday({ topic: null, role: null, plan: null })
    try {
      expect(router.state.location.pathname).toBe('/start')
    } finally {
      await cleanup()
    }
  })
})

describe('Today interactions', () => {
  it('disables Play while offline and re-enables it when back online', async () => {
    vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false)
    const { container, buttons, cleanup } = await renderToday(todayFixtures.normal)
    try {
      expect(container.textContent).toContain('You’re offline')
      const play = playButton(buttons())!
      expect(play.hasAttribute('disabled')).toBe(true)
      const described = container.querySelector(`[id="${play.getAttribute('aria-describedby')}"]`)
      expect(described?.textContent).toContain(offlineBody)
      vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(true)
      await act(async () => { window.dispatchEvent(new Event('online')) })
      expect(container.textContent).not.toContain('You’re offline')
      expect(playButton(buttons())!.hasAttribute('disabled')).toBe(false)
    } finally {
      await cleanup()
    }
  })

  it('keeps Today while offline when the building poll or Try again would reload', async () => {
    vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'] })
    vi.setSystemTime(todayFixtureNow)
    vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false)
    const { container, buttons, cleanup } = await renderToday(todayFixtures.building)
    try {
      vi.mocked(getToday).mockRejectedValue(new TypeError('Failed to fetch'))
      await act(async () => { vi.advanceTimersByTime(15_000) })
      await act(async () => { buttons().find((b) => b.textContent === 'Try again')!.click() })
      expect(getToday).toHaveBeenCalledTimes(1)
      expect(container.querySelector('h2')?.textContent).toBe('Building your questions')
      expect(container.textContent).toContain('You’re offline')
      expect(playButton(buttons())!.hasAttribute('disabled')).toBe(true)
    } finally {
      await cleanup()
    }
  })

  it('keeps Today when the building poll fails after connectivity drops mid-flight', async () => {
    vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'] })
    vi.setSystemTime(todayFixtureNow)
    const { container, buttons, cleanup } = await renderToday(todayFixtures.building)
    try {
      vi.mocked(getToday).mockRejectedValue(new TypeError('Failed to fetch'))
      await act(async () => {
        vi.advanceTimersByTime(15_000)
        vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false)
        window.dispatchEvent(new Event('offline'))
      })
      expect(getToday).toHaveBeenCalledTimes(2)
      expect(container.querySelector('h2')?.textContent).toBe('Building your questions')
      expect(container.textContent).toContain('You’re offline')
      expect(playButton(buttons())!.hasAttribute('disabled')).toBe(true)
    } finally {
      await cleanup()
    }
  })

  it('shows the polled Today once building finishes', async () => {
    vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'] })
    vi.setSystemTime(todayFixtureNow)
    const { container, cleanup } = await renderToday(todayFixtures.building)
    try {
      vi.mocked(getToday).mockResolvedValue(todayFixtures.normal)
      await act(async () => { vi.advanceTimersByTime(15_000) })
      expect(container.querySelector('h2')?.textContent).toBe('4 reviews, then Picking')
    } finally {
      await cleanup()
    }
  })

  it('does not poll paused training that nothing is building', async () => {
    vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'] })
    vi.setSystemTime(todayFixtureNow)
    const { role, topic, plan } = todayFixtures.first
    const { container, cleanup } = await renderToday({ topic, role: { ...role!, paused: true }, plan: { ...plan!, playable: false } })
    try {
      expect(container.querySelector('h2')?.textContent).toBe("Your training isn't ready")
      expect(container.textContent).toContain('Question generation is paused, so there are no questions to play yet.')
      await act(async () => { vi.advanceTimersByTime(60_000) })
      expect(getToday).toHaveBeenCalledTimes(1)
    } finally {
      await cleanup()
    }
  })

  it('unlocks Play when a stored review becomes due while generation is paused', async () => {
    vi.useFakeTimers({ toFake: ['Date', 'setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'] })
    vi.setSystemTime(todayFixtureNow)
    const { role, topic, plan } = todayFixtures.normal
    const paused = {
      role: { ...role!, paused: true },
      topic: { ...topic!, due: 0 },
      plan: { ...plan!, nextUnit: null, reviewsLeft: 0, playable: false, nextReviewAt: Date.now() + 60_001 },
    }
    const { buttons, cleanup } = await renderToday(paused)
    try {
      vi.mocked(getToday).mockResolvedValue({
        ...paused,
        topic: { ...paused.topic, due: 1 },
        plan: { ...paused.plan, reviewsLeft: 1, playable: true, nextReviewAt: null },
      })
      await act(async () => { await vi.advanceTimersByTimeAsync(60_000) })
      expect(getToday).toHaveBeenCalledTimes(1)
      expect(playButton(buttons())!.disabled).toBe(true)
      await act(async () => { await vi.advanceTimersByTimeAsync(1) })
      expect(playButton(buttons())!.disabled).toBe(false)
    } finally {
      await cleanup()
    }
  })

  it('opens the Loading screen to start a session when Play is pressed', async () => {
    const { router, buttons, cleanup } = await renderToday(todayFixtures.normal)
    try {
      await act(async () => {
        playButton(buttons())!.click()
        await vi.waitFor(() => expect(router.state.location.pathname).toBe('/play/loading'))
      })
      expect(router.state.location.search).toEqual({ topicId: 'topic-warehouse', start: 'session' })
      expect(startSession).not.toHaveBeenCalled()
    } finally {
      await cleanup()
    }
  })
})
