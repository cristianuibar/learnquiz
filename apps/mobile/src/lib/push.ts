import { Platform } from 'react-native'
import { PUSH_TOKEN_KEY, type PushPermission } from './push-prompt'
import { tokenFingerprint } from './token-fingerprint'

export type EnableResult = 'granted' | 'denied' | 'unavailable'
export type RetryResult = EnableResult | 'idle'
export interface PushNotifications {
  AndroidImportance: { HIGH: unknown }
  AndroidNotificationVisibility: { PUBLIC: unknown }
  setNotificationChannelAsync(id: string, channel: {
    name: string; importance: unknown; lockscreenVisibility: unknown
  }): Promise<unknown>
  requestPermissionsAsync(): Promise<{ status: string }>
  getPermissionsAsync(): Promise<{ status: string }>
  getExpoPushTokenAsync(options: { projectId: string }): Promise<{ data: unknown }>
}
export interface PushSecureStore {
  getItemAsync(key: string): Promise<string | null>
  setItemAsync(key: string, value: string): Promise<void>
  deleteItemAsync(key: string): Promise<void>
}
export interface PushStore {
  getJSON<T>(key: string): Promise<T | null>
  setJSON(key: string, value: unknown): Promise<void>
  remove?(key: string): Promise<void>
}
export interface PushDeps {
  notifications?: PushNotifications
  isDevice?: boolean
  platform?: string
  projectId?: string | null
  secure?: PushSecureStore
  store?: PushStore
  putExpoToken?: (body: { token: string; timezone: string; credential: string }) => Promise<unknown>
  deleteExpoToken?: (body: { endpoint: string }, timeoutMs: number) => Promise<unknown>
  getAuthToken?: () => string | null
  timezone?: string
}
export interface PushState {
  permission: PushPermission
  registered: boolean
  token: string | null
}

// SecureStore forbids colons. Only a non-secret registration marker goes in kv
// under Summary's existing key: true when confirmed, { pending: true } for retry.
export const PUSH_SECURE_KEY = PUSH_TOKEN_KEY.replace(/:/g, '.')
export const PUSH_CHANNEL_ID = 'questions'
const PUSH_RELEASE_KEY = 'lq.push-release'
const ENABLE_TIMEOUT_MS = 15_000
const MAX_FOREGROUND_RETRIES = 3
const RETRY_WINDOW_MS = 60 * 60_000
const RETRY_BACKOFF_MS = 15_000
const MAX_RELEASE_BACKOFF_MS = 60_000
let generation = 0
let cachedToken: string | null | undefined
// Keep only in memory after a 401; local storage still clears immediately.
let unregisterToken: { endpoint: string; userId: string | null } | null = null
let pushUserId: string | null = null
let writes: Promise<unknown> = Promise.resolve()
const registrations = new Set<Promise<unknown>>()
type Release = { endpoint: string; credential: string; session: string }
let releasing: Promise<void> = Promise.resolve()
let releaseTimer: ReturnType<typeof setTimeout> | undefined
let releaseFailures = 0

