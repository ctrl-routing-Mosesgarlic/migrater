use migrater::migration;
use migrater::prelude::*;

#[migration(version = 20261217000100)]
#[derive(Migration)]
pub struct Upside;

impl Change for Upside {
    fn up(&self, _: &mut Schema) -> Result { Ok(()) }
    fn down(&self, _: &mut Schema) -> Result { Ok(()) }
}

fn main() {}
