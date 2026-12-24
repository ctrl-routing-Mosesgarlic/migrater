use migrater::prelude::*;

#[derive(Migration)]
#[migration(version = 202612170001)]
pub struct Short;

impl Change for Short {
    fn up(&self, _: &mut Schema) -> Result { Ok(()) }
    fn down(&self, _: &mut Schema) -> Result { Ok(()) }
}

fn main() {}
