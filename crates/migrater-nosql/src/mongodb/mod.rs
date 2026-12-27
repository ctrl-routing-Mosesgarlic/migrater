//! MongoDB 4.4 and later, replica set or standalone. Every document
//! operation is journaled and idempotent (D9, D16); a lease with a fencing
//! token serialises runs (D15). Transactions are used only on replica sets,
//! only for Migrater's own rows.
mod inspect;
mod json;
mod lease;
mod reconcile;
mod render;

use std::time::Duration;

use migrater_core::config::Tls;
use migrater_core::{
    AppliedRow, Capability, Checksum, ConfigurationError, ConnectionLost, Direction, Driver,
    DriverError, Error, HistoryChange, HistoryStore, InventoryChange, JournalEntry, JournalStore,
    LockOutcome, LockPolicy, ManagedObject, OpenStep, Phase, RedactedTarget, ResolvedConfig, RunId,
    SchemaInspector, SchemaSnapshot, Secret, SeedRecord, SeedRow, SeedValue, Session, Snapshot,
    StatementError, StepResult, Tx, Version,
};
use migrater_schema::{Backend, Identifier, ObjectRef, Operation};
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::error::ErrorKind;
use mongodb::options::{ClientOptions, FindOptions, Tls as MongoTls, TlsOptions};
use mongodb::{Client, ClientSession, Database};

use json::Json;

type Outcome<T> = Result<T, DriverError>;

const CONTRACT: &str = include_str!("../../contracts/history/mongodb/0001_bookkeeping.json");

/// A dropped or unreachable server means the statement's outcome is unknown.
pub(crate) fn classify(error: mongodb::error::Error) -> DriverError {
    match error.kind.as_ref() {
        ErrorKind::Io(_)
        | ErrorKind::ConnectionPoolCleared { .. }
        | ErrorKind::ServerSelection { .. } => Box::new(ConnectionLost(error.to_string())),
        _ => Box::new(error),
    }
}

/// A write command replies `ok: 1` even when some of its writes failed, and
/// lists those inside the reply. How many succeeded it does not say reliably.
fn accepted(reply: &Document) -> Result<(), DriverError> {
    let failed = reply
        .get_array("writeErrors")
        .ok()
        .and_then(|errors| errors.first())
        .and_then(Bson::as_document)
        .or_else(|| reply.get_document("writeConcernError").ok());
    match failed {
        None => Ok(()),
        Some(error) => {
            let message = error.get_str("errmsg").unwrap_or("a write failed");
            let failure = StatementError::new(message, None, message.into());
            // FailedToParse and ConflictingUpdateOperators: the update itself
            // is wrong, so the server never started it.
            let refused = matches!(
                error.get("code"),
                Some(Bson::Int32(9 | 40) | Bson::Int64(9 | 40))
            );
            Err(Box::new(if refused {
                failure.untouched()
            } else {
                failure.leaving("may have left some documents changed; look at them")
            }))
        }
    }
}

/// A MongoDB database and the project scope.
#[derive(Debug, Clone)]
pub struct Mongodb {
    url: Secret,
    target: String,
    project: String,
    database: String,
    tls: Tls,
}

impl Mongodb {
    /// From a URL kept secret, which must name the database
    /// (`mongodb://host/app`).
    pub fn connect(url: &Secret, project: &str, tls: Tls) -> Result<Self, DriverError> {
        let raw = url.expose();
        let after = raw.split_once("://").map(|(_, rest)| rest).ok_or_else(|| {
            ConfigurationError("a MongoDB URL starts with mongodb:// or mongodb+srv://".into())
        })?;
        let database = after
            .split_once('/')
            .map(|(_, path)| path.split(['?', '#']).next().unwrap_or_default())
            .filter(|name| !name.is_empty())
            .ok_or_else(|| {
                ConfigurationError(
                    "the MongoDB URL must name a database: mongodb://host/<database>".into(),
                )
            })?;
        Ok(Self {
            url: url.clone(),
            target: RedactedTarget::from_url(url).to_string(),
            project: project.to_owned(),
            database: database.to_owned(),
            tls,
        })
    }

    pub fn from_config(config: &ResolvedConfig) -> migrater_core::Result<Self> {
        let url = config.connection.url()?;
        Self::connect(&url, &config.project, config.connection.tls).map_err(Error::Driver)
    }

