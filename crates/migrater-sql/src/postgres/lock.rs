//! A session advisory lock taken by polling `pg_try_advisory_lock` in
//! autocommit (D8). A waiter blocked in `pg_advisory_lock` deadlocks with
//! the holder's `CREATE INDEX CONCURRENTLY`; polling does not.
use std::time::{Duration, Instant};

use migrater_core::{DriverError, LockBusy, LockPolicy};
use sqlx::postgres::PgConnection;

use crate::common::Classify;

pub(crate) async fn acquire(
    conn: &mut PgConnection,
    key: i64,
    policy: &LockPolicy,
) -> Result<Duration, DriverError> {
    let started = Instant::now();
    loop {
        let taken: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1)")
            .bind(key)
            .fetch_one(&mut *conn)
            .await
            .classified()?;
        if taken {
            return Ok(started.elapsed());
        }
        if started.elapsed() >= policy.wait {
            return Err(Box::new(LockBusy(started.elapsed())));
        }
        tokio::time::sleep(policy.poll).await;
    }
}

/// Releases the lock. An error means the caller must close the connection,
/// which releases it on the server.
pub(crate) async fn release(conn: &mut PgConnection, key: i64) -> Result<(), DriverError> {
    let released: bool = sqlx::query_scalar("SELECT pg_advisory_unlock($1)")
        .bind(key)
        .fetch_one(&mut *conn)
        .await
        .classified()?;
    if released {
        Ok(())
    } else {
        Err("the advisory lock was not held; close the connection".into())
    }
}
