//! Object-safe mirrors of the driver traits, for choosing a backend at run
//! time. `async fn` in `dyn` traits is unsupported, so each method returns
//! a boxed future. Blanket implementations keep this out of driver code.
use std::future::Future;
use std::pin::Pin;

use migrater_schema::{Backend, Identifier, Operation};

use super::{
    Capability, Driver, HistoryStore, JournalStore, Outcome, SchemaInspector, SchemaSnapshot,
    Session, Tx,
};
use crate::{
    Checksum, HistoryChange, JournalEntry, LockOutcome, LockPolicy, ManagedObject, RunId,
    SeedRecord, SeedRow, Snapshot,
};

type Boxed<'a, T> = Pin<Box<dyn Future<Output = Outcome<T>> + Send + 'a>>;

pub trait DynDriver: Send + Sync {
    fn backend(&self) -> Backend;
    fn target(&self) -> String;
    fn capability(&self, operation: &Operation) -> Capability;
    fn batch_atomic(&self) -> bool;
    fn reset_atomic(&self) -> bool;
    fn fails_cleanly(&self, operation: &Operation, statement: &str) -> bool;
    fn outside_only(&self, operation: &Operation) -> Vec<(usize, String)>;
    fn transaction_control(&self, operation: &Operation) -> Vec<(usize, String)>;
    fn read_missing<'a>(&'a self, operations: &'a [Operation]) -> Boxed<'a, Vec<String>>;
    fn read_leftovers<'a>(
        &'a self,
        replay: &'a [Operation],
        reset: &'a [Operation],
    ) -> Boxed<'a, Vec<String>>;
    fn preview(&self, operation: &Operation) -> Outcome<Vec<String>>;
    fn read_snapshot(&self) -> Boxed<'_, Snapshot>;
    fn read_inventory(&self) -> Boxed<'_, Vec<ManagedObject>>;
    fn read_schema(&self) -> Boxed<'_, SchemaSnapshot>;
    fn session(&self) -> Boxed<'_, Box<dyn DynSession>>;
}

pub trait DynSession: Send {
    fn snapshot(&mut self) -> Boxed<'_, Snapshot>;
    fn record<'a>(&'a mut self, change: &'a HistoryChange) -> Boxed<'a, ()>;
    fn seeds(&mut self) -> Boxed<'_, Vec<SeedRecord>>;
    fn record_seed<'a>(&'a mut self, name: &'a str, checksum: &'a Checksum) -> Boxed<'a, ()>;
    fn journal<'a>(&'a mut self, entry: &'a JournalEntry) -> Boxed<'a, ()>;
    fn inspect(&mut self) -> Boxed<'_, SchemaSnapshot>;
    fn lock<'a>(&'a mut self, owner: &'a RunId, policy: &'a LockPolicy) -> Boxed<'a, LockOutcome>;
    fn unlock(&mut self) -> Boxed<'_, ()>;
    fn begin(&mut self) -> Boxed<'_, Box<dyn DynTx + '_>>;
    fn statements<'a>(&'a mut self, operation: &'a Operation) -> Boxed<'a, Vec<String>>;
    fn run<'a>(&'a mut self, statement: &'a str) -> Boxed<'a, ()>;
    fn inventory(&mut self) -> Boxed<'_, Vec<ManagedObject>>;
    fn close<'a>(self: Box<Self>) -> Boxed<'a, ()>
    where
        Self: 'a;
}

pub trait DynTx: Send {
    fn snapshot(&mut self) -> Boxed<'_, Snapshot>;
    fn record<'a>(&'a mut self, change: &'a HistoryChange) -> Boxed<'a, ()>;
    fn seeds(&mut self) -> Boxed<'_, Vec<SeedRecord>>;
    fn record_seed<'a>(&'a mut self, name: &'a str, checksum: &'a Checksum) -> Boxed<'a, ()>;
    fn journal<'a>(&'a mut self, entry: &'a JournalEntry) -> Boxed<'a, ()>;
    fn execute<'a>(&'a mut self, operation: &'a Operation) -> Boxed<'a, ()>;
    fn run<'a>(&'a mut self, statement: &'a str) -> Boxed<'a, ()>;
    fn insert_rows<'a>(&'a mut self, table: &'a Identifier, rows: &'a [SeedRow]) -> Boxed<'a, ()>;
    fn settle(&mut self) -> Boxed<'_, ()>;
    fn commit<'a>(self: Box<Self>) -> Boxed<'a, ()>
    where
        Self: 'a;
    fn rollback<'a>(self: Box<Self>) -> Boxed<'a, ()>
    where
        Self: 'a;
}

