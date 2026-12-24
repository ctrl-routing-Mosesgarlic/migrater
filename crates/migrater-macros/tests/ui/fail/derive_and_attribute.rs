use migrater::prelude::*;

#[derive(Migration)]
#[migration(version = 20261217000100)]
#[migrater::migration(version = 20261217000100)]
pub struct Both;

impl Change for Both {
    fn up(&self, _: &mut Schema) -> Result { Ok(()) }
    fn down(&self, _: &mut Schema) -> Result { Ok(()) }
}

fn main() {}
