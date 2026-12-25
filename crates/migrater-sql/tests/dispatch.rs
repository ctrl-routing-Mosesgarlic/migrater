//! One contract, run through the generic `Driver` traits and through their
//! boxed `Dyn*` mirrors (item 12): both must behave the same.
#![cfg(feature = "sqlite")]
#![allow(
    clippy::unwrap_used,
    reason = "test helpers are outside #[test] functions"
)]

use std::path::Path;

use migrater_core::{
    Direction, Driver, DynDriver, JournalEntry, JournalStore, LockPolicy, RunId, Session, Snapshot,
    StepResult, Tx,
};
use migrater_schema::{Operation, Schema};
use migrater_sql::Sqlite;

fn users() -> Operation {
    Schema::table("users", |t| t.id()).unwrap()
}

fn intent(run: &RunId) -> JournalEntry {
    JournalEntry::intent(run, 20_260_101_000_001, Direction::Up, 2, "test")
}

/// The contract in the body of `$run`: a rolled-back transaction leaves
/// nothing, a committed one leaves its table and journal row, and the lock
/// can be taken again after `unlock`.
macro_rules! contract {
    ($driver:expr) => {{
        let driver = $driver;
        let run = RunId::generate();
        let policy = LockPolicy::default();
        let mut session = driver.session().await.unwrap();
        session.lock(&run, &policy).await.unwrap();
        let mut tx = session.begin().await.unwrap();
        tx.execute(&users()).await.unwrap();
        tx.rollback().await.unwrap();
        assert_eq!(
            driver
                .read_schema()
                .await
                .unwrap()
                .objects
                .iter()
                .filter(|o| o.name == "users")
                .count(),
            0
        );
        let mut tx = session.begin().await.unwrap();
        tx.execute(&users()).await.unwrap();
        tx.journal(&intent(&run)).await.unwrap();
        tx.journal(&intent(&run).outcome(StepResult::Failed))
            .await
            .unwrap();
        tx.commit().await.unwrap();
        session.unlock().await.unwrap();
        session.lock(&RunId::generate(), &policy).await.unwrap();
        session.unlock().await.unwrap();
        session.close().await.unwrap();
        let schema = driver.read_schema().await.unwrap();
        let tables: Vec<String> = schema
            .objects
            .into_iter()
            .map(|o| o.name)
            .filter(|n| !n.starts_with("_migrater_"))
            .collect();
        let mut snapshot = driver.read_snapshot().await.unwrap();
        for step in &mut snapshot.open {
            step.run_id.clear();
        }
        (tables, snapshot)
    }};
}

async fn generic<D: Driver>(driver: D) -> (Vec<String>, Snapshot) {
    contract!(&driver)
}

async fn dynamic(driver: Box<dyn DynDriver>) -> (Vec<String>, Snapshot) {
    contract!(driver.as_ref())
}

#[tokio::test]
async fn generic_and_dynamic_dispatch_pass_one_contract() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| Sqlite::file(Path::new(&dir.path().join(name)));
    let a = generic(at("generic.db")).await;
    let b = dynamic(Box::new(at("dynamic.db"))).await;
    assert_eq!(a.0, ["users"]);
    assert_eq!(a.1.open.len(), 1);
    assert_eq!(a, b);
}