    async fn client(&self) -> Outcome<Client> {
        let mut options = ClientOptions::parse(self.url.expose())
            .await
            .map_err(|error| {
                ConfigurationError(format!(
                    "invalid MongoDB URL: {}",
                    error.to_string().replace(self.url.expose(), "<redacted>")
                ))
            })?;
        options.app_name = Some("migrater".into());
        let local = options.hosts.iter().all(|host| {
            let text = host.to_string();
            text.starts_with("localhost")
                || text.starts_with("127.0.0.1")
                || text.starts_with("[::1]")
        });
        match self.tls {
            Tls::Disabled => options.tls = Some(MongoTls::Disabled),
            _ if !local && options.tls.is_none() => {
                options.tls = Some(MongoTls::Enabled(TlsOptions::default()));
            }
            _ => {}
        }
        Client::with_options(options).map_err(classify)
    }
}

fn now() -> Bson {
    Bson::DateTime(DateTime::now())
}

fn shown(when: Option<&Bson>) -> String {
    match when {
        Some(Bson::DateTime(at)) => {
            let seconds = at.timestamp_millis().div_euclid(1000);
            let (year, month, day) = migrater_core::civil_from_unix(seconds);
            let second = seconds.rem_euclid(86_400);
            format!(
                "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}",
                second / 3600,
                second / 60 % 60,
                second % 60
            )
        }
        _ => String::new(),
    }
}

/// Reads go to collections that may not exist yet; a missing collection
/// reads as empty and nothing is created (D1).
async fn snapshot(db: &Database, project: &str) -> Outcome<Snapshot> {
    let mut snapshot = Snapshot::default();
    let mut cursor = db
        .collection::<Document>("_migrater_history")
        .find(doc! { "project": project })
        .with_options(FindOptions::builder().sort(doc! { "ordinal": 1 }).build())
        .await
        .map_err(classify)?;
    while cursor.advance().await.map_err(classify)? {
        let row = cursor.deserialize_current().map_err(classify)?;
        snapshot.applied.push(AppliedRow {
            version: Version::new(u64::try_from(row.get_i64("version")?)?)?,
            name: row.get_str("name")?.to_owned(),
            checksum: Checksum::from_stored(row.get_str("checksum")?.to_owned()),
            down_checksum: Checksum::from_stored(row.get_str("down_checksum")?.to_owned()),
            batch: row.get_i64("batch")?,
            ordinal: row.get_i64("ordinal")?,
            applied_at: shown(row.get("applied_at")),
        });
    }
    let mut cursor = db
        .collection::<Document>("_migrater_journal")
        .find(doc! { "project": project })
        .with_options(FindOptions::builder().sort(doc! { "_id": 1 }).build())
        .await
        .map_err(classify)?;
    let mut rows = Vec::new();
    while cursor.advance().await.map_err(classify)? {
        rows.push(cursor.deserialize_current().map_err(classify)?);
    }
    let key = |row: &Document| -> Outcome<(String, i64, String, i64)> {
        let step = match row.get("step") {
            Some(Bson::Int32(step)) => i64::from(*step),
            Some(Bson::Int64(step)) => *step,
            _ => return Err("journal row without a step".into()),
        };
        Ok((
            row.get_str("run_id")?.to_owned(),
            row.get_i64("version")?,
            row.get_str("direction")?.to_owned(),
            step,
        ))
    };
    for row in &rows {
        let (run_id, version, direction, step) = key(row)?;
        if row.get_str("phase")? != "intent"
            || !matches!(direction.as_str(), "up" | "down" | "fresh")
        {
            continue;
        }
        let mut result = None;
        let mut resolved = false;
        for other in &rows {
            let (o_run, o_version, o_direction, o_step) = key(other)?;
            if o_run != run_id || o_version != version || o_step != step {
                continue;
            }
            if o_direction == "recover" {
                resolved = true;
            } else if o_direction == direction && other.get_str("phase")? == "outcome" {
                result = other.get_str("result").ok().and_then(StepResult::parse);
            }
        }
        if resolved || result == Some(StepResult::Ok) {
            continue;
        }
        snapshot.open.push(OpenStep {
            run_id,
            version: u64::try_from(version)?,
            direction: Direction::parse(&direction).ok_or("unknown journal direction")?,
            step: u32::try_from(step)?,
            result,
        });
    }
    Ok(snapshot)
}

