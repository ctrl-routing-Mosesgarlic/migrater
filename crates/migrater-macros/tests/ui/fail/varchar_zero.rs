fn main() {
    let _ = migrater::Schema::table("t", |t| {
        t.varchar::<0>("a");
    });
}
