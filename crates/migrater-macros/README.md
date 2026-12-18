# migrater-macros

Procedural macros for [Migrater](../../README.md): `#[derive(Migration)]` with its `#[migration(...)]` helper, the `#[migrater::migration(...)]` attribute, and `schema!`. Expansions name only paths in the `migrater` facade, resolved even when the dependency is renamed. Use them through `migrater`, not directly.