async fn inventory(db: &Database, project: &str) -> Outcome<Vec<ManagedObject>> {
    let mut cursor = db
        .collection::<Document>("_migrater_objects")
        .find(doc! { "project": project })
        .with_options(
            FindOptions::builder()
                .sort(doc! { "created_by_version": 1, "_id": 1 })
                .build(),
        )
        .await
        .map_err(classify)?;
    let mut objects = Vec::new();
    while cursor.advance().await.map_err(classify)? {
        let row = cursor.deserialize_current().map_err(classify)?;
        objects.push(ManagedObject {
            object: ObjectRef {
                kind: row.get_str("kind")?.parse()?,
                name: Identifier::new(row.get_str("object_name")?)?,
            },
            created_by: Version::new(u64::try_from(row.get_i64("created_by_version")?)?)?,
        });
    }
    Ok(objects)
}

async fn seeds(db: &Database, project: &str) -> Outcome<Vec<SeedRecord>> {
    let mut cursor = db
        .collection::<Document>("_migrater_seeds")
        .find(doc! { "project": project })
        .await
        .map_err(classify)?;
    let mut found = Vec::new();
    while cursor.advance().await.map_err(classify)? {
        let row = cursor.deserialize_current().map_err(classify)?;
        found.push(SeedRecord {
            name: row.get_str("name")?.to_owned(),
            checksum: Checksum::from_stored(row.get_str("checksum")?.to_owned()),
            run_count: row.get_i64("run_count")?,
        });
    }
    Ok(found)
}

/// The writes of one run: fenced by the lease token, inside a transaction
/// when the server is a replica set.
struct Writer<'a> {
    db: &'a Database,
    project: &'a str,
    owner: &'a str,
    token: Option<i64>,
    run_id: &'a str,
}