function persist<T>(task: () => Promise<T>): Promise<T> {
  const next = writes.then(task, task)
  writes = next.catch(() => undefined)
  return next
}
function store(deps: PushDeps): PushStore { return deps.store ?? require('./kv') }
function secure(deps: PushDeps): PushSecureStore { return deps.secure ?? require('expo-secure-store') }
function projectId(deps: PushDeps): string | null {
  const id = deps.projectId === undefined
    ? require('expo-constants').default?.expoConfig?.extra?.eas?.projectId
    : deps.projectId
  // An iOS simulator cannot get a push token, but an Android emulator with Google Play
  // services can, so only iOS needs a physical device.
  const device = deps.isDevice ?? require('expo-device').isDevice
  const android = (deps.platform ?? Platform.OS) === 'android'
  return (device || android) && typeof id === 'string' && id ? id : null
}
function authToken(deps: PushDeps): string | null {
  return deps.getAuthToken ? deps.getAuthToken() : require('./auth').getToken()
}
function timezone(deps: PushDeps): string {
  try { return deps.timezone ?? Intl.DateTimeFormat().resolvedOptions().timeZone ?? 'UTC' }
  catch { return 'UTC' }
}
function enrolled(marker: unknown): boolean {
  return marker === true || (!!marker && typeof marker === 'object' && (marker as { pending?: unknown }).pending === true)
}
async function readReleases(deps: PushDeps): Promise<Release[]> {
  const raw = await secure(deps).getItemAsync(PUSH_RELEASE_KEY)
  if (!raw) return []
  try {
    const saved: unknown = JSON.parse(raw)
    return Array.isArray(saved) ? saved : []
  } catch { return [] }
}
function heldBy(release: Release | undefined, bearer: string | null): release is Release {
  return !!release && bearer != null && release.session === tokenFingerprint(bearer)
}
function holdRelease(deps: PushDeps, endpoint: string, bearer: string): Promise<string> {
  return persist(async () => {
    const saved = await readReleases(deps)
    const last = saved.at(-1)
    if (heldBy(last, bearer) && last.endpoint === endpoint) return last.credential
    const credential: string = require('expo').uuid.v4()
    await secure(deps).setItemAsync(PUSH_RELEASE_KEY, JSON.stringify([...saved, { endpoint, credential, session: tokenFingerprint(bearer) }]))
    return credential
  })
}
function dropReleases(deps: PushDeps, done: (release: Release) => boolean): Promise<void> {
  return persist(async () => {
    const saved = await readReleases(deps)
    const left = saved.filter((release) => !done(release))
    if (left.length === saved.length) return
    if (left.length) await secure(deps).setItemAsync(PUSH_RELEASE_KEY, JSON.stringify(left))
    else await secure(deps).deleteItemAsync(PUSH_RELEASE_KEY)
  })
}
function current(deps: PushDeps, gen: number, bearer: string | null): boolean {
  return generation === gen && bearer != null && authToken(deps) === bearer
}
async function removeMarker(deps: PushDeps): Promise<void> {
  try { await store(deps).remove?.(PUSH_TOKEN_KEY) } catch { /* Best effort on logout. */ }
}
async function forget(deps: PushDeps, hadToken: boolean, keepForUnregister = false, userId: string | null = pushUserId): Promise<void> {
  await persist(async () => {
    // A native write may have finished while cleanup waited for this queue.
    let shouldDelete = hadToken || cachedToken != null
    try { shouldDelete ||= enrolled(await store(deps).getJSON<unknown>(PUSH_TOKEN_KEY)) }
    catch { /* Continue with what is already known. */ }
    if (shouldDelete) {
      if (keepForUnregister) {
        rememberForUnregister(userId, cachedToken)
        try { rememberForUnregister(userId, await secure(deps).getItemAsync(PUSH_SECURE_KEY)) }
        catch { /* Keep any endpoint already known in memory. */ }
      }
      try { await secure(deps).deleteItemAsync(PUSH_SECURE_KEY) } catch { /* Logout still completes. */ }
    }
    cachedToken = null
    await removeMarker(deps)
  })
}
// Called for a confirmed session and before publishing a sign-in bearer. An
// endpoint survives token renewal only for the same learner. One retained by a
// cold 401 before any session was saved has no known owner (no lq:session, so no
// token fingerprint either). Dropping it would leave its server subscription
// forever, so the next confirmed learner takes it and unregisters it at sign-out.
// That DELETE is scoped to the bearer's own user on the server, so it cannot
// remove another learner's subscription. A sign-in with no confirmed learner
// still drops it.
export function setPushUser(userId: string | null): void {
  if (unregisterToken && unregisterToken.userId === null && userId !== null) unregisterToken = { ...unregisterToken, userId }
  if (unregisterToken && (userId === null || unregisterToken.userId !== userId)) unregisterToken = null
  if (pushUserId !== null && pushUserId !== userId) {
    generation++
    cachedToken = null
  }
  pushUserId = userId
}

