use futures_util::TryStreamExt;
use laravel::{
    Result, abort_with,
    console::{Console, command},
    db::{self, AssertSqlSafe, Transaction},
};
use sqlx::{
    Connection, Row, SqliteConnection,
    sqlite::{SqliteConnectOptions, SqliteRow},
};

const TABLES: &[&str] = &[
    "user",
    "organization",
    "member",
    "job_roles",
    "invitation",
    "member_role_assignments",
    "org_settings",
    "consents",
    "topics",
    "sources",
    "units",
    "concepts",
    "concept_edges",
    "items",
    "sessions",
    "attempts",
    "item_flags",
    "placements",
    "learner_topic",
    "learner_unit",
    "learner_concept",
    "learner_item",
    "badges",
    "model_calls",
    "push_subscriptions",
    "push_revocations",
    "push_prefs",
    "push_log",
];

#[command("d1:import")]
pub async fn import(path: String, console: &mut Console) -> Result<()> {
    let mut sqlite =
        SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(path).read_only(true))
            .await?;
    let mut source = sqlite.begin().await?;
    if sqlx::query_scalar::<_, i64>(
        "SELECT 1 FROM account GROUP BY provider_id,account_id HAVING count(*)>1 LIMIT 1",
    )
    .fetch_optional(&mut *source)
    .await?
    .is_some()
    {
        return Err(abort_with(400, "Duplicate D1 provider identities"));
    }
    let summary = db::transaction(async |tx| {
        tx.query("LOCK TABLE account, session, verification, generation_jobs IN SHARE ROW EXCLUSIVE MODE")
            .statement().await?;
        let active = tx.query("SELECT EXISTS(SELECT FROM account) OR EXISTS(SELECT FROM session)
            OR EXISTS(SELECT FROM verification) OR EXISTS(SELECT FROM generation_jobs)")
            .scalar::<bool>().await?;
        if active != Some(false) {
            return Err(abort_with(400, "Target already has credentials, sessions, challenges or jobs"));
        }
        let mut summary = Vec::new();
        for table in TABLES {
            let counts = copy_table(tx, &mut source, table).await.map_err(|_| {
                abort_with(400, format!("Import failed at {table}. Check schema, values, unique keys, foreign keys and replay consistency."))
            })?;
            summary.push(counts);
        }
        let (orphans, invalid) = tx.query(
            "SELECT (SELECT count(*) FROM sessions s
                CROSS JOIN LATERAL jsonb_array_elements_text(s.item_ids_json) AS ref(id)
                LEFT JOIN items i ON i.id=ref.id AND i.topic_id=s.topic_id WHERE i.id IS NULL),
             (SELECT count(*) FROM learner_item WHERE state NOT BETWEEN 0 AND 3
                OR stability < 0 OR difficulty NOT BETWEEN 0 AND 10 OR scheduled_days < 0
                OR reps < 0 OR lapses NOT BETWEEN 0 AND reps
                OR (state <> 0 AND (stability = 0 OR difficulty < 1 OR reps = 0 OR last_review IS NULL)))"
        ).select_one_as::<(i64,i64)>().await?.ok_or_else(|| laravel::abort(500))?;
        let checks = format!("orphans={orphans} invalid_fsrs={invalid}");
        if orphans != 0 || invalid != 0 {
            return Err(abort_with(400, checks));
        }
        summary.push(checks);
        Ok(summary)
    }).await?;
    for line in summary {
        console.line(line);
    }
    Ok(())
}

#[derive(db::FromRow)]
struct Column {
    name: String,
    kind: String,
}

impl Column {
    fn value(&self, row: &SqliteRow) -> Result<Option<String>> {
        let name = self.name.as_str();
        Ok(match self.kind.as_str() {
            "text" | "jsonb" => row.try_get(name)?,
            "float8" => match row.try_get::<Option<f64>, _>(name)? {
                Some(v) if !v.is_finite() => return Err(abort_with(400, "Non-finite number")),
                v => v.map(|v| v.to_string()),
            },
            "bool" => match row.try_get::<Option<i64>, _>(name)? {
                Some(1) => Some("true".into()),
                Some(0) => Some("false".into()),
                None if matches!(name, "banned" | "is_anonymous") => Some("false".into()),
                _ => return Err(abort_with(400, format!("Invalid boolean {name}"))),
            },
            _ => row.try_get::<Option<i64>, _>(name)?.map(|v| v.to_string()),
        })
    }

