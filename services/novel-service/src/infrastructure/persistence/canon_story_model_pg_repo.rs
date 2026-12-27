use std::collections::{BTreeMap, HashSet};

use anyhow::{Context, Result};
use async_trait::async_trait;
use futures::TryStreamExt;
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::domain::{
    entities::{
        canon_story_model::{CanonStoryContent, CanonStoryModel},
        game_rule_template::{
            supported_novel_prompt_version, GameRuleTemplate, GAME_RULE_SCHEMA_VERSION,
        },
    },
    repositories::{
        BeginGameRuleGeneration, CanonExtractionCheckpoint, CanonStoryModelRepository,
        MAX_GAME_RULE_GENERATION_ATTEMPTS,
    },
    services::series_matching::BookClues,
};

pub struct PgCanonStoryModelRepository {
    pool: PgPool,
}

impl PgCanonStoryModelRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

async fn validate_model_source(
    transaction: &mut Transaction<'_, Postgres>,
    model: &CanonStoryModel,
) -> Result<()> {
    let novel = sqlx::query_as::<_, SourceNovelRow>(
        "SELECT status::text, total_chapters FROM novels WHERE id = $1",
    )
    .bind(model.novel_id)
    .fetch_optional(&mut **transaction)
    .await?
    .context("canon story model source novel does not exist")?;
    let chapters = sqlx::query_as::<_, ChapterSourceRow>(
        "SELECT chapter_number, content FROM chapters WHERE novel_id = $1",
    )
    .bind(model.novel_id)
    .fetch_all(&mut **transaction)
    .await?
    .into_iter()
    .map(|chapter| (chapter.chapter_number, chapter.content))
    .collect::<BTreeMap<_, _>>();
    let character_ids =
        sqlx::query_scalar::<_, Uuid>("SELECT id FROM characters WHERE novel_id = $1")
            .bind(model.novel_id)
            .fetch_all(&mut **transaction)
            .await?
            .into_iter()
            .collect::<HashSet<_>>();
    if !matches!(novel.status.as_str(), "parsing" | "ready")
        || novel.total_chapters != chapters.len() as i32
    {
        anyhow::bail!(
            "canon story models require a fully enriched novel with every chapter persisted"
        );
    }
    model
        .validate(&chapters, &character_ids)
        .context("canon story model failed source validation")
}

async fn insert_model(
    transaction: &mut Transaction<'_, Postgres>,
    model: &CanonStoryModel,
) -> Result<()> {
    sqlx::query(
        r#"INSERT INTO canon_story_models (
            id, novel_id, model_version, schema_version,
            prompt_version, content, created_at
        ) VALUES ($1, $2, $3, $4, $5, $6, $7)"#,
    )
    .bind(model.id)
    .bind(model.novel_id)
    .bind(model.model_version)
    .bind(model.schema_version)
    .bind(&model.prompt_version)
    .bind(serde_json::to_value(&model.content)?)
    .bind(model.created_at)
    .execute(&mut **transaction)
    .await?;
    Ok(())
}

#[async_trait]
impl CanonStoryModelRepository for PgCanonStoryModelRepository {
    async fn find_import_checkpoint(
        &self,
        novel_id: Uuid,
        model_version: i32,
        prompt_version: &str,
        chapter_number: i32,
        chunk_index: i32,
        source_content: &str,
    ) -> Result<Option<String>> {
        let extraction = sqlx::query_scalar::<_, serde_json::Value>(
            r#"SELECT extraction
               FROM canon_extraction_checkpoints
               WHERE novel_id = $1 AND model_version = $2
                 AND prompt_version = $3 AND chapter_number = $4
                 AND chunk_index = $5 AND source_content = $6"#,
        )
        .bind(novel_id)
        .bind(model_version)
        .bind(prompt_version)
        .bind(chapter_number)
        .bind(chunk_index)
        .bind(source_content)
        .fetch_optional(&self.pool)
        .await?;
        extraction
            .map(|value| serde_json::to_string(&value).map_err(Into::into))
            .transpose()
    }

