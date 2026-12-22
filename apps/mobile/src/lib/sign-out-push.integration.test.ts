// endSession() against the merged sign-out: the real auth, push (#500), api, kv
// and session store, with fresh module state per test. Only the native stores
// and fetch are fakes.
jest.mock('expo-secure-store', () => ({ getItemAsync: jest.fn(), setItemAsync: jest.fn(), deleteItemAsync: jest.fn() }))
jest.mock('expo', () => ({ uuid: { v4: () => jest.requireActual<typeof import('node:crypto')>('node:crypto').randomUUID() } }))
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

afterEach(() => { jest.useRealTimers() })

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

const phoneToken = 'ExponentPushToken[abc]'
const settle = () => new Promise((resolve) => setImmediate(resolve))

function sharedPhone() {
  jest.useFakeTimers({ doNotFake: ['setImmediate'] })
  const saved = new Map<string, string>()
  const server = {
    online: true, failing: [] as string[], loseReplies: false, refuseWrites: false,
    registration: null as { owner: string; credential: string } | null,
  }
  const releases: { endpoint: string; credential: string }[] = []
  mockKv.clear()
  const respond = (status: number, body: unknown = {}) =>
    ({ ok: status < 400, status, text: async () => JSON.stringify(body), headers: { get: () => null } }) as unknown as Response
  globalThis.fetch = (async (url: string, init: RequestInit = {}) => {
    if (!server.online) throw new TypeError('Network request failed')
    const route = `${init.method} ${new URL(url).pathname.replace('/api/v1', '')}`
    const body = init.body ? JSON.parse(String(init.body)) : {}
    const owner = /^Bearer token-(.+)-\d+$/.exec((init.headers as Record<string, string>).Authorization ?? '')?.[1]
    if (server.failing.includes(route)) return respond(503)
    if (route === 'POST /api/auth/sign-in/email') return respond(200, { token: `token-${body.email}-${Math.random().toString().slice(2)}`, user: { id: body.email } })
    if (route === 'PUT /push/expo') {
      if (!owner) return respond(401)
      server.registration = { owner, credential: body.credential }
      if (server.loseReplies) throw new TypeError('Network request failed')
    }
    if (route === 'DELETE /push/expo') {
      if (!owner) return respond(401)
      if (server.registration?.owner === owner) server.registration = null
    }
    if (route === 'DELETE /push/expo/device') {
      releases.push(body)
      if (body.endpoint === phoneToken && body.credential === server.registration?.credential) server.registration = null
    }
    return respond(200)
  }) as unknown as typeof fetch
  const launch = async () => {
    jest.resetModules()
    const secure: jest.Mocked<typeof import('expo-secure-store')> = require('expo-secure-store')
    secure.getItemAsync.mockImplementation(async (key) => saved.get(key) ?? null)
    secure.setItemAsync.mockImplementation(async (key, value) => {
      if (server.refuseWrites) throw new Error('Keystore unavailable')
      saved.set(key, value)
    })
    secure.deleteItemAsync.mockImplementation(async (key) => { saved.delete(key) })
    const listen = jest.spyOn(require('react-native').AppState, 'addEventListener')
    const auth: typeof import('./auth') = require('./auth')
    const store: typeof import('./session-store') = require('./session-store')
    const push: typeof import('./push') = require('./push')
    const changeState = listen.mock.calls[0][1] as (state: string) => void
    listen.mockRestore()
    await auth.loadToken()
    const notifications = {
      AndroidImportance: { HIGH: 6 }, AndroidNotificationVisibility: { PUBLIC: 1 },
      setNotificationChannelAsync: async () => null,
      requestPermissionsAsync: async () => ({ status: 'granted' }),
      getPermissionsAsync: async () => ({ status: 'granted' }),
      getExpoPushTokenAsync: async () => ({ data: phoneToken }),
    }
    return {
      auth, store,
      enable: () => push.enablePush({ notifications, isDevice: true, platform: 'android', projectId: 'project', timezone: 'UTC' }),
      returnToApp: async () => { changeState('active'); await settle() },
    }
  }
  return { saved, server, releases, launch }
}