    fn cast(&self, index: usize) -> String {
        if self.kind == "timestamptz" {
            format!("to_timestamp((v->>{index})::bigint / 1000.0)")
        } else {
            format!("(v->>{index})::{}", self.kind)
        }
    }
}

async fn copy_table(
    tx: &mut Transaction<'_>,
    source: &mut SqliteConnection,
    table: &str,
) -> Result<String> {
    let columns: Vec<Column> = tx
        .query(
            "SELECT column_name::text AS name, udt_name::text AS kind
        FROM information_schema.columns WHERE table_schema=current_schema() AND table_name=$1
        AND column_name NOT IN ('reserved_tokens','reserved_usd') ORDER BY ordinal_position",
        )
        .bind(table)
        .select_as()
        .await?;
    let fields = sqlx::query_scalar::<_, String>("SELECT name FROM pragma_table_info(?)")
        .bind(table)
        .fetch_all(&mut *source)
        .await?;
    if fields.len() != columns.len() || columns.iter().any(|c| !fields.contains(&c.name)) {
        return Err(abort_with(400, "D1 schema mismatch"));
    }
    let names = columns
        .iter()
        .map(|c| format!(r#""{}""#, c.name))
        .collect::<Vec<_>>()
        .join(",");
    let casts = columns
        .iter()
        .enumerate()
        .map(|(i, c)| c.cast(i))
        .collect::<Vec<_>>()
        .join(",");
    let label = table;
    let table = format!(r#""{table}""#);
    tx.query(AssertSqlSafe(format!(
        "LOCK TABLE {table} IN SHARE ROW EXCLUSIVE MODE"
    )))
    .statement()
    .await?;
    tx.query(AssertSqlSafe(format!("CREATE TEMP TABLE d1_stage (LIKE {table} INCLUDING DEFAULTS INCLUDING INDEXES) ON COMMIT DROP"))).statement().await?;
    let insert = format!(
        "INSERT INTO d1_stage ({names}) SELECT {casts} FROM jsonb_array_elements($1::jsonb) AS v"
    );
    let mut rows =
        sqlx::query(sqlx::AssertSqlSafe(format!("SELECT {names} FROM {table}"))).fetch(source);
    let mut count = 0;
    loop {
        let mut batch = Vec::new();
        while batch.len() < 256
            && let Some(row) = rows.try_next().await?
        {
            batch.push(
                columns
                    .iter()
                    .map(|c| c.value(&row))
                    .collect::<Result<Vec<_>>>()?,
            );
        }
        if batch.is_empty() {
            break;
        }
        count += batch.len() as i64;
        tx.query(AssertSqlSafe(insert.clone()))
            .bind(serde_json::to_string(&batch)?)
            .insert()
            .await?;
    }
    let mut adjustments = String::new();
    if label == "model_calls" {
        let cleared = tx
            .query(
                "UPDATE d1_stage SET topic_id=NULL WHERE topic_id IS NOT NULL
            AND NOT EXISTS (SELECT FROM topics WHERE id=d1_stage.topic_id)",
            )
            .update()
            .await?;
        adjustments = format!(" missing_topics_cleared={cleared}");
    }
    tx.query(AssertSqlSafe(format!(
        "INSERT INTO {table} ({names}) SELECT {names} FROM d1_stage ON CONFLICT DO NOTHING"
    )))
    .insert()
    .await?;
    let (target, matches) = tx.query(AssertSqlSafe(format!(
        "SELECT count(*), NOT EXISTS (SELECT {names} FROM d1_stage EXCEPT SELECT {names} FROM {table}) FROM {table}"
    ))).select_one_as::<(i64,bool)>().await?.ok_or_else(|| laravel::abort(500))?;
    if count != target || !matches {
        return Err(abort_with(400, "Source and target differ"));
    }
    tx.query("DROP TABLE d1_stage").statement().await?;
    Ok(format!(
        "{label} source={count} target={target}{adjustments}"
    ))
}
