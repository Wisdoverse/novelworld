use std::collections::HashSet;

use anyhow::{ensure, Context, Result};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::prelude::FromRow;
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::domain::entities::chapter::Chapter;
use crate::domain::repositories::{ChapterRepository, LoreExcerpt};

const CHUNK_CHARS: usize = 1_200;
const CHUNK_OVERLAP_CHARS: usize = 150;
const MIN_LORE_SCORE: f32 = 0.08;

#[derive(Debug, FromRow)]
struct ChapterRow {
    id: Uuid,
    novel_id: Uuid,
    chapter_number: i32,
    title: Option<String>,
    content: String,
    summary: Option<String>,
    is_key_node: bool,
    key_node_description: Option<String>,
    created_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct LoreExcerptRow {
    chapter_number: i32,
    title: Option<String>,
    content: String,
    score: f32,
}

impl From<LoreExcerptRow> for LoreExcerpt {
    fn from(row: LoreExcerptRow) -> Self {
        Self {
            chapter_number: row.chapter_number,
            title: row.title,
            content: row.content,
            score: row.score,
        }
    }
}

/// One bounded write statement binds at most this many value bytes.
const BATCH_BYTES: usize = 1 << 20;
const CHAPTER_BATCH_ROWS: usize = 128;
const CHUNK_BATCH_ROWS: usize = 512;
const CHAPTER_ARRAYS: usize = 10;
const CHUNK_ARRAYS: usize = 4;
/// Each one-dimensional binary array has five 4-byte header fields.
const ARRAY_HEADER_BYTES: usize = 5 * 4;
/// Binary array elements carry a 4-byte length. Fixed-width fields add their own width.
const CHAPTER_ROW_FIXED_BYTES: usize = CHAPTER_ARRAYS * 4 + 16 + 16 + 4 + 1 + 4 + 8;
const CHUNK_ROW_FIXED_BYTES: usize = CHUNK_ARRAYS * 4 + 16 + 16 + 4;

/// Returns trimmed, non-empty overlapping windows that borrow `content`.
fn split_chapter_content(mut content: &str) -> impl Iterator<Item = &str> {
    let ascii = content.is_ascii();
    let width = move |text: &str, count: usize| {
        if ascii || text.len() <= count {
            return count.min(text.len());
        }
        let mut chars = text.chars();
        chars.nth(count - 1);
        text.len() - chars.as_str().len()
    };

    std::iter::from_fn(move || {
        if content.is_empty() {
            return None;
        }
        let stride = width(content, CHUNK_CHARS - CHUNK_OVERLAP_CHARS);
        let end = stride + width(&content[stride..], CHUNK_OVERLAP_CHARS);
        let window = &content[..end];
        content = if end == content.len() {
            ""
        } else {
            &content[stride..]
        };
        Some(window.trim())
    })
    .filter(|window| !window.is_empty())
}

struct ChunkRow<'a> {
    chapter_id: Uuid,
    chunk_index: i32,
    content: &'a str,
}

/// Splits one chapter and numbers its kept windows from zero.
fn chapter_chunk_rows(chapter: &Chapter) -> impl Iterator<Item = (ChunkRow<'_>, usize)> {
    split_chapter_content(&chapter.content)
        .enumerate()
        .map(move |(chunk_index, content)| {
            let row = ChunkRow {
                chapter_id: chapter.id,
                chunk_index: chunk_index as i32,
                content,
            };
            (row, CHUNK_ROW_FIXED_BYTES + content.len())
        })
}

fn chapter_row(chapter: &Chapter) -> (&Chapter, usize) {
    let optional = [
        chapter.title.as_deref(),
        chapter.summary.as_deref(),
        chapter.key_node_description.as_deref(),
    ];
    let bytes = CHAPTER_ROW_FIXED_BYTES
        + chapter.content.len()
        + optional.into_iter().flatten().map(str::len).sum::<usize>();
    (chapter, bytes)
}

/// Rows for one bounded statement.
struct Batch<T> {
    rows: Vec<T>,
    bytes: usize,
    max_rows: usize,
    max_row_bytes: usize,
}

impl<T> Batch<T> {
    fn new(max_rows: usize, array_count: usize) -> Self {
        Self {
            rows: Vec::new(),
            bytes: 0,
            max_rows,
            max_row_bytes: BATCH_BYTES - array_count * ARRAY_HEADER_BYTES,
        }
    }

