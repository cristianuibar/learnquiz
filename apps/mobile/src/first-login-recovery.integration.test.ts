import { act, fireEvent, renderRouter, screen } from 'expo-router/testing-library'
import { offlineTitle, todayError } from '@learnquiz/api/system-copy'
import { todayFixtures, todayView } from '@learnquiz/api/today'
import { getToken, signOut } from './lib/auth'
import { REACHABILITY_INTERVAL_MS } from './lib/reachability'

const Native: typeof import('react-native') = require('react-native')

jest.mock('expo-secure-store', () => {
  const values = new Map<string, string>()
  return {
    getItemAsync: async (key: string) => values.get(key) ?? null,
    setItemAsync: async (key: string, value: string) => { values.set(key, value) },
    deleteItemAsync: async (key: string) => { values.delete(key) },
  }
})
jest.mock('expo-sqlite/kv-store', () => {
  const values = new Map<string, string>()
  return { AsyncStorage: {
    getItemAsync: async (key: string) => values.get(key) ?? null,
    setItemAsync: async (key: string, value: string) => { values.set(key, value) },
    removeItemAsync: async (key: string) => values.delete(key),
    getAllKeysAsync: async () => [...values.keys()],
  } }
})
jest.mock('expo-image', () => ({ Image: () => null }))
jest.mock('@expo-google-fonts/inter', () => ({ useFonts: () => [true, null] }))
jest.mock('expo-splash-screen', () => ({ preventAutoHideAsync: jest.fn(), hideAsync: jest.fn() }))
jest.mock('expo-notifications', () => ({
  DEFAULT_ACTION_IDENTIFIER: 'expo.modules.notifications.actions.DEFAULT',
  getLastNotificationResponseAsync: async () => null,
  addNotificationResponseReceivedListener: () => ({ remove: () => {} }),
  setNotificationHandler: () => {},
}))
jest.mock('react-native-gesture-handler', () => ({ GestureHandlerRootView: 'View' }))
jest.mock('react-native-keyboard-controller', () => ({
  KeyboardProvider: 'View',
  KeyboardAvoidingView: require('react-native').View,
  KeyboardAwareScrollView: require('react-native').ScrollView,
  useKeyboardState: () => false,
}))
jest.mock('expo-router/build/toolbar/native', () => ({ RouterToolbarHost: 'View', RouterToolbarItem: 'View' }))
jest.mock(require.resolve('expo-glass-effect', { paths: [require.resolve('expo-router')] }), () => ({
  GlassView: 'View', isLiquidGlassAvailable: () => false, isGlassEffectAPIAvailable: () => false,
}))
jest.mock('expo-constants', () => ({
  __esModule: true, default: { executionEnvironment: 'standalone', expoConfig: { scheme: 'learnquiz' } },
}))

const hero = todayView(todayFixtures.normal, new Date()).hero
if (hero.kind !== 'normal') throw new Error('Expected normal fixture')
const planTitle = hero.title

let connected: boolean
let sessionStatus: number
let needsDisclosure: boolean
const reply = (data: unknown, status = 200, token: string | null = null) => ({
  ok: status === 200, status, text: async () => JSON.stringify(data),
  headers: { get: (name: string) => (name === 'set-auth-token' ? token : null) },
}) as unknown as Response

globalThis.fetch = jest.fn(async (input: RequestInfo | URL) => {
  const path = new URL(String(input)).pathname
  if (path === '/api/auth/sign-in/email') return reply({}, 200, 'token-a')
  if (path === '/api/v1/auth/capabilities') return reply({ facebook: false })
  if (path === '/api/auth/sign-out') return reply({})
  if (!connected) throw new TypeError('Network request failed')
  if (path === '/manifest.webmanifest') return reply(null)
  if (path === '/api/v1/session') {
    return sessionStatus === 200
      ? reply({ user: { id: 'user-a', name: 'Ana', isAnonymous: false }, needsDisclosure })
      : reply({ error: 'Service unavailable' }, sessionStatus)
  }
  if (path === '/api/v1/branding') return reply(null)
  if (path === '/api/v1/today') return reply(todayFixtures.normal)
  return reply({ error: 'Not found' }, 404)
}) as typeof fetch

const requests = (path: string) =>
  jest.mocked(fetch).mock.calls.filter(([input]) => new URL(String(input)).pathname === path).length
const advance = (ms: number) => act(async () => { await jest.advanceTimersByTimeAsync(ms) })

beforeEach(async () => {
  require('react-native-reanimated').useReducedMotion = () => true
  await signOut()
  connected = true
  sessionStatus = 200
  needsDisclosure = false
  jest.mocked(fetch).mockClear()
})
afterEach(() => { jest.useRealTimers(); jest.restoreAllMocks() })

async function firstSignIn() {
  const navigation = await renderRouter('src/app', { initialUrl: '/sign-in' })
  await navigation
  jest.useFakeTimers()
  await fireEvent.changeText(screen.getByLabelText('Email'), 'ana@example.com')
  await fireEvent.changeText(screen.getByLabelText('Password'), 'password')
  await fireEvent.press(screen.getByRole('button', { name: 'Sign in' }))
  await advance(100)
  expect(getToken()).toBe('token-a')
  expect(navigation.getPathname()).toBe('/today')
  expect(requests('/api/v1/today')).toBe(0)
  return navigation
}

test.each([
  ['opens the plan', false, '/today', planTitle],
  ['opens the disclosure', true, '/welcome', 'Before you start'],
])('a first sign-in without signal %s once the connection returns in the foreground', async (_name, disclosure, path, text) => {
  connected = false
  needsDisclosure = disclosure
  const navigation = await firstSignIn()
  expect(screen.getByText(offlineTitle)).toBeOnTheScreen()
  expect(screen.getByRole('button', { name: 'Try again' })).toBeEnabled()

  connected = true
  await advance(REACHABILITY_INTERVAL_MS)
  await advance(100)
  expect(navigation.getPathname()).toBe(path)
  expect(screen.getByText(text)).toBeOnTheScreen()
  expect(screen.queryByText(offlineTitle)).toBeNull()
  expect(getToken()).toBe('token-a')
})

test('a first sign-in with a failing session lookup offers a retry that opens the plan', async () => {
  sessionStatus = 503
  await firstSignIn()
  expect(screen.getByText(todayError)).toBeOnTheScreen()

  const lookups = requests('/api/v1/session')
  await advance(REACHABILITY_INTERVAL_MS * 3)
  expect(requests('/api/v1/session')).toBe(lookups)

  await fireEvent.press(screen.getByRole('button', { name: 'Try again' }))
  await advance(100)
  expect(requests('/api/v1/session')).toBe(lookups + 1)
  expect(screen.getByText(todayError)).toBeOnTheScreen()

  sessionStatus = 200
  jest.spyOn(Native, 'findNodeHandle').mockReturnValue(42)
  const focus = jest.spyOn(Native.AccessibilityInfo, 'setAccessibilityFocus').mockImplementation(() => {})
  await fireEvent.press(screen.getByRole('button', { name: 'Try again' }))
  await advance(100)
  expect(focus).toHaveBeenCalledTimes(1)
  expect(screen.getByText(planTitle)).toBeOnTheScreen()
  expect(screen.queryByText(todayError)).toBeNull()
})
