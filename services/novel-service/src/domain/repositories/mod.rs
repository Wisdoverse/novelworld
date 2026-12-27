use anyhow::Result;
use async_trait::async_trait;
use std::collections::BTreeMap;
use uuid::Uuid;

use crate::domain::entities::{
    canon_story_model::CanonStoryModel, chapter::Chapter, character::Character,
    game_rule_template::GameRuleTemplate, novel::Novel,
};
use crate::domain::services::series_matching::BookClues;
use crate::domain::value_objects::{DeviationMode, ImportStage};

/// `import-provider-budget-v1` (docs/LLM_PROVIDERS.md#import-provider-budget): a job must not be
/// claimed more than three times. Enforced by the persistence adapter at the
/// claim boundary.
pub const MAX_IMPORT_ATTEMPTS: i64 = 3;
/// Public, actionable guidance stored on the Novel when the attempt ceiling
/// is reached; the retry endpoint surfaces it without an application provider
/// dispatch.
pub const IMPORT_BUDGET_EXHAUSTED_MESSAGE: &str =
    "Import provider budget exhausted; re-upload the source";
// ponytail: terminal three-attempt budget; add an operator retry workflow only
// when real support cases justify more provider-facing state and UI.
pub const MAX_GAME_RULE_GENERATION_ATTEMPTS: i64 = 3;

#[async_trait]
pub trait WorldSeriesRepository: Send + Sync {
    /// None means the acting user does not own this series; absent consent is false.
    async fn contribution(&self, user_id: Uuid, series_id: Uuid) -> Result<Option<bool>>;
    /// Idempotent, owner-locked consent change; false means no authorized series.
    async fn set_contribution(&self, user_id: Uuid, series_id: Uuid, enabled: bool)
        -> Result<bool>;
    /// Live consensus, projected only onto the recipient's own Ready shelf and series.
    async fn community_candidates(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
    ) -> Result<Vec<crate::domain::ports::series_matcher::SeriesMatchCandidate>>;