impl Writer<'_> {
    async fn fence(&self, session: &mut Option<ClientSession>) -> Outcome<()> {
        let Some(token) = self.token else {
            return Ok(());
        };
        let collection = self.db.collection::<Document>(lease::COLLECTION);
        let filter = lease::fence(self.project, self.owner, token);
        let found = match session {
            Some(session) => collection.find_one(filter).session(session).await,
            None => collection.find_one(filter).await,
        }
        .map_err(classify)?;
        match found {
            Some(_) => Ok(()),
            None => Err(
                "the migration lease was taken over by another run; nothing more was written"
                    .into(),
            ),
        }
    }

    async fn insert(
        &self,
        session: &mut Option<ClientSession>,
        collection: &str,
        row: Document,
    ) -> Outcome<()> {
        let collection = self.db.collection::<Document>(collection);
        match session {
            Some(session) => collection.insert_one(row).session(session).await,
            None => collection.insert_one(row).await,
        }
        .map_err(classify)?;
        Ok(())
    }

    async fn delete(
        &self,
        session: &mut Option<ClientSession>,
        collection: &str,
        filter: Document,
    ) -> Outcome<()> {
        let collection = self.db.collection::<Document>(collection);
        match session {
            Some(session) => collection.delete_many(filter).session(session).await,
            None => collection.delete_many(filter).await,
        }
        .map_err(classify)?;
        Ok(())
    }

    async fn update(
        &self,
        session: &mut Option<ClientSession>,
        collection: &str,
        filter: Document,
        update: Document,
        upsert: bool,
    ) -> Outcome<()> {
        let collection = self.db.collection::<Document>(collection);
        match session {
            Some(session) => {
                collection
                    .update_many(filter, update)
                    .upsert(upsert)
                    .session(session)
                    .await
            }
            None => collection.update_many(filter, update).upsert(upsert).await,
        }
        .map_err(classify)?;
        Ok(())
    }

    async fn journal(
        &self,
        session: &mut Option<ClientSession>,
        entry: &JournalEntry,
    ) -> Outcome<()> {
        self.fence(session).await?;
        let (phase, result) = match entry.phase {
            Phase::Intent => ("intent", None),
            Phase::Outcome(result) => ("outcome", Some(result.as_str())),
        };
        let mut row = doc! {
            "run_id": entry.run_id.as_str(),
            "project": self.project,
            "version": i64::try_from(entry.version)?,
            "direction": entry.direction.as_str(),
            "step": i64::from(entry.step),
            "phase": phase,
            "at": now(),
        };
        if let Some(result) = result {
            row.insert("result", result);
        }
        if let Some(detail) = &entry.detail {
            row.insert("detail", detail.as_str());
        }
        if let Some(token) = self.token {
            row.insert("token", token);
        }
        self.insert(session, "_migrater_journal", row).await
    }

    async fn record(
        &self,
        session: &mut Option<ClientSession>,
        change: &HistoryChange,
    ) -> Outcome<()> {
        self.fence(session).await?;
        match change {
            HistoryChange::Applied { row, objects } => {
                let history = self.db.collection::<Document>("_migrater_history");
                let last = match session {
                    Some(s) => {
                        history
                            .find_one(doc! { "project": self.project })
                            .sort(doc! { "ordinal": -1 })
                            .session(s)
                            .await
                    }
                    None => {
                        history
                            .find_one(doc! { "project": self.project })
                            .sort(doc! { "ordinal": -1 })
                            .await
                    }
                }
                .map_err(classify)?;
                let ordinal = last
                    .and_then(|row| row.get_i64("ordinal").ok())
                    .unwrap_or(0)
                    + 1;
                self.insert(
                    session,
                    "_migrater_history",
                    doc! {
                        "project": self.project,
                        "version": i64::try_from(row.version.get())?,
                        "name": row.name.as_str(),
                        "checksum": row.checksum.as_str(),
                        "down_checksum": row.down_checksum.as_str(),
                        "batch": row.batch,
                        "ordinal": ordinal,
                        "applied_at": now(),
                        "duration_ms": row.duration_ms,
                        "run_id": self.run_id,
                        "tool_version": env!("CARGO_PKG_VERSION"),
                    },
                )
                .await?;
                self.objects(session, objects).await
            }
            HistoryChange::Reverted { version, objects } => {
                self.objects(session, objects).await?;
                let version = i64::try_from(version.get())?;
                self.delete(
                    session,
                    "_migrater_objects",
                    doc! { "project": self.project, "created_by_version": version },
                )
                .await?;
                self.delete(
                    session,
                    "_migrater_history",
                    doc! { "project": self.project, "version": version },
                )
                .await
            }
            HistoryChange::Reset => {
                for collection in ["_migrater_objects", "_migrater_history", "_migrater_seeds"] {
                    self.delete(session, collection, doc! { "project": self.project })
                        .await?;
                }
                Ok(())
            }
        }
    }

    async fn objects(
        &self,
        session: &mut Option<ClientSession>,
        changes: &[InventoryChange],
    ) -> Outcome<()> {
        for change in changes {
            match change {
                InventoryChange::Add { object, version } => {
                    self.update(
                        session,
                        "_migrater_objects",
                        doc! { "kind": object.kind.as_str(), "schema_name": self.db.name(), "object_name": object.name.as_str() },
                        doc! { "$set": { "project": self.project, "created_by_version": i64::try_from(version.get())? } },
                        true,
                    )
                    .await?;
                }
                InventoryChange::Remove(object) => {
                    self.delete(
                        session,
                        "_migrater_objects",
                        doc! { "project": self.project, "kind": object.kind.as_str(), "object_name": object.name.as_str() },
                    )
                    .await?;
                }
                InventoryChange::Rename { from, to } => {
                    self.update(
                        session,
                        "_migrater_objects",
                        doc! { "project": self.project, "kind": from.kind.as_str(), "object_name": from.name.as_str() },
                        doc! { "$set": { "object_name": to.name.as_str() } },
                        false,
                    )
                    .await?;
                }
            }
        }
        Ok(())
    }

    async fn record_seed(
        &self,
        session: &mut Option<ClientSession>,
        name: &str,
        checksum: &Checksum,
    ) -> Outcome<()> {
        self.fence(session).await?;
        self.update(
            session,
            "_migrater_seeds",
            doc! { "project": self.project, "name": name },
            doc! { "$set": { "checksum": checksum.as_str(), "applied_at": now() }, "$inc": { "run_count": 1_i64 } },
            true,
        )
        .await
    }
}

