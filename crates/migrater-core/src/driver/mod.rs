//! The boundary every backend implements. Drivers implement the generic
//! traits here; the engine holds the boxed mirrors in [`dynamic`] so a
//! backend can be chosen at run time (M8).
mod capability;
pub mod dynamic;
mod store;

use std::future::Future;

use migrater_schema::{Backend, Operation};

pub use capability::Capability;
pub use store::{
    HistoryStore, InspectedColumn, InspectedIndex, InspectedObject, JournalStore, SchemaInspector,
    SchemaSnapshot,
};

use crate::{DriverError, LockOutcome, LockPolicy, ManagedObject, RunId, Snapshot};

pub(crate) type Outcome<T> = std::result::Result<T, DriverError>;

/// One database and project scope. Implemented once per backend.
pub trait Driver: Send + Sync {
    type Session: Session;

    fn backend(&self) -> Backend;

    /// The connection, without secrets, for display (R8).
    fn target(&self) -> String;

    /// Whether an operation can run inside a transaction here. Answered
    /// before the first write.
    fn capability(&self, operation: &Operation) -> Capability;

    /// Whether a whole batch can share one transaction (SQLite). Otherwise
    /// each migration gets its own.
    fn batch_atomic(&self) -> bool;

    /// Whether `migrate:fresh` can share one transaction between its reset
    /// and the migrations that follow (ADR 0024).
    fn reset_atomic(&self) -> bool {
        self.batch_atomic()
    }

    /// Objects that exist now, that `reset` does not drop, and that raw SQL
    /// in `replay` would fail to create again. Read under the same rule as
    /// `read_snapshot`.
    fn read_leftovers(
        &self,
        replay: &[Operation],
        reset: &[Operation],
    ) -> impl Future<Output = Outcome<Vec<String>>> + Send {
        let _ = (replay, reset);
        async { Ok(Vec::new()) }
    }

    /// Objects that raw SQL in `operations` creates for good and that do not
    /// exist. Read under the same rule as `read_snapshot`.
    fn read_missing(
        &self,
        operations: &[Operation],
    ) -> impl Future<Output = Outcome<Vec<String>>> + Send {
        let _ = operations;
        async { Ok(Vec::new()) }
    }

    /// The statements an operation would run, for dry runs. Reads nothing.
    /// Returns as many entries as [`Session::statements`], which the
    /// journal numbers.
    fn preview(&self, operation: &Operation) -> Outcome<Vec<String>>;

    /// The statements of an operation that would fail inside a transaction,
    /// each with its line in the text. Reads nothing.
    fn outside_only(&self, operation: &Operation) -> Vec<(usize, String)> {
        let _ = operation;
        Vec::new()
    }

    /// The statements of an operation that begin or end a transaction, each
    /// with its line in the text. Reads nothing.
    fn transaction_control(&self, operation: &Operation) -> Vec<(usize, String)> {
        let _ = operation;
        Vec::new()
    }

    /// Whether a statement of this operation that fails outside a
    /// transaction has changed nothing for certain.
    fn fails_cleanly(&self, operation: &Operation, statement: &str) -> bool {
        let _ = (operation, statement);
        true
    }

    /// Must not create the database, the history table, a lock or a file (D1).
    fn read_snapshot(&self) -> impl Future<Output = Outcome<Snapshot>> + Send;

    /// The managed objects, read under the same rule as `read_snapshot`.
    fn read_inventory(&self) -> impl Future<Output = Outcome<Vec<ManagedObject>>> + Send;

    /// The actual schema, read under the same rule as `read_snapshot`.
    fn read_schema(&self) -> impl Future<Output = Outcome<SchemaSnapshot>> + Send;

    /// A single dedicated connection, owned by this run until it is closed.
    fn session(&self) -> impl Future<Output = Outcome<Self::Session>> + Send;
}

/// The run's one connection (D2). Every store and inspector used during a
/// run is this session or a transaction borrowed from it.
pub trait Session: HistoryStore + JournalStore + SchemaInspector + Send {
    /// Borrows the session, so a transaction cannot outlive its connection
    /// and a second one cannot start while the first is open.
    type Tx<'s>: Tx
    where
        Self: 's;

    /// Takes the project's lock or lease, polling up to `policy.wait`, and
    /// creates the bookkeeping tables if this is the first write.
    fn lock(
        &mut self,
        owner: &RunId,
        policy: &LockPolicy,
    ) -> impl Future<Output = Outcome<LockOutcome>> + Send;

    /// Releases the lock. An error means the caller must close, not reuse,
    /// the connection.
    fn unlock(&mut self) -> impl Future<Output = Outcome<()>> + Send;

    /// Starts a transaction. SQLite takes the write lock here (D4).
    fn begin(&mut self) -> impl Future<Output = Outcome<Self::Tx<'_>>> + Send;

    /// Renders an operation to the statements a journaled step runs one at
    /// a time. May inspect the schema (a SQLite rebuild does).
    fn statements(
        &mut self,
        operation: &Operation,
    ) -> impl Future<Output = Outcome<Vec<String>>> + Send;

    /// Runs exactly one statement outside a transaction (D9, D10).
    fn run(&mut self, statement: &str) -> impl Future<Output = Outcome<()>> + Send;

    /// The managed objects, read through this session.
    fn inventory(&mut self) -> impl Future<Output = Outcome<Vec<ManagedObject>>> + Send;

    /// Closes the connection and waits for it. Dropping would only close it
    /// in the background, after the caller has reported success.
    fn close(self) -> impl Future<Output = Outcome<()>> + Send;
}

/// A transaction on the run's session.
pub trait Tx: HistoryStore + JournalStore + Send {
    /// Runs one operation, possibly as several statements.
    fn execute(&mut self, operation: &Operation) -> impl Future<Output = Outcome<()>> + Send;

    /// Runs one raw statement, for native custom steps.
    fn run(&mut self, statement: &str) -> impl Future<Output = Outcome<()>> + Send;

    /// Inserts seed rows into a table.
    fn insert_rows(
        &mut self,
        table: &migrater_schema::Identifier,
        rows: &[crate::SeedRow],
    ) -> impl Future<Output = Outcome<()>> + Send;

    /// Between two migrations that share this transaction: does what the end
    /// of the first one's own transaction would have done.
    fn settle(&mut self) -> impl Future<Output = Outcome<()>> + Send {
        async { Ok(()) }
    }

    fn commit(self) -> impl Future<Output = Outcome<()>> + Send;
    fn rollback(self) -> impl Future<Output = Outcome<()>> + Send;
}

pub use dynamic::{DynDriver, DynSession, DynTx};
