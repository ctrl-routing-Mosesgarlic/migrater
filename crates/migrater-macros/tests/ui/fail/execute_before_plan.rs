fn main() {
    let driver = migrater::Sqlite::file("app.db");
    let migrator = migrater::Migrator::new(migrater::Registry::default(), driver, Default::default());
    let _ = migrator.execute();
}