function rememberForUnregister(userId: string | null, endpoint: string | null | undefined): void {
  if (endpoint) unregisterToken = { endpoint, userId }
}
async function postToken(deps: PushDeps, token: string): Promise<void> {
  rememberForUnregister(pushUserId, token)
  const gen = generation
  const bearer = authToken(deps)
  const request = (async () => {
    const credential = bearer && await holdRelease(deps, token, bearer)
    if (!credential || !current(deps, gen, bearer)) throw new Error('The session changed before registration.')
    const body = { token, timezone: timezone(deps), credential }
    if (deps.putExpoToken) await deps.putExpoToken(body)
    else await require('./api').api('/push/expo', { method: 'PUT', body, timeoutMs: 5_000 })
  })()
  registrations.add(request)
  try { await request } finally { registrations.delete(request) }
}
async function confirm(deps: PushDeps, gen: number, bearer: string | null): Promise<void> {
  await persist(async () => {
    if (current(deps, gen, bearer)) await store(deps).setJSON(PUSH_TOKEN_KEY, true)
  }).catch(() => undefined) // Pending remains durable if confirmation cannot be written.
}

async function fetchAndSaveToken(deps: PushDeps, gen: number, bearer: string | null, signal?: AbortSignal): Promise<string | null> {
  const id = projectId(deps)
  if (!id) return null
  const notifications: PushNotifications = deps.notifications ?? require('expo-notifications')
  const { data: token } = await notifications.getExpoPushTokenAsync({ projectId: id })
  if (typeof token !== 'string' || !token || signal?.aborted || !current(deps, gen, bearer)) return null
  await persist(async () => {
    if (signal?.aborted || !current(deps, gen, bearer)) return
    await secure(deps).setItemAsync(PUSH_SECURE_KEY, token)
    cachedToken = token
  })
  return !signal?.aborted && current(deps, gen, bearer) ? token : null
}

async function beforeDeadline<T extends RetryResult>(run: (signal: AbortSignal) => Promise<T>): Promise<T | 'unavailable'> {
  const controller = new AbortController()
  let timer: ReturnType<typeof setTimeout> | undefined
  const deadline = new Promise<'unavailable'>((resolve) => {
    timer = setTimeout(() => {
      controller.abort()
      resolve('unavailable')
    }, ENABLE_TIMEOUT_MS)
  })
  try { return await Promise.race([run(controller.signal), deadline]) }
  finally { clearTimeout(timer) }
}

export async function enablePush(deps: PushDeps = {}): Promise<EnableResult> {
  const gen = generation
  return beforeDeadline((signal) => enableBeforeDeadline(deps, gen, signal))
}

async function enableBeforeDeadline(deps: PushDeps, gen: number, signal: AbortSignal): Promise<EnableResult> {
  try {
    if (!projectId(deps)) return 'unavailable'
    const bearer = authToken(deps)
    const notifications: PushNotifications = deps.notifications ?? require('expo-notifications')
    await notifications.setNotificationChannelAsync(PUSH_CHANNEL_ID, {
      name: 'Questions',
      importance: notifications.AndroidImportance.HIGH,
      lockscreenVisibility: notifications.AndroidNotificationVisibility.PUBLIC,
    })
    if (generation !== gen) return 'granted'
    if (signal.aborted) return 'unavailable'
    const permission = await notifications.requestPermissionsAsync()
    if (permission.status !== 'granted') return 'denied'
    if (!current(deps, gen, bearer)) return 'granted'
    // Permission is already granted even if FCM cannot produce a token yet.
    // Persist that intent before token acquisition so foreground can recover it.
    await persist(async () => {
      if (!current(deps, gen, bearer)) return
      await store(deps).setJSON(PUSH_TOKEN_KEY, { pending: true })
    })
    if (!current(deps, gen, bearer)) return 'granted'
    // A late permission grant still records intent, but only foreground retries
    // may continue the registration after this screen's deadline has expired.
    if (signal.aborted) return 'unavailable'
    const token = await fetchAndSaveToken(deps, gen, bearer, signal)
    if (!token) return 'unavailable'
    try { await postToken(deps, token) }
    catch { return 'granted' } // The pending token survives offline for foreground retry.
    await confirm(deps, gen, bearer)
    return 'granted'
  } catch {
    return 'unavailable'
  }
}

