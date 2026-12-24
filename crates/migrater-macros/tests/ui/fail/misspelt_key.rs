use migrater::prelude::*;

#[derive(Migration)]
#[migration(version = 20261217000100, revsion = "2")]
pub struct Typo;

impl Change for Typo {
    fn up(&self, _: &mut Schema) -> Result { Ok(()) }
    fn down(&self, _: &mut Schema) -> Result { Ok(()) }
}

fn main() {}
