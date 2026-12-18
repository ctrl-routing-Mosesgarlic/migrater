//! Maps parsed arguments onto core's `Overrides`. No configuration logic of
//! its own: discovery, precedence and validation all happen in core (C5).
use migrater::Overrides;

use crate::args::Global;

pub fn from(global: &Global, allow_out_of_order: bool) -> Overrides {
    Overrides {
        config: global.config.clone(),
        connection: global.connection.clone(),
        migrations: global.path.clone(),
        lock_wait: global.lock_wait,
        allow_out_of_order,
        working_dir: None,
        variables: None,
    }
}
