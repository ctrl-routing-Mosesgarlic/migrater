use migrater::prelude::*;

#[derive(Migration)]
#[migration(version = 20261217000100, depends_on = ["create_teams", "20261217000050"], priority = 3)]
pub struct CreateHTTPLogs;

impl Change for CreateHTTPLogs {
    fn up(&self, schema: &mut Schema) -> Result {
        schema.create_table("http_logs", |t| t.id())
    }
    fn down(&self, schema: &mut Schema) -> Result {
        schema.drop_table("http_logs")
    }
}

fn main() {
    let meta = CreateHTTPLogs.meta().unwrap();
    assert_eq!(meta.name, "create_http_logs");
    assert_eq!(meta.priority, 3);
    assert_eq!(meta.transaction, migrater::TransactionMode::Preferred);
}
