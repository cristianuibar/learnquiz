import { Link } from '@inertiajs/react'
import { useState, type ReactNode } from 'react'
import { BarChart } from '@/components/admin/charts/bar-chart'
import { LineChart } from '@/components/admin/charts/line-chart'
import { Action, date, id, write, useRefresh, type Named } from './shared'

type Company = Named & {
  slug: string
  members: number
  roles: number
  documents: number
  activeLearners: number
  modelSpend: number
}
type CompanyDetail = Named & {
  slug: string
  createdAt: number
  owner: string | null
  activeLearners: number
  modelSpend: number | null
  members: (Named & { email: string; role: string; joinedAt: number; lastActive: number | null })[]
  invitations: { email: string; role: string; createdAt: number }[]
  roles: (Named & {
    people: number
    topicStatus: string
    conceptsTotal: number
    conceptsReady: number
    liveQuestions: number
    preparing: boolean
  })[]
  documents: {
    title: string
    version: number
    role: string
    status: string
    unreviewed: number
    uploaderName: string | null
    createdAt: number
  }[]
  spendByJob: { purpose: string; models: string[]; cost: number | null }[]
}
type User = Named & {
  email: string
  admin: boolean
  banned: boolean
  banReason: string | null
  company: { name: string; role: string } | null
  createdAt: number
}
type Job = {
  id: string
  kind: string
  company: string
  role: string
  target: string
  state: string
  startedAt: number | null
  error: string | null
}
type Flag = {
  id: string
  company: string
  slug: string
  type: string
  roleId: string
  itemId: string
  unit: string
  personName: string | null
  stem: string
  reason: string | null
  note: string | null
  createdAt: number
  resolvedAt: number | null
}
type Latency = { p50: number | null; p95: number | null }
type Stats = Latency & { calls: number; failures: number; unpriced: number; cost: number | null }
type Usage = {
  from: string
  to: string
  totals: Stats
  days: (Stats & { day: string; partial: boolean })[]
  latency: { days: (Latency & { day: string })[] }
  jobs: (Stats & { purpose: string; model: string })[]
  companies: (Stats & { name: string | null; slug: string | null })[]
  failures: { createdAt: number; purpose: string; model: string; name: string | null; error: string }[]
}

export type StaffData =
  | { screen: 'companies'; content: Company[] }
  | { screen: 'company'; content: CompanyDetail }
  | { screen: 'users'; content: { users: User[]; total: number } }
  | { screen: 'flags'; content: { rows: Flag[]; companies: { name: string; slug: string }[] } }
  | { screen: 'jobs'; content: { rows: Job[]; total: number; counts: Record<string, number> } }
  | { screen: 'usage'; content: Usage }

const usd = (n: number | null) =>
  n == null ? '—' : n.toLocaleString('en-US', { style: 'currency', currency: 'USD', maximumFractionDigits: 4 })
const company = (slug: string) => '/admin/companies/' + id(slug)