    /// Adds a row. Returns the earlier rows when the row would exceed either
    /// limit. An oversized row forms a batch alone.
    fn push(&mut self, row: T, bytes: usize) -> Option<Vec<T>> {
        let full = !self.rows.is_empty()
            && (self.rows.len() == self.max_rows || self.bytes + bytes > self.max_row_bytes);
        let flushed = full.then(|| {
            self.bytes = 0;
            std::mem::take(&mut self.rows)
        });
        self.rows.push(row);
        self.bytes += bytes;
        flushed
    }
}

async fn insert_chapters(tx: &mut Transaction<'_, Postgres>, chapters: &[&Chapter]) -> Result<()> {
    sqlx::query(
        r#"
        INSERT INTO chapters (
            id, novel_id, chapter_number, title, content,
            summary, is_key_node, key_node_description,
            word_count, created_at
        )
        SELECT * FROM UNNEST(
            $1::UUID[], $2::UUID[], $3::INTEGER[], $4::TEXT[], $5::TEXT[],
            $6::TEXT[], $7::BOOLEAN[], $8::TEXT[], $9::INTEGER[], $10::TIMESTAMPTZ[]
        )
        "#,
    )
    .bind(chapters.iter().map(|c| c.id).collect::<Vec<_>>())
    .bind(chapters.iter().map(|c| c.novel_id).collect::<Vec<_>>())
    .bind(
        chapters
            .iter()
            .map(|c| c.chapter_number)
            .collect::<Vec<_>>(),
    )
    .bind(
        chapters
            .iter()
            .map(|c| c.title.as_deref())
            .collect::<Vec<_>>(),
    )
    .bind(
        chapters
            .iter()
            .map(|c| c.content.as_str())
            .collect::<Vec<_>>(),
    )
    .bind(
        chapters
            .iter()
            .map(|c| c.summary.as_deref())
            .collect::<Vec<_>>(),
    )
    .bind(chapters.iter().map(|c| c.is_key_node).collect::<Vec<_>>())
    .bind(
        chapters
            .iter()
            .map(|c| c.key_node_description.as_deref())
            .collect::<Vec<_>>(),
    )
    .bind(
        chapters
            .iter()
            .map(|c| c.word_count() as i32)
            .collect::<Vec<_>>(),
    )
    .bind(chapters.iter().map(|c| c.created_at).collect::<Vec<_>>())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn insert_chunks(tx: &mut Transaction<'_, Postgres>, chunks: &[ChunkRow<'_>]) -> Result<()> {
    sqlx::query(
        r#"
        INSERT INTO chapter_chunks (id, chapter_id, chunk_index, content)
        SELECT * FROM UNNEST($1::UUID[], $2::UUID[], $3::INTEGER[], $4::TEXT[])
        "#,
    )
    .bind(chunks.iter().map(|_| Uuid::new_v4()).collect::<Vec<_>>())
    .bind(chunks.iter().map(|c| c.chapter_id).collect::<Vec<_>>())
    .bind(chunks.iter().map(|c| c.chunk_index).collect::<Vec<_>>())
    .bind(chunks.iter().map(|c| c.content).collect::<Vec<_>>())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

fn lore_search_terms(query: &str) -> Vec<String> {
    const MAX_TERMS: usize = 32;
    let mut terms = Vec::new();

    for token in query.split_whitespace() {
        let cleaned: String = token
            .chars()
            .filter(|character| character.is_alphanumeric())
            .collect();
        if cleaned.chars().count() < 2 {
            continue;
        }
        let normalized = cleaned.to_lowercase();
        if !terms.contains(&normalized) {
            terms.push(normalized);
        }
        if terms.len() == MAX_TERMS {
            break;
        }

        if !cleaned.is_ascii() {
            let chars: Vec<char> = cleaned.chars().collect();
            for pair in chars.windows(2) {
                let term: String = pair.iter().collect();
                if !terms.contains(&term) {
                    terms.push(term);
                }
                if terms.len() == MAX_TERMS {
                    return terms;
                }
            }
        }
    }

    terms
}

impl From<ChapterRow> for Chapter {
    fn from(r: ChapterRow) -> Self {
        Chapter {
            id: r.id,
            novel_id: r.novel_id,
            chapter_number: r.chapter_number,
            title: r.title,
            content: r.content,
            summary: r.summary,
            is_key_node: r.is_key_node,
            key_node_description: r.key_node_description,
            created_at: r.created_at,
        }
    }
}

pub struct ChapterPgRepository {
    pool: PgPool,
}

/// Inserts new chapters and their lore chunks with bounded statements.
///
/// Chapter IDs must be new: a repeated ID fails with `23505`. Fenced replacement
/// deletes the old chapters first, and their chunks cascade. A failed statement
/// fails the caller's transaction. No batch is retried.
pub(crate) async fn save_batch_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    chapters: &[Chapter],
) -> Result<()> {
    let mut batch = Batch::new(CHAPTER_BATCH_ROWS, CHAPTER_ARRAYS);
    for chapter in chapters {
        let (row, bytes) = chapter_row(chapter);
        if let Some(full) = batch.push(row, bytes) {
            insert_chapters(tx, &full).await?;
        }
    }
    if !batch.rows.is_empty() {
        insert_chapters(tx, &batch.rows).await?;
    }
    // The chunk foreign key is checked immediately, so chunks follow their chapters.
    let mut batch = Batch::new(CHUNK_BATCH_ROWS, CHUNK_ARRAYS);
    for chapter in chapters {
        for (row, bytes) in chapter_chunk_rows(chapter) {
            if let Some(full) = batch.push(row, bytes) {
                insert_chunks(tx, &full).await?;
            }
        }
    }
    if !batch.rows.is_empty() {
        insert_chunks(tx, &batch.rows).await?;
    }
    Ok(())
}

