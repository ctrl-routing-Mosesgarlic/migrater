fn main() {
    let _ = migrater::schema! {
        create users {
            id: BigInt [primary],
            id: Text
        }
    };
}
