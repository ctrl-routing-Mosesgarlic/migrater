fn main() {
    let _ = migrater::schema! {
        create orders {
            total: Integer [default(soon)]
        }
    };
}
