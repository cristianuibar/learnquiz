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
  putExpoToken?: (body: { token: string; timezone: string; credential: string }) => Promise<{ releasable?: unknown } | null>
  deleteExpoToken?: (body: { endpoint: string }, timeoutMs: number) => Promise<{ released?: unknown } | null>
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
type Release = { endpoint: string; session: string | null; owner: string | null; credential?: string; acknowledged?: boolean }
type Registration = Release & { credential: string }
let releasing: Promise<void> = Promise.resolve()
let releaseTimer: ReturnType<typeof setTimeout> | undefined
let releaseFailures = 0
let recovering = false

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
function heldBy(release: Release, bearer: string | null): boolean {
  return bearer != null && release.session === tokenFingerprint(bearer)
}
function isRegistration(release: Release): release is Registration {
  return release.credential !== undefined
}
function liveRegistration(saved: Release[], bearer: string | null): Registration | undefined {
  return saved.filter(isRegistration).filter((release) => heldBy(release, bearer)).at(-1)
}
async function savedLearner(deps: PushDeps): Promise<string | null> {
  try {
    const saved = await store(deps).getJSON<{ user?: { id?: unknown } }>('lq:session')
    return typeof saved?.user?.id === 'string' ? saved.user.id : null
  } catch { return null }
}
function updateReleases(deps: PushDeps, change: (saved: Release[]) => Release[]): Promise<void> {
  return persist(async () => {
    const saved = await readReleases(deps)
    const next = change(saved)
    if (JSON.stringify(next) === JSON.stringify(saved)) return
    if (next.length) await secure(deps).setItemAsync(PUSH_RELEASE_KEY, JSON.stringify(next))
    else await secure(deps).deleteItemAsync(PUSH_RELEASE_KEY)
  })
}
async function holdRegistration(deps: PushDeps, endpoint: string, bearer: string, owner: string | null): Promise<string> {
  const credential: string = require('expo').uuid.v4()
  await updateReleases(deps, (saved) => [...saved, { endpoint, session: tokenFingerprint(bearer), owner, credential }])
  return credential
}
function acknowledge(deps: PushDeps, endpoint: string): Promise<void> {
  return updateReleases(deps, (saved) => saved
    .filter((release) => isRegistration(release) || release.endpoint !== endpoint)
    .map((release) => release.endpoint === endpoint ? { ...release, acknowledged: true } : release))
}
function settleCredential(deps: PushDeps, credential: string): Promise<void> {
  return updateReleases(deps, (saved) => saved.flatMap((release) => {
    if (release.credential !== credential) return [release]
    const { endpoint, session, owner, acknowledged } = release
    const known = saved.some((other) => !isRegistration(other) && other.endpoint === endpoint && other.owner === owner)
    return acknowledged || known ? [] : [{ endpoint, session, owner }]
  }))
}
async function releaseCredential(deps: PushDeps, { endpoint, credential }: Registration): Promise<void> {
  await require('./api').api('/push/expo/device', { method: 'DELETE', body: { endpoint, credential }, timeoutMs: 5_000 })
  await settleCredential(deps, credential)
}
function current(deps: PushDeps, gen: number, bearer: string | null): boolean {
  return generation === gen && bearer != null && authToken(deps) === bearer
}
async function removeMarker(deps: PushDeps): Promise<void> {
  try { await store(deps).remove?.(PUSH_TOKEN_KEY) } catch { /* Best effort on logout. */ }
}
async function keepLegacy(deps: PushDeps, owner: string | null): Promise<void> {
  const endpoint = await secure(deps).getItemAsync(PUSH_SECURE_KEY)
  if (!endpoint) return
  const saved = await readReleases(deps)
  if (saved.some((release) => release.endpoint === endpoint)) return
  await secure(deps).setItemAsync(PUSH_RELEASE_KEY, JSON.stringify([...saved, { endpoint, session: null, owner }]))
}
async function forget(deps: PushDeps, hadToken: boolean, keepForUnregister = false, userId: string | null = pushUserId, deleted = false): Promise<void> {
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
      try {
        if (!deleted) await keepLegacy(deps, userId)
        await secure(deps).deleteItemAsync(PUSH_SECURE_KEY)
      } catch { /* Logout still completes. */ }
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
    if (!bearer) throw new Error('Sign in before registration.')
    const owner = pushUserId ?? await savedLearner(deps)
    const unsettled = (await readReleases(deps)).filter(isRegistration)
      .filter((release) => heldBy(release, bearer) && release.endpoint === token && !release.acknowledged)
    for (const release of unsettled) {
      try { await releaseCredential(deps, release) }
      catch (error) {
        if ((error as { status?: unknown }).status !== 404) throw error
        await settleCredential(deps, release.credential)
      }
    }
    if (!current(deps, gen, bearer)) throw new Error('The session changed before registration.')
    const credential = await holdRegistration(deps, token, bearer, owner)
    if (!current(deps, gen, bearer)) throw new Error('The session changed before registration.')
    const body = { token, timezone: timezone(deps), credential }
    const reply: { releasable?: unknown } | null = deps.putExpoToken ? await deps.putExpoToken(body)
      : await require('./api').api('/push/expo', { method: 'PUT', body, timeoutMs: 5_000 })
    if (reply?.releasable !== true) {
      await settleCredential(deps, credential)
      throw new Error('The server did not acknowledge the release credential.')
    }
    await acknowledge(deps, token)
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
      if (!enrolled(marker)) return null
      if (marker === true) {
        if (liveRegistration(await readReleases(deps), bearer)?.acknowledged) return null
        if (pushUserId === null || await savedLearner(deps) !== pushUserId) return null
      }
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
  return source.addEventListener('change', (state) => {
    if (state === 'active') recoverPush(deps)
    else void releasePush(deps)
  })
}

