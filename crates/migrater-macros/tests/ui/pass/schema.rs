fn main() {
    let users = migrater::schema! {
        create users {
            id: BigInt [primary, auto_increment],
            name: String(80) [required],
            email: String [unique, required],
            bio: Text,
            active: Boolean [default(true)],
            timestamps
        }
    };
    assert!(users.is_ok());
    let registry = migrater::register_migrations![];
    assert!(registry.is_empty());
}