export async function pushStatus(deps: PushDeps = {}): Promise<PushState> {
  const gen = generation
  let permission: PushPermission = 'undetermined'
  let token: string | null = null
  try {
    const notifications: PushNotifications = deps.notifications ?? require('expo-notifications')
    const status = (await notifications.getPermissionsAsync()).status
    if (status === 'granted' || status === 'denied' || status === 'undetermined') permission = status
  } catch { /* Native permission lookup may be unavailable. */ }
  try { token = await secure(deps).getItemAsync(PUSH_SECURE_KEY) } catch { /* Treat unreadable as absent. */ }
  if (generation !== gen) token = null
  else if (token) cachedToken = token
  return { permission, registered: token != null, token }
}

type PendingRetry = { pending: true; attempts: number; resetAt: number; networkFailures: number; retryAt: number }

export async function retryPendingPush(deps: PushDeps = {}): Promise<RetryResult> {
  const gen = generation
  return beforeDeadline((signal) => retryBeforeDeadline(deps, gen, signal))
}

async function retryBeforeDeadline(deps: PushDeps, gen: number, signal: AbortSignal): Promise<RetryResult> {
  try {
    const bearer = authToken(deps)
    if (!bearer) return 'idle'
    const live = () => !signal.aborted && current(deps, gen, bearer)
    const retry = await persist(async () => {
      if (!live()) return null
      const marker = await store(deps).getJSON<Partial<PendingRetry> | true>(PUSH_TOKEN_KEY)
      if (!enrolled(marker) || (marker === true && heldBy((await readReleases(deps)).at(-1), bearer))) return null
      const pending = marker as Partial<PendingRetry>
      const number = (value: unknown) => typeof value === 'number' && Number.isFinite(value) ? Math.max(0, value) : 0
      const now = Date.now()
      // Old markers have no window; start a fresh budget on migration.
      const resetAt = number(pending.resetAt) || now
      const attempts = resetAt <= now ? 0 : Math.floor(number(pending.attempts))
      if (number(pending.retryAt) > now) return null
      const token = await secure(deps).getItemAsync(PUSH_SECURE_KEY)
      if (!live() || (!token && attempts >= MAX_FOREGROUND_RETRIES)) return null
      const next: PendingRetry = {
        pending: true,
        // Only native token acquisition consumes the bounded budget. A cached
        // token can keep retrying PUT after arbitrarily many offline foregrounds.
        attempts: token ? 0 : attempts + 1,
        resetAt: resetAt <= now ? now + RETRY_WINDOW_MS : resetAt,
        networkFailures: number(pending.networkFailures),
        retryAt: 0,
      }
      await store(deps).setJSON(PUSH_TOKEN_KEY, next)
      return { token, marker: next }
    })
    if (!retry || !live()) return 'idle'
    let token = retry.token
    if (!token) token = await fetchAndSaveToken(deps, gen, bearer, signal)
    if (!token || !live()) return 'unavailable'
    cachedToken = token
    // A working token resets native failures, regardless of network availability.
    const marker = { ...retry.marker, attempts: 0, resetAt: Date.now() + RETRY_WINDOW_MS }
    await persist(async () => {
      if (live()) await store(deps).setJSON(PUSH_TOKEN_KEY, marker)
    })
    if (!live()) return 'idle'
    try { await postToken(deps, token) }
    catch {
      await persist(async () => {
        if (!live()) return
        const networkFailures = marker.networkFailures + 1
        await store(deps).setJSON(PUSH_TOKEN_KEY, {
          ...marker, networkFailures,
          retryAt: Date.now() + Math.min(15 * 60_000, RETRY_BACKOFF_MS * 2 ** Math.min(networkFailures - 1, 6)),
        })
      })
      return 'granted'
    }
    if (live()) await confirm(deps, gen, bearer)
    return 'granted'
  } catch {
    return 'unavailable'
  }
}

type ForegroundSource = {
  addEventListener(event: 'change', listener: (state: string) => void): { remove(): void }
}

// auth imports this at startup, so a pending registration also retries after restart.
export function observePushForeground(
  source: ForegroundSource = require('react-native').AppState,
  deps: PushDeps = {},
): { remove(): void } {
  let retrying = false
  return source.addEventListener('change', (state) => {
    void releasePush(deps)
    if (state !== 'active' || retrying) return
    retrying = true
    void retryPendingPush(deps).finally(() => { retrying = false })
  })
}

