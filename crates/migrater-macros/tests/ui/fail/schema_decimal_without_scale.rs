fn main() {
    let _ = migrater::schema! {
        create orders {
            total: Decimal(10)
        }
    };
}