    async fn save_import_checkpoint(
        &self,
        checkpoint: CanonExtractionCheckpoint<'_>,
        attempt: i64,
    ) -> Result<bool> {
        let extraction = serde_json::from_str::<serde_json::Value>(checkpoint.extraction_json)
            .context("canon checkpoint extraction is invalid JSON")?;
        let mut transaction = self.pool.begin().await?;
        let fenced = sqlx::query_scalar::<_, bool>(
            "SELECT TRUE FROM novel_import_jobs \
             WHERE novel_id = $1 AND attempt = $2 AND status = 'in_progress' \
               AND stage = 'enriched' \
             FOR UPDATE",
        )
        .bind(checkpoint.novel_id)
        .bind(attempt)
        .fetch_optional(&mut *transaction)
        .await?
        .unwrap_or(false);
        if !fenced {
            return Ok(false);
        }
        sqlx::query(
            r#"INSERT INTO canon_extraction_checkpoints (
                   novel_id, model_version, prompt_version, chapter_number,
                   chunk_index, is_final, source_content, extraction
               ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
               ON CONFLICT (novel_id, model_version, prompt_version, chapter_number, chunk_index)
               DO UPDATE SET is_final = EXCLUDED.is_final,
                             source_content = EXCLUDED.source_content,
                             extraction = EXCLUDED.extraction,
                             updated_at = NOW()"#,
        )
        .bind(checkpoint.novel_id)
        .bind(checkpoint.model_version)
        .bind(checkpoint.prompt_version)
        .bind(checkpoint.chapter_number)
        .bind(checkpoint.chunk_index)
        .bind(checkpoint.is_final)
        .bind(checkpoint.source_content)
        .bind(extraction)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(true)
    }

