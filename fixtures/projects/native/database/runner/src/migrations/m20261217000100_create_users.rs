use migrater::prelude::*;

#[derive(Migration)]
#[migration(version = 20261217000100, name = "create_users")]
pub struct CreateUsers;

impl Change for CreateUsers {
    fn up(&self, schema: &mut Schema) -> Result {
        schema.create_table("users", |table| {
            table.id();
            table.string("email").unique().not_null();
            table.timestamps();
        })
    }

    fn down(&self, schema: &mut Schema) -> Result {
        schema.drop_table("users")
    }
}