impl ChapterPgRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ChapterRepository for ChapterPgRepository {
    async fn replace_import_nodes(
        &self,
        novel_id: Uuid,
        attempt: i64,
        nodes: &[(i32, String)],
    ) -> Result<bool> {
        let chapter_numbers = nodes
            .iter()
            .map(|(chapter_number, _)| *chapter_number)
            .collect::<HashSet<_>>();
        ensure!(
            chapter_numbers.len() == nodes.len()
                && nodes.iter().all(|(chapter_number, description)| {
                    *chapter_number >= 1
                        && !description.trim().is_empty()
                        && description.chars().count() <= 1_000
                        && !description.chars().any(char::is_control)
                }),
            "import narrative nodes are invalid"
        );

        let mut transaction = self.pool.begin().await?;
        let fenced = sqlx::query_scalar::<_, bool>(
            "SELECT TRUE FROM novel_import_jobs \
             WHERE novel_id = $1 AND attempt = $2 AND status = 'in_progress' \
               AND stage = 'chapters' \
             FOR UPDATE",
        )
        .bind(novel_id)
        .bind(attempt)
        .fetch_optional(&mut *transaction)
        .await?
        .unwrap_or(false);
        if !fenced {
            return Ok(false);
        }

        sqlx::query(
            "UPDATE chapters SET is_key_node = FALSE, key_node_description = NULL \
             WHERE novel_id = $1",
        )
        .bind(novel_id)
        .execute(&mut *transaction)
        .await?;
        for (chapter_number, description) in nodes {
            let result = sqlx::query(
                "UPDATE chapters SET is_key_node = TRUE, key_node_description = $3 \
                 WHERE novel_id = $1 AND chapter_number = $2",
            )
            .bind(novel_id)
            .bind(chapter_number)
            .bind(description)
            .execute(&mut *transaction)
            .await?;
            ensure!(
                result.rows_affected() == 1,
                "import narrative node references a missing chapter"
            );
        }
        transaction.commit().await?;
        Ok(true)
    }

