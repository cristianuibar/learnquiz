import { tokenFingerprint } from './token-fingerprint'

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
    online: true, outdated: false, failing: [] as string[], loseReplies: false, refuseWrites: false, refuseReads: false, delayRelease: false, delayWrite: false, delayDeletion: false,
    registration: null as { owner: string; credential: string | null } | null,
  }
  const releases: { endpoint: string; credential: string }[] = []
  const delayed: (() => void)[] = []
  const revoked = new Set<string>()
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
    if (route === 'GET /session') return owner ? respond(200, { user: { id: owner, name: owner, isAnonymous: false }, needsDisclosure: false }) : respond(401)
    if (route === 'PUT /push/expo') {
      if (!owner) return respond(401)
      const { outdated } = server
      const write = () => {
        if (!outdated && revoked.has(body.credential)) return false
        server.registration = { owner, credential: outdated ? null : body.credential }
        return true
      }
      if (server.delayWrite) { delayed.push(write); throw new TypeError('Network request failed') }
      if (!write()) return respond(409)
      if (server.loseReplies) throw new TypeError('Network request failed')
      return respond(200, server.outdated ? { subscribed: true } : { subscribed: true, releasable: true })
    }
    if (route === 'DELETE /push/expo') {
      if (!owner) return respond(401)
      const { outdated } = server
      const remove = () => {
        const released = server.registration?.owner === owner && (outdated || server.registration.credential === null)
        if (released) server.registration = null
        return released
      }
      if (server.delayDeletion) { delayed.push(remove); throw new TypeError('Network request failed') }
      const released = remove()
      return respond(200, outdated ? { subscribed: false } : { subscribed: false, released })
    }
    if (route === 'DELETE /push/expo/device') {
      if (server.outdated) return respond(404)
      const deliver = () => {
        revoked.add(body.credential)
        if (body.endpoint === phoneToken && body.credential && body.credential === server.registration?.credential) server.registration = null
      }
      releases.push(body)
      if (server.delayRelease) { delayed.push(deliver); throw new TypeError('Network request failed') }
      deliver()
      return respond(200, { subscribed: false })
    }
    return respond(200)
  }) as unknown as typeof fetch
  const launch = async () => {
    jest.resetModules()
    const secure: jest.Mocked<typeof import('expo-secure-store')> = require('expo-secure-store')
    secure.getItemAsync.mockImplementation(async (key) => {
      if (server.refuseReads && key === 'lq.push-release') throw new Error('Keystore unavailable')
      return saved.get(key) ?? null
    })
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
      open: async () => {
        jest.useRealTimers()
        process.env.RNTL_SKIP_AUTO_CLEANUP = 'true'
        const { render }: typeof import('@testing-library/react-native') = require('@testing-library/react-native')
        const { createElement }: typeof import('react') = require('react')
        await render(createElement(store.SessionProvider, { children: null }))
        await settle()
        ;(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = false
        jest.useFakeTimers({ doNotFake: ['setImmediate'] })
      },
      enable: () => push.enablePush({ notifications, isDevice: true, platform: 'android', projectId: 'project', timezone: 'UTC' }),
      returnToApp: async () => { changeState('active'); await settle() },
    }
  }
  const install = () => {
    saved.set('lq.token', 'token-ana-1')
    saved.set('lq.push-token', phoneToken)
    mockKv.set('lq:push-token', 'true')
    mockKv.set('lq:session', JSON.stringify({ user: { id: 'ana', name: 'ana', isAnonymous: false }, needsDisclosure: false, branding: null, owner: tokenFingerprint('token-ana-1') }))
    server.registration = { owner: 'ana', credential: null }
  }
  return { saved, server, releases, delayed, launch, install }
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

test('an installed phone registers again with a credential once its session is confirmed', async () => {
  const { server, launch, install } = sharedPhone()
  install()
  const phone = await launch()
  await phone.open()
  expect(server.registration).toEqual({ owner: 'ana', credential: expect.any(String) })
  server.online = false
  await phone.store.endSession(1_000)
  await settle()
  server.online = true
  await phone.returnToApp()
  expect(server.registration).toBeNull()
})

test.each([
  { before: 'its learner is known', prepare: () => {} },
  { before: 'no session was ever confirmed on it', prepare: () => { mockKv.delete('lq:session') } },
  { before: 'secure storage refuses every write', prepare: (server: { refuseWrites: boolean }) => { server.refuseWrites = true } },
])('an installed phone signed out offline when $before is released by its own learner only', async ({ prepare }) => {
  const { saved, server, releases, launch, install } = sharedPhone()
  install()
  let phone = await launch()
  prepare(server)
  server.online = false
  await phone.store.endSession(1_000)
  await settle()
  expect(phone.auth.getToken()).toBeNull()

  server.refuseWrites = false
  server.online = true
  phone = await launch()
  await settle()
  await phone.auth.signIn('bob', 'password')
  await phone.open()
  expect(server.registration).toEqual({ owner: 'ana', credential: null })
  await phone.store.endSession(1_000)
  await phone.auth.signIn('ana', 'password')
  await phone.returnToApp()
  await settle()
  expect(server.registration).toBeNull()
  expect(saved.has('lq.push-release')).toBe(false)
  expect(releases).toEqual([])
})

