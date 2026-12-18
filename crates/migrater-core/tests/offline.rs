//! A driver with no database, for planning tests. Planning never opens a
//! session; any attempt to is an error, not a silent success.
use migrater_core::{
    Capability, Checksum, Driver, DriverError, HistoryChange, HistoryStore, JournalEntry,
    JournalStore, LockOutcome, LockPolicy, ManagedObject, RunId, SchemaInspector, SchemaSnapshot,
    SeedRecord, SeedRow, Session, Snapshot, Tx,
};
use migrater_schema::{Backend, Identifier, Operation};

pub struct Offline;
pub struct NoSession;
pub struct NoTx;

fn refused<T>() -> Result<T, DriverError> {
    Err("the offline test driver has no database".into())
}

impl Driver for Offline {
    type Session = NoSession;
    fn backend(&self) -> Backend {
        Backend::Sqlite
    }
    fn target(&self) -> String {
        "offline".into()
    }
    fn capability(&self, _: &Operation) -> Capability {
        Capability::Transactional
    }
    fn batch_atomic(&self) -> bool {
        true
    }
    fn preview(&self, operation: &Operation) -> Result<Vec<String>, DriverError> {
        Ok(vec![operation.kind().to_owned()])
    }
    async fn read_snapshot(&self) -> Result<Snapshot, DriverError> {
        Ok(Snapshot::default())
    }
    async fn read_inventory(&self) -> Result<Vec<ManagedObject>, DriverError> {
        Ok(Vec::new())
    }
    async fn read_schema(&self) -> Result<SchemaSnapshot, DriverError> {
        Ok(SchemaSnapshot::default())
    }
    async fn session(&self) -> Result<NoSession, DriverError> {
        refused()
    }
}

impl HistoryStore for NoSession {
    async fn snapshot(&mut self) -> Result<Snapshot, DriverError> {
        refused()
    }
    async fn record(&mut self, _: &HistoryChange) -> Result<(), DriverError> {
        refused()
    }
    async fn seeds(&mut self) -> Result<Vec<SeedRecord>, DriverError> {
        refused()
    }
    async fn record_seed(&mut self, _: &str, _: &Checksum) -> Result<(), DriverError> {
        refused()
    }
}
impl JournalStore for NoSession {
    async fn journal(&mut self, _: &JournalEntry) -> Result<(), DriverError> {
        refused()
    }
}
impl SchemaInspector for NoSession {
    async fn inspect(&mut self) -> Result<SchemaSnapshot, DriverError> {
        refused()
    }
}
impl Session for NoSession {
    type Tx<'s> = NoTx;
    async fn lock(&mut self, _: &RunId, _: &LockPolicy) -> Result<LockOutcome, DriverError> {
        refused()
    }
    async fn unlock(&mut self) -> Result<(), DriverError> {
        refused()
    }
    async fn begin(&mut self) -> Result<NoTx, DriverError> {
        refused()
    }
    async fn statements(&mut self, _: &Operation) -> Result<Vec<String>, DriverError> {
        refused()
    }
    async fn run(&mut self, _: &str) -> Result<(), DriverError> {
        refused()
    }
    async fn inventory(&mut self) -> Result<Vec<ManagedObject>, DriverError> {
        refused()
    }
    async fn close(self) -> Result<(), DriverError> {
        refused()
    }
}
impl HistoryStore for NoTx {
    async fn snapshot(&mut self) -> Result<Snapshot, DriverError> {
        refused()
    }
    async fn record(&mut self, _: &HistoryChange) -> Result<(), DriverError> {
        refused()
    }
    async fn seeds(&mut self) -> Result<Vec<SeedRecord>, DriverError> {
        refused()
    }
    async fn record_seed(&mut self, _: &str, _: &Checksum) -> Result<(), DriverError> {
        refused()
    }
}
impl JournalStore for NoTx {
    async fn journal(&mut self, _: &JournalEntry) -> Result<(), DriverError> {
        refused()
    }
}
impl Tx for NoTx {
    async fn execute(&mut self, _: &Operation) -> Result<(), DriverError> {
        refused()
    }
    async fn run(&mut self, _: &str) -> Result<(), DriverError> {
        refused()
    }
    async fn insert_rows(&mut self, _: &Identifier, _: &[SeedRow]) -> Result<(), DriverError> {
        refused()
    }
    async fn commit(self) -> Result<(), DriverError> {
        refused()
    }
    async fn rollback(self) -> Result<(), DriverError> {
        refused()
    }
}