/// Creates Migrater's collections, validators and indexes from the
/// contract, skipping what exists, so concurrent first runs are safe.
async fn bookkeeping(db: &Database) -> Outcome<()> {
    let contract: Json = serde_json::from_str(CONTRACT)?;
    let collections = contract
        .get("collections")
        .and_then(Json::as_array)
        .ok_or("invalid MongoDB bookkeeping contract")?;
    for collection in collections {
        let name = collection
            .get("name")
            .and_then(Json::as_str)
            .ok_or("collection without a name")?;
        if !reconcile::collection_exists(db, name).await? {
            let mut command = doc! { "create": name };
            if let Some(validator) = collection.get("validator") {
                command.insert("validator", render::bson(validator));
            }
            if let Err(error) = db.run_command(command).await {
                // NamespaceExists: another first run created it meanwhile.
                if !matches!(error.kind.as_ref(), ErrorKind::Command(c) if c.code == 48) {
                    return Err(classify(error));
                }
            }
        }
        if let Some(indexes) = collection.get("indexes").and_then(Json::as_array) {
            let specs: Vec<Bson> = indexes
                .iter()
                .map(|index| {
                    Bson::Document(doc! {
                        "key": index.get("keys").map_or(Bson::Null, render::bson),
                        "name": index.get("name").and_then(Json::as_str).unwrap_or_default(),
                        "unique": index.get("unique") == Some(&Json::Bool(true)),
                    })
                })
                .collect();
            db.run_command(doc! { "createIndexes": name, "indexes": specs })
                .await
                .map_err(classify)?;
        }
    }
    let meta = db.collection::<Document>("_migrater_meta");
    let version = match contract.get("internal_version") {
        Some(Json::Int(version)) => *version,
        _ => 1,
    };
    if let Some(found) = meta
        .find_one(doc! {})
        .sort(doc! { "_id": -1 })
        .await
        .map_err(classify)?
    {
        let known = found
            .get_i64("_id")
            .or_else(|_| found.get_i32("_id").map(i64::from))
            .unwrap_or(0);
        if known > version {
            return Err(format!("this database's bookkeeping is at internal version {known}, newer than this Migrater ({version}); upgrade Migrater").into());
        }
        return Ok(());
    }
    meta.update_one(
        doc! { "_id": version },
        doc! { "$setOnInsert": { "applied_at": now() } },
    )
    .upsert(true)
    .await
    .map_err(classify)?;
    Ok(())
}

impl Driver for Mongodb {
    type Session = MongodbSession;

    fn backend(&self) -> Backend {
        Backend::Mongodb
    }

    fn target(&self) -> String {
        self.target.clone()
    }

    fn capability(&self, operation: &Operation) -> Capability {
        if operation.runs_on(Backend::Mongodb) {
            // Index builds and collection changes are not transactional on
            // existing collections; every step is journaled (D16).
            Capability::OutsideTransaction
        } else {
            Capability::Unsupported("SQL operations need a SQL backend")
        }
    }

    /// An update of many documents stops at the one that fails.
    fn fails_cleanly(&self, operation: &Operation, _statement: &str) -> bool {
        !matches!(operation, Operation::UpdateDocuments { .. })
    }

    fn batch_atomic(&self) -> bool {
        false
    }

    fn preview(&self, operation: &Operation) -> Outcome<Vec<String>> {
        match operation {
            Operation::Custom { label } => Ok(vec![format!("// native step `{label}`")]),
            operation => Ok(vec![render::command(operation)?.to_string()]),
        }
    }

    async fn read_snapshot(&self) -> Outcome<Snapshot> {
        let client = self.client().await?;
        let result = snapshot(&client.database(&self.database), &self.project).await;
        client.shutdown().await;
        result
    }

    async fn read_inventory(&self) -> Outcome<Vec<ManagedObject>> {
        let client = self.client().await?;
        let result = inventory(&client.database(&self.database), &self.project).await;
        client.shutdown().await;
        result
    }

    async fn read_schema(&self) -> Outcome<SchemaSnapshot> {
        let client = self.client().await?;
        let result = inspect::inspect(&client.database(&self.database)).await;
        client.shutdown().await;
        result
    }

