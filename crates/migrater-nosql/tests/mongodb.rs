//! MongoDB specifics on a real server (`MIGRATER_TEST_MONGODB_URL`):
//! idempotent commands and validated bookkeeping (D15, D16).
#![cfg(feature = "mongodb")]
#![allow(
    clippy::unwrap_used,
    reason = "test helpers are outside #[test] functions"
)]

use migrater_core::config::Tls;
use migrater_core::{Driver, HistoryStore, LockPolicy, RunId, Secret, Session};
use migrater_nosql::Mongodb;
use mongodb::bson::{Document, doc};

fn server() -> Option<String> {
    match std::env::var("MIGRATER_TEST_MONGODB_URL") {
        Ok(url) if !url.is_empty() => Some(url),
        _ => {
            assert!(
                std::env::var("CI").as_deref() != Ok("true"),
                "MIGRATER_TEST_MONGODB_URL is required in CI"
            );
            None
        }
    }
}

fn named(base: &str, name: &str) -> String {
    let (head, tail) = base.split_once("://").unwrap();
    let (authority, rest) = tail.split_once('/').unwrap();
    let query = rest
        .split_once('?')
        .map(|(_, q)| format!("?{q}"))
        .unwrap_or_default();
    format!("{head}://{authority}/{name}{query}")
}

#[tokio::test]
async fn commands_are_idempotent_and_bookkeeping_is_validated() {
    let Some(base) = server() else { return };
    let url = named(&base, "nosql_driver_test");
    let client = mongodb::Client::with_uri_str(&url).await.unwrap();
    client.database("nosql_driver_test").drop().await.unwrap();
    let driver = Mongodb::connect(&Secret::new(url.clone()), "nosql", Tls::VerifyFull).unwrap();
    assert!(driver.read_snapshot().await.unwrap().applied.is_empty());
    assert!(
        client
            .database("nosql_driver_test")
            .list_collection_names()
            .await
            .unwrap()
            .is_empty(),
        "D1: the read created nothing"
    );
    let mut session = driver.session().await.unwrap();
    session
        .lock(&RunId::generate(), &LockPolicy::default())
        .await
        .unwrap();
    for _ in 0..2 {
        session.run(r#"{"create":"users"}"#).await.unwrap();
        session.run(r#"{"createIndexes":"users","indexes":[{"key":{"email":1},"name":"users_email","unique":true}]}"#).await.unwrap();
        session
            .run(r#"{"dropIndexes":"users","index":"missing_index"}"#)
            .await
            .unwrap();
    }
    session.run(r#"{"drop":"users"}"#).await.unwrap();
    session.run(r#"{"drop":"users"}"#).await.unwrap();
    assert!(session.snapshot().await.unwrap().applied.is_empty());
    let history = client
        .database("nosql_driver_test")
        .collection::<Document>("_migrater_history");
    assert!(
        history
            .insert_one(doc! { "project": "nosql", "version": "not a number" })
            .await
            .is_err(),
        "the contract validator rejects a malformed row"
    );
    session.unlock().await.unwrap();
    session.close().await.unwrap();
    client.shutdown().await;
}
