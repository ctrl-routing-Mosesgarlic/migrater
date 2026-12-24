use migrater::prelude::*;

#[derive(Migration)]
#[migration(version = 20261217000100, irreversible = " ")]
pub struct Blank;

impl Change for Blank {
    fn up(&self, _: &mut Schema) -> Result { Ok(()) }
    fn down(&self, _: &mut Schema) -> Result { Ok(()) }
}

fn main() {}
