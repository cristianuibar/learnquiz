import { and, eq, inArray, isNull } from 'drizzle-orm'
import type { Db } from '@/db'
import { concepts } from '@/db/schema'
import { retryDb } from '@/server/db-retry'
import { liveConcept } from '@/server/live-concept'

export const STALE_CLAIM_MS = 90_000
const HEARTBEAT_MS = 25_000

// Compare against the observed heartbeat: two joiners cannot both replace the same owner.
export async function claimConcept(db: Db, conceptId: string, available: 'ready' | 'pending'): Promise<number | null> {
  let attempted: number | null = null
  return retryDb(async () => {
    const [current] = await db.select({ status: concepts.genStatus, at: concepts.genStartedAt })
      .from(concepts).where(eq(concepts.id, conceptId))
    if (attempted !== null && current?.status === 'generating' && current.at === attempted) return attempted
    const now = Date.now()
    if (!current || (current.status !== available && !(current.status === 'generating' && (current.at ?? 0) < now - STALE_CLAIM_MS))) return null
    const at = Math.max(now, (current.at ?? 0) + 1)
    attempted = at
    const claimed = await db.update(concepts).set({ genStatus: 'generating', genStartedAt: at })
      .where(and(eq(concepts.id, conceptId), liveConcept(), eq(concepts.genStatus, current.status),
        current.at === null ? isNull(concepts.genStartedAt) : eq(concepts.genStartedAt, current.at)))
      .returning({ id: concepts.id })
    return claimed.length ? at : null
  })
}

export function heartbeatClaim(db: Db, conceptId: string, initialAt: number) {
  let written = [initialAt]
  let pending: Promise<void> = Promise.resolve()
  const owned = () => and(eq(concepts.id, conceptId), eq(concepts.genStatus, 'generating'), inArray(concepts.genStartedAt, written))
  // Serialize interval and between-step updates so they always compare against our latest timestamp.
  const renew = (holdMs = 0) => {
    const run = pending.then(async () => {
      const now = Date.now()
      const next = Math.max(now, now + holdMs - STALE_CLAIM_MS, Math.max(...written) + 1)
      written = [...written, next]
      const renewed = await retryDb(() => db.update(concepts).set({ genStartedAt: next }).where(owned()).returning({ id: concepts.id }))
      if (!renewed.length) throw new Error('Concept generation claim was replaced')
      written = [next]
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
