mod common;

use agent_service::domain::ports::ReadinessProbe;
use agent_service::infrastructure::persistence::PgReadinessProbe;
use common::{connect_test_pool, db_url};
use narrative_service::{
    domain::ports::ReadinessProbe as NarrativeReadinessPort,
    infrastructure::persistence::PgReadinessProbe as NarrativePgReadinessProbe,
};
use novel_service::{
    domain::ports::ReadinessProbe as NovelReadinessPort,
    infrastructure::persistence::PgReadinessProbe as NovelPgReadinessProbe,
};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use std::str::FromStr;

const LEGACY_SCHEMA: &str = include_str!("../fixtures/legacy_runtime_contract.sql");
const FRESH_SCHEMA: &str = include_str!("../../../infra/postgres/init.sql");
const RUNTIME_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0001_runtime_contract.sql");
const PROGRESS_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0002_reading_progress_contract.sql");
const CHAT_TURN_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0003_chat_turn_contract.sql");
const NARRATIVE_CHOICE_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0004_narrative_choice_contract.sql");
const SEED_REMOVAL_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0005_remove_default_seed.sql");
const RUNTIME_LLM_CONFIG_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0006_runtime_llm_config.sql");
const CHAPTER_LORE_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0007_chapter_lore_search.sql");
const LLM_THINKING_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0008_llm_thinking_mode.sql");
const NARRATIVE_ANCHOR_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0009_narrative_inline_anchor.sql");
const PLAYER_TIMELINE_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0010_player_timeline_chapters.sql");
const CANON_STORY_MODEL_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0011_canon_story_models.sql");
const NARRATIVE_TRANSITION_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0012_narrative_transitions.sql");
const LIVING_WORLD_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0013_living_world_turns.sql");
const SOURCE_FILE_STORAGE_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0014_source_file_storage.sql");
const DURABLE_IMPORT_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0015_durable_import_jobs.sql");
const ERASURE_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0016_erasure_records.sql");
const CANON_CHECKPOINT_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0017_canon_extraction_checkpoints.sql");
const CANON_CHECKPOINT_EXPANSION_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0018_expand_canon_checkpoint_source.sql");
const SHARED_NOVEL_SHELVES_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0019_share_novels_across_user_shelves.sql");
const ADVANCED_GAME_RULES_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0020_advanced_game_rules.sql");
const WORLD_TURN_MEMORY_PROJECTION_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0021_world_turn_memory_projection.sql");
const CHAPTER_TRANSLATIONS_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0022_chapter_translations.sql");
const USER_LLM_CONFIG_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0023_user_llm_config.sql");
const PERSONA_PROVENANCE_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0024_persona_provenance.sql");
const CHAT_WORLD_REVISION_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0025_chat_world_revision.sql");
const DIAGNOSTIC_LLM_BUDGET_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0026_diagnostic_llm_budget.sql");
const CHAT_SUMMARY_WINDOWS_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0027_chat_summary_windows.sql");
const DEEPSEEK_V41_DIAGNOSTIC_COST_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0028_deepseek_v41_diagnostic_cost.sql");
const BUDGETED_EMBEDDING_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0029_budgeted_embedding.sql");

const VERSIONED_GAME_RULE_TEMPLATES_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0030_versioned_game_rule_templates.sql");
const USER_WORLD_SERIES_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0031_user_world_series.sql");

const SERIES_MATCH_DECISIONS_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0032_series_match_decisions.sql");
const DEFERRED_SERIES_RULES_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0033_deferred_series_rules.sql");
const PENDING_SERIES_BACKGROUND_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0034_pending_series_background.sql");

const WORLD_SERIES_CONTRIBUTIONS_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0035_world_series_contributions.sql");
const WORLD_SOURCE_PROGRESSION_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0036_world_source_progression.sql");
const DIAGNOSTIC_ZERO_COST_RESERVATION_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0037_diagnostic_zero_cost_reservation.sql");
const WORLD_TURN_COMPLETION_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0038_world_turn_completion_check.sql");
const REQUIRED_VALUES_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0039_required_choice_and_template_values.sql");
const WORLD_TURN_JOURNAL_ORDER_MIGRATION: &str =
    include_str!("../../../infra/postgres/migrations/0040_world_turn_journal_order.sql");
/// Migration 0028 as released before 0037: it restores a positive lower bound.
const PRE_ZERO_COST_DIAGNOSTIC_COST_MIGRATION: &str =
    include_str!("../fixtures/pre_0037_diagnostic_cost.sql");
/// Migration 0012 as released before 0039: it reinstalls the weak choice checks.
const PRE_REQUIRED_VALUES_TRANSITION_MIGRATION: &str =
    include_str!("../fixtures/pre_0039_narrative_transitions.sql");

const ALL_MIGRATIONS: &[&str] = &[
    RUNTIME_MIGRATION,
    PROGRESS_MIGRATION,
    CHAT_TURN_MIGRATION,
    NARRATIVE_CHOICE_MIGRATION,
    SEED_REMOVAL_MIGRATION,
    RUNTIME_LLM_CONFIG_MIGRATION,
    CHAPTER_LORE_MIGRATION,
    LLM_THINKING_MIGRATION,
    NARRATIVE_ANCHOR_MIGRATION,
    PLAYER_TIMELINE_MIGRATION,
    CANON_STORY_MODEL_MIGRATION,
    NARRATIVE_TRANSITION_MIGRATION,
    LIVING_WORLD_MIGRATION,
    SOURCE_FILE_STORAGE_MIGRATION,
    DURABLE_IMPORT_MIGRATION,
    ERASURE_MIGRATION,
    CANON_CHECKPOINT_MIGRATION,
    CANON_CHECKPOINT_EXPANSION_MIGRATION,
    SHARED_NOVEL_SHELVES_MIGRATION,
    ADVANCED_GAME_RULES_MIGRATION,
    WORLD_TURN_MEMORY_PROJECTION_MIGRATION,
    CHAPTER_TRANSLATIONS_MIGRATION,
    USER_LLM_CONFIG_MIGRATION,
    PERSONA_PROVENANCE_MIGRATION,
    CHAT_WORLD_REVISION_MIGRATION,
    DIAGNOSTIC_LLM_BUDGET_MIGRATION,
    CHAT_SUMMARY_WINDOWS_MIGRATION,
    DEEPSEEK_V41_DIAGNOSTIC_COST_MIGRATION,
    BUDGETED_EMBEDDING_MIGRATION,
    VERSIONED_GAME_RULE_TEMPLATES_MIGRATION,
    USER_WORLD_SERIES_MIGRATION,
    SERIES_MATCH_DECISIONS_MIGRATION,
    DEFERRED_SERIES_RULES_MIGRATION,
    PENDING_SERIES_BACKGROUND_MIGRATION,
    WORLD_SERIES_CONTRIBUTIONS_MIGRATION,
    WORLD_SOURCE_PROGRESSION_MIGRATION,
    DIAGNOSTIC_ZERO_COST_RESERVATION_MIGRATION,
    WORLD_TURN_COMPLETION_MIGRATION,
    REQUIRED_VALUES_MIGRATION,
    WORLD_TURN_JOURNAL_ORDER_MIGRATION,
];

async fn assert_progress_migration_fails_and_rolls_back(pool: &sqlx::PgPool, expected_error: &str) {
    let mut connection = pool.acquire().await.unwrap();
    let error = sqlx::raw_sql(PROGRESS_MIGRATION)
        .execute(&mut *connection)
        .await
        .unwrap_err();
    assert!(error.to_string().contains(expected_error), "{error}");
    // The migration owns an explicit transaction. Keep the same pooled session
    // and clear its aborted transaction before checking for partial writes.
    sqlx::query("ROLLBACK")
        .execute(&mut *connection)
        .await
        .unwrap();
}

async fn reading_progress_json_hash(pool: &sqlx::PgPool) -> String {
    sqlx::query_scalar(
        "SELECT md5(COALESCE(jsonb_agg(to_jsonb(progress) ORDER BY progress.id), '[]'::jsonb)::text) \
         FROM public.reading_progress AS progress",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn character_json_hash(pool: &sqlx::PgPool) -> String {
    sqlx::query_scalar(
        "SELECT md5(COALESCE(jsonb_agg(to_jsonb(c) ORDER BY c.id), '[]'::jsonb)::text) \
         FROM public.characters AS c",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn import_marker_json_hash(pool: &sqlx::PgPool) -> String {
    sqlx::query_scalar(
        "SELECT md5(COALESCE( \
             jsonb_agg(jsonb_build_object('novel', to_jsonb(novel), 'job', to_jsonb(job)) \
                       ORDER BY novel.id), \
             '[]'::jsonb)::text) \
         FROM public.novels AS novel \
         JOIN public.novel_import_jobs AS job ON job.novel_id = novel.id",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn user_novels_json_hash(pool: &sqlx::PgPool) -> String {
    sqlx::query_scalar(
        "SELECT md5(COALESCE(jsonb_agg(to_jsonb(shelf) ORDER BY shelf.user_id, shelf.novel_id), '[]'::jsonb)::text) \
         FROM public.user_novels AS shelf",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

#[derive(Debug, sqlx::FromRow, PartialEq, Eq)]
struct DiagnosticBudgetColumn {
    table_name: String,
    column_name: String,
    udt_name: String,
    is_nullable: String,
    column_default: Option<String>,
}

#[derive(Debug, sqlx::FromRow, PartialEq, Eq)]
struct DiagnosticBudgetConstraint {
    relation: String,
    name: String,
    kind: String,
    definition: String,
}

#[derive(Debug, PartialEq, Eq)]
struct DiagnosticBudgetSchema {
    columns: Vec<DiagnosticBudgetColumn>,
    constraints: Vec<DiagnosticBudgetConstraint>,
}

async fn diagnostic_budget_schema_signature(pool: &sqlx::PgPool) -> DiagnosticBudgetSchema {
    let columns = sqlx::query_as::<_, DiagnosticBudgetColumn>(
        "SELECT table_name, column_name, udt_name, is_nullable, column_default \
         FROM information_schema.columns \
         WHERE table_schema = 'public' \
           AND table_name IN ('diagnostic_llm_budgets', 'diagnostic_llm_attempts') \
         ORDER BY table_name, ordinal_position",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    let constraints = sqlx::query_as::<_, DiagnosticBudgetConstraint>(
        "SELECT conrelid::pg_catalog.regclass::text AS relation, \
                conname AS name, \
                contype::text AS kind, \
                pg_catalog.pg_get_constraintdef(oid, false) AS definition \
         FROM pg_catalog.pg_constraint \
         WHERE conrelid IN ( \
             'public.diagnostic_llm_budgets'::pg_catalog.regclass, \
             'public.diagnostic_llm_attempts'::pg_catalog.regclass \
         ) \
         ORDER BY conrelid::pg_catalog.regclass::text, conname",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    DiagnosticBudgetSchema {
        columns,
        constraints,
    }
}

type ChunkRow = (uuid::Uuid, i32, String, String, String);

/// Models the 0007 backfill statement, not the novel-service splitter.
fn sql_backfill_model(content: &str) -> Vec<(i32, String)> {
    let chars: Vec<char> = content.chars().collect();
    (0..chars.len().max(1))
        .step_by(1050)
        .filter_map(|start| {
            let end = (start + 1200).min(chars.len());
            let piece: String = chars[start.min(end)..end].iter().collect();
            // PostgreSQL btrim with one argument strips only spaces.
            let piece = piece.trim_matches(' ');
            (!piece.is_empty()).then(|| ((start / 1050) as i32, piece.to_owned()))
        })
        .collect()
}

async fn chunk_rows(pool: &sqlx::PgPool, chapter: uuid::Uuid) -> Vec<ChunkRow> {
    sqlx::query_as(
        "SELECT id, chunk_index, content, ctid::TEXT, xmax::TEXT \
         FROM chapter_chunks WHERE chapter_id = $1 ORDER BY chunk_index",
    )
    .bind(chapter)
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn all_chunk_rows(pool: &sqlx::PgPool) -> Vec<ChunkRow> {
    sqlx::query_as(
        "SELECT id, chunk_index, content, ctid::TEXT, xmax::TEXT \
         FROM chapter_chunks ORDER BY chapter_id, chunk_index",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

fn indexed_content(rows: &[ChunkRow]) -> Vec<(i32, String)> {
    rows.iter().map(|row| (row.1, row.2.clone())).collect()
}

fn indexed_lengths(rows: &[ChunkRow]) -> Vec<(i32, usize)> {
    rows.iter()
        .map(|row| (row.1, row.2.chars().count()))
        .collect()
}

#[tokio::test]
async fn lore_migration_backfills_only_chapters_without_chunks() {
    use novel_service::domain::{
        entities::{chapter::Chapter, novel::Novel},
        repositories::NovelRepository,
    };
    use novel_service::infrastructure::persistence::novel_pg_repo::NovelPgRepository;

    let admin = connect_test_pool(1).await;
    sqlx::query("DROP DATABASE IF EXISTS novelworld_lore_replay WITH (FORCE)")
        .execute(&admin)
        .await
        .unwrap();
    sqlx::query("CREATE DATABASE novelworld_lore_replay")
        .execute(&admin)
        .await
        .unwrap();
    let options = PgConnectOptions::from_str(&db_url())
        .unwrap()
        .database("novelworld_lore_replay");
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    sqlx::raw_sql(FRESH_SCHEMA).execute(&pool).await.unwrap();

    let user = uuid::Uuid::new_v4();
    let novel = uuid::Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, 'lore-replay@test.invalid', 'test-hash')")
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO novels (id, user_id, title) VALUES ($1, $2, 'Lore replay')")
        .bind(novel)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();

    // Each case is chapter content and its exact (chunk_index, character count) output.
    let cases: Vec<(String, Vec<(i32, usize)>)> = vec![
        ("a".repeat(1050), vec![(0, 1050)]),
        ("a".repeat(1051), vec![(0, 1051), (1, 1)]),
        ("a".repeat(1199), vec![(0, 1199), (1, 149)]),
        // A 1,200-character chapter gets an overlapping tail chunk.
        ("a".repeat(1200), vec![(0, 1200), (1, 150)]),
        ("a".repeat(1201), vec![(0, 1200), (1, 151)]),
        ("风暴之塔。".repeat(420), vec![(0, 1200), (1, 1050)]),
        (
            format!("  \t{}\n  ", "b".repeat(1100)),
            vec![(0, 1102), (1, 54)],
        ),
        // The blank piece at index 1 is skipped; index 2 keeps its position.
        (
            format!("{}{}{}", "x".repeat(1050), " ".repeat(1200), "y".repeat(10)),
            vec![(0, 1050), (2, 10)],
        ),
        (String::new(), vec![]),
        (" ".repeat(30), vec![]),
        (
            format!(" {}\nA final paragraph. ", "风暴之塔。".repeat(500)),
            vec![(0, 1199), (1, 1200), (2, 420)],
        ),
        ("c".repeat(3000), vec![(0, 1200), (1, 1200), (2, 900)]),
    ];
    let mut chapters = Vec::new();
    for (number, (content, _)) in cases.iter().enumerate() {
        let chapter = uuid::Uuid::new_v4();
        sqlx::query(
            "INSERT INTO chapters (id, novel_id, chapter_number, content) VALUES ($1, $2, $3, $4)",
        )
        .bind(chapter)
        .bind(novel)
        .bind(number as i32 + 1)
        .bind(content)
        .execute(&pool)
        .await
        .unwrap();
        chapters.push(chapter);
    }

    // Novel service trims Unicode whitespace, stops at the final window, and
    // renumbers. Its rows differ from the SQL backfill but are a full chunk set.
    let service_content = format!("\u{3000}{}\u{3000}", "z".repeat(1198));
    let service_novel = Novel::create(user, "Service chunks".into(), None);
    let service_chapter = Chapter::new(service_novel.id, 1, None, service_content.clone());
    NovelPgRepository::new(pool.clone())
        .create_import(&service_novel, std::slice::from_ref(&service_chapter))
        .await
        .unwrap();
    let service_rows = chunk_rows(&pool, service_chapter.id).await;
    assert_eq!(indexed_content(&service_rows), vec![(0, "z".repeat(1198))]);
    assert_ne!(
        indexed_content(&service_rows),
        sql_backfill_model(&service_content)
    );

    sqlx::raw_sql(CHAPTER_LORE_MIGRATION)
        .execute(&pool)
        .await
        .unwrap();
    for ((content, expected), chapter) in cases.iter().zip(&chapters) {
        let rows = chunk_rows(&pool, *chapter).await;
        assert_eq!(&indexed_lengths(&rows), expected, "{content:?}");
        assert_eq!(indexed_content(&rows), sql_backfill_model(content));
    }
    let tabbed = chunk_rows(&pool, chapters[6]).await;
    assert!(tabbed[0].2.starts_with('\t') && tabbed[1].2.ends_with('\n'));
    assert_eq!(
        chunk_rows(&pool, service_chapter.id).await,
        service_rows,
        "backfill must not touch a service-written chunk set"
    );

    let initial = all_chunk_rows(&pool).await;
    sqlx::raw_sql(CHAPTER_LORE_MIGRATION)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        all_chunk_rows(&pool).await,
        initial,
        "replay must not write or lock existing chunks"
    );

    // A chapter that keeps at least one chunk is outside the backfill.
    let partial = chapters[11];
    sqlx::query("DELETE FROM chapter_chunks WHERE chapter_id = $1 AND chunk_index = 1")
        .bind(partial)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE chapter_chunks SET content = 'stale chunk' WHERE chapter_id = $1 AND chunk_index = 0")
        .bind(partial)
        .execute(&pool)
        .await
        .unwrap();
    let reset = chapters[10];
    let reset_ids: Vec<uuid::Uuid> = chunk_rows(&pool, reset)
        .await
        .iter()
        .map(|row| row.0)
        .collect();
    sqlx::query("DELETE FROM chapter_chunks WHERE chapter_id = $1")
        .bind(reset)
        .execute(&pool)
        .await
        .unwrap();
    let mut survivor_cases = Vec::new();
    for mask in 0..8 {
        let chapter = uuid::Uuid::new_v4();
        let source = format!("mask {mask}: {}", "a界🙂".repeat(900));
        let pieces = sql_backfill_model(&source);
        assert_eq!(
            pieces.iter().map(|(index, _)| *index).collect::<Vec<_>>(),
            [0, 1, 2]
        );
        sqlx::query(
            "INSERT INTO chapters (id, novel_id, chapter_number, content) VALUES ($1, $2, $3, $4)",
        )
        .bind(chapter)
        .bind(novel)
        .bind(13 + mask)
        .bind(source)
        .execute(&pool)
        .await
        .unwrap();

        let mut original_ids = Vec::new();
        let mut survivors = Vec::new();
        for (index, _) in &pieces {
            let id = uuid::Uuid::new_v4();
            let stale = format!("stale mask {mask}, index {index}");
            original_ids.push(id);
            sqlx::query("INSERT INTO chapter_chunks (id, chapter_id, chunk_index, content) VALUES ($1, $2, $3, $4)")
                .bind(id)
                .bind(chapter)
                .bind(index)
                .bind(&stale)
                .execute(&pool)
                .await
                .unwrap();
            if mask & (1 << index) == 0 {
                sqlx::query("DELETE FROM chapter_chunks WHERE id = $1")
                    .bind(id)
                    .execute(&pool)
                    .await
                    .unwrap();
            } else {
                survivors.push((id, *index, stale));
            }
        }
        let before = chunk_rows(&pool, chapter).await;
        assert_eq!(
            before
                .iter()
                .map(|row| (row.0, row.1, row.2.clone()))
                .collect::<Vec<_>>(),
            survivors,
            "mask {mask} before replay"
        );
        survivor_cases.push((chapter, pieces, original_ids, before));
    }

    let mutated = all_chunk_rows(&pool).await;
    sqlx::raw_sql(CHAPTER_LORE_MIGRATION)
        .execute(&pool)
        .await
        .unwrap();
    let mut recovered_survivors = Vec::new();
    for (mask, (chapter, pieces, original_ids, before)) in survivor_cases.iter().enumerate() {
        let after = chunk_rows(&pool, *chapter).await;
        if mask == 0 {
            assert_eq!(indexed_content(&after), *pieces, "empty survivor set");
            assert!(after.iter().all(|row| !original_ids.contains(&row.0)));
        } else {
            assert_eq!(&after, before, "mask {mask} after replay");
        }
        recovered_survivors.push(after);
    }
    assert_eq!(
        indexed_lengths(&chunk_rows(&pool, partial).await),
        vec![(0, 11), (2, 900)],
        "replay does not repair a stale or partial chunk set"
    );
    let reset_rows = chunk_rows(&pool, reset).await;
    assert_eq!(
        indexed_content(&reset_rows),
        sql_backfill_model(&cases[10].0),
        "a chapter without chunks is backfilled again"
    );
    assert!(reset_rows.iter().all(|row| !reset_ids.contains(&row.0)));
    let mut expected = mutated;
    expected.extend(reset_rows);
    expected.extend(recovered_survivors[0].iter().cloned());
    expected.sort();
    let mut replayed = all_chunk_rows(&pool).await;
    replayed.sort();
    assert_eq!(
        replayed, expected,
        "replay must write only chapters without surviving chunks"
    );

    let repaired = all_chunk_rows(&pool).await;
    sqlx::raw_sql(CHAPTER_LORE_MIGRATION)
        .execute(&pool)
        .await
        .unwrap();
    for ((chapter, _, _, _), expected_rows) in survivor_cases.iter().zip(recovered_survivors) {
        assert_eq!(chunk_rows(&pool, *chapter).await, expected_rows);
    }
    assert_eq!(all_chunk_rows(&pool).await, repaired);
    pool.close().await;
    sqlx::query("DROP DATABASE novelworld_lore_replay")
        .execute(&admin)
        .await
        .unwrap();
}

#[tokio::test]
async fn full_migration_replay_preserves_incomplete_progress_and_terminal_imports() {
    let admin = connect_test_pool(1).await;
    sqlx::query("DROP DATABASE IF EXISTS novelworld_progress_replay WITH (FORCE)")
        .execute(&admin)
        .await
        .unwrap();
    sqlx::query("CREATE DATABASE novelworld_progress_replay")
        .execute(&admin)
        .await
        .unwrap();

    let options = PgConnectOptions::from_str(&db_url())
        .unwrap()
        .database("novelworld_progress_replay");
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    sqlx::raw_sql(FRESH_SCHEMA).execute(&pool).await.unwrap();
    for migration in ALL_MIGRATIONS {
        sqlx::raw_sql(*migration).execute(&pool).await.unwrap();
    }

    let user_id = uuid::Uuid::from_u128(0x000000000000000000000000000000a1);
    let novel_ids = [
        uuid::Uuid::from_u128(0x000000000000000000000000000000a2),
        uuid::Uuid::from_u128(0x000000000000000000000000000000a3),
        uuid::Uuid::from_u128(0x000000000000000000000000000000a4),
        uuid::Uuid::from_u128(0x000000000000000000000000000000a5),
    ];
    sqlx::query("INSERT INTO public.users (id, email, password_hash) VALUES ($1, 'progress-replay@test.invalid', 'test-hash')")
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();

    let novel_rows = [
        ("pending source", "pending", "creative", None),
        ("parsing source", "parsing", "remix", None),
        (
            "terminal failed source",
            "error",
            "creative",
            Some("Import provider budget exhausted; re-upload the source"),
        ),
        (
            "legacy chapters with zero total",
            "error",
            "remix",
            Some("Import provider budget exhausted; re-upload the source"),
        ),
    ];
    for (novel_id, (title, status, deviation_mode, parse_error)) in novel_ids.iter().zip(novel_rows)
    {
        sqlx::query(
            "INSERT INTO public.novels \
             (id, user_id, title, total_chapters, status, parse_error, deviation_mode, original_file_key) \
             VALUES ($1, $2, $3, 0, $4::public.novel_status, $5, $6::public.deviation_mode, $7)",
        )
        .bind(novel_id)
        .bind(user_id)
        .bind(title)
        .bind(status)
        .bind(parse_error)
        .bind(deviation_mode)
        .bind(format!("source-files/progress-replay/{novel_id}.txt"))
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO public.user_novels (user_id, novel_id) VALUES ($1, $2)")
            .bind(user_id)
            .bind(novel_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO public.characters (id, novel_id, name) \
             VALUES (uuid_generate_v4(), $1, $2)",
        )
        .bind(novel_id)
        .bind(format!("\tLegacy reader {title}\t"))
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO public.reading_progress \
             (id, user_id, novel_id, current_chapter, reader_identity, reader_identity_type, \
              reader_character_id, deviation_mode, last_read_at, created_at) \
             VALUES (uuid_generate_v4(), $1, $2, 1, $3, 'self', NULL, $4::public.deviation_mode, \
                     '2025-01-02 03:04:05+00', '2024-01-02 03:04:05+00')",
        )
        .bind(user_id)
        .bind(novel_id)
        .bind(format!("\tReader for {title}\t"))
        .bind(deviation_mode)
        .execute(&pool)
        .await
        .unwrap();
    }

    sqlx::query(
        "INSERT INTO public.novel_import_jobs \
         (novel_id, stage, status, attempt, lease_expires_at, failure_code) VALUES \
         ($1, 'source', 'pending', 0, NULL, NULL), \
         ($2, 'source', 'in_progress', 1, '2035-01-01 00:00:00+00', NULL), \
         ($3, 'source', 'failed', 3, NULL, 'budget_exhausted'), \
         ($4, 'source', 'failed', 3, NULL, 'budget_exhausted')",
    )
    .bind(novel_ids[0])
    .bind(novel_ids[1])
    .bind(novel_ids[2])
    .bind(novel_ids[3])
    .execute(&pool)
    .await
    .unwrap();

    // A restored legacy record can have 120 actual chapters while its advertised
    // total remains zero. It is not safe to infer or rewrite that user's progress.
    sqlx::query(
        "INSERT INTO public.chapters (novel_id, chapter_number, title, content) \
         SELECT $1, series.number, format('Legacy chapter %s', series.number), \
                format('Chapter body %s', series.number) \
         FROM generate_series(1, 120) AS series(number)",
    )
    .bind(novel_ids[3])
    .execute(&pool)
    .await
    .unwrap();
    let anomalous_source: (i32, i64, String, i64, Option<String>) = sqlx::query_as(
        "SELECT novel.total_chapters, COUNT(chapter.id), novel.status::text, job.attempt, job.failure_code \
         FROM public.novels AS novel \
         JOIN public.novel_import_jobs AS job ON job.novel_id = novel.id \
         LEFT JOIN public.chapters AS chapter ON chapter.novel_id = novel.id \
         WHERE novel.id = $1 \
         GROUP BY novel.total_chapters, novel.status, job.attempt, job.failure_code",
    )
    .bind(novel_ids[3])
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        anomalous_source,
        (0, 120, "error".into(), 3, Some("budget_exhausted".into()))
    );

    // Keep the uploader alive while detaching one novel from their shelf. A
    // later replay must not mistake an intentionally absent relation for a
    // first-time adoption and recreate it.
    sqlx::query("DELETE FROM public.user_novels WHERE user_id = $1 AND novel_id = $2")
        .bind(user_id)
        .bind(novel_ids[3])
        .execute(&pool)
        .await
        .unwrap();
    let uploader_exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM public.users WHERE id = $1)")
            .bind(user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(uploader_exists);
    let detached_shelf_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM public.user_novels WHERE user_id = $1 AND novel_id = $2",
    )
    .bind(user_id)
    .bind(novel_ids[3])
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(detached_shelf_count, 0);

    let progress_before = reading_progress_json_hash(&pool).await;
    let characters_before = character_json_hash(&pool).await;
    let import_markers_before = import_marker_json_hash(&pool).await;
    let shelves_before = user_novels_json_hash(&pool).await;
    for _ in 0..2 {
        for migration in ALL_MIGRATIONS {
            sqlx::raw_sql(*migration).execute(&pool).await.unwrap();
        }
    }
    assert_eq!(reading_progress_json_hash(&pool).await, progress_before);
    assert_eq!(character_json_hash(&pool).await, characters_before);
    assert_eq!(import_marker_json_hash(&pool).await, import_markers_before);
    assert_eq!(user_novels_json_hash(&pool).await, shelves_before);
    let detached_shelf_count_after: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM public.user_novels WHERE user_id = $1 AND novel_id = $2",
    )
    .bind(user_id)
    .bind(novel_ids[3])
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(detached_shelf_count_after, 0);
    let terminal_attempts: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM public.novel_import_jobs \
         WHERE novel_id IN ($1, $2) AND status = 'failed' AND attempt = 3 \
           AND failure_code = 'budget_exhausted'",
    )
    .bind(novel_ids[2])
    .bind(novel_ids[3])
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(terminal_attempts, 2);

    // An existing but intentionally empty shelf is still an established
    // state; replay must not infer that it needs first-adoption backfill.
    sqlx::query("DELETE FROM public.user_novels")
        .execute(&pool)
        .await
        .unwrap();
    let empty_shelves_before = user_novels_json_hash(&pool).await;
    let shelf_count_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM public.user_novels")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(shelf_count_before, 0);
    for _ in 0..2 {
        for migration in ALL_MIGRATIONS {
            sqlx::raw_sql(*migration).execute(&pool).await.unwrap();
        }
    }
    assert_eq!(user_novels_json_hash(&pool).await, empty_shelves_before);
    let shelf_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM public.user_novels")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(shelf_count, 0);

    pool.close().await;
    sqlx::query("DROP DATABASE novelworld_progress_replay WITH (FORCE)")
        .execute(&admin)
        .await
        .unwrap();
}

#[tokio::test]
async fn progress_migration_fails_closed_for_legacy_novels_without_status() {
    let admin = connect_test_pool(1).await;
    sqlx::query("DROP DATABASE IF EXISTS novelworld_legacy_progress_missing_status WITH (FORCE)")
        .execute(&admin)
        .await
        .unwrap();
    sqlx::query("CREATE DATABASE novelworld_legacy_progress_missing_status")
        .execute(&admin)
        .await
        .unwrap();

    let options = PgConnectOptions::from_str(&db_url())
        .unwrap()
        .database("novelworld_legacy_progress_missing_status");
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    sqlx::raw_sql(LEGACY_SCHEMA).execute(&pool).await.unwrap();
    sqlx::raw_sql(RUNTIME_MIGRATION)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::raw_sql(
        "INSERT INTO public.users (id, email, password_hash) VALUES \
             ('00000000-0000-0000-0000-0000000000b1', 'legacy-progress@test.invalid', 'test-hash'); \
         INSERT INTO public.novels (id, user_id, title, total_chapters) VALUES \
             ('00000000-0000-0000-0000-0000000000b2', \
              '00000000-0000-0000-0000-0000000000b1', 'Legacy no-status novel', 0); \
         INSERT INTO public.characters (id, novel_id, name) VALUES \
             ('00000000-0000-0000-0000-0000000000b3', \
              '00000000-0000-0000-0000-0000000000b2', E'\\tLegacy character\\t'); \
         INSERT INTO public.reading_progress \
             (id, user_id, novel_id, current_chapter, reader_identity, reader_identity_type) VALUES \
             ('00000000-0000-0000-0000-0000000000b4', \
              '00000000-0000-0000-0000-0000000000b1', \
              '00000000-0000-0000-0000-0000000000b2', 1, E'\\tLegacy reader\\t', 'self')",
    )
    .execute(&pool)
    .await
    .unwrap();

    let progress_before = reading_progress_json_hash(&pool).await;
    let characters_before = character_json_hash(&pool).await;
    assert_progress_migration_fails_and_rolls_back(&pool, "novel has no readable chapter").await;
    assert_eq!(reading_progress_json_hash(&pool).await, progress_before);
    assert_eq!(character_json_hash(&pool).await, characters_before);

    // Historical schemas may expose status as text rather than the current
    // enum. Unknown and NULL values must remain conservative, just like a
    // missing status column.
    sqlx::query("ALTER TABLE public.novels ADD COLUMN status TEXT")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE public.novels SET status = 'unknown'")
        .execute(&pool)
        .await
        .unwrap();
    let progress_before_unknown_status = reading_progress_json_hash(&pool).await;
    let characters_before_unknown_status = character_json_hash(&pool).await;
    assert_progress_migration_fails_and_rolls_back(&pool, "novel has no readable chapter").await;
    assert_eq!(
        reading_progress_json_hash(&pool).await,
        progress_before_unknown_status
    );
    assert_eq!(
        character_json_hash(&pool).await,
        characters_before_unknown_status
    );

    sqlx::query("UPDATE public.novels SET status = NULL")
        .execute(&pool)
        .await
        .unwrap();
    let progress_before_null_status = reading_progress_json_hash(&pool).await;
    let characters_before_null_status = character_json_hash(&pool).await;
    assert_progress_migration_fails_and_rolls_back(&pool, "novel has no readable chapter").await;
    assert_eq!(
        reading_progress_json_hash(&pool).await,
        progress_before_null_status
    );
    assert_eq!(
        character_json_hash(&pool).await,
        characters_before_null_status
    );

    pool.close().await;
    sqlx::query("DROP DATABASE novelworld_legacy_progress_missing_status WITH (FORCE)")
        .execute(&admin)
        .await
        .unwrap();
}

#[tokio::test]
async fn current_snapshot_replays_after_shared_uploader_deletion() {
    let admin = connect_test_pool(1).await;
    sqlx::query("DROP DATABASE IF EXISTS novelworld_restore_replay WITH (FORCE)")
        .execute(&admin)
        .await
        .unwrap();
    sqlx::query("CREATE DATABASE novelworld_restore_replay")
        .execute(&admin)
        .await
        .unwrap();

    let options = PgConnectOptions::from_str(&db_url())
        .unwrap()
        .database("novelworld_restore_replay");
    let restored = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    sqlx::raw_sql(FRESH_SCHEMA)
        .execute(&restored)
        .await
        .unwrap();

    let uploader = uuid::Uuid::new_v4();
    let reader_a = uuid::Uuid::new_v4();
    let reader_b = uuid::Uuid::new_v4();
    let novel = uuid::Uuid::new_v4();
    sqlx::query(
        "INSERT INTO users (id, email, password_hash) VALUES \
             ($1, $2, 'test-hash'), ($3, $4, 'test-hash'), ($5, $6, 'test-hash')",
    )
    .bind(uploader)
    .bind(format!("restore-uploader-{uploader}@test.invalid"))
    .bind(reader_a)
    .bind(format!("restore-reader-a-{reader_a}@test.invalid"))
    .bind(reader_b)
    .bind(format!("restore-reader-b-{reader_b}@test.invalid"))
    .execute(&restored)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO novels \
             (id, user_id, title, world_summary, genre, total_chapters, status) \
         VALUES ($1, $2, 'Shared restore fixture', 'world', 'fantasy', 1, 'ready')",
    )
    .bind(novel)
    .bind(uploader)
    .execute(&restored)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO user_novels (user_id, novel_id) VALUES \
             ($1, $4), ($2, $4), ($3, $4)",
    )
    .bind(uploader)
    .bind(reader_a)
    .bind(reader_b)
    .bind(novel)
    .execute(&restored)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO chapters (novel_id, chapter_number, content) \
         VALUES ($1, 1, 'A durable chapter')",
    )
    .bind(novel)
    .execute(&restored)
    .await
    .unwrap();
    sqlx::query("INSERT INTO characters (novel_id, name) VALUES ($1, 'Restore character')")
        .bind(novel)
        .execute(&restored)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO canon_story_models \
             (novel_id, model_version, schema_version, prompt_version, content) \
         VALUES ($1, 1, 1, 'restore-replay-v1', '{}'::jsonb)",
    )
    .bind(novel)
    .execute(&restored)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO novel_import_jobs (novel_id, stage, status) \
         VALUES ($1, 'completed', 'completed')",
    )
    .bind(novel)
    .execute(&restored)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO narrative_nodes \
             (id, user_id, novel_id, chapter_number, description) VALUES \
             ($1, $2, $3, 1, 'Reader A node'), \
             ($4, $5, $3, 1, 'Reader B node')",
    )
    .bind(uuid::Uuid::new_v4())
    .bind(reader_a)
    .bind(novel)
    .bind(uuid::Uuid::new_v4())
    .bind(reader_b)
    .execute(&restored)
    .await
    .unwrap();

    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(uploader)
        .execute(&restored)
        .await
        .unwrap();
    // Simulate a drifted historical ownership key in a restored current
    // snapshot. NOT VALID permits the already-orphaned attribution row.
    sqlx::query(
        "ALTER TABLE novels ADD CONSTRAINT restore_legacy_novels_user_id_fkey \
         FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE NOT VALID",
    )
    .execute(&restored)
    .await
    .unwrap();

    for _ in 0..2 {
        for migration in ALL_MIGRATIONS {
            sqlx::raw_sql(*migration).execute(&restored).await.unwrap();
        }
    }

    let uploader_attribution: uuid::Uuid =
        sqlx::query_scalar("SELECT user_id FROM novels WHERE id = $1")
            .bind(novel)
            .fetch_one(&restored)
            .await
            .unwrap();
    assert_eq!(uploader_attribution, uploader);
    let counts: (i64, i64, i64, i64, i64, i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT \
            (SELECT COUNT(*) FROM users WHERE id = $1), \
            (SELECT COUNT(*) FROM novels WHERE id = $2), \
            (SELECT COUNT(*) FROM user_novels WHERE novel_id = $2), \
            (SELECT COUNT(*) FROM chapters WHERE novel_id = $2), \
            (SELECT COUNT(*) FROM characters WHERE novel_id = $2), \
            (SELECT COUNT(*) FROM novel_import_jobs \
             WHERE novel_id = $2 AND status = 'completed'), \
            (SELECT COUNT(*) FROM canon_story_models WHERE novel_id = $2), \
            (SELECT COUNT(*) FROM narrative_nodes WHERE novel_id = $2), \
            (SELECT COUNT(*) FROM erasure_records \
             WHERE subject_type = 'user' AND subject_id = $1), \
            (SELECT COUNT(*) FROM erasure_records \
             WHERE subject_type = 'novel' AND subject_id = $2)",
    )
    .bind(uploader)
    .bind(novel)
    .fetch_one(&restored)
    .await
    .unwrap();
    assert_eq!(counts, (0, 1, 2, 1, 1, 1, 1, 2, 1, 0));

    let retired_contracts: (i64, i64) = sqlx::query_as(
        "SELECT \
            (SELECT COUNT(*) FROM pg_catalog.pg_constraint \
             WHERE conname = 'narrative_nodes_novel_chapter_key' \
               AND conrelid = 'public.narrative_nodes'::pg_catalog.regclass), \
            (SELECT COUNT(*) FROM pg_catalog.pg_constraint AS ownership \
             WHERE ownership.contype = 'f' \
               AND ownership.conrelid = 'public.novels'::pg_catalog.regclass \
               AND ownership.confrelid = 'public.users'::pg_catalog.regclass \
               AND ownership.conkey = ARRAY[( \
                   SELECT attribute.attnum \
                   FROM pg_catalog.pg_attribute AS attribute \
                   WHERE attribute.attrelid = ownership.conrelid \
                     AND attribute.attname = 'user_id' \
               )])",
    )
    .fetch_one(&restored)
    .await
    .unwrap();
    assert_eq!(retired_contracts, (0, 0));

    restored.close().await;
    sqlx::query("DROP DATABASE novelworld_restore_replay WITH (FORCE)")
        .execute(&admin)
        .await
        .unwrap();
}

