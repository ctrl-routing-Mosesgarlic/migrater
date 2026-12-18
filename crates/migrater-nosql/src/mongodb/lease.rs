//! A lease, not a lock (D15). Acquisition and renewal are one
//! `findOneAndUpdate`; `$$NOW` is an aggregation variable, so the expiry
//! comparison sits inside `$expr`. The token changes on every change of
//! owner and fences every journal and history write.
use std::time::{Duration, Instant};

use migrater_core::{DriverError, LockBusy, LockPolicy};
use mongodb::bson::{Bson, Document, doc};
use mongodb::options::{ReturnDocument, WriteConcern};
use mongodb::{Database, error::ErrorKind};

use crate::mongodb::classify;

pub(crate) const COLLECTION: &str = "_migrater_lock";

fn is_duplicate(error: &mongodb::error::Error) -> bool {
    match error.kind.as_ref() {
        ErrorKind::Command(command) => command.code == 11000,
        ErrorKind::Write(mongodb::error::WriteFailure::WriteError(write)) => write.code == 11000,
        _ => error.to_string().contains("E11000"),
    }
}

/// One attempt: the lease's token when this owner now holds it.
///
/// Two atomic single-document steps (ADR 0019). MongoDB refuses `$expr` in
/// the query of an upsert (code 224, `QueryFeatureNotAllowed`, reproduced on
/// 8.3.13), so the expiry test and the creation cannot share one call:
/// 1. renew our own lease or take over an expired one, without upsert;
/// 2. create the lease when none exists, with an upsert whose filter has no
///    `$expr`; a duplicate key there means another run holds it.
async fn attempt(
    db: &Database,
    project: &str,
    owner: &str,
    lease: Duration,
) -> Result<Option<i64>, DriverError> {
    let ttl = i64::try_from(lease.as_millis()).unwrap_or(i64::MAX);
    let leases = db.collection::<Document>(COLLECTION);
    let takeover = leases
        .find_one_and_update(
            doc! {
                "_id": project,
                "$or": [ { "owner": owner }, { "$expr": { "$lt": ["$expires_at", "$$NOW"] } } ],
            },
            vec![doc! { "$set": {
                "token": { "$cond": [ { "$eq": ["$owner", owner] }, "$token", { "$add": ["$token", Bson::Int64(1)] } ] },
                "owner": owner,
                "expires_at": { "$add": ["$$NOW", Bson::Int64(ttl)] },
            } }],
        )
        .return_document(ReturnDocument::After)
        .write_concern(WriteConcern::majority())
        .await
        .map_err(classify)?;
    if let Some(lease) = takeover {
        return Ok(Some(lease.get_i64("token")?));
    }
    let created = leases
        .find_one_and_update(
            doc! { "_id": project, "owner": { "$exists": false } },
            vec![doc! { "$set": {
                "owner": owner,
                "token": Bson::Int64(1),
                "expires_at": { "$add": ["$$NOW", Bson::Int64(ttl)] },
            } }],
        )
        .upsert(true)
        .return_document(ReturnDocument::After)
        .write_concern(WriteConcern::majority())
        .await;
    match created {
        Ok(Some(lease)) => Ok(Some(lease.get_i64("token")?)),
        Ok(None) => Ok(None),
        // Another run holds an unexpired lease: the upsert collided on `_id`.
        Err(error) if is_duplicate(&error) => Ok(None),
        Err(error) => Err(classify(error)),
    }
}

/// Polls until the lease is ours or `policy.wait` runs out (exit 4).
pub(crate) async fn acquire(
    db: &Database,
    project: &str,
    owner: &str,
    policy: &LockPolicy,
) -> Result<(i64, Duration), DriverError> {
    let started = Instant::now();
    loop {
        if let Some(token) = attempt(db, project, owner, policy.lease).await? {
            return Ok((token, started.elapsed()));
        }
        if started.elapsed() >= policy.wait {
            return Err(Box::new(LockBusy(started.elapsed())));
        }
        tokio::time::sleep(policy.poll).await;
    }
}

/// Renews the lease; fails when another run took it over.
pub(crate) async fn renew(
    db: &Database,
    project: &str,
    owner: &str,
    token: i64,
    lease: Duration,
) -> Result<(), DriverError> {
    let ttl = i64::try_from(lease.as_millis()).unwrap_or(i64::MAX);
    let renewed = db
        .collection::<Document>(COLLECTION)
        .find_one_and_update(
            doc! { "_id": project, "owner": owner, "token": token },
            vec![doc! { "$set": { "expires_at": { "$add": ["$$NOW", Bson::Int64(ttl)] } } }],
        )
        .write_concern(WriteConcern::majority())
        .await
        .map_err(classify)?;
    match renewed {
        Some(_) => Ok(()),
        None => Err(
            "the migration lease was taken over by another run; stopping before the next step"
                .into(),
        ),
    }
}

/// The fence: the lease document must still carry this run's token.
pub(crate) fn fence(project: &str, owner: &str, token: i64) -> Document {
    doc! { "_id": project, "owner": owner, "token": token }
}

pub(crate) async fn release(
    db: &Database,
    project: &str,
    owner: &str,
    token: i64,
) -> Result<(), DriverError> {
    db.collection::<Document>(COLLECTION)
        .delete_one(fence(project, owner, token))
        .await
        .map_err(classify)?;
    Ok(())
}
