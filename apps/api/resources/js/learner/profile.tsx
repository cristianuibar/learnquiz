import { useLearner } from './actions'
import { Link, usePage } from '@inertiajs/react'
import type { Profile, Today } from '@learnquiz/api'
import { SlidersHorizontal } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { StartButton } from './start-button'
import { TrainingProgress } from './training-progress'

export default function MyProfile() {
  const {
    auth: { user, companyMember },
    data: { profile, today },
  } = useLearner<{ profile: Profile; today?: Today }>()
  const status = new URL(usePage().url, location.origin).searchParams.get('status')
  const first =
    today?.topic && today.plan?.playable && !today.role?.preparing
      ? { topicId: today.topic.id, placement: today.plan.start === 'placement' }
      : null
  return (
    <TrainingProgress
      profile={profile}
      self
      flag={companyMember}
      status={
        status === 'flag-sent' ? (
          <p role="status" className="text-body text-ink">
            Flag sent
          </p>
        ) : undefined
      }
      trailing={
        !user?.isAnonymous && (
          <Button
            asChild
            variant="ghost"
            size="icon"
            className="text-ink focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-brand"
          >
            <Link href="/me/settings" data-focus="settings" aria-label="Settings">
              <SlidersHorizontal aria-hidden className="size-6" />
            </Link>
          </Button>
        )
      }
      action={
        first && (
          <StartButton topicId={first.topicId} placement={first.placement} size="lg" className="whitespace-normal py-2">
            Play first session
          </StartButton>
        )
      }
    />
  )
}
