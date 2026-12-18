//! `GET_LOCK(name, 0)` polled like D8 (D13). The lock is connection-scoped,
//! survives `COMMIT`, ends with the connection and exists on one server.
use std::time::{Duration, Instant};

use migrater_core::{DriverError, LockBusy, LockPolicy};
use sqlx::mysql::MySqlConnection;

use crate::common::Classify;

/// `migrater:` and 16 hex digits; MySQL allows 64 characters.
pub(crate) fn name(key: i64) -> String {
    format!("migrater:{:016x}", key.cast_unsigned())
}

pub(crate) async fn acquire(
    conn: &mut MySqlConnection,
    key: i64,
    policy: &LockPolicy,
) -> Result<Duration, DriverError> {
    let started = Instant::now();
    loop {
        let taken: Option<i64> = sqlx::query_scalar("SELECT GET_LOCK(?, 0)")
            .bind(name(key))
            .fetch_one(&mut *conn)
            .await
            .classified()?;
        if taken == Some(1) {
            return Ok(started.elapsed());
        }
        if started.elapsed() >= policy.wait {
            return Err(Box::new(LockBusy(started.elapsed())));
        }
        tokio::time::sleep(policy.poll).await;
    }
}

pub(crate) async fn release(conn: &mut MySqlConnection, key: i64) -> Result<(), DriverError> {
    let released: Option<i64> = sqlx::query_scalar("SELECT RELEASE_LOCK(?)")
        .bind(name(key))
        .fetch_one(&mut *conn)
        .await
        .classified()?;
    if released == Some(1) {
        Ok(())
    } else {
        Err("the named lock was not held; close the connection".into())
    }
}
