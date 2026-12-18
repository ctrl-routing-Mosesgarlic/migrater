//! MongoDB for Migrater: a lease with a fencing token (D15), journaled and
//! idempotent document operations (D16), and bookkeeping collections from
//! `contracts/history/mongodb`. Compiled only with the `mongodb` feature.
#[cfg(feature = "mongodb")]
mod mongodb;

#[cfg(feature = "mongodb")]
pub use crate::mongodb::{Mongodb, MongodbSession, MongodbTx};
