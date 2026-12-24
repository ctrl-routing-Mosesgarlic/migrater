async fn twice() -> migrater::Result<()> {
    let driver = migrater::Sqlite::file("app.db");
    let planned = migrater::Migrator::new(migrater::Registry::default(), driver, Default::default())
        .validate()?
        .plan()?;
    planned.execute().await?;
    planned.execute().await?;
    Ok(())
}

fn main() {
    let _ = twice();
}
