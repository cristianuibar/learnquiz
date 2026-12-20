# Northwind Logistics local fixture

A local development fixture for company-role work. It is not a public or
production demo.

The seed creates the fictional Northwind Logistics company, its owner and the
Warehouse picker role. It imports the original [warehouse SOP](northwind-sop.md)
through the role curriculum pipeline, retaining grounded quotes. The steps the
SOP marks **Critical** become the role's critical concepts. Question generation
and self-check build initial banks for three representative concepts, including
the critical scan-mismatch step. Every model call
uses the normal call log and daily limit. One authored multiple-choice question
about a location label carries an SVG image, stored in the local `MEDIA` R2 bucket.

Use Node 24 and install the project's dependencies. Apply the existing migrations
to the local D1 database first:

```sh
pnpm db:migrate:local
```

Supply `NORTHWIND_OWNER_PASSWORD` and `NORTHWIND_LEARNER_PASSWORD` from Proton Pass.
The latter is used for both joined fixture employees. Keep passwords out of the
repository, terminal history and command arguments. For example, create an
untracked environment-reference file containing only your own `pass://`
references, then seed the local database:

```sh
pass-cli run --env-file /path/to/northwind-references.env -- pnpm seed:northwind --local
```

Configure the model provider and credentials as for the local app in `apps/web/.dev.vars`.
The command also accepts model bindings supplied through the process environment.
The temporary Worker enables company generation for `--local` only. This leaves
the app’s company generation setting unchanged.
An invalid model response, missing scan-mismatch concept, exhausted daily
limit or database conflict stops the seed rather than substituting a generic
curriculum. Retry after resolving the cause; a partially created fixture can
resume. A reserved account that already exists without the fixture's ownership
record is refused.

The command runs a temporary Worker on loopback and stops it when done. It does
not deploy the app or apply migrations. The `--remote` flag points the seed at
the D1 database in `apps/web/wrangler.jsonc`, which is production. It is not
used for a public demo; do not run it against production.

Sign in to the local app as `owner@northwind.learnquiz.test` with the owner
password and open `/org/northwind-logistics/people`:

| Employee | Account | Initial state |
| --- | --- | --- |
| Alex Rivera | `invited@northwind.learnquiz.test` | Pending invite, no user account |
| Morgan Chen | `onboarding@northwind.learnquiz.test` | Onboarding, confident error on the critical scan-mismatch step |
| Sam Patel | `proficient@northwind.learnquiz.test` | Proficient, reached the benchmark in 6 days |

The company overview shows one proficient employee and 6 days to proficiency.
Pending invitation links are available in People; no email is sent.

Repeat runs of a completed fixture preserve passwords, learning progress,
invitation state and generated content. They do not reset the scenario or renew
expired invites. A changed SOP or an unrelated company using the reserved slug
is refused. Use the app's normal invitation and learning actions to continue an
existing fixture.

The background queue generates questions for the remaining concepts after the
seed finishes. Rerun the seed once question generation finishes to record
practice on the remaining concepts. Learning progress stays unchanged.
