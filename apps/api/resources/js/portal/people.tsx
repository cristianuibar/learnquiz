import { Link } from '@inertiajs/react'
import { useState } from 'react'
import { Action, date, id, write, type Named, type Scope } from './shared'

type Member = Named & { userId: string; role: string; email: string; jobRoleId: string | null }
type Training = {
  kind: 'member'
  userId: string
  jobRole: string
  day: number
  onboardingDays: number
  mastery: number
  benchmark: number
  status: string
  lastActiveAt: number | null
  openCriticalErrors: number
}
type Invite = {
  kind: 'invite'
  invitationId: string
  name: string
  email: string
  jobRole: string
  jobRoleId: string
  status: string
  expiresAt: number
}
export type PeopleData = { people: (Training | Invite)[]; members: Member[]; roles: Named[] }

function InviteLink({ invite, api }: { invite: Invite; api: string }) {
  const link = location.origin + '/join/' + id(invite.invitationId)
  const [notice, setNotice] = useState('')
  return (
    <section className="card">
      <h2>
        {invite.name} · {invite.jobRole}
      </h2>
      <p>
        {invite.email} · {invite.status} · {date(invite.expiresAt)}
      </p>
      {invite.status === 'invited' && (
        <>
          <label>
            Invitation link
            <input readOnly value={link} onFocus={(e) => e.target.select()} />
          </label>
          <div className="actions">
            <button
              onClick={async () => {
                try {
                  await navigator.clipboard.writeText(link)
                  setNotice('Copied')
                } catch {
                  setNotice('Select the link and copy it manually.')
                }
              }}
            >
              Copy link
            </button>
            <a href={'mailto:' + id(invite.email) + '?subject=Learn%20Quiz&body=' + id(link)}>Send by email</a>
            <span role="status">{notice}</span>
          </div>
        </>
      )}
      {invite.status === 'expired' && (
        <Action
          label="Invite again"
          run={async () => {
            await write(api + '/invitations', 'POST', {
              inviteeName: invite.name,
              email: invite.email,
              jobRoleId: invite.jobRoleId,
            })
          }}
        />
      )}
      <Action
        label="Revoke invitation"
        danger
        confirm={'Revoke the invitation for ' + invite.email + '?'}
        run={async () => {
          await write(api + '/invitations/' + id(invite.invitationId), 'DELETE')
        }}
      />
    </section>
  )
}

export function People({ content, base, api, shell }: Scope & { content: PeopleData }) {
  const [query, setQuery] = useState('')
  const [role, setRole] = useState('')
  const [status, setStatus] = useState('')
  const byUser = new Map(content.people.filter((p) => p.kind === 'member').map((p) => [p.userId, p]))
  const matches = (p: { name: string; email: string; jobRoleId: string | null }, state: string) =>
    (!role || role === p.jobRoleId) &&
    (!status || status === state) &&
    (p.name + ' ' + p.email).toLowerCase().includes(query.toLowerCase())
  const members = content.members.filter((m) => matches(m, byUser.get(m.userId)?.status ?? 'unassigned'))
  const invites = content.people.filter((i): i is Invite => i.kind === 'invite' && matches(i, i.status))
  const roles = content.roles.map((r) => (
    <option key={r.id} value={r.id}>
      {r.name}
    </option>
  ))
  const owner = shell.role === 'owner'
  return (
    <main className="stack">
      <h1>People</h1>
      {!shell.readOnly && (
        <details className="card">
          <summary>Invite a person</summary>
          <Action
            label="Create invitation"
            run={async (f) => {
              await write(api + '/invitations', 'POST', Object.fromEntries(f))
            }}
          >
            <div className="filters">
              <label>
                Name
                <input name="inviteeName" required autoComplete="off" maxLength={255} />
              </label>
              <label>
                Email
                <input name="email" type="email" required autoComplete="off" maxLength={254} />
              </label>
              <label>
                Job role
                <select name="jobRoleId" required>
                  {roles}
                </select>
              </label>
              {owner && (
                <label>
                  Company access
                  <select name="role">
                    <option value="member">Member</option>
                    <option value="admin">Admin</option>
                  </select>
                </label>
              )}
            </div>
          </Action>
        </details>
      )}
      <div className="filters">
        <label>
          Search people
          <input type="search" value={query} onChange={(e) => setQuery(e.target.value)} />
        </label>
        <label>
          Role
          <select value={role} onChange={(e) => setRole(e.target.value)}>
            <option value="">All roles</option>
            {roles}
          </select>
        </label>
        <label>
          Status
          <select value={status} onChange={(e) => setStatus(e.target.value)}>
            <option value="">All statuses</option>
            {['invited', 'expired', 'active', 'proficient', 'unassigned'].map((s) => (
              <option key={s}>{s}</option>
            ))}
          </select>
        </label>
      </div>
      {!invites.length && !members.length && <p>No people found.</p>}
      {invites.map((i) => (
        <InviteLink key={i.invitationId} invite={i} api={api} />
      ))}
      {members.map((m) => {
        const p = byUser.get(m.userId)
        const path = api + '/members/' + id(m.userId)
        const canChange = !m.role.split(',').includes('owner') && (owner || m.role === 'member')
        return (
          <section className="card" key={m.id}>
            <div className="row">
              <h2>
                <Link href={base + '/people/' + id(m.userId)}>{m.name}</Link>
              </h2>
              <span>
                {m.email} · {m.role}
              </span>
            </div>
            {p ? (
              <>
                <p>
                  {p.jobRole} · {p.status} · Day {p.day} of {p.onboardingDays} · {p.mastery}% mastery · {p.benchmark}%
                  benchmark
                </p>
                <p className="muted">
                  Last active {date(p.lastActiveAt)} · {p.openCriticalErrors} open critical errors
                </p>
              </>
            ) : (
              <p>No job role assigned</p>
            )}
            {!shell.readOnly && (
              <details>
                <summary>Manage membership</summary>
                <div className="grid-cards">
                  <Action
                    label="Save assignment"
                    run={async (f) => {
                      const jobRoleId = f.get('jobRoleId')
                      await write(path + '/assignment', jobRoleId ? 'PUT' : 'DELETE', { jobRoleId })
                    }}
                  >
                    <label>
                      Job role
                      <select name="jobRoleId" defaultValue={m.jobRoleId ?? ''}>
                        <option value="">Unassigned</option>
                        {roles}
                      </select>
                    </label>
                  </Action>
                  {canChange && owner && (
                    <Action
                      label="Save access"
                      run={async (f) => {
                        await write(path, 'PUT', Object.fromEntries(f))
                      }}
                    >
                      <label>
                        Company access
                        <select name="role" defaultValue={m.role}>
                          <option value="member">Member</option>
                          <option value="admin">Admin</option>
                        </select>
                      </label>
                    </Action>
                  )}
                  {canChange && (
                    <Action
                      danger
                      label="Remove member"
                      confirm={'Remove ' + m.name + ' from ' + shell.name + '?'}
                      run={async () => {
                        await write(path, 'DELETE')
                      }}
                    />
                  )}
                </div>
              </details>
            )}
          </section>
        )
      })}
    </main>
  )
}