function Table({ columns, rows }: { columns: string[]; rows: ReactNode[][] }) {
  if (!rows.length) return <p>No results.</p>
  return (
    <div className="table-wrap">
      <table>
        <thead>
          <tr>
            {columns.map((c) => (
              <th scope="col" key={c}>
                {c}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((row, i) => (
            <tr key={i}>
              {row.map((v, j) => (
                <td key={j}>{v ?? '—'}</td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}

function Companies({ companies }: { companies: Company[] }) {
  const [query, setQuery] = useState('')
  const [sort, setSort] = useState<keyof Company>('modelSpend')
  const [asc, setAsc] = useState(false)
  const rows = companies
    .filter((c) => (c.name + ' ' + c.slug).toLowerCase().includes(query.toLowerCase()))
    .sort(
      (a, b) => (asc ? 1 : -1) * (sort === 'name' ? a.name.localeCompare(b.name) : Number(a[sort]) - Number(b[sort])),
    )
  return (
    <>
      <div className="filters">
        <label>
          Search companies
          <input type="search" value={query} onChange={(e) => setQuery(e.target.value)} />
        </label>
        <label>
          Sort by
          <select value={sort} onChange={(e) => setSort(e.target.value as keyof Company)}>
            <option value="name">Name</option>
            <option value="members">Members</option>
            <option value="roles">Roles</option>
            <option value="documents">Documents</option>
            <option value="activeLearners">Active learners</option>
            <option value="modelSpend">Model spend</option>
          </select>
        </label>
        <button onClick={() => setAsc(!asc)}>{asc ? 'Ascending ↑' : 'Descending ↓'}</button>
      </div>
      <Table
        columns={['Company', 'Members', 'Job roles', 'Documents', 'Active (30 days)', 'Spend (30 days)', 'Portal']}
        rows={rows.map((c) => [
          <Link href={company(c.slug)}>{c.name}</Link>,
          c.members,
          c.roles,
          c.documents,
          c.activeLearners,
          usd(c.modelSpend),
          <Link href={company(c.slug) + '/portal'}>View</Link>,
        ])}
      />
    </>
  )
}

function Detail({ c }: { c: CompanyDetail }) {
  const base = company(c.slug) + '/portal'
  useRefresh(c.roles.some((r) => r.preparing))
  return (
    <>
      <div className="row">
        <p>
          Owner · {c.owner ?? '—'} · Created {date(c.createdAt)}
        </p>
        <Link href={base}>View company portal</Link>
      </div>
      <p>
        Last 30 days · {c.activeLearners} active learners · {usd(c.modelSpend)} model spend
      </p>
      <h2>Members</h2>
      <Table
        columns={['Name', 'Email', 'Access', 'Joined', 'Last active']}
        rows={c.members.map((m) => [m.name, m.email, m.role, date(m.joinedAt), date(m.lastActive)])}
      />
      <h2>Pending invitations</h2>
      <Table
        columns={['Email', 'Access', 'Invited']}
        rows={c.invitations.map((i) => [i.email, i.role, date(i.createdAt)])}
      />
      <h2>Roles</h2>
      <Table
        columns={['Role', 'People', 'Status', 'Concepts ready', 'Questions']}
        rows={c.roles.map((r) => [
          <Link href={base + '/roles/' + id(r.id)}>{r.name}</Link>,
          r.people,
          r.topicStatus,
          r.conceptsReady + ' of ' + r.conceptsTotal,
          r.liveQuestions,
        ])}
      />
      <h2>Documents</h2>
      <Table
        columns={['Title', 'Role', 'Uploaded by', 'Added', 'Status', 'Unreviewed']}
        rows={c.documents.map((d) => [
          d.title + ' v' + d.version,
          d.role,
          d.uploaderName,
          date(d.createdAt),
          d.status,
          d.unreviewed,
        ])}
      />
      <h2>Spend by job</h2>
      <Table
        columns={['Job', 'Models', 'Cost']}
        rows={c.spendByJob.map((j) => [j.purpose, j.models.join(', '), usd(j.cost)])}
      />
    </>
  )
}

function Pager({ total }: { total: number }) {
  const query = new URLSearchParams(location.search)
  const offset = Number(query.get('offset')) || 0
  const href = (n: number) => {
    query.set('offset', String(n))
    return '?' + query
  }
  return (
    <div className="actions">
      {offset > 0 && <Link href={href(Math.max(0, offset - 25))}>Previous</Link>}
      <span>
        {total ? Math.min(offset + 1, total) : 0}–{Math.min(total, offset + 25)} of {total}
      </span>
      {offset + 25 < total && <Link href={href(offset + 25)}>Next</Link>}
    </div>
  )
}

function Filter({ name, label, values }: { name: string; label: string; values: string[] }) {
  return (
    <label>
      {label}
      <select name={name} defaultValue={new URLSearchParams(location.search).get(name) ?? values[0]}>
        {values.map((v) => (
          <option key={v} value={v}>
            {v === 'notReady' ? 'Not ready' : v[0].toUpperCase() + v.slice(1)}
          </option>
        ))}
      </select>
    </label>
  )
}

function Users({ users, actor, total }: { users: User[]; actor: string; total: number }) {
  return (
    <>
      <form className="filters">
        <label>
          Search users
          <input type="search" name="search" defaultValue={new URLSearchParams(location.search).get('search') ?? ''} />
        </label>
        <Filter label="Role" name="role" values={['all', 'admin', 'user']} />
        <Filter label="Status" name="status" values={['all', 'active', 'banned']} />
        <Filter label="Sort by" name="sort" values={['joined', 'name']} />
        <Filter label="Direction" name="dir" values={['descending', 'ascending']} />
        <button>Apply</button>
      </form>
      {users.map((u) => (
        <section className="card" key={u.id}>
          <div className="row">
            <h2>
              {u.name}
              {u.admin ? ' · Staff' : ''}
            </h2>
            <span>{u.email}</span>
          </div>
          <p>
            Joined {date(u.createdAt)} {u.company && ' · ' + u.company.name + ' · ' + u.company.role}
          </p>
          <p>{u.banned ? 'Banned · ' + u.banReason : 'Active'}</p>
          {u.id !== actor && (
            <details>
              <summary>{u.banned ? 'Restore access' : 'Ban user'}</summary>
              <Action
                danger={!u.banned}
                label={u.banned ? 'Unban' : 'Ban and revoke sessions'}
                confirm={(u.banned ? 'Restore access for ' : 'Ban and sign out ') + u.email + '?'}
                run={async (f) => {
                  await write('/web/admin/users/' + id(u.id) + '/ban', 'POST', {
                    banned: !u.banned,
                    reason: f.get('reason') ?? '',
                  })
                }}
              >
                {!u.banned && (
                  <label>
                    Reason
                    <textarea name="reason" maxLength={500} required />
                  </label>
                )}
              </Action>
            </details>
          )}
        </section>
      ))}
      <Pager total={total} />
    </>
  )
}

function Jobs({ rows, total, counts }: { rows: Job[]; total: number; counts: Record<string, number> }) {
  useRefresh(counts.generating > 0)
  return (
    <>
      <div className="stats">
        {Object.entries(counts).map(([k, v]) => (
          <Link className="stat" key={k} href={'?filter=' + k}>
            <strong>{v}</strong>
            {k}
          </Link>
        ))}
      </div>
      <form className="filters">
        <Filter label="State" name="filter" values={['notReady', 'failed', 'pending', 'generating', 'ready']} />
        <button>Apply</button>
      </form>
      <Action
        label="Retry selected jobs"
        run={async (f) => {
          const ids = f.getAll('job')
          if (!ids.length) throw new Error('Select at least one failed job.')
          const result = await write<{ queued: number; skipped: number; failed: number }>(
            '/web/admin/jobs/retry',
            'POST',
            { ids },
          )
          window.alert(result.queued + ' queued, ' + result.skipped + ' skipped, ' + result.failed + ' failed.')
        }}
      >
        {rows.map((j) => (
          <section key={j.id} className="card">
            <h2>{j.target}</h2>
            <p>
              {j.company} · {j.role} · {j.kind} · {j.state} · {date(j.startedAt)}
            </p>
            {j.error && <p role="alert">{j.error}</p>}
            {j.state === 'failed' && (
              <label>
                <input name="job" type="checkbox" value={j.id} />
                Retry {j.target}
              </label>
            )}
          </section>
        ))}
      </Action>
      <Pager total={total} />
    </>
  )
}

function Flags({ rows, companies }: { rows: Flag[]; companies: { name: string; slug: string }[] }) {
  const q = new URLSearchParams(location.search)
  const selected = rows.filter(
    (f) =>
      (!q.get('company') || q.get('company') === f.slug) &&
      (!q.get('type') || q.get('type') === 'all' || q.get('type') === f.type) &&
      (!q.get('status') ||
        q.get('status') === 'all' ||
        q.get('status') === (f.type === 'partner' || f.resolvedAt ? 'resolved' : 'open')),
  )
  if (q.get('dir') === 'ascending') selected.reverse()
  return (
    <>
      <form className="filters">
        <label>
          Company
          <select name="company" defaultValue={q.get('company') ?? ''}>
            <option value="">All companies</option>
            {companies.map((c) => (
              <option key={c.slug} value={c.slug}>
                {c.name}
              </option>
            ))}
          </select>
        </label>
        <Filter label="Reported by" name="type" values={['all', 'learner', 'partner']} />
        <Filter label="Status" name="status" values={['all', 'open', 'resolved']} />
        <Filter label="Date" name="dir" values={['descending', 'ascending']} />
        <button>Apply</button>
      </form>
      {selected.length === 0 && <p>No reports.</p>}
      {selected.map((f) => (
        <article key={f.type + f.id} className="card">
          <Link href={company(f.slug) + '/portal/questions?role=' + id(f.roleId) + '&item=' + id(f.itemId)}>
            {f.stem}
          </Link>
          <p>
            {f.company} · {f.unit} · {f.personName} · {date(f.createdAt)}
          </p>
          <p>
            {f.type === 'partner' ? 'Retired by partner' : f.resolvedAt ? 'Resolved ' + date(f.resolvedAt) : 'Open'} ·{' '}
            {f.reason} {f.note}
          </p>
        </article>
      ))}
    </>
  )
}

function UsageReport({ usage: u }: { usage: Usage }) {
  const stats = (s: Stats) => [s.calls, s.failures, usd(s.cost), s.unpriced, s.p50, s.p95]
  const labels = ['Calls', 'Failures', 'Cost', 'Unpriced', 'P50 ms', 'P95 ms']
  const q = new URLSearchParams(location.search)
  return (
    <>
      <div className="actions">
        {[7, 30, 90].map((n) => (
          <Link key={n} href={'?range=' + n}>
            {n} days
          </Link>
        ))}
      </div>
      <form className="filters">
        <label>
          From (UTC)
          <input type="date" name="from" required defaultValue={u.from} />
        </label>
        <label>
          To (UTC)
          <input type="date" name="to" required defaultValue={u.to} max={new Date().toISOString().slice(0, 10)} />
        </label>
        <label>
          Latency by job
          <select name="job" defaultValue={q.get('job') ?? ''}>
            <option value="">All jobs</option>
            {Array.from(new Set(u.jobs.map((j) => j.purpose))).map((p) => (
              <option key={p}>{p}</option>
            ))}
          </select>
        </label>
        <button>Apply</button>
      </form>
      <Table columns={labels} rows={[stats(u.totals)]} />
      <div className="grid-cards">
        <BarChart
          title="Calls per day"
          unit="Calls"
          legend="Calls"
          summary={u.totals.calls + ' calls'}
          points={u.days.map((d) => ({ label: d.day.slice(5), value: d.calls, partial: d.partial }))}
          strip={{ legend: 'Failures', values: u.days.map((d) => d.failures), format: String }}
        />
        <LineChart
          title="Latency"
          summary="Median and 95th percentile in milliseconds"
          format={(v) => v + ' ms'}
          series={[
            { name: 'P50', style: 'solid', points: u.latency.days.map((d) => ({ x: d.day.slice(5), y: d.p50 })) },
            { name: 'P95', style: 'dashed', points: u.latency.days.map((d) => ({ x: d.day.slice(5), y: d.p95 })) },
          ]}
        />
      </div>
      <h2>Jobs</h2>
      <Table columns={['Job', 'Model', ...labels]} rows={u.jobs.map((j) => [j.purpose, j.model, ...stats(j)])} />
      <h2>Companies</h2>
      <Table
        columns={['Company', ...labels]}
        rows={u.companies.map((c) => [c.slug ? <Link href={company(c.slug)}>{c.name}</Link> : 'Personal', ...stats(c)])}
      />
      <h2>Recent failures</h2>
      <Table
        columns={['When', 'Job', 'Model', 'Company', 'Error']}
        rows={u.failures.map((e) => [date(e.createdAt), e.purpose, e.model, e.name, e.error])}
      />
    </>
  )
}

export function Staff({ data, actor }: { data: StaffData; actor: string }) {
  const heading = data.screen === 'company' ? data.content.name : data.screen[0].toUpperCase() + data.screen.slice(1)
  return (
    <main className="stack">
      <h1>{heading}</h1>
      {data.screen === 'companies' && <Companies companies={data.content} />}
      {data.screen === 'company' && <Detail c={data.content} />}
      {data.screen === 'users' && <Users {...data.content} actor={actor} />}
      {data.screen === 'flags' && <Flags {...data.content} />}
      {data.screen === 'jobs' && <Jobs {...data.content} />}
      {data.screen === 'usage' && <UsageReport usage={data.content} />}
    </main>
  )
}
