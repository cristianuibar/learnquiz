use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.query(include_str!("0001_01_01_000004_create_generation_jobs.sql"))
        .unprepared()
        .await?;
    Ok(())
}
