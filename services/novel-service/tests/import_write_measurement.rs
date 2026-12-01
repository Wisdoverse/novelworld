//! Opt-in import write measurements for #728.
//!
//! Use only a disposable PostgreSQL 18 database with `init.sql` and all
//! migrations. The statement count also needs
//! `shared_preload_libraries=pg_stat_statements`. CI does not run these tests.
use anyhow::{ensure, Context, Result};
use novel_service::{
    domain::{
        entities::{chapter::Chapter, novel::Novel},
        repositories::{NovelRepository, SourceFileDeletionRepository},
        services::novel_parser::NovelParserService,
        value_objects::ImportStage,
    },
    infrastructure::persistence::{
        novel_pg_repo::NovelPgRepository,
        source_file_deletion_pg_repo::PgSourceFileDeletionRepository,
    },
};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{fmt::Write as _, time::Instant};
use uuid::Uuid;

/// Writer statements for the 400-chapter fixture: 1% of the 4,801 per-row statements.
const MAX_WRITER_STATEMENTS: i64 = 48;
#[derive(Default)]
struct StatementCounts {
    chapter_calls: i64,
    chapter_rows: i64,
    chunk_calls: i64,
    chunk_rows: i64,
    chunk_delete_calls: i64,
    total_calls: i64,
}

impl StatementCounts {
    fn writer_calls(&self) -> i64 {
        self.chapter_calls + self.chunk_calls + self.chunk_delete_calls
    }
}

/// The byte-heavy fixture from #690: 400 chapters, 4,191,643 bytes and 4,001 chunks.
fn source() -> String {
    let mut text = String::new();
    for chapter in 1..=400 {
        writeln!(text, "Chapter {chapter}\nThe travelers reach the harbor.").unwrap();
        if chapter == 1 {
            for index in 1..=50 {
                write!(text, "Traveler{index:02} ").unwrap();
            }
            text.push('\n');
        }
        for sentence in 0..94 {
            writeln!(
                text,
                "At marker {chapter:04}-{sentence:04}, the harbor guard checks the lantern and records the names of the people leaving the city."
            )
            .unwrap();
        }
    }
    text
}

async fn pool() -> Result<PgPool> {
    let url = std::env::var("TEST_DATABASE_URL").context("provide disposable PostgreSQL")?;
    Ok(PgPoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await?)
}

async fn insert_user(pool: &PgPool) -> Result<Uuid> {
    let user_id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, 'synthetic')")
        .bind(user_id)
        .bind(format!("import-write-{user_id}@test.invalid"))
        .execute(pool)
        .await?;
    Ok(user_id)
}

fn acceptance_input(user_id: Uuid, raw: &str) -> Result<Vec<(Novel, Vec<Chapter>)>> {
    let novel = Novel::create(user_id, "Import write measurement".into(), None);
    let chapters = NovelParserService::parse_chapters(novel.id, raw)?;
    ensure!(chapters.len() == 400, "fixture must parse 400 chapters");
    Ok(vec![(novel, chapters)])
}

/// Returns a claimed import that already holds the fixture chapters.
async fn populated_import(
    pool: &PgPool,
    user_id: Uuid,
    raw: &str,
) -> Result<(Uuid, i64, Vec<Chapter>)> {
    let mut novel = Novel::create(user_id, "Import replacement measurement".into(), None);
    let key = format!("source-files/{user_id}/{}", novel.id);
    PgSourceFileDeletionRepository::new(pool.clone())
        .reserve_upload(&key, chrono::Utc::now() + chrono::Duration::minutes(5))
        .await?;
    novel.retain_source_file(key);
    let repo = NovelPgRepository::new(pool.clone());
    repo.create_source_import(&novel).await?;
    let claim = repo
        .claim_import(novel.id, user_id)
        .await?
        .context("fixture source job was not claimable")?;
    ensure!(
        claim.stage == ImportStage::Source,
        "fixture is not at source"
    );
    let chapters = NovelParserService::parse_chapters(novel.id, raw)?;
    ensure!(
        repo.replace_import_chapters(novel.id, claim.attempt, &chapters)
            .await?,
        "fixture replacement was fenced"
    );
    Ok((novel.id, claim.attempt, chapters))
}

