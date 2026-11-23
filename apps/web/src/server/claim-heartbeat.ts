import { and, eq, inArray, isNull, lt } from 'drizzle-orm'
import type { Db } from '@/db'
import { concepts, topics } from '@/db/schema'
import { retryDb } from '@/server/db-retry'
import { liveConcept } from '@/server/live-concept'

export const STALE_CLAIM_MS = 90_000
export const CALL_GRACE_MS = 30_000
const HEARTBEAT_MS = 25_000

export async function claimConcept(db: Db, conceptId: string, available: 'ready' | 'pending'): Promise<string | null> {
  const token = crypto.randomUUID()
  return retryDb(async () => {
    const [current] = await db.select({ status: concepts.genStatus, at: concepts.genStartedAt, token: concepts.genToken })
      .from(concepts).where(eq(concepts.id, conceptId))
    if (current?.status === 'generating' && current.token === token) return token
    const now = Date.now()
    if (!current || (current.status !== available && !(current.status === 'generating' && (current.at ?? 0) < now - STALE_CLAIM_MS))) return null
    const claimed = await db.update(concepts).set({ genStatus: 'generating', genStartedAt: now, genToken: token })
      .where(and(eq(concepts.id, conceptId), liveConcept(), eq(concepts.genStatus, current.status),
        current.at === null ? isNull(concepts.genStartedAt) : eq(concepts.genStartedAt, current.at)))
      .returning({ id: concepts.id })
    return claimed.length ? token : null
  })
}

export async function releaseStaleClaims(db: Db, now = Date.now()): Promise<void> {
  await db.update(concepts).set({ genStatus: 'ready', genStartedAt: null, genToken: null })
    .where(and(eq(concepts.genStatus, 'generating'), lt(concepts.genStartedAt, now - STALE_CLAIM_MS),
      inArray(concepts.topicId, db.select({ id: topics.id }).from(topics).where(isNull(topics.orgId)))))
}

export function heartbeatClaim(db: Db, conceptId: string, token: string) {
  let pending: Promise<void> = Promise.resolve()
  const owned = () => and(eq(concepts.id, conceptId), eq(concepts.genStatus, 'generating'), eq(concepts.genToken, token))
  const renew = (holdMs = 0) => {
    const run = pending.then(async () => {
      const next = Math.max(Date.now(), Date.now() + holdMs - STALE_CLAIM_MS)
      const renewed = await retryDb(() => db.update(concepts).set({ genStartedAt: next }).where(owned()).returning({ id: concepts.id }))
      if (!renewed.length) throw new Error('Concept generation claim was replaced')
    })
    pending = run.catch(() => {})
    return run
  }
  const timer = setInterval(() => { void renew().catch((e) => console.error('concept heartbeat failed', e)) }, HEARTBEAT_MS)
  return {
    renew,
    owned,
    async stop() {
      clearInterval(timer)
      await pending
    },
  }
}
