import { useLearner, getToday } from './actions'
import { Link, router } from '@inertiajs/react'
import { useEffect, useId, useState } from 'react'
import { todayView, type Today as TodayData } from '@learnquiz/api/today'
import { buttonVariants } from '@/components/ui/button'
import { DoneCard } from './done-card'
import { Hero } from './hero'
import { OfflineNotice, useOnline } from './offline-notice'
import { QuestCard } from '@/components/today/quest-card'
import { RoleCard } from './role-card'
import { TodayBar } from '@/components/today/today-bar'

export default function Today() {
  const {
    branding,
    data: { today: loaded },
  } = useLearner<{ today: TodayData }>()

  const [polled, setPolled] = useState<{ from: TodayData; today: TodayData } | null>(null)
  const today = polled?.from === loaded ? polled.today : loaded
  const view = todayView(today, new Date())
  const org = branding
    ? { name: branding.name, logoUrl: branding.logoUrl }
    : today.role
      ? { name: today.role.company, logoUrl: null }
      : null
  const online = useOnline()
  const noticeId = useId()
  const building = view.hero.kind === 'building' && !today.role?.paused
  const reviewAt = today.role?.paused && !today.plan?.playable ? today.plan?.nextReviewAt : null

  useEffect(() => {
    if (!building && reviewAt == null) return

    let active = true
    function refresh() {
      if (document.visibilityState !== 'visible' || !navigator.onLine) return
      getToday().then(
        (next) => {
          if (!active) return
          if (!next.topic && !next.role) router.visit('/start')
          else setPolled({ from: loaded, today: next })
        },
        () => {},
      )
    }

    let poll: ReturnType<typeof setInterval> | undefined
    let timer: ReturnType<typeof setTimeout> | undefined
    function scheduleReview(at: number) {
      const remaining = at - Date.now()
      if (remaining > 0) {
        timer = setTimeout(() => scheduleReview(at), Math.min(remaining, 2_147_483_647))
        return
      }
      refresh()
      poll = setInterval(refresh, 15000)
    }

    if (reviewAt != null) scheduleReview(reviewAt)
    else poll = setInterval(refresh, 15000)
    return () => {
      active = false
      clearTimeout(timer)
      clearInterval(poll)
    }
  }, [building, reviewAt, loaded, router])

  const topicId = today.topic?.id ?? null
  const placement = today.plan ? today.plan.start === 'placement' : !today.topic?.placed && !!today.topic?.placeable
  const { hero } = view

  return (
    <main className="mx-auto w-full max-w-xl px-4 pb-16">
      <TodayBar org={org} streak={view.streak} streakVariant={view.streakReward ? 'reward' : 'quiet'} />
      <div className="flex flex-col gap-6">
        {!online && <OfflineNotice id={noticeId} />}
        {hero.kind === 'done' ? (
          <DoneCard hero={hero} topicId={topicId} placement={placement} offline={!online} noticeId={noticeId} />
        ) : hero.kind === 'empty' ? null : (
          <Hero hero={hero} topicId={topicId} placement={placement} offline={!online} noticeId={noticeId} />
        )}
        <QuestCard quests={view.quests} />
        {view.role ? (
          <RoleCard role={view.role} />
        ) : (
          <Link href="/start" className={buttonVariants({ variant: 'secondary' })}>
            Learn something new
          </Link>
        )}
      </div>
    </main>
  )
}