async fn committed_rows(pool: &PgPool, novel_id: Uuid) -> Result<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM chapters WHERE novel_id = $1), \
                (SELECT COUNT(*) FROM chapter_chunks AS chunk \
                 JOIN chapters AS chapter ON chapter.id = chunk.chapter_id \
                 WHERE chapter.novel_id = $1)",
    )
    .bind(novel_id)
    .fetch_one(pool)
    .await?)
}

async fn delete_novel(pool: &PgPool, novel_id: Uuid) -> Result<()> {
    sqlx::query("DELETE FROM novels WHERE id = $1")
        .bind(novel_id)
        .execute(pool)
        .await?;
    Ok(())
}

async fn statement_counts(pool: &PgPool, caller: &str) -> Result<StatementCounts> {
    let rows: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT calls, rows, left(regexp_replace(query, '\\s+', ' ', 'g'), 90) \
         FROM pg_stat_statements \
         WHERE dbid = (SELECT oid FROM pg_database WHERE datname = current_database()) \
           AND toplevel AND query NOT LIKE '%pg_stat_statements%' \
         ORDER BY calls DESC, query",
    )
    .fetch_all(pool)
    .await?;
    let mut counts = StatementCounts::default();
    for (calls, rows, query) in rows {
        println!("caller={caller} calls={calls} rows={rows} query={query}");
        let query = query.trim_start();
        if query.starts_with("INSERT INTO chapters ") {
            counts.chapter_calls += calls;
            counts.chapter_rows += rows;
        } else if query.starts_with("INSERT INTO chapter_chunks ") {
            counts.chunk_calls += calls;
            counts.chunk_rows += rows;
        } else if query.starts_with("DELETE FROM chapter_chunks ") {
            counts.chunk_delete_calls += calls;
        }
        counts.total_calls += calls;
    }
    Ok(counts)
}

async fn reset_statements(pool: &PgPool) -> Result<()> {
    sqlx::query("SELECT pg_stat_statements_reset()")
        .execute(pool)
        .await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with pg_stat_statements preloaded"]
async fn count_import_write_statements() -> Result<()> {
    let pool = pool().await?;
    sqlx::query("CREATE EXTENSION IF NOT EXISTS pg_stat_statements")
        .execute(&pool)
        .await?;
    let raw = source();
    let user_id = insert_user(&pool).await?;
    let repo = NovelPgRepository::new(pool.clone());

    let imports = acceptance_input(user_id, &raw)?;
    reset_statements(&pool).await?;
    repo.create_import_batch(&imports).await?;
    let acceptance = statement_counts(&pool, "acceptance").await?;
    let accepted = committed_rows(&pool, imports[0].0.id).await?;

    let (novel_id, attempt, chapters) = populated_import(&pool, user_id, &raw).await?;
    reset_statements(&pool).await?;
    ensure!(
        repo.replace_import_chapters(novel_id, attempt, &chapters)
            .await?,
        "measured replacement was fenced"
    );
    let replacement = statement_counts(&pool, "replacement").await?;
    let replaced = committed_rows(&pool, novel_id).await?;

    delete_novel(&pool, imports[0].0.id).await?;
    delete_novel(&pool, novel_id).await?;
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&pool)
        .await?;

    for (caller, counts, rows) in [
        ("acceptance", acceptance, accepted),
        ("replacement", replacement, replaced),
    ] {
        println!(
            "caller={caller} writer_dml_calls={} repository_calls={} \
             committed_chapters={} committed_chunks={}",
            counts.writer_calls(),
            counts.total_calls,
            rows.0,
            rows.1
        );
        ensure!(rows == (400, 4_001), "{caller} committed unexpected rows");
        ensure!(
            counts.chapter_calls > 0 && counts.chunk_calls > 0,
            "{caller} measurement must include both writer insert classes"
        );
        ensure!(
            (counts.chapter_rows, counts.chunk_rows) == (400, 4_001),
            "{caller} measured unexpected insert rows: chapters={}, chunks={}",
            counts.chapter_rows,
            counts.chunk_rows
        );
        ensure!(
            counts.writer_calls() <= MAX_WRITER_STATEMENTS,
            "{caller} writer DML exceeds {MAX_WRITER_STATEMENTS} statements"
        );
    }
    Ok(())
}

