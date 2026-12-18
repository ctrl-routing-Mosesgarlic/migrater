use std::future::Future;
use std::pin::Pin;

use migrater_schema::Operation;

use crate::{Checksum, DriverError, Step, Version};

type Outcome<T> = std::result::Result<T, DriverError>;
type Boxed<'a, T> = Pin<Box<dyn Future<Output = Outcome<T>> + Send + 'a>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedRow {
    pub version: Version,
    pub name: String,
    pub checksum: Checksum,
    pub batch: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Snapshot {
    pub applied: Vec<AppliedRow>,
}

/// One database. Implemented once per backend.
pub trait Driver: Send + Sync {
    type Session: Session;
    /// Must not create the database, the history table or a lock.
    fn read_snapshot(&self) -> impl Future<Output = Outcome<Snapshot>> + Send;
    /// A single connection, owned by this run until it is dropped.
    fn session(&self) -> impl Future<Output = Outcome<Self::Session>> + Send;
}

pub trait Session: Send {
    /// Borrows the session, so a transaction cannot outlive its connection
    /// and a second one cannot start while the first is open.
    type Tx<'s>: Tx
    where
        Self: 's;
    /// Takes the write lock before returning.
    fn begin_locked(&mut self) -> impl Future<Output = Outcome<Self::Tx<'_>>> + Send;
    /// Closes the connection and waits for it. Dropping would only close it
    /// in the background, after the caller has reported success.
    fn close(self) -> impl Future<Output = Outcome<()>> + Send;
}

pub trait Tx: Send {
    fn snapshot(&mut self) -> impl Future<Output = Outcome<Snapshot>> + Send;
    fn execute(&mut self, operation: &Operation) -> impl Future<Output = Outcome<()>> + Send;
    fn record(&mut self, step: &Step, batch: i64) -> impl Future<Output = Outcome<()>> + Send;
    fn commit(self) -> impl Future<Output = Outcome<()>> + Send;
    fn rollback(self) -> impl Future<Output = Outcome<()>> + Send;
}

/// Object-safe mirror for choosing a backend at run time. Blanket
/// implementations keep it out of driver code.
pub trait DynDriver: Send + Sync {
    fn read_snapshot(&self) -> Boxed<'_, Snapshot>;
    fn session(&self) -> Boxed<'_, Box<dyn DynSession>>;
}

pub trait DynSession: Send {
    fn begin_locked(&mut self) -> Boxed<'_, Box<dyn DynTx + '_>>;
    fn close<'a>(self: Box<Self>) -> Boxed<'a, ()>
    where
        Self: 'a;
}

pub trait DynTx: Send {
    fn snapshot(&mut self) -> Boxed<'_, Snapshot>;
    fn execute<'a>(&'a mut self, operation: &'a Operation) -> Boxed<'a, ()>;
    fn record<'a>(&'a mut self, step: &'a Step, batch: i64) -> Boxed<'a, ()>;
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
    fn read_snapshot(&self) -> Boxed<'_, Snapshot> {
        Box::pin(Driver::read_snapshot(self))
    }

    fn session(&self) -> Boxed<'_, Box<dyn DynSession>> {
        Box::pin(async move {
            let session = Driver::session(self).await?;
            Ok(Box::new(session) as Box<dyn DynSession>)
        })
    }
}

impl<S: Session> DynSession for S {
    fn begin_locked(&mut self) -> Boxed<'_, Box<dyn DynTx + '_>> {
        Box::pin(async move {
            let tx = Session::begin_locked(self).await?;
            Ok(Box::new(tx) as Box<dyn DynTx + '_>)
        })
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
        Box::pin(Tx::snapshot(self))
    }
    fn execute<'a>(&'a mut self, operation: &'a Operation) -> Boxed<'a, ()> {
        Box::pin(Tx::execute(self, operation))
    }
    fn record<'a>(&'a mut self, step: &'a Step, batch: i64) -> Boxed<'a, ()> {
        Box::pin(Tx::record(self, step, batch))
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