impl<D: Driver> DynDriver for D
where
    D::Session: 'static,
{
    fn backend(&self) -> Backend {
        Driver::backend(self)
    }
    fn target(&self) -> String {
        Driver::target(self)
    }
    fn capability(&self, operation: &Operation) -> Capability {
        Driver::capability(self, operation)
    }
    fn batch_atomic(&self) -> bool {
        Driver::batch_atomic(self)
    }
    fn reset_atomic(&self) -> bool {
        Driver::reset_atomic(self)
    }
    fn fails_cleanly(&self, operation: &Operation, statement: &str) -> bool {
        Driver::fails_cleanly(self, operation, statement)
    }
    fn transaction_control(&self, operation: &Operation) -> Vec<(usize, String)> {
        Driver::transaction_control(self, operation)
    }
    fn outside_only(&self, operation: &Operation) -> Vec<(usize, String)> {
        Driver::outside_only(self, operation)
    }
    fn read_missing<'a>(&'a self, operations: &'a [Operation]) -> Boxed<'a, Vec<String>> {
        Box::pin(Driver::read_missing(self, operations))
    }
    fn read_leftovers<'a>(
        &'a self,
        replay: &'a [Operation],
        reset: &'a [Operation],
    ) -> Boxed<'a, Vec<String>> {
        Box::pin(Driver::read_leftovers(self, replay, reset))
    }
    fn preview(&self, operation: &Operation) -> Outcome<Vec<String>> {
        Driver::preview(self, operation)
    }
    fn read_snapshot(&self) -> Boxed<'_, Snapshot> {
        Box::pin(Driver::read_snapshot(self))
    }
    fn read_inventory(&self) -> Boxed<'_, Vec<ManagedObject>> {
        Box::pin(Driver::read_inventory(self))
    }
    fn read_schema(&self) -> Boxed<'_, SchemaSnapshot> {
        Box::pin(Driver::read_schema(self))
    }
    fn session(&self) -> Boxed<'_, Box<dyn DynSession>> {
        Box::pin(async move {
            let session = Driver::session(self).await?;
            Ok(Box::new(session) as Box<dyn DynSession>)
        })
    }
}

impl<S: Session> DynSession for S {
    fn snapshot(&mut self) -> Boxed<'_, Snapshot> {
        Box::pin(HistoryStore::snapshot(self))
    }
    fn record<'a>(&'a mut self, change: &'a HistoryChange) -> Boxed<'a, ()> {
        Box::pin(HistoryStore::record(self, change))
    }
    fn seeds(&mut self) -> Boxed<'_, Vec<SeedRecord>> {
        Box::pin(HistoryStore::seeds(self))
    }
    fn record_seed<'a>(&'a mut self, name: &'a str, checksum: &'a Checksum) -> Boxed<'a, ()> {
        Box::pin(HistoryStore::record_seed(self, name, checksum))
    }
    fn journal<'a>(&'a mut self, entry: &'a JournalEntry) -> Boxed<'a, ()> {
        Box::pin(JournalStore::journal(self, entry))
    }
    fn inspect(&mut self) -> Boxed<'_, SchemaSnapshot> {
        Box::pin(SchemaInspector::inspect(self))
    }
    fn lock<'a>(&'a mut self, owner: &'a RunId, policy: &'a LockPolicy) -> Boxed<'a, LockOutcome> {
        Box::pin(Session::lock(self, owner, policy))
    }
    fn unlock(&mut self) -> Boxed<'_, ()> {
        Box::pin(Session::unlock(self))
    }
    fn begin(&mut self) -> Boxed<'_, Box<dyn DynTx + '_>> {
        Box::pin(async move {
            let tx = Session::begin(self).await?;
            Ok(Box::new(tx) as Box<dyn DynTx + '_>)
        })
    }
    fn statements<'a>(&'a mut self, operation: &'a Operation) -> Boxed<'a, Vec<String>> {
        Box::pin(Session::statements(self, operation))
    }
    fn run<'a>(&'a mut self, statement: &'a str) -> Boxed<'a, ()> {
        Box::pin(Session::run(self, statement))
    }
    fn inventory(&mut self) -> Boxed<'_, Vec<ManagedObject>> {
        Box::pin(Session::inventory(self))
    }
    fn close<'a>(self: Box<Self>) -> Boxed<'a, ()>
    where
        Self: 'a,
    {
        Box::pin(Session::close(*self))
    }
}

impl<T: Tx> DynTx for T {
    fn snapshot(&mut self) -> Boxed<'_, Snapshot> {
        Box::pin(HistoryStore::snapshot(self))
    }
    fn record<'a>(&'a mut self, change: &'a HistoryChange) -> Boxed<'a, ()> {
        Box::pin(HistoryStore::record(self, change))
    }
    fn seeds(&mut self) -> Boxed<'_, Vec<SeedRecord>> {
        Box::pin(HistoryStore::seeds(self))
    }
    fn record_seed<'a>(&'a mut self, name: &'a str, checksum: &'a Checksum) -> Boxed<'a, ()> {
        Box::pin(HistoryStore::record_seed(self, name, checksum))
    }
    fn journal<'a>(&'a mut self, entry: &'a JournalEntry) -> Boxed<'a, ()> {
        Box::pin(JournalStore::journal(self, entry))
    }
    fn execute<'a>(&'a mut self, operation: &'a Operation) -> Boxed<'a, ()> {
        Box::pin(Tx::execute(self, operation))
    }
    fn run<'a>(&'a mut self, statement: &'a str) -> Boxed<'a, ()> {
        Box::pin(Tx::run(self, statement))
    }
    fn insert_rows<'a>(&'a mut self, table: &'a Identifier, rows: &'a [SeedRow]) -> Boxed<'a, ()> {
        Box::pin(Tx::insert_rows(self, table, rows))
    }
    fn settle(&mut self) -> Boxed<'_, ()> {
        Box::pin(Tx::settle(self))
    }
    fn commit<'a>(self: Box<Self>) -> Boxed<'a, ()>
    where
        Self: 'a,
    {
        Box::pin(Tx::commit(*self))
    }
    fn rollback<'a>(self: Box<Self>) -> Boxed<'a, ()>
    where
        Self: 'a,
    {
        Box::pin(Tx::rollback(*self))
    }
}