fn pressure() -> String {
    let some_avg10 = |path: &str| {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| {
                text.lines()
                    .find_map(|line| line.strip_prefix("some avg10="))
                    .and_then(|rest| rest.split_whitespace().next().map(str::to_owned))
            })
            .unwrap_or_else(|| "na".into())
    };
    let load1 = std::fs::read_to_string("/proc/loadavg")
        .ok()
        .and_then(|text| text.split_whitespace().next().map(str::to_owned))
        .unwrap_or_else(|| "na".into());
    format!(
        "load1={load1} cpu_some_avg10={} io_some_avg10={}",
        some_avg10("/proc/pressure/cpu"),
        some_avg10("/proc/pressure/io")
    )
}

fn env_usize(name: &str, default: usize) -> Result<usize> {
    std::env::var(name)
        .ok()
        .map_or(Ok(default), |value| Ok(value.parse()?))
}

/// Prints one line per call. Set `NW728_REVISION`, `NW728_BLOCK`,
/// `NW728_WARMUP` and `NW728_SAMPLES` to label and size one block.
#[tokio::test]
#[ignore = "requires disposable PostgreSQL; long timing loop"]
async fn time_import_writes() -> Result<()> {
    let revision = std::env::var("NW728_REVISION").unwrap_or_else(|_| "unlabeled".into());
    let block = std::env::var("NW728_BLOCK").unwrap_or_else(|_| "0".into());
    let warmup = env_usize("NW728_WARMUP", 2)?;
    let samples = env_usize("NW728_SAMPLES", 20)?;
    let pool = pool().await?;
    let raw = source();
    let user_id = insert_user(&pool).await?;
    let repo = NovelPgRepository::new(pool.clone());
    let (novel_id, attempt, chapters) = populated_import(&pool, user_id, &raw).await?;
    let mut failures = 0;

    for index in 0..warmup + samples {
        let phase = if index < warmup { "warmup" } else { "measured" };
        let imports = acceptance_input(user_id, &raw)?;
        let before = pressure();
        let started = Instant::now();
        let result = repo.create_import_batch(&imports).await;
        let elapsed = started.elapsed();
        let status = match &result {
            Ok(()) => "ok".to_owned(),
            Err(error) => {
                failures += 1;
                format!("error:{error:#}")
            }
        };
        println!(
            "rev={revision} block={block} caller=acceptance phase={phase} index={index} \
             elapsed_ms={:.3} status={status} {before} after_{}",
            elapsed.as_secs_f64() * 1000.0,
            pressure()
        );
        if result.is_ok() {
            ensure!(committed_rows(&pool, imports[0].0.id).await? == (400, 4_001));
            delete_novel(&pool, imports[0].0.id).await?;
        }

        let before = pressure();
        let started = Instant::now();
        let result = repo
            .replace_import_chapters(novel_id, attempt, &chapters)
            .await;
        let elapsed = started.elapsed();
        let status = match &result {
            Ok(true) => "ok".to_owned(),
            Ok(false) => {
                failures += 1;
                "fenced".to_owned()
            }
            Err(error) => {
                failures += 1;
                format!("error:{error:#}")
            }
        };
        println!(
            "rev={revision} block={block} caller=replacement phase={phase} index={index} \
             elapsed_ms={:.3} status={status} {before} after_{}",
            elapsed.as_secs_f64() * 1000.0,
            pressure()
        );
        ensure!(committed_rows(&pool, novel_id).await? == (400, 4_001));
    }
    delete_novel(&pool, novel_id).await?;
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&pool)
        .await?;
    ensure!(failures == 0, "{failures} measured calls failed");
    Ok(())
}