    async fn session(&self) -> Outcome<MongodbSession> {
        let client = self.client().await?;
        let db = client.database(&self.database);
        let hello = db
            .run_command(doc! { "hello": 1 })
            .await
            .map_err(classify)?;
        let replica = hello.get_str("setName").is_ok();
        Ok(MongodbSession {
            client,
            db,
            project: self.project.clone(),
            replica,
            owner: None,
            token: None,
            lease: LockPolicy::default().lease,
        })
    }
}

/// The run's client, holding the project's lease while locked.
pub struct MongodbSession {
    client: Client,
    db: Database,
    project: String,
    replica: bool,
    owner: Option<String>,
    token: Option<i64>,
    lease: Duration,
}

impl MongodbSession {
    fn writer(&self) -> Writer<'_> {
        Writer {
            db: &self.db,
            project: &self.project,
            owner: self.owner.as_deref().unwrap_or_default(),
            token: self.token,
            run_id: self.owner.as_deref().unwrap_or("unlocked"),
        }
    }

    async fn renew(&self) -> Outcome<()> {
        match (&self.owner, self.token) {
            (Some(owner), Some(token)) => {
                lease::renew(&self.db, &self.project, owner, token, self.lease).await
            }
            _ => Ok(()),
        }
    }
}

impl HistoryStore for MongodbSession {
    async fn snapshot(&mut self) -> Outcome<Snapshot> {
        snapshot(&self.db, &self.project).await
    }

    async fn record(&mut self, change: &HistoryChange) -> Outcome<()> {
        let mut tx = Session::begin(self).await?;
        let written = HistoryStore::record(&mut tx, change).await;
        match written {
            Ok(()) => Tx::commit(tx).await,
            Err(error) => {
                Tx::rollback(tx).await?;
                Err(error)
            }
        }
    }

    async fn seeds(&mut self) -> Outcome<Vec<SeedRecord>> {
        seeds(&self.db, &self.project).await
    }

    async fn record_seed(&mut self, name: &str, checksum: &Checksum) -> Outcome<()> {
        self.writer().record_seed(&mut None, name, checksum).await
    }
}

impl JournalStore for MongodbSession {
    /// Renews the lease first; a lost lease stops the run before the next
    /// statement.
    async fn journal(&mut self, entry: &JournalEntry) -> Outcome<()> {
        self.renew().await?;
        self.writer().journal(&mut None, entry).await
    }
}

impl SchemaInspector for MongodbSession {
    async fn inspect(&mut self) -> Outcome<SchemaSnapshot> {
        inspect::inspect(&self.db).await
    }
}

impl Session for MongodbSession {
    type Tx<'s> = MongodbTx<'s>;

    async fn lock(&mut self, owner: &RunId, policy: &LockPolicy) -> Outcome<LockOutcome> {
        bookkeeping(&self.db).await?;
        let (token, waited) =
            lease::acquire(&self.db, &self.project, owner.as_str(), policy).await?;
        self.owner = Some(owner.as_str().to_owned());
        self.token = Some(token);
        self.lease = policy.lease;
        Ok(LockOutcome { waited })
    }

    async fn unlock(&mut self) -> Outcome<()> {
        if let (Some(owner), Some(token)) = (self.owner.take(), self.token.take()) {
            lease::release(&self.db, &self.project, &owner, token).await?;
        }
        Ok(())
    }

