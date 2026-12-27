use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.query(include_str!("0001_01_01_000002_create_learning_tables.sql"))
        .unprepared()
        .await?;
    Ok(())
}
