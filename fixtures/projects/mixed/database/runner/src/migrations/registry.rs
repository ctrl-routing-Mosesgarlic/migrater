//! Every native migration. `cargo db make:migration` maintains the list
//! between the markers; code outside them is kept as written. TOML and SQL
//! files in the migrations directory join these at run time.

pub fn all() -> migrater::Registry {
    migrater::register_migrations![
        // migrater:registry:start
        super::m20261217000100_create_users::CreateUsers,
        // migrater:registry:end
    ]
}
