import { Head, Link, usePage } from '@inertiajs/react'
import { roleHeadline, type InviteView } from '@learnquiz/api/invite'
import { authenticate } from '../auth'
import { Action, id, write, type Shell } from './shared'
import { Company, type CompanyData } from './company'
import { Staff, type StaffData } from './staff'
import './portal.css'

type JoinData = { screen: 'join'; content: InviteView | null; id: string }
type Data =
  | JoinData
  | { screen: 'new' }
  | (CompanyData & { shell: Shell })
  | (StaffData & { staff: { id: string; failedJobs: number } })

function Invite({ data, signedIn }: { data: JoinData; signedIn: boolean }) {
  const invite = data.content
  if (!invite) return <h1>This invite link isn’t valid</h1>
  const pending = invite.status === 'pending'
  const redirect = pending ? '/join/' + id(data.id) : '/today'
  const query = new URLSearchParams({ email: invite.email, redirect })
  const signIn = '/sign-in?' + query
  const closed = {
    expired: 'This invite has expired',
    accepted: 'This invite was already used',
    canceled: 'This invite was revoked',
    rejected: 'This invite was declined',
  }
  return (
    <section className="card narrow">
      {invite.logoUrl && <img src={invite.logoUrl} alt="" className="size-14 rounded-lg" />}
      <strong>{invite.company}</strong>
      <h1>{invite.status === 'pending' ? roleHeadline(invite.roleName, invite.company) : closed[invite.status]}</h1>
      {!pending && invite.status !== 'accepted' ? (
        <p>Ask your company for a new invitation.</p>
      ) : !signedIn ? (
        <div className="stack">
          <Link href={signIn}>Sign in as {invite.email}</Link>
          {pending && <Link href={'/register?' + query}>Create an account</Link>}
        </div>
      ) : invite.otherAccount ? (
        <Action
          label={'Sign in as ' + invite.email}
          run={async () => {
            await authenticate('logout')
            location.replace(signIn)
            return false
          }}
        />
      ) : pending ? (
        <Action
          label={'Join ' + invite.company}
          run={async () => {
            await write('/web/invites/' + id(data.id) + '/accept')
            return '/welcome'
          }}
        />
      ) : (
        <Link href="/today">Continue to Today</Link>
      )}
      {pending && /Android/i.test(navigator.userAgent) && (
        <a href={'learnquiz://join/' + id(data.id)}>Open in the app</a>
      )}
    </section>
  )
}

export default function Portal() {
  const { data, auth } = usePage<{ data: Data; auth: { user: { isAnonymous: boolean } | null } }>().props
  if (data.screen === 'join')
    return (
      <main className="portal">
        <Invite data={data} signedIn={!!auth.user && !auth.user.isAnonymous} />
      </main>
    )
  if (data.screen === 'new')
    return (
      <main className="portal">
        <section className="card narrow">
          <h1>Create your company</h1>
          <Action
            label="Create company"
            run={async (f) => {
              const { slug } = await write<{ slug: string }>('/web/organizations', 'POST', Object.fromEntries(f))
              return '/org/' + id(slug)
            }}
          >
            <label>
              Company name
              <input name="name" autoComplete="organization" required minLength={2} maxLength={80} />
            </label>
            <label>
              First job role
              <input name="roleName" required minLength={2} maxLength={80} />
            </label>
          </Action>
        </section>
      </main>
    )
  const shell = 'shell' in data ? data.shell : null
  const base = shell
    ? shell.readOnly
      ? '/admin/companies/' + id(shell.slug) + '/portal'
      : '/org/' + id(shell.slug)
    : '/admin'
  const links = shell
    ? ['Overview', 'Roles', 'Questions', 'People', 'Settings']
    : ['Companies', 'Users', 'Flags', 'Jobs', 'Usage']
  const active =
    ({ person: 'people', role: 'roles', company: 'companies' } as Record<string, string>)[data.screen] ?? data.screen
  const name = shell?.name ?? 'Learn Quiz staff'
  return (
    <div className="portal">
      <Head title={name} />
      <div className="row">
        <div className="actions">
          {shell?.logoUrl && <img className="size-10 rounded-lg" src={shell.logoUrl} alt="" />}
          <strong>{name}</strong>
        </div>
        {shell?.readOnly && (
          <span>
            Read-only · <Link href={'/admin/companies/' + id(shell.slug)}>Exit company</Link>
          </span>
        )}
      </div>
      <nav aria-label={name}>
        {links.map((label) => {
          const key = label.toLowerCase()
          return (
            <Link
              key={key}
              aria-current={active === key ? 'page' : undefined}
              href={base + (key === 'overview' ? '' : '/' + key)}
            >
              {label}
              {key === 'jobs' && 'staff' in data && data.staff.failedJobs > 0 ? ' (' + data.staff.failedJobs + ')' : ''}
            </Link>
          )
        })}
      </nav>
      {'shell' in data ? (
        <Company data={data} base={base} shell={data.shell} api={'/web/organizations/' + id(data.shell.orgId)} />
      ) : (
        <Staff data={data} actor={data.staff.id} />
      )}
    </div>
  )
}
