use sqlx::{postgres::PgPoolOptions, PgPool};

pub(super) fn db_url() -> String {
    std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgres://test:test@localhost:25432/novelworld_test".into())
}

pub(super) async fn connect_test_pool(max_connections: u32) -> PgPool {
    PgPoolOptions::new()
        .max_connections(max_connections)
        .connect(&db_url())
        .await
        .unwrap()
}