    async fn begin_match(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
        method: crate::domain::ports::series_matcher::SeriesMatchMethod,
        evidence_key: &str,
        check_only: bool,
    ) -> Result<crate::domain::ports::series_matcher::BeginSeriesMatch>;
    async fn complete_match(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
        method: crate::domain::ports::series_matcher::SeriesMatchMethod,
        evidence_key: &str,
        token: Uuid,
        result: &crate::domain::ports::series_matcher::SeriesSuggestion,
    ) -> Result<bool>;
    /// Atomically create and associate a series; freeze a source template when supplied.
    async fn create(
        &self,
        user_id: Uuid,
        series: &crate::domain::entities::world_series::WorldSeries,
    ) -> Result<CreateWorldSeriesResult>;
    /// Confirm a pending background once; an exact retry is idempotent.
    async fn confirm_background(
        &self,
        user_id: Uuid,
        series_id: Uuid,
        background: &str,
    ) -> Result<ConfirmWorldSeriesBackgroundResult>;
    /// Bind a pending series to the exact currently Ready source template once.
    async fn bind_ready_source(
        &self,
        user_id: Uuid,
        series_id: Uuid,
    ) -> Result<Option<crate::domain::entities::world_series::WorldSeries>>;
    async fn list(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<crate::domain::entities::world_series::WorldSeries>>;
    /// Owner-scoped book-to-series associations for advisory candidate grouping.
    async fn memberships(&self, user_id: Uuid) -> Result<Vec<(Uuid, Uuid)>>;
    /// Bounded, owner-scoped members of one confirmed series, source first.
    async fn member_novels(
        &self,
        user_id: Uuid,
        series_id: Uuid,
        limit: usize,
    ) -> Result<Vec<Uuid>>;
    async fn find(
        &self,
        user_id: Uuid,
        series_id: Uuid,
    ) -> Result<Option<crate::domain::entities::world_series::WorldSeries>>;
    async fn find_for_novel(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
    ) -> Result<Option<crate::domain::entities::world_series::WorldSeries>>;
    /// Target shelf authorization, readiness and series ownership are atomic.
    async fn associate(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
        series_id: Option<Uuid>,
    ) -> Result<bool>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreateWorldSeriesResult {
    Created,
    SourceUnavailable,
    SourceAlreadyAssociated,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfirmWorldSeriesBackgroundResult {
    Confirmed(Box<crate::domain::entities::world_series::WorldSeries>),
    NotFound,
    Conflict,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportClaim {
    pub novel_id: Uuid,
    pub user_id: Uuid,
    pub stage: ImportStage,
    pub attempt: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoverableImport {
    pub novel_id: Uuid,
    pub user_id: Uuid,
}

/// Current retained jobs, not a registered journey cohort or completion rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportJobCounts {
    pub pending: i64,
    pub in_progress: i64,
    pub failed: i64,
    pub completed: i64,
    /// Whole database-clock seconds since the oldest retained job was created.
    /// An empty state has zero age. Retry and reclaim do not reset the origin.
    pub pending_oldest_age_seconds: i64,
    pub in_progress_oldest_age_seconds: i64,
    pub failed_oldest_age_seconds: i64,
}

#[async_trait]
pub trait NovelRepository: Send + Sync {
    async fn create_import(&self, novel: &Novel, chapters: &[Chapter]) -> Result<()>;
    /// Atomically accept multiple independent Novel aggregates and their
    /// durable import jobs. An empty chapter list denotes a retained-source
    /// import; every other item must contain importable chapters.
    async fn create_import_batch(&self, imports: &[(Novel, Vec<Chapter>)]) -> Result<()>;
    /// Commit a Novel plus a stage-`source` job without chapters. Only used
    /// when source retention is enabled; the claimed worker rebuilds chapters
    /// from the retained object before any provider work.
    async fn create_source_import(&self, novel: &Novel) -> Result<()>;
    async fn claim_import(&self, novel_id: Uuid, user_id: Uuid) -> Result<Option<ImportClaim>>;
    async fn recoverable_imports(&self, limit: i64) -> Result<Vec<RecoverableImport>>;
    /// Bounded read-only observation; unavailable admission or data is an error,
    /// never an empty snapshot. Cancellation does not restore admission.
    async fn observe_import_jobs(&self) -> Result<ImportJobCounts>;
    async fn renew_import(&self, novel_id: Uuid, attempt: i64) -> Result<bool>;
    /// Atomically replace the novel's chapters before enrichment, fenced by
    /// `(novel_id, attempt)`. A `source` job advances to `chapters`; an
    /// existing `chapters` job stays there while boundary repair is applied.
    async fn replace_import_chapters(
        &self,
        novel_id: Uuid,
        attempt: i64,
        chapters: &[Chapter],
    ) -> Result<bool>;
    async fn record_import_enrichment(
        &self,
        novel_id: Uuid,
        attempt: i64,
        total_chapters: i32,
        world_summary: &str,
        genre: &str,
    ) -> Result<bool>;
    async fn complete_import(&self, novel_id: Uuid, attempt: i64) -> Result<bool>;
    async fn fail_import(
        &self,
        novel_id: Uuid,
        attempt: i64,
        failure_code: &str,
        public_error: &str,
    ) -> Result<bool>;
    async fn find_by_id(&self, id: Uuid) -> Result<Option<Novel>>;
    async fn find_for_user(&self, user_id: Uuid, novel_id: Uuid) -> Result<Option<Novel>>;
    async fn find_by_user(&self, user_id: Uuid) -> Result<Vec<Novel>>;
    /// Ready shelf books for private series matching, in stable shelf order.
    /// The caller requests one extra row to detect an overlarge corpus.
    async fn find_ready_for_series(
        &self,
        user_id: Uuid,
        exclude_novel_id: Uuid,
        limit: i64,
    ) -> Result<Vec<Novel>>;
    async fn find_catalog(&self) -> Result<Vec<Novel>>;
    async fn attach_to_user(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
        deviation_mode: DeviationMode,
    ) -> Result<bool>;
    async fn detach_from_user(&self, user_id: Uuid, novel_id: Uuid) -> Result<bool>;
}

#[derive(Debug, Clone)]
pub struct PendingSourceFileDeletion {
    pub object_key: String,
    pub attempts: i32,
    /// Opaque fencing token for this cleanup claim. Completion and retry from
    /// an older worker must not consume a requeued or newly claimed intent.
    pub claim_token: String,
}

#[async_trait]
pub trait SourceFileDeletionRepository: Send + Sync {
    /// Reserve a newly uploaded object until the accepting Novel transaction
    /// consumes the reservation. Cleanup may claim it only after `not_before`.
    async fn reserve_upload(&self, object_key: &str, not_before: DateTime<Utc>) -> Result<()>;
    /// Restore a due deletion intent after an upload completed but the Novel
    /// transaction could not consume its reservation. This must replace any
    /// stale cleanup claim so a late upload cannot become orphaned.
    async fn enqueue_cleanup(&self, object_key: &str, not_before: DateTime<Utc>) -> Result<()>;
    async fn due(&self, limit: i64) -> Result<Vec<PendingSourceFileDeletion>>;
    async fn complete(&self, object_key: &str, claim_token: &str) -> Result<()>;
    async fn retry(
        &self,
        object_key: &str,
        claim_token: &str,
        error: &str,
        not_before: DateTime<Utc>,
    ) -> Result<()>;
}

pub struct CanonExtractionCheckpoint<'a> {
    pub novel_id: Uuid,
    pub model_version: i32,
    pub prompt_version: &'a str,
    pub chapter_number: i32,
    pub chunk_index: i32,
    pub is_final: bool,
    pub source_content: &'a str,
    pub extraction_json: &'a str,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BeginGameRuleGeneration {
    Acquired { attempt: i64 },
    Ready(GameRuleTemplate),
    InProgress { retry_after_seconds: u64 },
    Exhausted,
}

#[async_trait]
pub trait CanonStoryModelRepository: Send + Sync {
    async fn find_import_checkpoint(
        &self,
        novel_id: Uuid,
        model_version: i32,
        prompt_version: &str,
        chapter_number: i32,
        chunk_index: i32,
        source_content: &str,
    ) -> Result<Option<String>>;
    async fn save_import_checkpoint(
        &self,
        checkpoint: CanonExtractionCheckpoint<'_>,
        attempt: i64,
    ) -> Result<bool>;
    async fn insert_import(&self, model: &CanonStoryModel, attempt: i64) -> Result<bool>;
    async fn find_version(
        &self,
        novel_id: Uuid,
        model_version: i32,
    ) -> Result<Option<CanonStoryModel>>;
    async fn find_latest(&self, novel_id: Uuid) -> Result<Option<CanonStoryModel>>;
    /// Latest Canon clues for the authorized IDs, including empty entries for missing models.
    async fn find_series_clues(&self, novel_ids: &[Uuid]) -> Result<BTreeMap<Uuid, BookClues>>;
    async fn begin_game_rule_generation(
        &self,
        novel_id: Uuid,
        canon_model_version: i32,
        prompt_version: &str,
    ) -> Result<BeginGameRuleGeneration>;
    async fn renew_game_rule_generation(
        &self,
        novel_id: Uuid,
        canon_model_version: i32,
        prompt_version: &str,
        attempt: i64,
    ) -> Result<bool>;
    async fn complete_game_rule_generation(
        &self,
        template: &GameRuleTemplate,
        attempt: i64,
    ) -> Result<bool>;
    async fn fail_game_rule_generation(
        &self,
        novel_id: Uuid,
        canon_model_version: i32,
        prompt_version: &str,
        attempt: i64,
        failure_code: &str,
    ) -> Result<bool>;
    async fn find_game_rule_template(
        &self,
        novel_id: Uuid,
        canon_model_version: i32,
        prompt_version: &str,
    ) -> Result<Option<GameRuleTemplate>>;
}

#[async_trait]
pub trait ChapterRepository: Send + Sync {
    async fn replace_import_nodes(
        &self,
        novel_id: Uuid,
        attempt: i64,
        nodes: &[(i32, String)],
    ) -> Result<bool>;
    async fn find_by_novel(&self, novel_id: Uuid) -> Result<Vec<Chapter>>;
    async fn find_by_number(&self, novel_id: Uuid, number: i32) -> Result<Option<Chapter>>;
    /// Return the existing chapters for these numbers within one novel.
    async fn find_by_numbers(&self, novel_id: Uuid, numbers: &[i32]) -> Result<Vec<Chapter>>;
    async fn search_lore(
        &self,
        novel_id: Uuid,
        max_chapter: i32,
        query: &str,
        limit: usize,
    ) -> Result<Vec<LoreExcerpt>>;
}

#[derive(Debug, Clone, Copy)]
pub struct ChapterTranslationKey<'a> {
    pub chapter_id: Uuid,
    pub source_sha256: &'a [u8],
    pub profile: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BeginChapterTranslation {
    Acquired { attempt: i64 },
    Ready(String),
    InProgress { retry_after_seconds: u64 },
}

#[async_trait]
pub trait ChapterTranslationRepository: Send + Sync {
    async fn find_ready(&self, key: ChapterTranslationKey<'_>) -> Result<Option<String>>;
    async fn begin(&self, key: ChapterTranslationKey<'_>) -> Result<BeginChapterTranslation>;
    async fn complete(
        &self,
        key: ChapterTranslationKey<'_>,
        attempt: i64,
        translated_content: &str,
    ) -> Result<bool>;
    async fn fail(
        &self,
        key: ChapterTranslationKey<'_>,
        attempt: i64,
        failure_code: &str,
    ) -> Result<bool>;
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LoreExcerpt {
    pub chapter_number: i32,
    pub title: Option<String>,
    pub content: String,
    pub score: f32,
}

#[async_trait]
pub trait CharacterRepository: Send + Sync {
    async fn replace_import(
        &self,
        novel_id: Uuid,
        attempt: i64,
        characters: &[Character],
        relationships: &[CharacterRelationshipRecord],
    ) -> Result<bool>;
    async fn find_by_novel(&self, novel_id: Uuid) -> Result<Vec<Character>>;
    async fn find_by_id(&self, id: Uuid) -> Result<Option<Character>>;
    async fn set_avatar(&self, character_id: Uuid, avatar_url: &str) -> Result<()>;
    async fn find_relationships(&self, novel_id: Uuid) -> Result<Vec<CharacterRelationshipRecord>>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CharacterRelationshipRecord {
    pub id: Uuid,
    pub novel_id: Uuid,
    pub from_character_id: Uuid,
    pub to_character_id: Uuid,
    pub relationship_type: String,
    pub description: Option<String>,
    pub strength: i32,
}

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadingProgressRecord {
    pub id: Uuid,
    pub user_id: Uuid,
    pub novel_id: Uuid,
    pub current_chapter: i32,
    pub reader_identity: Option<String>,
    pub reader_identity_type: String,
    pub reader_character_id: Option<Uuid>,
    pub deviation_mode: String,
    pub last_read_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

#[async_trait]
pub trait ReadingProgressRepository: Send + Sync {
    async fn get(&self, user_id: Uuid, novel_id: Uuid) -> Result<Option<ReadingProgressRecord>>;
    async fn get_or_create(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
        deviation_mode: &str,
    ) -> Result<ReadingProgressRecord>;
    async fn update_chapter(&self, user_id: Uuid, novel_id: Uuid, chapter: i32) -> Result<()>;
    async fn advance_chapter(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
        chapter: i32,
        expected_current_chapter: Option<i32>,
    ) -> Result<bool>;
    async fn set_identity(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
        identity_type: &str,
        identity_name: Option<&str>,
        character_id: Option<Uuid>,
    ) -> Result<()>;
}
