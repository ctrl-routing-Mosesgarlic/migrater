fn main() {
    let _ = migrater::schema! {
        create orders {
            user_id: BigInt [on_delete(cascade)]
        }
    };
}