export function recoverPush(deps: PushDeps = {}): void {
  void releasePush(deps)
  if (recovering) return
  recovering = true
  void retryPendingPush(deps).finally(() => { recovering = false })
}

export function releasePush(deps: PushDeps = {}): Promise<void> {
  releasing = releasing.then(async () => {
    clearTimeout(releaseTimer)
    const settled = await sendReleases(deps).catch(() => false)
    releaseFailures = settled ? 0 : releaseFailures + 1
    if (settled) return
    const delay = Math.min(MAX_RELEASE_BACKOFF_MS, RETRY_BACKOFF_MS * 2 ** (releaseFailures - 1))
    releaseTimer = setTimeout(() => { void releasePush(deps) }, delay)
  })
  return releasing
}

async function sendReleases(deps: PushDeps): Promise<boolean> {
  await Promise.allSettled([...registrations])
  await writes
  const endpoint = await secure(deps).getItemAsync(PUSH_SECURE_KEY)
  if (!endpoint && !(await readReleases(deps)).length) return true
  const bearer = deps.getAuthToken ? deps.getAuthToken() : await require('./auth').loadToken()
  if (endpoint && !bearer) {
    await persist(async () => {
      if (authToken(deps)) return
      await keepLegacy(deps, null)
      await secure(deps).deleteItemAsync(PUSH_SECURE_KEY)
    })
  }
  const saved = await readReleases(deps)
  let settled = true
  for (const release of saved) {
    const signedIn = authToken(deps)
    const live = liveRegistration(saved, signedIn)
    if (heldBy(release, signedIn) && (release === live || !live?.acknowledged)) continue
    try {
      if (isRegistration(release)) await releaseCredential(deps, release)
      else await releaseLegacy(deps, release, signedIn)
    } catch { settled = false }
  }
  return settled
}

async function releaseLegacy(deps: PushDeps, legacy: Release, bearer: string | null): Promise<void> {
  const userId = pushUserId
  if (!bearer || !userId || (legacy.owner !== null && legacy.owner !== userId)) return
  const reply: { released?: unknown } | null = await require('./api').api('/push/expo', {
    method: 'DELETE', body: { endpoint: legacy.endpoint, legacyOnly: true }, timeoutMs: 5_000,
  })
  if (legacy.owner !== userId && reply?.released !== true) return
  await updateReleases(deps, (saved) => saved.filter((release) =>
    isRegistration(release) || release.endpoint !== legacy.endpoint || release.owner !== legacy.owner))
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
          const reply = deps.deleteExpoToken ? await deps.deleteExpoToken(body, 5_000)
            : await require('./api').api('/push/expo', { method: 'DELETE', body, timeoutMs: 5_000 })
          deleted = true
          await updateReleases(deps, (saved) => saved.filter((release) => release.endpoint !== endpoint || !(heldBy(release, bearer)
            || (!isRegistration(release) && (release.owner === null ? reply?.released === true : release.owner === userId)))))
        } catch { /* Server failure never prevents local logout. */ }
      }
      await forget(deps, enrolledHere || endpoint != null, false, userId ?? await savedLearner(deps), deleted)
    } catch {
      await forget(deps, endpoint != null, false, userId ?? await savedLearner(deps), deleted)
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
  userId ??= await savedLearner(deps)
  await forget(deps, hadToken, true, userId)
}
