import serverEntry from '@tanstack/react-start/server-entry'
import { drainConceptQueue } from '@/server/concept-gen'
import { releaseStaleClaims } from '@/server/helpers'
import { deleteOldRevocations, sendDuePushes } from '@/server/push/schedule'

export default {
  fetch(request) {
    return serverEntry.fetch(request)
  },
  async queue() {},
  scheduled(controller, _env, ctx) {
    ctx.waitUntil(releaseStaleClaims().catch((e) => console.error('stale claim release failed', e)))
    ctx.waitUntil(deleteOldRevocations(controller.scheduledTime).catch((e) => console.error('push revocation cleanup failed', e)))
    ctx.waitUntil(drainConceptQueue())
    // The cron ticks every minute for the concept drain; learning pushes go out on the quarter hour.
    if (new Date(controller.scheduledTime).getUTCMinutes() % 15 === 0) ctx.waitUntil(sendDuePushes(Date.now()))
  },
} satisfies ExportedHandler<Env>
