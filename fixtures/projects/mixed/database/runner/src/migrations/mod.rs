//! Native migrations. `cargo db make:migration --format rust` adds modules
//! between the markers; code outside them is kept as written.
pub mod registry;

// migrater:modules:start
pub mod m20261217000100_create_users;
// migrater:modules:end
