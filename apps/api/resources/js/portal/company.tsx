import { Link } from '@inertiajs/react'
import type { Profile } from '@learnquiz/api/progress'
import { TrainingProgress } from '../learner/training-progress'
import { Action, date, id, write, useRefresh, type Scope } from './shared'
import { People, type PeopleData } from './people'
import { Roles, RoleDetail, type RoleList, type RoleData } from './roles'
import { Questions, type Review } from './questions'

type Overview = RoleList & {
  generationPaused: boolean
  training: {
    employees: number
    proficientEmployees: number
    daysToProficiency: number | null
    criticalErrorsThisWeek: number
    documentsToReview: number
    firstProficientUserId: string | null
    openErrorUserId: string | null
  }
  nextStep: null | { roleId: string; documentTitle: string; unreviewed: number }
}
type Settings = {
  name: string
  timezone: string
  accent: string | null
  logoUrl: string | null
  workingHours: { days: number[]; start: string; end: string }
}
type Report = {
  id: string
  itemId: string
  roleId: string
  stem: string
  reason: string
  note: string | null
  createdAt: number
  resolved: boolean
}

export type CompanyData =
  | { screen: 'overview'; content: Overview }
  | { screen: 'people'; content: PeopleData }
  | { screen: 'person'; content: { profile: Profile; flags: Report[] } }
  | { screen: 'roles'; content: RoleList }
  | { screen: 'role'; content: RoleData }
  | { screen: 'questions'; content: Review }
  | { screen: 'settings'; content: Settings }

function Dashboard({ content, base }: Pick<Scope, 'base'> & { content: Overview }) {
  const { training: t, nextStep, roles } = content
  useRefresh(roles.some((r) => r.preparing))
  const person = (user: string | null) => base + '/people' + (user ? '/' + id(user) : '')
  return (
    <main className="stack">
      <h1>Overview</h1>
      <div className="stats">
        <Link className="stat" href={base + '/people'}>
          <strong>{t.employees}</strong>Employees
        </Link>
        <Link className="stat" href={person(t.firstProficientUserId)}>
          <strong>{t.proficientEmployees}</strong>Proficient
        </Link>
        <div className="stat">
          <strong>{t.daysToProficiency ?? '—'}</strong>Days to proficiency
        </div>
        <Link className="stat" href={person(t.openErrorUserId)}>
          <strong>{t.criticalErrorsThisWeek}</strong>Critical errors this week
        </Link>
        <Link className="stat" href={base + '/questions?unreviewed=1'}>
          <strong>{t.documentsToReview}</strong>Documents to review
        </Link>
      </div>
      {content.generationPaused && (
        <p role="status">Training generation is paused. Existing training is still available.</p>
      )}
      {nextStep && (
        <Link className="card" href={base + '/questions?unreviewed=1&role=' + id(nextStep.roleId)}>
          Review {nextStep.unreviewed} questions from {nextStep.documentTitle}
        </Link>
      )}
      <div className="row">
        <h2>Training by role</h2>
        <Link href={base + '/roles'}>Manage roles</Link>
      </div>
      <div className="grid-cards">
        {roles.map((r) => (
          <section className="card" key={r.id}>
            <h2>
              <Link href={base + '/roles/' + id(r.id)}>{r.name}</Link>
            </h2>
            <p>
              {r.people} people · {r.documents} documents · {r.conceptsReady} of {r.conceptsTotal} concepts ready
            </p>
            <p>{!r.documents ? 'Add a document to start training' : r.topicStatus}</p>
          </section>
        ))}
      </div>
    </main>
  )
}

function CompanySettings({ content: s, api, shell }: Scope & { content: Settings }) {
  const hours = s.workingHours
  const fields = (
    <fieldset disabled={shell.readOnly}>
      <label>
        Company name
        <input name="name" required maxLength={80} defaultValue={s.name} />
      </label>
      <label>
        Timezone
        <input name="timezone" required defaultValue={s.timezone} list="zones" />
      </label>
      <datalist id="zones">
        {Intl.supportedValuesOf('timeZone').map((t) => (
          <option key={t} value={t} />
        ))}
      </datalist>
      <fieldset>
        <legend>Working days</legend>
        <div className="actions">
          {['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'].map((day, i) => (
            <label key={day}>
              <input name="days[]" type="checkbox" value={i + 1} defaultChecked={hours.days.includes(i + 1)} />
              {day}
            </label>
          ))}
        </div>
      </fieldset>
      <div className="filters">
        <label>
          Start
          <input name="start" type="time" required defaultValue={hours.start} />
        </label>
        <label>
          End
          <input name="end" type="time" required defaultValue={hours.end} />
        </label>
      </div>
      <label>
        Accent colour
        <input name="accent" placeholder="#234567" pattern="#[a-fA-F0-9]{6}" defaultValue={s.accent ?? ''} />
      </label>
      {s.logoUrl && <img src={s.logoUrl} alt="Company logo" className="size-20 rounded-lg" />}
      {!shell.readOnly && (
        <>
          <label>
            Company logo
            <input type="file" name="logo" accept="image/png,image/jpeg,image/webp" />
          </label>
          {s.logoUrl && (
            <label>
              <input type="checkbox" name="removeLogo" />
              Remove logo
            </label>
          )}
        </>
      )}
    </fieldset>
  )
  return (
    <main className="stack max-w-3xl">
      <h1>Company settings</h1>
      <section className="card">
        {shell.readOnly ? (
          fields
        ) : (
          <Action
            label="Save changes"
            run={async (f) => {
              if (!(f.get('logo') as File)?.size) f.delete('logo')
              await write(api + '/settings', 'PUT', f)
            }}
          >
            {fields}
          </Action>
        )}
      </section>
      {!shell.readOnly && shell.role === 'owner' && (
        <Action
          label="Delete company"
          danger
          confirm={'Permanently delete ' + shell.name + ' and all its memberships and invitations?'}
          run={async () => {
            await write(api, 'DELETE')
            return '/'
          }}
        />
      )}
    </main>
  )
}

export function Company({ data, ...scope }: Scope & { data: CompanyData }) {
  switch (data.screen) {
    case 'overview':
      return <Dashboard base={scope.base} content={data.content} />
    case 'roles':
      return <Roles {...scope} content={data.content} />
    case 'role':
      return <RoleDetail {...scope} content={data.content} />
    case 'questions':
      return <Questions {...scope} content={data.content} />
    case 'people':
      return <People {...scope} content={data.content} />
    case 'person': {
      const { profile, flags } = data.content
      return (
        <>
          <TrainingProgress
            self={false}
            profile={profile.reachedWeeks?.length ? { ...profile, weeks: profile.reachedWeeks } : profile}
            back={<Link href={scope.base + '/people'}>People</Link>}
          />
          <section className="stack mx-auto max-w-xl">
            <h2>Question reports</h2>
            {flags.length === 0 && <p>No reports.</p>}
            {flags.map((f) => (
              <article key={f.id} className="card">
                <p>
                  {date(f.createdAt)} · {f.reason} · {f.resolved ? 'Resolved' : 'Open'}
                </p>
                <Link href={scope.base + '/questions?role=' + id(f.roleId) + '&item=' + id(f.itemId)}>{f.stem}</Link>
                <p>{f.note}</p>
              </article>
            ))}
          </section>
        </>
      )
    }
    case 'settings':
      return <CompanySettings {...scope} content={data.content} />
  }
}
