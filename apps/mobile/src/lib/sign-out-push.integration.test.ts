// endSession() against the merged sign-out: the real auth, push (#500), api, kv
// and session store, with fresh module state per test. Only the native stores
// and fetch are fakes.
jest.mock('expo-secure-store', () => ({ getItemAsync: jest.fn(), setItemAsync: jest.fn(), deleteItemAsync: jest.fn() }))
const mockKv = new Map<string, string>()
jest.mock('expo-sqlite/kv-store', () => {
  const values = mockKv
  return { AsyncStorage: {
    getItemAsync: async (key: string) => values.get(key) ?? null,
    setItemAsync: async (key: string, value: string) => { values.set(key, value) },
    removeItemAsync: async (key: string) => values.delete(key),
    getAllKeysAsync: async () => [...values.keys()],
  } }
})

type Modules = {
  auth: typeof import('./auth')
  kv: typeof import('./kv')
  store: typeof import('./session-store')
  secure: jest.Mocked<typeof import('expo-secure-store')>
}

// A phone where learner A is signed in and enrolled in push: the bearer and the
// Expo push token in SecureStore, the registration marker in kv, plus private data.
async function enrolledPhone(pushTokenRead: () => Promise<string | null>) {
  // A fresh registry, so push's lazy require('./auth') sees this test's auth module.
  jest.resetModules()
  const m: Modules = { secure: require('expo-secure-store'), auth: require('./auth'), kv: require('./kv'), store: require('./session-store') }
  m.secure.getItemAsync.mockImplementation(async (key: string) => (key === 'lq.token' ? 'token-a' : pushTokenRead()))
  m.secure.setItemAsync.mockResolvedValue()
  m.secure.deleteItemAsync.mockResolvedValue()
  await m.kv.clearPrefix('')
  await m.kv.setJSON('lq:push-token', true)
  await m.kv.setJSON('lq:today:user-a', { cached: 'Ana' })
  const fetchMock = jest.fn(async (_url: string, _init?: RequestInit) =>
    ({ ok: true, status: 200, text: async () => '{}', headers: { get: () => null } }) as unknown as Response)
  globalThis.fetch = fetchMock as unknown as typeof fetch
  await expect(m.auth.loadToken()).resolves.toBe('token-a')
  const events = jest.fn()
  m.auth.subscribeAuth(events)
  const calls = (path: string) => fetchMock.mock.calls.filter(([url]) => String(url).endsWith(path))
  return { ...m, events, calls }
}

test('a push unregistration that hangs on the keystore still signs the learner out', async () => {
  // The merged signOut() waits on this read before any local cleanup.
  const phone = await enrolledPhone(() => new Promise(() => {}))
  await expect(phone.store.endSession(30)).resolves.toBeUndefined()

  expect(phone.auth.getToken()).toBeNull()
  expect(phone.events.mock.calls).toEqual([['signedOut']])
  expect(phone.secure.deleteItemAsync).toHaveBeenCalledWith('lq.token')
  // The bearer is still revoked on the server, sent while it was current.
  const [revocation] = phone.calls('/api/auth/sign-out')
  expect(revocation?.[1]?.headers).toMatchObject({ Authorization: 'Bearer token-a' })
})

test('a working push unregistration signs out once, through the normal path', async () => {
  const phone = await enrolledPhone(async () => 'ExponentPushToken[abc]')
  await phone.store.endSession(1_000)

  expect(phone.auth.getToken()).toBeNull()
  expect(phone.events.mock.calls).toEqual([['signedOut']])
  expect(phone.calls('/api/v1/push/expo')).toHaveLength(1)
  expect(phone.calls('/api/auth/sign-out')).toHaveLength(1)
  expect(phone.secure.deleteItemAsync).toHaveBeenCalledWith('lq.token')
  await expect(phone.kv.getJSON('lq:today:user-a')).resolves.toBeNull()
})

test.each([
  { failure: 'the phone is offline', recovery: 'the app restarts' },
  { failure: 'the server fails the DELETE', recovery: 'the learner returns to the app' },
])('a sign-out while $failure still ends push delivery once $recovery', async ({ failure, recovery }) => {
  const endpoint = 'ExponentPushToken[abc]'
  const saved = new Map([['lq.token', 'token-a'], ['lq.push-token', endpoint]])
  const subscriptions = new Set([endpoint])
  let recovered = false
  const releases: RequestInit[] = []
  mockKv.clear()
  mockKv.set('lq:push-token', 'true')
  const respond = (status: number) =>
    ({ ok: status < 400, status, text: async () => '{}', headers: { get: () => null } }) as unknown as Response
  globalThis.fetch = (async (url: string, init: RequestInit = {}) => {
    if (!recovered && failure === 'the phone is offline') throw new TypeError('Network request failed')
    if (init.method !== 'DELETE') return respond(200)
    if (!recovered) return respond(503)
    const bearer = (init.headers as Record<string, string>).Authorization
    if (!String(url).endsWith('/push/expo/device') && !bearer) return respond(401)
    subscriptions.delete(JSON.parse(String(init.body)).endpoint)
    releases.push(init)
    return respond(200)
  }) as unknown as typeof fetch
  const launch = () => {
    jest.resetModules()
    const secure: jest.Mocked<typeof import('expo-secure-store')> = require('expo-secure-store')
    secure.getItemAsync.mockImplementation(async (key) => saved.get(key) ?? null)
    secure.setItemAsync.mockImplementation(async (key, value) => { saved.set(key, value) })
    secure.deleteItemAsync.mockImplementation(async (key) => { saved.delete(key) })
    const listen = jest.spyOn(require('react-native').AppState, 'addEventListener')
    const auth: typeof import('./auth') = require('./auth')
    const store: typeof import('./session-store') = require('./session-store')
    return { auth, store, changeState: listen.mock.calls[0][1] as (state: string) => void }
  }
  const settle = () => new Promise((resolve) => setImmediate(resolve))

  const phone = launch()
  await phone.auth.loadToken()
  await phone.store.endSession(1_000)
  expect(phone.auth.getToken()).toBeNull()
  expect(saved.has('lq.token')).toBe(false)
  expect(mockKv.size).toBe(0)
  expect(subscriptions.has(endpoint)).toBe(true)

  recovered = true
  if (recovery === 'the app restarts') await launch().auth.loadToken()
  else phone.changeState('active')
  await settle()
  expect(subscriptions.has(endpoint)).toBe(false)
  expect(saved.size).toBe(0)

  phone.changeState('active')
  await settle()
  expect(releases).toHaveLength(1)
})
