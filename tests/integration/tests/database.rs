mod common;

use common::{connect_test_pool, db_url};
use novel_service::{
    domain::{
        entities::{chapter::Chapter, novel::Novel},
        repositories::{ChapterRepository, NovelRepository},
    },
    infrastructure::persistence::{
        chapter_pg_repo::ChapterPgRepository, novel_pg_repo::NovelPgRepository,
    },
};
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

#[tokio::test]
async fn test_pg_connection() {
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&db_url())
        .await
        .expect("Failed to connect to test database");

    let row: (i32,) = sqlx::query_as("SELECT 1")
        .fetch_one(&pool)
        .await
        .expect("Failed to execute query");

    assert_eq!(row.0, 1);
}

#[tokio::test]
async fn test_extensions_installed() {
    let pool = connect_test_pool(2).await;

    let exts: Vec<(String,)> = sqlx::query_as(
        "SELECT extname::text FROM pg_extension WHERE extname IN ('uuid-ossp', 'pg_trgm', 'vector')"
    )
    .fetch_all(&pool)
    .await
    .unwrap();

    let names: Vec<&str> = exts.iter().map(|e| e.0.as_str()).collect();
    assert!(names.contains(&"uuid-ossp"), "uuid-ossp not installed");
    assert!(names.contains(&"pg_trgm"), "pg_trgm not installed");
    assert!(names.contains(&"vector"), "pgvector not installed");
}

#[tokio::test]
async fn test_tables_exist() {
    let pool = connect_test_pool(2).await;

    let expected_tables = [
        "users",
        "novels",
        "novel_import_jobs",
        "canon_extraction_checkpoints",
        "chapters",
        "chapter_translations",
        "chapter_chunks",
        "characters",
        "character_memories",
        "character_relationships",
        "chat_messages",
        "narrative_nodes",
        "user_choices",
        "world_states",
        "reading_progress",
        "refresh_tokens",
        "runtime_llm_config",
        "user_llm_configs",
    ];

    for table in &expected_tables {
        let exists: (bool,) = sqlx::query_as(
            "SELECT EXISTS (SELECT FROM information_schema.tables WHERE table_name = $1)",
        )
        .bind(table)
        .fetch_one(&pool)
        .await
        .unwrap();

        assert!(exists.0, "Table '{}' does not exist", table);
    }
}

