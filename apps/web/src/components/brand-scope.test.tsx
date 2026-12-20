// @vitest-environment happy-dom
import { act } from 'react'
import { createRoot } from 'react-dom/client'
import { createMemoryHistory, createRoute, createRouter, RouterProvider } from '@tanstack/react-router'
import { expect, it, vi } from 'vitest'
import { Route as appRoot } from '@/routes/__root'

vi.mock('@/server/session-fn', () => ({ getSessionFn: vi.fn(async () => ({ user: { id: 'u1', isAnonymous: false }, needsDisclosure: false })) }))
vi.mock('@/server/latest-topic', () => ({ getLatestTopicIdFn: vi.fn(async () => null) }))
vi.mock('@/server/org-settings', () => ({ getCompanyBranding: vi.fn(async () => ({ name: 'Acme', logoUrl: null, accent: '#5B2A6E' })) }))
vi.mock('@tanstack/react-devtools', () => ({ TanStackDevtools: () => null }))

it('applies the company accent on learner routes only, across client navigation', async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true })
  let release!: () => void
  const pending = new Promise<void>((resolve) => { release = resolve })
  const page = (path: string, loader?: () => Promise<void>) => createRoute({ getParentRoute: () => appRoot, path, loader, component: () => <h1>{path}</h1> })
  const router = createRouter({
    routeTree: appRoot.addChildren([page('/today'), page('/me/settings'), page('/org/$slug/people'), page('/org/$slug/settings', () => pending), page('/admin/companies/$slug/portal')]),
    history: createMemoryHistory({ initialEntries: ['/ORG/acme/people'] }),
  })
  const brand = () => {
    const color = getComputedStyle(document.documentElement).getPropertyValue('--brand').trim()
    expect(document.querySelector('meta[name="theme-color"]')?.getAttribute('content')).toBe(color || '#0E5A73')
    return color
  }
  const root = createRoot(document)
  try {
    // Direct load of the portal: no accent override.
    await act(async () => { await router.load(); root.render(<RouterProvider router={router} />) })
    expect(document.querySelector('h1')?.textContent).toBe('/org/$slug/people')
    expect(brand()).toBe('')

    await act(async () => { await router.navigate({ to: '/me/settings' }) })
    expect(brand()).toBe('#5B2A6E')

    let navigation!: Promise<void>
    await act(async () => { navigation = router.navigate({ to: '/org/$slug/settings', params: { slug: 'acme' } }) })
    expect(router.state.location.pathname).toBe('/org/acme/settings')
    expect(document.querySelector('h1')?.textContent).toBe('/me/settings')
    expect(brand()).toBe('#5B2A6E')

    await act(async () => { release(); await navigation })
    expect(document.querySelector('h1')?.textContent).toBe('/org/$slug/settings')
    expect(brand()).toBe('')

    await act(async () => { await router.navigate({ to: '/today' }) })
    expect(brand()).toBe('#5B2A6E')
    await act(async () => { await router.navigate({ to: '/admin/companies/$slug/portal', params: { slug: 'acme' } }) })
    expect(brand()).toBe('')
  } finally {
    await act(async () => root.unmount())
    delete (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT
  }
})