    async fn insert_import(&self, model: &CanonStoryModel, attempt: i64) -> Result<bool> {
        let mut transaction = self.pool.begin().await?;
        let fenced = sqlx::query_scalar::<_, bool>(
            "SELECT TRUE FROM novel_import_jobs \
             WHERE novel_id = $1 AND attempt = $2 AND status = 'in_progress' \
               AND stage = 'enriched' \
             FOR UPDATE",
        )
        .bind(model.novel_id)
        .bind(attempt)
        .fetch_optional(&mut *transaction)
        .await?
        .unwrap_or(false);
        if !fenced {
            return Ok(false);
        }
        validate_model_source(&mut transaction, model).await?;
        insert_model(&mut transaction, model).await?;
        sqlx::query("DELETE FROM canon_extraction_checkpoints WHERE novel_id = $1")
            .bind(model.novel_id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(true)
    }

    async fn find_version(
        &self,
        novel_id: Uuid,
        model_version: i32,
    ) -> Result<Option<CanonStoryModel>> {
        let row = sqlx::query_as::<_, CanonStoryModelRow>(
            r#"SELECT id, novel_id, model_version, schema_version,
                      prompt_version, content, created_at
               FROM canon_story_models
               WHERE novel_id = $1 AND model_version = $2"#,
        )
        .bind(novel_id)
        .bind(model_version)
        .fetch_optional(&self.pool)
        .await?;
        row.map(CanonStoryModelRow::into_domain).transpose()
    }

    async fn find_latest(&self, novel_id: Uuid) -> Result<Option<CanonStoryModel>> {
        let row = sqlx::query_as::<_, CanonStoryModelRow>(
            r#"SELECT id, novel_id, model_version, schema_version,
                      prompt_version, content, created_at
               FROM canon_story_models
               WHERE novel_id = $1
               ORDER BY model_version DESC
               LIMIT 1"#,
        )
        .bind(novel_id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(CanonStoryModelRow::into_domain).transpose()
    }

    async fn find_series_clues(&self, novel_ids: &[Uuid]) -> Result<BTreeMap<Uuid, BookClues>> {
        let mut clues = novel_ids
            .iter()
            .map(|&id| (id, BookClues::default()))
            .collect::<BTreeMap<_, _>>();
        let mut rows = sqlx::query_as::<_, CanonStoryModelRow>(
            r#"SELECT latest.*
               FROM unnest($1::uuid[]) AS scope(novel_id)
               CROSS JOIN LATERAL (
                   SELECT id, novel_id, model_version, schema_version,
                          prompt_version, content, created_at
                   FROM canon_story_models
                   WHERE novel_id = scope.novel_id
                   ORDER BY model_version DESC
                   LIMIT 1
               ) AS latest"#,
        )
        .bind(novel_ids)
        .fetch(&self.pool);
        while let Some(row) = rows.try_next().await? {
            let model = row.into_domain()?;
            clues.insert(model.novel_id, BookClues::from_model(&model));
        }
        Ok(clues)
    }

    async fn begin_game_rule_generation(
        &self,
        novel_id: Uuid,
        canon_model_version: i32,
        prompt_version: &str,
    ) -> Result<BeginGameRuleGeneration> {
        // Admission has a fixed deadline and no retry. An unknown commit
        // outcome stops before provider dispatch; a durable claim may remain.
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            anyhow::ensure!(
                supported_novel_prompt_version(prompt_version),
                "unsupported game-rule prompt"
            );
            let mut transaction = self.pool.begin().await?;
            // All prompt variants compete for one existing canon owner's lock.
            // No provider I/O occurs while this short transaction holds the lock.
            sqlx::query_scalar::<_, i32>(
                "SELECT model_version FROM canon_story_models \
             WHERE novel_id = $1 AND model_version = $2 FOR UPDATE",
            )
            .bind(novel_id)
            .bind(canon_model_version)
            .fetch_optional(&mut *transaction)
            .await?
            .context("game-rule canonical model does not exist")?;

            let ready = sqlx::query_scalar::<_, serde_json::Value>(
                "SELECT content FROM novel_game_rule_templates \
             WHERE novel_id = $1 AND canon_model_version = $2 \
             AND prompt_version = $3 AND status = 'ready'",
            )
            .bind(novel_id)
            .bind(canon_model_version)
            .bind(prompt_version)
            .fetch_optional(&mut *transaction)
            .await?;
            if let Some(content) = ready {
                let template = decode_game_rule_template(
                    content,
                    novel_id,
                    canon_model_version,
                    prompt_version,
                )?;
                transaction.commit().await?;
                return Ok(BeginGameRuleGeneration::Ready(template));
            }
            let active = sqlx::query_scalar::<_, i64>(
                r#"SELECT GREATEST(1, CEIL(EXTRACT(EPOCH FROM lease_expires_at - NOW()))::BIGINT)
               FROM novel_game_rule_templates
               WHERE novel_id = $1 AND canon_model_version = $2
                 AND status = 'generating' AND lease_expires_at > NOW()
               ORDER BY lease_expires_at DESC LIMIT 1"#,
            )
            .bind(novel_id)
            .bind(canon_model_version)
            .fetch_optional(&mut *transaction)
            .await?;
            if let Some(seconds) = active {
                transaction.commit().await?;
                return Ok(BeginGameRuleGeneration::InProgress {
                    retry_after_seconds: seconds.clamp(1, 5) as u64,
                });
            }
            let consumed = sqlx::query_scalar::<_, i64>(
                "SELECT COALESCE(SUM(attempt), 0)::BIGINT FROM novel_game_rule_templates \
             WHERE novel_id = $1 AND canon_model_version = $2",
            )
            .bind(novel_id)
            .bind(canon_model_version)
            .fetch_one(&mut *transaction)
            .await?;
            let exhausted = consumed >= MAX_GAME_RULE_GENERATION_ATTEMPTS;
            // Expired variants cannot renew or finish after a different variant
            // acquires ownership. Their consumed claims remain in the global sum.
            sqlx::query(
                r#"UPDATE novel_game_rule_templates
               SET status = 'failed', lease_expires_at = NULL,
                   failure_code = $3, updated_at = NOW()
               WHERE novel_id = $1 AND canon_model_version = $2
                 AND status = 'generating' AND lease_expires_at <= NOW()"#,
            )
            .bind(novel_id)
            .bind(canon_model_version)
            .bind(if exhausted {
                "budget_exhausted"
            } else {
                "lease_expired"
            })
            .execute(&mut *transaction)
            .await?;
            if exhausted {
                transaction.commit().await?;
                return Ok(BeginGameRuleGeneration::Exhausted);
            }
            let attempt = sqlx::query_scalar::<_, i64>(
                r#"INSERT INTO novel_game_rule_templates (
                   novel_id, canon_model_version, schema_version, prompt_version,
                   status, attempt, lease_expires_at
               ) VALUES ($1, $2, $3, $4, 'generating', 1, NOW() + INTERVAL '2 minutes')
               ON CONFLICT (novel_id, canon_model_version, prompt_version) DO UPDATE
               SET status = 'generating', attempt = novel_game_rule_templates.attempt + 1,
                   lease_expires_at = NOW() + INTERVAL '2 minutes',
                   failure_code = NULL, updated_at = NOW()
               WHERE novel_game_rule_templates.status = 'failed'
               RETURNING attempt"#,
            )
            .bind(novel_id)
            .bind(canon_model_version)
            .bind(GAME_RULE_SCHEMA_VERSION)
            .bind(prompt_version)
            .fetch_one(&mut *transaction)
            .await?;
            transaction.commit().await?;
            Ok(BeginGameRuleGeneration::Acquired { attempt })
        })
        .await
        .context("game-rule admission deadline exceeded")?
    }

    async fn renew_game_rule_generation(
        &self,
        novel_id: Uuid,
        canon_model_version: i32,
        prompt_version: &str,
        attempt: i64,
    ) -> Result<bool> {
        let result = sqlx::query(
            r#"UPDATE novel_game_rule_templates
               SET lease_expires_at = NOW() + INTERVAL '2 minutes', updated_at = NOW()
               WHERE novel_id = $1 AND canon_model_version = $2
                 AND prompt_version = $3 AND attempt = $4 AND status = 'generating'
                 AND lease_expires_at > NOW()"#,
        )
        .bind(novel_id)
        .bind(canon_model_version)
        .bind(prompt_version)
        .bind(attempt)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    async fn complete_game_rule_generation(
        &self,
        template: &GameRuleTemplate,
        attempt: i64,
    ) -> Result<bool> {
        template.validate(i32::MAX)?;
        anyhow::ensure!(
            supported_novel_prompt_version(&template.prompt_version),
            "series rules cannot consume novel generation claims"
        );
        let result = sqlx::query(
            r#"UPDATE novel_game_rule_templates
               SET status = 'ready', lease_expires_at = NULL, content = $4,
                   failure_code = NULL, completed_at = NOW(), updated_at = NOW()
               WHERE novel_id = $1 AND canon_model_version = $2
                 AND attempt = $3 AND prompt_version = $5 AND status = 'generating'
                 AND lease_expires_at > NOW()"#,
        )
        .bind(template.novel_id)
        .bind(template.canon_model_version)
        .bind(attempt)
        .bind(serde_json::to_value(template)?)
        .bind(&template.prompt_version)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    async fn fail_game_rule_generation(
        &self,
        novel_id: Uuid,
        canon_model_version: i32,
        prompt_version: &str,
        attempt: i64,
        failure_code: &str,
    ) -> Result<bool> {
        anyhow::ensure!(
            !failure_code.is_empty()
                && failure_code.len() <= 64
                && failure_code
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')),
            "invalid game-rule failure code"
        );
        let result = sqlx::query(
            r#"UPDATE novel_game_rule_templates
               SET status = 'failed', lease_expires_at = NULL,
                   failure_code = $5, updated_at = NOW()
               WHERE novel_id = $1 AND canon_model_version = $2
                 AND prompt_version = $3 AND attempt = $4 AND status = 'generating'
                 AND lease_expires_at > NOW()"#,
        )
        .bind(novel_id)
        .bind(canon_model_version)
        .bind(prompt_version)
        .bind(attempt)
        .bind(failure_code)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    async fn find_game_rule_template(
        &self,
        novel_id: Uuid,
        canon_model_version: i32,
        prompt_version: &str,
    ) -> Result<Option<GameRuleTemplate>> {
        let content = sqlx::query_scalar::<_, serde_json::Value>(
            r#"SELECT content
               FROM novel_game_rule_templates
               WHERE novel_id = $1 AND canon_model_version = $2 AND prompt_version = $3 AND status = 'ready'"#,
        )
        .bind(novel_id)
        .bind(canon_model_version)
        .bind(prompt_version)
        .fetch_optional(&self.pool)
        .await?;
        content
            .map(|content| {
                decode_game_rule_template(content, novel_id, canon_model_version, prompt_version)
            })
            .transpose()
    }
}

fn decode_game_rule_template(
    content: serde_json::Value,
    novel_id: Uuid,
    canon_model_version: i32,
    prompt_version: &str,
) -> Result<GameRuleTemplate> {
    let template = serde_json::from_value::<GameRuleTemplate>(content)
        .context("persisted game rule template is invalid")?;
    anyhow::ensure!(
        supported_novel_prompt_version(&template.prompt_version),
        "persisted novel template cannot be a series wrapper"
    );
    anyhow::ensure!(
        template.novel_id == novel_id
            && template.canon_model_version == canon_model_version
            && template.prompt_version == prompt_version,
        "persisted game rule template identity is invalid"
    );
    template.validate(i32::MAX)?;
    Ok(template)
}

#[derive(sqlx::FromRow)]
struct SourceNovelRow {
    status: String,
    total_chapters: i32,
}

#[derive(sqlx::FromRow)]
struct ChapterSourceRow {
    chapter_number: i32,
    content: String,
}

#[derive(sqlx::FromRow)]
struct CanonStoryModelRow {
    id: Uuid,
    novel_id: Uuid,
    model_version: i32,
    schema_version: i32,
    prompt_version: String,
    content: serde_json::Value,
    created_at: chrono::DateTime<chrono::Utc>,
}

impl CanonStoryModelRow {
    fn into_domain(self) -> Result<CanonStoryModel> {
        let content = serde_json::from_value::<CanonStoryContent>(self.content)
            .context("persisted canon story model content is invalid")?;
        Ok(CanonStoryModel {
            id: self.id,
            novel_id: self.novel_id,
            model_version: self.model_version,
            schema_version: self.schema_version,
            prompt_version: self.prompt_version,
            content,
            created_at: self.created_at,
        })
    }
}