    /// A transaction on replica sets; sequential writes on a standalone
    /// server, where the gap between fence check and write is journaled.
    async fn begin(&mut self) -> Outcome<MongodbTx<'_>> {
        let session = if self.replica {
            let mut session = self.client.start_session().await.map_err(classify)?;
            session.start_transaction().await.map_err(classify)?;
            Some(session)
        } else {
            None
        };
        Ok(MongodbTx {
            owner: self,
            session,
        })
    }

    async fn statements(&mut self, operation: &Operation) -> Outcome<Vec<String>> {
        Ok(vec![render::command(operation)?.to_string()])
    }

    /// Runs one command, skipping it when its effect already exists.
    async fn run(&mut self, statement: &str) -> Outcome<()> {
        let value: Json = serde_json::from_str(statement)?;
        let Json::Object(map) = &value else {
            return Err("a MongoDB statement is one command document".into());
        };
        let mut command = render::document(map);
        if reconcile::already_done(&self.db, &command).await? {
            return Ok(());
        }
        if let Some(Bson::String(from)) = command.get("renameCollection").cloned() {
            let to = command
                .get_str("to")
                .map_err(|e| Box::new(e) as DriverError)?
                .to_owned();
            command.insert("renameCollection", format!("{}.{from}", self.db.name()));
            command.insert("to", format!("{}.{to}", self.db.name()));
            self.client
                .database("admin")
                .run_command(command)
                .await
                .map_err(classify)?;
        } else {
            let reply = self.db.run_command(command).await.map_err(classify)?;
            accepted(&reply)?;
        }
        Ok(())
    }

    async fn inventory(&mut self) -> Outcome<Vec<ManagedObject>> {
        inventory(&self.db, &self.project).await
    }

    async fn close(self) -> Outcome<()> {
        self.client.shutdown().await;
        Ok(())
    }
}

/// Migrater's own rows, in one transaction on a replica set.
pub struct MongodbTx<'s> {
    owner: &'s mut MongodbSession,
    session: Option<ClientSession>,
}

impl HistoryStore for MongodbTx<'_> {
    async fn snapshot(&mut self) -> Outcome<Snapshot> {
        snapshot(&self.owner.db, &self.owner.project).await
    }

    async fn record(&mut self, change: &HistoryChange) -> Outcome<()> {
        let writer = self.owner.writer();
        writer.record(&mut self.session, change).await
    }

    async fn seeds(&mut self) -> Outcome<Vec<SeedRecord>> {
        seeds(&self.owner.db, &self.owner.project).await
    }

    async fn record_seed(&mut self, name: &str, checksum: &Checksum) -> Outcome<()> {
        let writer = self.owner.writer();
        writer.record_seed(&mut self.session, name, checksum).await
    }
}

impl JournalStore for MongodbTx<'_> {
    async fn journal(&mut self, entry: &JournalEntry) -> Outcome<()> {
        let writer = self.owner.writer();
        writer.journal(&mut self.session, entry).await
    }
}

impl Tx for MongodbTx<'_> {
    async fn execute(&mut self, operation: &Operation) -> Outcome<()> {
        Err(format!(
            "MongoDB runs {} journaled, outside a transaction (D16)",
            operation.kind()
        )
        .into())
    }

    async fn run(&mut self, statement: &str) -> Outcome<()> {
        let value: Json = serde_json::from_str(statement)?;
        let Json::Object(map) = &value else {
            return Err("a MongoDB statement is one command document".into());
        };
        let command = render::document(map);
        let reply = match &mut self.session {
            Some(session) => self.owner.db.run_command(command).session(session).await,
            None => self.owner.db.run_command(command).await,
        }
        .map_err(classify)?;
        accepted(&reply)
    }

    async fn insert_rows(&mut self, table: &Identifier, rows: &[SeedRow]) -> Outcome<()> {
        let documents: Vec<Document> = rows
            .iter()
            .map(|row| {
                row.columns
                    .iter()
                    .map(|(column, value)| {
                        let value = match value {
                            SeedValue::Null => Bson::Null,
                            SeedValue::Bool(value) => Bson::Boolean(*value),
                            SeedValue::Int(value) => Bson::Int64(*value),
                            SeedValue::Float(value) => Bson::Double(value.0),
                            SeedValue::Text(value) => Bson::String(value.clone()),
                        };
                        (column.as_str().to_owned(), value)
                    })
                    .collect()
            })
            .collect();
        if documents.is_empty() {
            return Ok(());
        }
        let collection = self.owner.db.collection::<Document>(table.as_str());
        match &mut self.session {
            Some(session) => collection.insert_many(documents).session(session).await,
            None => collection.insert_many(documents).await,
        }
        .map_err(classify)?;
        Ok(())
    }

    async fn commit(self) -> Outcome<()> {
        if let Some(mut session) = self.session {
            session.commit_transaction().await.map_err(classify)?;
        }
        Ok(())
    }

    async fn rollback(self) -> Outcome<()> {
        if let Some(mut session) = self.session {
            session.abort_transaction().await.map_err(classify)?;
        }
        Ok(())
    }
}
