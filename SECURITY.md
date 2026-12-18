# Security

Report a vulnerability privately through the repository's security advisory form ("Report a vulnerability" on the Security tab). Please include the version, the backend, and the smallest reproduction you can. Do not open a public issue for a vulnerability.

Migrater's security defaults are listed in rule R8 of `docs/migrater-build-rules.md`: credentials only by reference, redaction of every displayed connection, TLS for remote databases by default, no `unsafe`, runners started with argument arrays, and guarded destructive commands.