export function releasePush(deps: PushDeps = {}): Promise<void> {
  releasing = releasing.then(() => sendReleases(deps)).catch(() => undefined)
  return releasing
}

async function sendReleases(deps: PushDeps): Promise<void> {
  clearTimeout(releaseTimer)
  await Promise.allSettled([...registrations])
  await writes
  const saved = await readReleases(deps)
  if (!saved.length) return
  const bearer = deps.getAuthToken ? deps.getAuthToken() : await require('./auth').loadToken()
  const due = saved.filter((release, index) => index < saved.length - 1 || !heldBy(release, bearer))
  let failed = false
  for (const { endpoint, credential } of due) {
    try {
      await require('./api').api('/push/expo/device', { method: 'DELETE', body: { endpoint, credential }, timeoutMs: 5_000 })
      await dropReleases(deps, (release) => release.credential === credential)
    } catch { failed = true }
  }
  releaseFailures = failed ? releaseFailures + 1 : 0
  if (failed) {
    const delay = Math.min(MAX_RELEASE_BACKOFF_MS, RETRY_BACKOFF_MS * 2 ** (releaseFailures - 1))
    releaseTimer = setTimeout(() => { void releasePush(deps) }, delay)
  }
}

// A synchronous empty result preserves immediate logout when storage is absent.
// Otherwise auth awaits this before clearing its bearer, including a cold restart.
export function unregisterPush(deps: PushDeps = {}): Promise<void> | null {
  const userId = pushUserId
  // Ownership follows the learner across renewed bearers, never the token.
  if (unregisterToken && unregisterToken.userId !== pushUserId) unregisterToken = null
  const knownToken = cachedToken ?? unregisterToken?.endpoint ?? cachedToken
  generation++
  cachedToken = null
  if (knownToken === null) return null
  let marker: Promise<unknown>
  try { marker = store(deps).getJSON<unknown>(PUSH_TOKEN_KEY) }
  catch { return null }
  return (async () => {
    let endpoint = knownToken ?? null
    let deleted = false
    try {
      const enrolledHere = enrolled(await marker)
      // Finish an already sent PUT before DELETE so it cannot recreate the row.
      await Promise.allSettled([...registrations])
      await writes
      if (!endpoint && enrolledHere) endpoint = await secure(deps).getItemAsync(PUSH_SECURE_KEY)
      const bearer = authToken(deps)
      if (endpoint && pushUserId === userId && bearer) {
        try {
          const body = { endpoint }
          if (deps.deleteExpoToken) await deps.deleteExpoToken(body, 5_000)
          else await require('./api').api('/push/expo', { method: 'DELETE', body, timeoutMs: 5_000 })
          deleted = true
          await dropReleases(deps, (release) => release.endpoint === endpoint && heldBy(release, bearer))
        } catch { /* Server failure never prevents local logout. */ }
      }
      await forget(deps, enrolledHere || endpoint != null)
    } catch {
      await forget(deps, endpoint != null)
    } finally {
      if (deleted && unregisterToken?.endpoint === endpoint) unregisterToken = null
    }
  })()
}

// Network-free, so a registration/DELETE 401 cannot deadlock its own cleanup.
export async function clearPushLocal(deps: PushDeps = {}): Promise<void> {
  const knownToken = cachedToken
  let userId = pushUserId
  rememberForUnregister(userId, knownToken)
  generation++
  cachedToken = null
  let hadToken = knownToken != null
  try { hadToken ||= enrolled(await store(deps).getJSON<unknown>(PUSH_TOKEN_KEY)) }
  catch { /* Missing or unreadable storage must not block auth cleanup. */ }
  // Cold startup may not have rendered SessionProvider yet. Capture the last
  // confirmed learner before auth erases lq:session, even though its bearer is
  // already null. Only the endpoint and learner id remain, in memory.
  if (userId === null) {
    try {
      const saved = await store(deps).getJSON<{ user?: { id?: unknown } }>('lq:session')
      if (typeof saved?.user?.id === 'string') userId = saved.user.id
    } catch { /* An unknown owner cannot be reassigned on the next sign-in. */ }
  }
  await forget(deps, hadToken, true, userId)
}
