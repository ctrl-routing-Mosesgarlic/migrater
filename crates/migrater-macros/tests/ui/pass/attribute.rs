use migrater::prelude::*;

#[migrater::migration(version = 20261217000200, transactional = false, irreversible = "drops archived rows")]
pub struct PurgeArchive;

impl Change for PurgeArchive {
    fn up(&self, schema: &mut Schema) -> Result {
        schema.drop_table("archive")
    }
    fn down(&self, _schema: &mut Schema) -> Result {
        Ok(())
    }
}

fn main() {
    let meta = PurgeArchive.meta().unwrap();
    assert_eq!(meta.transaction, migrater::TransactionMode::Disabled);
    assert_eq!(meta.irreversible.as_deref(), Some("drops archived rows"));
}
