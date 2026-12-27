import { useLearner } from './actions'
import { Link } from '@inertiajs/react'
import type { Today } from '@learnquiz/api'
import { Button } from '@/components/ui/button'

export default function Me() {
  const {
    auth: { user },
    data: { today },
  } = useLearner<{ today: Today }>()
  if (!user) return null
  return (
    <main className="mx-auto flex w-full max-w-xl flex-col gap-6 px-4 pt-8 pb-8">
      <h1 className="text-title-1 text-ink">Guest</h1>
      <section aria-label="Your progress" className="flex flex-col gap-4">
        {today?.topic && (
          <div className="flex flex-col gap-1">
            <p className="text-lg font-medium">{today.topic.title}</p>
            <p className="text-sm text-muted-foreground">
              Streak {today.topic.streak} · {today.topic.xp} XP
            </p>
          </div>
        )}
        <Button asChild className="px-6 sm:self-start">
          <Link href="/register?redirect=/me">Save your progress</Link>
        </Button>
      </section>
      <Link
        href="/me/profile"
        className="flex min-h-12 items-center rounded-lg border p-4 font-medium text-primary focus-visible:outline-2"
      >
        Training progress
      </Link>
    </main>
  )
}