test('a registration that the server did not acknowledge is repeated until it does', async () => {
  const { server, launch } = sharedPhone()
  const phone = await launch()
  await phone.auth.signIn('ana', 'password')
  server.outdated = true
  await phone.enable()
  expect(server.registration).toEqual({ owner: 'ana', credential: null })
  await phone.returnToApp()
  server.outdated = false
  await jest.advanceTimersByTimeAsync(60_000)
  await phone.returnToApp()
  expect(server.registration).toEqual({ owner: 'ana', credential: expect.any(String) })
  server.online = false
  await phone.store.endSession(1_000)
  await settle()
  server.online = true
  await phone.returnToApp()
  expect(server.registration).toBeNull()
})

test.each([
  { reply: 'carried no acknowledgement', loseReplies: false },
  { reply: 'was lost', loseReplies: true },
])('a registration on an outdated server whose reply $reply stays releasable by its learner', async ({ loseReplies }) => {
  const { saved, server, launch } = sharedPhone()
  const phone = await launch()
  await phone.auth.signIn('ana', 'password')
  server.outdated = true
  server.loseReplies = loseReplies
  await phone.enable()
  server.online = false
  await phone.store.endSession(1_000)
  await settle()
  server.outdated = false
  server.online = true
  await phone.returnToApp()
  expect(server.registration).toEqual({ owner: 'ana', credential: null })
  await phone.auth.signIn('ana', 'password')
  await phone.returnToApp()
  await settle()
  expect(server.registration).toBeNull()
  expect(saved.has('lq.push-release')).toBe(false)
})

test('a release that arrives late never removes a newer registration by the same learner', async () => {
  const { server, releases, delayed, launch } = sharedPhone()
  const phone = await launch()
  await phone.auth.signIn('ana', 'password')
  server.loseReplies = true
  await phone.enable()
  const first = server.registration?.credential
  server.loseReplies = false
  server.delayRelease = true
  await phone.returnToApp()
  server.delayRelease = false
  await jest.advanceTimersByTimeAsync(60_000)
  await phone.returnToApp()
  const second = server.registration?.credential
  expect(second).toEqual(expect.any(String))
  expect(second).not.toBe(first)
  await phone.enable()
  const third = server.registration?.credential
  expect(third).not.toBe(second)
  await phone.returnToApp()
  expect(releases.map(({ credential }) => credential)).toEqual([first, first, second])
  expect(delayed).toHaveLength(1)
  delayed.forEach((deliver) => deliver())
  expect(server.registration).toEqual({ owner: 'ana', credential: third })
})

test('a sign-out still ends push delivery while the app stays open when secure storage could not be read', async () => {
  const { saved, server, launch } = sharedPhone()
  const phone = await launch()
  await phone.auth.signIn('ana', 'password')
  await phone.enable()
  server.refuseReads = true
  server.failing = ['DELETE /push/expo']
  await phone.store.endSession(1_000)
  await settle()
  expect(server.registration?.owner).toBe('ana')
  server.refuseReads = false
  await jest.advanceTimersByTimeAsync(60_000)
  expect(server.registration).toBeNull()
  expect(saved.size).toBe(0)
})

test('a learner who signs in over another one is not registered from the earlier marker', async () => {
  const { server, launch, install } = sharedPhone()
  install()
  const phone = await launch()
  await phone.auth.signIn('bob', 'password')
  await phone.returnToApp()
  await phone.open()
  await phone.returnToApp()
  expect(server.registration).toEqual({ owner: 'ana', credential: null })
})

test('a registration written after its release was answered does not come back', async () => {
  const { server, delayed, launch } = sharedPhone()
  const phone = await launch()
  await phone.auth.signIn('ana', 'password')
  server.delayWrite = true
  await phone.enable()
  await phone.store.endSession(1_000)
  await settle()
  expect(delayed).toHaveLength(1)
  delayed.forEach((write) => write())
  expect(server.registration).toBeNull()
})

test.each(['while signed in', 'after the sign-out'])('a credential survives an outdated server that answers %s', async (moment) => {
  const { server, launch } = sharedPhone()
  const phone = await launch()
  await phone.auth.signIn('ana', 'password')
  if (moment === 'while signed in') {
    server.loseReplies = true
    await phone.enable()
    server.loseReplies = false
    server.outdated = true
    server.failing = ['PUT /push/expo']
    await phone.returnToApp()
    server.online = false
    await phone.store.endSession(1_000)
  } else {
    await phone.enable()
    server.outdated = true
    await phone.store.endSession(1_000)
  }
  await settle()
  expect(server.registration).toEqual({ owner: 'ana', credential: expect.any(String) })
  server.online = true
  server.outdated = false
  await jest.advanceTimersByTimeAsync(60_000)
  expect(server.registration).toBeNull()
})

test('an older deletion that arrives late leaves a newer registration in place', async () => {
  const { server, delayed, launch, install } = sharedPhone()
  install()
  const phone = await launch()
  server.delayDeletion = true
  await phone.store.endSession(1_000)
  server.delayDeletion = false
  await phone.auth.signIn('ana', 'password')
  await phone.enable()
  expect(delayed).toHaveLength(1)
  delayed.forEach((remove) => remove())
  expect(server.registration).toEqual({ owner: 'ana', credential: expect.any(String) })
})

test('the phone keeps only its eight newest releases', async () => {
  const { saved, server, launch } = sharedPhone()
  const phone = await launch()
  server.failing = ['DELETE /push/expo/device']
  for (let learner = 1; learner <= 10; learner++) {
    await phone.auth.signIn(`learner${learner}`, 'password')
    await phone.enable()
    await phone.store.endSession(1_000)
  }
  await settle()
  const owners = JSON.parse(saved.get('lq.push-release')!).map(({ owner }: { owner: string }) => owner)
  expect(owners).toEqual([3, 4, 5, 6, 7, 8, 9, 10].map((learner) => `learner${learner}`))
})