#[tokio::test]
async fn chapter_lore_search_never_crosses_the_chapter_boundary() {
    let pool = connect_test_pool(2).await;
    let user_id = Uuid::new_v4();

    sqlx::query("INSERT INTO users (id, email, password_hash, role) VALUES ($1, $2, $3, 'user')")
        .bind(user_id)
        .bind(format!("lore_test_{}@example.com", user_id))
        .bind("$2b$12$fakehashfakehashfakehashfakehashfakehashfakehashfak")
        .execute(&pool)
        .await
        .unwrap();
    let novel = Novel::create(user_id, "Lore Test".into(), None);
    let novel_id = novel.id;
    let repository = ChapterPgRepository::new(pool.clone());
    let first_chapter = Chapter::new(
        novel_id,
        1,
        Some("The Letter".into()),
        "The owl delivered a school letter to the young wizard.".repeat(10),
    );
    let second_chapter = Chapter::new(
        novel_id,
        2,
        Some("The Chamber".into()),
        format!(
            "密室中的蛇怪正在苏醒。{}",
            "The basilisk sleeps inside the secret chamber beneath the school.".repeat(10)
        ),
    );
    NovelPgRepository::new(pool.clone())
        .create_import(&novel, &[first_chapter, second_chapter])
        .await
        .unwrap();

    assert!(repository
        .search_lore(novel_id, 1, "basilisk secret chamber", 3)
        .await
        .unwrap()
        .is_empty());
    let visible = repository
        .search_lore(novel_id, 2, "basilisk secret chamber", 3)
        .await
        .unwrap();
    assert_eq!(
        visible.first().map(|excerpt| excerpt.chapter_number),
        Some(2)
    );
    let chinese = repository
        .search_lore(novel_id, 2, "蛇怪在哪里", 3)
        .await
        .unwrap();
    assert_eq!(
        chinese.first().map(|excerpt| excerpt.chapter_number),
        Some(2)
    );

    let scorer_novel = Novel::create(user_id, "Lore Scorer Test".into(), None);
    let bodies = [
        "abc noise12345 def ghi noise12345 jkl",
        "abc def gh noise",
        "abc def g",
        "abc def ghi jkl",
    ];
    let chapters: Vec<_> = bodies
        .iter()
        .enumerate()
        .map(|(index, &body)| Chapter::new(scorer_novel.id, index as i32 + 1, None, body.into()))
        .collect();
    NovelPgRepository::new(pool.clone())
        .create_import(&scorer_novel, &chapters)
        .await
        .unwrap();

    // Start at the real top-three boundary, where each scorer can change membership.
    for ceiling in [4, 1, 2, 3] {
        for limit in [3, 1, 2] {
            let excerpts = repository
                .search_lore(scorer_novel.id, ceiling, "abc-def-ghi-jkl", limit)
                .await
                .unwrap();
            let actual: Vec<_> = excerpts
                .iter()
                .map(|excerpt| (excerpt.chapter_number, excerpt.content.as_str()))
                .collect();
            let expected: Vec<_> = [4, 2, 1, 3]
                .into_iter()
                .filter(|&chapter| chapter <= ceiling)
                .take(limit)
                .map(|chapter| (chapter, bodies[(chapter - 1) as usize]))
                .collect();
            assert_eq!(
                actual, expected,
                "lore at chapter {ceiling} with limit {limit}"
            );
        }
    }

    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn test_user_crud() {
    let pool = connect_test_pool(2).await;

    let user_id = Uuid::new_v4();
    let email = format!("test_{}@example.com", user_id);

    // INSERT
    sqlx::query("INSERT INTO users (id, email, password_hash, role) VALUES ($1, $2, $3, 'user')")
        .bind(user_id)
        .bind(&email)
        .bind("$2b$12$fakehashfakehashfakehashfakehashfakehashfakehashfak")
        .execute(&pool)
        .await
        .unwrap();

    // SELECT
    let row: (Uuid, String) = sqlx::query_as("SELECT id, email FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_one(&pool)
        .await
        .unwrap();

    assert_eq!(row.0, user_id);
    assert_eq!(row.1, email);

    // DELETE
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();

    let count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_one(&pool)
        .await
        .unwrap();

    assert_eq!(count.0, 0);
}

#[tokio::test]
async fn test_novel_with_chapters_cascade_delete() {
    let pool = connect_test_pool(2).await;

    let user_id = Uuid::new_v4();
    let novel_id = Uuid::new_v4();

    // Create user
    sqlx::query("INSERT INTO users (id, email, password_hash, role) VALUES ($1, $2, $3, 'user')")
        .bind(user_id)
        .bind(format!("cascade_test_{}@example.com", user_id))
        .bind("$2b$12$fakehashfakehashfakehashfakehashfakehashfakehashfak")
        .execute(&pool)
        .await
        .unwrap();

    // Create novel
    sqlx::query("INSERT INTO novels (id, user_id, title, status) VALUES ($1, $2, $3, 'ready')")
        .bind(novel_id)
        .bind(user_id)
        .bind("Test Novel")
        .execute(&pool)
        .await
        .unwrap();

    // Create chapters
    for i in 1..=3 {
        sqlx::query(
            "INSERT INTO chapters (id, novel_id, chapter_number, content) VALUES ($1, $2, $3, $4)",
        )
        .bind(Uuid::new_v4())
        .bind(novel_id)
        .bind(i)
        .bind(format!("Chapter {} content", i))
        .execute(&pool)
        .await
        .unwrap();
    }

    // Verify chapters exist
    let count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM chapters WHERE novel_id = $1")
        .bind(novel_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count.0, 3);

    // Delete novel → chapters should cascade
    sqlx::query("DELETE FROM novels WHERE id = $1")
        .bind(novel_id)
        .execute(&pool)
        .await
        .unwrap();

    let count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM chapters WHERE novel_id = $1")
        .bind(novel_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count.0, 0, "Cascade delete failed — chapters remain");

    // Cleanup
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn test_character_memory_with_pgvector() {
    let pool = connect_test_pool(2).await;

    let user_id = Uuid::new_v4();
    let novel_id = Uuid::new_v4();
    let char_id = Uuid::new_v4();
    let memory_id = Uuid::new_v4();

    // Setup
    sqlx::query("INSERT INTO users (id, email, password_hash, role) VALUES ($1, $2, $3, 'user')")
        .bind(user_id)
        .bind(format!("mem_test_{}@test.com", user_id))
        .bind("$2b$12$fakehashfakehashfakehashfakehashfakehashfakehashfak")
        .execute(&pool)
        .await
        .unwrap();

    sqlx::query("INSERT INTO novels (id, user_id, title, status) VALUES ($1, $2, $3, 'ready')")
        .bind(novel_id)
        .bind(user_id)
        .bind("Memory Test Novel")
        .execute(&pool)
        .await
        .unwrap();

    sqlx::query(
        "INSERT INTO characters (id, novel_id, name, role) VALUES ($1, $2, $3, 'protagonist')",
    )
    .bind(char_id)
    .bind(novel_id)
    .bind("Test Hero")
    .execute(&pool)
    .await
    .unwrap();

    // Insert memory without embedding
    sqlx::query(
        "INSERT INTO character_memories (id, character_id, user_id, novel_id, layer, content, importance) VALUES ($1, $2, $3, $4, 'permanent', $5, 10)"
    )
    .bind(memory_id).bind(char_id).bind(user_id).bind(novel_id).bind("The reader saved the village")
    .execute(&pool).await.unwrap();

    // Query memory
    let row: (String, i16) =
        sqlx::query_as("SELECT content, importance FROM character_memories WHERE id = $1")
            .bind(memory_id)
            .fetch_one(&pool)
            .await
            .unwrap();

    assert_eq!(row.0, "The reader saved the village");
    assert_eq!(row.1, 10);

    // Cleanup
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();
}
