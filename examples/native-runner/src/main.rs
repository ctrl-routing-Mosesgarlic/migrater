//! A project-local runner with native migrations (§10.4).
use mig::prelude::*;

#[derive(Migration)]
#[migration(version = 20261217000100)]
pub struct CreateUsers;

impl Change for CreateUsers {
    fn up(&self, schema: &mut Schema) -> Result {
        schema.push(mig::schema! {
            create users {
                id: BigInt [primary, auto_increment],
                email: String(255) [unique, required],
                active: Boolean [default(true)],
                timestamps
            }
        }?);
        Ok(())
    }

    fn down(&self, schema: &mut Schema) -> Result {
        schema.drop_table("users")
    }
}

#[mig::migration(
    version = 20261217000200,
    depends_on = "create_users",
    transactional = true
)]
pub struct CreatePosts;

impl Change for CreatePosts {
    fn up(&self, schema: &mut Schema) -> Result {
        schema.create_table("posts", |table| {
            table.id();
            table
                .big_integer("user_id")
                .not_null()
                .references("users", "id");
            table.string("title").not_null();
        })
    }

    fn down(&self, schema: &mut Schema) -> Result {
        schema.drop_table("posts")
    }
}

fn main() -> std::process::ExitCode {
    mig::runner::main(register_migrations![CreatePosts, CreateUsers])
}