test.each([
  { failure: 'the phone is offline', recovery: 'the app restarts' },
  { failure: 'the server fails the DELETE', recovery: 'the learner returns to the app' },
])('a sign-out while $failure still ends push delivery once $recovery', async ({ failure, recovery }) => {
  const { saved, server, releases, launch } = sharedPhone()
  const phone = await launch()
  await phone.auth.signIn('ana', 'password')
  await phone.enable()
  expect(server.registration?.owner).toBe('ana')

  if (failure === 'the phone is offline') server.online = false
  else server.failing = ['DELETE /push/expo', 'DELETE /push/expo/device']
  await phone.store.endSession(1_000)
  await settle()
  expect(phone.auth.getToken()).toBeNull()
  expect([...saved.keys()]).toEqual(['lq.push-release'])
  expect(mockKv.size).toBe(0)
  expect(server.registration?.owner).toBe('ana')

  server.online = true
  server.failing = []
  if (recovery === 'the app restarts') await launch()
  else await phone.returnToApp()
  await settle()
  expect(server.registration).toBeNull()
  expect(saved.size).toBe(0)
  await phone.returnToApp()
  expect(releases).toHaveLength(1)
})

test('an offline sign-out ends push delivery when the connection returns while the app stays open', async () => {
  const { saved, server, launch } = sharedPhone()
  const phone = await launch()
  await phone.auth.signIn('ana', 'password')
  await phone.enable()
  server.online = false
  await phone.store.endSession(1_000)
  await settle()
  await jest.advanceTimersByTimeAsync(120_000)
  expect(server.registration?.owner).toBe('ana')
  server.online = true
  await jest.advanceTimersByTimeAsync(60_000)
  expect(server.registration).toBeNull()
  expect(saved.size).toBe(0)
})

test('a sign-out still ends push delivery after a restart when secure storage refused every write', async () => {
  const { server, launch } = sharedPhone()
  const phone = await launch()
  await phone.auth.signIn('ana', 'password')
  await phone.enable()
  server.refuseWrites = true
  server.online = false
  await phone.store.endSession(1_000)
  await settle()
  expect(phone.auth.getToken()).toBeNull()
  server.refuseWrites = false
  server.online = true
  await launch()
  await settle()
  expect(server.registration).toBeNull()
})

test('a registration whose reply was lost is still released after an offline sign-out', async () => {
  const { server, launch } = sharedPhone()
  const phone = await launch()
  await phone.auth.signIn('ana', 'password')
  server.loseReplies = true
  await phone.enable()
  expect(server.registration?.owner).toBe('ana')
  server.online = false
  await phone.store.endSession(1_000)
  await settle()
  server.online = true
  await phone.returnToApp()
  expect(server.registration).toBeNull()
})

test('the previous learner is released even when the next learner cannot register this phone', async () => {
  const { server, launch } = sharedPhone()
  const phone = await launch()
  await phone.auth.signIn('ana', 'password')
  await phone.enable()
  server.failing = ['DELETE /push/expo', 'DELETE /push/expo/device', 'PUT /push/expo']
  await phone.store.endSession(1_000)
  await phone.auth.signIn('bob', 'password')
  await phone.enable()
  await settle()
  expect(server.registration?.owner).toBe('ana')
  server.failing = ['PUT /push/expo']
  await phone.returnToApp()
  expect(server.registration).toBeNull()
})

test('a late release for the previous learner leaves the next learner registered', async () => {
  const { saved, server, releases, launch } = sharedPhone()
  const phone = await launch()
  await phone.auth.signIn('ana', 'password')
  await phone.enable()
  server.failing = ['DELETE /push/expo', 'DELETE /push/expo/device']
  await phone.store.endSession(1_000)
  await phone.auth.signIn('bob', 'password')
  await phone.enable()
  server.failing = []
  await phone.returnToApp()
  expect(releases).toHaveLength(1)
  expect(server.registration?.owner).toBe('bob')

  await phone.store.endSession(1_000)
  await settle()
  expect(server.registration).toBeNull()
  expect(saved.size).toBe(0)
})