    async fn find_by_novel(&self, novel_id: Uuid) -> Result<Vec<Chapter>> {
        let rows = sqlx::query_as::<_, ChapterRow>(
            "SELECT * FROM chapters WHERE novel_id = $1 ORDER BY chapter_number ASC",
        )
        .bind(novel_id)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.into_iter().map(Chapter::from).collect())
    }

    async fn find_by_number(&self, novel_id: Uuid, number: i32) -> Result<Option<Chapter>> {
        let row = sqlx::query_as::<_, ChapterRow>(
            "SELECT * FROM chapters WHERE novel_id = $1 AND chapter_number = $2",
        )
        .bind(novel_id)
        .bind(number)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(Chapter::from))
    }

    async fn find_by_numbers(&self, novel_id: Uuid, numbers: &[i32]) -> Result<Vec<Chapter>> {
        if numbers.is_empty() {
            return Ok(Vec::new());
        }

        let rows = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            sqlx::query_as::<_, ChapterRow>(
                "SELECT * FROM chapters WHERE novel_id = $1 AND chapter_number = ANY($2)",
            )
            .bind(novel_id)
            .bind(numbers)
            .fetch_all(&self.pool),
        )
        .await
        .context("chapter evidence read deadline exceeded")??;

        Ok(rows.into_iter().map(Chapter::from).collect())
    }

    async fn search_lore(
        &self,
        novel_id: Uuid,
        max_chapter: i32,
        query: &str,
        limit: usize,
    ) -> Result<Vec<LoreExcerpt>> {
        let terms = lore_search_terms(query);
        // In the PostgreSQL 18.6 trial, OFFSET 0 kept the score filter outside ranked.
        let rows = sqlx::query_as::<_, LoreExcerptRow>(
            r#"
            WITH ranked AS (
                SELECT
                    chapter.chapter_number,
                    chapter.title,
                    chunk.content,
                    GREATEST(
                        similarity(chunk.content, $3),
                        word_similarity($3, chunk.content),
                        similarity(COALESCE(chapter.title, ''), $3),
                        COALESCE((
                            SELECT COUNT(*)::REAL
                                / LEAST(GREATEST(cardinality($4), 1), 8)::REAL
                            FROM unnest($4::TEXT[]) AS search_term(value)
                            WHERE position(
                                lower(search_term.value) IN lower(COALESCE(chapter.title, '') || ' ' || chunk.content)
                            ) > 0
                        ), 0)
                    )::REAL AS score
                FROM chapter_chunks AS chunk
                JOIN chapters AS chapter ON chapter.id = chunk.chapter_id
                WHERE chapter.novel_id = $1
                  AND chapter.chapter_number BETWEEN 1 AND $2
                  OFFSET 0
            )
            SELECT chapter_number, title, content, score
            FROM ranked
            WHERE score >= $5
            ORDER BY score DESC, chapter_number DESC
            LIMIT $6
            "#,
        )
        .bind(novel_id)
        .bind(max_chapter)
        .bind(query)
        .bind(terms)
        .bind(MIN_LORE_SCORE)
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.into_iter().map(LoreExcerpt::from).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chapter_chunks_are_unicode_safe_and_overlap() {
        let content = "界".repeat(CHUNK_CHARS + 10);
        let chunks: Vec<_> = split_chapter_content(&content).collect();

        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0].chars().count(), CHUNK_CHARS);
        assert_eq!(chunks[1].chars().count(), CHUNK_OVERLAP_CHARS + 10);
        assert_eq!(
            chunks[0]
                .chars()
                .skip(CHUNK_CHARS - CHUNK_OVERLAP_CHARS)
                .collect::<String>(),
            chunks[1]
                .chars()
                .take(CHUNK_OVERLAP_CHARS)
                .collect::<String>()
        );
    }

    #[test]
    fn chapter_chunk_rows_match_scalar_reference() {
        let lengths = [
            0, 1, 150, 1049, 1050, 1051, 1199, 1200, 1201, 2249, 2250, 2251, 4400,
        ];
        let mixed = [' ', 'a', 'é', '界', '🦊', '\t', '\u{3000}', '\n'];
        for length in lengths {
            for shape in 0..5 {
                let content = (0..length)
                    .map(|index| match shape {
                        0 => mixed[index % mixed.len()],
                        1 => [' ', '\t', '\u{3000}'][index % 3],
                        2 if index < 1200 || (1300..3500).contains(&index) => '\u{3000}',
                        2 => '界',
                        3 if index == 0 || index + 1 == length => '🦊',
                        4 => ['x', ' ', '\t', 'y'][index % 4],
                        _ => ' ',
                    })
                    .collect();
                let chapter = Chapter::new(Uuid::nil(), 1, None, content);
                let scalars = chapter.content.chars().collect::<Vec<_>>();
                let last_start = scalars.len().saturating_sub(1200).div_ceil(1050) * 1050;
                let expected = (0..=last_start)
                    .step_by(1050)
                    .map(|start| {
                        scalars[start..(start + 1200).min(scalars.len())]
                            .iter()
                            .collect::<String>()
                            .trim()
                            .to_owned()
                    })
                    .filter(|window| !window.is_empty())
                    .enumerate()
                    .map(|(index, window)| {
                        let bytes = 52 + window.len();
                        (chapter.id, index as i32, window, bytes)
                    })
                    .collect::<Vec<_>>();
                let actual = chapter_chunk_rows(&chapter)
                    .map(|(row, bytes)| {
                        (
                            row.chapter_id,
                            row.chunk_index,
                            row.content.to_owned(),
                            bytes,
                        )
                    })
                    .collect::<Vec<_>>();
                assert_eq!(actual, expected, "length {length}, shape {shape}");
            }
        }
    }

    /// Drives `Batch` the way the writer does.
    fn batches<T>(
        rows: impl IntoIterator<Item = (T, usize)>,
        max_rows: usize,
        array_count: usize,
    ) -> Vec<Vec<T>> {
        let mut batch = Batch::new(max_rows, array_count);
        let mut batches = Vec::new();
        for (row, bytes) in rows {
            batches.extend(batch.push(row, bytes));
        }
        if !batch.rows.is_empty() {
            batches.push(batch.rows);
        }
        batches
    }

    fn batch_lengths(sizes: &[usize], max_rows: usize, array_count: usize) -> Vec<usize> {
        batches(
            sizes.iter().map(|size| (*size, *size)),
            max_rows,
            array_count,
        )
        .iter()
        .map(Vec::len)
        .collect()
    }

    #[test]
    fn batches_flush_at_the_row_limits_and_keep_row_order() {
        let rows = batches(
            (0..129).map(|row| (row, 1)),
            CHAPTER_BATCH_ROWS,
            CHAPTER_ARRAYS,
        );
        assert_eq!(rows.iter().map(Vec::len).collect::<Vec<_>>(), [128, 1]);
        assert_eq!(rows.concat(), (0..129).collect::<Vec<_>>());
        assert_eq!(
            batch_lengths(&[1; 513], CHUNK_BATCH_ROWS, CHUNK_ARRAYS),
            [512, 1]
        );
    }

    #[test]
    fn batch_byte_limits_include_every_array_header() {
        for (max_rows, array_count, header_bytes) in [
            (CHAPTER_BATCH_ROWS, CHAPTER_ARRAYS, 200),
            (CHUNK_BATCH_ROWS, CHUNK_ARRAYS, 80),
        ] {
            let exact = BATCH_BYTES - header_bytes;
            assert_eq!(
                batch_lengths(&[1, exact - 1, 1, exact - 1], max_rows, array_count),
                [2, 2]
            );
            assert_eq!(
                batch_lengths(&[1, exact, 1], max_rows, array_count),
                [1, 1, 1]
            );
        }
        for (row_cap, arrays, headers) in [(128, CHAPTER_ARRAYS, 200), (512, CHUNK_ARRAYS, 80)] {
            let exact = (1_usize << 20) - headers;
            for oversize_first in [false, true] {
                for adjustment in [-1, 0, 1] {
                    let close = exact.checked_add_signed(adjustment).unwrap();
                    let mut sizes = vec![1; row_cap + 1];
                    sizes.extend([close - 1, exact + 1, 1, exact - 1]);
                    let mut expected = vec![row_cap];
                    if adjustment <= 0 {
                        expected.push(2);
                    } else {
                        expected.extend([1, 1]);
                    }
                    expected.extend([1, 2]);
                    if oversize_first {
                        sizes.insert(0, exact + 1);
                        expected.insert(0, 1);
                    }
                    let batches = batches(sizes.iter().copied().enumerate(), row_cap, arrays);
                    assert_eq!(batches.iter().map(Vec::len).collect::<Vec<_>>(), expected);
                    assert_eq!(batches.concat(), (0..sizes.len()).collect::<Vec<_>>());
                }
            }
        }
        // A chapter with one byte more than the statement budget still goes alone.
        assert_eq!(
            batch_lengths(
                &[1, BATCH_BYTES - 199, 1],
                CHAPTER_BATCH_ROWS,
                CHAPTER_ARRAYS
            ),
            [1, 1, 1]
        );
    }

    #[test]
    fn chunk_indexes_restart_per_chapter_and_skip_blank_windows() {
        let content = format!("{}{}end", "港口".repeat(50), " \n\u{3000}".repeat(1_000));
        let chapters = [
            Chapter::new(Uuid::nil(), 1, None, content),
            Chapter::new(Uuid::nil(), 2, None, "next".into()),
        ];
        let rows = chapters
            .iter()
            .flat_map(chapter_chunk_rows)
            .map(|(row, _)| (row.chapter_id, row.chunk_index, row.content))
            .collect::<Vec<_>>();
        assert_eq!(rows.iter().map(|row| row.1).collect::<Vec<_>>(), [0, 1, 0]);
        assert_eq!(rows[1], (chapters[0].id, 1, "end"));
        assert_eq!(rows[2], (chapters[1].id, 0, "next"));
    }

    #[test]
    fn issue_690_fixture_needs_at_most_48_writer_statements() {
        use crate::domain::services::novel_parser::NovelParserService;
        use std::fmt::Write as _;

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
        assert_eq!(text.len(), 4_191_643);
        let chapters = NovelParserService::parse_chapters(Uuid::nil(), &text).unwrap();
        let chapter_statements = batches(
            chapters.iter().map(chapter_row),
            CHAPTER_BATCH_ROWS,
            CHAPTER_ARRAYS,
        )
        .len();
        let chunk_count = chapters.iter().flat_map(chapter_chunk_rows).count();
        let chunk_statements = batches(
            chapters.iter().flat_map(chapter_chunk_rows),
            CHUNK_BATCH_ROWS,
            CHUNK_ARRAYS,
        )
        .len();
        assert_eq!((chapters.len(), chunk_count), (400, 4_001));
        // Per-row writes used 400 + 400 + 4,001 = 4,801 statements.
        assert!(chapter_statements + chunk_statements <= 48);
    }

    #[test]
    fn lore_search_keeps_the_first_32_distinct_candidates() {
        fn expected(query: &str) -> Vec<String> {
            let candidates = query.split_whitespace().flat_map(|word| {
                let cleaned: String = word.chars().filter(|c| c.is_alphanumeric()).collect();
                let mut candidates = Vec::new();
                if cleaned.chars().count() >= 2 {
                    candidates.push(cleaned.to_lowercase());
                    if !cleaned.is_ascii() {
                        candidates.extend(
                            cleaned
                                .chars()
                                .zip(cleaned.chars().skip(1))
                                .map(|(left, right)| String::from_iter([left, right])),
                        );
                    }
                }
                candidates
            });
            let mut seen = std::collections::HashSet::new();
            candidates
                .filter(|term| seen.insert(term.clone()))
                .take(32)
                .collect()
        }

        let mut queries = Vec::new();
        for count in [0, 28, 29, 30, 31, 32, 33] {
            for tail in [
                "蛇怪山",
                "蛇怪 蛇怪山",
                "İb ÉA Ωq",
                "é e a! ÉA éa? a―b AB",
                "蛇 蛇怪！蛇怪 湖山 水山 蛇怪山",
            ] {
                let prefix = (0..count).map(|n| format!("{n:02} ")).collect::<String>();
                queries.push(prefix + tail);
            }
        }
        let cjk = |range: std::ops::Range<u32>| {
            range
                .map(|n| char::from_u32(0x4e00 + n).unwrap())
                .collect::<String>()
        };
        let long = format!("{} {}", cjk(0..31), cjk(31..999));
        assert_eq!(long.chars().count(), 1_000);
        queries.push(long);

        let mismatches: Vec<_> = queries
            .iter()
            .enumerate()
            .filter_map(|(index, query)| {
                let actual = lore_search_terms(query);
                let expected = expected(query);
                (actual != expected)
                    .then(|| (index, query.chars().count(), actual.len(), expected.len()))
            })
            .collect();
        assert!(
            mismatches.is_empty(),
            "(case, query scalars, actual terms, expected terms): {mismatches:?}"
        );
    }

    #[test]
    fn chinese_lore_queries_keep_entity_bigrams() {
        let terms = lore_search_terms("蛇怪在哪里？");

        assert!(terms.iter().any(|term| term == "蛇怪"));
        assert!(!terms.iter().any(|term| term.contains('？')));
    }
}
