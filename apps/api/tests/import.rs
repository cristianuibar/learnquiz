use laravel::{db, mail, testing::prelude::*};
use serde_json::json;
use sqlx::{AssertSqlSafe, Connection, SqliteConnection, raw_sql, sqlite::SqliteConnectOptions};
use std::fs;

#[laravel::test]
async fn rehearse_d1_cutover_and_recover_an_imported_learner(
    app: Application,
) -> laravel::Result<()> {
    let source = tempfile::NamedTempFile::new()?;
    let mut sqlite =
        SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(source.path()))
            .await?;
    let mut migrations = fs::read_dir("../web/drizzle")?
        .map(|entry| entry.map(|file| file.path()))
        .collect::<Result<Vec<_>, _>>()?;
    migrations.sort();
    for file in migrations {
        if file.extension().is_some_and(|ext| ext == "sql") {
            raw_sql(AssertSqlSafe(fs::read_to_string(file)?))
                .execute(&mut sqlite)
                .await?;
        }
    }
    raw_sql(include_str!("fixtures/d1.sql"))
        .execute(&mut sqlite)
        .await?;
    let import = || app.command_args(["d1:import", source.path().to_str().unwrap()]);

    for (corrupt, repair) in [
        (
            "UPDATE learner_item SET state=99",
            "UPDATE learner_item SET state=2",
        ),
        (
            r#"UPDATE sessions SET item_ids_json='["missing"]'"#,
            r#"UPDATE sessions SET item_ids_json='["button"]'"#,
        ),
        (
            "UPDATE attempts SET item_id='missing'",
            "UPDATE attempts SET item_id='button'",
        ),
    ] {
        raw_sql(corrupt).execute(&mut sqlite).await?;
        import().await.assert_failed();
        assert_eq!(
            db::query!(r#"SELECT count(*) FROM "user""#)
                .scalar::<i64>()
                .await?,
            Some(0)
        );
        raw_sql(repair).execute(&mut sqlite).await?;
    }
    for _ in 0..2 {
        import()
            .await
            .assert_successful()
            .assert_output_contains("model_calls source=2 target=2 missing_topics_cleared=1")
            .assert_output_contains("concepts source=2 target=2")
            .assert_output_contains("learner_item source=1 target=1")
            .assert_output_contains("orphans=0 invalid_fsrs=0");
    }
    let tables = sqlx::query_scalar::<_, String>(
        "SELECT name FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%'",
    )
    .fetch_all(&mut sqlite)
    .await?;
    for table in tables {
        let expected = match table.as_str() {
            "account" | "session" | "verification" => 0,
            _ => {
                sqlx::query_scalar::<_, i64>(AssertSqlSafe(format!(
                    r#"SELECT count(*) FROM "{table}""#
                )))
                .fetch_one(&mut sqlite)
                .await? as u64
            }
        };
        assert_eq!(
            db::table(table.as_str()).count().await?,
            expected,
            "{table}"
        );
    }
    assert_eq!(
        db::query!("SELECT count(*) FROM model_calls WHERE
            (id='capped' AND topic_id IS NULL AND learner_id='old-user' AND prompt_tokens=123 AND cost_usd=0.015)
            OR (id='call' AND topic_id='safety')")
            .scalar::<i64>().await?,
        Some(2)
    );
    let preserved = db::query!(
        "SELECT count(*) FROM learner_item l JOIN attempts a USING (learner_id,item_id)
         WHERE l.state=2 AND l.stability=3.2 AND l.difficulty=5.25 AND l.reps=1 AND l.scheduled_days=3
         AND l.last_review=a.at AND extract(epoch FROM a.at)*1000=1700000002123
         AND extract(epoch FROM l.due)*1000=1700259202123 AND a.correct AND a.answer_json->>'optionId'='a'"
    ).scalar::<i64>().await?;
    assert_eq!(preserved, Some(1));

    raw_sql("UPDATE learner_item SET reps=2")
        .execute(&mut sqlite)
        .await?;
    import().await.assert_failed();
    assert_eq!(
        db::query!("SELECT reps FROM learner_item")
            .scalar::<i32>()
            .await?,
        Some(1)
    );

    let inbox = mail::fake();
    let email = "ana@example.com";
    let password = "new passphrase";
    app.post("/api/v1/auth/register")
        .json(json!({"name":"Other","email":email,"password":password}))
        .await
        .assert_status(409);
    app.post("/auth/forgot-password")
        .header("X-Requested-With", "XMLHttpRequest")
        .json(json!({"email":email}))
        .await
        .assert_status(204);
    let messages = inbox.sent::<mail::Message>();
    let token = messages[0]
        .text()
        .unwrap()
        .split_once("#token=")
        .unwrap()
        .1
        .trim();
    app.post("/auth/reset-password")
        .header("X-Requested-With", "XMLHttpRequest")
        .json(json!({"token":token,"password":password}))
        .await
        .assert_status(204);
    let login = app
        .post("/api/v1/auth/login")
        .json(json!({"email":email,"password":password}))
        .await
        .assert_status(200)
        .assert_json_path("user.id", "old-user")
        .json();
    let bearer = login["accessToken"].as_str().unwrap();
    app.get("/api/v1/session")
        .token(bearer)
        .await
        .assert_status(200)
        .assert_json_path("adminCompanies", json!([{"name":"Lab","slug":"lab"}]))
        .assert_json_path("needsDisclosure", false);
    app.get("/api/v1/me/profile")
        .token(bearer)
        .await
        .assert_status(200)
        .assert_json_path("name", "Ana")
        .assert_json_path("sessionCounts.total", 1)
        .assert_json_path("units.0.concepts.0.pKnown", 0.72);
    Ok(())
}
