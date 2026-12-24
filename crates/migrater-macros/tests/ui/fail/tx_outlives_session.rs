use migrater::{Driver, Session};

async fn outlive(driver: migrater::Sqlite) -> Result<(), migrater::DriverError> {
    let tx = {
        let mut session = driver.session().await?;
        session.begin().await?
    };
    drop(tx);
    Ok(())
}

fn main() {
    let _ = outlive(migrater::Sqlite::file("app.db"));
}