#[tokio::test]
async fn fresh_schema_matches_replayable_chat_turn_contract() {
    let admin = connect_test_pool(1).await;
    sqlx::query("DROP DATABASE IF EXISTS novelworld_fresh_contract WITH (FORCE)")
        .execute(&admin)
        .await
        .unwrap();
    sqlx::query("CREATE DATABASE novelworld_fresh_contract")
        .execute(&admin)
        .await
        .unwrap();

    let options = PgConnectOptions::from_str(&db_url())
        .unwrap()
        .database("novelworld_fresh_contract");
    let fresh = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();

    sqlx::raw_sql(FRESH_SCHEMA).execute(&fresh).await.unwrap();
    let incomplete_user = uuid::Uuid::new_v4();
    let incomplete_novel = uuid::Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, 'test-hash')")
        .bind(incomplete_user)
        .bind(format!("incomplete-ready-{incomplete_user}@test.invalid"))
        .execute(&fresh)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO novels (id, user_id, title, status) VALUES ($1, $2, 'Incomplete ready', 'ready')",
    )
    .bind(incomplete_novel)
    .bind(incomplete_user)
    .execute(&fresh)
    .await
    .unwrap();
    let mismatched_novel = uuid::Uuid::new_v4();
    sqlx::query(
        "INSERT INTO novels (id, user_id, title, world_summary, genre, total_chapters, status) \
         VALUES ($1, $2, 'Mismatched ready', 'world', 'fantasy', 2, 'ready')",
    )
    .bind(mismatched_novel)
    .bind(incomplete_user)
    .execute(&fresh)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO chapters (novel_id, chapter_number, content) \
         VALUES ($1, 1, 'Only one durable chapter')",
    )
    .bind(mismatched_novel)
    .execute(&fresh)
    .await
    .unwrap();
    sqlx::query("INSERT INTO characters (novel_id, name) VALUES ($1, 'Legacy character')")
        .bind(mismatched_novel)
        .execute(&fresh)
        .await
        .unwrap();
    let failed_novel = uuid::Uuid::new_v4();
    sqlx::query(
        "INSERT INTO novels (id, user_id, title, status, parse_error) \
         VALUES ($1, $2, 'Failed with internal detail', 'error', \
                 'provider secret from the old runtime')",
    )
    .bind(failed_novel)
    .bind(incomplete_user)
    .execute(&fresh)
    .await
    .unwrap();
    // total_chapters agrees with the row count, but chapter 2 is missing: the
    // novel must not be backfilled as a terminal completed import.
    let gapped_novel = uuid::Uuid::new_v4();
    sqlx::query(
        "INSERT INTO novels (id, user_id, title, world_summary, genre, total_chapters, status) \
         VALUES ($1, $2, 'Gapped ready', 'world', 'fantasy', 2, 'ready')",
    )
    .bind(gapped_novel)
    .bind(incomplete_user)
    .execute(&fresh)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO chapters (novel_id, chapter_number, content) \
         VALUES ($1, 1, 'First durable chapter'), ($1, 3, 'Third durable chapter')",
    )
    .bind(gapped_novel)
    .execute(&fresh)
    .await
    .unwrap();
    sqlx::query("INSERT INTO characters (novel_id, name) VALUES ($1, 'Gapped character')")
        .bind(gapped_novel)
        .execute(&fresh)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO canon_story_models \
             (novel_id, model_version, schema_version, prompt_version, content) \
         VALUES ($1, 1, 1, 'legacy-backfill-test-v1', '{}'::jsonb)",
    )
    .bind(gapped_novel)
    .execute(&fresh)
    .await
    .unwrap();
    let blank_novel = uuid::Uuid::new_v4();
    sqlx::query(
        "INSERT INTO novels (id, user_id, title, world_summary, genre, total_chapters, status) \
         VALUES ($1, $2, 'Blank ready', 'world', 'fantasy', 1, 'ready')",
    )
    .bind(blank_novel)
    .bind(incomplete_user)
    .execute(&fresh)
    .await
    .unwrap();
    // Tabs and newlines survive a default BTRIM(), which strips only spaces.
    sqlx::query("INSERT INTO chapters (novel_id, chapter_number, content) VALUES ($1, 1, $2)")
        .bind(blank_novel)
        .bind("\t\n \t")
        .execute(&fresh)
        .await
        .unwrap();
    // Non-ASCII whitespace survives a POSIX [:space:] test under LC_CTYPE=C,
    // while Rust str::trim() strips it: the backfill must agree with Rust
    // regardless of the database locale.
    let non_ascii_blank_novel = uuid::Uuid::new_v4();
    sqlx::query(
        "INSERT INTO novels (id, user_id, title, world_summary, genre, total_chapters, status) \
         VALUES ($1, $2, 'Non-ASCII blank ready', 'world', 'fantasy', 1, 'ready')",
    )
    .bind(non_ascii_blank_novel)
    .bind(incomplete_user)
    .execute(&fresh)
    .await
    .unwrap();
    sqlx::query("INSERT INTO chapters (novel_id, chapter_number, content) VALUES ($1, 1, $2)")
        .bind(non_ascii_blank_novel)
        .bind("\u{00a0}\u{3000}")
        .execute(&fresh)
        .await
        .unwrap();
    // An import interrupted before enrichment still carries total_chapters = 0
    // with every chapter durably stored, and must stay resumable.
    let resumable_novel = uuid::Uuid::new_v4();
    sqlx::query("INSERT INTO novels (id, user_id, title) VALUES ($1, $2, 'Interrupted import')")
        .bind(resumable_novel)
        .bind(incomplete_user)
        .execute(&fresh)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO chapters (novel_id, chapter_number, content) \
         VALUES ($1, 1, 'First durable chapter'), ($1, 2, 'Second durable chapter')",
    )
    .bind(resumable_novel)
    .execute(&fresh)
    .await
    .unwrap();
    for _ in 0..2 {
        sqlx::raw_sql(CHAT_TURN_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(NARRATIVE_CHOICE_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(SEED_REMOVAL_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(RUNTIME_LLM_CONFIG_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(CHAPTER_LORE_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(LLM_THINKING_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(NARRATIVE_ANCHOR_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(PLAYER_TIMELINE_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(CANON_STORY_MODEL_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(NARRATIVE_TRANSITION_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(LIVING_WORLD_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(SOURCE_FILE_STORAGE_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(DURABLE_IMPORT_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(ERASURE_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(CANON_CHECKPOINT_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(CANON_CHECKPOINT_EXPANSION_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(SHARED_NOVEL_SHELVES_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(ADVANCED_GAME_RULES_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(WORLD_TURN_MEMORY_PROJECTION_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(CHAPTER_TRANSLATIONS_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(USER_LLM_CONFIG_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(PERSONA_PROVENANCE_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(DIAGNOSTIC_LLM_BUDGET_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(DEEPSEEK_V41_DIAGNOSTIC_COST_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(BUDGETED_EMBEDDING_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(DIAGNOSTIC_ZERO_COST_RESERVATION_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(WORLD_TURN_COMPLETION_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
    }

    let fresh_diagnostic_schema = diagnostic_budget_schema_signature(&fresh).await;
    sqlx::query("DROP TABLE public.diagnostic_llm_attempts")
        .execute(&fresh)
        .await
        .unwrap();
    sqlx::query("DROP TABLE public.diagnostic_llm_budgets")
        .execute(&fresh)
        .await
        .unwrap();
    for _ in 0..2 {
        sqlx::raw_sql(DIAGNOSTIC_LLM_BUDGET_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(DEEPSEEK_V41_DIAGNOSTIC_COST_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(BUDGETED_EMBEDDING_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        sqlx::raw_sql(DIAGNOSTIC_ZERO_COST_RESERVATION_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
    }
    assert_eq!(
        fresh_diagnostic_schema,
        diagnostic_budget_schema_signature(&fresh).await
    );

    let repaired_incomplete: (String, Option<String>, String, String, Option<String>) =
        sqlx::query_as(
            "SELECT novel.status::text, novel.parse_error, job.stage, job.status, job.failure_code \
             FROM novels AS novel \
             JOIN novel_import_jobs AS job ON job.novel_id = novel.id \
             WHERE novel.id = $1",
        )
        .bind(incomplete_novel)
        .fetch_one(&fresh)
        .await
        .unwrap();
    assert_eq!(
        repaired_incomplete,
        (
            "error".into(),
            Some("Import data is incomplete after upgrade; retry or re-upload the source".into()),
            "source".into(),
            "failed".into(),
            Some("legacy_incomplete".into()),
        )
    );
    assert_eq!(
        sqlx::query_as::<_, (String, String, Option<String>)>(
            "SELECT stage, status, failure_code FROM novel_import_jobs WHERE novel_id = $1",
        )
        .bind(mismatched_novel)
        .fetch_one(&fresh)
        .await
        .unwrap(),
        (
            "chapters".into(),
            "failed".into(),
            Some("legacy_incomplete".into()),
        )
    );
    for invalid_novel in [gapped_novel, blank_novel, non_ascii_blank_novel] {
        assert_eq!(
            sqlx::query_as::<_, (String, String, Option<String>, Option<String>)>(
                "SELECT job.stage, job.status, job.failure_code, novel.parse_error \
                 FROM novels AS novel \
                 JOIN novel_import_jobs AS job ON job.novel_id = novel.id \
                 WHERE novel.id = $1",
            )
            .bind(invalid_novel)
            .fetch_one(&fresh)
            .await
            .unwrap(),
            (
                "source".into(),
                "failed".into(),
                Some("legacy_chapters_invalid".into()),
                Some("Imported chapters are unusable after upgrade; re-upload the source".into()),
            )
        );
    }
    assert_eq!(
        sqlx::query_as::<_, (String, String, Option<String>)>(
            "SELECT stage, status, failure_code FROM novel_import_jobs WHERE novel_id = $1",
        )
        .bind(resumable_novel)
        .fetch_one(&fresh)
        .await
        .unwrap(),
        (
            "chapters".into(),
            "failed".into(),
            Some("interrupted_upgrade".into()),
        )
    );
    assert_eq!(
        sqlx::query_as::<_, (String, Option<String>)>(
            "SELECT job.failure_code, novel.parse_error \
             FROM novels AS novel \
             JOIN novel_import_jobs AS job ON job.novel_id = novel.id \
             WHERE novel.id = $1",
        )
        .bind(failed_novel)
        .fetch_one(&fresh)
        .await
        .unwrap(),
        (
            "legacy_error".into(),
            Some("Previous import failed; retry or re-upload the source".into()),
        )
    );

    // The first revision of this migration recorded ready novels with gapped
    // chapters as completed imports. Replay must downgrade the misclassified
    // job instead of leaving the novel falsely ready forever.
    let misclassified_novel = uuid::Uuid::new_v4();
    sqlx::query(
        "INSERT INTO novels (id, user_id, title, world_summary, genre, total_chapters, status) \
         VALUES ($1, $2, 'Misclassified completed', 'world', 'fantasy', 2, 'ready')",
    )
    .bind(misclassified_novel)
    .bind(incomplete_user)
    .execute(&fresh)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO chapters (novel_id, chapter_number, content) \
         VALUES ($1, 1, 'First durable chapter'), ($1, 3, 'Third durable chapter')",
    )
    .bind(misclassified_novel)
    .execute(&fresh)
    .await
    .unwrap();
    sqlx::query("INSERT INTO characters (novel_id, name) VALUES ($1, 'Misclassified character')")
        .bind(misclassified_novel)
        .execute(&fresh)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO canon_story_models \
             (novel_id, model_version, schema_version, prompt_version, content) \
         VALUES ($1, 1, 1, 'legacy-misclassified-test-v1', '{}'::jsonb)",
    )
    .bind(misclassified_novel)
    .execute(&fresh)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO novel_import_jobs (novel_id, stage, status) \
         VALUES ($1, 'completed', 'completed')",
    )
    .bind(misclassified_novel)
    .execute(&fresh)
    .await
    .unwrap();
    sqlx::raw_sql(DURABLE_IMPORT_MIGRATION)
        .execute(&fresh)
        .await
        .unwrap();
    assert_eq!(
        sqlx::query_as::<_, (String, String, Option<String>, String, Option<String>)>(
            "SELECT job.stage, job.status, job.failure_code, \
                    novel.status::text, novel.parse_error \
             FROM novels AS novel \
             JOIN novel_import_jobs AS job ON job.novel_id = novel.id \
             WHERE novel.id = $1",
        )
        .bind(misclassified_novel)
        .fetch_one(&fresh)
        .await
        .unwrap(),
        (
            "source".into(),
            "failed".into(),
            Some("legacy_chapters_invalid".into()),
            "error".into(),
            Some("Imported chapters are unusable after upgrade; re-upload the source".into()),
        )
    );
    let downgrade_stamps =
        sqlx::query_as::<_, (chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>)>(
            "SELECT job.updated_at, novel.updated_at \
             FROM novels AS novel \
             JOIN novel_import_jobs AS job ON job.novel_id = novel.id \
             WHERE novel.id = $1",
        )
        .bind(misclassified_novel)
        .fetch_one(&fresh)
        .await
        .unwrap();
    sqlx::raw_sql(DURABLE_IMPORT_MIGRATION)
        .execute(&fresh)
        .await
        .unwrap();
    assert_eq!(
        sqlx::query_as::<_, (chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>)>(
            "SELECT job.updated_at, novel.updated_at \
                 FROM novels AS novel \
                 JOIN novel_import_jobs AS job ON job.novel_id = novel.id \
                 WHERE novel.id = $1",
        )
        .bind(misclassified_novel)
        .fetch_one(&fresh)
        .await
        .unwrap(),
        downgrade_stamps
    );

    let contract_exists: bool = sqlx::query_scalar(
        "SELECT to_regclass('public.chat_turns') IS NOT NULL \
             AND to_regclass('public.world_turns') IS NOT NULL \
             AND EXISTS ( \
                 SELECT 1 FROM information_schema.columns \
                 WHERE table_schema = 'public' \
                   AND table_name = 'chat_messages' \
                   AND column_name = 'turn_id' \
                   AND is_nullable = 'YES' \
             )",
    )
    .fetch_one(&fresh)
    .await
    .unwrap();
    assert!(contract_exists);

    let readiness = PgReadinessProbe::new(fresh.clone());
    assert!(readiness.is_ready().await);

    let narrative_readiness = NarrativePgReadinessProbe::new(fresh.clone());
    assert!(narrative_readiness.is_ready().await);

    // The ordered journal index is a separate readiness requirement. Its
    // absence or a same-named index with the wrong order must fail closed.
    sqlx::raw_sql(
        "DROP INDEX public.idx_world_turns_journal_turn_number; \
         CREATE INDEX idx_world_turns_journal_turn_number \
         ON public.world_turns(user_id, novel_id, completed_at DESC) \
         WHERE status = 'completed';",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(!narrative_readiness.is_ready().await);
    {
        let mut connection = fresh.acquire().await.unwrap();
        let error = sqlx::raw_sql(WORLD_TURN_JOURNAL_ORDER_MIGRATION)
            .execute(&mut *connection)
            .await
            .expect_err("migration accepted the wrong index order");
        assert!(error
            .to_string()
            .contains("world turn journal index has the wrong definition"));
        sqlx::query("ROLLBACK")
            .execute(&mut *connection)
            .await
            .unwrap();
    }
    sqlx::query("DROP INDEX public.idx_world_turns_journal_turn_number")
        .execute(&fresh)
        .await
        .unwrap();
    assert!(!narrative_readiness.is_ready().await);
    for _ in 0..2 {
        sqlx::raw_sql(WORLD_TURN_JOURNAL_ORDER_MIGRATION)
            .execute(&fresh)
            .await
            .unwrap();
        assert!(narrative_readiness.is_ready().await);
    }
    sqlx::raw_sql(
        "ALTER TABLE public.world_turns \
         DROP CONSTRAINT world_turns_resolution_check, \
         ADD CONSTRAINT world_turns_resolution_check CHECK (resolution IS NULL)",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(!narrative_readiness.is_ready().await);
    sqlx::raw_sql(
        "ALTER TABLE public.world_turns \
         DROP CONSTRAINT world_turns_resolution_check, \
         ADD CONSTRAINT world_turns_resolution_check \
         CHECK (resolution IS NULL OR pg_catalog.jsonb_typeof(resolution) = 'object')",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(narrative_readiness.is_ready().await);
    sqlx::raw_sql(
        "ALTER TABLE public.world_turns \
         DROP COLUMN memory_projection_completed_at, \
         DROP COLUMN memory_projection_status CASCADE",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(!narrative_readiness.is_ready().await);
    sqlx::raw_sql(WORLD_TURN_MEMORY_PROJECTION_MIGRATION)
        .execute(&fresh)
        .await
        .unwrap();
    assert!(narrative_readiness.is_ready().await);
    sqlx::raw_sql(
        "ALTER TABLE public.world_turns \
         DROP CONSTRAINT world_turns_memory_projection_state_check, \
         ADD CONSTRAINT world_turns_memory_projection_state_check \
         CHECK (memory_projection_completed_at IS NULL OR status = 'completed')",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(!narrative_readiness.is_ready().await);
    let constraint_drift = sqlx::raw_sql(WORLD_TURN_MEMORY_PROJECTION_MIGRATION)
        .execute(&fresh)
        .await
        .unwrap_err();
    assert!(
        constraint_drift
            .to_string()
            .contains("world turn memory projection state constraint has an unexpected definition"),
        "unexpected migration error: {constraint_drift:#}"
    );
    // Production executes this explicitly transactional file through a
    // short-lived psql process, whose failed connection closes and rolls back.
    // This test deliberately keeps one pooled connection, so clear the failed
    // transaction before repairing the injected drift.
    sqlx::query("ROLLBACK").execute(&fresh).await.unwrap();
    sqlx::query(
        "ALTER TABLE public.world_turns \
         DROP CONSTRAINT world_turns_memory_projection_state_check",
    )
    .execute(&fresh)
    .await
    .unwrap();
    sqlx::raw_sql(WORLD_TURN_MEMORY_PROJECTION_MIGRATION)
        .execute(&fresh)
        .await
        .unwrap();
    assert!(narrative_readiness.is_ready().await);
    sqlx::query(
        "ALTER TABLE public.world_turns \
         ALTER COLUMN memory_projection_status SET DEFAULT 'saved'::character varying",
    )
    .execute(&fresh)
    .await
    .unwrap();
    let column_drift = sqlx::raw_sql(WORLD_TURN_MEMORY_PROJECTION_MIGRATION)
        .execute(&fresh)
        .await
        .unwrap_err();
    assert!(
        column_drift
            .to_string()
            .contains("world turn memory projection columns have an unexpected definition"),
        "unexpected migration error: {column_drift:#}"
    );
    sqlx::query("ROLLBACK").execute(&fresh).await.unwrap();
    sqlx::query(
        "ALTER TABLE public.world_turns \
         ALTER COLUMN memory_projection_status SET DEFAULT 'pending'::character varying",
    )
    .execute(&fresh)
    .await
    .unwrap();
    sqlx::raw_sql(WORLD_TURN_MEMORY_PROJECTION_MIGRATION)
        .execute(&fresh)
        .await
        .unwrap();
    assert!(narrative_readiness.is_ready().await);

    // A failed concurrent unique-index build leaves an exact-name, exact-SQL
    // catalog object that is not enforced. Neither migration replay nor
    // readiness may mistake those strings for an authoritative uniqueness
    // fence.
    sqlx::query(
        "INSERT INTO public.world_states (user_id, novel_id) VALUES ($1, $2) \
         ON CONFLICT (user_id, novel_id) DO NOTHING",
    )
    .bind(incomplete_user)
    .bind(incomplete_novel)
    .execute(&fresh)
    .await
    .unwrap();
    sqlx::query("DROP INDEX public.idx_world_turns_one_in_progress")
        .execute(&fresh)
        .await
        .unwrap();
    let invalid_turn_a = uuid::Uuid::new_v4();
    let invalid_turn_b = uuid::Uuid::new_v4();
    for (turn_id, fingerprint, expected_turn_number) in [
        (invalid_turn_a, vec![91_u8; 32], 0_i64),
        (invalid_turn_b, vec![92_u8; 32], 1_i64),
    ] {
        sqlx::query(
            "INSERT INTO public.world_turns ( \
                 id, user_id, novel_id, request_fingerprint, action, \
                 expected_turn_number, status, lease_expires_at \
             ) VALUES ($1, $2, $3, $4, '{}'::jsonb, $5, 'in_progress', \
                       NOW() + INTERVAL '5 minutes')",
        )
        .bind(turn_id)
        .bind(incomplete_user)
        .bind(incomplete_novel)
        .bind(fingerprint)
        .bind(expected_turn_number)
        .execute(&fresh)
        .await
        .unwrap();
    }
    let concurrent_build_error = sqlx::query(
        "CREATE UNIQUE INDEX CONCURRENTLY idx_world_turns_one_in_progress \
         ON public.world_turns(user_id, novel_id) \
         WHERE status = 'in_progress' \
            OR (status = 'completed' AND memory_projection_status = 'pending')",
    )
    .execute(&fresh)
    .await
    .unwrap_err();
    assert_eq!(
        concurrent_build_error
            .as_database_error()
            .and_then(|error| error.code().map(|code| code.into_owned()))
            .as_deref(),
        Some("23505"),
        "unexpected concurrent index error: {concurrent_build_error:#}"
    );
    let invalid_index_flags: (bool, bool, bool, bool) = sqlx::query_as(
        "SELECT indisunique, indisvalid, indisready, indislive \
         FROM pg_catalog.pg_index \
         WHERE indexrelid = \
             'public.idx_world_turns_one_in_progress'::pg_catalog.regclass \
           AND indrelid = 'public.world_turns'::pg_catalog.regclass",
    )
    .fetch_one(&fresh)
    .await
    .unwrap();
    assert!(invalid_index_flags.0);
    assert!(!invalid_index_flags.1 || !invalid_index_flags.2 || !invalid_index_flags.3);
    assert!(!narrative_readiness.is_ready().await);

    sqlx::query("DELETE FROM public.world_turns WHERE id = $1")
        .bind(invalid_turn_b)
        .execute(&fresh)
        .await
        .unwrap();
    sqlx::raw_sql(WORLD_TURN_MEMORY_PROJECTION_MIGRATION)
        .execute(&fresh)
        .await
        .unwrap();
    let repaired_index_flags: (bool, bool, bool, bool) = sqlx::query_as(
        "SELECT indisunique, indisvalid, indisready, indislive \
         FROM pg_catalog.pg_index \
         WHERE indexrelid = \
             'public.idx_world_turns_one_in_progress'::pg_catalog.regclass \
           AND indrelid = 'public.world_turns'::pg_catalog.regclass",
    )
    .fetch_one(&fresh)
    .await
    .unwrap();
    assert_eq!(repaired_index_flags, (true, true, true, true));
    assert!(narrative_readiness.is_ready().await);
    let duplicate_after_repair = sqlx::query(
        "INSERT INTO public.world_turns ( \
             id, user_id, novel_id, request_fingerprint, action, \
             expected_turn_number, status, lease_expires_at \
         ) VALUES ($1, $2, $3, $4, '{}'::jsonb, 2, 'in_progress', \
                   NOW() + INTERVAL '5 minutes')",
    )
    .bind(uuid::Uuid::new_v4())
    .bind(incomplete_user)
    .bind(incomplete_novel)
    .bind(vec![93_u8; 32])
    .execute(&fresh)
    .await
    .unwrap_err();
    assert_eq!(
        duplicate_after_repair
            .as_database_error()
            .and_then(|error| error.code().map(|code| code.into_owned()))
            .as_deref(),
        Some("23505")
    );

    let novel_readiness = NovelPgReadinessProbe::new(fresh.clone());
    assert!(novel_readiness.is_ready().await);
    sqlx::raw_sql(
        "ALTER TABLE public.user_choices DROP CONSTRAINT user_choices_user_node_key; \
         ALTER TABLE public.user_choices ADD CONSTRAINT user_choices_user_node_key \
             UNIQUE(node_id, user_id)",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(!narrative_readiness.is_ready().await);
    sqlx::raw_sql(
        "ALTER TABLE public.user_choices DROP CONSTRAINT user_choices_user_node_key; \
         ALTER TABLE public.user_choices ADD CONSTRAINT user_choices_user_node_key \
             UNIQUE(user_id, node_id)",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(narrative_readiness.is_ready().await);

    // Constraint text renders the parent relative to search_path: once a
    // same-named clone leads the path, the healthy key deparses as
    // 'public.narrative_nodes(...)' while a key onto the clone deparses
    // exactly like the expected text. Readiness has to compare catalog
    // identity in both directions.
    sqlx::raw_sql(
        "CREATE SCHEMA decoy; \
         CREATE TABLE decoy.narrative_nodes ( \
             id UUID NOT NULL, novel_id UUID NOT NULL, chapter_number INTEGER NOT NULL, \
             UNIQUE (id, novel_id, chapter_number)); \
         INSERT INTO decoy.narrative_nodes (id, novel_id, chapter_number) \
             SELECT node_id, novel_id, chapter_number FROM public.user_choices",
    )
    .execute(&fresh)
    .await
    .unwrap();
    let shadowed = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(
            PgConnectOptions::from_str(&db_url())
                .unwrap()
                .database("novelworld_fresh_contract")
                .options([("search_path", "decoy,public")]),
        )
        .await
        .unwrap();
    let shadowed_readiness = NarrativePgReadinessProbe::new(shadowed.clone());
    assert!(shadowed_readiness.is_ready().await);
    sqlx::raw_sql(
        "ALTER TABLE public.user_choices \
         DROP CONSTRAINT user_choices_node_scope_fkey, \
         ADD CONSTRAINT user_choices_node_scope_fkey \
             FOREIGN KEY (node_id, novel_id, chapter_number) \
             REFERENCES decoy.narrative_nodes(id, novel_id, chapter_number) \
             ON DELETE CASCADE",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(!shadowed_readiness.is_ready().await);
    sqlx::raw_sql(
        "ALTER TABLE public.user_choices \
         DROP CONSTRAINT user_choices_node_scope_fkey, \
         ADD CONSTRAINT user_choices_node_scope_fkey \
             FOREIGN KEY (node_id, novel_id, chapter_number) \
             REFERENCES public.narrative_nodes(id, novel_id, chapter_number) \
             ON DELETE CASCADE",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(shadowed_readiness.is_ready().await);
    sqlx::raw_sql(
        "CREATE TABLE decoy.world_states ( \
             user_id UUID NOT NULL, novel_id UUID NOT NULL, UNIQUE (user_id, novel_id)); \
         INSERT INTO decoy.world_states (user_id, novel_id) \
             SELECT user_id, novel_id FROM public.world_turns; \
         ALTER TABLE public.world_turns \
         DROP CONSTRAINT world_turns_world_state_fkey, \
         ADD CONSTRAINT world_turns_world_state_fkey \
             FOREIGN KEY (user_id, novel_id) \
             REFERENCES decoy.world_states(user_id, novel_id) ON DELETE CASCADE",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(!shadowed_readiness.is_ready().await);
    sqlx::raw_sql(
        "ALTER TABLE public.world_turns \
         DROP CONSTRAINT world_turns_world_state_fkey, \
         ADD CONSTRAINT world_turns_world_state_fkey \
             FOREIGN KEY (user_id, novel_id) \
             REFERENCES public.world_states(user_id, novel_id) ON DELETE CASCADE",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(shadowed_readiness.is_ready().await);
    shadowed.close().await;
    sqlx::query("DROP SCHEMA decoy CASCADE")
        .execute(&fresh)
        .await
        .unwrap();
    assert!(narrative_readiness.is_ready().await);

    sqlx::raw_sql(
        "ALTER TABLE public.chat_turns \
         DROP CONSTRAINT chat_turns_persona_source_chapter_high_water_check; \
         ALTER TABLE public.chat_turns \
         ADD CONSTRAINT chat_turns_persona_source_chapter_high_water_check \
         CHECK (persona_source_chapter_high_water IS NULL \
                OR persona_source_chapter_high_water >= 1)",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(!readiness.is_ready().await);
    sqlx::raw_sql(PERSONA_PROVENANCE_MIGRATION)
        .execute(&fresh)
        .await
        .unwrap();
    assert!(readiness.is_ready().await);

    sqlx::raw_sql(
        "ALTER TABLE public.character_memories \
         DROP CONSTRAINT character_memories_persona_source_chapter_high_water_check; \
         ALTER TABLE public.character_memories \
         ADD CONSTRAINT character_memories_persona_source_chapter_high_water_check \
         CHECK (persona_source_chapter_high_water IS NULL \
                OR (chapter_number IS NOT NULL \
                    AND persona_source_chapter_high_water >= 1 \
                    AND persona_source_chapter_high_water <= chapter_number))",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(!readiness.is_ready().await);
    sqlx::raw_sql(PERSONA_PROVENANCE_MIGRATION)
        .execute(&fresh)
        .await
        .unwrap();
    assert!(readiness.is_ready().await);

    sqlx::raw_sql(
        "DROP INDEX public.idx_chat_turns_one_in_progress; \
         CREATE UNIQUE INDEX idx_chat_turns_one_in_progress \
             ON public.chat_turns(character_id, user_id, novel_id) \
             WHERE status = 'in_progress'",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(!readiness.is_ready().await);
    sqlx::query("DROP INDEX public.idx_chat_turns_one_in_progress")
        .execute(&fresh)
        .await
        .unwrap();
    sqlx::raw_sql(CHAT_TURN_MIGRATION)
        .execute(&fresh)
        .await
        .unwrap();
    assert!(readiness.is_ready().await);

    sqlx::raw_sql(
        "DROP INDEX public.idx_chat_messages_turn_role_unique; \
         CREATE UNIQUE INDEX idx_chat_messages_turn_role_unique \
             ON public.chat_messages(role, turn_id) \
             WHERE turn_id IS NOT NULL",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(!readiness.is_ready().await);
    sqlx::query("DROP INDEX public.idx_chat_messages_turn_role_unique")
        .execute(&fresh)
        .await
        .unwrap();
    sqlx::raw_sql(CHAT_TURN_MIGRATION)
        .execute(&fresh)
        .await
        .unwrap();
    assert!(readiness.is_ready().await);

    let seed_id = uuid::Uuid::parse_str("00000000-0000-0000-0000-000000000001").unwrap();
    let seed_hash = "$2b$12$LQv3c1yqBWVHxkd0LHAkCOYz6TiGniMnCGkzBMqVbNxoQyJXkBxKi";
    sqlx::query(
        "INSERT INTO users (id, email, password_hash, role) VALUES ($1, 'admin@novelworld.dev', $2, 'admin')",
    )
    .bind(seed_id)
    .bind(seed_hash)
    .execute(&fresh)
    .await
    .unwrap();
    sqlx::raw_sql(SEED_REMOVAL_MIGRATION)
        .execute(&fresh)
        .await
        .unwrap();
    assert!(
        !sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM users WHERE id = $1)")
            .bind(seed_id)
            .fetch_one(&fresh)
            .await
            .unwrap()
    );

    let owned_novel = uuid::Uuid::new_v4();
    sqlx::query(
        "INSERT INTO users (id, email, password_hash, role) VALUES ($1, 'admin@novelworld.dev', $2, 'admin')",
    )
    .bind(seed_id)
    .bind(seed_hash)
    .execute(&fresh)
    .await
    .unwrap();
    sqlx::query("INSERT INTO novels (id, user_id, title) VALUES ($1, $2, 'Seed data')")
        .bind(owned_novel)
        .bind(seed_id)
        .execute(&fresh)
        .await
        .unwrap();
    let error = sqlx::raw_sql(SEED_REMOVAL_MIGRATION)
        .execute(&fresh)
        .await
        .unwrap_err();
    assert!(error
        .to_string()
        .contains("known default admin credential owns product data"));
    sqlx::query("DELETE FROM novels WHERE id = $1")
        .bind(owned_novel)
        .execute(&fresh)
        .await
        .unwrap();
    sqlx::raw_sql(SEED_REMOVAL_MIGRATION)
        .execute(&fresh)
        .await
        .unwrap();

    sqlx::query(
        "ALTER TABLE public.chapter_translations \
         DROP CONSTRAINT chapter_translations_pkey, \
         ADD CONSTRAINT chapter_translations_pkey \
             PRIMARY KEY (chapter_id, source_sha256, profile) \
             DEFERRABLE INITIALLY IMMEDIATE",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(!novel_readiness.is_ready().await);
    let translation_contract_error = sqlx::raw_sql(CHAPTER_TRANSLATIONS_MIGRATION)
        .execute(&fresh)
        .await
        .unwrap_err();
    assert!(translation_contract_error
        .to_string()
        .contains("chapter translations primary key has an unexpected definition"));
    sqlx::query("ROLLBACK").execute(&fresh).await.unwrap();
    sqlx::query(
        "ALTER TABLE public.chapter_translations \
         DROP CONSTRAINT chapter_translations_pkey, \
         ADD CONSTRAINT chapter_translations_pkey \
         PRIMARY KEY (chapter_id, source_sha256, profile)",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(novel_readiness.is_ready().await);

    sqlx::query(
        "ALTER TABLE public.novel_import_jobs \
         DROP CONSTRAINT novel_import_jobs_stage_check, \
         ADD CONSTRAINT novel_import_jobs_stage_check CHECK (TRUE)",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(!novel_readiness.is_ready().await);
    sqlx::query(
        "ALTER TABLE public.novel_import_jobs \
         DROP CONSTRAINT novel_import_jobs_stage_check, \
         ADD CONSTRAINT novel_import_jobs_stage_check \
             CHECK (stage IN ('source', 'chapters', 'enriched', 'completed'))",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(novel_readiness.is_ready().await);

    sqlx::query(
        "ALTER TABLE public.novel_import_jobs \
         DROP CONSTRAINT novel_import_jobs_novel_id_fkey, \
         ADD CONSTRAINT novel_import_jobs_novel_id_fkey \
             FOREIGN KEY (novel_id) REFERENCES public.novels(id)",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(!novel_readiness.is_ready().await);
    sqlx::query(
        "ALTER TABLE public.novel_import_jobs \
         DROP CONSTRAINT novel_import_jobs_novel_id_fkey",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(!novel_readiness.is_ready().await);
    // A cascading foreign key on any other column must not stand in for the
    // one that protects novel_id.
    sqlx::query(
        "ALTER TABLE public.novel_import_jobs \
         ADD COLUMN decoy_novel_id UUID \
             REFERENCES public.novels(id) ON DELETE CASCADE",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(!novel_readiness.is_ready().await);
    sqlx::query("ALTER TABLE public.novel_import_jobs DROP COLUMN decoy_novel_id")
        .execute(&fresh)
        .await
        .unwrap();
    // A validated cascading key onto a clone of novels deparses identically to
    // the real one, so readiness has to compare catalog identity instead.
    sqlx::raw_sql(
        "CREATE TABLE public.novels_clone (id UUID PRIMARY KEY); \
         INSERT INTO public.novels_clone (id) \
             SELECT novel_id FROM public.novel_import_jobs; \
         ALTER TABLE public.novel_import_jobs \
         ADD CONSTRAINT novel_import_jobs_novel_id_fkey \
             FOREIGN KEY (novel_id) REFERENCES public.novels_clone(id) \
             ON DELETE CASCADE",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(!novel_readiness.is_ready().await);
    sqlx::raw_sql(
        "ALTER TABLE public.novel_import_jobs \
         DROP CONSTRAINT novel_import_jobs_novel_id_fkey; \
         DROP TABLE public.novels_clone",
    )
    .execute(&fresh)
    .await
    .unwrap();
    sqlx::query(
        "ALTER TABLE public.novel_import_jobs \
         ADD CONSTRAINT novel_import_jobs_novel_id_fkey \
             FOREIGN KEY (novel_id) REFERENCES public.novels(id) ON DELETE CASCADE",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(novel_readiness.is_ready().await);

    sqlx::query(
        "ALTER TABLE public.novel_import_jobs \
         DROP CONSTRAINT novel_import_jobs_state_check, \
         ADD CONSTRAINT novel_import_jobs_state_check CHECK (TRUE)",
    )
    .execute(&fresh)
    .await
    .unwrap();
    assert!(!novel_readiness.is_ready().await);

    fresh.close().await;
    sqlx::query("DROP DATABASE novelworld_fresh_contract WITH (FORCE)")
        .execute(&admin)
        .await
        .unwrap();
}

#[tokio::test]
async fn chat_world_revision_upgrade_is_exact_and_replay_safe() {
    let admin = connect_test_pool(1).await;
    sqlx::query("DROP DATABASE IF EXISTS novelworld_chat_revision_contract WITH (FORCE)")
        .execute(&admin)
        .await
        .unwrap();
    sqlx::query("CREATE DATABASE novelworld_chat_revision_contract")
        .execute(&admin)
        .await
        .unwrap();

    let options = PgConnectOptions::from_str(&db_url())
        .unwrap()
        .database("novelworld_chat_revision_contract");
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    sqlx::raw_sql(FRESH_SCHEMA).execute(&pool).await.unwrap();
    sqlx::query("ALTER TABLE public.chat_turns DROP COLUMN world_revision")
        .execute(&pool)
        .await
        .unwrap();

    let user_id = uuid::Uuid::new_v4();
    let novel_id = uuid::Uuid::new_v4();
    let character_id = uuid::Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, 'hash')")
        .bind(user_id)
        .bind(format!("chat-revision-{user_id}@test.invalid"))
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO novels (id, user_id, title) VALUES ($1, $2, 'Causal chat')")
        .bind(novel_id)
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO characters (id, novel_id, name) VALUES ($1, $2, 'Witness')")
        .bind(character_id)
        .bind(novel_id)
        .execute(&pool)
        .await
        .unwrap();

    let in_progress_id = uuid::Uuid::new_v4();
    let completed_id = uuid::Uuid::new_v4();
    let failed_id = uuid::Uuid::new_v4();
    sqlx::query(
        "INSERT INTO chat_turns (\
             id, user_id, character_id, novel_id, request_fingerprint, chapter_context, \
             reader_identity_type, deviation_mode, status, lease_expires_at) \
         VALUES ($1, $2, $3, $4, $5, 1, 'self', 'canon', 'in_progress', NOW())",
    )
    .bind(in_progress_id)
    .bind(user_id)
    .bind(character_id)
    .bind(novel_id)
    .bind(vec![1_u8; 32])
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO chat_turns (\
             id, user_id, character_id, novel_id, request_fingerprint, chapter_context, \
             reader_identity_type, deviation_mode, status, completed_at) \
         VALUES ($1, $2, $3, $4, $5, 1, 'self', 'canon', 'completed', NOW())",
    )
    .bind(completed_id)
    .bind(user_id)
    .bind(character_id)
    .bind(novel_id)
    .bind(vec![2_u8; 32])
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO chat_turns (\
             id, user_id, character_id, novel_id, request_fingerprint, chapter_context, \
             reader_identity_type, deviation_mode, status, failure_code) \
         VALUES ($1, $2, $3, $4, $5, 1, 'self', 'canon', 'failed', 'legacy_failure')",
    )
    .bind(failed_id)
    .bind(user_id)
    .bind(character_id)
    .bind(novel_id)
    .bind(vec![3_u8; 32])
    .execute(&pool)
    .await
    .unwrap();

    sqlx::raw_sql(CHAT_WORLD_REVISION_MIGRATION)
        .execute(&pool)
        .await
        .unwrap();

    type MigratedChatTurnRow = (uuid::Uuid, String, Option<String>, Option<Vec<u8>>);
    let migrated: Vec<MigratedChatTurnRow> = sqlx::query_as(
        "SELECT id, status, failure_code, world_revision \
         FROM chat_turns WHERE id = ANY($1) ORDER BY id",
    )
    .bind(vec![in_progress_id, completed_id, failed_id])
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(migrated.len(), 3);
    assert!(migrated.iter().all(|row| row.3.is_none()));
    assert!(migrated.iter().any(|row| {
        row.0 == in_progress_id
            && row.1 == "failed"
            && row.2.as_deref() == Some("causal_revision_unavailable")
    }));
    assert!(migrated
        .iter()
        .any(|row| row.0 == completed_id && row.1 == "completed" && row.2.is_none()));
    assert!(migrated.iter().any(|row| {
        row.0 == failed_id && row.1 == "failed" && row.2.as_deref() == Some("legacy_failure")
    }));

    let constraints: Vec<(String, String)> = sqlx::query_as(
        "SELECT conname, pg_catalog.pg_get_constraintdef(oid, FALSE) \
         FROM pg_catalog.pg_constraint \
         WHERE conrelid = 'public.chat_turns'::pg_catalog.regclass \
           AND conname IN (\
               'chat_turns_world_revision_check', \
               'chat_turns_world_revision_state_check'\
           ) \
           AND contype::pg_catalog.text = 'c' \
           AND convalidated \
         ORDER BY conname",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        constraints,
        vec![
            (
                "chat_turns_world_revision_check".into(),
                "CHECK (((world_revision IS NULL) OR (octet_length(world_revision) = 32)))".into(),
            ),
            (
                "chat_turns_world_revision_state_check".into(),
                "CHECK ((((status)::text <> 'in_progress'::text) OR (world_revision IS NOT NULL)))"
                    .into(),
            ),
        ]
    );
    assert!(PgReadinessProbe::new(pool.clone()).is_ready().await);

    let qualified_id = uuid::Uuid::new_v4();
    sqlx::query(
        "INSERT INTO chat_turns (\
             id, user_id, character_id, novel_id, request_fingerprint, world_revision, \
             chapter_context, reader_identity_type, deviation_mode, status, lease_expires_at) \
         VALUES ($1, $2, $3, $4, $5, $6, 1, 'self', 'canon', 'in_progress', NOW())",
    )
    .bind(qualified_id)
    .bind(user_id)
    .bind(character_id)
    .bind(novel_id)
    .bind(vec![9_u8; 32])
    .bind(vec![10_u8; 32])
    .execute(&pool)
    .await
    .unwrap();
    let qualified_before: (String, Vec<u8>, chrono::DateTime<chrono::Utc>) =
        sqlx::query_as("SELECT status, world_revision, updated_at FROM chat_turns WHERE id = $1")
            .bind(qualified_id)
            .fetch_one(&pool)
            .await
            .unwrap();

    let converted_at: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("SELECT updated_at FROM chat_turns WHERE id = $1")
            .bind(in_progress_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    sqlx::raw_sql(CHAT_WORLD_REVISION_MIGRATION)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, chrono::DateTime<chrono::Utc>>(
            "SELECT updated_at FROM chat_turns WHERE id = $1",
        )
        .bind(in_progress_id)
        .fetch_one(&pool)
        .await
        .unwrap(),
        converted_at
    );
    assert_eq!(
        sqlx::query_as::<_, (String, Vec<u8>, chrono::DateTime<chrono::Utc>)>(
            "SELECT status, world_revision, updated_at FROM chat_turns WHERE id = $1",
        )
        .bind(qualified_id)
        .fetch_one(&pool)
        .await
        .unwrap(),
        qualified_before
    );

    let null_in_progress = sqlx::query(
        "INSERT INTO chat_turns (\
             id, user_id, character_id, novel_id, request_fingerprint, chapter_context, \
             reader_identity_type, deviation_mode, status, lease_expires_at) \
         VALUES ($1, $2, $3, $4, $5, 1, 'self', 'canon', 'in_progress', NOW())",
    )
    .bind(uuid::Uuid::new_v4())
    .bind(user_id)
    .bind(character_id)
    .bind(novel_id)
    .bind(vec![4_u8; 32])
    .execute(&pool)
    .await
    .unwrap_err();
    assert!(null_in_progress
        .to_string()
        .contains("chat_turns_world_revision_state_check"));

    let short_revision = sqlx::query(
        "INSERT INTO chat_turns (\
             id, user_id, character_id, novel_id, request_fingerprint, world_revision, \
             chapter_context, reader_identity_type, deviation_mode, status, completed_at) \
         VALUES ($1, $2, $3, $4, $5, $6, 1, 'self', 'canon', 'completed', NOW())",
    )
    .bind(uuid::Uuid::new_v4())
    .bind(user_id)
    .bind(character_id)
    .bind(novel_id)
    .bind(vec![5_u8; 32])
    .bind(vec![5_u8; 31])
    .execute(&pool)
    .await
    .unwrap_err();
    assert!(short_revision
        .to_string()
        .contains("chat_turns_world_revision_check"));

    pool.close().await;
    sqlx::query("DROP DATABASE novelworld_chat_revision_contract WITH (FORCE)")
        .execute(&admin)
        .await
        .unwrap();
}

#[tokio::test]
async fn legacy_world_turn_prose_is_retained_while_old_turns_become_terminal() {
    let admin = connect_test_pool(1).await;
    sqlx::query("DROP DATABASE IF EXISTS novelworld_projection_contract WITH (FORCE)")
        .execute(&admin)
        .await
        .unwrap();
    sqlx::query("CREATE DATABASE novelworld_projection_contract")
        .execute(&admin)
        .await
        .unwrap();

    let options = PgConnectOptions::from_str(&db_url())
        .unwrap()
        .database("novelworld_projection_contract");
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    sqlx::raw_sql(FRESH_SCHEMA).execute(&pool).await.unwrap();
    sqlx::raw_sql(
        "ALTER TABLE public.world_turns \
         DROP COLUMN memory_projection_completed_at, \
         DROP COLUMN memory_projection_status CASCADE; \
         CREATE UNIQUE INDEX idx_world_turns_one_in_progress \
         ON public.world_turns(user_id, novel_id) \
         WHERE status = 'in_progress'",
    )
    .execute(&pool)
    .await
    .unwrap();

    let user_id = uuid::Uuid::new_v4();
    let novel_id = uuid::Uuid::new_v4();
    let character_id = uuid::Uuid::new_v4();
    let non_protagonist_id = uuid::Uuid::new_v4();
    let legacy_turn_id = uuid::Uuid::new_v4();
    let collision_turn_id = uuid::Uuid::new_v4();
    let malformed_turn_id = uuid::Uuid::new_v4();
    let non_protagonist_turn_id = uuid::Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, 'hash')")
        .bind(user_id)
        .bind(format!("projection-{user_id}@test.invalid"))
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO novels (id, user_id, title) VALUES ($1, $2, 'Projection')")
        .bind(novel_id)
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO characters \
             (id, novel_id, name, role, first_appearance_chapter) \
         VALUES ($1, $2, 'Witness', 'protagonist', 1), \
                ($3, $2, 'Bystander', 'supporting', 1)",
    )
    .bind(character_id)
    .bind(novel_id)
    .bind(non_protagonist_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO world_states (user_id, novel_id) VALUES ($1, $2)")
        .bind(user_id)
        .bind(novel_id)
        .execute(&pool)
        .await
        .unwrap();

    let result = serde_json::json!({
        "world_state": {
            "state": {
                "open_world": {
                    "entry_context": {
                        "checkpoint_chapter": 1,
                        "unlocked_through_chapter": 2
                    }
                }
            }
        }
    });
    for (index, turn_id, rendered_narrative) in [
        (
            0_i64,
            legacy_turn_id,
            "\u{3000}\u{00a0}\r\nlegacy projected prose\r\n\u{00a0}\u{3000}",
        ),
        (1_i64, collision_turn_id, "different committed prose"),
        (
            2_i64,
            non_protagonist_turn_id,
            "non protagonist exact prose",
        ),
    ] {
        let transition = serde_json::json!({
            "canonical_checkpoint_chapter": 1,
            "rendered_narrative": rendered_narrative
        });
        sqlx::query(
            "INSERT INTO world_turns ( \
                 id, user_id, novel_id, request_fingerprint, action, \
                 expected_turn_number, status, transition, result, completed_at \
             ) VALUES ($1, $2, $3, $4, '{}'::jsonb, $5, 'completed', $6, $7, NOW())",
        )
        .bind(turn_id)
        .bind(user_id)
        .bind(novel_id)
        .bind(vec![index as u8 + 1; 32])
        .bind(index)
        .bind(transition)
        .bind(result.clone())
        .execute(&pool)
        .await
        .unwrap();
    }
    let malformed_transition = serde_json::json!({
        "rendered_narrative": "malformed legacy prose"
    });
    sqlx::query(
        "INSERT INTO world_turns ( \
             id, user_id, novel_id, request_fingerprint, action, \
             expected_turn_number, status, transition, result, completed_at \
         ) VALUES ($1, $2, $3, $4, '{}'::jsonb, 3, 'completed', $5, '{}'::jsonb, NOW())",
    )
    .bind(malformed_turn_id)
    .bind(user_id)
    .bind(novel_id)
    .bind(vec![4_u8; 32])
    .bind(malformed_transition)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO character_memories ( \
             id, character_id, user_id, novel_id, layer, content, importance, chapter_number \
         ) VALUES \
             ($1, $2, $3, $4, 'permanent', 'legacy projected prose', 7, 1), \
             ($5, $2, $3, $4, 'permanent', 'hostile collision', 7, 1), \
             ($6, $2, $3, $4, 'permanent', 'malformed legacy prose', 7, 1), \
             ($7, $8, $3, $4, 'permanent', 'non protagonist exact prose', 7, 1)",
    )
    .bind(legacy_turn_id)
    .bind(character_id)
    .bind(user_id)
    .bind(novel_id)
    .bind(collision_turn_id)
    .bind(malformed_turn_id)
    .bind(non_protagonist_turn_id)
    .bind(non_protagonist_id)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::raw_sql(WORLD_TURN_MEMORY_PROJECTION_MIGRATION)
        .execute(&pool)
        .await
        .unwrap();

    let rows: (i64, i32, i32, i32) = sqlx::query_as(
        "SELECT \
             (SELECT COUNT(*) FROM character_memories WHERE id = $1), \
             (SELECT chapter_number FROM character_memories WHERE id = $2), \
             (SELECT chapter_number FROM character_memories WHERE id = $3), \
             (SELECT chapter_number FROM character_memories WHERE id = $4)",
    )
    .bind(legacy_turn_id)
    .bind(collision_turn_id)
    .bind(malformed_turn_id)
    .bind(non_protagonist_turn_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    // Migration cannot reconstruct the exact historical protagonist/witness
    // boundary, so it is deliberately lossless. Agent prompt consumers own
    // the fail-closed quarantine of the former producer class.
    assert_eq!(rows, (1, 1, 1, 1));
    let skipped_turns: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM world_turns \
         WHERE id IN ($1, $2, $3, $4) \
           AND memory_projection_status = 'skipped' \
           AND memory_projection_completed_at IS NOT NULL",
    )
    .bind(legacy_turn_id)
    .bind(collision_turn_id)
    .bind(malformed_turn_id)
    .bind(non_protagonist_turn_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(skipped_turns, 4);

    let new_pending_turn_id = uuid::Uuid::new_v4();
    sqlx::query(
        "INSERT INTO world_turns ( \
             id, user_id, novel_id, request_fingerprint, action, \
             expected_turn_number, status, transition, result, completed_at \
         ) VALUES ($1, $2, $3, $4, '{}'::jsonb, 4, 'completed', \
             '{}'::jsonb, '{}'::jsonb, NOW())",
    )
    .bind(new_pending_turn_id)
    .bind(user_id)
    .bind(novel_id)
    .bind(vec![5_u8; 32])
    .execute(&pool)
    .await
    .unwrap();
    sqlx::raw_sql(WORLD_TURN_MEMORY_PROJECTION_MIGRATION)
        .execute(&pool)
        .await
        .unwrap();
    let replay_preserved_pending: bool = sqlx::query_scalar(
        "SELECT memory_projection_status = 'pending' \
             AND memory_projection_completed_at IS NULL \
         FROM world_turns WHERE id = $1",
    )
    .bind(new_pending_turn_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(replay_preserved_pending);

    pool.close().await;
    sqlx::query("DROP DATABASE novelworld_projection_contract WITH (FORCE)")
        .execute(&admin)
        .await
        .unwrap();
}

#[tokio::test]
async fn legacy_schema_upgrade_is_lossless_and_replay_safe() {
    let admin = connect_test_pool(1).await;
    sqlx::query("DROP DATABASE IF EXISTS novelworld_legacy_contract WITH (FORCE)")
        .execute(&admin)
        .await
        .unwrap();
    sqlx::query("CREATE DATABASE novelworld_legacy_contract")
        .execute(&admin)
        .await
        .unwrap();

    let options = PgConnectOptions::from_str(&db_url())
        .unwrap()
        .database("novelworld_legacy_contract");
    let legacy = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();

    sqlx::raw_sql(LEGACY_SCHEMA).execute(&legacy).await.unwrap();
    for _ in 0..2 {
        sqlx::raw_sql(RUNTIME_MIGRATION)
            .execute(&legacy)
            .await
            .unwrap();
        sqlx::raw_sql(PROGRESS_MIGRATION)
            .execute(&legacy)
            .await
            .unwrap();
    }

    sqlx::raw_sql(
        "CREATE FUNCTION decoy.now() RETURNS TIMESTAMPTZ \
         LANGUAGE SQL IMMUTABLE \
         AS $$ SELECT '2001-01-01 00:00:00+00'::TIMESTAMPTZ $$",
    )
    .execute(&legacy)
    .await
    .unwrap();
    sqlx::raw_sql(
        "CREATE DOMAIN decoy.regclass AS oid; \
         CREATE DOMAIN decoy.regnamespace AS oid; \
         CREATE DOMAIN decoy.uuid AS pg_catalog.uuid; \
         CREATE DOMAIN decoy.text AS pg_catalog.text; \
         CREATE TABLE decoy.pg_constraint (ignored INTEGER); \
         CREATE TABLE decoy.pg_index (ignored INTEGER); \
         CREATE TABLE decoy.pg_class (ignored INTEGER); \
         CREATE TABLE decoy.pg_am (ignored INTEGER)",
    )
    .execute(&legacy)
    .await
    .unwrap();

    let mut psql_url = reqwest::Url::parse(&db_url()).unwrap();
    psql_url.set_path("/novelworld_legacy_contract");
    for migration in [
        "0003_chat_turn_contract.sql",
        "0004_narrative_choice_contract.sql",
        "0005_remove_default_seed.sql",
        "0006_runtime_llm_config.sql",
        "0007_chapter_lore_search.sql",
        "0008_llm_thinking_mode.sql",
        "0009_narrative_inline_anchor.sql",
        "0010_player_timeline_chapters.sql",
        "0011_canon_story_models.sql",
        "0012_narrative_transitions.sql",
        "0013_living_world_turns.sql",
        "0014_source_file_storage.sql",
        "0015_durable_import_jobs.sql",
        "0016_erasure_records.sql",
        "0017_canon_extraction_checkpoints.sql",
        "0018_expand_canon_checkpoint_source.sql",
        "0019_share_novels_across_user_shelves.sql",
        "0020_advanced_game_rules.sql",
        "0021_world_turn_memory_projection.sql",
        "0022_chapter_translations.sql",
        "0023_user_llm_config.sql",
        "0024_persona_provenance.sql",
        "0025_chat_world_revision.sql",
        "0026_diagnostic_llm_budget.sql",
        "0027_chat_summary_windows.sql",
        "0028_deepseek_v41_diagnostic_cost.sql",
        "0029_budgeted_embedding.sql",
        "0030_versioned_game_rule_templates.sql",
        "0031_user_world_series.sql",
        "0032_series_match_decisions.sql",
        "0033_deferred_series_rules.sql",
        "0034_pending_series_background.sql",
        "0035_world_series_contributions.sql",
        "0036_world_source_progression.sql",
        "0037_diagnostic_zero_cost_reservation.sql",
        "0038_world_turn_completion_check.sql",
        "0039_required_choice_and_template_values.sql",
        "0040_world_turn_journal_order.sql",
    ] {
        let migration_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../infra/postgres/migrations")
            .join(migration);
        let psql = tokio::process::Command::new("psql")
            .arg("--set=ON_ERROR_STOP=1")
            .arg("--file")
            .arg(migration_path)
            .arg("--dbname")
            .arg(psql_url.as_str())
            .env("PGOPTIONS", "-c search_path=decoy,pg_catalog")
            .output()
            .await
            .expect("psql must be installed for the production migration contract test");
        assert!(
            psql.status.success(),
            "psql migration {migration} failed: {}",
            String::from_utf8_lossy(&psql.stderr)
        );
        if migration == "0019_share_novels_across_user_shelves.sql" {
            let shelves_match_first_adoption: bool = sqlx::query_scalar(
                "SELECT NOT EXISTS ( \
                     (SELECT novel.user_id, novel.id, novel.created_at \
                      FROM public.novels AS novel \
                      JOIN public.users AS uploader ON uploader.id = novel.user_id \
                      EXCEPT \
                      SELECT shelf.user_id, shelf.novel_id, shelf.added_at \
                      FROM public.user_novels AS shelf) \
                     UNION ALL \
                     (SELECT shelf.user_id, shelf.novel_id, shelf.added_at \
                      FROM public.user_novels AS shelf \
                      EXCEPT \
                      SELECT novel.user_id, novel.id, novel.created_at \
                      FROM public.novels AS novel \
                      JOIN public.users AS uploader ON uploader.id = novel.user_id) \
                 )",
            )
            .fetch_one(&legacy)
            .await
            .unwrap();
            assert!(shelves_match_first_adoption);
        }
        if migration == "0003_chat_turn_contract.sql" {
            sqlx::query(
                "INSERT INTO public.chat_turns (\
                     id, user_id, character_id, novel_id, request_fingerprint, \
                     chapter_context, reader_identity_type, deviation_mode, status, failure_code) \
                 VALUES ('00000000-0000-0000-0000-000000000024', \
                         '00000000-0000-0000-0000-000000000001', \
                         '00000000-0000-0000-0000-000000000003', \
                         '00000000-0000-0000-0000-000000000002', $1, 7, \
                         'self', 'canon', 'failed', 'legacy_unproven')",
            )
            .bind(vec![24_u8; 32])
            .execute(&legacy)
            .await
            .unwrap();
        }
    }

    let mut non_default_path = legacy.acquire().await.unwrap();
    sqlx::query("SET search_path TO decoy, pg_catalog")
        .execute(&mut *non_default_path)
        .await
        .unwrap();
    for _ in 0..2 {
        sqlx::raw_sql(PROGRESS_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(CHAT_TURN_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(NARRATIVE_CHOICE_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(SEED_REMOVAL_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(RUNTIME_LLM_CONFIG_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(CHAPTER_LORE_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(LLM_THINKING_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(NARRATIVE_ANCHOR_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(PLAYER_TIMELINE_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(CANON_STORY_MODEL_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(NARRATIVE_TRANSITION_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(LIVING_WORLD_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(SOURCE_FILE_STORAGE_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(DURABLE_IMPORT_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(ERASURE_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(CANON_CHECKPOINT_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(CANON_CHECKPOINT_EXPANSION_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(SHARED_NOVEL_SHELVES_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(ADVANCED_GAME_RULES_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(WORLD_TURN_MEMORY_PROJECTION_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(CHAPTER_TRANSLATIONS_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(USER_LLM_CONFIG_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(PERSONA_PROVENANCE_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(CHAT_WORLD_REVISION_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(DIAGNOSTIC_LLM_BUDGET_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(CHAT_SUMMARY_WINDOWS_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(DEEPSEEK_V41_DIAGNOSTIC_COST_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(BUDGETED_EMBEDDING_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(DIAGNOSTIC_ZERO_COST_RESERVATION_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
        sqlx::raw_sql(WORLD_TURN_COMPLETION_MIGRATION)
            .execute(&mut *non_default_path)
            .await
            .unwrap();
    }
    sqlx::query("RESET search_path")
        .execute(&mut *non_default_path)
        .await
        .unwrap();
    drop(non_default_path);

    let legacy_memory: (
        uuid::Uuid,
        uuid::Uuid,
        String,
        i16,
        Option<i32>,
        Option<i32>,
    ) = sqlx::query_as(
        "SELECT id, novel_id, content, importance, chapter_number, \
                persona_source_chapter_high_water \
         FROM public.character_memories WHERE content = 'legacy memory'",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert_eq!(
        legacy_memory,
        (
            uuid::Uuid::parse_str("00000000-0000-0000-0000-000000000004").unwrap(),
            uuid::Uuid::parse_str("00000000-0000-0000-0000-000000000002").unwrap(),
            "legacy memory".into(),
            5,
            None,
            None,
        )
    );

    let chapter_context: Option<i32> = sqlx::query_scalar(
        "SELECT chapter_context FROM public.chat_messages WHERE content = 'legacy chat'",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert_eq!(chapter_context, Some(7));

    let legacy_chapter_content: String = sqlx::query_scalar(
        "SELECT content FROM public.chapters \
         WHERE id = '00000000-0000-0000-0000-000000000012'",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert!(legacy_chapter_content.is_empty());

    let chapter_content_nullable: String = sqlx::query_scalar(
        "SELECT is_nullable FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'chapters' \
         AND column_name = 'content'",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert_eq!(chapter_content_nullable, "NO");

    let legacy_turn_id: Option<uuid::Uuid> = sqlx::query_scalar(
        "SELECT turn_id FROM public.chat_messages WHERE content = 'legacy chat'",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert!(legacy_turn_id.is_none());

    let turn_contract: (i64, Option<i32>) = sqlx::query_as(
        "SELECT COUNT(*), MAX(persona_source_chapter_high_water) \
         FROM public.chat_turns",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert_eq!(turn_contract, (1, None));

    let legacy_column_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'chat_messages' \
         AND column_name = 'chapter_num'",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert_eq!(legacy_column_count, 0);

    let target_constraint_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM pg_constraint \
         WHERE (conname = 'character_memories_novel_id_fkey' \
                AND conrelid = 'public.character_memories'::regclass) \
            OR (conname = 'reading_progress_current_chapter_check' \
                AND conrelid = 'public.reading_progress'::regclass) \
            OR (conname = 'reading_progress_identity_fields_check' \
                AND conrelid = 'public.reading_progress'::regclass)",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert_eq!(target_constraint_count, 3);

    let player_timeline_contract: bool = sqlx::query_scalar(
        "SELECT to_regclass('public.player_chapters') IS NOT NULL \
         AND to_regclass('public.idx_narrative_nodes_canonical_chapter') IS NOT NULL \
         AND to_regclass('public.idx_narrative_nodes_player_chapter') IS NOT NULL",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert!(player_timeline_contract);

    let progress: (i32, String, Option<String>, Option<uuid::Uuid>) = sqlx::query_as(
        "SELECT current_chapter, reader_identity_type::text, reader_identity, reader_character_id \
         FROM public.reading_progress \
         WHERE id = '00000000-0000-0000-0000-000000000008'",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert_eq!(
        progress,
        (
            7,
            "character".into(),
            Some("Legacy Future Character".into()),
            Some(uuid::Uuid::parse_str("00000000-0000-0000-0000-000000000003").unwrap()),
        )
    );

    let repaired_hole: (i32, String, Option<String>, Option<uuid::Uuid>) = sqlx::query_as(
        "SELECT current_chapter, reader_identity_type::text, reader_identity, reader_character_id \
         FROM public.reading_progress \
         WHERE id = '00000000-0000-0000-0000-000000000011'",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert_eq!(
        repaired_hole,
        (1, "self".into(), Some("Reader".into()), None)
    );

    let character_name: String = sqlx::query_scalar("SELECT name FROM public.characters LIMIT 1")
        .fetch_one(&legacy)
        .await
        .unwrap();
    assert_eq!(character_name, "Legacy Future Character");

    let memory_nullable: String = sqlx::query_scalar(
        "SELECT is_nullable FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'character_memories' \
         AND column_name = 'novel_id'",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert_eq!(memory_nullable, "NO");

    let row_counts: (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT \
            (SELECT COUNT(*) FROM public.character_memories), \
            (SELECT COUNT(*) FROM public.chat_messages), \
            (SELECT COUNT(*) FROM public.narrative_nodes), \
            (SELECT COUNT(*) FROM public.user_choices), \
            (SELECT COUNT(*) FROM public.world_states)",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert_eq!(row_counts, (1, 1, 1, 1, 1));

    let import_jobs: Vec<(String, String, i64, Option<String>)> = sqlx::query_as(
        "SELECT stage, status, attempt, failure_code \
         FROM public.novel_import_jobs ORDER BY novel_id",
    )
    .fetch_all(&legacy)
    .await
    .unwrap();
    // Both fixture novels carry gapped chapter numbers with unrecoverable blank
    // content, so neither may be resumed from its persisted chapters.
    assert_eq!(
        import_jobs,
        vec![
            (
                "source".into(),
                "failed".into(),
                0,
                Some("legacy_chapters_invalid".into()),
            ),
            (
                "source".into(),
                "failed".into(),
                0,
                Some("legacy_chapters_invalid".into()),
            ),
        ]
    );
    let unusable_novels: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM public.novels \
         WHERE id IN ( \
             '00000000-0000-0000-0000-000000000002', \
             '00000000-0000-0000-0000-000000000010' \
         ) \
           AND status::text = 'error' \
           AND parse_error = \
               'Imported chapters are unusable after upgrade; re-upload the source'",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert_eq!(unusable_novels, 2);

    // Compose replays every migration on each deployment; the converted
    // failures must not be rewritten and reordered every time.
    let stamped: Vec<(uuid::Uuid, chrono::DateTime<chrono::Utc>)> =
        sqlx::query_as("SELECT id, updated_at FROM public.novels ORDER BY id")
            .fetch_all(&legacy)
            .await
            .unwrap();
    sqlx::raw_sql(DURABLE_IMPORT_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap();
    let uploader_ownership_fk_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS ( \
             SELECT 1 FROM pg_catalog.pg_constraint AS ownership \
             WHERE ownership.contype = 'f' \
               AND ownership.conrelid = 'public.novels'::pg_catalog.regclass \
               AND ownership.confrelid = 'public.users'::pg_catalog.regclass \
               AND ownership.conkey = ARRAY[( \
                   SELECT attribute.attnum \
                   FROM pg_catalog.pg_attribute AS attribute \
                   WHERE attribute.attrelid = ownership.conrelid \
                     AND attribute.attname = 'user_id' \
               )] \
         )",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert!(!uploader_ownership_fk_exists);
    assert_eq!(
        sqlx::query_as::<_, (uuid::Uuid, chrono::DateTime<chrono::Utc>)>(
            "SELECT id, updated_at FROM public.novels ORDER BY id",
        )
        .fetch_all(&legacy)
        .await
        .unwrap(),
        stamped
    );

    let chat_turn_contract_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM pg_constraint \
         WHERE (conname = 'chat_turns_state_check' \
                AND conrelid = 'public.chat_turns'::regclass) \
            OR (conname = 'chat_turns_identity_fields_check' \
                AND conrelid = 'public.chat_turns'::regclass) \
            OR (conname = 'chat_turns_request_fingerprint_check' \
                AND conrelid = 'public.chat_turns'::regclass) \
            OR (conname = 'chat_messages_turn_id_fkey' \
                AND conrelid = 'public.chat_messages'::regclass)",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert_eq!(chat_turn_contract_count, 4);

    let turn_index_is_valid: bool = sqlx::query_scalar(
        "SELECT EXISTS ( \
             SELECT 1 FROM pg_index AS index_definition \
             JOIN pg_class AS index_relation \
               ON index_relation.oid = index_definition.indexrelid \
             WHERE index_relation.relnamespace = 'public'::regnamespace \
               AND index_relation.relname = 'idx_chat_messages_turn_role_unique' \
               AND index_definition.indrelid = 'public.chat_messages'::regclass \
               AND index_definition.indisunique \
               AND pg_get_indexdef(index_definition.indexrelid, 1, true) = 'turn_id' \
               AND pg_get_indexdef(index_definition.indexrelid, 2, true) = 'role' \
               AND pg_get_expr(index_definition.indpred, index_definition.indrelid) = \
                   '(turn_id IS NOT NULL)' \
         )",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert!(turn_index_is_valid);

    let one_in_progress_index_is_valid: bool = sqlx::query_scalar(
        "SELECT EXISTS ( \
             SELECT 1 FROM pg_index AS index_definition \
             JOIN pg_class AS index_relation \
               ON index_relation.oid = index_definition.indexrelid \
             WHERE index_relation.relnamespace = 'public'::regnamespace \
               AND index_relation.relname = 'idx_chat_turns_one_in_progress' \
               AND index_definition.indrelid = 'public.chat_turns'::regclass \
               AND index_definition.indisunique \
               AND pg_get_indexdef(index_definition.indexrelid, 1, true) = 'user_id' \
               AND pg_get_indexdef(index_definition.indexrelid, 2, true) = 'character_id' \
               AND pg_get_indexdef(index_definition.indexrelid, 3, true) = 'novel_id' \
               AND pg_get_expr(index_definition.indpred, index_definition.indrelid) = \
                   '((status)::text = ''in_progress''::text)' \
         )",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert!(one_in_progress_index_is_valid);

    sqlx::query("ALTER TABLE public.chat_turns ALTER COLUMN attempt DROP NOT NULL")
        .execute(&legacy)
        .await
        .unwrap();
    let turn_column_error = sqlx::raw_sql(CHAT_TURN_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap_err();
    assert!(turn_column_error
        .to_string()
        .contains("chat turns columns have an unexpected definition"));
    sqlx::query("ALTER TABLE public.chat_turns ALTER COLUMN attempt SET NOT NULL")
        .execute(&legacy)
        .await
        .unwrap();
    sqlx::raw_sql(CHAT_TURN_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap();

    sqlx::query(
        "ALTER TABLE public.chat_messages \
         ALTER COLUMN turn_id SET DEFAULT \
             '00000000-0000-0000-0000-000000000099'::uuid",
    )
    .execute(&legacy)
    .await
    .unwrap();
    let message_turn_column_error = sqlx::raw_sql(CHAT_TURN_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap_err();
    assert!(message_turn_column_error
        .to_string()
        .contains("chat messages turn column has an unexpected definition"));
    sqlx::query("ALTER TABLE public.chat_messages ALTER COLUMN turn_id DROP DEFAULT")
        .execute(&legacy)
        .await
        .unwrap();
    sqlx::raw_sql(CHAT_TURN_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap();

    sqlx::raw_sql(
        "ALTER TABLE public.chat_messages \
         DROP CONSTRAINT chat_messages_turn_id_fkey; \
         ALTER TABLE public.chat_turns \
         DROP CONSTRAINT chat_turns_pkey, \
         ADD CONSTRAINT chat_turns_pkey PRIMARY KEY (user_id)",
    )
    .execute(&legacy)
    .await
    .unwrap();
    let turn_primary_key_error = sqlx::raw_sql(CHAT_TURN_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap_err();
    assert!(turn_primary_key_error
        .to_string()
        .contains("chat turns primary key has an unexpected definition"));
    sqlx::query("ALTER TABLE public.chat_turns DROP CONSTRAINT chat_turns_pkey")
        .execute(&legacy)
        .await
        .unwrap();
    sqlx::raw_sql(CHAT_TURN_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap();

    sqlx::query(
        "ALTER TABLE public.chat_turns \
         DROP CONSTRAINT chat_turns_state_check, \
         ADD CONSTRAINT chat_turns_state_check CHECK (TRUE)",
    )
    .execute(&legacy)
    .await
    .unwrap();
    let state_constraint_error = sqlx::raw_sql(CHAT_TURN_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap_err();
    assert!(state_constraint_error
        .to_string()
        .contains("chat turns state constraint has an unexpected definition"));
    sqlx::query("ALTER TABLE public.chat_turns DROP CONSTRAINT chat_turns_state_check")
        .execute(&legacy)
        .await
        .unwrap();
    sqlx::raw_sql(CHAT_TURN_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap();

    sqlx::query(
        "ALTER TABLE public.chat_turns \
         DROP CONSTRAINT chat_turns_request_fingerprint_check, \
         ADD CONSTRAINT chat_turns_request_fingerprint_check \
             CHECK (octet_length(request_fingerprint) > 0)",
    )
    .execute(&legacy)
    .await
    .unwrap();
    let fingerprint_constraint_error = sqlx::raw_sql(CHAT_TURN_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap_err();
    assert!(fingerprint_constraint_error
        .to_string()
        .contains("request fingerprint constraint has an unexpected definition"));
    sqlx::query(
        "ALTER TABLE public.chat_turns \
         DROP CONSTRAINT chat_turns_request_fingerprint_check",
    )
    .execute(&legacy)
    .await
    .unwrap();
    sqlx::raw_sql(CHAT_TURN_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap();

    sqlx::query(
        "ALTER TABLE public.chat_messages \
         DROP CONSTRAINT chat_messages_turn_id_fkey, \
         ADD CONSTRAINT chat_messages_turn_id_fkey \
             FOREIGN KEY (turn_id) REFERENCES public.chat_turns(id)",
    )
    .execute(&legacy)
    .await
    .unwrap();
    let turn_foreign_key_error = sqlx::raw_sql(CHAT_TURN_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap_err();
    assert!(turn_foreign_key_error
        .to_string()
        .contains("chat messages turn foreign key has an unexpected definition"));
    sqlx::query(
        "ALTER TABLE public.chat_messages \
         DROP CONSTRAINT chat_messages_turn_id_fkey",
    )
    .execute(&legacy)
    .await
    .unwrap();
    sqlx::raw_sql(CHAT_TURN_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap();

    sqlx::query("DROP INDEX public.idx_chat_messages_turn_role_unique")
        .execute(&legacy)
        .await
        .unwrap();
    sqlx::query(
        "CREATE UNIQUE INDEX idx_chat_messages_turn_role_unique \
         ON public.chat_messages(role, turn_id) WHERE turn_id IS NOT NULL",
    )
    .execute(&legacy)
    .await
    .unwrap();
    let turn_index_error = sqlx::raw_sql(CHAT_TURN_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap_err();
    assert!(turn_index_error
        .to_string()
        .contains("chat messages turn/role index has an unexpected definition"));
    sqlx::query("DROP INDEX public.idx_chat_messages_turn_role_unique")
        .execute(&legacy)
        .await
        .unwrap();
    sqlx::raw_sql(CHAT_TURN_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap();

    sqlx::query("DROP INDEX public.idx_chat_turns_one_in_progress")
        .execute(&legacy)
        .await
        .unwrap();
    sqlx::query(
        "CREATE UNIQUE INDEX idx_chat_turns_one_in_progress \
         ON public.chat_turns(character_id, user_id, novel_id) \
         WHERE status = 'in_progress'",
    )
    .execute(&legacy)
    .await
    .unwrap();
    let one_in_progress_index_error = sqlx::raw_sql(CHAT_TURN_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap_err();
    assert!(one_in_progress_index_error
        .to_string()
        .contains("chat turns one-in-progress index has an unexpected definition"));
    sqlx::query("DROP INDEX public.idx_chat_turns_one_in_progress")
        .execute(&legacy)
        .await
        .unwrap();
    sqlx::raw_sql(CHAT_TURN_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap();

    sqlx::query("DROP INDEX public.idx_chat_turns_one_in_progress")
        .execute(&legacy)
        .await
        .unwrap();
    sqlx::raw_sql(
        "INSERT INTO public.chat_turns ( \
             id, user_id, character_id, novel_id, request_fingerprint, \
             world_revision, chapter_context, reader_identity_type, deviation_mode, status, \
             lease_expires_at \
         ) VALUES \
             ( \
                 '00000000-0000-0000-0000-000000000020', \
                 '00000000-0000-0000-0000-000000000001', \
                  '00000000-0000-0000-0000-000000000003', \
                  '00000000-0000-0000-0000-000000000002', \
                  decode(repeat('01', 32), 'hex'), decode(repeat('11', 32), 'hex'), \
                  7, 'self', 'canon', \
                  'in_progress', NOW() + INTERVAL '5 minutes' \
              ), \
             ( \
                 '00000000-0000-0000-0000-000000000021', \
                 '00000000-0000-0000-0000-000000000001', \
                  '00000000-0000-0000-0000-000000000003', \
                  '00000000-0000-0000-0000-000000000002', \
                  decode(repeat('02', 32), 'hex'), decode(repeat('12', 32), 'hex'), \
                  7, 'self', 'canon', \
                  'in_progress', NOW() + INTERVAL '5 minutes' \
              )",
    )
    .execute(&legacy)
    .await
    .unwrap();
    let duplicate_active_turn_error = sqlx::raw_sql(CHAT_TURN_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap_err();
    assert!(duplicate_active_turn_error
        .to_string()
        .contains("cannot enforce one in-progress chat turn"));
    sqlx::query(
        "DELETE FROM public.chat_turns \
         WHERE id IN ( \
             '00000000-0000-0000-0000-000000000020', \
             '00000000-0000-0000-0000-000000000021' \
         )",
    )
    .execute(&legacy)
    .await
    .unwrap();
    sqlx::raw_sql(CHAT_TURN_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap();

    sqlx::query(
        "ALTER TABLE public.reading_progress \
         DROP CONSTRAINT reading_progress_current_chapter_check, \
         ADD CONSTRAINT reading_progress_current_chapter_check CHECK (current_chapter >= 0)",
    )
    .execute(&legacy)
    .await
    .unwrap();
    let progress_before_bad_constraint = reading_progress_json_hash(&legacy).await;
    let characters_before_bad_constraint = character_json_hash(&legacy).await;
    assert_progress_migration_fails_and_rolls_back(
        &legacy,
        "chapter constraint has an unexpected definition",
    )
    .await;
    assert_eq!(
        reading_progress_json_hash(&legacy).await,
        progress_before_bad_constraint
    );
    assert_eq!(
        character_json_hash(&legacy).await,
        characters_before_bad_constraint
    );
    sqlx::query(
        "ALTER TABLE public.reading_progress \
         DROP CONSTRAINT reading_progress_current_chapter_check",
    )
    .execute(&legacy)
    .await
    .unwrap();
    sqlx::raw_sql(PROGRESS_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap();

    sqlx::query(
        "ALTER TABLE public.reading_progress \
         DROP CONSTRAINT reading_progress_current_chapter_check, \
         ADD CONSTRAINT reading_progress_current_chapter_check \
             CHECK (current_chapter >= 1) NOT VALID",
    )
    .execute(&legacy)
    .await
    .unwrap();
    sqlx::raw_sql(
        "INSERT INTO public.characters (id, novel_id, name, first_appearance_chapter) VALUES \
         ('00000000-0000-0000-0000-000000000022', \
          '00000000-0000-0000-0000-000000000002', E'\\tRollback marker\\t', 1); \
         UPDATE public.reading_progress \
         SET reader_identity = E'\\tProgress marker\\t', \
             reader_identity_type = 'self', reader_character_id = NULL \
         WHERE novel_id = '00000000-0000-0000-0000-000000000002'",
    )
    .execute(&legacy)
    .await
    .unwrap();
    let progress_before_not_valid = reading_progress_json_hash(&legacy).await;
    let characters_before_not_valid = character_json_hash(&legacy).await;
    assert_progress_migration_fails_and_rolls_back(&legacy, "chapter constraint").await;
    assert_eq!(
        reading_progress_json_hash(&legacy).await,
        progress_before_not_valid
    );
    assert_eq!(
        character_json_hash(&legacy).await,
        characters_before_not_valid
    );
    let constraint_validated: bool = sqlx::query_scalar(
        "SELECT convalidated FROM pg_catalog.pg_constraint \
         WHERE conname = 'reading_progress_current_chapter_check' \
           AND conrelid = 'public.reading_progress'::pg_catalog.regclass",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert!(!constraint_validated);
    sqlx::query(
        "ALTER TABLE public.reading_progress \
         DROP CONSTRAINT reading_progress_current_chapter_check",
    )
    .execute(&legacy)
    .await
    .unwrap();
    sqlx::raw_sql(PROGRESS_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap();

    sqlx::raw_sql(
        "INSERT INTO public.users (id, email, password_hash) VALUES \
             ('00000000-0000-0000-0000-000000000016', \
              'legacy-repair@test.invalid', 'legacy-test-hash'); \
         INSERT INTO public.novels (id, user_id, title, total_chapters, status) VALUES \
             ('00000000-0000-0000-0000-000000000017', \
              '00000000-0000-0000-0000-000000000016', 'Ready repair', 3, 'ready'); \
         INSERT INTO public.characters (id, novel_id, name, first_appearance_chapter) VALUES \
             ('00000000-0000-0000-0000-000000000018', \
              '00000000-0000-0000-0000-000000000017', E'\\tReady repair\\t', 1); \
         INSERT INTO public.reading_progress \
             (id, user_id, novel_id, current_chapter, reader_identity_type) VALUES \
             ('00000000-0000-0000-0000-000000000019', \
              '00000000-0000-0000-0000-000000000016', \
              '00000000-0000-0000-0000-000000000017', 1, 'self')",
    )
    .execute(&legacy)
    .await
    .unwrap();
    let progress_before_no_chapters = reading_progress_json_hash(&legacy).await;
    let characters_before_no_chapters = character_json_hash(&legacy).await;
    assert_progress_migration_fails_and_rolls_back(&legacy, "novel has no readable chapter").await;
    assert_eq!(
        reading_progress_json_hash(&legacy).await,
        progress_before_no_chapters
    );
    assert_eq!(
        character_json_hash(&legacy).await,
        characters_before_no_chapters
    );
    let unchanged_name: String = sqlx::query_scalar(
        "SELECT name FROM public.characters \
         WHERE id = '00000000-0000-0000-0000-000000000018'",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert_eq!(unchanged_name, "\tReady repair\t");

    sqlx::query(
        "INSERT INTO public.chapters (id, novel_id, chapter_number, content) VALUES \
         ('00000000-0000-0000-0000-000000000020', \
          '00000000-0000-0000-0000-000000000017', 1, 'Readable chapter')",
    )
    .execute(&legacy)
    .await
    .unwrap();
    for _ in 0..2 {
        sqlx::raw_sql(PROGRESS_MIGRATION)
            .execute(&legacy)
            .await
            .unwrap();
    }
    let repaired_name: String = sqlx::query_scalar(
        "SELECT name FROM public.characters \
         WHERE id = '00000000-0000-0000-0000-000000000018'",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert_eq!(repaired_name, "Ready repair");

    sqlx::query(
        "ALTER TABLE public.reading_progress \
         DROP CONSTRAINT reading_progress_identity_fields_check, \
         ADD CONSTRAINT reading_progress_identity_fields_check CHECK (TRUE)",
    )
    .execute(&legacy)
    .await
    .unwrap();
    let progress_before_identity_constraint = reading_progress_json_hash(&legacy).await;
    let characters_before_identity_constraint = character_json_hash(&legacy).await;
    assert_progress_migration_fails_and_rolls_back(
        &legacy,
        "identity constraint has an unexpected definition",
    )
    .await;
    assert_eq!(
        reading_progress_json_hash(&legacy).await,
        progress_before_identity_constraint
    );
    assert_eq!(
        character_json_hash(&legacy).await,
        characters_before_identity_constraint
    );
    sqlx::query(
        "ALTER TABLE public.reading_progress \
         DROP CONSTRAINT reading_progress_identity_fields_check",
    )
    .execute(&legacy)
    .await
    .unwrap();
    sqlx::raw_sql(PROGRESS_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap();

    sqlx::query("DROP INDEX public.idx_narrative_nodes_canonical_chapter")
        .execute(&legacy)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO public.narrative_nodes (id, novel_id, chapter_number) \
         VALUES ('00000000-0000-0000-0000-000000000007', \
                 '00000000-0000-0000-0000-000000000002', 7)",
    )
    .execute(&legacy)
    .await
    .unwrap();
    sqlx::raw_sql(RUNTIME_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap();
    let duplicate_error = sqlx::raw_sql(PLAYER_TIMELINE_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap_err();
    assert_eq!(
        duplicate_error
            .as_database_error()
            .and_then(|error| error.code())
            .map(|code| code.into_owned()),
        Some("23505".into())
    );
    sqlx::query(
        "DELETE FROM public.narrative_nodes \
         WHERE id = '00000000-0000-0000-0000-000000000007'",
    )
    .execute(&legacy)
    .await
    .unwrap();
    sqlx::raw_sql(PLAYER_TIMELINE_MIGRATION)
        .execute(&legacy)
        .await
        .unwrap();

    // Account deletion removes private state and shelves, while canonical
    // novels and their durable derived data survive with uploader attribution.
    let account_count_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM public.users")
        .fetch_one(&legacy)
        .await
        .unwrap();
    let canonical_before: (i64, i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM public.novels), \
                (SELECT COUNT(*) FROM public.chapters), \
                (SELECT COUNT(*) FROM public.characters), \
                (SELECT COUNT(*) FROM public.novel_import_jobs), \
                (SELECT COUNT(*) FROM public.canon_story_models), \
                (SELECT COUNT(*) FROM public.narrative_nodes WHERE user_id IS NULL)",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    let erasures_before: (i64, i64) = sqlx::query_as(
        "SELECT \
            (SELECT COUNT(*) FROM public.erasure_records WHERE subject_type = 'user'), \
            (SELECT COUNT(*) FROM public.erasure_records WHERE subject_type = 'novel')",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    sqlx::query("DELETE FROM public.users")
        .execute(&legacy)
        .await
        .unwrap();
    let canonical_after: (i64, i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM public.novels), \
                (SELECT COUNT(*) FROM public.chapters), \
                (SELECT COUNT(*) FROM public.characters), \
                (SELECT COUNT(*) FROM public.novel_import_jobs), \
                (SELECT COUNT(*) FROM public.canon_story_models), \
                (SELECT COUNT(*) FROM public.narrative_nodes WHERE user_id IS NULL)",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert_eq!(canonical_after, canonical_before);
    let remaining_private: (i64, i64, i64, i64, i64, i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM public.users), \
                (SELECT COUNT(*) FROM public.user_novels), \
                (SELECT COUNT(*) FROM public.reading_progress), \
                (SELECT COUNT(*) FROM public.chat_messages), \
                (SELECT COUNT(*) FROM public.character_memories), \
                (SELECT COUNT(*) FROM public.user_choices), \
                (SELECT COUNT(*) FROM public.world_states), \
                (SELECT COUNT(*) FROM public.player_chapters), \
                (SELECT COUNT(*) FROM public.world_turns), \
                (SELECT COUNT(*) FROM public.narrative_nodes WHERE user_id IS NOT NULL)",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert_eq!(remaining_private, (0, 0, 0, 0, 0, 0, 0, 0, 0, 0));
    let orphaned_attributions: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM public.novels AS novel \
         LEFT JOIN public.users AS uploader ON uploader.id = novel.user_id \
         WHERE uploader.id IS NULL",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert_eq!(orphaned_attributions, canonical_after.0);
    let erasures_after: (i64, i64) = sqlx::query_as(
        "SELECT \
            (SELECT COUNT(*) FROM public.erasure_records WHERE subject_type = 'user'), \
            (SELECT COUNT(*) FROM public.erasure_records WHERE subject_type = 'novel')",
    )
    .fetch_one(&legacy)
    .await
    .unwrap();
    assert_eq!(
        erasures_after,
        (erasures_before.0 + account_count_before, erasures_before.1)
    );

    legacy.close().await;
    sqlx::query("DROP DATABASE novelworld_legacy_contract WITH (FORCE)")
        .execute(&admin)
        .await
        .unwrap();
}

#[tokio::test]
async fn world_source_progression_migration_replays_without_rewriting_origin_or_legacy_turns() {
    let admin = connect_test_pool(1).await;
    let database = "novelworld_source_progression_migration";
    sqlx::query("CREATE DATABASE novelworld_source_progression_migration")
        .execute(&admin)
        .await
        .unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(
            PgConnectOptions::from_str(&db_url())
                .unwrap()
                .database(database),
        )
        .await
        .unwrap();
    sqlx::raw_sql(FRESH_SCHEMA).execute(&pool).await.unwrap();
    sqlx::raw_sql("DROP TABLE public.world_source_operations; ALTER TABLE public.world_turns DROP COLUMN expected_source_chapter;")
        .execute(&pool).await.unwrap();
    let user = uuid::Uuid::new_v4();
    let novel = uuid::Uuid::new_v4();
    let turn = uuid::Uuid::new_v4();
    sqlx::query("INSERT INTO users(id,email,password_hash) VALUES($1,$2,'synthetic')")
        .bind(user)
        .bind(format!("source-{user}@test.invalid"))
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO novels(id,user_id,title,status) VALUES($1,$2,'Source migration','ready')",
    )
    .bind(novel)
    .bind(user)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO world_states(id,user_id,novel_id,state) VALUES($1,$2,$3,$4)")
        .bind(uuid::Uuid::new_v4())
        .bind(user)
        .bind(novel)
        .bind(serde_json::json!({
            "open_world":{"schema_version":1,"entry_context":{"checkpoint_chapter":1,
                "unlocked_through_chapter":1},"turn_number":19},"fixture":"legacy-preserved"}))
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO world_turns(id,user_id,novel_id,request_fingerprint,action,expected_turn_number,status,lease_expires_at) \
                VALUES($1,$2,$3,$4,'{}',19,'in_progress',NOW()+INTERVAL '2 minutes')")
        .bind(turn).bind(user).bind(novel).bind(vec![7u8;32]).execute(&pool).await.unwrap();
    let state_before: String = sqlx::query_scalar(
        "SELECT md5(to_jsonb(w)::text) FROM world_states w WHERE user_id=$1 AND novel_id=$2",
    )
    .bind(user)
    .bind(novel)
    .fetch_one(&pool)
    .await
    .unwrap();
    let turn_before: String = sqlx::query_scalar(
        "SELECT md5((to_jsonb(t)-'expected_source_chapter')::text) FROM world_turns t WHERE id=$1",
    )
    .bind(turn)
    .fetch_one(&pool)
    .await
    .unwrap();
    for _ in 0..2 {
        sqlx::raw_sql(WORLD_SOURCE_PROGRESSION_MIGRATION)
            .execute(&pool)
            .await
            .unwrap();
    }
    let state_after: String = sqlx::query_scalar(
        "SELECT md5(to_jsonb(w)::text) FROM world_states w WHERE user_id=$1 AND novel_id=$2",
    )
    .bind(user)
    .bind(novel)
    .fetch_one(&pool)
    .await
    .unwrap();
    let turn_after: String = sqlx::query_scalar(
        "SELECT md5((to_jsonb(t)-'expected_source_chapter')::text) FROM world_turns t WHERE id=$1",
    )
    .bind(turn)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(state_before, state_after);
    assert_eq!(turn_before, turn_after);
    let coordinate: Option<i32> =
        sqlx::query_scalar("SELECT expected_source_chapter FROM world_turns WHERE id=$1")
            .bind(turn)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(coordinate, None);
    sqlx::query("INSERT INTO world_source_operations(id,user_id,novel_id,request_fingerprint,expected_turn_number, \
        previous_source_chapter,source_chapter,source_context) VALUES($1,$2,$3,$4,19,1,2,'{}')")
        .bind(uuid::Uuid::new_v4()).bind(user).bind(novel).bind(vec![8u8;32]).execute(&pool).await.unwrap();
    sqlx::query("DELETE FROM world_states WHERE user_id=$1 AND novel_id=$2")
        .bind(user)
        .bind(novel)
        .execute(&pool)
        .await
        .unwrap();
    let remains: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM world_source_operations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(remains, 0);
    pool.close().await;
    sqlx::query("DROP DATABASE novelworld_source_progression_migration")
        .execute(&admin)
        .await
        .unwrap();
}

mod zero_cost_diagnostic {
    use super::*;
    use std::{collections::BTreeSet, fs, path::Path};
    use user_service::{
        domain::{
            entities::diagnostic_budget::{
                Amount, Attempt, BudgetError, Profile, Registration, Settlement,
            },
            repositories::diagnostic_budget::DiagnosticBudgetRepository,
        },
        infrastructure::{
            diagnostic_budget::profile_sha256_for,
            persistence::pg_diagnostic_budget::PgDiagnosticBudgetRepository,
        },
    };

    const LOCAL_EMBEDDING_PROFILES: [&str; 2] = [
        "four-layer-journey-diagnostic-v3",
        "four-layer-journey-diagnostic-v4",
    ];
    const ZERO_COST_QUOTE: Amount = Amount {
        attempts: 1,
        tokens: 4096,
        cost_micro_cny: 0,
    };

    async fn database(admin: &sqlx::PgPool, name: &str) -> sqlx::PgPool {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DROP DATABASE IF EXISTS {name} WITH (FORCE)"
        )))
        .execute(admin)
        .await
        .unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .execute(admin)
            .await
            .unwrap();
        let options = PgConnectOptions::from_str(&db_url())
            .unwrap()
            .database(name);
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await
            .unwrap();
        sqlx::raw_sql(FRESH_SCHEMA).execute(&pool).await.unwrap();
        pool
    }

    async fn apply(pool: &sqlx::PgPool, migrations: &[&'static str]) {
        for migration in migrations {
            sqlx::raw_sql(*migration).execute(pool).await.unwrap();
        }
    }

    fn registration(profile: &str, limits: Option<Amount>) -> Registration {
        let compiled = Profile::compiled_named(profile).unwrap();
        Registration {
            budget_id: uuid::Uuid::new_v4(),
            contract: compiled.contract,
            profile: compiled.profile.clone(),
            profile_sha256: profile_sha256_for(&compiled.profile),
            limits: limits.unwrap_or(compiled.max_limits),
            expires_at: chrono::DateTime::from_timestamp(
                (chrono::Utc::now() + chrono::Duration::hours(1)).timestamp(),
                0,
            )
            .unwrap(),
        }
    }

    fn attempt(operation: &str, output_limit: u32) -> Attempt {
        Attempt {
            attempt_id: uuid::Uuid::new_v4(),
            operation: operation.into(),
            output_limit,
        }
    }

    fn embedding() -> Attempt {
        attempt("embedding", 0)
    }

    fn embedded(profile: &str, input_tokens: u64) -> Settlement {
        Settlement {
            model: Profile::compiled_named(profile)
                .unwrap()
                .embedding_model
                .unwrap(),
            input_tokens,
            output_tokens: 0,
            cached_input_tokens: None,
        }
    }

    fn amount(attempts: u64, tokens: u64) -> Amount {
        Amount {
            attempts,
            tokens,
            cost_micro_cny: 0,
        }
    }

    async fn reservation_cost_definition(pool: &sqlx::PgPool) -> String {
        sqlx::query_scalar(
            "SELECT pg_catalog.pg_get_constraintdef(oid, false) FROM pg_catalog.pg_constraint \
             WHERE conrelid = 'public.diagnostic_llm_attempts'::pg_catalog.regclass \
               AND conname = 'diagnostic_llm_attempts_reservation_cost_micro_cny_check'",
        )
        .fetch_one(pool)
        .await
        .unwrap()
    }

    async fn ledger_hash(pool: &sqlx::PgPool) -> String {
        sqlx::query_scalar(
            "SELECT md5(pg_catalog.jsonb_build_array( \
                 (SELECT COALESCE(jsonb_agg(to_jsonb(budget) ORDER BY budget.budget_id), '[]'::jsonb) \
                  FROM public.diagnostic_llm_budgets AS budget), \
                 (SELECT COALESCE(jsonb_agg(to_jsonb(receipt) \
                                  ORDER BY receipt.budget_id, receipt.attempt_id), '[]'::jsonb) \
                  FROM public.diagnostic_llm_attempts AS receipt))::text)",
        )
        .fetch_one(pool)
        .await
        .unwrap()
    }

    /// Exercises zero-cost local embedding for v3 and v4. Returns each
    /// registration it charged with the exact charged total it observed.
    async fn assert_zero_cost_contract(pool: &sqlx::PgPool) -> Vec<(Registration, Amount)> {
        let repo = PgDiagnosticBudgetRepository::new(pool.clone());
        let mut ledgers = Vec::new();
        for profile in LOCAL_EMBEDDING_PROFILES {
            assert_eq!(
                Profile::compiled_named(profile)
                    .unwrap()
                    .quote("embedding", 0)
                    .unwrap(),
                ZERO_COST_QUOTE
            );

            // Reservation, duplicate, partial settlement and idempotency.
            let budget = registration(profile, None);
            repo.provision(&budget).await.unwrap();
            let work = embedding();
            let reservation = repo.reserve(&budget, &work).await.unwrap();
            assert_eq!(reservation.amount, ZERO_COST_QUOTE);
            assert_eq!(repo.read(&budget).await.unwrap().charged, ZERO_COST_QUOTE);
            assert_eq!(
                repo.reserve(&budget, &work).await,
                Err(BudgetError::Conflict)
            );
            for _ in 0..2 {
                repo.settle(&budget, work.attempt_id, &embedded(profile, 7))
                    .await
                    .unwrap();
                assert_eq!(repo.read(&budget).await.unwrap().charged, amount(1, 7));
            }
            assert_eq!(
                repo.settle(&budget, work.attempt_id, &embedded(profile, 8))
                    .await,
                Err(BudgetError::Conflict)
            );
            assert_eq!(repo.read(&budget).await.unwrap().charged, amount(1, 7));
            let stored: (i64, bool, Option<i64>) = sqlx::query_as(
                "SELECT reservation_cost_micro_cny, settled, input_tokens \
                 FROM public.diagnostic_llm_attempts WHERE budget_id = $1 AND attempt_id = $2",
            )
            .bind(budget.budget_id)
            .bind(work.attempt_id)
            .fetch_one(pool)
            .await
            .unwrap();
            assert_eq!(stored, (0, true, Some(7)));
            ledgers.push((budget, amount(1, 7)));

            // The attempt allowance binds although tokens remain and cost is zero.
            let budget = registration(profile, Some(amount(2, 4 * 4096)));
            repo.provision(&budget).await.unwrap();
            let first = embedding();
            repo.reserve(&budget, &first).await.unwrap();
            repo.reserve(&budget, &embedding()).await.unwrap();
            assert_eq!(
                repo.reserve(&budget, &embedding()).await,
                Err(BudgetError::Exhausted)
            );
            repo.settle(&budget, first.attempt_id, &embedded(profile, 1))
                .await
                .unwrap();
            assert_eq!(
                repo.reserve(&budget, &embedding()).await,
                Err(BudgetError::Exhausted)
            );
            assert_eq!(
                repo.read(&budget).await.unwrap().charged,
                amount(2, 1 + 4096)
            );
            ledgers.push((budget, amount(2, 1 + 4096)));

            // The token allowance binds although attempts remain. Settlement
            // refunds unused tokens but never the attempt.
            let budget = registration(profile, Some(amount(8, 2 * 4096)));
            repo.provision(&budget).await.unwrap();
            let (first, second, third) = (embedding(), embedding(), embedding());
            repo.reserve(&budget, &first).await.unwrap();
            repo.reserve(&budget, &second).await.unwrap();
            assert_eq!(
                repo.reserve(&budget, &third).await,
                Err(BudgetError::Exhausted)
            );
            for work in [&first, &second] {
                repo.settle(&budget, work.attempt_id, &embedded(profile, 7))
                    .await
                    .unwrap();
            }
            assert_eq!(repo.read(&budget).await.unwrap().charged, amount(2, 14));
            repo.reserve(&budget, &third).await.unwrap();
            assert_eq!(
                repo.reserve(&budget, &embedding()).await,
                Err(BudgetError::Exhausted)
            );
            repo.settle(&budget, third.attempt_id, &embedded(profile, 4096))
                .await
                .unwrap();
            assert_eq!(
                repo.reserve(&budget, &embedding()).await,
                Err(BudgetError::Exhausted)
            );
            assert_eq!(
                repo.read(&budget).await.unwrap().charged,
                amount(3, 14 + 4096)
            );
            ledgers.push((budget, amount(3, 14 + 4096)));
        }

        for cost in [-1_i64, 4_292_609] {
            let error = sqlx::query(
                "INSERT INTO public.diagnostic_llm_attempts \
                 (budget_id, attempt_id, ordinal, operation, output_limit, \
                  reservation_tokens, reservation_cost_micro_cny) \
                 VALUES ($1, $2, 2000, 'embedding', 0, 4096, $3)",
            )
            .bind(ledgers[0].0.budget_id)
            .bind(uuid::Uuid::new_v4())
            .bind(cost)
            .execute(pool)
            .await
            .unwrap_err();
            assert_eq!(
                error
                    .as_database_error()
                    .and_then(|error| error.constraint()),
                Some("diagnostic_llm_attempts_reservation_cost_micro_cny_check"),
                "{error}"
            );
        }
        ledgers
    }

    /// Replays the full chain twice; receipts, totals and seals must survive.
    async fn assert_replay_preserves_ledger(
        pool: &sqlx::PgPool,
        ledgers: &[(Registration, Amount)],
    ) {
        let repo = PgDiagnosticBudgetRepository::new(pool.clone());
        let zero_cost_receipts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM public.diagnostic_llm_attempts \
             WHERE reservation_cost_micro_cny = 0",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        assert!(zero_cost_receipts > 0);
        let before = ledger_hash(pool).await;
        let mut snapshots = Vec::new();
        for (registration, _) in ledgers {
            snapshots.push(repo.read(registration).await.unwrap());
        }
        for _ in 0..2 {
            apply(pool, ALL_MIGRATIONS).await;
        }
        assert_eq!(ledger_hash(pool).await, before);
        for ((registration, charged), snapshot) in ledgers.iter().zip(snapshots) {
            let replayed = repo.read(registration).await.unwrap();
            assert_eq!(replayed.charged, *charged);
            assert_eq!(replayed, snapshot);
        }
    }

    fn compiled_profiles() -> Vec<Profile> {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/llm-budget");
        let mut paths: Vec<_> = fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("diagnostic-v") && name.ends_with(".json"))
            })
            .collect();
        assert!(!paths.is_empty(), "No Diagnostic profile manifests found");
        paths.sort();
        let mut names = BTreeSet::new();
        paths
            .iter()
            .map(|path| {
                let manifest: Profile = serde_json::from_slice(&fs::read(path).unwrap())
                    .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
                let name = &manifest.profile;
                assert!(names.insert(name.clone()), "Duplicate profile {name}");
                let compiled = Profile::compiled_named(name)
                    .unwrap_or_else(|error| panic!("Cannot load compiled profile {name}: {error}"));
                assert_eq!(&compiled.profile, name);
                assert_eq!(compiled.operations, manifest.operations, "{name}");
                assert!(
                    !compiled.operations.is_empty(),
                    "{name} defines no operations"
                );
                compiled
            })
            .collect()
    }

    async fn assert_quote_receipts_fit(pool: &sqlx::PgPool, lineage: &str, profiles: &[Profile]) {
        // The receipt ordinal is unique per budget and capped at 2,000.
        const CHUNK_SIZE: u32 = 2_000;
        let repo = PgDiagnosticBudgetRepository::new(pool.clone());
        for profile in profiles {
            let budget = registration(&profile.profile, None);
            repo.provision(&budget).await.unwrap_or_else(|error| {
                panic!(
                    "{lineage} cannot provision profile {}: {error}",
                    profile.profile
                )
            });
            for (operation, &ceiling) in &profile.operations {
                let context = format!(
                    "{lineage} profile {} operation {operation}",
                    profile.profile
                );
                let first = if operation == "embedding" {
                    assert_eq!(ceiling, 0, "{context}");
                    0
                } else {
                    assert!(ceiling > 0, "{context} has no positive output limit");
                    1
                };
                for start in (first..=ceiling).step_by(CHUNK_SIZE as usize) {
                    let end = start.saturating_add(CHUNK_SIZE - 1).min(ceiling);
                    let mut limits = Vec::new();
                    let mut tokens = Vec::new();
                    let mut costs = Vec::new();
                    for limit in start..=end {
                        let quote = profile.quote(operation, limit).unwrap_or_else(|error| {
                            panic!("{context} output_limit={limit}: {error}")
                        });
                        assert_eq!(quote.attempts, 1, "{context} output_limit={limit}");
                        let (Ok(limit_sql), Ok(tokens_sql), Ok(cost_sql)) = (
                            i32::try_from(limit),
                            i64::try_from(quote.tokens),
                            i64::try_from(quote.cost_micro_cny),
                        ) else {
                            panic!("{context} output_limit={limit} exceeds SQL types: {quote:?}");
                        };
                        limits.push(limit_sql);
                        tokens.push(tokens_sql);
                        costs.push(cost_sql);
                    }
                    let mut tx = pool.begin().await.unwrap();
                    let inserted = sqlx::query(
                        "INSERT INTO public.diagnostic_llm_attempts \
                         (budget_id, attempt_id, ordinal, operation, output_limit, \
                          reservation_tokens, reservation_cost_micro_cny) \
                         SELECT $1, pg_catalog.gen_random_uuid(), ordinal, $2, output_limit, \
                                tokens, cost \
                         FROM UNNEST($3::integer[], $4::bigint[], $5::bigint[]) WITH ORDINALITY \
                              AS quote(output_limit, tokens, cost, ordinal)",
                    )
                    .bind(budget.budget_id)
                    .bind(operation)
                    .bind(limits)
                    .bind(tokens)
                    .bind(costs)
                    .execute(&mut *tx)
                    .await
                    .unwrap_or_else(|error| {
                        panic!("{context} output limits {start}..={end}: {error:?}")
                    });
                    assert_eq!(
                        inserted.rows_affected(),
                        u64::from(end - start + 1),
                        "{context}"
                    );
                    tx.rollback().await.unwrap();
                }
            }
        }
    }

    #[tokio::test]
    async fn zero_cost_reservations_work_on_fresh_and_upgraded_schemas_and_replay() {
        let admin = connect_test_pool(1).await;
        let zero_bound = "CHECK (((reservation_cost_micro_cny >= 0) \
                          AND (reservation_cost_micro_cny <= 4292608)))";

        // Fresh schema: init.sql followed by the current migration chain.
        let fresh = database(&admin, "novelworld_zero_cost_fresh").await;
        apply(&fresh, ALL_MIGRATIONS).await;
        let fresh_ledgers = assert_zero_cost_contract(&fresh).await;
        assert_eq!(reservation_cost_definition(&fresh).await, zero_bound);
        let fresh_repo = PgDiagnosticBudgetRepository::new(fresh.clone());
        fresh_repo.seal(&fresh_ledgers[0].0).await.unwrap();
        assert_replay_preserves_ledger(&fresh, &fresh_ledgers).await;
        assert!(fresh_repo.read(&fresh_ledgers[0].0).await.unwrap().sealed);

        // Pre-fix populated schema: the bundle as released before 0037.
        let upgraded = database(&admin, "novelworld_zero_cost_upgrade").await;
        let pre_fix: Vec<&'static str> = ALL_MIGRATIONS
            .iter()
            .filter(|migration| **migration != DIAGNOSTIC_ZERO_COST_RESERVATION_MIGRATION)
            .map(|migration| {
                if *migration == DEEPSEEK_V41_DIAGNOSTIC_COST_MIGRATION {
                    PRE_ZERO_COST_DIAGNOSTIC_COST_MIGRATION
                } else {
                    migration
                }
            })
            .collect();
        apply(&upgraded, &pre_fix).await;
        assert_eq!(
            reservation_cost_definition(&upgraded).await,
            "CHECK (((reservation_cost_micro_cny >= 1) \
             AND (reservation_cost_micro_cny <= 4292608)))"
        );
        let repo = PgDiagnosticBudgetRepository::new(upgraded.clone());
        let mut ledgers = Vec::new();
        // A settled, sealed v2 budget with a positive embedding charge.
        let priced = registration("four-layer-journey-diagnostic-v2", None);
        repo.provision(&priced).await.unwrap();
        let priced_work = embedding();
        repo.reserve(&priced, &priced_work).await.unwrap();
        repo.settle(
            &priced,
            priced_work.attempt_id,
            &embedded("four-layer-journey-diagnostic-v2", 7),
        )
        .await
        .unwrap();
        repo.seal(&priced).await.unwrap();
        ledgers.push((
            priced,
            Amount {
                attempts: 1,
                tokens: 7,
                cost_micro_cny: 7,
            },
        ));
        // An unsettled v1 chat reservation.
        let chat = registration("vision-journey-diagnostic-v1", None);
        repo.provision(&chat).await.unwrap();
        let chat_quote = repo
            .reserve(&chat, &attempt("setup_connection", 8))
            .await
            .unwrap()
            .amount;
        ledgers.push((chat, chat_quote));
        // The defect: the pre-fix schema denies zero-cost local embedding.
        let denied = registration("four-layer-journey-diagnostic-v4", None);
        repo.provision(&denied).await.unwrap();
        assert_eq!(
            repo.reserve(&denied, &embedding()).await,
            Err(BudgetError::Unavailable)
        );
        assert_eq!(repo.read(&denied).await.unwrap().charged, Amount::default());
        ledgers.push((denied, Amount::default()));

        let pre_fix_ledger = ledger_hash(&upgraded).await;
        apply(&upgraded, ALL_MIGRATIONS).await;
        assert_eq!(ledger_hash(&upgraded).await, pre_fix_ledger);
        assert_eq!(reservation_cost_definition(&upgraded).await, zero_bound);
        assert_eq!(
            diagnostic_budget_schema_signature(&upgraded).await,
            diagnostic_budget_schema_signature(&fresh).await
        );
        ledgers.extend(assert_zero_cost_contract(&upgraded).await);
        assert_replay_preserves_ledger(&upgraded, &ledgers).await;
        assert!(repo.read(&ledgers[0].0).await.unwrap().sealed);

        let profiles = compiled_profiles();
        assert_quote_receipts_fit(&fresh, "fresh", &profiles).await;
        assert_quote_receipts_fit(&upgraded, "pre-0037 upgrade", &profiles).await;

        fresh.close().await;
        upgraded.close().await;
        for name in ["novelworld_zero_cost_fresh", "novelworld_zero_cost_upgrade"] {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "DROP DATABASE {name} WITH (FORCE)"
            )))
            .execute(&admin)
            .await
            .unwrap();
        }
    }
}

fn json_shapes(
    text: &str,
    object: serde_json::Value,
) -> [(&'static str, Option<serde_json::Value>); 7] {
    use serde_json::json;

    [
        ("SQL NULL", None),
        ("JSON null", Some(json!(null))),
        ("boolean", Some(json!(true))),
        ("number", Some(json!(1))),
        ("string", Some(json!(text))),
        ("array", Some(json!([]))),
        ("object", Some(object)),
    ]
}

mod world_turn_completion {
    use super::*;
    use serde_json::{json, Value};

    const STATE_CHECK: &str = "world_turns_state_check";
    const STRICT_STATE_CHECK: &str = "CHECK (((((status)::text = 'in_progress'::text) \
        AND (lease_expires_at IS NOT NULL) AND (transition IS NULL) AND (result IS NULL) \
        AND (failure_code IS NULL) AND (completed_at IS NULL)) \
        OR (((status)::text = 'completed'::text) AND (lease_expires_at IS NULL) \
        AND (transition IS NOT NULL) AND (result IS NOT NULL) \
        AND (jsonb_typeof(transition) = 'object'::text) AND (jsonb_typeof(result) = 'object'::text) \
        AND (failure_code IS NULL) AND (completed_at IS NOT NULL)) \
        OR (((status)::text = 'failed'::text) AND (lease_expires_at IS NULL) \
        AND (transition IS NULL) AND (result IS NULL) AND (failure_code IS NOT NULL) \
        AND ((failure_code)::text <> ''::text) AND (completed_at IS NULL))))";
    /// The completed branch as released before 0038: SQL NULL makes it unknown.
    const WEAK_STATE_CHECK: &str = "CHECK (((((status)::text = 'in_progress'::text) \
        AND (lease_expires_at IS NOT NULL) AND (transition IS NULL) AND (result IS NULL) \
        AND (failure_code IS NULL) AND (completed_at IS NULL)) \
        OR (((status)::text = 'completed'::text) AND (lease_expires_at IS NULL) \
        AND (jsonb_typeof(transition) = 'object'::text) AND (jsonb_typeof(result) = 'object'::text) \
        AND (failure_code IS NULL) AND (completed_at IS NOT NULL)) \
        OR (((status)::text = 'failed'::text) AND (lease_expires_at IS NULL) \
        AND (transition IS NULL) AND (result IS NULL) AND (failure_code IS NOT NULL) \
        AND ((failure_code)::text <> ''::text) AND (completed_at IS NULL))))";
    const PREFLIGHT_ERROR: &str = "cannot tighten world turn completion: \
        a completed world turn lacks an object transition or result";
    const PAYLOAD_MARKER: &str = "payload-marker-707";
    const PROJECTIONS: [&str; 3] = ["pending", "saved", "skipped"];

    struct Turn {
        status: &'static str,
        transition: Option<Value>,
        result: Option<Value>,
        projection: &'static str,
    }

    fn completed(
        transition: Option<Value>,
        result: Option<Value>,
        projection: &'static str,
    ) -> Turn {
        Turn {
            status: "completed",
            transition,
            result,
            projection,
        }
    }

    fn object() -> Value {
        json!({"marker": PAYLOAD_MARKER})
    }

    fn invalid_pairs() -> Vec<(String, Option<Value>, Option<Value>)> {
        let shapes = json_shapes("text", object());
        let mut pairs = Vec::new();
        for (transition_kind, transition) in &shapes {
            for (result_kind, result) in &shapes {
                if *transition_kind != "object" || *result_kind != "object" {
                    pairs.push((
                        format!("{transition_kind} transition, {result_kind} result"),
                        transition.clone(),
                        result.clone(),
                    ));
                }
            }
        }
        pairs
    }

    /// In progress, failed, then completed with each projection state.
    fn valid_turns() -> Vec<Turn> {
        let mut turns = vec![
            Turn {
                status: "in_progress",
                transition: None,
                result: None,
                projection: "pending",
            },
            Turn {
                status: "failed",
                transition: None,
                result: None,
                projection: "pending",
            },
        ];
        for projection in PROJECTIONS {
            turns.push(completed(Some(object()), Some(object()), projection));
        }
        turns
    }

    pub(super) async fn database(
        admin: &sqlx::PgPool,
        name: &str,
        schema: &'static str,
    ) -> sqlx::PgPool {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DROP DATABASE IF EXISTS {name} WITH (FORCE)"
        )))
        .execute(admin)
        .await
        .unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .execute(admin)
            .await
            .unwrap();
        let options = PgConnectOptions::from_str(&db_url())
            .unwrap()
            .database(name);
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await
            .unwrap();
        sqlx::raw_sql(schema).execute(&pool).await.unwrap();
        pool
    }

    /// A legacy runtime schema upgraded by the full chain as released before
    /// 0038. Migration 0013 creates world_turns there with the weak check.
    async fn pre_fix_database(admin: &sqlx::PgPool, name: &str) -> sqlx::PgPool {
        let pool = database(admin, name, LEGACY_SCHEMA).await;
        for migration in ALL_MIGRATIONS
            .iter()
            .filter(|migration| **migration != WORLD_TURN_COMPLETION_MIGRATION)
        {
            sqlx::raw_sql(*migration).execute(&pool).await.unwrap();
        }
        assert_eq!(definition(&pool).await, WEAK_STATE_CHECK);
        pool
    }

    async fn apply(pool: &sqlx::PgPool, migrations: &[&'static str]) {
        for migration in migrations {
            sqlx::raw_sql(*migration).execute(pool).await.unwrap();
        }
    }

    async fn definition(pool: &sqlx::PgPool) -> String {
        sqlx::query_scalar(
            "SELECT pg_catalog.pg_get_constraintdef(oid) FROM pg_catalog.pg_constraint \
             WHERE conrelid = 'public.world_turns'::pg_catalog.regclass AND conname = $1",
        )
        .bind(STATE_CHECK)
        .fetch_one(pool)
        .await
        .unwrap()
    }

    async fn replace_check(pool: &sqlx::PgPool, definition: &str) {
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "ALTER TABLE public.world_turns DROP CONSTRAINT {STATE_CHECK}, \
             ADD CONSTRAINT {STATE_CHECK} {definition}"
        )))
        .execute(pool)
        .await
        .unwrap();
    }

    async fn ready(pool: &sqlx::PgPool) -> bool {
        NarrativeReadinessPort::is_ready(&NarrativePgReadinessProbe::new(pool.clone())).await
    }

    async fn turns_hash(pool: &sqlx::PgPool) -> String {
        sqlx::query_scalar(
            "SELECT md5(COALESCE(jsonb_agg(to_jsonb(turn) ORDER BY turn.id), '[]'::jsonb)::text) \
             FROM public.world_turns AS turn",
        )
        .fetch_one(pool)
        .await
        .unwrap()
    }

    /// Each turn gets its own world: one live turn per world is indexed.
    async fn insert(pool: &sqlx::PgPool, turn: &Turn) -> Result<uuid::Uuid, sqlx::Error> {
        let (user, novel, id) = (
            uuid::Uuid::new_v4(),
            uuid::Uuid::new_v4(),
            uuid::Uuid::new_v4(),
        );
        sqlx::query(
            "INSERT INTO public.users (id, email, password_hash) VALUES ($1, $2, 'synthetic')",
        )
        .bind(user)
        .bind(format!("turn-{user}@test.invalid"))
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO public.novels (id, user_id, title, status) \
             VALUES ($1, $2, 'World turn completion', 'ready')",
        )
        .bind(novel)
        .bind(user)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO public.world_states (id, user_id, novel_id) VALUES ($1, $2, $3)")
            .bind(uuid::Uuid::new_v4())
            .bind(user)
            .bind(novel)
            .execute(pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO public.world_turns ( \
                 id, user_id, novel_id, request_fingerprint, action, expected_turn_number, \
                 status, lease_expires_at, transition, result, failure_code, completed_at, \
                 memory_projection_status, memory_projection_completed_at \
             ) VALUES ( \
                 $1, $2, $3, $4, '{}'::jsonb, 0, $5::text, \
                 CASE WHEN $5::text = 'in_progress' THEN NOW() + INTERVAL '5 minutes' END, \
                 $6, $7, \
                 CASE WHEN $5::text = 'failed' THEN 'provider_unavailable' END, \
                 CASE WHEN $5::text = 'completed' THEN NOW() END, \
                 $8::text, CASE WHEN $8::text <> 'pending' THEN NOW() END)",
        )
        .bind(id)
        .bind(user)
        .bind(novel)
        .bind(vec![7_u8; 32])
        .bind(turn.status)
        .bind(turn.transition.clone())
        .bind(turn.result.clone())
        .bind(turn.projection)
        .execute(pool)
        .await
        .map(|_| id)
    }

    fn assert_rejected<T: std::fmt::Debug>(outcome: Result<T, sqlx::Error>, case: &str) {
        let error = outcome.expect_err(case);
        let database_error = error.as_database_error().expect(case);
        assert_eq!(
            database_error.code().as_deref(),
            Some("23514"),
            "{case}: {error}"
        );
        assert_eq!(
            database_error.constraint(),
            Some(STATE_CHECK),
            "{case}: {error}"
        );
    }

    /// Rejects every malformed completed turn on INSERT and UPDATE, and
    /// accepts every valid branch.
    async fn assert_completion_contract(pool: &sqlx::PgPool) {
        let invalid = invalid_pairs();
        for projection in PROJECTIONS {
            for (case, transition, result) in &invalid {
                let turn = completed(transition.clone(), result.clone(), projection);
                assert_rejected(
                    insert(pool, &turn).await,
                    &format!("insert {projection}: {case}"),
                );
            }
        }

        let valid = valid_turns();
        let mut accepted = Vec::new();
        for turn in &valid {
            accepted.push(insert(pool, turn).await.unwrap());
        }
        let before = turns_hash(pool).await;
        const COMPLETE: &str =
            "UPDATE public.world_turns SET status = 'completed', lease_expires_at = NULL, \
                 transition = $2, result = $3, completed_at = NOW(), memory_projection_status = $4::text, \
                 memory_projection_completed_at = CASE WHEN $4::text <> 'pending' THEN NOW() END \
             WHERE id = $1";
        for projection in PROJECTIONS {
            for (case, transition, result) in &invalid {
                let outcome = sqlx::query(COMPLETE)
                    .bind(accepted[0])
                    .bind(transition)
                    .bind(result)
                    .bind(projection)
                    .execute(pool)
                    .await;
                assert_rejected(outcome, &format!("complete {projection}: {case}"));
            }
        }
        for column in ["transition", "result"] {
            for completed_turn in &accepted[2..] {
                let outcome = sqlx::query(sqlx::AssertSqlSafe(format!(
                    "UPDATE public.world_turns SET {column} = NULL WHERE id = $1"
                )))
                .bind(completed_turn)
                .execute(pool)
                .await;
                assert_rejected(outcome, &format!("clear {column}"));
            }
        }
        assert_eq!(turns_hash(pool).await, before);
        for projection in PROJECTIONS {
            let in_progress = insert(pool, &valid[0]).await.unwrap();
            let outcome = sqlx::query(COMPLETE)
                .bind(in_progress)
                .bind(object())
                .bind(object())
                .bind(projection)
                .execute(pool)
                .await
                .unwrap();
            assert_eq!(outcome.rows_affected(), 1);
        }
    }

    /// Readiness requires the exact strict check, rejects the weak one, and
    /// accepts the strict check after the pg_dump deparse/reparse round trip.
    async fn assert_readiness_contract(pool: &sqlx::PgPool) {
        assert_eq!(definition(pool).await, STRICT_STATE_CHECK);
        assert!(ready(pool).await);
        replace_check(pool, WEAK_STATE_CHECK).await;
        assert_eq!(definition(pool).await, WEAK_STATE_CHECK);
        assert!(!ready(pool).await, "readiness accepted the weak check");
        apply(pool, &[WORLD_TURN_COMPLETION_MIGRATION]).await;
        assert_eq!(definition(pool).await, STRICT_STATE_CHECK);
        assert!(ready(pool).await);
        // A restore reloads the text pg_dump deparsed from the catalog.
        let dumped = definition(pool).await;
        replace_check(pool, &dumped).await;
        assert_eq!(definition(pool).await, STRICT_STATE_CHECK);
        assert!(ready(pool).await);
    }

    async fn assert_replay_preserves_rows(pool: &sqlx::PgPool) {
        let before = turns_hash(pool).await;
        for _ in 0..2 {
            apply(pool, &[WORLD_TURN_COMPLETION_MIGRATION]).await;
        }
        for _ in 0..2 {
            apply(pool, ALL_MIGRATIONS).await;
        }
        assert_eq!(turns_hash(pool).await, before);
        assert_eq!(definition(pool).await, STRICT_STATE_CHECK);
        assert!(ready(pool).await);
        for (case, transition, result) in invalid_pairs() {
            let outcome = insert(pool, &completed(transition, result, "pending")).await;
            assert_rejected(outcome, &format!("after replay: {case}"));
        }
    }

    #[tokio::test]
    async fn completed_world_turns_require_object_transition_and_result() {
        let admin = connect_test_pool(1).await;

        // Fresh schema: init.sql only.
        let fresh = database(&admin, "novelworld_world_turn_fresh", FRESH_SCHEMA).await;
        assert_completion_contract(&fresh).await;
        assert_readiness_contract(&fresh).await;
        assert_replay_preserves_rows(&fresh).await;

        // Pre-fix upgraded schema, populated with every valid state before 0038.
        let upgraded = pre_fix_database(&admin, "novelworld_world_turn_upgrade").await;
        for turn in valid_turns() {
            insert(&upgraded, &turn).await.unwrap();
        }
        let populated = turns_hash(&upgraded).await;
        apply(&upgraded, ALL_MIGRATIONS).await;
        assert_eq!(turns_hash(&upgraded).await, populated);
        assert_completion_contract(&upgraded).await;
        assert_readiness_contract(&upgraded).await;
        assert_replay_preserves_rows(&upgraded).await;
    }

    #[tokio::test]
    async fn malformed_completed_turns_abort_the_migration_unchanged() {
        let admin = connect_test_pool(1).await;
        let pool = pre_fix_database(&admin, "novelworld_world_turn_malformed").await;
        // The weak check stores these rows: SQL NULL makes it unknown.
        let malformed = [(None, Some(object())), (Some(object()), None), (None, None)];
        for ((transition, result), projection) in malformed.into_iter().zip(PROJECTIONS) {
            insert(&pool, &completed(transition, result, projection))
                .await
                .unwrap();
        }
        for turn in valid_turns() {
            insert(&pool, &turn).await.unwrap();
        }
        let before = turns_hash(&pool).await;

        // 0038 alone, then the full chain that every migration and restore runs.
        let mut connection = pool.acquire().await.unwrap();
        for chain in [&[WORLD_TURN_COMPLETION_MIGRATION][..], ALL_MIGRATIONS] {
            let mut failure = None;
            for migration in chain {
                if let Err(error) = sqlx::raw_sql(*migration).execute(&mut *connection).await {
                    failure = Some(error.to_string());
                    break;
                }
            }
            let failure = failure.expect("0038 accepted a malformed completed turn");
            assert!(failure.contains(PREFLIGHT_ERROR), "{failure}");
            assert!(!failure.contains(PAYLOAD_MARKER), "{failure}");
            // Clear the aborted transaction on the same session.
            sqlx::query("ROLLBACK")
                .execute(&mut *connection)
                .await
                .unwrap();
            assert_eq!(turns_hash(&pool).await, before);
            assert_eq!(definition(&pool).await, WEAK_STATE_CHECK);
            assert!(!ready(&pool).await);
        }
    }
}

mod required_choice_and_template_values {
    use super::world_turn_completion::database;
    use super::*;
    use serde_json::{json, Value};
    use uuid::Uuid;

    const TRANSITION_CHECK: &str = "user_choices_transition_check";
    const PROJECTION_CHECK: &str = "user_choices_transition_projection_check";
    const TEMPLATE_CHECK: &str = "novel_game_rule_templates_state_check";
    const STRICT_TRANSITION_CHECK: &str = "CHECK (((jsonb_typeof(transition) = 'object'::text) \
        AND (transition @> '{\"schema_version\": 1}'::jsonb) \
        AND (transition ? 'prompt_version'::text) \
        AND (jsonb_typeof((transition -> 'prompt_version'::text)) = 'string'::text) \
        AND (transition ? 'canon_model_version'::text) \
        AND (jsonb_typeof((transition -> 'canon_model_version'::text)) = 'number'::text) \
        AND (transition ? 'canonical_checkpoint_chapter'::text) \
        AND (jsonb_typeof((transition -> 'canonical_checkpoint_chapter'::text)) = 'number'::text) \
        AND (transition ? 'rendered_narrative'::text) \
        AND (jsonb_typeof((transition -> 'rendered_narrative'::text)) = 'string'::text) \
        AND (transition ? 'events'::text) \
        AND (jsonb_typeof((transition -> 'events'::text)) = 'array'::text) \
        AND (transition ? 'relationship_changes'::text) \
        AND (jsonb_typeof((transition -> 'relationship_changes'::text)) = 'array'::text) \
        AND (transition ? 'location_changes'::text) \
        AND (jsonb_typeof((transition -> 'location_changes'::text)) = 'array'::text) \
        AND (transition ? 'thread_changes'::text) \
        AND (jsonb_typeof((transition -> 'thread_changes'::text)) = 'array'::text)))";
    /// The transition check as released before 0039: a missing key is unknown.
    const WEAK_TRANSITION_CHECK: &str = "CHECK (((jsonb_typeof(transition) = 'object'::text) \
        AND (transition @> '{\"schema_version\": 1}'::jsonb) \
        AND (jsonb_typeof((transition -> 'prompt_version'::text)) = 'string'::text) \
        AND (jsonb_typeof((transition -> 'canon_model_version'::text)) = 'number'::text) \
        AND (jsonb_typeof((transition -> 'canonical_checkpoint_chapter'::text)) = 'number'::text) \
        AND (jsonb_typeof((transition -> 'rendered_narrative'::text)) = 'string'::text) \
        AND (jsonb_typeof((transition -> 'events'::text)) = 'array'::text) \
        AND (jsonb_typeof((transition -> 'relationship_changes'::text)) = 'array'::text) \
        AND (jsonb_typeof((transition -> 'location_changes'::text)) = 'array'::text) \
        AND (jsonb_typeof((transition -> 'thread_changes'::text)) = 'array'::text)))";
    const STRICT_PROJECTION_CHECK: &str = "CHECK ((((transition ->> 'rendered_narrative'::text) \
        IS NOT NULL) AND ((transition ->> 'rendered_narrative'::text) = consequence)))";
    /// The projection check as released before 0039: a missing narrative is unknown.
    const WEAK_PROJECTION_CHECK: &str =
        "CHECK (((transition ->> 'rendered_narrative'::text) = consequence))";
    const STRICT_TEMPLATE_CHECK: &str = "CHECK (((((status)::text = 'generating'::text) \
        AND (lease_expires_at IS NOT NULL) AND (content IS NULL) AND (failure_code IS NULL) \
        AND (completed_at IS NULL)) \
        OR (((status)::text = 'ready'::text) AND (lease_expires_at IS NULL) \
        AND (content IS NOT NULL) AND (jsonb_typeof(content) = 'object'::text) \
        AND (failure_code IS NULL) AND (completed_at IS NOT NULL)) \
        OR (((status)::text = 'failed'::text) AND (lease_expires_at IS NULL) \
        AND (content IS NULL) AND (failure_code IS NOT NULL) \
        AND ((failure_code)::text <> ''::text) AND (completed_at IS NULL))))";
    /// The ready branch as released before 0039: SQL NULL content is unknown.
    const WEAK_TEMPLATE_CHECK: &str = "CHECK (((((status)::text = 'generating'::text) \
        AND (lease_expires_at IS NOT NULL) AND (content IS NULL) AND (failure_code IS NULL) \
        AND (completed_at IS NULL)) \
        OR (((status)::text = 'ready'::text) AND (lease_expires_at IS NULL) \
        AND (jsonb_typeof(content) = 'object'::text) \
        AND (failure_code IS NULL) AND (completed_at IS NOT NULL)) \
        OR (((status)::text = 'failed'::text) AND (lease_expires_at IS NULL) \
        AND (content IS NULL) AND (failure_code IS NOT NULL) \
        AND ((failure_code)::text <> ''::text) AND (completed_at IS NULL))))";
    const CHOICE_PREFLIGHT_ERROR: &str =
        "cannot tighten choice transition checks: an existing choice violates required values";
    const TEMPLATE_PREFLIGHT_ERROR: &str = "cannot tighten game rule template state: \
        an existing template violates the state contract";
    const PAYLOAD_MARKER: &str = "payload-marker-710";
    const LEGACY_CHOICE: &str = "00000000-0000-0000-0000-000000000022";

    const STRICT: [&str; 3] = [
        STRICT_TRANSITION_CHECK,
        STRICT_PROJECTION_CHECK,
        STRICT_TEMPLATE_CHECK,
    ];
    const WEAK: [&str; 3] = [
        WEAK_TRANSITION_CHECK,
        WEAK_PROJECTION_CHECK,
        WEAK_TEMPLATE_CHECK,
    ];

    const REQUIRED_KEYS: [&str; 8] = [
        "prompt_version",
        "canon_model_version",
        "canonical_checkpoint_chapter",
        "rendered_narrative",
        "events",
        "relationship_changes",
        "location_changes",
        "thread_changes",
    ];

    /// A complete transition whose narrative matches the stored consequence.
    fn transition() -> Value {
        json!({
            "schema_version": 1,
            "prompt_version": PAYLOAD_MARKER,
            "canon_model_version": 1,
            "canonical_checkpoint_chapter": 1,
            "rendered_narrative": PAYLOAD_MARKER,
            "events": [{"summary": PAYLOAD_MARKER}],
            "relationship_changes": [],
            "location_changes": [],
            "thread_changes": []
        })
    }

    fn with(key: &str, value: Option<Value>) -> Value {
        let mut transition = transition();
        let object = transition.as_object_mut().unwrap();
        match value {
            Some(value) => object.insert(key.to_owned(), value),
            None => object.remove(key),
        };
        transition
    }

    /// Transitions without a required key. The weak checks accept every one.
    fn missing_keys() -> Vec<(String, Value)> {
        let mut cases: Vec<(String, Value)> = REQUIRED_KEYS
            .into_iter()
            .map(|key| (format!("missing {key}"), with(key, None)))
            .collect();
        let mut none = transition();
        for key in REQUIRED_KEYS {
            none.as_object_mut().unwrap().remove(key);
        }
        cases.push(("every required key missing".into(), none));
        cases
    }

    /// Every transition the transition check must reject.
    fn invalid_transitions() -> Vec<(String, Value)> {
        let mut cases = missing_keys();
        let valid = transition();
        let shapes = json_shapes("1", json!({}));
        cases.push((
            "missing schema_version".into(),
            with("schema_version", None),
        ));
        for key in ["schema_version"].into_iter().chain(REQUIRED_KEYS) {
            for (kind, value) in &shapes {
                if let Some(value) = value {
                    if std::mem::discriminant(value) != std::mem::discriminant(&valid[key]) {
                        cases.push((format!("{kind} {key}"), with(key, Some(value.clone()))));
                    }
                }
            }
        }
        cases.push(("empty transition".into(), json!({})));
        cases.push((
            "schema_version 2".into(),
            with("schema_version", Some(json!(2))),
        ));
        cases.extend(shapes.into_iter().filter_map(|(kind, value)| {
            value
                .filter(|value| !value.is_object())
                .map(|value| (format!("{kind} transition"), value))
        }));
        cases
    }

    /// Every transition the projection check must reject on its own.
    fn invalid_projections() -> Vec<(String, Value)> {
        vec![
            ("missing narrative".into(), with("rendered_narrative", None)),
            (
                "JSON null narrative".into(),
                with("rendered_narrative", Some(Value::Null)),
            ),
            (
                "mismatched narrative".into(),
                with("rendered_narrative", Some(json!("another narrative"))),
            ),
        ]
    }

    /// A pre-fix schema: the legacy runtime schema upgraded by the full chain
    /// as released before 0039, with the original 0012 bytes.
    async fn pre_fix_database(admin: &sqlx::PgPool, name: &str) -> sqlx::PgPool {
        let pool = database(admin, name, LEGACY_SCHEMA).await;
        for migration in ALL_MIGRATIONS
            .iter()
            .filter(|migration| **migration != REQUIRED_VALUES_MIGRATION)
        {
            let migration = if *migration == NARRATIVE_TRANSITION_MIGRATION {
                PRE_REQUIRED_VALUES_TRANSITION_MIGRATION
            } else {
                *migration
            };
            sqlx::raw_sql(migration).execute(&pool).await.unwrap();
        }
        assert_eq!(definitions(&pool).await, WEAK);
        pool
    }

    async fn apply(pool: &sqlx::PgPool, migrations: &[&'static str]) {
        for migration in migrations {
            sqlx::raw_sql(*migration).execute(pool).await.unwrap();
        }
    }

    async fn definitions(pool: &sqlx::PgPool) -> [String; 3] {
        let mut found = Vec::new();
        for (table, name) in [
            ("user_choices", TRANSITION_CHECK),
            ("user_choices", PROJECTION_CHECK),
            ("novel_game_rule_templates", TEMPLATE_CHECK),
        ] {
            found.push(
                sqlx::query_scalar::<_, String>(
                    "SELECT pg_catalog.pg_get_constraintdef(oid) FROM pg_catalog.pg_constraint \
                     WHERE conrelid = pg_catalog.to_regclass('public.' || $1) AND conname = $2",
                )
                .bind(table)
                .bind(name)
                .fetch_one(pool)
                .await
                .unwrap(),
            );
        }
        found.try_into().unwrap()
    }

    async fn replace_check(pool: &sqlx::PgPool, table: &str, name: &str, definition: &str) {
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "ALTER TABLE public.{table} DROP CONSTRAINT {name}, ADD CONSTRAINT {name} {definition}"
        )))
        .execute(pool)
        .await
        .unwrap();
    }

    async fn ready(pool: &sqlx::PgPool) -> bool {
        NarrativeReadinessPort::is_ready(&NarrativePgReadinessProbe::new(pool.clone())).await
    }

    async fn rows_hash(pool: &sqlx::PgPool) -> String {
        sqlx::query_scalar(
            "SELECT md5(COALESCE((SELECT jsonb_agg(to_jsonb(choice) ORDER BY choice.id) \
                                 FROM public.user_choices AS choice), '[]'::jsonb)::text) \
                 || md5(COALESCE((SELECT jsonb_agg(to_jsonb(rule) \
                                         ORDER BY rule.novel_id, rule.canon_model_version) \
                                 FROM public.novel_game_rule_templates AS rule), '[]'::jsonb)::text)",
        )
        .fetch_one(pool)
        .await
        .unwrap()
    }

    async fn user_and_novel(connection: &mut sqlx::PgConnection) -> (Uuid, Uuid) {
        let (user, novel) = (Uuid::new_v4(), Uuid::new_v4());
        sqlx::query(
            "INSERT INTO public.users (id, email, password_hash) VALUES ($1, $2, 'synthetic')",
        )
        .bind(user)
        .bind(format!("values-{user}@test.invalid"))
        .execute(&mut *connection)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO public.novels (id, user_id, title, status) \
             VALUES ($1, $2, 'Required values', 'ready')",
        )
        .bind(novel)
        .bind(user)
        .execute(&mut *connection)
        .await
        .unwrap();
        (user, novel)
    }

    /// Each choice gets its own reader, novel and node.
    async fn insert_choice(
        connection: &mut sqlx::PgConnection,
        transition: &Value,
    ) -> Result<Uuid, sqlx::Error> {
        let (user, novel) = user_and_novel(connection).await;
        let (node, id) = (Uuid::new_v4(), Uuid::new_v4());
        sqlx::query(
            "INSERT INTO public.narrative_nodes (id, novel_id, chapter_number, description) \
             VALUES ($1, $2, 1, 'node')",
        )
        .bind(node)
        .bind(novel)
        .execute(&mut *connection)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO public.user_choices ( \
                 id, user_id, novel_id, node_id, chapter_number, choice_index, choice_text, \
                 consequence, transition \
             ) VALUES ($1, $2, $3, $4, 1, 0, 'choice', $5, $6)",
        )
        .bind(id)
        .bind(user)
        .bind(novel)
        .bind(node)
        .bind(PAYLOAD_MARKER)
        .bind(transition)
        .execute(&mut *connection)
        .await
        .map(|_| id)
    }

    /// Inserts a choice with one check dropped, so the other check alone
    /// decides. The transaction rolls back, so nothing persists.
    async fn insert_choice_without(
        pool: &sqlx::PgPool,
        dropped: &str,
        transition: &Value,
    ) -> Result<Uuid, sqlx::Error> {
        let mut transaction = pool.begin().await.unwrap();
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "ALTER TABLE public.user_choices DROP CONSTRAINT {dropped}"
        )))
        .execute(&mut *transaction)
        .await
        .unwrap();
        let outcome = insert_choice(&mut transaction, transition).await;
        transaction.rollback().await.unwrap();
        outcome
    }

    /// Each template gets its own novel and canonical model.
    async fn insert_template(
        connection: &mut sqlx::PgConnection,
        status: &str,
        content: Option<Value>,
    ) -> Result<Uuid, sqlx::Error> {
        let (_, novel) = user_and_novel(connection).await;
        sqlx::query(
            "INSERT INTO public.canon_story_models \
                 (novel_id, model_version, schema_version, prompt_version, content) \
             VALUES ($1, 1, 1, 'canon-v1', '{}'::jsonb)",
        )
        .bind(novel)
        .execute(&mut *connection)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO public.novel_game_rule_templates ( \
                 novel_id, canon_model_version, schema_version, prompt_version, status, \
                 lease_expires_at, content, failure_code, completed_at \
             ) VALUES ( \
                 $1, 1, 1, 'rules-v1', $2::text, \
                 CASE WHEN $2::text = 'generating' THEN NOW() + INTERVAL '5 minutes' END, \
                 $3, CASE WHEN $2::text = 'failed' THEN 'provider_unavailable' END, \
                 CASE WHEN $2::text = 'ready' THEN NOW() END)",
        )
        .bind(novel)
        .bind(status)
        .bind(content)
        .execute(&mut *connection)
        .await
        .map(|_| novel)
    }

    fn assert_rejected<T: std::fmt::Debug>(
        outcome: Result<T, sqlx::Error>,
        constraints: &[&str],
        case: &str,
    ) {
        let error = outcome.expect_err(case);
        let database_error = error.as_database_error().expect(case);
        assert_eq!(
            database_error.code().as_deref(),
            Some("23514"),
            "{case}: {error}"
        );
        assert!(
            database_error
                .constraint()
                .is_some_and(|name| constraints.contains(&name)),
            "{case}: {error}"
        );
    }

    /// Each choice check rejects its violations on its own and together, on
    /// INSERT and UPDATE, and complete choices are accepted.
    async fn assert_choice_contract(pool: &sqlx::PgPool) {
        let both = [TRANSITION_CHECK, PROJECTION_CHECK];
        let mut connection = pool.acquire().await.unwrap();
        for (case, value) in invalid_transitions() {
            let outcome = insert_choice_without(pool, PROJECTION_CHECK, &value).await;
            assert_rejected(outcome, &[TRANSITION_CHECK], &case);
            assert_rejected(insert_choice(&mut connection, &value).await, &both, &case);
        }
        for (case, value) in invalid_projections() {
            let outcome = insert_choice_without(pool, TRANSITION_CHECK, &value).await;
            assert_rejected(outcome, &[PROJECTION_CHECK], &case);
            assert_rejected(insert_choice(&mut connection, &value).await, &both, &case);
        }

        let accepted = insert_choice(&mut connection, &transition()).await.unwrap();
        let before = rows_hash(pool).await;
        for (case, value) in invalid_transitions()
            .into_iter()
            .chain(invalid_projections())
        {
            let outcome =
                sqlx::query("UPDATE public.user_choices SET transition = $2 WHERE id = $1")
                    .bind(accepted)
                    .bind(&value)
                    .execute(pool)
                    .await;
            assert_rejected(outcome, &both, &format!("update {case}"));
        }
        for key in REQUIRED_KEYS {
            let outcome = sqlx::query(
                "UPDATE public.user_choices SET transition = transition - $2 WHERE id = $1",
            )
            .bind(accepted)
            .bind(key)
            .execute(pool)
            .await;
            assert_rejected(outcome, &both, &format!("remove {key}"));
        }
        assert_eq!(rows_hash(pool).await, before);
    }

    /// A ready template requires object content on INSERT and on the
    /// generating-to-ready UPDATE; every valid branch and the ready
    /// immutability trigger are unchanged.
    async fn assert_template_contract(pool: &sqlx::PgPool) {
        let mut connection = pool.acquire().await.unwrap();
        let shapes = json_shapes("text", json!({"marker": PAYLOAD_MARKER}));
        for (kind, content) in shapes.iter().filter(|(kind, _)| *kind != "object") {
            let outcome = insert_template(&mut connection, "ready", content.clone()).await;
            assert_rejected(outcome, &[TEMPLATE_CHECK], &format!("insert ready {kind}"));
        }
        let generating = insert_template(&mut connection, "generating", None)
            .await
            .unwrap();
        insert_template(&mut connection, "failed", None)
            .await
            .unwrap();
        let ready_template = insert_template(
            &mut connection,
            "ready",
            Some(json!({"marker": PAYLOAD_MARKER})),
        )
        .await
        .unwrap();
        let before = rows_hash(pool).await;
        const COMPLETE: &str = "UPDATE public.novel_game_rule_templates SET status = 'ready', \
                 lease_expires_at = NULL, content = $2, completed_at = NOW() \
             WHERE novel_id = $1";
        for (kind, content) in shapes.into_iter().filter(|(kind, _)| *kind != "object") {
            let outcome = sqlx::query(COMPLETE)
                .bind(generating)
                .bind(content)
                .execute(pool)
                .await;
            assert_rejected(
                outcome,
                &[TEMPLATE_CHECK],
                &format!("complete template {kind}"),
            );
        }
        let immutable = sqlx::query(
            "UPDATE public.novel_game_rule_templates SET content = '{}'::jsonb \
             WHERE novel_id = $1",
        )
        .bind(ready_template)
        .execute(pool)
        .await
        .expect_err("a ready template changed");
        assert_eq!(
            immutable.as_database_error().unwrap().code().as_deref(),
            Some("55000")
        );
        assert_eq!(rows_hash(pool).await, before);
        let outcome = sqlx::query(COMPLETE)
            .bind(generating)
            .bind(json!({"marker": PAYLOAD_MARKER}))
            .execute(pool)
            .await
            .unwrap();
        assert_eq!(outcome.rows_affected(), 1);
    }

    /// Readiness requires both exact strict choice checks, rejects each weak
    /// one on its own, and accepts the pg_dump deparse/reparse spelling.
    async fn assert_readiness_contract(pool: &sqlx::PgPool) {
        assert_eq!(definitions(pool).await, STRICT);
        assert!(ready(pool).await);
        for (name, weak) in [
            (TRANSITION_CHECK, WEAK_TRANSITION_CHECK),
            (PROJECTION_CHECK, WEAK_PROJECTION_CHECK),
        ] {
            replace_check(pool, "user_choices", name, weak).await;
            assert!(!ready(pool).await, "readiness accepted the weak {name}");
            apply(pool, &[REQUIRED_VALUES_MIGRATION]).await;
            assert_eq!(definitions(pool).await, STRICT);
            assert!(ready(pool).await);
        }
        // A restore reloads the text pg_dump deparsed from the catalog.
        let [transition, projection, template] = definitions(pool).await;
        replace_check(pool, "user_choices", TRANSITION_CHECK, &transition).await;
        replace_check(pool, "user_choices", PROJECTION_CHECK, &projection).await;
        replace_check(pool, "novel_game_rule_templates", TEMPLATE_CHECK, &template).await;
        assert_eq!(definitions(pool).await, STRICT);
        assert!(ready(pool).await);
    }

    async fn assert_replay_preserves_rows(pool: &sqlx::PgPool) {
        let before = rows_hash(pool).await;
        for _ in 0..2 {
            apply(pool, &[REQUIRED_VALUES_MIGRATION]).await;
        }
        for _ in 0..2 {
            apply(pool, ALL_MIGRATIONS).await;
        }
        assert_eq!(rows_hash(pool).await, before);
        assert_eq!(definitions(pool).await, STRICT);
        assert!(ready(pool).await);
        let mut connection = pool.acquire().await.unwrap();
        for (case, value) in invalid_transitions()
            .into_iter()
            .chain(invalid_projections())
        {
            let outcome = insert_choice(&mut connection, &value).await;
            assert_rejected(outcome, &[TRANSITION_CHECK, PROJECTION_CHECK], &case);
        }
        let outcome = insert_template(&mut connection, "ready", None).await;
        assert_rejected(
            outcome,
            &[TEMPLATE_CHECK],
            "ready NULL content after replay",
        );
    }

    async fn legacy_transition(pool: &sqlx::PgPool) -> Value {
        sqlx::query_scalar("SELECT transition FROM public.user_choices WHERE id = $1::uuid")
            .bind(LEGACY_CHOICE)
            .fetch_one(pool)
            .await
            .unwrap()
    }

    /// Runs the chain on one session and returns the first error, if any.
    async fn first_failure(pool: &sqlx::PgPool, chain: &[&'static str]) -> Option<String> {
        let mut connection = pool.acquire().await.unwrap();
        for migration in chain {
            if let Err(error) = sqlx::raw_sql(*migration).execute(&mut *connection).await {
                // Clear the aborted transaction on the same session.
                sqlx::query("ROLLBACK")
                    .execute(&mut *connection)
                    .await
                    .unwrap();
                return Some(error.to_string());
            }
        }
        None
    }

    async fn assert_aborts(pool: &sqlx::PgPool, chain: &[&'static str], expected: &str) {
        let before = rows_hash(pool).await;
        let failure = first_failure(pool, chain)
            .await
            .expect("a migration accepted a row that violates the strict checks");
        assert!(failure.contains(expected), "{failure}");
        assert!(!failure.contains(PAYLOAD_MARKER), "{failure}");
        assert_eq!(rows_hash(pool).await, before);
    }

    /// The production path: `psql --set=ON_ERROR_STOP=1 --file`.
    async fn assert_psql_aborts(pool: &sqlx::PgPool, name: &str, file: &str, expected: &str) {
        let before = rows_hash(pool).await;
        let mut url = reqwest::Url::parse(&db_url()).unwrap();
        url.set_path(&format!("/{name}"));
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../infra/postgres/migrations")
            .join(file);
        let psql = tokio::process::Command::new("psql")
            .arg("--set=ON_ERROR_STOP=1")
            .arg("--file")
            .arg(path)
            .arg("--dbname")
            .arg(url.as_str())
            .output()
            .await
            .expect("psql must be installed for the production migration contract test");
        let stderr = String::from_utf8_lossy(&psql.stderr);
        assert!(
            !psql.status.success(),
            "psql {file} accepted a malformed row"
        );
        assert!(stderr.contains(expected), "{stderr}");
        assert!(!stderr.contains(PAYLOAD_MARKER), "{stderr}");
        assert!(
            !String::from_utf8_lossy(&psql.stdout).contains(PAYLOAD_MARKER),
            "psql {file} printed a payload"
        );
        assert_eq!(rows_hash(pool).await, before);
    }

    #[tokio::test]
    async fn choices_and_ready_templates_require_every_value() {
        let admin = connect_test_pool(1).await;

        // Fresh schema: init.sql only.
        let fresh = database(&admin, "novelworld_required_values_fresh", FRESH_SCHEMA).await;
        assert_choice_contract(&fresh).await;
        assert_template_contract(&fresh).await;
        assert_readiness_contract(&fresh).await;
        assert_replay_preserves_rows(&fresh).await;

        // Pre-fix upgraded schema, populated with valid rows in every state.
        let upgraded = pre_fix_database(&admin, "novelworld_required_values_upgrade").await;
        let released_backfill = legacy_transition(&upgraded).await;
        {
            let mut connection = upgraded.acquire().await.unwrap();
            insert_choice(&mut connection, &transition()).await.unwrap();
            for status in ["generating", "failed"] {
                insert_template(&mut connection, status, None)
                    .await
                    .unwrap();
            }
            insert_template(&mut connection, "ready", Some(json!({"rules": []})))
                .await
                .unwrap();
        }
        let populated = rows_hash(&upgraded).await;
        apply(&upgraded, ALL_MIGRATIONS).await;
        assert_eq!(rows_hash(&upgraded).await, populated);
        assert_choice_contract(&upgraded).await;
        assert_template_contract(&upgraded).await;
        assert_readiness_contract(&upgraded).await;
        assert_replay_preserves_rows(&upgraded).await;

        // The edited 0012 keeps the legacy backfill for choices without a
        // transition, byte for byte the same as the released 0012.
        let legacy = database(&admin, "novelworld_required_values_legacy", LEGACY_SCHEMA).await;
        apply(&legacy, ALL_MIGRATIONS).await;
        assert_eq!(legacy_transition(&legacy).await, released_backfill);
        assert_eq!(released_backfill["prompt_version"], "legacy-prose-v1");
        assert_eq!(definitions(&legacy).await, STRICT);
        assert!(ready(&legacy).await);
    }

    #[tokio::test]
    async fn malformed_choices_and_templates_abort_the_migration_unchanged() {
        const NAME: &str = "novelworld_required_values_malformed";
        let admin = connect_test_pool(1).await;
        let pool = pre_fix_database(&admin, NAME).await;
        let mut connection = pool.acquire().await.unwrap();
        insert_choice(&mut connection, &transition()).await.unwrap();
        insert_template(&mut connection, "ready", Some(json!({"rules": []})))
            .await
            .unwrap();

        // The weak checks store each of these rows. On its own, each one
        // aborts 0039 and the replayed 0012, which no longer repairs a missing
        // canon_model_version or canonical_checkpoint_chapter.
        for (case, value) in missing_keys() {
            let id = insert_choice(&mut connection, &value).await.expect(&case);
            assert_aborts(&pool, &[REQUIRED_VALUES_MIGRATION], CHOICE_PREFLIGHT_ERROR).await;
            assert_aborts(
                &pool,
                &[NARRATIVE_TRANSITION_MIGRATION],
                CHOICE_PREFLIGHT_ERROR,
            )
            .await;
            assert_eq!(definitions(&pool).await, WEAK, "{case}");
            assert!(!ready(&pool).await);
            sqlx::query("DELETE FROM public.user_choices WHERE id = $1")
                .bind(id)
                .execute(&pool)
                .await
                .unwrap();
        }
        let mut malformed = Vec::new();
        for (case, value) in missing_keys() {
            malformed.push(insert_choice(&mut connection, &value).await.expect(&case));
        }
        let template = insert_template(&mut connection, "ready", None)
            .await
            .expect("the weak check stores a ready template without content");

        // Every migration and restore replays the full chain; 0012 stops it.
        assert_aborts(&pool, ALL_MIGRATIONS, CHOICE_PREFLIGHT_ERROR).await;
        assert_psql_aborts(
            &pool,
            NAME,
            "0012_narrative_transitions.sql",
            CHOICE_PREFLIGHT_ERROR,
        )
        .await;
        assert_psql_aborts(
            &pool,
            NAME,
            "0039_required_choice_and_template_values.sql",
            CHOICE_PREFLIGHT_ERROR,
        )
        .await;
        assert_eq!(definitions(&pool).await, WEAK);
        assert!(!ready(&pool).await);

        // Without malformed choices, the template preflight stops 0039.
        sqlx::query("DELETE FROM public.user_choices WHERE id = ANY($1)")
            .bind(&malformed)
            .execute(&pool)
            .await
            .unwrap();
        assert_aborts(
            &pool,
            &[REQUIRED_VALUES_MIGRATION],
            TEMPLATE_PREFLIGHT_ERROR,
        )
        .await;
        assert_psql_aborts(
            &pool,
            NAME,
            "0039_required_choice_and_template_values.sql",
            TEMPLATE_PREFLIGHT_ERROR,
        )
        .await;
        assert_eq!(definitions(&pool).await, WEAK);
        assert_aborts(&pool, ALL_MIGRATIONS, TEMPLATE_PREFLIGHT_ERROR).await;
        // The full chain committed the replayed 0012; only 0039 rolled back.
        assert_eq!(definitions(&pool).await[2], WEAK_TEMPLATE_CHECK);
        let stored: Option<Value> = sqlx::query_scalar(
            "SELECT content FROM public.novel_game_rule_templates WHERE novel_id = $1",
        )
        .bind(template)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(stored, None);
    }
}
