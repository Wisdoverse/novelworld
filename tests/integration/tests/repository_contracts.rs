mod common;

use agent_service::{
    application::handlers::{AgentCommandHandler, AgentRequestError, ChatResult},
    domain::{
        entities::memory::{ChatMessage, Memory, MemoryLayer},
        ports::{
            CharacterContextEnvelope as AgentCharacterContextEnvelope, ChatCompletion, ChatStream,
            LoreContextPort, LoreExcerpt, ReadinessProbe, ReadingContext, ReadingContextPort,
            TextSummarizer, WorldContextPort,
        },
        repositories::{
            chapter_chat_fingerprint, BeginChatTurn, CharacterCanonGrounding, CharacterInfo,
            CharacterInfoRepository, ChatRepository, ChatTurnClaim, MemoryRepository,
        },
        services::memory_manager::MemoryManager,
    },
    infrastructure::{
        cache::NoopMessageCache,
        embedding::NoopEmbeddingGenerator,
        persistence::{
            pg_chat_repo::PgChatRepository, pg_memory_repo::PgMemoryRepository, PgReadinessProbe,
        },
    },
};
use common::{connect_test_pool, db_url};
use narrative_service::domain::{
    entities::{
        game_rules::{
            resolve_action_check, ActionCheck, AdjudicationDecision,
            GameRuleTemplate as NarrativeGameRuleTemplate, PlayerRuleProfile, ResolutionMode,
        },
        narrative_node::{NarrativeChoice, NarrativeNode, WorldState, WorldStateError},
        player_entity::PlayerEntity,
        world_session::{
            CanonicalEventChange, CanonicalEventStatus, CharacterGoalRef, FactionStandingChange,
            ScheduledCanonEvent, WorldAction, WorldActionKind, WorldCharacterRef, WorldEntityRef,
            WorldEntryContext, WorldRuleRef, WorldTurnTransition, WORLD_TURN_PROMPT_VERSION,
            WORLD_TURN_SCHEMA_VERSION,
        },
    },
    repositories::{
        BeginWorldTurn, CharacterContextSnapshotRepository, ChoiceCommit, MemoryProjectionStatus,
        NarrativeNodeRepository, UserChoiceRepository, WorldStateRepository, WorldTurnClaim,
        WorldTurnRepository, WorldTurnResult, WorldTurnStatus,
    },
    services::narrative_transition::{
        NarrativeTransition, RelationshipChange, TransitionEvent, TRANSITION_PROMPT_VERSION,
        TRANSITION_SCHEMA_VERSION,
    },
};
use narrative_service::infrastructure::persistence::pg_narrative_repo::{
    PgNarrativeNodeRepository, PgUserChoiceRepository,
};
use narrative_service::infrastructure::persistence::pg_world_state_repo::PgWorldStateRepository;
use narrative_service::infrastructure::persistence::pg_world_turn_repo::PgWorldTurnRepository;
use novel_service::application::{commands::ImportNovelCommand, handlers::NovelCommandHandler};
use novel_service::domain::{
    entities::canon_story_model::{
        CanonEndingSnapshot, CanonEvent, CanonStoryContent, CanonStoryModel, SourceCitation,
        SourceEvidence, StoryArc, CANON_STORY_SCHEMA_VERSION,
    },
    entities::chapter::Chapter,
    entities::character::Character,
    entities::game_rule_template::{
        basic_attribute, GameActionKind, GameActionRule, GameAttribute, GameRuleTemplate,
        BASIC_ACTION_DESCRIPTION, BASIC_GAME_RULE_PROMPT_VERSION, GAME_RULE_PROMPT_VERSION,
    },
    entities::novel::Novel,
    ports::{ImagePort, LlmPort, NovelLlmTask, PrivacyCleanupPort, SourceFileStorage},
    repositories::{
        BeginChapterTranslation, BeginGameRuleGeneration, CanonExtractionCheckpoint,
        CanonStoryModelRepository, ChapterRepository, ChapterTranslationKey,
        ChapterTranslationRepository, CharacterRelationshipRecord, CharacterRepository,
        NovelRepository, ReadingProgressRepository, SourceFileDeletionRepository,
        IMPORT_BUDGET_EXHAUSTED_MESSAGE, MAX_IMPORT_ATTEMPTS,
    },
    services::canon_story_extractor::{
        self, CanonSourceChunk, ChunkExtraction, ExtractedArc, ExtractedEnding, ExtractedEvent,
        ExtractedEvidence, ExtractedState,
    },
    value_objects::{CharacterRole, DeviationMode, ImportStage},
};
use novel_service::infrastructure::document::EbookTextExtractor;
use novel_service::infrastructure::persistence::{
    canon_story_model_pg_repo::PgCanonStoryModelRepository, chapter_pg_repo::ChapterPgRepository,
    chapter_translation_pg_repo::PgChapterTranslationRepository,
    character_pg_repo::CharacterPgRepository, novel_pg_repo::NovelPgRepository,
    pg_progress_repo::PgReadingProgressRepository,
    source_file_deletion_pg_repo::PgSourceFileDeletionRepository,
};
use sqlx::{postgres::PgPoolOptions, Connection, PgConnection, PgPool};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};
use tokio::sync::Semaphore;
use uuid::Uuid;

struct CausalChatCharacter {
    user_id: Uuid,
    character: CharacterInfo,
}

#[async_trait::async_trait]
impl CharacterInfoRepository for CausalChatCharacter {
    async fn find_by_id(&self, id: Uuid, user_id: Uuid) -> anyhow::Result<Option<CharacterInfo>> {
        Ok((id == self.character.id && user_id == self.user_id).then(|| self.character.clone()))
    }

    async fn find_canon_grounding(
        &self,
        novel_id: Uuid,
        character_id: Uuid,
        checkpoint_chapter: i32,
        user_id: Uuid,
    ) -> anyhow::Result<Option<CharacterCanonGrounding>> {
        Ok((novel_id == self.character.novel_id
            && character_id == self.character.id
            && user_id == self.user_id)
            .then(|| CharacterCanonGrounding {
                novel_id,
                model_version: 1,
                checkpoint_chapter,
                character_id,
                goals: vec![],
                relationships: vec![],
            }))
    }
}

struct CausalChatReading(ReadingContext);

#[async_trait::async_trait]
impl ReadingContextPort for CausalChatReading {
    async fn find(&self, novel_id: Uuid, user_id: Uuid) -> anyhow::Result<Option<ReadingContext>> {
        Ok((novel_id == self.0.novel_id && user_id == self.0.user_id).then(|| self.0.clone()))
    }
}

struct EmptyLoreContext;

#[async_trait::async_trait]
impl LoreContextPort for EmptyLoreContext {
    async fn search(
        &self,
        _novel_id: Uuid,
        _user_id: Uuid,
        _max_chapter: i32,
        _query: &str,
        _limit: usize,
    ) -> anyhow::Result<Vec<LoreExcerpt>> {
        Ok(Vec::new())
    }
}

/// Test adapter over the production V4 snapshot repository. The race contract
/// only needs the opaque revision; provider-visible projection remains owned
/// by narrative-service's application handler.
struct PgRevisionWorldContext {
    repository: PgWorldStateRepository,
}

#[async_trait::async_trait]
impl WorldContextPort for PgRevisionWorldContext {
    async fn find(
        &self,
        novel_id: Uuid,
        character_id: Uuid,
        user_id: Uuid,
    ) -> anyhow::Result<Option<AgentCharacterContextEnvelope>> {
        let snapshot = self
            .repository
            .read_character_context_snapshot(user_id, novel_id, 100)
            .await?;
        Ok(Some(AgentCharacterContextEnvelope {
            user_id,
            novel_id,
            character_id,
            world_revision: snapshot.world_state.fingerprint(),
            branch_context: None,
            world_context: None,
        }))
    }
}

struct BlockingChatCompletion {
    entered: Semaphore,
    release: Semaphore,
}

impl Default for BlockingChatCompletion {
    fn default() -> Self {
        Self {
            entered: Semaphore::new(0),
            release: Semaphore::new(0),
        }
    }
}

impl BlockingChatCompletion {
    async fn wait_until_entered(&self) {
        self.entered.acquire().await.unwrap().forget();
    }

    fn release(&self) {
        self.release.add_permits(1);
    }
}

#[async_trait::async_trait]
impl ChatCompletion for BlockingChatCompletion {
    async fn chat_stream(
        &self,
        _user_id: Uuid,
        _messages: Vec<(String, String)>,
    ) -> anyhow::Result<ChatStream> {
        anyhow::bail!("causal race contract uses non-streaming chat")
    }

    async fn chat_messages(
        &self,
        _user_id: Uuid,
        _messages: Vec<(String, String)>,
    ) -> anyhow::Result<String> {
        self.entered.add_permits(1);
        self.release.acquire().await?.forget();
        Ok("response generated against the old world revision".into())
    }
}

struct UnusedChatSummarizer;

#[async_trait::async_trait]
impl TextSummarizer for UnusedChatSummarizer {
    async fn summarize(
        &self,
        _user_id: Uuid,
        _system: &str,
        _text: &str,
    ) -> anyhow::Result<String> {
        anyhow::bail!("stale chat must not reach memory projection")
    }
}

fn causal_chat_handler(
    pool: &PgPool,
    user_id: Uuid,
    novel_id: Uuid,
    character_id: Uuid,
    llm: Arc<dyn ChatCompletion>,
) -> AgentCommandHandler {
    let chat_repo: Arc<dyn ChatRepository> = Arc::new(PgChatRepository::new(pool.clone()));
    AgentCommandHandler {
        memory_manager: Arc::new(MemoryManager {
            memory_repo: Arc::new(PgMemoryRepository::new(pool.clone())),
            chat_repo,
            cache: Arc::new(NoopMessageCache),
            llm: Arc::new(UnusedChatSummarizer),
            embedding: Arc::new(NoopEmbeddingGenerator),
        }),
        character_repo: Arc::new(CausalChatCharacter {
            user_id,
            character: CharacterInfo {
                id: character_id,
                name: "Revision Witness".into(),
                novel_id,
                aliases: Vec::new(),
                role: None,
                description: None,
                personality: None,
                background: None,
                speaking_style: None,
                persona_source_chapter_high_water: Some(1),
                world_summary: Some("A bounded test world.".into()),
                chapter_chat_v1: None,
                first_appearance_chapter: Some(1),
            },
        }),
        reading_context: Arc::new(CausalChatReading(ReadingContext {
            user_id,
            novel_id,
            current_chapter: 1,
            reader_identity: Some("Reader".into()),
            reader_identity_type: "self".into(),
            reader_character_id: None,
            deviation_mode: "canon".into(),
        })),
        lore_context: Arc::new(EmptyLoreContext),
        world_context: Arc::new(PgRevisionWorldContext {
            repository: PgWorldStateRepository::new(pool.clone()),
        }),
        llm,
        chat_permits: Arc::new(Semaphore::new(2)),
        active_chat_users: Arc::new(Mutex::new(HashSet::new())),
    }
}

async fn begin_blocked_chat(
    pool: &PgPool,
    user_id: Uuid,
    novel_id: Uuid,
    character_id: Uuid,
    user_message: &str,
) -> (
    Uuid,
    [u8; 32],
    Arc<BlockingChatCompletion>,
    tokio::task::JoinHandle<anyhow::Result<ChatResult>>,
) {
    let revision = PgWorldStateRepository::new(pool.clone())
        .read_character_context_snapshot(user_id, novel_id, 100)
        .await
        .unwrap()
        .world_state
        .fingerprint();
    let llm = Arc::new(BlockingChatCompletion::default());
    let handler = causal_chat_handler(pool, user_id, novel_id, character_id, llm.clone());
    let turn_id = Uuid::new_v4();
    let user_message = user_message.to_owned();
    let chat = tokio::spawn(async move {
        handler
            .chat(turn_id, character_id, user_id, Some(novel_id), user_message)
            .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(2), llm.wait_until_entered())
        .await
        .unwrap();
    let (status, claimed_revision): (String, Vec<u8>) =
        sqlx::query_as("SELECT status, world_revision FROM chat_turns WHERE id = $1")
            .bind(turn_id)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(status, "in_progress");
    assert_eq!(claimed_revision, revision);

    (turn_id, revision, llm, chat)
}

async fn assert_stale_chat(
    pool: &PgPool,
    turn_id: Uuid,
    llm: &BlockingChatCompletion,
    chat: tokio::task::JoinHandle<anyhow::Result<ChatResult>>,
) {
    llm.release();
    let error = tokio::time::timeout(std::time::Duration::from_secs(2), chat)
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert!(matches!(
        error.downcast_ref::<AgentRequestError>(),
        Some(AgentRequestError::WorldRevisionChanged)
    ));
    let (status, failure_code, messages): (String, Option<String>, i64) = sqlx::query_as(
        "SELECT status, failure_code, \
         (SELECT COUNT(*) FROM chat_messages WHERE turn_id = $1) \
         FROM chat_turns WHERE id = $1",
    )
    .bind(turn_id)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(status, "failed");
    assert_eq!(failure_code.as_deref(), Some("stale_world_revision"));
    assert_eq!(messages, 0);
}

struct BlockingImportLlm;

#[async_trait::async_trait]
impl LlmPort for BlockingImportLlm {
    async fn chat_json(
        &self,
        _user_id: Uuid,
        _task: NovelLlmTask,
        _prompt: &str,
    ) -> anyhow::Result<String> {
        futures::future::pending().await
    }
}

struct UnusedImage;

#[async_trait::async_trait]
impl ImagePort for UnusedImage {
    async fn generate(&self, _prompt: &str) -> anyhow::Result<String> {
        anyhow::bail!("image generation must not run before import completion")
    }
}

struct NoopNovelPrivacy;

#[async_trait::async_trait]
impl PrivacyCleanupPort for NoopNovelPrivacy {
    async fn clear_novel(&self, _user_id: Uuid, _novel_id: Uuid) -> anyhow::Result<()> {
        Ok(())
    }

    async fn allow_novel(&self, _user_id: Uuid, _novel_id: Uuid) -> anyhow::Result<()> {
        Ok(())
    }
}

fn blocking_import_handler(
    pool: &PgPool,
    source_storage: Option<Arc<dyn SourceFileStorage>>,
) -> Arc<NovelCommandHandler> {
    Arc::new(NovelCommandHandler {
        novel_repo: Arc::new(NovelPgRepository::new(pool.clone())),
        chapter_repo: Arc::new(ChapterPgRepository::new(pool.clone())),
        character_repo: Arc::new(CharacterPgRepository::new(pool.clone())),
        canon_repo: Arc::new(PgCanonStoryModelRepository::new(pool.clone())),
        llm: Arc::new(BlockingImportLlm),
        image_client: Arc::new(UnusedImage),
        privacy_cleanup: Arc::new(NoopNovelPrivacy),
        source_storage,
        source_deletions: Arc::new(PgSourceFileDeletionRepository::new(pool.clone())),
        document_extractor: Arc::new(EbookTextExtractor),
        acceptance_permits: Arc::new(Semaphore::new(2)),
        import_permits: Arc::new(Semaphore::new(1)),
        active_import_users: Arc::new(Mutex::new(HashSet::new())),
    })
}

fn transition(chapter: i32, rendered_narrative: impl Into<String>) -> NarrativeTransition {
    NarrativeTransition {
        schema_version: TRANSITION_SCHEMA_VERSION,
        prompt_version: TRANSITION_PROMPT_VERSION.into(),
        canon_model_version: 1,
        canonical_checkpoint_chapter: chapter,
        rendered_narrative: rendered_narrative.into(),
        events: vec![TransitionEvent {
            summary: "玩家的选择改变了局势".into(),
            actor_character_ids: vec![],
            location_id: None,
        }],
        relationship_changes: vec![],
        location_changes: vec![],
        thread_changes: vec![],
    }
}

#[tokio::test]
async fn accepted_import_already_has_durable_chapters_and_claim() {
    let pool = connect_test_pool(4).await;
    let user_id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, $3)")
        .bind(user_id)
        .bind(format!("accepted-import-{user_id}@test.invalid"))
        .bind("not-a-real-password-hash")
        .execute(&pool)
        .await
        .unwrap();

    let handler = blocking_import_handler(&pool, None);
    let novel_id = handler
        .handle_import(ImportNovelCommand {
            user_id,
            title: "Accepted import".into(),
            author: None,
            raw_content: Some("A durable source paragraph. ".repeat(20)),
            source_bytes: None,
            deviation_mode: None,
        })
        .await
        .unwrap();

    let state: (String, String, String, i64, bool, i64) = sqlx::query_as(
        "SELECT novel.status::text, job.stage, job.status, job.attempt, \
                job.lease_expires_at IS NOT NULL, \
                (SELECT COUNT(*) FROM chapters WHERE novel_id = novel.id) \
         FROM novels AS novel \
         JOIN novel_import_jobs AS job ON job.novel_id = novel.id \
         WHERE novel.id = $1",
    )
    .bind(novel_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        state,
        (
            "parsing".into(),
            "chapters".into(),
            "in_progress".into(),
            1,
            true,
            1,
        )
    );
}

#[tokio::test]
async fn shared_novel_has_private_shelves_progress_and_worlds() {
    let pool = connect_test_pool(2).await;
    let uploader = insert_test_user(&pool, "shared-uploader").await;
    let reader = insert_test_user(&pool, "shared-reader").await;
    let mut novel = Novel::create(uploader, "One canonical novel".into(), None);
    novel.set_deviation_mode(DeviationMode::Creative);
    let chapter = Chapter::new(
        novel.id,
        1,
        Some("Shared chapter".into()),
        "The same canonical chapter is parsed exactly once. ".repeat(4),
    );
    let repo = NovelPgRepository::new(pool.clone());
    repo.create_import(&novel, &[chapter]).await.unwrap();
    sqlx::query(
        "UPDATE novels SET status = 'ready'::novel_status, total_chapters = 1, \
         parse_error = 'synthetic private failure detail', \
         original_file_key = 'synthetic/private/source' WHERE id = $1",
    )
    .bind(novel.id)
    .execute(&pool)
    .await
    .unwrap();

    assert!(repo
        .find_for_user(uploader, novel.id)
        .await
        .unwrap()
        .is_some());
    let catalog_novel = repo
        .find_catalog()
        .await
        .unwrap()
        .into_iter()
        .find(|candidate| candidate.id == novel.id)
        .unwrap();
    assert!(catalog_novel.parse_error.is_none());
    assert!(catalog_novel.file_key.is_none());
    assert_eq!(catalog_novel.deviation_mode, DeviationMode::Canon);
    sqlx::query("UPDATE novels SET parse_error = NULL, original_file_key = NULL WHERE id = $1")
        .bind(novel.id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(repo
        .attach_to_user(reader, novel.id, DeviationMode::Remix)
        .await
        .unwrap());
    assert!(repo
        .find_catalog()
        .await
        .unwrap()
        .iter()
        .any(|candidate| candidate.id == novel.id));
    assert!(repo
        .attach_to_user(reader, novel.id, DeviationMode::Canon)
        .await
        .unwrap());

    let reader_novel = repo.find_for_user(reader, novel.id).await.unwrap().unwrap();
    assert_eq!(reader_novel.deviation_mode, DeviationMode::Remix);
    sqlx::query("UPDATE novels SET status = 'error'::novel_status WHERE id = $1")
        .bind(novel.id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(!repo
        .find_catalog()
        .await
        .unwrap()
        .iter()
        .any(|candidate| candidate.id == novel.id));
    sqlx::query("UPDATE novels SET status = 'ready'::novel_status WHERE id = $1")
        .bind(novel.id)
        .execute(&pool)
        .await
        .unwrap();
    let modes: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT user_id, deviation_mode::text FROM reading_progress \
         WHERE novel_id = $1 ORDER BY user_id",
    )
    .bind(novel.id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(modes.contains(&(uploader, "creative".into())));
    assert!(modes.contains(&(reader, "remix".into())));
    sqlx::query("DELETE FROM reading_progress WHERE user_id = $1 AND novel_id = $2")
        .bind(reader)
        .bind(novel.id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(repo
        .attach_to_user(reader, novel.id, DeviationMode::Remix)
        .await
        .unwrap());
    assert_eq!(
        repo.find_for_user(reader, novel.id)
            .await
            .unwrap()
            .unwrap()
            .deviation_mode,
        DeviationMode::Remix
    );

    for (user_id, marker) in [(uploader, "uploader-world"), (reader, "reader-world")] {
        sqlx::query(
            "INSERT INTO world_states (id, user_id, novel_id, state) \
             VALUES ($1, $2, $3, jsonb_build_object('marker', $4::text))",
        )
        .bind(Uuid::new_v4())
        .bind(user_id)
        .bind(novel.id)
        .bind(marker)
        .execute(&pool)
        .await
        .unwrap();
    }
    let worlds: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT user_id, state->>'marker' FROM world_states WHERE novel_id = $1 ORDER BY user_id",
    )
    .bind(novel.id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(worlds.contains(&(uploader, "uploader-world".into())));
    assert!(worlds.contains(&(reader, "reader-world".into())));

    assert!(repo.detach_from_user(reader, novel.id).await.unwrap());
    assert!(repo
        .find_for_user(reader, novel.id)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        sqlx::query_scalar::<_, String>(
            "SELECT state->>'marker' FROM world_states WHERE user_id = $1 AND novel_id = $2",
        )
        .bind(reader)
        .bind(novel.id)
        .fetch_one(&pool)
        .await
        .unwrap(),
        "reader-world"
    );
    assert!(repo
        .attach_to_user(reader, novel.id, DeviationMode::Canon)
        .await
        .unwrap());
    assert_eq!(
        repo.find_for_user(reader, novel.id)
            .await
            .unwrap()
            .unwrap()
            .deviation_mode,
        DeviationMode::Canon
    );

    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(uploader)
        .execute(&pool)
        .await
        .unwrap();
    assert!(repo.find_by_id(novel.id).await.unwrap().is_some());
    assert!(repo
        .find_for_user(reader, novel.id)
        .await
        .unwrap()
        .is_some());
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM world_states WHERE novel_id = $1")
            .bind(novel.id)
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );

    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(reader)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM novels WHERE id = $1")
        .bind(novel.id)
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn startup_recovery_claims_a_pending_import() {
    let pool = connect_test_pool(4).await;
    let user_id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, $3)")
        .bind(user_id)
        .bind(format!("startup-recovery-{user_id}@test.invalid"))
        .bind("not-a-real-password-hash")
        .execute(&pool)
        .await
        .unwrap();
    let novel = Novel::create(user_id, "Startup recovery".into(), None);
    let chapter = Chapter::new(
        novel.id,
        1,
        None,
        "A durable source chapter waiting for startup recovery.".repeat(4),
    );
    NovelPgRepository::new(pool.clone())
        .create_import(&novel, &[chapter])
        .await
        .unwrap();
    // Other recovery fixtures are 500 years old; this job must actually be oldest.
    sqlx::query(
        "UPDATE novel_import_jobs \
         SET created_at = NOW() - INTERVAL '1000 years', \
             updated_at = NOW() - INTERVAL '1000 years' \
         WHERE novel_id = $1",
    )
    .bind(novel.id)
    .execute(&pool)
    .await
    .unwrap();

    let (_stop, stopped) = tokio::sync::watch::channel(false);
    let recovery = blocking_import_handler(&pool, None).spawn_import_recovery(stopped);
    let state = tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            let state = sqlx::query_as::<_, (String, i64, bool)>(
                "SELECT status, attempt, lease_expires_at IS NOT NULL \
                 FROM novel_import_jobs WHERE novel_id = $1",
            )
            .bind(novel.id)
            .fetch_one(&pool)
            .await
            .unwrap();
            if state.0 == "in_progress" {
                break state;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("startup recovery must claim the oldest pending import");
    recovery.abort();
    assert_eq!(state, ("in_progress".into(), 1, true));
}

#[tokio::test]
async fn import_acceptance_queues_while_parser_is_busy_without_consuming_a_claim() {
    let pool = connect_test_pool(4).await;
    let user_id = insert_test_user(&pool, "queued-upload").await;
    let handler = blocking_import_handler(&pool, None);
    let parse_slot = handler
        .import_permits
        .clone()
        .acquire_owned()
        .await
        .unwrap();
    handler.active_import_users.lock().unwrap().insert(user_id);
    let ids = handler
        .handle_import_batch(
            (0..2)
                .map(|index| ImportNovelCommand {
                    user_id,
                    title: format!("Queued {index}"),
                    author: None,
                    raw_content: Some("A durable source paragraph. ".repeat(20)),
                    source_bytes: None,
                    deviation_mode: None,
                })
                .collect(),
        )
        .await
        .unwrap();
    let jobs: Vec<(String, i64, bool)> = sqlx::query_as(
        "SELECT status, attempt, lease_expires_at IS NOT NULL FROM novel_import_jobs WHERE novel_id = ANY($1)"
    ).bind(&ids).fetch_all(&pool).await.unwrap();
    assert_eq!(jobs, vec![("pending".into(), 0, false); 2]);
    assert_eq!(handler.acceptance_permits.available_permits(), 2);
    handler.active_import_users.lock().unwrap().remove(&user_id);
    drop(parse_slot);
    // The separate startup recovery contract exercises the global scanner.
    // Claim only this fixture's row so other tests' pending jobs stay untouched.
    let claim = NovelPgRepository::new(pool.clone())
        .claim_import(ids[0], user_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(claim.attempt, 1);
    let job: (String, i64, bool) = sqlx::query_as("SELECT status, attempt, lease_expires_at IS NOT NULL FROM novel_import_jobs WHERE novel_id = $1")
        .bind(ids[0]).fetch_one(&pool).await.unwrap();
    assert_eq!(job, ("in_progress".into(), 1, true));
    sqlx::query("DELETE FROM novels WHERE id = ANY($1)")
        .bind(&ids)
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn batch_import_acceptance_is_atomic() {
    let pool = connect_test_pool(2).await;
    let user_id = insert_test_user(&pool, "batch-import").await;
    let first = Novel::create(user_id, "First batch novel".into(), None);
    let second = Novel::create(user_id, "Second batch novel".into(), None);
    let imports = vec![
        (
            first.clone(),
            vec![Chapter::new(
                first.id,
                1,
                None,
                "First durable batch chapter. ".repeat(8),
            )],
        ),
        (
            second.clone(),
            vec![Chapter::new(
                second.id,
                1,
                None,
                "Second durable batch chapter. ".repeat(8),
            )],
        ),
    ];
    let repo = NovelPgRepository::new(pool.clone());
    repo.create_import_batch(&imports).await.unwrap();

    let accepted: Vec<(Uuid, String, String)> = sqlx::query_as(
        "SELECT novel.id, job.stage, job.status \
         FROM novels AS novel JOIN novel_import_jobs AS job ON job.novel_id = novel.id \
         WHERE novel.id = $1 OR novel.id = $2 ORDER BY novel.title",
    )
    .bind(first.id)
    .bind(second.id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(accepted.len(), 2);
    assert!(accepted
        .iter()
        .all(|(_, stage, status)| stage == "chapters" && status == "pending"));

    let valid = Novel::create(user_id, "Rolled back valid novel".into(), None);
    let invalid = Novel::create(user_id, "Rolled back invalid novel".into(), None);
    let invalid_batch = vec![
        (
            valid.clone(),
            vec![Chapter::new(
                valid.id,
                1,
                None,
                "This row must roll back with its sibling. ".repeat(8),
            )],
        ),
        (
            invalid.clone(),
            vec![Chapter::new(
                valid.id,
                1,
                None,
                "This chapter belongs to the wrong aggregate. ".repeat(8),
            )],
        ),
    ];
    assert!(repo.create_import_batch(&invalid_batch).await.is_err());
    let rolled_back: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM novels WHERE id = $1 OR id = $2")
            .bind(valid.id)
            .bind(invalid.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(rolled_back, 0);
}

/// Splits lore chunks as the per-row import writer did before #728.
fn reference_chunks(content: &str) -> Vec<String> {
    let chars: Vec<char> = content.chars().collect();
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let end = (start + 1_200).min(chars.len());
        let chunk: String = chars[start..end].iter().collect();
        let chunk = chunk.trim();
        if !chunk.is_empty() {
            chunks.push(chunk.to_owned());
        }
        if end == chars.len() {
            break;
        }
        start = end - 150;
    }
    chunks
}

/// Writes `chapters` into a new novel one row at a time, as before #728.
async fn reference_write(pool: &PgPool, user_id: Uuid, novel_id: Uuid, chapters: &[Chapter]) {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("INSERT INTO novels (id, user_id, title) VALUES ($1, $2, 'Reference writer')")
        .bind(novel_id)
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .unwrap();
    for chapter in chapters {
        let chapter_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO chapters (id, novel_id, chapter_number, title, content, summary, \
             is_key_node, key_node_description, word_count, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(chapter_id)
        .bind(novel_id)
        .bind(chapter.chapter_number)
        .bind(&chapter.title)
        .bind(&chapter.content)
        .bind(&chapter.summary)
        .bind(chapter.is_key_node)
        .bind(&chapter.key_node_description)
        .bind(chapter.word_count() as i32)
        .bind(chapter.created_at)
        .execute(&mut *tx)
        .await
        .unwrap();
        for (chunk_index, content) in reference_chunks(&chapter.content).into_iter().enumerate() {
            sqlx::query(
                "INSERT INTO chapter_chunks (id, chapter_id, chunk_index, content) \
                 VALUES ($1, $2, $3, $4)",
            )
            .bind(Uuid::new_v4())
            .bind(chapter_id)
            .bind(chunk_index as i32)
            .bind(content)
            .execute(&mut *tx)
            .await
            .unwrap();
        }
    }
    tx.commit().await.unwrap();
}

/// Returns ordered stored chapter and chunk values without row identifiers.
async fn stored_chapter_values(pool: &PgPool, novel_id: Uuid) -> serde_json::Value {
    sqlx::query_scalar(
        "SELECT jsonb_build_object( \
             'chapters', (SELECT jsonb_agg(jsonb_build_array(chapter_number, title, content, \
                              summary, is_key_node, key_node_description, word_count, \
                              created_at) ORDER BY chapter_number) \
                          FROM chapters WHERE novel_id = $1), \
             'chunks', (SELECT jsonb_agg(jsonb_build_array(c.chapter_number, chunk.chunk_index, \
                            chunk.content) ORDER BY c.chapter_number, chunk.chunk_index) \
                        FROM chapter_chunks AS chunk JOIN chapters AS c ON c.id = chunk.chapter_id \
                        WHERE c.novel_id = $1))",
    )
    .bind(novel_id)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Deterministic xorshift input generator. Failures print the seed.
struct TextRng(u64);

impl TextRng {
    fn next(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound as u64) as usize
    }

    /// Mixed English and Chinese text of at least `chars` characters.
    fn text(&mut self, chars: usize) -> String {
        const WORDS: [&str; 6] = ["harbor ", "lantern ", "蛇怪", "密室中的", "\n", "旅人。"];
        let (mut text, mut count) = (String::new(), 0);
        while count < chars {
            let word = WORDS[self.next(WORDS.len())];
            text.push_str(word);
            count += word.chars().count();
        }
        text
    }

    fn optional(&mut self, value: &str) -> Option<String> {
        match self.next(3) {
            0 => None,
            1 => Some(String::new()),
            _ => Some(value.to_owned()),
        }
    }
}

fn generated_chapter(number: i32, content: String, rng: &mut TextRng) -> Chapter {
    let mut chapter = Chapter::new(Uuid::nil(), number, rng.optional("第一章 Harbor"), content);
    chapter.summary = rng.optional("旅人抵达港口。");
    if rng.next(4) == 0 {
        chapter.is_key_node = true;
        chapter.key_node_description = Some("The travelers choose a road.".into());
    }
    chapter
}

/// Each case crosses a different writer batch boundary.
fn writer_equivalence_cases(seed: u64) -> Vec<(&'static str, Vec<Chapter>)> {
    let mut rng = TextRng(seed);
    // 130 English chapters of about six chunks cross the 128- and 512-row limits.
    let mut rows = (1..=130)
        .map(|number| {
            let content = "Harbor lantern names. ".repeat(250 + rng.next(30));
            generated_chapter(number, content, &mut rng)
        })
        .collect::<Vec<_>>();
    // The second window of this readable chapter is only whitespace.
    rows[64].content = format!("{}{}end", "港口".repeat(50), " \n\u{3000}".repeat(1_000));
    // 302 KB chapters cross the chapter byte limit. 3.6 KB chunks cross the chunk byte limit.
    let bytes = (1..=5)
        .map(|number| generated_chapter(number, "蛇怪在密室中苏醒。".repeat(11_200), &mut rng))
        .collect();
    // The second chapter is larger than 1 MiB and goes alone.
    let oversized = (1..=3)
        .map(|number| {
            let chars = if number == 2 {
                700_000
            } else {
                2_000 + rng.next(5_000)
            };
            let content = rng.text(chars);
            generated_chapter(number, content, &mut rng)
        })
        .collect();
    let mixed = (1..=1 + rng.next(40) as i32)
        .map(|number| {
            let chars = 1 + rng.next(9_000);
            let content = format!("{}x", rng.text(chars));
            generated_chapter(number, content, &mut rng)
        })
        .collect();
    vec![
        ("rows", rows),
        ("bytes", bytes),
        ("oversized", oversized),
        ("mixed", mixed),
    ]
}

#[tokio::test]
async fn batched_chapter_writer_matches_the_per_row_reference() {
    let pool = connect_test_pool(2).await;
    let user_id = insert_test_user(&pool, "writer-equivalence").await;
    let repo = NovelPgRepository::new(pool.clone());
    for seed in [0x728_0001_u64, 0x728_0002, 0x728_0003] {
        for (case, chapters) in writer_equivalence_cases(seed) {
            let novel = Novel::create(user_id, format!("Batched writer {case}"), None);
            let batched = chapters
                .iter()
                .map(|chapter| Chapter {
                    id: Uuid::new_v4(),
                    novel_id: novel.id,
                    ..chapter.clone()
                })
                .collect::<Vec<_>>();
            repo.create_import_batch(&[(novel.clone(), batched)])
                .await
                .unwrap();
            let reference = Uuid::new_v4();
            reference_write(&pool, user_id, reference, &chapters).await;

            let stored = stored_chapter_values(&pool, novel.id).await;
            assert_eq!(
                stored,
                stored_chapter_values(&pool, reference).await,
                "seed {seed:#x} case {case}"
            );
            let expected_chunks: usize = chapters
                .iter()
                .map(|chapter| reference_chunks(&chapter.content).len())
                .sum();
            assert_eq!(stored["chunks"].as_array().unwrap().len(), expected_chunks);
            sqlx::query("DELETE FROM novels WHERE id = $1 OR id = $2")
                .bind(novel.id)
                .bind(reference)
                .execute(&pool)
                .await
                .unwrap();
        }
    }
}

/// Installs a test-only trigger that fails each chunk insert containing `marker`.
/// `marker` is a generated UUID in hexadecimal.
async fn install_chunk_fault(pool: &PgPool, marker: &str, source_novel_id: Uuid) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "CREATE FUNCTION fault_{marker}() RETURNS trigger LANGUAGE plpgsql AS $$ \
         BEGIN \
             IF POSITION('{marker}' IN NEW.content) > 0 THEN \
                 IF EXISTS (SELECT 1 FROM chapters WHERE id = NEW.chapter_id \
                            AND novel_id = '{source_novel_id}') \
                    AND (SELECT stage FROM novel_import_jobs WHERE novel_id = '{source_novel_id}') \
                        IS DISTINCT FROM 'source' THEN \
                     RAISE EXCEPTION 'source stage advanced before chunk writes' USING ERRCODE = '23514'; \
                 END IF; \
                 RAISE EXCEPTION 'injected chunk failure'; \
             END IF; \
             RETURN NEW; \
         END $$; \
         CREATE TRIGGER fault_{marker} BEFORE INSERT ON chapter_chunks \
         FOR EACH ROW EXECUTE FUNCTION fault_{marker}();"
    )))
    .execute(pool)
    .await
    .unwrap();
}

async fn remove_chunk_fault(pool: &PgPool, marker: &str) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "DROP TRIGGER fault_{marker} ON chapter_chunks; DROP FUNCTION fault_{marker}();"
    )))
    .execute(pool)
    .await
    .unwrap();
}

/// About 600 chunks: the first chunk batch succeeds and the final batch holds `marker`.
fn chapters_failing_in_final_chunk_batch(novel_id: Uuid, marker: &str) -> Vec<Chapter> {
    (1..=6)
        .map(|number| {
            let mut content = "Harbor lantern names. ".repeat(4_800);
            if number == 6 {
                content.push_str(marker);
            }
            Chapter::new(novel_id, number, None, content)
        })
        .collect()
}

fn database_error_code(error: &anyhow::Error) -> Option<String> {
    error
        .downcast_ref::<sqlx::Error>()
        .and_then(sqlx::Error::as_database_error)
        .and_then(|error| error.code())
        .map(|code| code.into_owned())
}

/// Counts novel, shelf, progress, job, chapter and chunk rows for one novel.
async fn accepted_import_rows(pool: &PgPool, novel_id: Uuid) -> [i64; 6] {
    let counts: (i64, i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM novels WHERE id = $1), \
                (SELECT COUNT(*) FROM user_novels WHERE novel_id = $1), \
                (SELECT COUNT(*) FROM reading_progress WHERE novel_id = $1), \
                (SELECT COUNT(*) FROM novel_import_jobs WHERE novel_id = $1), \
                (SELECT COUNT(*) FROM chapters WHERE novel_id = $1), \
                (SELECT COUNT(*) FROM chapter_chunks AS chunk \
                 JOIN chapters AS chapter ON chapter.id = chunk.chapter_id \
                 WHERE chapter.novel_id = $1)",
    )
    .bind(novel_id)
    .fetch_one(pool)
    .await
    .unwrap();
    [counts.0, counts.1, counts.2, counts.3, counts.4, counts.5]
}

/// Chapters, chunks, translations and the job row of one import.
async fn replacement_state(pool: &PgPool, novel_id: Uuid) -> serde_json::Value {
    let translations: serde_json::Value = sqlx::query_scalar(
        "SELECT COALESCE(jsonb_agg(to_jsonb(t) ORDER BY t.chapter_id), '[]'::jsonb) \
         FROM chapter_translations AS t \
         JOIN chapters AS c ON c.id = t.chapter_id WHERE c.novel_id = $1",
    )
    .bind(novel_id)
    .fetch_one(pool)
    .await
    .unwrap();
    let job: serde_json::Value = sqlx::query_scalar(
        "SELECT to_jsonb(job) FROM novel_import_jobs AS job WHERE novel_id = $1",
    )
    .bind(novel_id)
    .fetch_one(pool)
    .await
    .unwrap();
    serde_json::json!({
        "chapters": import_chapter_snapshot(pool, novel_id).await,
        "translations": translations,
        "job": job,
    })
}

#[tokio::test]
async fn import_writer_failure_in_the_final_chunk_batch_rolls_back() {
    let pool = connect_test_pool(2).await;
    let user_id = insert_test_user(&pool, "writer-rollback").await;
    let repo = NovelPgRepository::new(pool.clone());
    let mut previous = Novel::create(user_id, "Previous chapters".into(), None);
    let key = format!("source-files/{user_id}/{}", previous.id);
    PgSourceFileDeletionRepository::new(pool.clone())
        .reserve_upload(&key, chrono::Utc::now() + chrono::Duration::minutes(5))
        .await
        .unwrap();
    previous.retain_source_file(key);
    let chapters = vec![
        Chapter::new(previous.id, 1, None, "Previous first chapter. ".repeat(80)),
        Chapter::new(previous.id, 2, None, "Previous second chapter. ".repeat(80)),
    ];
    repo.create_import(&previous, &chapters).await.unwrap();
    // Seed a populated source stage so replay must replace the existing aggregate.
    sqlx::query("UPDATE novel_import_jobs SET stage = 'source' WHERE novel_id = $1")
        .bind(previous.id)
        .execute(&pool)
        .await
        .unwrap();
    let claim = repo
        .claim_import(previous.id, user_id)
        .await
        .unwrap()
        .unwrap();
    sqlx::query(
        "INSERT INTO chapter_translations \
         (chapter_id, source_sha256, profile, status, translated_content, completed_at) \
         VALUES ($1, decode(repeat('ab', 32), 'hex'), 'en', 'ready', 'Translated.', NOW())",
    )
    .bind(chapters[0].id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(claim.stage, ImportStage::Source);
    let before = replacement_state(&pool, previous.id).await;
    assert_eq!(before["chapters"]["chunks"].as_array().unwrap().len(), 4);
    assert_eq!(before["translations"].as_array().unwrap().len(), 1);

    let marker = Uuid::new_v4().simple().to_string();
    let single = Novel::create(user_id, "Failed single import".into(), None);
    let (first, second) = (
        Novel::create(user_id, "Valid batch sibling".into(), None),
        Novel::create(user_id, "Failed batch sibling".into(), None),
    );
    install_chunk_fault(&pool, &marker, previous.id).await;
    let single_result = repo
        .create_import_batch(&[(
            single.clone(),
            chapters_failing_in_final_chunk_batch(single.id, &marker),
        )])
        .await;
    let batch_result = repo
        .create_import_batch(&[
            (
                first.clone(),
                vec![Chapter::new(first.id, 1, None, "Valid sibling. ".repeat(8))],
            ),
            (
                second.clone(),
                chapters_failing_in_final_chunk_batch(second.id, &marker),
            ),
        ])
        .await;
    let replacement_result = repo
        .replace_import_chapters(
            previous.id,
            claim.attempt,
            &chapters_failing_in_final_chunk_batch(previous.id, &marker),
        )
        .await;
    remove_chunk_fault(&pool, &marker).await;

    for error in [
        single_result.unwrap_err(),
        batch_result.unwrap_err(),
        replacement_result.unwrap_err(),
    ] {
        // P0001 is the injected RAISE EXCEPTION.
        assert_eq!(database_error_code(&error).as_deref(), Some("P0001"));
    }
    for novel_id in [single.id, first.id, second.id] {
        assert_eq!(accepted_import_rows(&pool, novel_id).await, [0; 6]);
    }
    assert_eq!(replacement_state(&pool, previous.id).await, before);

    // Replay new text using the same IDs to prove replacement and the cascade.
    let mut replayed = chapters;
    replayed[0].content = "Replayed first chapter. ".repeat(110);
    replayed[1].content = "Replayed second chapter. ".repeat(15);
    assert!(repo
        .replace_import_chapters(previous.id, claim.attempt, &replayed)
        .await
        .unwrap());
    let ids: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM chapters WHERE novel_id = $1 ORDER BY chapter_number")
            .bind(previous.id)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(ids, vec![replayed[0].id, replayed[1].id]);
    let reference = Uuid::new_v4();
    reference_write(&pool, user_id, reference, &replayed).await;
    assert_eq!(
        stored_chapter_values(&pool, previous.id).await,
        stored_chapter_values(&pool, reference).await
    );
    let after = replacement_state(&pool, previous.id).await;
    assert!(after["translations"].as_array().unwrap().is_empty());
    assert_eq!(after["job"]["stage"], "chapters");
    assert_eq!(after["job"]["attempt"], claim.attempt);
}

#[tokio::test]
async fn late_duplicate_chapter_id_fails_with_unique_violation() {
    let pool = connect_test_pool(1).await;
    let user_id = insert_test_user(&pool, "writer-duplicate").await;
    let novel = Novel::create(user_id, "Duplicate chapter id".into(), None);
    let mut chapters = (1..=130)
        .map(|number| Chapter::new(novel.id, number, None, format!("Chapter {number} text.")))
        .collect::<Vec<_>>();
    // Chapter 130 is in the second chapter batch.
    chapters[129].id = chapters[0].id;
    let error = NovelPgRepository::new(pool.clone())
        .create_import_batch(&[(novel.clone(), chapters)])
        .await
        .unwrap_err();
    assert_eq!(database_error_code(&error).as_deref(), Some("23505"));
    assert_eq!(accepted_import_rows(&pool, novel.id).await, [0; 6]);
}

/// Waits until PostgreSQL reports that `waiting` is blocked by `blocking`.
async fn wait_for_blocker(probe: &PgPool, waiting: i32, blocking: i32) {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let blocked: bool =
                sqlx::query_scalar("SELECT $2 = ANY(pg_catalog.pg_blocking_pids($1))")
                    .bind(waiting)
                    .bind(blocking)
                    .fetch_one(probe)
                    .await
                    .unwrap();
            if blocked {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("expected PostgreSQL blocking edge was not observed");
}

#[tokio::test]
async fn import_renewal_queues_behind_chapter_replacement_and_renews_after_commit() {
    use std::{pin::pin, time::Instant};

    let url = db_url();
    let single = || PgPoolOptions::new().max_connections(1).connect(&url);
    let (stage, waiter, gate, probe) = (
        single().await.unwrap(),
        single().await.unwrap(),
        single().await.unwrap(),
        single().await.unwrap(),
    );
    let backend_pid = |pool: PgPool| async move {
        sqlx::query_scalar::<_, i32>("SELECT pg_backend_pid()")
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    let stage_pid = backend_pid(stage.clone()).await;
    let waiter_pid = backend_pid(waiter.clone()).await;
    let user_id = insert_test_user(&probe, "writer-lease").await;
    let novel = Novel::create(user_id, "Queued renewal".into(), None);
    let chapters = (1..=40)
        .map(|number| Chapter::new(novel.id, number, None, "Harbor lantern. ".repeat(300)))
        .collect::<Vec<_>>();
    let stage_repo = NovelPgRepository::new(stage);
    stage_repo.create_import(&novel, &chapters).await.unwrap();
    let claim = stage_repo
        .claim_import(novel.id, user_id)
        .await
        .unwrap()
        .unwrap();
    let lease = "SELECT lease_expires_at FROM novel_import_jobs \
                 WHERE novel_id = $1 AND attempt = $2 AND status = 'in_progress'";
    let lease_before: chrono::DateTime<chrono::Utc> = sqlx::query_scalar(lease)
        .bind(novel.id)
        .bind(claim.attempt)
        .fetch_one(&probe)
        .await
        .unwrap();

    let mut holder = gate.begin().await.unwrap();
    let gate_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *holder)
        .await
        .unwrap();
    sqlx::query("SELECT 1 FROM novel_import_jobs WHERE novel_id = $1 FOR UPDATE")
        .bind(novel.id)
        .fetch_one(&mut *holder)
        .await
        .unwrap();
    let waiter_repo = NovelPgRepository::new(waiter);
    let mut replacement = pin!(async {
        let replaced = stage_repo
            .replace_import_chapters(novel.id, claim.attempt, &chapters)
            .await;
        (replaced, Instant::now())
    });
    let mut renewal = pin!(async {
        let renewed = waiter_repo.renew_import(novel.id, claim.attempt).await;
        (renewed, Instant::now())
    });
    // Start the replacement first so it owns the row's wait queue ahead of the renewal.
    tokio::select! {
        _ = &mut replacement => panic!("replacement finished before reaching the holder"),
        () = wait_for_blocker(&probe, stage_pid, gate_pid) => {}
    }
    tokio::select! {
        _ = &mut replacement => panic!("replacement finished while the holder kept the lock"),
        _ = &mut renewal => panic!("renewal finished before queueing behind the replacement"),
        () = wait_for_blocker(&probe, waiter_pid, stage_pid) => {}
    }
    let released = Instant::now();
    holder.commit().await.unwrap();
    let ((replaced, replaced_at), (renewed, renewed_at)) = tokio::join!(replacement, renewal);
    assert!(replaced.unwrap());
    assert!(renewed.unwrap());
    println!(
        "replacement_after_release_ms={:.3} renewal_after_release_ms={:.3}",
        (replaced_at - released).as_secs_f64() * 1000.0,
        (renewed_at - released).as_secs_f64() * 1000.0
    );
    let lease_after: chrono::DateTime<chrono::Utc> = sqlx::query_scalar(lease)
        .bind(novel.id)
        .bind(claim.attempt)
        .fetch_one(&probe)
        .await
        .unwrap();
    assert!(lease_after > lease_before);
    assert_eq!(accepted_import_rows(&probe, novel.id).await[4], 40);
}

#[tokio::test(flavor = "current_thread")]
async fn durable_import_claim_is_recoverable_and_attempt_fenced() {
    let recorder = metrics_exporter_prometheus::PrometheusBuilder::new().build_recorder();
    let metrics = recorder.handle();
    let _recorder_guard = metrics::set_default_local_recorder(&recorder);
    let acknowledged = |operation: &str| -> u64 {
        let key = format!(
            "novelworld_durable_commit_acknowledgements_total{{operation=\"{operation}\"}} "
        );
        metrics
            .render()
            .lines()
            .find_map(|line| line.strip_prefix(&key).map(|value| value.parse().unwrap()))
            .unwrap_or(0)
    };
    let pool = connect_test_pool(2).await;
    let user_id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, $3)")
        .bind(user_id)
        .bind(format!("durable-import-{user_id}@test.invalid"))
        .bind("not-a-real-password-hash")
        .execute(&pool)
        .await
        .unwrap();

    let novel = Novel::create(user_id, "Durable import".into(), None);
    let chapters = vec![Chapter::new(
        novel.id,
        1,
        Some("Chapter 1".into()),
        "A source-backed chapter long enough for durable import testing.".repeat(4),
    )];
    let repo = NovelPgRepository::new(pool.clone());
    let invalid_chapter = Chapter::new(novel.id, 2, None, "out of order".repeat(20));
    assert!(repo
        .create_import(&novel, &[invalid_chapter])
        .await
        .is_err());
    assert!(repo.find_by_id(novel.id).await.unwrap().is_none());
    repo.create_import(&novel, &chapters).await.unwrap();

    let (status, stage, attempt, lease): (
        String,
        String,
        i64,
        Option<chrono::DateTime<chrono::Utc>>,
    ) = sqlx::query_as(
        "SELECT novel.status::text, job.stage, job.attempt, job.lease_expires_at \
         FROM novels AS novel \
         JOIN novel_import_jobs AS job ON job.novel_id = novel.id \
         WHERE novel.id = $1",
    )
    .bind(novel.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        (status.as_str(), stage.as_str(), attempt),
        ("pending", "chapters", 0)
    );
    assert!(lease.is_none());
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM chapters WHERE novel_id = $1")
            .bind(novel.id)
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );

    let first = repo
        .claim_import(novel.id, user_id)
        .await
        .unwrap()
        .expect("pending import must be claimable");
    assert_eq!(first.stage, ImportStage::Chapters);
    assert_eq!(first.attempt, 1);
    assert!(repo
        .claim_import(novel.id, user_id)
        .await
        .unwrap()
        .is_none());
    assert!(repo.renew_import(novel.id, first.attempt).await.unwrap());

    sqlx::query(
        "UPDATE novel_import_jobs \
         SET lease_expires_at = NOW() - INTERVAL '1 second' \
         WHERE novel_id = $1",
    )
    .bind(novel.id)
    .execute(&pool)
    .await
    .unwrap();
    assert!(repo
        .recoverable_imports(100)
        .await
        .unwrap()
        .iter()
        .any(|candidate| candidate.novel_id == novel.id && candidate.user_id == user_id));

    let second = repo
        .claim_import(novel.id, user_id)
        .await
        .unwrap()
        .expect("expired import must be reclaimable");
    assert_eq!(second.attempt, 2);
    assert!(!repo.renew_import(novel.id, first.attempt).await.unwrap());
    assert!(repo
        .complete_import(novel.id, second.attempt)
        .await
        .is_err());
    sqlx::query("UPDATE novel_import_jobs SET stage = 'source' WHERE novel_id = $1")
        .bind(novel.id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(repo
        .record_import_enrichment(novel.id, second.attempt, 1, "world", "genre")
        .await
        .is_err());
    sqlx::query("UPDATE novel_import_jobs SET stage = 'chapters' WHERE novel_id = $1")
        .bind(novel.id)
        .execute(&pool)
        .await
        .unwrap();
    let chapter_repo = ChapterPgRepository::new(pool.clone());
    assert!(!chapter_repo
        .replace_import_nodes(
            novel.id,
            first.attempt,
            &[(1, "过期任务不能覆盖节点。".into())],
        )
        .await
        .unwrap());
    assert!(chapter_repo
        .replace_import_nodes(
            novel.id,
            second.attempt,
            &[(1, "当前任务提交可信节点。".into())],
        )
        .await
        .unwrap());
    assert_eq!(
        sqlx::query_scalar::<_, Option<String>>(
            "SELECT key_node_description FROM chapters \
             WHERE novel_id = $1 AND chapter_number = 1",
        )
        .bind(novel.id)
        .fetch_one(&pool)
        .await
        .unwrap()
        .as_deref(),
        Some("当前任务提交可信节点。")
    );
    assert!(!repo
        .record_import_enrichment(novel.id, first.attempt, 1, "world", "genre")
        .await
        .unwrap());
    assert!(!repo
        .fail_import(novel.id, first.attempt, "stale", "stale worker")
        .await
        .unwrap());

    let character_repo = CharacterPgRepository::new(pool.clone());
    let character = Character::new(novel.id, "Durable hero".into(), CharacterRole::Protagonist);
    assert!(character_repo
        .replace_import(novel.id, second.attempt, &[character], &[])
        .await
        .unwrap());
    assert!(repo
        .record_import_enrichment(novel.id, second.attempt, 2, "world", "genre")
        .await
        .is_err());
    assert!(repo
        .record_import_enrichment(novel.id, second.attempt, 1, "world", "genre")
        .await
        .unwrap());
    assert!(repo
        .complete_import(novel.id, second.attempt)
        .await
        .is_err());
    sqlx::query(
        "INSERT INTO canon_story_models (novel_id, model_version, schema_version, prompt_version, content) \
         VALUES ($1, 1, 1, 'durable-import-test-v1', '{}'::jsonb)",
    )
    .bind(novel.id)
    .execute(&pool)
    .await
    .unwrap();
    assert!(!repo.complete_import(novel.id, first.attempt).await.unwrap());
    assert_eq!(acknowledged("import"), 0);
    let before_commit = acknowledged("import");
    assert!(repo
        .complete_import(novel.id, second.attempt)
        .await
        .unwrap());

    let (status, stage, lease): (String, String, Option<chrono::DateTime<chrono::Utc>>) =
        sqlx::query_as(
            "SELECT novel.status::text, job.stage, job.lease_expires_at \
             FROM novels AS novel \
             JOIN novel_import_jobs AS job ON job.novel_id = novel.id \
             WHERE novel.id = $1",
        )
        .bind(novel.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!((status.as_str(), stage.as_str()), ("ready", "completed"));
    assert!(lease.is_none());
    assert_eq!(acknowledged("import") - before_commit, 1);
    let before_replay = acknowledged("import");
    assert!(!repo
        .complete_import(novel.id, second.attempt)
        .await
        .unwrap());
    assert!(repo
        .claim_import(novel.id, user_id)
        .await
        .unwrap()
        .is_none());
    assert_eq!(acknowledged("import"), before_replay);
    let rendered = metrics.render();
    let samples = rendered
        .lines()
        .filter(|line| line.starts_with("novelworld_durable_commit_acknowledgements_total"))
        .collect::<Vec<_>>();
    assert_eq!(
        samples,
        ["novelworld_durable_commit_acknowledgements_total{operation=\"import\"} 1"]
    );
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM novel_import_jobs WHERE novel_id = $1)",
    )
    .bind(novel.id)
    .fetch_one(&pool)
    .await
    .unwrap());
}

/// Seed a legacy-shaped novel whose persisted chapters skip chapter 2.
async fn seed_gapped_novel(
    pool: &PgPool,
    novel_status: &str,
    job: Option<(&str, &str)>,
) -> (Uuid, Uuid) {
    let user_id = Uuid::new_v4();
    let novel_id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, $3)")
        .bind(user_id)
        .bind(format!("gapped-import-{user_id}@test.invalid"))
        .bind("not-a-real-password-hash")
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO novels (id, user_id, title, world_summary, genre, total_chapters, status) \
         VALUES ($1, $2, 'Gapped legacy novel', 'world', 'genre', 2, $3::novel_status)",
    )
    .bind(novel_id)
    .bind(user_id)
    .bind(novel_status)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO chapters (novel_id, chapter_number, content) \
         VALUES ($1, 1, 'A durable first chapter.'), ($1, 3, 'A durable third chapter.')",
    )
    .bind(novel_id)
    .execute(pool)
    .await
    .unwrap();
    if let Some((stage, status)) = job {
        // Recovery orders candidates by age, so the pending job is claimed
        // before any leftover import of a neighbouring test.
        sqlx::query(
            "INSERT INTO novel_import_jobs \
                 (novel_id, stage, status, attempt, lease_expires_at, failure_code, created_at) \
             VALUES ($1, $2, $3, \
                     CASE WHEN $3 = 'in_progress' THEN 1 ELSE 0 END, \
                     CASE WHEN $3 = 'in_progress' THEN NOW() + INTERVAL '2 minutes' END, \
                     CASE WHEN $3 = 'failed' THEN 'legacy_chapters_invalid' END, \
                     NOW() - INTERVAL '500 years')",
        )
        .bind(novel_id)
        .bind(stage)
        .bind(status)
        .execute(pool)
        .await
        .unwrap();
    }
    (user_id, novel_id)
}

#[tokio::test]
async fn resumed_import_with_gapped_chapters_fails_with_reupload_guidance() {
    let pool = connect_test_pool(4).await;
    let (user_id, novel_id) =
        seed_gapped_novel(&pool, "error", Some(("chapters", "pending"))).await;

    let handler = blocking_import_handler(&pool, None);
    assert_eq!(
        handler
            .retry_import(user_id, novel_id)
            .await
            .unwrap_err()
            .to_string(),
        "No parsed chapters are available; re-upload the source"
    );

    let (_stop, stopped) = tokio::sync::watch::channel(false);
    let recovery = handler.spawn_import_recovery(stopped);
    let failure = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let state = sqlx::query_as::<_, (String, Option<String>, String, Option<String>)>(
                "SELECT job.status, job.failure_code, novel.status::text, novel.parse_error \
                 FROM novel_import_jobs AS job \
                 JOIN novels AS novel ON novel.id = job.novel_id \
                 WHERE job.novel_id = $1",
            )
            .bind(novel_id)
            .fetch_one(&pool)
            .await
            .unwrap();
            if state.0 == "failed" {
                break state;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("a gapped import must fail instead of waiting on a provider");
    recovery.abort();
    assert_eq!(
        failure,
        (
            "failed".into(),
            Some("source_unavailable".into()),
            "error".into(),
            Some("No parsed chapters are available; re-upload the source".into()),
        )
    );
}

fn retained_novel_text() -> String {
    format!(
        "第一章 山门\n{}\n第二章 远行\n{}\n",
        "风雨欲来，少年站在山门之前，望着云雾深处的石阶。".repeat(8),
        "他背起行囊，踏上了通往北方冰原的漫漫长路。".repeat(8),
    )
}

struct FakeSourceStorage {
    bytes: Mutex<Option<bytes::Bytes>>,
    fail: bool,
    gate: Option<Arc<tokio::sync::Semaphore>>,
}

impl FakeSourceStorage {
    fn with_bytes(bytes: Option<bytes::Bytes>) -> Self {
        Self {
            bytes: Mutex::new(bytes),
            fail: false,
            gate: None,
        }
    }

    /// The `get` call parks until the test adds a permit; permits persist even
    /// when granted before the worker arrives, so this is race-free.
    fn gated(bytes: bytes::Bytes) -> (Arc<Self>, Arc<tokio::sync::Semaphore>) {
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        (
            Arc::new(Self {
                bytes: Mutex::new(Some(bytes)),
                fail: false,
                gate: Some(gate.clone()),
            }),
            gate,
        )
    }

    fn failing() -> Self {
        Self {
            bytes: Mutex::new(None),
            fail: true,
            gate: None,
        }
    }
}

#[async_trait::async_trait]
impl SourceFileStorage for FakeSourceStorage {
    async fn put(&self, _key: &str, _data: bytes::Bytes) -> anyhow::Result<()> {
        Ok(())
    }

    async fn get(&self, _key: &str) -> anyhow::Result<Option<bytes::Bytes>> {
        if self.fail {
            anyhow::bail!("simulated object storage read failure");
        }
        if let Some(gate) = &self.gate {
            gate.acquire().await.unwrap().forget();
        }
        Ok(self.bytes.lock().unwrap().clone())
    }

    async fn delete(&self, _key: &str) -> anyhow::Result<()> {
        Ok(())
    }
}

/// Models an uploader paused after its PUT became possible while the cleanup
/// worker claims and completes the pre-upload reservation. The PUT then
/// returns success, so acceptance must restore a deletion intent when its
/// reservation check fails.
struct CleanupWinsDuringPut {
    pool: PgPool,
    uploaded_key: Arc<Mutex<Option<String>>>,
}

#[async_trait::async_trait]
impl SourceFileStorage for CleanupWinsDuringPut {
    async fn put(&self, key: &str, _data: bytes::Bytes) -> anyhow::Result<()> {
        let completed = sqlx::query("DELETE FROM source_file_deletions WHERE object_key = $1")
            .bind(key)
            .execute(&self.pool)
            .await?;
        anyhow::ensure!(
            completed.rows_affected() == 1,
            "test cleanup did not complete the upload reservation"
        );
        *self.uploaded_key.lock().unwrap() = Some(key.to_owned());
        Ok(())
    }

    async fn get(&self, _key: &str) -> anyhow::Result<Option<bytes::Bytes>> {
        Ok(None)
    }

    async fn delete(&self, _key: &str) -> anyhow::Result<()> {
        Ok(())
    }
}

async fn insert_test_user(pool: &PgPool, label: &str) -> Uuid {
    let user_id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, $3)")
        .bind(user_id)
        .bind(format!("{label}-{user_id}@test.invalid"))
        .bind("not-a-real-password-hash")
        .execute(pool)
        .await
        .unwrap();
    user_id
}

async fn delete_fixture_user(pool: &PgPool, user_id: Uuid) {
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn chapter_translation_cache_is_durable_single_owner_fenced_and_cascades() {
    let pool = connect_test_pool(4).await;
    let user_id = insert_test_user(&pool, "chapter-translation-cache").await;
    let novel_id = Uuid::new_v4();
    let chapter_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO novels (id, user_id, title, total_chapters, status) \
         VALUES ($1, $2, 'Translation cache contract', 1, 'ready')",
    )
    .bind(novel_id)
    .bind(user_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO chapters (id, novel_id, chapter_number, content) \
         VALUES ($1, $2, 1, 'English source')",
    )
    .bind(chapter_id)
    .bind(novel_id)
    .execute(&pool)
    .await
    .unwrap();

    let repository = PgChapterTranslationRepository::new(pool.clone());
    let second_instance = PgChapterTranslationRepository::new(pool.clone());
    let source_hash = vec![7_u8; 32];
    let key = ChapterTranslationKey {
        chapter_id,
        source_sha256: &source_hash,
        profile: "zh-cn-v1",
    };
    let (first, second) = tokio::join!(repository.begin(key), second_instance.begin(key));
    let outcomes = [first.unwrap(), second.unwrap()];
    let attempt = outcomes
        .iter()
        .find_map(|outcome| match outcome {
            BeginChapterTranslation::Acquired { attempt } => Some(*attempt),
            _ => None,
        })
        .expect("one concurrent request must own the translation lease");
    assert_eq!(
        outcomes
            .iter()
            .filter(|outcome| matches!(outcome, BeginChapterTranslation::Acquired { .. }))
            .count(),
        1
    );
    assert_eq!(
        outcomes
            .iter()
            .filter(|outcome| matches!(outcome, BeginChapterTranslation::InProgress { .. }))
            .count(),
        1
    );
    assert!(!repository
        .complete(key, attempt + 1, "错误的旧 owner")
        .await
        .unwrap());
    assert!(repository
        .complete(key, attempt, "持久化译文")
        .await
        .unwrap());
    assert_eq!(
        second_instance.find_ready(key).await.unwrap().as_deref(),
        Some("持久化译文")
    );
    assert!(matches!(
        second_instance.begin(key).await.unwrap(),
        BeginChapterTranslation::Ready(content) if content == "持久化译文"
    ));

    let retry_hash = vec![8_u8; 32];
    let retry_key = ChapterTranslationKey {
        chapter_id,
        source_sha256: &retry_hash,
        profile: "zh-cn-v1",
    };
    let retry_attempt = match repository.begin(retry_key).await.unwrap() {
        BeginChapterTranslation::Acquired { attempt } => attempt,
        outcome => panic!("unexpected first retry-key outcome: {outcome:?}"),
    };
    assert!(repository
        .fail(retry_key, retry_attempt, "provider")
        .await
        .unwrap());
    assert!(matches!(
        repository.begin(retry_key).await.unwrap(),
        BeginChapterTranslation::InProgress { .. }
    ));
    sqlx::query(
        "UPDATE chapter_translations SET retry_after_at = NOW() - INTERVAL '1 second' \
         WHERE chapter_id = $1 AND source_sha256 = $2 AND profile = $3",
    )
    .bind(chapter_id)
    .bind(&retry_hash)
    .bind("zh-cn-v1")
    .execute(&pool)
    .await
    .unwrap();
    let reclaimed_attempt = match second_instance.begin(retry_key).await.unwrap() {
        BeginChapterTranslation::Acquired { attempt } => attempt,
        outcome => panic!("unexpected reclaimed outcome: {outcome:?}"),
    };
    assert_eq!(reclaimed_attempt, retry_attempt + 1);
    assert!(!repository
        .complete(retry_key, retry_attempt, "stale result")
        .await
        .unwrap());
    assert!(second_instance
        .complete(retry_key, reclaimed_attempt, "fresh result")
        .await
        .unwrap());

    let orphan_hash = vec![9_u8; 32];
    let orphan_key = ChapterTranslationKey {
        chapter_id,
        source_sha256: &orphan_hash,
        profile: "zh-cn-v1",
    };
    let orphan_attempt = match repository.begin(orphan_key).await.unwrap() {
        BeginChapterTranslation::Acquired { attempt } => attempt,
        outcome => panic!("unexpected orphan-key outcome: {outcome:?}"),
    };
    assert!(matches!(
        second_instance.begin(orphan_key).await.unwrap(),
        BeginChapterTranslation::InProgress { .. }
    ));
    sqlx::query(
        "UPDATE chapter_translations SET lease_expires_at = NOW() - INTERVAL '1 second' \
         WHERE chapter_id = $1 AND source_sha256 = $2 AND profile = $3",
    )
    .bind(chapter_id)
    .bind(&orphan_hash)
    .bind("zh-cn-v1")
    .execute(&pool)
    .await
    .unwrap();
    let orphan_reclaimed_attempt = match second_instance.begin(orphan_key).await.unwrap() {
        BeginChapterTranslation::Acquired { attempt } => attempt,
        outcome => panic!("unexpected orphan reclaim outcome: {outcome:?}"),
    };
    assert_eq!(orphan_reclaimed_attempt, orphan_attempt + 1);
    assert!(!repository
        .complete(orphan_key, orphan_attempt, "stale orphan result")
        .await
        .unwrap());
    assert!(second_instance
        .complete(
            orphan_key,
            orphan_reclaimed_attempt,
            "reclaimed orphan result",
        )
        .await
        .unwrap());

    sqlx::query("DELETE FROM chapters WHERE id = $1")
        .bind(chapter_id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(repository.find_ready(key).await.unwrap().is_none());
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM chapter_translations WHERE chapter_id = $1",
        )
        .bind(chapter_id)
        .fetch_one(&pool)
        .await
        .unwrap(),
        0
    );
    delete_fixture_user(&pool, user_id).await;
}

#[tokio::test]
async fn narrative_node_first_writer_is_immutable_under_concurrent_and_repeated_save() {
    let pool = connect_test_pool(4).await;
    let user_id = insert_test_user(&pool, "private-node-first-writer").await;
    let novel_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO novels (id, user_id, title, total_chapters, status) \
         VALUES ($1, $2, 'Private branch race', 1, 'ready')",
    )
    .bind(novel_id)
    .bind(user_id)
    .execute(&pool)
    .await
    .unwrap();

    let mut first = NarrativeNode::new(
        novel_id,
        1,
        "first candidate".into(),
        vec![NarrativeChoice {
            index: 0,
            text: "first option".into(),
            hint: "first hint".into(),
            generated_consequence: None,
        }],
    )
    .with_anchor_quote("first anchor".into())
    .for_user(user_id);
    first.created_at = chrono::DateTime::from_timestamp_micros(1_700_000_000_000_000).unwrap();
    let mut second = NarrativeNode::new(
        novel_id,
        1,
        "second candidate".into(),
        vec![NarrativeChoice {
            index: 0,
            text: "second option".into(),
            hint: "second hint".into(),
            generated_consequence: None,
        }],
    )
    .with_anchor_quote("second anchor".into())
    .for_user(user_id);
    second.created_at = chrono::DateTime::from_timestamp_micros(1_700_000_001_000_000).unwrap();
    let left_repo = PgNarrativeNodeRepository::new(pool.clone());
    let right_repo = PgNarrativeNodeRepository::new(pool.clone());
    let (left, right) = tokio::join!(
        async {
            left_repo.save(&first).await.unwrap();
            left_repo
                .find_by_chapter(novel_id, 1, Some(user_id))
                .await
                .unwrap()
                .unwrap()
        },
        async {
            right_repo.save(&second).await.unwrap();
            right_repo
                .find_by_chapter(novel_id, 1, Some(user_id))
                .await
                .unwrap()
                .unwrap()
        }
    );

    assert_eq!(left.id, right.id);
    assert_eq!(left.description, right.description);
    assert_eq!(left.anchor_quote, right.anchor_quote);
    assert_eq!(left.choices[0].text, right.choices[0].text);
    assert_eq!(left.created_at, right.created_at);
    let winning_candidate = if left.id == first.id { &first } else { &second };
    assert_eq!(left.id, winning_candidate.id);
    assert_eq!(left.description, winning_candidate.description);
    assert_eq!(left.anchor_quote, winning_candidate.anchor_quote);
    assert_eq!(left.choices[0].text, winning_candidate.choices[0].text);
    assert_eq!(left.created_at, winning_candidate.created_at);

    let losing_candidate = if left.id == first.id { &second } else { &first };
    let repeated_repo = PgNarrativeNodeRepository::new(pool.clone());
    let (first_repeat, second_repeat) = tokio::join!(
        repeated_repo.save(losing_candidate),
        repeated_repo.save(losing_candidate)
    );
    first_repeat.unwrap();
    second_repeat.unwrap();
    let durable = repeated_repo
        .find_by_chapter(novel_id, 1, Some(user_id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(durable.id, left.id);
    assert_eq!(durable.description, left.description);
    assert_eq!(durable.anchor_quote, left.anchor_quote);
    assert_eq!(durable.choices[0].text, left.choices[0].text);
    assert_eq!(durable.created_at, left.created_at);

    sqlx::query("DELETE FROM novels WHERE id = $1")
        .bind(novel_id)
        .execute(&pool)
        .await
        .unwrap();
    delete_fixture_user(&pool, user_id).await;
}

async fn poll_import_state(
    pool: &PgPool,
    novel_id: Uuid,
    predicate: impl Fn(&(String, String, String, Option<String>, i64)) -> bool,
) -> (String, String, String, Option<String>, i64) {
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let state = sqlx::query_as::<_, (String, String, String, Option<String>, i64)>(
                "SELECT novel.status::text, job.stage, job.status, job.failure_code, \
                        (SELECT COUNT(*) FROM chapters WHERE novel_id = novel.id) \
                 FROM novels AS novel \
                 JOIN novel_import_jobs AS job ON job.novel_id = novel.id \
                 WHERE novel.id = $1",
            )
            .bind(novel_id)
            .fetch_one(pool)
            .await
            .unwrap();
            if predicate(&state) {
                break state;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("import state did not reach the expected condition")
}

struct BoundaryRepairLlm(Mutex<Option<tokio::sync::oneshot::Receiver<()>>>);

#[async_trait::async_trait]
impl LlmPort for BoundaryRepairLlm {
    async fn chat_json(
        &self,
        _user_id: Uuid,
        task: NovelLlmTask,
        _prompt: &str,
    ) -> anyhow::Result<String> {
        match task {
            NovelLlmTask::ChapterBoundaryDetection => {
                let resume = self.0.lock().unwrap().take().expect("one repair round");
                resume.await?;
                // Line 1 is the retained heading and line 2 starts the first part.
                let boundaries = (3..=34)
                    .map(|line| serde_json::json!({ "line": line }))
                    .collect::<Vec<_>>();
                Ok(serde_json::json!({ "boundaries": boundaries }).to_string())
            }
            NovelLlmTask::CharacterExtraction => {
                anyhow::bail!("synthetic test ends after the accepted repair")
            }
            _ => panic!("unexpected import task: {task:?}"),
        }
    }
}

async fn import_chapter_snapshot(pool: &PgPool, novel_id: Uuid) -> serde_json::Value {
    sqlx::query_scalar(
        "SELECT jsonb_build_object( \
             'chapters', (SELECT jsonb_agg(to_jsonb(c) ORDER BY chapter_number) \
                          FROM chapters AS c WHERE c.novel_id = $1), \
             'chunks', (SELECT jsonb_agg(to_jsonb(chunk) ORDER BY c.chapter_number, chunk.chunk_index) \
                        FROM chapter_chunks AS chunk JOIN chapters AS c ON c.id = chunk.chapter_id \
                        WHERE c.novel_id = $1))",
    )
    .bind(novel_id)
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn boundary_repair_budget_protects_durable_chapters_and_lore_chunks() {
    use std::fmt::Write as _;

    let pool = connect_test_pool(4).await;
    let user_id = insert_test_user(&pool, "boundary-repair-budget").await;
    let chapter_repo = ChapterPgRepository::new(pool.clone());
    let prose = "The travelers share supplies as they cross the island. ";
    let missing_headings = prose.repeat(38);
    let short_chapter = prose.repeat(3);
    for (chapter_count, allowed) in [(60, true), (571, false)] {
        let mut raw = String::from("Chapter 1\n");
        for part in 1..=33 {
            writeln!(raw, "Scene {part}. {missing_headings}").unwrap();
        }
        for chapter in 2..=chapter_count {
            writeln!(raw, "Chapter {chapter}\n{short_chapter}").unwrap();
        }
        let (resume, paused) = tokio::sync::oneshot::channel();
        let mut handler = blocking_import_handler(&pool, None);
        Arc::get_mut(&mut handler).unwrap().llm =
            Arc::new(BoundaryRepairLlm(Mutex::new(Some(paused))));
        let novel_id = handler
            .handle_import(ImportNovelCommand {
                user_id,
                title: "Synthetic boundary repair".into(),
                author: None,
                raw_content: Some(raw),
                source_bytes: None,
                deviation_mode: None,
            })
            .await
            .expect("the original source must pass production import admission");
        let original = chapter_repo.find_by_novel(novel_id).await.unwrap();
        assert_eq!(original.len(), chapter_count);
        assert!(original[0].content.len() > 60_000);
        let before = import_chapter_snapshot(&pool, novel_id).await;
        assert!(before["chunks"].as_array().unwrap().len() > chapter_count);
        resume.send(()).unwrap();

        let state = poll_import_state(&pool, novel_id, |state| state.2 == "failed").await;
        let after = import_chapter_snapshot(&pool, novel_id).await;
        assert_eq!(state.1, "chapters");
        if allowed {
            assert_eq!(state.3.as_deref(), Some("character_analysis_failed"));
            let repaired = chapter_repo.find_by_novel(novel_id).await.unwrap();
            assert_eq!(repaired.len(), chapter_count + 32);
            assert!(repaired[0].content.starts_with("Chapter 1\nScene 1. "));
            for (part, chapter) in (2..=33).zip(&repaired[1..33]) {
                assert_eq!(chapter.chapter_number, part);
                assert!(chapter.content.starts_with(&format!("Scene {part}. ")));
            }
            assert_eq!(repaired[33].chapter_number, 34);
            assert_eq!(repaired[33].content, original[1].content);
            let chunks = after["chunks"].as_array().unwrap();
            assert!(chunks.len() > repaired.len());
            let original_id = serde_json::json!(original[0].id);
            assert!(chunks
                .iter()
                .all(|chunk| chunk["chapter_id"] != original_id));
        } else {
            assert_eq!(state.3.as_deref(), Some("processing_budget_exceeded"));
            assert!(
                before == after,
                "an over-budget repair replaced the accepted chapter or lore snapshot"
            );
            let novel = handler
                .novel_repo
                .find_by_id(novel_id)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                novel.parse_error.as_deref(),
                Some("Import exceeded the processing budget; re-upload a shorter source")
            );
        }
        sqlx::query("DELETE FROM novels WHERE id = $1")
            .bind(novel_id)
            .execute(&pool)
            .await
            .unwrap();
    }
    delete_fixture_user(&pool, user_id).await;
}

// Global claims must not consume another test's upload reservation.
static SOURCE_DELETION_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test]
async fn retained_import_accepts_at_source_stage_and_replays_chapters() {
    let _source_deletion_test = SOURCE_DELETION_TEST_LOCK.lock().await;
    let pool = connect_test_pool(4).await;
    let user_id = insert_test_user(&pool, "retained-replay").await;
    let text = retained_novel_text();
    let (storage, gate) = FakeSourceStorage::gated(bytes::Bytes::from(text.clone()));
    let handler = blocking_import_handler(&pool, Some(storage));
    let novel_id = handler
        .handle_import(ImportNovelCommand {
            user_id,
            title: "Retained replay".into(),
            author: None,
            raw_content: Some(text),
            source_bytes: Some(bytes::Bytes::from(retained_novel_text())),
            deviation_mode: None,
        })
        .await
        .unwrap();

    // Acceptance committed the source-stage boundary; the worker is parked on
    // the gated read, so no chapters exist yet and the stage is still `source`.
    let state = poll_import_state(&pool, novel_id, |state| state.1 == "source").await;
    assert_eq!(
        state,
        (
            "parsing".into(),
            "source".into(),
            "in_progress".into(),
            None,
            0
        )
    );

    gate.add_permits(1);
    let state = poll_import_state(&pool, novel_id, |state| state.1 == "chapters").await;
    assert_eq!(
        state,
        (
            "parsing".into(),
            "chapters".into(),
            "in_progress".into(),
            None,
            2
        )
    );
    let chapters: Vec<(i32, String)> = sqlx::query_as(
        "SELECT chapter_number, content FROM chapters \
         WHERE novel_id = $1 ORDER BY chapter_number",
    )
    .bind(novel_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(chapters.len(), 2);
    assert_eq!(chapters[0].0, 1);
    assert!(chapters[0].1.contains("山门之前"));
    assert_eq!(chapters[1].0, 2);
    assert!(chapters[1].1.contains("北方冰原"));
}

#[tokio::test]
async fn source_stage_jobs_are_claimable_at_the_source_boundary() {
    let _source_deletion_test = SOURCE_DELETION_TEST_LOCK.lock().await;
    let pool = connect_test_pool(4).await;
    let user_id = insert_test_user(&pool, "source-claim").await;
    let mut novel = Novel::create(user_id, "Source claim".into(), None);
    novel.retain_source_file(format!("source-files/{user_id}/{}", novel.id));
    PgSourceFileDeletionRepository::new(pool.clone())
        .reserve_upload(
            novel.file_key.as_deref().unwrap(),
            chrono::Utc::now() + chrono::Duration::minutes(5),
        )
        .await
        .unwrap();
    let repo = NovelPgRepository::new(pool.clone());
    repo.create_source_import(&novel).await.unwrap();

    let candidates = repo.recoverable_imports(100).await.unwrap();
    assert!(
        candidates
            .iter()
            .any(|candidate| candidate.novel_id == novel.id),
        "a pending source-stage job must be a recovery candidate"
    );
    // The claim is fenced by (novel_id, attempt) and treats `source` like any
    // other resumable stage; the claimed worker then replays the object.
    let claim = repo.claim_import(novel.id, user_id).await.unwrap().unwrap();
    assert_eq!(claim.stage, ImportStage::Source);
    assert!(claim.attempt >= 1);
}

/// Seed a source-stage import that already failed once, so the retry endpoint
/// (not a recovery scan) is the only actor that can resume it. This keeps the
/// test deterministic while other tests' recovery loops run concurrently.
async fn seed_failed_source_import(pool: &PgPool, user_id: Uuid, novel: &Novel) {
    PgSourceFileDeletionRepository::new(pool.clone())
        .reserve_upload(
            novel.file_key.as_deref().unwrap(),
            chrono::Utc::now() + chrono::Duration::minutes(5),
        )
        .await
        .unwrap();
    let repo = NovelPgRepository::new(pool.clone());
    repo.create_source_import(novel).await.unwrap();
    let claim = repo.claim_import(novel.id, user_id).await.unwrap().unwrap();
    assert_eq!(claim.stage, ImportStage::Source);
    assert!(repo
        .fail_import(novel.id, claim.attempt, "seeded_failure", "seeded")
        .await
        .unwrap());
}

#[tokio::test]
async fn source_stage_retry_stores_distinct_recovery_guidance() {
    let _source_deletion_test = SOURCE_DELETION_TEST_LOCK.lock().await;
    let pool = connect_test_pool(4).await;
    let user_id = insert_test_user(&pool, "source-retry-guidance").await;
    for (storage, code, guidance) in [
        (
            FakeSourceStorage::with_bytes(None),
            "source_missing",
            "The retained source file is missing; re-upload the source",
        ),
        (
            FakeSourceStorage::failing(),
            "source_storage_unavailable",
            "Source storage is unavailable; retry the import",
        ),
        (
            FakeSourceStorage::with_bytes(Some(bytes::Bytes::from_static(b"PK\x03\x04"))),
            "source_invalid",
            "The retained source file cannot be parsed; re-upload the source",
        ),
    ] {
        let mut novel = Novel::create(user_id, code.into(), None);
        novel.retain_source_file(format!("source-files/{user_id}/{}", novel.id));
        seed_failed_source_import(&pool, user_id, &novel).await;

        let handler = blocking_import_handler(&pool, Some(Arc::new(storage)));
        handler.retry_import(user_id, novel.id).await.unwrap();
        let state = poll_import_state(&pool, novel.id, |state| {
            state.2 == "failed" && state.3.as_deref() != Some("seeded_failure")
        })
        .await;
        assert_eq!(
            state,
            (
                "error".into(),
                "source".into(),
                "failed".into(),
                Some(code.into()),
                0,
            )
        );
        let parse_error: Option<String> =
            sqlx::query_scalar("SELECT parse_error FROM novels WHERE id = $1")
                .bind(novel.id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(parse_error.as_deref(), Some(guidance), "{code}");
    }
}

#[tokio::test]
async fn replayed_chapter_replacement_is_fenced_and_replaces_legacy_rows() {
    let _source_deletion_test = SOURCE_DELETION_TEST_LOCK.lock().await;
    let pool = connect_test_pool(4).await;
    let user_id = insert_test_user(&pool, "replay-fence").await;
    let mut novel = Novel::create(user_id, "Fenced replay".into(), None);
    novel.retain_source_file(format!("source-files/{user_id}/{}", novel.id));
    PgSourceFileDeletionRepository::new(pool.clone())
        .reserve_upload(
            novel.file_key.as_deref().unwrap(),
            chrono::Utc::now() + chrono::Duration::minutes(5),
        )
        .await
        .unwrap();
    let repo = NovelPgRepository::new(pool.clone());
    repo.create_source_import(&novel).await.unwrap();
    let claim = repo.claim_import(novel.id, user_id).await.unwrap().unwrap();
    assert_eq!(claim.stage, ImportStage::Source);

    // Legacy partial/gapped chapters that the replay must replace.
    sqlx::query(
        "INSERT INTO chapters (id, novel_id, chapter_number, content) \
         VALUES ($1, $2, 1, 'Legacy first chapter'), ($3, $2, 3, 'Legacy gapped chapter')",
    )
    .bind(Uuid::new_v4())
    .bind(novel.id)
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .unwrap();

    let replayed = vec![
        Chapter::new(novel.id, 1, None, "Replayed first chapter".repeat(4)),
        Chapter::new(novel.id, 2, None, "Replayed second chapter".repeat(4)),
    ];
    // A stale attempt cannot replace chapters or advance the stage.
    assert!(!repo
        .replace_import_chapters(novel.id, claim.attempt + 1, &replayed)
        .await
        .unwrap());
    let stage: String =
        sqlx::query_scalar("SELECT stage FROM novel_import_jobs WHERE novel_id = $1")
            .bind(novel.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stage, "source");
    let legacy_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chapters WHERE novel_id = $1")
        .bind(novel.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(legacy_count, 2);

    assert!(repo
        .replace_import_chapters(novel.id, claim.attempt, &replayed)
        .await
        .unwrap());
    let state: (String, i64) = sqlx::query_as(
        "SELECT job.stage, (SELECT COUNT(*) FROM chapters WHERE novel_id = novel.id) \
         FROM novels AS novel JOIN novel_import_jobs AS job ON job.novel_id = novel.id \
         WHERE novel.id = $1",
    )
    .bind(novel.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(state, ("chapters".into(), 2));
    let contents: Vec<String> = sqlx::query_scalar(
        "SELECT content FROM chapters WHERE novel_id = $1 ORDER BY chapter_number",
    )
    .bind(novel.id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(contents[0].starts_with("Replayed first chapter"));
    assert!(contents[1].starts_with("Replayed second chapter"));

    let repaired = vec![
        Chapter::new(novel.id, 1, None, "Repaired first chapter".repeat(4)),
        Chapter::new(novel.id, 2, None, "Repaired second chapter".repeat(4)),
        Chapter::new(novel.id, 3, None, "Repaired third chapter".repeat(4)),
    ];
    assert!(repo
        .replace_import_chapters(novel.id, claim.attempt, &repaired)
        .await
        .unwrap());
    let repaired_state: (String, i64) = sqlx::query_as(
        "SELECT job.stage, (SELECT COUNT(*) FROM chapters WHERE novel_id = novel.id) \
         FROM novels AS novel JOIN novel_import_jobs AS job ON job.novel_id = novel.id \
         WHERE novel.id = $1",
    )
    .bind(novel.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(repaired_state, ("chapters".into(), 3));
}

#[tokio::test]
async fn failed_source_import_retries_from_the_retained_object() {
    let _source_deletion_test = SOURCE_DELETION_TEST_LOCK.lock().await;
    let pool = connect_test_pool(4).await;
    let user_id = insert_test_user(&pool, "source-retry").await;
    let mut novel = Novel::create(user_id, "Retried source".into(), None);
    novel.retain_source_file(format!("source-files/{user_id}/{}", novel.id));
    seed_failed_source_import(&pool, user_id, &novel).await;

    // The retained object becomes readable; the retry endpoint resumes the
    // import without a new upload.
    let storage = Arc::new(FakeSourceStorage::with_bytes(Some(bytes::Bytes::from(
        retained_novel_text(),
    ))));
    let handler = blocking_import_handler(&pool, Some(storage));
    handler.retry_import(user_id, novel.id).await.unwrap();
    let state = poll_import_state(&pool, novel.id, |state| state.1 == "chapters").await;
    assert_eq!(
        state,
        (
            "parsing".into(),
            "chapters".into(),
            "in_progress".into(),
            None,
            2
        )
    );
}

#[tokio::test]
async fn import_claims_are_capped_and_terminate_with_budget_exhausted() {
    let pool = connect_test_pool(4).await;
    let user_id = insert_test_user(&pool, "import-budget").await;
    let repo = NovelPgRepository::new(pool.clone());
    let contender = NovelPgRepository::new(pool.clone());
    #[derive(Debug, PartialEq, sqlx::FromRow)]
    struct ImportState {
        job_status: String,
        stage: String,
        attempt: i64,
        lease_expires_at: Option<chrono::DateTime<chrono::Utc>>,
        failure_code: Option<String>,
        novel_status: String,
        parse_error: Option<String>,
        job_updated_at: chrono::DateTime<chrono::Utc>,
        novel_updated_at: chrono::DateTime<chrono::Utc>,
    }
    let read_state = async |novel_id| {
        sqlx::query_as::<_, ImportState>(
            "SELECT job.status AS job_status, job.stage, job.attempt, job.lease_expires_at,
                    job.failure_code, novel.status::text AS novel_status, novel.parse_error,
                    job.updated_at AS job_updated_at, novel.updated_at AS novel_updated_at
             FROM novel_import_jobs AS job JOIN novels AS novel ON novel.id = job.novel_id
             WHERE novel.id = $1",
        )
        .bind(novel_id)
        .fetch_one(&pool)
        .await
        .unwrap()
    };

    let expire = async |id| {
        assert_eq!(
            sqlx::query("UPDATE novel_import_jobs SET lease_expires_at = NOW() - INTERVAL '1 second' WHERE novel_id = $1")
                .bind(id).execute(&pool).await.unwrap().rows_affected(),
            1
        );
    };
    #[derive(Debug)]
    enum Ending {
        Complete,
        Expire,
        Fail,
        RenewAfterExpiry,
    }
    assert_eq!(MAX_IMPORT_ATTEMPTS, 3);
    let histories = (0..4).flat_map(|expired_prefix| {
        [
            Ending::Complete,
            Ending::Expire,
            Ending::Fail,
            Ending::RenewAfterExpiry,
        ]
        .into_iter()
        .map(move |ending| (expired_prefix, ending))
    });
    for (expired_prefix, ending) in histories {
        let novel = Novel::create(
            user_id,
            format!("Budget ceiling: {expired_prefix} {ending:?}"),
            None,
        );
        let id = novel.id;
        let chapter = Chapter::new(
            id,
            1,
            None,
            "A durable source chapter for the budget ceiling.".repeat(4),
        );
        repo.create_import(&novel, &[chapter]).await.unwrap();

        for expected_attempt in 1..MAX_IMPORT_ATTEMPTS {
            let claim = repo.claim_import(id, user_id).await.unwrap().unwrap();
            assert_eq!(claim.attempt, expected_attempt);
            if expired_prefix & (1 << (expected_attempt - 1)) != 0 {
                expire(id).await;
            } else {
                assert!(repo
                    .fail_import(id, claim.attempt, "seeded_failure", "seeded")
                    .await
                    .unwrap());
            }
        }
        let final_claim = repo.claim_import(id, user_id).await.unwrap().unwrap();
        assert_eq!(final_claim.attempt, MAX_IMPORT_ATTEMPTS);
        assert_eq!(final_claim.stage, ImportStage::Chapters);
        let live = read_state(id).await;
        assert_eq!(live.job_status, "in_progress");
        assert_eq!(live.novel_status, "parsing");
        let live_lease = live.lease_expires_at.expect("the final claim has a lease");

        assert!(contender.claim_import(id, user_id).await.unwrap().is_none());
        assert_eq!(
            read_state(id).await,
            live,
            "a missed claim must preserve the live final lease and novel"
        );
        for stale in 1..final_claim.attempt {
            assert!(!contender.renew_import(id, stale).await.unwrap());
            assert_eq!(
                read_state(id).await,
                live,
                "stale renewal for attempt {stale}"
            );
            assert!(!contender
                .fail_import(id, stale, "stale_failure", "stale")
                .await
                .unwrap());
            assert_eq!(
                read_state(id).await,
                live,
                "stale failure for attempt {stale}"
            );
        }
        assert!(repo.renew_import(id, final_claim.attempt).await.unwrap());
        assert!(read_state(id).await.lease_expires_at.unwrap() >= live_lease);

        if matches!(ending, Ending::RenewAfterExpiry) {
            expire(id).await;
            let expired = read_state(id).await;
            assert!(repo.renew_import(id, final_claim.attempt).await.unwrap());
            let renewed = read_state(id).await;
            assert!(renewed.lease_expires_at > expired.lease_expires_at);
            assert!(renewed.lease_expires_at >= Some(live_lease));
            assert_eq!(
                renewed,
                ImportState {
                    lease_expires_at: renewed.lease_expires_at,
                    job_updated_at: renewed.job_updated_at,
                    ..expired
                }
            );
            assert!(contender.claim_import(id, user_id).await.unwrap().is_none());
            assert_eq!(
                read_state(id).await,
                renewed,
                "renewed lease survives claim"
            );
        }
        match ending {
            Ending::Complete | Ending::RenewAfterExpiry => {
                let characters = CharacterPgRepository::new(pool.clone());
                let character =
                    Character::new(id, "Final-attempt hero".into(), CharacterRole::Protagonist);
                assert!(characters
                    .replace_import(id, final_claim.attempt, &[character], &[])
                    .await
                    .unwrap());
                assert!(repo
                    .record_import_enrichment(id, final_claim.attempt, 1, "world", "genre")
                    .await
                    .unwrap());
                sqlx::query(
                    "INSERT INTO canon_story_models (novel_id, model_version, schema_version, prompt_version, content)
                     VALUES ($1, 1, 1, 'durable-import-test-v1', '{}'::jsonb)",
                ).bind(id).execute(&pool).await.unwrap();
                assert!(!contender
                    .complete_import(id, final_claim.attempt - 1)
                    .await
                    .unwrap());
                assert!(repo.complete_import(id, final_claim.attempt).await.unwrap());
                let ready = read_state(id).await;
                assert_eq!(ready.job_status, "completed");
                assert_eq!(ready.stage, "completed");
                assert_eq!(ready.attempt, MAX_IMPORT_ATTEMPTS);
                assert_eq!(ready.lease_expires_at, None);
                assert_eq!(ready.failure_code, None);
                assert_eq!(ready.novel_status, "ready");
                assert_eq!(ready.parse_error, None);
                assert!(contender.claim_import(id, user_id).await.unwrap().is_none());
                assert_eq!(read_state(id).await, ready);
                continue;
            }
            Ending::Expire => {
                expire(id).await;
                assert!(repo
                    .recoverable_imports(100)
                    .await
                    .unwrap()
                    .iter()
                    .any(|candidate| candidate.novel_id == id));
            }
            Ending::Fail => {
                assert!(repo
                    .fail_import(id, final_claim.attempt, "seeded_failure", "seeded")
                    .await
                    .unwrap());
                let failed = read_state(id).await;
                assert_eq!(failed.job_status, "failed");
                assert_eq!(failed.failure_code.as_deref(), Some("seeded_failure"));
                assert_eq!(failed.novel_status, "error");
            }
        }

        assert!(contender.claim_import(id, user_id).await.unwrap().is_none());
        let terminal = read_state(id).await;
        assert_eq!(terminal.job_status, "failed");
        assert_eq!(terminal.stage, "chapters");
        assert_eq!(terminal.attempt, MAX_IMPORT_ATTEMPTS);
        assert_eq!(terminal.lease_expires_at, None);
        assert_eq!(terminal.failure_code.as_deref(), Some("budget_exhausted"));
        assert_eq!(terminal.novel_status, "error");
        assert_eq!(
            terminal.parse_error.as_deref(),
            Some(IMPORT_BUDGET_EXHAUSTED_MESSAGE)
        );
        assert!(!repo.renew_import(id, final_claim.attempt).await.unwrap());
        assert_eq!(
            read_state(id).await,
            terminal,
            "exhaustion fences the final token"
        );
        assert!(!repo
            .recoverable_imports(100)
            .await
            .unwrap()
            .iter()
            .any(|candidate| candidate.novel_id == id));
        assert!(contender.claim_import(id, user_id).await.unwrap().is_none());
        assert_eq!(read_state(id).await, terminal);
        assert_eq!(
            blocking_import_handler(&pool, None)
                .retry_import(user_id, id)
                .await
                .unwrap_err()
                .to_string(),
            IMPORT_BUDGET_EXHAUSTED_MESSAGE
        );
        assert_eq!(read_state(id).await, terminal);
    }
}

#[tokio::test(flavor = "current_thread")]
async fn complete_import_rejects_gapped_chapters_with_matching_count() {
    let recorder = metrics_exporter_prometheus::PrometheusBuilder::new().build_recorder();
    let metrics = recorder.handle();
    let _recorder_guard = metrics::set_default_local_recorder(&recorder);
    let acknowledged = |operation: &str| -> u64 {
        let key = format!(
            "novelworld_durable_commit_acknowledgements_total{{operation=\"{operation}\"}} "
        );
        metrics
            .render()
            .lines()
            .find_map(|line| line.strip_prefix(&key).map(|value| value.parse().unwrap()))
            .unwrap_or(0)
    };
    let pool = connect_test_pool(2).await;
    let (_, novel_id) =
        seed_gapped_novel(&pool, "parsing", Some(("enriched", "in_progress"))).await;
    sqlx::query("INSERT INTO characters (novel_id, name) VALUES ($1, 'Gapped hero')")
        .bind(novel_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO canon_story_models \
             (novel_id, model_version, schema_version, prompt_version, content) \
         VALUES ($1, 1, 1, 'gapped-import-test-v1', '{}'::jsonb)",
    )
    .bind(novel_id)
    .execute(&pool)
    .await
    .unwrap();

    let repo = NovelPgRepository::new(pool.clone());
    assert!(repo.complete_import(novel_id, 1).await.is_err());
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT status::text FROM novels WHERE id = $1")
            .bind(novel_id)
            .fetch_one(&pool)
            .await
            .unwrap(),
        "parsing"
    );

    // Contiguous again, but tabs and newlines survive a default BTRIM(): a
    // chapter that carries no readable character must still block publication.
    sqlx::query(
        "UPDATE chapters SET chapter_number = 2, content = $2 \
         WHERE novel_id = $1 AND chapter_number = 3",
    )
    .bind(novel_id)
    .bind("\t\n \t")
    .execute(&pool)
    .await
    .unwrap();
    assert!(repo.complete_import(novel_id, 1).await.is_err());

    // Non-ASCII whitespace survives a POSIX [:space:] test under LC_CTYPE=C,
    // while Rust str::trim() strips it: publication must agree with Rust
    // regardless of the database locale.
    sqlx::query("UPDATE chapters SET content = $2 WHERE novel_id = $1 AND chapter_number = 2")
        .bind(novel_id)
        .bind("\u{00a0}\u{3000}")
        .execute(&pool)
        .await
        .unwrap();
    assert!(repo.complete_import(novel_id, 1).await.is_err());

    sqlx::query(
        "UPDATE chapters SET content = 'A durable second chapter.' \
         WHERE novel_id = $1 AND chapter_number = 2",
    )
    .bind(novel_id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(acknowledged("import"), 0);
    assert!(repo.complete_import(novel_id, 1).await.unwrap());
    let (status, stage): (String, String) = sqlx::query_as(
        "SELECT n.status::text, j.stage FROM novels n JOIN novel_import_jobs j ON j.novel_id = n.id WHERE n.id = $1",
    )
    .bind(novel_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((status.as_str(), stage.as_str()), ("ready", "completed"));
    assert_eq!(acknowledged("import"), 1);
    let rendered = metrics.render();
    let samples = rendered
        .lines()
        .filter(|line| line.starts_with("novelworld_durable_commit_acknowledgements_total"))
        .collect::<Vec<_>>();
    assert_eq!(
        samples,
        ["novelworld_durable_commit_acknowledgements_total{operation=\"import\"} 1"]
    );
}

#[tokio::test]
async fn import_character_snapshot_is_atomic_and_attempt_fenced() {
    let pool = connect_test_pool(2).await;
    let user_id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, $3)")
        .bind(user_id)
        .bind(format!("character-snapshot-{user_id}@test.invalid"))
        .bind("not-a-real-password-hash")
        .execute(&pool)
        .await
        .unwrap();

    let novel = Novel::create(user_id, "Character snapshot".into(), None);
    let chapters = vec![Chapter::new(
        novel.id,
        1,
        Some("Chapter 1".into()),
        "A source-backed chapter long enough for character snapshot testing.".repeat(4),
    )];
    let novel_repo = NovelPgRepository::new(pool.clone());
    novel_repo.create_import(&novel, &chapters).await.unwrap();
    let first = novel_repo
        .claim_import(novel.id, user_id)
        .await
        .unwrap()
        .unwrap();

    let alice = Character::new(novel.id, "Alice".into(), CharacterRole::Protagonist);
    let bob = Character::new(novel.id, "Bob".into(), CharacterRole::Supporting);
    let relationship = CharacterRelationshipRecord {
        id: Uuid::new_v4(),
        novel_id: novel.id,
        from_character_id: alice.id,
        to_character_id: bob.id,
        relationship_type: "ally".into(),
        description: Some("Source-backed allies".into()),
        strength: 80,
    };
    let character_repo = CharacterPgRepository::new(pool.clone());
    assert!(character_repo
        .replace_import(
            novel.id,
            first.attempt,
            &[alice.clone(), bob],
            &[relationship],
        )
        .await
        .unwrap());

    sqlx::query(
        "UPDATE novel_import_jobs \
         SET lease_expires_at = NOW() - INTERVAL '1 second' \
         WHERE novel_id = $1",
    )
    .bind(novel.id)
    .execute(&pool)
    .await
    .unwrap();
    let second = novel_repo
        .claim_import(novel.id, user_id)
        .await
        .unwrap()
        .unwrap();

    let stale = Character::new(novel.id, "Stale".into(), CharacterRole::Supporting);
    assert!(!character_repo
        .replace_import(novel.id, first.attempt, &[stale], &[])
        .await
        .unwrap());
    assert_eq!(
        character_repo
            .find_by_novel(novel.id)
            .await
            .unwrap()
            .iter()
            .map(|character| character.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Alice", "Bob"]
    );
    assert_eq!(
        character_repo
            .find_relationships(novel.id)
            .await
            .unwrap()
            .len(),
        1
    );

    let current = Character::new(novel.id, "Current".into(), CharacterRole::Protagonist);
    assert!(character_repo
        .replace_import(novel.id, second.attempt, &[current], &[])
        .await
        .unwrap());

    let candidate_a = Character::new(novel.id, "Candidate A".into(), CharacterRole::Protagonist);
    let candidate_b = Character::new(novel.id, "Candidate B".into(), CharacterRole::Supporting);
    let duplicate_id = Uuid::new_v4();
    let duplicate_relationships = [
        CharacterRelationshipRecord {
            id: duplicate_id,
            novel_id: novel.id,
            from_character_id: candidate_a.id,
            to_character_id: candidate_b.id,
            relationship_type: "ally".into(),
            description: None,
            strength: 80,
        },
        CharacterRelationshipRecord {
            id: duplicate_id,
            novel_id: novel.id,
            from_character_id: candidate_b.id,
            to_character_id: candidate_a.id,
            relationship_type: "ally".into(),
            description: None,
            strength: 80,
        },
    ];
    assert!(character_repo
        .replace_import(
            novel.id,
            second.attempt,
            &[candidate_a, candidate_b],
            &duplicate_relationships,
        )
        .await
        .is_err());
    assert_eq!(
        character_repo
            .find_by_novel(novel.id)
            .await
            .unwrap()
            .iter()
            .map(|character| character.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Current"]
    );
    assert!(character_repo
        .find_relationships(novel.id)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn source_file_cleanup_waits_for_shared_novel_deletion() {
    let _source_deletion_test = SOURCE_DELETION_TEST_LOCK.lock().await;
    let pool = connect_test_pool(2).await;
    let user_id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, $3)")
        .bind(user_id)
        .bind(format!("source-file-{user_id}@test.invalid"))
        .bind("not-a-real-password-hash")
        .execute(&pool)
        .await
        .unwrap();

    let mut novel = Novel::create(user_id, "Stored source".into(), None);
    let object_key = format!("source-files/{user_id}/{}", novel.id);
    novel.retain_source_file(object_key.clone());
    let deletions = PgSourceFileDeletionRepository::new(pool.clone());
    deletions
        .reserve_upload(
            &object_key,
            chrono::Utc::now() + chrono::Duration::minutes(5),
        )
        .await
        .unwrap();
    let chapter = Chapter::new(
        novel.id,
        1,
        None,
        "A retained source chapter long enough for the cleanup contract.".repeat(3),
    );
    NovelPgRepository::new(pool.clone())
        .create_import(&novel, &[chapter])
        .await
        .unwrap();
    let unmanaged_keys = [
        "legacy-source.txt".to_owned(),
        format!("source-files/{}", "x".repeat(1_024)),
    ];
    for unmanaged_key in &unmanaged_keys {
        sqlx::query(
            "INSERT INTO novels (id, user_id, title, original_file_key) VALUES ($1, $2, $3, $4)",
        )
        .bind(Uuid::new_v4())
        .bind(user_id)
        .bind("Unmanaged source")
        .bind(unmanaged_key)
        .execute(&pool)
        .await
        .unwrap();
    }
    assert!(!sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM source_file_deletions WHERE object_key = $1)",
    )
    .bind(&object_key)
    .fetch_one(&pool)
    .await
    .unwrap());

    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(!deletions
        .due(100)
        .await
        .unwrap()
        .iter()
        .any(|pending| pending.object_key == object_key));
    assert!(
        sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM novels WHERE id = $1)",)
            .bind(novel.id)
            .fetch_one(&pool)
            .await
            .unwrap()
    );
    sqlx::query("DELETE FROM novels WHERE id = $1")
        .bind(novel.id)
        .execute(&pool)
        .await
        .unwrap();
    let deletion = deletions
        .due(100)
        .await
        .unwrap()
        .into_iter()
        .find(|pending| pending.object_key == object_key)
        .expect("deleting a retained novel must queue its source");
    for unmanaged_key in unmanaged_keys {
        assert!(!sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM source_file_deletions WHERE object_key = $1)",
        )
        .bind(unmanaged_key)
        .fetch_one(&pool)
        .await
        .unwrap());
    }
    deletions
        .complete(&object_key, &deletion.claim_token)
        .await
        .unwrap();
}

#[tokio::test]
async fn claimed_source_cleanup_fences_a_late_import_commit() {
    let _source_deletion_test = SOURCE_DELETION_TEST_LOCK.lock().await;
    let pool = connect_test_pool(2).await;
    let user_id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, $3)")
        .bind(user_id)
        .bind(format!("source-race-{user_id}@test.invalid"))
        .bind("not-a-real-password-hash")
        .execute(&pool)
        .await
        .unwrap();

    let mut novel = Novel::create(user_id, "Cleanup race".into(), None);
    let object_key = format!("source-files/{user_id}/{}", novel.id);
    novel.retain_source_file(object_key.clone());
    let chapter = Chapter::new(
        novel.id,
        1,
        None,
        "A source chapter that must never commit after cleanup wins the reservation race."
            .repeat(2),
    );
    let deletions = PgSourceFileDeletionRepository::new(pool.clone());
    deletions
        .reserve_upload(&object_key, chrono::Utc::now())
        .await
        .unwrap();

    let claimed = deletions.due(1).await.unwrap();
    assert_eq!(claimed.len(), 1);
    assert_eq!(claimed[0].object_key, object_key);

    let error = NovelPgRepository::new(pool.clone())
        .create_import(&novel, &[chapter])
        .await
        .unwrap_err();
    assert!(error
        .to_string()
        .contains("retained source upload lost its database reservation"));
    assert!(
        !sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM novels WHERE id = $1)",)
            .bind(novel.id)
            .fetch_one(&pool)
            .await
            .unwrap()
    );

    deletions
        .complete(&object_key, &claimed[0].claim_token)
        .await
        .unwrap();
    delete_fixture_user(&pool, user_id).await;
}

#[tokio::test]
async fn acceptance_failure_requeues_cleanup_after_a_late_put() {
    let _source_deletion_test = SOURCE_DELETION_TEST_LOCK.lock().await;
    let pool = connect_test_pool(4).await;
    let user_id = insert_test_user(&pool, "late-source-put").await;
    let uploaded_key = Arc::new(Mutex::new(None));
    let storage = Arc::new(CleanupWinsDuringPut {
        pool: pool.clone(),
        uploaded_key: uploaded_key.clone(),
    });
    let handler = blocking_import_handler(&pool, Some(storage));

    let error = handler
        .handle_import(ImportNovelCommand {
            user_id,
            title: "Late retained source PUT".into(),
            author: None,
            raw_content: Some(retained_novel_text()),
            source_bytes: Some(bytes::Bytes::from_static(b"late retained source")),
            deviation_mode: None,
        })
        .await
        .unwrap_err();
    assert!(error
        .to_string()
        .contains("retained source upload lost its database reservation"));

    let object_key = uploaded_key
        .lock()
        .unwrap()
        .clone()
        .expect("the delayed PUT must have completed");
    let cleanup: Option<(chrono::DateTime<chrono::Utc>, Option<String>)> = sqlx::query_as(
        "SELECT next_attempt_at, last_error FROM source_file_deletions WHERE object_key = $1",
    )
    .bind(&object_key)
    .fetch_optional(&pool)
    .await
    .unwrap();
    let (next_attempt_at, last_error) =
        cleanup.expect("acceptance failure must restore the deletion intent");
    assert!(next_attempt_at <= chrono::Utc::now());
    assert_eq!(last_error, None);

    // If an older cleanup worker finishes after this restored intent is
    // claimed again, its token must not consume the newer claim.
    sqlx::query(
        "UPDATE source_file_deletions SET next_attempt_at = '-infinity'::timestamptz \
         WHERE object_key = $1",
    )
    .bind(&object_key)
    .execute(&pool)
    .await
    .unwrap();
    let deletions = PgSourceFileDeletionRepository::new(pool.clone());
    let reclaimed = deletions.due(1).await.unwrap();
    assert_eq!(reclaimed.len(), 1);
    assert_eq!(reclaimed[0].object_key, object_key);
    deletions
        .complete(
            &object_key,
            "__source_delete_claimed__:superseded-test-claim",
        )
        .await
        .unwrap();
    assert!(sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM source_file_deletions WHERE object_key = $1)",
    )
    .bind(&object_key)
    .fetch_one(&pool)
    .await
    .unwrap());

    let novel_id = Uuid::parse_str(object_key.rsplit('/').next().unwrap()).unwrap();
    assert!(
        !sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM novels WHERE id = $1)")
            .bind(novel_id)
            .fetch_one(&pool)
            .await
            .unwrap()
    );

    deletions
        .complete(&object_key, &reclaimed[0].claim_token)
        .await
        .unwrap();
    delete_fixture_user(&pool, user_id).await;
}

#[tokio::test]
async fn canon_story_models_are_versioned_and_immutable() {
    let pool = connect_test_pool(2).await;
    let user_id = Uuid::new_v4();
    let novel_id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, $3)")
        .bind(user_id)
        .bind(format!("canon-contract-{user_id}@test.invalid"))
        .bind("not-a-real-password-hash")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO novels (id, user_id, title, total_chapters, status) \
         VALUES ($1, $2, $3, 1, 'ready')",
    )
    .bind(novel_id)
    .bind(user_id)
    .bind("Canon contract")
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO chapters (novel_id, chapter_number, content) VALUES ($1, 1, $2)")
        .bind(novel_id)
        .bind("The journey begins.")
        .execute(&pool)
        .await
        .unwrap();
    let character_id = Uuid::new_v4();
    sqlx::query("INSERT INTO characters (id, novel_id, name) VALUES ($1, $2, 'Hero')")
        .bind(character_id)
        .bind(novel_id)
        .execute(&pool)
        .await
        .unwrap();

    let source = SourceEvidence {
        provenance: vec![SourceCitation {
            chapter_number: 1,
            excerpt: "The journey begins.".into(),
        }],
        confidence: 1.0,
    };
    let mut model = CanonStoryModel {
        id: Uuid::new_v4(),
        novel_id,
        model_version: 1,
        schema_version: CANON_STORY_SCHEMA_VERSION,
        prompt_version: "canon-extraction-v1".into(),
        content: CanonStoryContent {
            arcs: vec![StoryArc {
                id: "arc-1".into(),
                title: "Journey".into(),
                summary: "The mainline.".into(),
                event_ids: vec!["event-1".into()],
                evidence: source.clone(),
            }],
            events: vec![CanonEvent {
                id: "event-1".into(),
                sequence: 1,
                summary: "The journey begins.".into(),
                caused_by: vec![],
                location_ids: vec![],
                character_ids: vec![character_id],
                faction_ids: vec![],
                evidence: source.clone(),
            }],
            locations: vec![],
            factions: vec![],
            world_rules: vec![],
            character_goals: vec![],
            relationships: vec![],
            deaths: vec![],
            unresolved_threads: vec![],
            ending: CanonEndingSnapshot {
                summary: "The journey ends.".into(),
                character_states: std::collections::BTreeMap::from([(
                    character_id,
                    "The hero reaches the ending.".into(),
                )]),
                faction_states: Default::default(),
                location_states: Default::default(),
                unresolved_thread_ids: vec![],
                evidence: source,
            },
        },
        created_at: std::time::SystemTime::UNIX_EPOCH.into(),
    };
    let repository = PgCanonStoryModelRepository::new(pool.clone());
    sqlx::query("UPDATE novels SET total_chapters = 2, status = 'parsing' WHERE id = $1")
        .bind(novel_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO novel_import_jobs ( \
             novel_id, stage, status, attempt, lease_expires_at \
         ) VALUES ($1, 'enriched', 'in_progress', 2, NOW() + INTERVAL '2 minutes')",
    )
    .bind(novel_id)
    .execute(&pool)
    .await
    .unwrap();
    assert!(repository.insert_import(&model, 2).await.is_err());
    sqlx::query("UPDATE novels SET total_chapters = 1 WHERE id = $1")
        .bind(novel_id)
        .execute(&pool)
        .await
        .unwrap();
    let mut fabricated = model.clone();
    fabricated.content.events[0].evidence.provenance[0].excerpt = "Invented evidence".into();
    assert!(repository.insert_import(&fabricated, 2).await.is_err());
    let checkpoint_json = r#"{"coverage_summary":"The journey begins."}"#;
    let checkpoint_source = "x".repeat(16_000);
    assert!(!repository
        .save_import_checkpoint(
            CanonExtractionCheckpoint {
                novel_id,
                model_version: 1,
                prompt_version: "canon-chunk-v3",
                chapter_number: 1,
                chunk_index: 0,
                is_final: true,
                source_content: &checkpoint_source,
                extraction_json: checkpoint_json,
            },
            1,
        )
        .await
        .unwrap());
    assert!(repository
        .save_import_checkpoint(
            CanonExtractionCheckpoint {
                novel_id,
                model_version: 1,
                prompt_version: "canon-chunk-v3",
                chapter_number: 1,
                chunk_index: 0,
                is_final: true,
                source_content: &checkpoint_source,
                extraction_json: checkpoint_json,
            },
            2,
        )
        .await
        .unwrap());
    assert_eq!(
        repository
            .find_import_checkpoint(novel_id, 1, "canon-chunk-v3", 1, 0, &checkpoint_source)
            .await
            .unwrap(),
        Some(checkpoint_json.into())
    );
    // Checkpoints are replaceable working state, unlike committed canon.
    // A current attempt can replace rejected content; a stale one cannot
    // overwrite either the original or its validated replacement.
    let replacement = r#"{"coverage_summary":"Validated replacement."}"#;
    for (attempt, extraction_json, accepted) in [
        (1, replacement, false),
        (2, replacement, true),
        (1, checkpoint_json, false),
    ] {
        assert_eq!(
            repository
                .save_import_checkpoint(
                    CanonExtractionCheckpoint {
                        novel_id,
                        model_version: 1,
                        prompt_version: "canon-chunk-v3",
                        chapter_number: 1,
                        chunk_index: 0,
                        is_final: true,
                        source_content: &checkpoint_source,
                        extraction_json,
                    },
                    attempt,
                )
                .await
                .unwrap(),
            accepted
        );
    }
    assert_eq!(
        repository
            .find_import_checkpoint(novel_id, 1, "canon-chunk-v3", 1, 0, &checkpoint_source)
            .await
            .unwrap(),
        Some(replacement.into())
    );
    assert!(repository
        .find_import_checkpoint(novel_id, 1, "canon-chunk-v3", 1, 0, "changed source")
        .await
        .unwrap()
        .is_none());
    assert!(repository.insert_import(&model, 2).await.unwrap());
    assert!(repository
        .find_import_checkpoint(novel_id, 1, "canon-chunk-v3", 1, 0, &checkpoint_source)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        repository.find_version(novel_id, 1).await.unwrap(),
        Some(model.clone())
    );

    model.id = Uuid::new_v4();
    model.model_version = 2;
    assert!(repository.insert_import(&model, 2).await.unwrap());
    assert_eq!(
        repository.find_latest(novel_id).await.unwrap(),
        Some(model.clone())
    );
    model.id = Uuid::new_v4();
    assert!(repository.insert_import(&model, 2).await.is_err());

    model.id = Uuid::new_v4();
    model.model_version = 3;
    assert!(!repository.insert_import(&model, 1).await.unwrap());
    assert!(repository
        .find_version(novel_id, 3)
        .await
        .unwrap()
        .is_none());
    assert!(repository.insert_import(&model, 2).await.unwrap());

    let immutable_error =
        sqlx::query("UPDATE canon_story_models SET prompt_version = 'changed' WHERE novel_id = $1")
            .bind(novel_id)
            .execute(&pool)
            .await
            .unwrap_err();
    assert_eq!(
        immutable_error
            .as_database_error()
            .and_then(|error| error.code()),
        Some(std::borrow::Cow::Borrowed("55000"))
    );
}

fn test_game_rule_template(novel_id: Uuid) -> GameRuleTemplate {
    let attributes = ["vigor", "insight", "influence"]
        .into_iter()
        .map(|key| GameAttribute {
            key: key.into(),
            label: key.into(),
            description: format!("{key} in this novel"),
            default_score: 10,
            source_chapters: vec![1],
        })
        .collect::<Vec<_>>();
    let action_rules = GameActionKind::ALL
        .into_iter()
        .enumerate()
        .map(|(index, kind)| GameActionRule {
            kind,
            attribute_key: attributes[index % attributes.len()].key.clone(),
            difficulty_class: 12,
            description: "Resolve an uncertain action".into(),
            source_chapters: vec![1],
        })
        .collect();
    GameRuleTemplate::new(novel_id, 1, attributes, action_rules).unwrap()
}

async fn seed_game_rule_model(pool: &PgPool, label: &str) -> (Uuid, Uuid) {
    let user_id = insert_test_user(pool, label).await;
    let novel_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO novels (id, user_id, title, total_chapters, status) \
         VALUES ($1, $2, $3, 1, 'ready')",
    )
    .bind(novel_id)
    .bind(user_id)
    .bind(format!("{label} novel"))
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO canon_story_models \
         (novel_id, model_version, schema_version, prompt_version, content) \
         VALUES ($1, 1, 1, 'game-rule-contract-v1', $2)",
    )
    .bind(novel_id)
    .bind(serde_json::json!({
        "arcs":[],"events":[],"locations":[],"factions":[],"world_rules":[],
        "character_goals":[],"relationships":[],"deaths":[],"unresolved_threads":[],
        "ending":{"summary":"Test ending","character_states":{},"faction_states":{},
            "location_states":{},"unresolved_thread_ids":[],
            "evidence":{"provenance":[],"confidence":1.0}}
    }))
    .execute(pool)
    .await
    .unwrap();
    (user_id, novel_id)
}

fn test_basic_game_rule_template(novel_id: Uuid) -> GameRuleTemplate {
    let legacy = test_game_rule_template(novel_id);
    let attributes = legacy
        .attributes
        .into_iter()
        .map(|mut attribute| {
            let (label, description) = basic_attribute(&attribute.key).unwrap();
            attribute.label = label.into();
            attribute.description = description.into();
            attribute
        })
        .collect();
    let action_rules = legacy
        .action_rules
        .into_iter()
        .map(|mut rule| {
            rule.description = BASIC_ACTION_DESCRIPTION.into();
            rule
        })
        .collect();
    GameRuleTemplate::new_basic(novel_id, 1, attributes, action_rules).unwrap()
}

#[tokio::test]
async fn game_rule_versions_preserve_ready_rows_and_share_consumed_budget() {
    let pool = connect_test_pool(4).await;
    let (user, novel) = seed_game_rule_model(&pool, "game-rule-versions").await;
    let repo = PgCanonStoryModelRepository::new(pool.clone());
    let v1 = test_game_rule_template(novel);
    let v2 = test_basic_game_rule_template(novel);
    for key in [
        "root",
        "agility",
        "vigor",
        "insight",
        "fortune",
        "strategy",
        "command",
        "loyalty",
        "resolve",
        "influence",
        "knowledge",
        "craft",
    ] {
        assert_eq!(
            basic_attribute(key),
            narrative_service::domain::entities::game_rules::basic_attribute(key)
        );
    }
    // Both independently owned runtime contracts accept the same safe wire text.
    let narrative: narrative_service::domain::entities::game_rules::GameRuleTemplate =
        serde_json::from_value(serde_json::to_value(&v2).unwrap()).unwrap();
    narrative.validate().unwrap();
    assert!(matches!(
        repo.begin_game_rule_generation(novel, 1, GAME_RULE_PROMPT_VERSION)
            .await
            .unwrap(),
        BeginGameRuleGeneration::Acquired { attempt: 1 }
    ));
    assert!(repo.complete_game_rule_generation(&v1, 1).await.unwrap());
    // Replaying the new migration preserves existing immutable ready content.
    sqlx::raw_sql(include_str!(
        "../../../infra/postgres/migrations/0030_versioned_game_rule_templates.sql"
    ))
    .execute(&pool)
    .await
    .unwrap();
    assert!(matches!(
        repo.begin_game_rule_generation(novel, 1, BASIC_GAME_RULE_PROMPT_VERSION)
            .await
            .unwrap(),
        BeginGameRuleGeneration::Acquired { attempt: 1 }
    ));
    assert!(!repo
        .renew_game_rule_generation(novel, 1, GAME_RULE_PROMPT_VERSION, 1)
        .await
        .unwrap());
    assert!(!repo
        .fail_game_rule_generation(novel, 1, GAME_RULE_PROMPT_VERSION, 1, "wrong_prompt")
        .await
        .unwrap());
    assert!(!repo.complete_game_rule_generation(&v1, 1).await.unwrap());
    assert!(repo
        .fail_game_rule_generation(
            novel,
            1,
            BASIC_GAME_RULE_PROMPT_VERSION,
            1,
            "invalid_output"
        )
        .await
        .unwrap());
    assert!(matches!(
        repo.begin_game_rule_generation(novel, 1, BASIC_GAME_RULE_PROMPT_VERSION)
            .await
            .unwrap(),
        BeginGameRuleGeneration::Acquired { attempt: 2 }
    ));
    assert!(!repo.complete_game_rule_generation(&v2, 1).await.unwrap());
    assert!(!repo
        .renew_game_rule_generation(novel, 1, BASIC_GAME_RULE_PROMPT_VERSION, 1)
        .await
        .unwrap());
    assert!(repo.complete_game_rule_generation(&v2, 2).await.unwrap());
    for (prompt, expected) in [
        (GAME_RULE_PROMPT_VERSION, v1),
        (BASIC_GAME_RULE_PROMPT_VERSION, v2),
    ] {
        assert_eq!(
            repo.find_game_rule_template(novel, 1, prompt)
                .await
                .unwrap(),
            Some(expected.clone())
        );
        assert!(
            matches!(repo.begin_game_rule_generation(novel, 1, prompt).await.unwrap(),
            BeginGameRuleGeneration::Ready(found) if found == expected)
        );
    }
    assert!(repo
        .begin_game_rule_generation(novel, 1, "unknown-version")
        .await
        .is_err());
    let consumed: i64 = sqlx::query_scalar(
        "SELECT SUM(attempt)::BIGINT FROM novel_game_rule_templates WHERE novel_id = $1",
    )
    .bind(novel)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(consumed, 3);
    delete_fixture_user(&pool, user).await;
}

#[tokio::test]
async fn concurrent_game_rule_versions_have_one_owner_and_never_refill_budget() {
    let pool = connect_test_pool(4).await;
    let (user, novel) = seed_game_rule_model(&pool, "game-rule-cross-prompt").await;
    let repo = PgCanonStoryModelRepository::new(pool.clone());
    let (a, b) = tokio::join!(
        repo.begin_game_rule_generation(novel, 1, GAME_RULE_PROMPT_VERSION),
        repo.begin_game_rule_generation(novel, 1, BASIC_GAME_RULE_PROMPT_VERSION)
    );
    let (owner, next) = match (a.unwrap(), b.unwrap()) {
        (
            BeginGameRuleGeneration::Acquired { attempt: 1 },
            BeginGameRuleGeneration::InProgress { .. },
        ) => (GAME_RULE_PROMPT_VERSION, BASIC_GAME_RULE_PROMPT_VERSION),
        (
            BeginGameRuleGeneration::InProgress { .. },
            BeginGameRuleGeneration::Acquired { attempt: 1 },
        ) => (BASIC_GAME_RULE_PROMPT_VERSION, GAME_RULE_PROMPT_VERSION),
        other => panic!("cross-prompt ownership was not serialized: {other:?}"),
    };
    sqlx::query("UPDATE novel_game_rule_templates SET lease_expires_at = NOW() - INTERVAL '1 second' WHERE novel_id = $1 AND prompt_version = $2")
        .bind(novel).bind(owner).execute(&pool).await.unwrap();
    assert!(!repo
        .renew_game_rule_generation(novel, 1, owner, 1)
        .await
        .unwrap());
    assert!(matches!(
        repo.begin_game_rule_generation(novel, 1, next)
            .await
            .unwrap(),
        BeginGameRuleGeneration::Acquired { attempt: 1 }
    ));
    let old_template = if owner == GAME_RULE_PROMPT_VERSION {
        test_game_rule_template(novel)
    } else {
        test_basic_game_rule_template(novel)
    };
    assert!(!repo
        .complete_game_rule_generation(&old_template, 1)
        .await
        .unwrap());
    assert!(!repo
        .fail_game_rule_generation(novel, 1, owner, 1, "stale")
        .await
        .unwrap());
    assert!(repo
        .fail_game_rule_generation(novel, 1, next, 1, "provider_failed")
        .await
        .unwrap());
    let (a, b) = tokio::join!(
        repo.begin_game_rule_generation(novel, 1, GAME_RULE_PROMPT_VERSION),
        repo.begin_game_rule_generation(novel, 1, BASIC_GAME_RULE_PROMPT_VERSION)
    );
    let outcomes = [
        (GAME_RULE_PROMPT_VERSION, a.unwrap()),
        (BASIC_GAME_RULE_PROMPT_VERSION, b.unwrap()),
    ];
    assert_eq!(
        outcomes
            .iter()
            .filter(|(_, o)| matches!(o, BeginGameRuleGeneration::InProgress { .. }))
            .count(),
        1
    );
    for (prompt, outcome) in outcomes {
        if let BeginGameRuleGeneration::Acquired { attempt } = outcome {
            assert_eq!(attempt, 2);
            assert!(repo
                .fail_game_rule_generation(novel, 1, prompt, attempt, "invalid_output")
                .await
                .unwrap());
        }
    }
    for prompt in [GAME_RULE_PROMPT_VERSION, BASIC_GAME_RULE_PROMPT_VERSION] {
        assert!(matches!(
            repo.begin_game_rule_generation(novel, 1, prompt)
                .await
                .unwrap(),
            BeginGameRuleGeneration::Exhausted
        ));
    }
    let consumed: i64 = sqlx::query_scalar(
        "SELECT SUM(attempt)::BIGINT FROM novel_game_rule_templates WHERE novel_id = $1",
    )
    .bind(novel)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(consumed, 3);
    delete_fixture_user(&pool, user).await;
}

struct ForbiddenGameRuleLlm(std::sync::atomic::AtomicUsize);

#[async_trait::async_trait]
impl LlmPort for ForbiddenGameRuleLlm {
    async fn chat_json(&self, _: Uuid, _: NovelLlmTask, _: &str) -> anyhow::Result<String> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        anyhow::bail!("preflight must stop before provider I/O")
    }
}

#[tokio::test]
async fn missing_basic_mechanics_preflight_consumes_no_claim_or_provider_call() {
    let pool = connect_test_pool(4).await;
    let (user, novel) = seed_game_rule_model(&pool, "game-rule-no-mechanics").await;
    let llm = Arc::new(ForbiddenGameRuleLlm(std::sync::atomic::AtomicUsize::new(0)));
    let mut handler = blocking_import_handler(&pool, None);
    Arc::get_mut(&mut handler).unwrap().llm = llm.clone();
    assert!(matches!(
        handler
            .request_game_rule_template(user, novel, BASIC_GAME_RULE_PROMPT_VERSION)
            .await,
        Err(novel_service::application::handlers::GameRuleTemplateRequestError::SourcesUnavailable)
    ));
    assert_eq!(llm.0.load(std::sync::atomic::Ordering::SeqCst), 0);
    let claims: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM novel_game_rule_templates WHERE novel_id = $1")
            .bind(novel)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(claims, 0);
    let repository = PgCanonStoryModelRepository::new(pool.clone());
    for has_ready_cache in [false, true] {
        if has_ready_cache {
            repository
                .begin_game_rule_generation(novel, 1, BASIC_GAME_RULE_PROMPT_VERSION)
                .await
                .unwrap();
            assert!(repository
                .complete_game_rule_generation(&test_basic_game_rule_template(novel), 1)
                .await
                .unwrap());
        }
        for status in ["parsing", "error"] {
            sqlx::query("UPDATE novels SET status = $2::novel_status WHERE id = $1")
                .bind(novel)
                .bind(status)
                .execute(&pool)
                .await
                .unwrap();
            assert!(matches!(handler.request_game_rule_template(user, novel, BASIC_GAME_RULE_PROMPT_VERSION).await,
                Err(novel_service::application::handlers::GameRuleTemplateRequestError::CanonUnavailable)));
            let count: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM novel_game_rule_templates WHERE novel_id = $1",
            )
            .bind(novel)
            .fetch_one(&pool)
            .await
            .unwrap();
            assert_eq!(count, i64::from(has_ready_cache));
            assert_eq!(llm.0.load(std::sync::atomic::Ordering::SeqCst), 0);
        }
    }
    delete_fixture_user(&pool, user).await;
}

#[tokio::test]
async fn game_rule_generation_is_single_owner_fenced_bounded_and_immutable() {
    let pool = connect_test_pool(4).await;
    let (user_id, novel_id) = seed_game_rule_model(&pool, "game-rule-contract").await;
    let repository = PgCanonStoryModelRepository::new(pool.clone());

    let (first, second) = tokio::join!(
        repository.begin_game_rule_generation(novel_id, 1, GAME_RULE_PROMPT_VERSION),
        repository.begin_game_rule_generation(novel_id, 1, GAME_RULE_PROMPT_VERSION),
    );
    let outcomes = [first.unwrap(), second.unwrap()];
    let attempt = outcomes
        .iter()
        .find_map(|outcome| match outcome {
            BeginGameRuleGeneration::Acquired { attempt } => Some(*attempt),
            _ => None,
        })
        .expect("one concurrent caller must acquire the generation lease");
    assert_eq!(attempt, 1);
    assert_eq!(
        outcomes
            .iter()
            .filter(|outcome| matches!(outcome, BeginGameRuleGeneration::InProgress { .. }))
            .count(),
        1,
    );
    assert!(repository
        .renew_game_rule_generation(novel_id, 1, GAME_RULE_PROMPT_VERSION, attempt)
        .await
        .unwrap());

    sqlx::query(
        "UPDATE novel_game_rule_templates \
         SET lease_expires_at = NOW() - INTERVAL '1 second' \
         WHERE novel_id = $1 AND canon_model_version = 1",
    )
    .bind(novel_id)
    .execute(&pool)
    .await
    .unwrap();
    let reclaimed = match repository
        .begin_game_rule_generation(novel_id, 1, GAME_RULE_PROMPT_VERSION)
        .await
        .unwrap()
    {
        BeginGameRuleGeneration::Acquired { attempt } => attempt,
        outcome => panic!("unexpected reclaim outcome: {outcome:?}"),
    };
    assert_eq!(reclaimed, 2);
    assert!(!repository
        .complete_game_rule_generation(&test_game_rule_template(novel_id), attempt)
        .await
        .unwrap());
    assert!(repository
        .fail_game_rule_generation(
            novel_id,
            1,
            GAME_RULE_PROMPT_VERSION,
            reclaimed,
            "provider_failed"
        )
        .await
        .unwrap());
    let final_attempt = match repository
        .begin_game_rule_generation(novel_id, 1, GAME_RULE_PROMPT_VERSION)
        .await
        .unwrap()
    {
        BeginGameRuleGeneration::Acquired { attempt } => attempt,
        outcome => panic!("unexpected final claim outcome: {outcome:?}"),
    };
    assert_eq!(final_attempt, 3);
    let template = test_game_rule_template(novel_id);
    assert!(repository
        .complete_game_rule_generation(&template, final_attempt)
        .await
        .unwrap());
    assert_eq!(
        repository
            .find_game_rule_template(novel_id, 1, GAME_RULE_PROMPT_VERSION)
            .await
            .unwrap(),
        Some(template.clone()),
    );
    assert!(matches!(
        repository
            .begin_game_rule_generation(novel_id, 1, GAME_RULE_PROMPT_VERSION)
            .await
            .unwrap(),
        BeginGameRuleGeneration::Ready(found) if found == template
    ));
    // A completed v1 at the cap remains readable but cannot fund a new prompt.
    assert!(matches!(
        repository
            .begin_game_rule_generation(novel_id, 1, BASIC_GAME_RULE_PROMPT_VERSION)
            .await
            .unwrap(),
        BeginGameRuleGeneration::Exhausted
    ));
    let immutable_error = sqlx::query(
        "UPDATE novel_game_rule_templates SET prompt_version = 'changed' \
         WHERE novel_id = $1 AND canon_model_version = 1",
    )
    .bind(novel_id)
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(
        immutable_error
            .as_database_error()
            .and_then(|error| error.code()),
        Some(std::borrow::Cow::Borrowed("55000")),
    );

    let (exhausted_user, exhausted_novel) =
        seed_game_rule_model(&pool, "game-rule-exhaustion").await;
    for expected_attempt in 1..=2 {
        let claimed = repository
            .begin_game_rule_generation(exhausted_novel, 1, GAME_RULE_PROMPT_VERSION)
            .await
            .unwrap();
        let attempt = match claimed {
            BeginGameRuleGeneration::Acquired { attempt } => attempt,
            outcome => panic!("unexpected budget claim: {outcome:?}"),
        };
        assert_eq!(attempt, expected_attempt);
        assert!(repository
            .fail_game_rule_generation(
                exhausted_novel,
                1,
                GAME_RULE_PROMPT_VERSION,
                attempt,
                "invalid_output"
            )
            .await
            .unwrap());
    }
    let final_claim = repository
        .begin_game_rule_generation(exhausted_novel, 1, GAME_RULE_PROMPT_VERSION)
        .await
        .unwrap();
    assert!(matches!(
        final_claim,
        BeginGameRuleGeneration::Acquired { attempt: 3 }
    ));
    sqlx::query(
        "UPDATE novel_game_rule_templates \
         SET lease_expires_at = NOW() - INTERVAL '1 second' \
         WHERE novel_id = $1 AND canon_model_version = 1",
    )
    .bind(exhausted_novel)
    .execute(&pool)
    .await
    .unwrap();
    assert!(matches!(
        repository
            .begin_game_rule_generation(exhausted_novel, 1, GAME_RULE_PROMPT_VERSION)
            .await
            .unwrap(),
        BeginGameRuleGeneration::Exhausted
    ));
    assert!(matches!(
        repository
            .begin_game_rule_generation(exhausted_novel, 1, GAME_RULE_PROMPT_VERSION)
            .await
            .unwrap(),
        BeginGameRuleGeneration::Exhausted
    ));
    assert_eq!(
        sqlx::query_as::<_, (String, i64, Option<String>)>(
            "SELECT status, attempt, failure_code FROM novel_game_rule_templates \
             WHERE novel_id = $1 AND canon_model_version = 1",
        )
        .bind(exhausted_novel)
        .fetch_one(&pool)
        .await
        .unwrap(),
        ("failed".into(), 3, Some("budget_exhausted".into())),
    );

    for cleanup_user in [user_id, exhausted_user] {
        delete_fixture_user(&pool, cleanup_user).await;
    }
}

async fn wait_for_blocked_query(pool: &PgPool, needle: &str) {
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            let blocked: bool = sqlx::query_scalar(
                "SELECT EXISTS (\
                    SELECT 1 FROM pg_stat_activity \
                    WHERE datname = current_database() \
                      AND wait_event_type = 'Lock' \
                      AND POSITION($1 IN query) > 0\
                )",
            )
            .bind(needle)
            .fetch_one(pool)
            .await
            .unwrap();
            if blocked {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("repository query did not reach the expected row lock");
}

#[tokio::test]
async fn reading_progress_creation_and_identity_transition_are_atomic() {
    let pool = connect_test_pool(4).await;
    let user_id = Uuid::new_v4();
    let novel_id = Uuid::new_v4();
    let future_character_id = Uuid::new_v4();
    let visible_character_id = Uuid::new_v4();
    let unknown_character_id = Uuid::new_v4();
    let invalid_character_id = Uuid::new_v4();

    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, $3)")
        .bind(user_id)
        .bind(format!("progress-contract-{user_id}@test.invalid"))
        .bind("not-a-real-password-hash")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO novels (id, user_id, title, total_chapters, deviation_mode) VALUES ($1, $2, $3, 5, 'creative')",
    )
    .bind(novel_id)
    .bind(user_id)
    .bind("Progress contract")
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO characters (id, novel_id, name, first_appearance_chapter) VALUES ($1, $2, 'Future', 5), ($3, $2, 'Unknown', NULL), ($4, $2, 'Invalid', 0), ($5, $2, 'Visible', 1)",
    )
    .bind(future_character_id)
    .bind(novel_id)
    .bind(unknown_character_id)
    .bind(invalid_character_id)
    .bind(visible_character_id)
    .execute(&pool)
    .await
    .unwrap();

    let repository = PgReadingProgressRepository::new(pool.clone());
    let (left, right) = tokio::join!(
        repository.get_or_create(user_id, novel_id, "creative"),
        repository.get_or_create(user_id, novel_id, "creative")
    );
    let left = left.unwrap();
    let right = right.unwrap();
    assert_eq!(left.id, right.id);
    assert_eq!(left.deviation_mode, "creative");
    assert_eq!(
        repository
            .get_or_create(user_id, novel_id, "remix")
            .await
            .unwrap()
            .deviation_mode,
        "creative"
    );
    let count: (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM reading_progress WHERE user_id = $1 AND novel_id = $2",
    )
    .bind(user_id)
    .bind(novel_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count.0, 1);

    repository
        .update_chapter(user_id, novel_id, 5)
        .await
        .unwrap();
    repository
        .set_identity(
            user_id,
            novel_id,
            "character",
            Some("Future"),
            Some(future_character_id),
        )
        .await
        .unwrap();
    repository
        .update_chapter(user_id, novel_id, 1)
        .await
        .unwrap();
    let rewound = repository
        .get_or_create(user_id, novel_id, "creative")
        .await
        .unwrap();
    assert_eq!(rewound.current_chapter, 1);
    assert_eq!(rewound.reader_identity_type, "self");
    assert!(rewound.reader_identity.is_none());
    assert!(rewound.reader_character_id.is_none());
    assert!(repository
        .set_identity(
            user_id,
            novel_id,
            "character",
            Some("Unknown"),
            Some(unknown_character_id),
        )
        .await
        .is_err());

    repository
        .update_chapter(user_id, novel_id, 5)
        .await
        .unwrap();
    repository
        .set_identity(
            user_id,
            novel_id,
            "character",
            Some("Visible"),
            Some(visible_character_id),
        )
        .await
        .unwrap();

    let mut identity_first = pool.begin().await.unwrap();
    sqlx::query(
        "UPDATE reading_progress \
         SET reader_identity_type = 'character', reader_identity = 'Future', reader_character_id = $3 \
         WHERE user_id = $1 AND novel_id = $2 AND current_chapter = 5",
    )
    .bind(user_id)
    .bind(novel_id)
    .bind(future_character_id)
    .execute(&mut *identity_first)
    .await
    .unwrap();
    let rewind_repository = PgReadingProgressRepository::new(pool.clone());
    let rewind =
        tokio::spawn(async move { rewind_repository.update_chapter(user_id, novel_id, 1).await });
    wait_for_blocked_query(&pool, "locked_progress AS MATERIALIZED").await;
    identity_first.commit().await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(2), rewind)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let identity_first_result = repository
        .get_or_create(user_id, novel_id, "creative")
        .await
        .unwrap();
    assert_eq!(identity_first_result.current_chapter, 1);
    assert_eq!(identity_first_result.reader_identity_type, "self");
    assert!(identity_first_result.reader_character_id.is_none());

    repository
        .update_chapter(user_id, novel_id, 5)
        .await
        .unwrap();
    repository
        .set_identity(
            user_id,
            novel_id,
            "character",
            Some("Visible"),
            Some(visible_character_id),
        )
        .await
        .unwrap();
    let mut rewind_first = pool.begin().await.unwrap();
    sqlx::query(
        "SELECT id FROM reading_progress \
         WHERE user_id = $1 AND novel_id = $2 FOR UPDATE",
    )
    .bind(user_id)
    .bind(novel_id)
    .fetch_one(&mut *rewind_first)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE reading_progress SET current_chapter = 1 \
         WHERE user_id = $1 AND novel_id = $2",
    )
    .bind(user_id)
    .bind(novel_id)
    .execute(&mut *rewind_first)
    .await
    .unwrap();
    let identity_repository = PgReadingProgressRepository::new(pool.clone());
    let set_future = tokio::spawn(async move {
        identity_repository
            .set_identity(
                user_id,
                novel_id,
                "character",
                Some("Future"),
                Some(future_character_id),
            )
            .await
    });
    wait_for_blocked_query(&pool, "SET reader_identity_type = $3::identity_type").await;
    rewind_first.commit().await.unwrap();
    let set_result = tokio::time::timeout(std::time::Duration::from_secs(2), set_future)
        .await
        .unwrap()
        .unwrap();
    assert!(set_result.is_err());
    let rewind_first_result = repository
        .get_or_create(user_id, novel_id, "creative")
        .await
        .unwrap();
    assert_eq!(rewind_first_result.current_chapter, 1);
    assert_eq!(
        rewind_first_result.reader_identity.as_deref(),
        Some("Visible")
    );
    assert_eq!(
        rewind_first_result.reader_character_id,
        Some(visible_character_id)
    );
    assert!(repository
        .set_identity(
            user_id,
            novel_id,
            "character",
            Some("Invalid"),
            Some(invalid_character_id),
        )
        .await
        .is_err());

    delete_fixture_user(&pool, user_id).await;
}

#[tokio::test]
async fn permanent_candidate_buckets_bound_legacy_without_starving_uuid_v5() {
    let pool = connect_test_pool(2).await;
    let user_id = Uuid::new_v4();
    let novel_id = Uuid::new_v4();
    let character_id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, $3)")
        .bind(user_id)
        .bind(format!("memory-buckets-{user_id}@test.invalid"))
        .bind("not-a-real-password-hash")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO novels (id, user_id, title) VALUES ($1, $2, $3)")
        .bind(novel_id)
        .bind(user_id)
        .bind("Memory bucket contract")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO characters (id, novel_id, name) VALUES ($1, $2, $3)")
        .bind(character_id)
        .bind(novel_id)
        .bind("Memory Witness")
        .execute(&pool)
        .await
        .unwrap();

    let repository = PgMemoryRepository::new(pool.clone());
    for index in 0..11 {
        let legacy = Memory::new_permanent(
            character_id,
            user_id,
            novel_id,
            format!("high-importance legacy memory {index}"),
            10,
            1,
        );
        repository.save(&legacy).await.unwrap();
    }
    let source_turn_id = Uuid::new_v4();
    let mut journey_candidate = Memory::new_permanent(
        character_id,
        user_id,
        novel_id,
        "bounded UUIDv5 journey candidate".into(),
        7,
        1,
    );
    journey_candidate.id = Uuid::new_v5(&Uuid::NAMESPACE_OID, source_turn_id.as_bytes());
    repository.save(&journey_candidate).await.unwrap();
    let quarantined_precontract = Memory::new_permanent(
        character_id,
        user_id,
        novel_id,
        "private pre-contract world prose".into(),
        7,
        1,
    );
    repository.save(&quarantined_precontract).await.unwrap();

    let candidates = repository
        .find_permanent_candidates(character_id, user_id, novel_id, 1, 10, 20)
        .await
        .unwrap();
    assert_eq!(candidates.len(), 12);
    assert!(candidates
        .iter()
        .any(|memory| memory.id == journey_candidate.id));
    assert!(candidates
        .iter()
        .all(|memory| memory.id != quarantined_precontract.id));
    assert_eq!(
        candidates
            .iter()
            .filter(|memory| memory.id.get_version_num() != 5)
            .count(),
        11
    );

    delete_fixture_user(&pool, user_id).await;
}

#[tokio::test]
async fn chat_history_is_scoped_by_the_committed_reader_identity() {
    let pool = connect_test_pool(2).await;
    let user_id = Uuid::new_v4();
    let novel_id = Uuid::new_v4();
    let conversation_character_id = Uuid::new_v4();
    let reader_a = Uuid::new_v4();
    let reader_b = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, $3)")
        .bind(user_id)
        .bind(format!("identity-history-{user_id}@test.invalid"))
        .bind("not-a-real-password-hash")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO novels (id, user_id, title) VALUES ($1, $2, $3)")
        .bind(novel_id)
        .bind(user_id)
        .bind("Identity-scoped chat history")
        .execute(&pool)
        .await
        .unwrap();
    for (id, name) in [
        (conversation_character_id, "Conversation Character"),
        (reader_a, "Reader A"),
        (reader_b, "Reader B"),
    ] {
        sqlx::query("INSERT INTO characters (id, novel_id, name) VALUES ($1, $2, $3)")
            .bind(id)
            .bind(novel_id)
            .bind(name)
            .execute(&pool)
            .await
            .unwrap();
    }

    let chat_repo = PgChatRepository::new(pool.clone());
    let shared_created_at = chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap();
    let mut committed = Vec::new();
    // Oldest to newest. The chapter chat is later but has a smaller turn ID.
    for (turn_suffix, reader_character_id, chapter_context, persona_source, chapter_chat, marker) in [
        (2_u8, None, 1, 1, false, "SELF-HISTORY-MARKER"),
        (3, Some(reader_a), 1, 1, false, "CHARACTER-A-FIRST-MARKER"),
        (4, Some(reader_b), 1, 1, false, "CHARACTER-B-MARKER"),
        (
            5,
            Some(reader_a),
            1,
            1,
            false,
            "CHARACTER-A-CONTINUITY-MARKER",
        ),
        (
            6,
            Some(reader_b),
            2,
            1,
            false,
            "CHARACTER-B-CHAPTER-TWO-MARKER",
        ),
        (1, None, 2, 2, true, "SELF-FUTURE-CHAPTER-MARKER"),
    ] {
        let created_at = shared_created_at + chrono::Duration::seconds(i64::from(chapter_chat));
        let message_digest: Vec<u8> = sqlx::query_scalar("SELECT sha256(convert_to($1, 'UTF8'))")
            .bind(marker)
            .fetch_one(&pool)
            .await
            .unwrap();
        let claim = ChatTurnClaim {
            id: Uuid::from_u128((novel_id.as_u128() & !0xff) | u128::from(turn_suffix)),
            user_id,
            character_id: conversation_character_id,
            novel_id,
            request_fingerprint: if chapter_chat {
                chapter_chat_fingerprint(&message_digest)
            } else {
                message_digest.clone()
            },
            chapter_context,
            persona_source_chapter_high_water: Some(persona_source),
            reader_identity: Some(match reader_character_id {
                Some(id) if id == reader_a => "Reader A".into(),
                Some(_) => "Reader B".into(),
                None => "Self Reader".into(),
            }),
            reader_identity_type: if reader_character_id.is_some() {
                "character".into()
            } else {
                "self".into()
            },
            reader_character_id,
            deviation_mode: "canon".into(),
            world_revision: [turn_suffix; 32],
        };
        let attempt = match chat_repo.begin_turn(&claim).await.unwrap() {
            BeginChatTurn::Acquired { attempt, .. } => attempt,
            result => panic!("unexpected turn reservation: {result:?}"),
        };
        let mut full_request = claim.clone();
        full_request.request_fingerprint = message_digest;
        full_request.chapter_context = 3;
        full_request.persona_source_chapter_high_water = Some(3);
        if chapter_chat {
            assert_ne!(full_request.request_fingerprint, claim.request_fingerprint);
            assert!(matches!(
                chat_repo.begin_turn(&full_request).await.unwrap(),
                BeginChatTurn::Conflict
            ));
        }
        let mut user_message = ChatMessage::new(
            user_id,
            conversation_character_id,
            novel_id,
            "user".into(),
            marker.into(),
            claim.reader_identity.clone(),
            Some(chapter_context),
        )
        .with_turn_id(claim.id);
        user_message.created_at = created_at;
        let mut character_message = ChatMessage::new(
            user_id,
            conversation_character_id,
            novel_id,
            "character".into(),
            format!("reply to {marker}"),
            claim.reader_identity.clone(),
            Some(chapter_context),
        )
        .with_turn_id(claim.id);
        character_message.created_at = created_at;
        chat_repo
            .complete_turn(&claim, attempt, &user_message, &character_message)
            .await
            .unwrap();
        user_message.persona_source_chapter_high_water = claim.persona_source_chapter_high_water;
        character_message.persona_source_chapter_high_water =
            claim.persona_source_chapter_high_water;
        if chapter_chat {
            full_request.reader_identity = Some("Updated display name".into());
            full_request.deviation_mode = "creative".into();
            for request in [&claim, &full_request] {
                assert!(matches!(
                    chat_repo.begin_turn(request).await.unwrap(),
                    BeginChatTurn::Completed {claim: stored, response}
                        if stored == claim && response == character_message.content
                ));
            }
            full_request.reader_identity_type = "character".into();
            full_request.reader_character_id = Some(reader_a);
            full_request.reader_identity = Some("Reader A".into());
            assert!(matches!(
                chat_repo.begin_turn(&full_request).await.unwrap(),
                BeginChatTurn::Conflict
            ));

            let retry = ChatTurnClaim {
                id: Uuid::new_v4(),
                ..claim
            };
            assert!(matches!(
                chat_repo.begin_turn(&retry).await.unwrap(),
                BeginChatTurn::Acquired { attempt: 1, .. }
            ));
            assert!(chat_repo
                .fail_turn(retry.id, 1, "provider_unavailable")
                .await
                .unwrap());
            let later_chapter = ChatTurnClaim {
                chapter_context: 3,
                persona_source_chapter_high_water: Some(3),
                ..retry.clone()
            };
            assert!(matches!(
                chat_repo.begin_turn(&later_chapter).await.unwrap(),
                BeginChatTurn::Conflict
            ));
            assert!(
                matches!(chat_repo.begin_turn(&retry).await.unwrap(), BeginChatTurn::Acquired { attempt: 2, claim } if claim == retry)
            );
            assert!(chat_repo
                .fail_turn(retry.id, 2, "test_cleanup")
                .await
                .unwrap());
        }
        committed.push((
            reader_character_id,
            chapter_context,
            chapter_chat,
            [character_message, user_message],
        ));
    }
    sqlx::query(
        "INSERT INTO chat_messages (character_id, user_id, novel_id, role, content, chapter_context) VALUES ($1, $2, $3, 'user', $4, 1)",
    )
    .bind(conversation_character_id)
    .bind(user_id)
    .bind(novel_id)
    .bind("LEGACY-NULL-TURN-MARKER")
    .execute(&pool)
    .await
    .unwrap();
    let legacy_turn_id = Uuid::new_v4();
    let legacy_fingerprint = vec![91_u8; 32];
    sqlx::query(
        "INSERT INTO chat_turns (\
             id, user_id, character_id, novel_id, request_fingerprint, chapter_context, \
             reader_identity, reader_identity_type, deviation_mode, status, completed_at) \
         VALUES ($1, $2, $3, $4, $5, 1, 'Self Reader', 'self', 'canon', \
                 'completed', NOW())",
    )
    .bind(legacy_turn_id)
    .bind(user_id)
    .bind(conversation_character_id)
    .bind(novel_id)
    .bind(&legacy_fingerprint)
    .execute(&pool)
    .await
    .unwrap();
    for (role, content) in [
        ("user", "LEGACY-UNPROVEN-TURN-MARKER"),
        ("character", "LEGACY-UNPROVEN-RESPONSE-MARKER"),
    ] {
        sqlx::query(
            "INSERT INTO chat_messages (\
                 turn_id, character_id, user_id, novel_id, role, content, \
                 reader_identity, chapter_context) \
             VALUES ($1, $2, $3, $4, $5, $6, 'Self Reader', 1)",
        )
        .bind(legacy_turn_id)
        .bind(conversation_character_id)
        .bind(user_id)
        .bind(novel_id)
        .bind(role)
        .bind(content)
        .execute(&pool)
        .await
        .unwrap();
    }
    let mismatched_turn_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO chat_turns (\
             id, user_id, character_id, novel_id, request_fingerprint, chapter_context, \
             persona_source_chapter_high_water, reader_identity, reader_identity_type, \
             deviation_mode, status, completed_at) \
         VALUES ($1, $2, $3, $4, $5, 2, 1, 'Self Reader', 'self', 'canon', \
                 'completed', NOW())",
    )
    .bind(mismatched_turn_id)
    .bind(user_id)
    .bind(conversation_character_id)
    .bind(novel_id)
    .bind(vec![92_u8; 32])
    .execute(&pool)
    .await
    .unwrap();
    for (role, content) in [
        ("user", "MISMATCHED-FUTURE-TURN-MARKER"),
        ("character", "MISMATCHED-FUTURE-RESPONSE-MARKER"),
    ] {
        sqlx::query(
            "INSERT INTO chat_messages (\
                 turn_id, character_id, user_id, novel_id, role, content, \
                 reader_identity, chapter_context) \
             VALUES ($1, $2, $3, $4, $5, $6, 'Self Reader', 1)",
        )
        .bind(mismatched_turn_id)
        .bind(conversation_character_id)
        .bind(user_id)
        .bind(novel_id)
        .bind(role)
        .bind(content)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO chat_messages (character_id, user_id, novel_id, role, content, chapter_context) VALUES ($1, $2, $3, 'user', $4, NULL)",
    )
    .bind(conversation_character_id)
    .bind(user_id)
    .bind(novel_id)
    .bind("LEGACY-NULL-CHAPTER-MARKER")
    .execute(&pool)
    .await
    .unwrap();

    let assert_messages = |actual: Vec<ChatMessage>, expected: Vec<&ChatMessage>, case: &str| {
        assert_eq!(actual.len(), expected.len(), "{case}");
        for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
            assert_eq!(
                (
                    actual.id,
                    actual.turn_id,
                    &actual.role,
                    &actual.content,
                    &actual.reader_identity,
                    actual.chapter_context,
                    actual.persona_source_chapter_high_water,
                    actual.created_at,
                    actual.user_id,
                    actual.character_id,
                    actual.novel_id,
                ),
                (
                    expected.id,
                    expected.turn_id,
                    &expected.role,
                    &expected.content,
                    &expected.reader_identity,
                    expected.chapter_context,
                    expected.persona_source_chapter_high_water,
                    expected.created_at,
                    expected.user_id,
                    expected.character_id,
                    expected.novel_id,
                ),
                "{case}, message {index}"
            );
        }
    };
    for (reader, progress) in [
        (None, 2),
        (None, 1),
        (None, 3),
        (Some(reader_a), 1),
        (Some(reader_b), 1),
        (Some(reader_b), 2),
        (Some(conversation_character_id), 3),
    ] {
        let eligible = |include_chapter_chat| {
            committed
                .iter()
                .rev()
                .filter(move |(identity, chapter, chapter_chat, _)| {
                    *identity == reader
                        && *chapter <= progress
                        && (include_chapter_chat || !chapter_chat)
                })
                .flat_map(|(_, _, _, messages)| messages)
        };
        let scope = format!("reader {reader:?}, progress {progress}");
        assert_eq!(
            chat_repo
                .count(
                    conversation_character_id,
                    user_id,
                    novel_id,
                    reader,
                    progress
                )
                .await
                .unwrap(),
            eligible(true).count(),
            "{scope}"
        );
        for limit in [0, 1, 2, 3, 10, 20] {
            let recent = chat_repo
                .find_recent(
                    conversation_character_id,
                    user_id,
                    novel_id,
                    reader,
                    progress,
                    limit,
                )
                .await
                .unwrap();
            let mut expected = eligible(true).take(limit).collect::<Vec<_>>();
            expected.reverse();
            assert_messages(recent, expected, &format!("{scope}, recent limit {limit}"));
        }
        for include_chapter_chat in [true, false] {
            for (limit, offset) in [
                (0, 0),
                (10, 0),
                (20, 0),
                (2, 0),
                (2, 0),
                (2, 2),
                (3, 0),
                (3, 3),
                (3, 6),
            ] {
                let page = chat_repo
                    .find_by_character_user(
                        conversation_character_id,
                        user_id,
                        novel_id,
                        reader,
                        progress,
                        limit,
                        offset,
                        include_chapter_chat,
                    )
                    .await
                    .unwrap();
                assert_messages(
                    page,
                    eligible(include_chapter_chat).skip(offset as usize).take(limit as usize).collect(),
                    &format!("{scope}, page limit {limit}, offset {offset}, chapter chat {include_chapter_chat}"),
                );
            }
        }
    }

    let legacy_replay = chat_repo
        .begin_turn(&ChatTurnClaim {
            id: legacy_turn_id,
            user_id,
            character_id: conversation_character_id,
            novel_id,
            request_fingerprint: legacy_fingerprint,
            chapter_context: 1,
            persona_source_chapter_high_water: Some(1),
            reader_identity: Some("Self Reader".into()),
            reader_identity_type: "self".into(),
            reader_character_id: None,
            deviation_mode: "canon".into(),
            world_revision: [91; 32],
        })
        .await
        .unwrap();
    assert!(matches!(legacy_replay, BeginChatTurn::Conflict));

    delete_fixture_user(&pool, user_id).await;
}

#[tokio::test(flavor = "current_thread")]
async fn production_repositories_match_fresh_schema() {
    let recorder = metrics_exporter_prometheus::PrometheusBuilder::new().build_recorder();
    let metrics = recorder.handle();
    let _recorder_guard = metrics::set_default_local_recorder(&recorder);
    let acknowledged = |operation: &str| -> u64 {
        let key = format!(
            "novelworld_durable_commit_acknowledgements_total{{operation=\"{operation}\"}} "
        );
        metrics
            .render()
            .lines()
            .find_map(|line| line.strip_prefix(&key).map(|value| value.parse().unwrap()))
            .unwrap_or(0)
    };
    let pool = connect_test_pool(4).await;
    assert!(PgReadinessProbe::new(pool.clone()).is_ready().await);

    let user_id = Uuid::new_v4();
    let novel_id = Uuid::new_v4();
    let chapter_id = Uuid::new_v4();
    let character_id = Uuid::new_v4();

    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, $3)")
        .bind(user_id)
        .bind(format!("repository-contract-{user_id}@test.invalid"))
        .bind("not-a-real-password-hash")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO novels (id, user_id, title) VALUES ($1, $2, $3)")
        .bind(novel_id)
        .bind(user_id)
        .bind("Repository contract")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO chapters (id, novel_id, chapter_number, content) VALUES ($1, $2, 1, $3)",
    )
    .bind(chapter_id)
    .bind(novel_id)
    .bind("A chapter long enough for persistence testing.")
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO characters (id, novel_id, name) VALUES ($1, $2, $3)")
        .bind(character_id)
        .bind(novel_id)
        .bind("Contract Character")
        .execute(&pool)
        .await
        .unwrap();

    let memory_repo = PgMemoryRepository::new(pool.clone());
    let mut memory = Memory::new_permanent(
        character_id,
        user_id,
        novel_id,
        "The reader kept a promise.".into(),
        8,
        1,
    );
    let embedding = vec![0.1_f32; 1536];
    memory.embedding = Some(embedding.clone());
    memory_repo.save(&memory).await.unwrap();
    let memory_without_embedding = Memory::new_permanent(
        character_id,
        user_id,
        novel_id,
        "The reader chose the narrow pass.".into(),
        8,
        1,
    );
    let competing_memory_repo = PgMemoryRepository::new(pool.clone());
    let (first_insert, second_insert) = tokio::join!(
        memory_repo.insert_if_absent(&memory_without_embedding),
        competing_memory_repo.insert_if_absent(&memory_without_embedding),
    );
    assert_eq!(
        [first_insert.unwrap(), second_insert.unwrap()]
            .into_iter()
            .filter(|inserted| *inserted)
            .count(),
        1,
        "the database must elect exactly one permanent-fact writer",
    );
    assert!(!memory_repo
        .insert_if_absent(&memory_without_embedding)
        .await
        .unwrap());
    let mut future_memory = Memory::new_permanent(
        character_id,
        user_id,
        novel_id,
        "A future revelation.".into(),
        9,
        3,
    );
    future_memory.embedding = Some(embedding.clone());
    memory_repo.save(&future_memory).await.unwrap();
    let mut unscoped_memory = Memory::new_permanent(
        character_id,
        user_id,
        novel_id,
        "Unknown provenance.".into(),
        10,
        1,
    );
    unscoped_memory.chapter_number = None;
    assert!(memory_repo.save(&unscoped_memory).await.is_err());
    sqlx::query(
        "INSERT INTO character_memories (id, character_id, user_id, novel_id, layer, content, importance, chapter_number) VALUES ($1, $2, $3, $4, 'permanent', $5, 10, NULL)",
    )
    .bind(unscoped_memory.id)
    .bind(character_id)
    .bind(user_id)
    .bind(novel_id)
    .bind("Legacy memory without provenance")
    .execute(&pool)
    .await
    .unwrap();
    // A fresh adapter instance models an agent-service restart. Permanent facts
    // remain directly retrievable without an embedding; pgvector is only the
    // optional semantic-search projection.
    let restarted_memory_repo = PgMemoryRepository::new(pool.clone());
    let memories = restarted_memory_repo
        .find_by_layer(
            character_id,
            user_id,
            novel_id,
            MemoryLayer::Permanent,
            1,
            10,
            0,
        )
        .await
        .unwrap();
    assert_eq!(memories.len(), 2);
    assert!(memories
        .iter()
        .any(|memory| memory.content == "The reader chose the narrow pass."));
    assert!(memories
        .iter()
        .all(|memory| memory.content != "A future revelation."));
    assert!(restarted_memory_repo
        .find_by_layer(
            character_id,
            Uuid::new_v4(),
            novel_id,
            MemoryLayer::Permanent,
            1,
            10,
            0,
        )
        .await
        .unwrap()
        .is_empty());
    let mut quarantined_precontract = Memory::new_permanent(
        character_id,
        user_id,
        novel_id,
        "private pre-contract semantic marker".into(),
        7,
        1,
    );
    quarantined_precontract.embedding = Some(embedding.clone());
    restarted_memory_repo
        .save(&quarantined_precontract)
        .await
        .unwrap();
    let semantic = restarted_memory_repo
        .search_similar(character_id, user_id, novel_id, &embedding, 1, 5)
        .await
        .unwrap();
    assert_eq!(semantic.len(), 1);
    assert!(semantic
        .iter()
        .all(|memory| memory.id != quarantined_precontract.id));

    let mut unproven_mid = Memory::new_permanent(
        character_id,
        user_id,
        novel_id,
        "derived summary without a source marker".into(),
        6,
        1,
    );
    unproven_mid.layer = MemoryLayer::Mid;
    assert!(restarted_memory_repo.save(&unproven_mid).await.is_err());

    let mut proven_mid = unproven_mid.clone();
    proven_mid.id = Uuid::new_v4();
    proven_mid.content = "derived summary with proven persona sources".into();
    proven_mid.persona_source_chapter_high_water = Some(1);
    restarted_memory_repo.save(&proven_mid).await.unwrap();
    sqlx::query(
        "INSERT INTO character_memories (\
             id, character_id, user_id, novel_id, layer, content, importance, chapter_number) \
         VALUES ($1, $2, $3, $4, 'mid', $5, 6, 1)",
    )
    .bind(unproven_mid.id)
    .bind(character_id)
    .bind(user_id)
    .bind(novel_id)
    .bind(&unproven_mid.content)
    .execute(&pool)
    .await
    .unwrap();
    let mid_memories = restarted_memory_repo
        .find_by_layer(character_id, user_id, novel_id, MemoryLayer::Mid, 1, 10, 0)
        .await
        .unwrap();
    assert_eq!(mid_memories.len(), 1);
    assert_eq!(mid_memories[0].id, proven_mid.id);

    let mut proven_long = proven_mid.clone();
    proven_long.id = Uuid::new_v4();
    proven_long.layer = MemoryLayer::Long;
    proven_long.content = "semantic memory with proven persona sources".into();
    proven_long.embedding = Some(embedding.clone());
    restarted_memory_repo.save(&proven_long).await.unwrap();
    let legacy_long_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO character_memories (\
             id, character_id, user_id, novel_id, layer, content, importance, \
             chapter_number, embedding) \
         SELECT $1, $2, $3, $4, 'long', $5, 6, 1, embedding \
         FROM character_memories WHERE id = $6",
    )
    .bind(legacy_long_id)
    .bind(character_id)
    .bind(user_id)
    .bind(novel_id)
    .bind("legacy semantic memory without persona provenance")
    .bind(memory.id)
    .execute(&pool)
    .await
    .unwrap();
    let semantic = restarted_memory_repo
        .search_similar(character_id, user_id, novel_id, &embedding, 1, 10)
        .await
        .unwrap();
    assert!(semantic.iter().any(|memory| memory.id == proven_long.id));
    assert!(semantic.iter().all(|memory| memory.id != legacy_long_id));

    let mut invalid_permanent = Memory::new_permanent(
        character_id,
        user_id,
        novel_id,
        "permanent fact with an invalid derived marker".into(),
        8,
        1,
    );
    invalid_permanent.persona_source_chapter_high_water = Some(1);
    assert!(restarted_memory_repo
        .save(&invalid_permanent)
        .await
        .is_err());
    assert!(restarted_memory_repo
        .insert_if_absent(&invalid_permanent)
        .await
        .is_err());

    let constraint_error = sqlx::query(
        "INSERT INTO character_memories (\
             id, character_id, user_id, novel_id, layer, content, importance, \
             chapter_number, persona_source_chapter_high_water) \
         VALUES ($1, $2, $3, $4, 'permanent', $5, 8, 1, 1)",
    )
    .bind(Uuid::new_v4())
    .bind(character_id)
    .bind(user_id)
    .bind(novel_id)
    .bind("database constraint must reject a permanent provenance marker")
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(
        constraint_error
            .as_database_error()
            .and_then(|error| error.code()),
        Some(std::borrow::Cow::Borrowed("23514")),
    );

    let chat_repo = PgChatRepository::new(pool.clone());
    let claim = ChatTurnClaim {
        id: Uuid::new_v4(),
        user_id,
        character_id,
        novel_id,
        request_fingerprint: vec![1; 32],
        chapter_context: 1,
        persona_source_chapter_high_water: Some(1),
        reader_identity: Some("Reader".into()),
        reader_identity_type: "self".into(),
        reader_character_id: None,
        deviation_mode: "canon".into(),
        world_revision: [1; 32],
    };
    let attempt = match chat_repo.begin_turn(&claim).await.unwrap() {
        BeginChatTurn::Acquired { attempt, .. } => attempt,
        result => panic!("unexpected turn reservation: {result:?}"),
    };
    let stored_world_revision: Vec<u8> =
        sqlx::query_scalar("SELECT world_revision FROM chat_turns WHERE id = $1")
            .bind(claim.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stored_world_revision, claim.world_revision);
    let user_message = ChatMessage::new(
        user_id,
        character_id,
        novel_id,
        "user".into(),
        "Hello".into(),
        Some("Reader".into()),
        Some(1),
    )
    .with_turn_id(claim.id);
    let character_message = ChatMessage::new(
        user_id,
        character_id,
        novel_id,
        "character".into(),
        "Welcome".into(),
        Some("Reader".into()),
        Some(1),
    )
    .with_turn_id(claim.id);
    let before_fence = acknowledged("chat");
    let stale_revision_claim = ChatTurnClaim {
        world_revision: [2; 32],
        ..claim.clone()
    };
    assert!(chat_repo
        .complete_turn(
            &stale_revision_claim,
            attempt,
            &user_message,
            &character_message,
        )
        .await
        .is_err());
    let (pre_commit_status, pre_commit_messages): (String, i64) = sqlx::query_as(
        "SELECT status, (SELECT COUNT(*) FROM chat_messages WHERE turn_id = $1) FROM chat_turns WHERE id = $1",
    )
    .bind(claim.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pre_commit_status, "in_progress");
    assert_eq!(pre_commit_messages, 0);
    assert_eq!(acknowledged("chat"), before_fence);
    let before_commit = acknowledged("chat");
    chat_repo
        .complete_turn(&claim, attempt, &user_message, &character_message)
        .await
        .unwrap();

    let (completed_chat, message_count): (String, i64) = sqlx::query_as(
        "SELECT status, (SELECT COUNT(*) FROM chat_messages WHERE turn_id = $1) FROM chat_turns WHERE id = $1",
    )
    .bind(claim.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((completed_chat.as_str(), message_count), ("completed", 2));
    assert_eq!(acknowledged("chat") - before_commit, 1);

    let missing_revision_error = sqlx::query(
        "INSERT INTO chat_turns (id, user_id, character_id, novel_id, request_fingerprint, chapter_context, persona_source_chapter_high_water, reader_identity_type, deviation_mode, status, lease_expires_at) VALUES ($1, $2, $3, $4, $5, 1, 1, 'self', 'canon', 'in_progress', NOW() + INTERVAL '2 minutes')",
    )
    .bind(Uuid::new_v4())
    .bind(user_id)
    .bind(character_id)
    .bind(novel_id)
    .bind(vec![21_u8; 32])
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(
        missing_revision_error
            .as_database_error()
            .and_then(|error| error.constraint()),
        Some("chat_turns_world_revision_state_check")
    );
    let short_revision_error = sqlx::query(
        "INSERT INTO chat_turns (id, user_id, character_id, novel_id, request_fingerprint, world_revision, chapter_context, persona_source_chapter_high_water, reader_identity_type, deviation_mode, status, failure_code) VALUES ($1, $2, $3, $4, $5, $6, 1, 1, 'self', 'canon', 'failed', 'invalid_revision')",
    )
    .bind(Uuid::new_v4())
    .bind(user_id)
    .bind(character_id)
    .bind(novel_id)
    .bind(vec![22_u8; 32])
    .bind(vec![22_u8; 31])
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(
        short_revision_error
            .as_database_error()
            .and_then(|error| error.constraint()),
        Some("chat_turns_world_revision_check")
    );

    let legacy_failed_claim = ChatTurnClaim {
        id: Uuid::new_v4(),
        request_fingerprint: vec![23; 32],
        world_revision: [23; 32],
        ..claim.clone()
    };
    sqlx::query(
        "INSERT INTO chat_turns (id, user_id, character_id, novel_id, request_fingerprint, chapter_context, persona_source_chapter_high_water, reader_identity, reader_identity_type, deviation_mode, status, failure_code) VALUES ($1, $2, $3, $4, $5, 1, 1, 'Reader', 'self', 'canon', 'failed', 'legacy_failure')",
    )
    .bind(legacy_failed_claim.id)
    .bind(user_id)
    .bind(character_id)
    .bind(novel_id)
    .bind(&legacy_failed_claim.request_fingerprint)
    .execute(&pool)
    .await
    .unwrap();
    let legacy_attempt = match chat_repo.begin_turn(&legacy_failed_claim).await.unwrap() {
        BeginChatTurn::Acquired {
            claim: persisted,
            attempt,
        } if persisted.world_revision == legacy_failed_claim.world_revision => attempt,
        result => panic!("legacy failed turn was not refreshed: {result:?}"),
    };
    assert_eq!(legacy_attempt, 2);
    let refreshed_revision: Vec<u8> =
        sqlx::query_scalar("SELECT world_revision FROM chat_turns WHERE id = $1")
            .bind(legacy_failed_claim.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(refreshed_revision, legacy_failed_claim.world_revision);
    assert!(chat_repo
        .fail_turn(legacy_failed_claim.id, legacy_attempt, "test_cleanup")
        .await
        .unwrap());

    let future_claim = ChatTurnClaim {
        id: Uuid::new_v4(),
        request_fingerprint: vec![2; 32],
        chapter_context: 3,
        ..claim.clone()
    };
    let future_attempt = match chat_repo.begin_turn(&future_claim).await.unwrap() {
        BeginChatTurn::Acquired { attempt, .. } => attempt,
        result => panic!("unexpected future turn reservation: {result:?}"),
    };
    let future_user_message = ChatMessage::new(
        user_id,
        character_id,
        novel_id,
        "user".into(),
        "Ask about the future".into(),
        Some("Reader".into()),
        Some(3),
    )
    .with_turn_id(future_claim.id);
    let future_character_message = ChatMessage::new(
        user_id,
        character_id,
        novel_id,
        "character".into(),
        "A future spoiler".into(),
        Some("Reader".into()),
        Some(3),
    )
    .with_turn_id(future_claim.id);
    let before_future = acknowledged("chat");
    chat_repo
        .complete_turn(
            &future_claim,
            future_attempt,
            &future_user_message,
            &future_character_message,
        )
        .await
        .unwrap();
    let (future_status, future_messages): (String, i64) = sqlx::query_as(
        "SELECT status, (SELECT COUNT(*) FROM chat_messages WHERE turn_id = $1) FROM chat_turns WHERE id = $1",
    )
    .bind(future_claim.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((future_status.as_str(), future_messages), ("completed", 2));
    assert_eq!(acknowledged("chat") - before_future, 1);
    let messages = chat_repo
        .find_recent(character_id, user_id, novel_id, None, 1, 10)
        .await
        .unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0].reader_identity.as_deref(), Some("Reader"));
    assert_eq!(messages[1].chapter_context, Some(1));
    assert_eq!(
        chat_repo
            .find_by_character_user(character_id, user_id, novel_id, None, 1, 10, 0, true)
            .await
            .unwrap()
            .len(),
        2
    );
    let before_replay = acknowledged("chat");
    let advanced_context = ChatTurnClaim {
        chapter_context: 2,
        deviation_mode: "creative".into(),
        world_revision: [99; 32],
        ..claim.clone()
    };
    assert!(matches!(
        chat_repo.begin_turn(&advanced_context).await.unwrap(),
        BeginChatTurn::Completed {
            claim: persisted,
            response
        } if persisted == claim && response == "Welcome"
    ));
    assert!(matches!(
        chat_repo
            .begin_turn(&ChatTurnClaim {
                request_fingerprint: vec![9; 32],
                ..claim.clone()
            })
            .await
            .unwrap(),
        BeginChatTurn::Conflict
    ));

    assert_eq!(acknowledged("chat"), before_replay);
    let reclaim_claim = ChatTurnClaim {
        id: Uuid::new_v4(),
        request_fingerprint: vec![3; 32],
        ..claim.clone()
    };
    let (first, second) = tokio::join!(
        chat_repo.begin_turn(&reclaim_claim),
        chat_repo.begin_turn(&reclaim_claim)
    );
    let (first, second) = (first.unwrap(), second.unwrap());
    assert!(matches!(
        (&first, &second),
        (
            BeginChatTurn::Acquired { attempt: 1, .. },
            BeginChatTurn::InProgress { .. }
        ) | (
            BeginChatTurn::InProgress { .. },
            BeginChatTurn::Acquired { attempt: 1, .. }
        )
    ));
    sqlx::query(
        "UPDATE chat_turns SET lease_expires_at = NOW() - INTERVAL '1 second' WHERE id = $1",
    )
    .bind(reclaim_claim.id)
    .execute(&pool)
    .await
    .unwrap();
    let refreshed_reclaim_claim = ChatTurnClaim {
        world_revision: [3; 32],
        ..reclaim_claim.clone()
    };
    let reclaimed_attempt = match chat_repo
        .begin_turn(&refreshed_reclaim_claim)
        .await
        .unwrap()
    {
        BeginChatTurn::Acquired {
            claim: persisted,
            attempt,
        } if persisted.world_revision == refreshed_reclaim_claim.world_revision => attempt,
        result => panic!("unexpected reclaimed turn: {result:?}"),
    };
    assert_eq!(reclaimed_attempt, 2);
    let reclaimed_user = ChatMessage::new(
        user_id,
        character_id,
        novel_id,
        "user".into(),
        "Retry me".into(),
        Some("Reader".into()),
        Some(1),
    )
    .with_turn_id(reclaim_claim.id);
    let reclaimed_character = ChatMessage::new(
        user_id,
        character_id,
        novel_id,
        "character".into(),
        "Recovered once".into(),
        Some("Reader".into()),
        Some(1),
    )
    .with_turn_id(reclaim_claim.id);
    let before_reclaim = acknowledged("chat");
    assert!(chat_repo
        .complete_turn(&reclaim_claim, 1, &reclaimed_user, &reclaimed_character,)
        .await
        .is_err());
    assert!(chat_repo
        .complete_turn(
            &reclaim_claim,
            reclaimed_attempt,
            &reclaimed_user,
            &reclaimed_character,
        )
        .await
        .is_err());
    assert_eq!(acknowledged("chat"), before_reclaim);
    chat_repo
        .complete_turn(
            &refreshed_reclaim_claim,
            reclaimed_attempt,
            &reclaimed_user,
            &reclaimed_character,
        )
        .await
        .unwrap();
    let reclaimed_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM chat_messages WHERE turn_id = $1")
            .bind(reclaim_claim.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(reclaimed_count, 2);
    assert_eq!(acknowledged("chat") - before_reclaim, 1);

    let active_claim = ChatTurnClaim {
        id: Uuid::new_v4(),
        request_fingerprint: vec![5; 32],
        ..claim.clone()
    };
    assert!(matches!(
        chat_repo.begin_turn(&active_claim).await.unwrap(),
        BeginChatTurn::Acquired { attempt: 1, .. }
    ));
    let next_claim = ChatTurnClaim {
        id: Uuid::new_v4(),
        request_fingerprint: vec![6; 32],
        ..claim.clone()
    };
    assert!(matches!(
        chat_repo.begin_turn(&next_claim).await.unwrap(),
        BeginChatTurn::InProgress {
            retry_after_seconds: 1..=120
        }
    ));
    sqlx::query(
        "UPDATE chat_turns SET lease_expires_at = NOW() - INTERVAL '1 second' WHERE id = $1",
    )
    .bind(active_claim.id)
    .execute(&pool)
    .await
    .unwrap();
    let next_attempt = match chat_repo.begin_turn(&next_claim).await.unwrap() {
        BeginChatTurn::Acquired { attempt, .. } => attempt,
        result => panic!("unexpected next turn reservation: {result:?}"),
    };
    assert_eq!(next_attempt, 1);
    assert!(matches!(
        chat_repo.begin_turn(&active_claim).await.unwrap(),
        BeginChatTurn::Conflict
    ));
    assert!(chat_repo
        .fail_turn(next_claim.id, next_attempt, "test_cleanup")
        .await
        .unwrap());

    let failed_claim = ChatTurnClaim {
        id: Uuid::new_v4(),
        request_fingerprint: vec![7; 32],
        ..claim.clone()
    };
    let failed_attempt = match chat_repo.begin_turn(&failed_claim).await.unwrap() {
        BeginChatTurn::Acquired { attempt, .. } => attempt,
        result => panic!("unexpected failed turn reservation: {result:?}"),
    };
    assert!(chat_repo
        .fail_turn(failed_claim.id, failed_attempt, "llm_error")
        .await
        .unwrap());
    let expired_other_claim = ChatTurnClaim {
        id: Uuid::new_v4(),
        request_fingerprint: vec![8; 32],
        ..claim.clone()
    };
    assert!(matches!(
        chat_repo.begin_turn(&expired_other_claim).await.unwrap(),
        BeginChatTurn::Acquired { attempt: 1, .. }
    ));
    sqlx::query(
        "UPDATE chat_turns SET lease_expires_at = NOW() - INTERVAL '1 second' WHERE id = $1",
    )
    .bind(expired_other_claim.id)
    .execute(&pool)
    .await
    .unwrap();
    let recovered_failed_attempt = match chat_repo.begin_turn(&failed_claim).await.unwrap() {
        BeginChatTurn::Acquired { attempt, .. } => attempt,
        result => panic!("failed key was not recovered: {result:?}"),
    };
    assert_eq!(recovered_failed_attempt, 2);
    let (expired_status, expired_failure): (String, Option<String>) =
        sqlx::query_as("SELECT status, failure_code FROM chat_turns WHERE id = $1")
            .bind(expired_other_claim.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(expired_status, "failed");
    assert_eq!(expired_failure.as_deref(), Some("superseded"));
    assert!(chat_repo
        .fail_turn(failed_claim.id, recovered_failed_attempt, "test_cleanup")
        .await
        .unwrap());

    let before_chat_rollback = acknowledged("chat");
    let rollback_claim = ChatTurnClaim {
        id: Uuid::new_v4(),
        request_fingerprint: vec![4; 32],
        ..claim.clone()
    };
    let rollback_attempt = match chat_repo.begin_turn(&rollback_claim).await.unwrap() {
        BeginChatTurn::Acquired { attempt, .. } => attempt,
        result => panic!("unexpected rollback turn reservation: {result:?}"),
    };
    let rollback_user = ChatMessage::new(
        user_id,
        character_id,
        novel_id,
        "user".into(),
        "Atomic?".into(),
        Some("Reader".into()),
        Some(1),
    )
    .with_turn_id(rollback_claim.id);
    let mut rollback_character = ChatMessage::new(
        user_id,
        character_id,
        novel_id,
        "character".into(),
        "Yes".into(),
        Some("Reader".into()),
        Some(1),
    )
    .with_turn_id(rollback_claim.id);
    rollback_character.id = rollback_user.id;
    assert!(chat_repo
        .complete_turn(
            &rollback_claim,
            rollback_attempt,
            &rollback_user,
            &rollback_character,
        )
        .await
        .is_err());
    let (rollback_status, rollback_messages): (String, i64) = sqlx::query_as(
        "SELECT status, (SELECT COUNT(*) FROM chat_messages WHERE turn_id = $1) FROM chat_turns WHERE id = $1",
    )
    .bind(rollback_claim.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(rollback_status, "in_progress");
    assert_eq!(rollback_messages, 0);
    assert_eq!(acknowledged("chat"), before_chat_rollback);

    let world_state_repo = PgWorldStateRepository::new(pool.clone());
    let mut legacy_state = world_state_repo
        .get_or_create(user_id, novel_id)
        .await
        .unwrap();
    let player = PlayerEntity::new(
        user_id,
        novel_id,
        5,
        "云舟".into(),
        "来自边城的地图学徒。".into(),
        vec!["辨认古地图".into()],
        Some("north-tower".into()),
        vec!["旧地图".into()],
    )
    .unwrap();
    legacy_state.state["relationships"] = serde_json::json!({
        "not-a-uuid": {"score": 55, "last_change": "malformed legacy state"}
    });
    world_state_repo.update(&legacy_state).await.unwrap();
    let malformed_before: (serde_json::Value, String) = sqlx::query_as(
        "SELECT state, updated_at::text FROM world_states WHERE user_id = $1 AND novel_id = $2",
    )
    .bind(user_id)
    .bind(novel_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(world_state_repo
        .create_player_entity(&player)
        .await
        .is_err());
    let malformed_after: (serde_json::Value, String) = sqlx::query_as(
        "SELECT state, updated_at::text FROM world_states WHERE user_id = $1 AND novel_id = $2",
    )
    .bind(user_id)
    .bind(novel_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(malformed_after, malformed_before);

    legacy_state.state["relationships"] = serde_json::json!({});
    legacy_state.state["choices"] = serde_json::json!([{ "chapter": 6 }]);
    world_state_repo.update(&legacy_state).await.unwrap();
    let future_choice_before: serde_json::Value =
        sqlx::query_scalar("SELECT state FROM world_states WHERE user_id = $1 AND novel_id = $2")
            .bind(user_id)
            .bind(novel_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(world_state_repo
        .create_player_entity(&player)
        .await
        .is_err());
    let future_choice_after: serde_json::Value =
        sqlx::query_scalar("SELECT state FROM world_states WHERE user_id = $1 AND novel_id = $2")
            .bind(user_id)
            .bind(novel_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(future_choice_after, future_choice_before);
    assert!(future_choice_after.get("player_entity").is_none());

    legacy_state.state["choices"] = serde_json::json!([]);
    legacy_state
        .update_relationship(&character_id.to_string(), 5, "legacy trust")
        .unwrap();
    world_state_repo.update(&legacy_state).await.unwrap();
    let (left_player, right_player) = tokio::join!(
        world_state_repo.create_player_entity(&player),
        world_state_repo.create_player_entity(&player)
    );
    assert_eq!(left_player.unwrap(), right_player.unwrap());
    let competing = PlayerEntity::new(
        user_id,
        novel_id,
        1,
        "另一名玩家".into(),
        "来自另一条时间线。".into(),
        vec!["观察".into()],
        Some("north-tower".into()),
        vec![],
    )
    .unwrap();
    let competing_error = world_state_repo
        .create_player_entity(&competing)
        .await
        .unwrap_err();
    assert!(matches!(
        competing_error.downcast_ref::<WorldStateError>(),
        Some(WorldStateError::TimelineConflict(_))
    ));

    let node_repo = PgNarrativeNodeRepository::new(pool.clone());
    let node = NarrativeNode::new(
        novel_id,
        1,
        "A decisive moment".into(),
        vec![NarrativeChoice {
            index: 0,
            text: "Stay".into(),
            hint: "Stand your ground".into(),
            generated_consequence: None,
        }],
    );
    node_repo.save(&node).await.unwrap();
    node_repo.save(&node).await.unwrap();
    assert_eq!(
        node_repo
            .find_by_chapter(novel_id, 1, None)
            .await
            .unwrap()
            .unwrap()
            .id,
        node.id
    );

    let choice_repo = PgUserChoiceRepository::new(pool.clone());
    sqlx::query(
        "INSERT INTO player_chapters (user_id, novel_id, chapter_number, content, origin) \
         VALUES ($1, $2, 1, '旧的续写章节。', 'continuation')",
    )
    .bind(user_id)
    .bind(novel_id)
    .execute(&pool)
    .await
    .unwrap();
    let initial_choice_fingerprint = world_state_repo
        .get_or_create(user_id, novel_id)
        .await
        .unwrap()
        .fingerprint();
    let mut first_transition = transition(1, "角色决定留下。");
    first_transition
        .relationship_changes
        .push(RelationshipChange {
            character_id,
            delta: 10,
            reason: "kept a promise".into(),
        });
    let draft = ChoiceCommit {
        user_id,
        novel_id,
        node_id: node.id,
        chapter_number: 1,
        choice_index: 0,
        choice_text: "Stay".into(),
        expected_world_state_fingerprint: initial_choice_fingerprint,
        transition: first_transition,
        rewritten_chapter_content: "原著开篇。角色决定留下。".into(),
    };
    let (left, right) = tokio::join!(
        choice_repo.commit_choice(&draft),
        choice_repo.commit_choice(&draft)
    );
    let left = left.unwrap();
    let right = right.unwrap();
    assert_eq!(left.choice.id, right.choice.id);
    assert_eq!(left.player_chapter_content, "原著开篇。角色决定留下。");
    assert_eq!(left.player_chapter_content, right.player_chapter_content);
    let persisted_player_chapter: (String, String) = sqlx::query_as(
        "SELECT content, origin FROM player_chapters \
         WHERE user_id = $1 AND novel_id = $2 AND chapter_number = 1",
    )
    .bind(user_id)
    .bind(novel_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        persisted_player_chapter,
        ("原著开篇。角色决定留下。".into(), "choice".into())
    );
    sqlx::query(
        "UPDATE player_chapters SET content = '遗留续写正文。', origin = 'continuation' \
         WHERE user_id = $1 AND novel_id = $2 AND chapter_number = 1",
    )
    .bind(user_id)
    .bind(novel_id)
    .execute(&pool)
    .await
    .unwrap();
    let legacy_replay = choice_repo.commit_choice(&draft).await.unwrap();
    assert!(legacy_replay
        .player_chapter_content
        .contains(&left.choice.consequence));
    assert_eq!(
        sqlx::query_as::<_, (String, String)>(
            "SELECT content, origin FROM player_chapters \
             WHERE user_id = $1 AND novel_id = $2 AND chapter_number = 1",
        )
        .bind(user_id)
        .bind(novel_id)
        .fetch_one(&pool)
        .await
        .unwrap(),
        (legacy_replay.player_chapter_content, "choice".into())
    );
    assert_eq!(
        left.world_state.state["choices"].as_array().unwrap().len(),
        1
    );
    let persisted_choices: serde_json::Value = sqlx::query_scalar(
        "SELECT state -> 'choices' FROM world_states WHERE user_id = $1 AND novel_id = $2",
    )
    .bind(user_id)
    .bind(novel_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(persisted_choices.as_array().unwrap().len(), 1);
    let persisted_state: serde_json::Value =
        sqlx::query_scalar("SELECT state FROM world_states WHERE user_id = $1 AND novel_id = $2")
            .bind(user_id)
            .bind(novel_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(persisted_state.get("relationships").is_none());
    assert_eq!(
        persisted_state["player_entity"]["relationships"][character_id.to_string()]["score"],
        65
    );
    assert_eq!(
        choice_repo
            .find_user_choice(user_id, node.id)
            .await
            .unwrap()
            .unwrap()
            .choice_index,
        0
    );

    let choice_prefix_fingerprint = world_state_repo
        .get_or_create(user_id, novel_id)
        .await
        .unwrap()
        .fingerprint();
    let mut more_drafts = Vec::new();
    for chapter_number in 2..=4 {
        let next = NarrativeNode::new(
            novel_id,
            chapter_number,
            format!("Decision {chapter_number}"),
            vec![NarrativeChoice {
                index: 0,
                text: format!("Choice {chapter_number}"),
                hint: "Continue".into(),
                generated_consequence: None,
            }],
        );
        node_repo.save(&next).await.unwrap();
        more_drafts.push(ChoiceCommit {
            user_id,
            novel_id,
            node_id: next.id,
            chapter_number,
            choice_index: 0,
            choice_text: format!("Choice {chapter_number}"),
            expected_world_state_fingerprint: choice_prefix_fingerprint,
            transition: transition(
                chapter_number,
                format!("第{chapter_number}章的选择已经生效。"),
            ),
            rewritten_chapter_content: format!("Rewritten chapter {chapter_number}"),
        });
    }
    let before_player_chapter_conflict: serde_json::Value =
        sqlx::query_scalar("SELECT state FROM world_states WHERE user_id = $1 AND novel_id = $2")
            .bind(user_id)
            .bind(novel_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    sqlx::query(
        "INSERT INTO player_chapters (user_id, novel_id, chapter_number, content, origin) \
         VALUES ($1, $2, 2, '另一条已提交分支。', 'choice')",
    )
    .bind(user_id)
    .bind(novel_id)
    .execute(&pool)
    .await
    .unwrap();
    let player_chapter_conflict = choice_repo
        .commit_choice(&more_drafts[0])
        .await
        .unwrap_err();
    assert!(player_chapter_conflict
        .to_string()
        .contains("player chapter conflicts with the committed choice"));
    assert!(matches!(
        player_chapter_conflict.downcast_ref::<WorldStateError>(),
        Some(WorldStateError::TimelineConflict(_))
    ));
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM user_choices WHERE user_id = $1 AND node_id = $2",
        )
        .bind(user_id)
        .bind(more_drafts[0].node_id)
        .fetch_one(&pool)
        .await
        .unwrap(),
        0
    );
    let after_player_chapter_conflict: serde_json::Value =
        sqlx::query_scalar("SELECT state FROM world_states WHERE user_id = $1 AND novel_id = $2")
            .bind(user_id)
            .bind(novel_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        after_player_chapter_conflict,
        before_player_chapter_conflict
    );
    assert_eq!(
        sqlx::query_as::<_, (String, String)>(
            "SELECT content, origin FROM player_chapters \
             WHERE user_id = $1 AND novel_id = $2 AND chapter_number = 2",
        )
        .bind(user_id)
        .bind(novel_id)
        .fetch_one(&pool)
        .await
        .unwrap(),
        ("另一条已提交分支。".into(), "choice".into())
    );
    sqlx::query(
        "DELETE FROM player_chapters \
         WHERE user_id = $1 AND novel_id = $2 AND chapter_number = 2",
    )
    .bind(user_id)
    .bind(novel_id)
    .execute(&pool)
    .await
    .unwrap();
    let second = choice_repo.commit_choice(&more_drafts[0]).await.unwrap();
    let stale_third = choice_repo
        .commit_choice(&more_drafts[1])
        .await
        .unwrap_err();
    assert!(matches!(
        stale_third.downcast_ref::<WorldStateError>(),
        Some(WorldStateError::TimelineConflict(_))
    ));
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM user_choices WHERE user_id = $1 AND node_id = $2"
        )
        .bind(user_id)
        .bind(more_drafts[1].node_id)
        .fetch_one(&pool)
        .await
        .unwrap(),
        0
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM player_chapters \
             WHERE user_id = $1 AND novel_id = $2 AND chapter_number = 3"
        )
        .bind(user_id)
        .bind(novel_id)
        .fetch_one(&pool)
        .await
        .unwrap(),
        0
    );
    let replayed_second = choice_repo.commit_choice(&more_drafts[0]).await.unwrap();
    assert_eq!(replayed_second.choice.id, second.choice.id);
    assert_eq!(
        replayed_second.player_chapter_content,
        second.player_chapter_content
    );
    more_drafts[1].expected_world_state_fingerprint = world_state_repo
        .get_or_create(user_id, novel_id)
        .await
        .unwrap()
        .fingerprint();
    choice_repo.commit_choice(&more_drafts[1]).await.unwrap();
    let valid_state: serde_json::Value =
        sqlx::query_scalar("SELECT state FROM world_states WHERE user_id = $1 AND novel_id = $2")
            .bind(user_id)
            .bind(novel_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(valid_state["choices"].as_array().unwrap().len(), 3);

    let too_late = NarrativeNode::new(
        novel_id,
        6,
        "Decision 6".into(),
        vec![NarrativeChoice {
            index: 0,
            text: "Choice 6".into(),
            hint: "Too late".into(),
            generated_consequence: None,
        }],
    );
    node_repo.save(&too_late).await.unwrap();
    let too_late_draft = ChoiceCommit {
        user_id,
        novel_id,
        node_id: too_late.id,
        chapter_number: 6,
        choice_index: 0,
        choice_text: "Choice 6".into(),
        expected_world_state_fingerprint: WorldState {
            user_id,
            novel_id,
            state: valid_state.clone(),
            updated_at: chrono::Utc::now(),
        }
        .fingerprint(),
        transition: transition(6, "这条选择不应越过玩家锚点。"),
        rewritten_chapter_content: "Rejected chapter 6".into(),
    };
    assert!(choice_repo.commit_choice(&too_late_draft).await.is_err());
    assert!(choice_repo
        .find_user_choice(user_id, too_late.id)
        .await
        .unwrap()
        .is_none());
    let after_rejected_choice: serde_json::Value =
        sqlx::query_scalar("SELECT state FROM world_states WHERE user_id = $1 AND novel_id = $2")
            .bind(user_id)
            .bind(novel_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(after_rejected_choice, valid_state);

    sqlx::query(
        "UPDATE world_states SET state = jsonb_set(state, '{player_entity,unknown}', 'true'::jsonb) WHERE user_id = $1 AND novel_id = $2",
    )
    .bind(user_id)
    .bind(novel_id)
    .execute(&pool)
    .await
    .unwrap();
    let malformed_player_state: serde_json::Value =
        sqlx::query_scalar("SELECT state FROM world_states WHERE user_id = $1 AND novel_id = $2")
            .bind(user_id)
            .bind(novel_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    more_drafts[2].expected_world_state_fingerprint = WorldState {
        user_id,
        novel_id,
        state: malformed_player_state,
        updated_at: chrono::Utc::now(),
    }
    .fingerprint();
    let malformed_player_error = choice_repo
        .commit_choice(&more_drafts[2])
        .await
        .unwrap_err();
    assert!(matches!(
        malformed_player_error.downcast_ref::<WorldStateError>(),
        Some(WorldStateError::InvalidPlayerEntity(_))
    ));
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM user_choices WHERE user_id = $1 AND node_id = $2",
        )
        .bind(user_id)
        .bind(more_drafts[2].node_id)
        .fetch_one(&pool)
        .await
        .unwrap(),
        0
    );
    sqlx::query("UPDATE world_states SET state = $3 WHERE user_id = $1 AND novel_id = $2")
        .bind(user_id)
        .bind(novel_id)
        .bind(&valid_state)
        .execute(&pool)
        .await
        .unwrap();

    sqlx::query(
        "UPDATE world_states SET state = '{\"choices\":{}}'::jsonb WHERE user_id = $1 AND novel_id = $2",
    )
    .bind(user_id)
    .bind(novel_id)
    .execute(&pool)
    .await
    .unwrap();
    let malformed_choices_state: serde_json::Value =
        sqlx::query_scalar("SELECT state FROM world_states WHERE user_id = $1 AND novel_id = $2")
            .bind(user_id)
            .bind(novel_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    more_drafts[2].expected_world_state_fingerprint = WorldState {
        user_id,
        novel_id,
        state: malformed_choices_state,
        updated_at: chrono::Utc::now(),
    }
    .fingerprint();
    let malformed_choices_error = choice_repo
        .commit_choice(&more_drafts[2])
        .await
        .unwrap_err();
    assert!(matches!(
        malformed_choices_error.downcast_ref::<WorldStateError>(),
        Some(WorldStateError::TimelineConflict(message))
            if message.contains("durable branch choices")
    ));
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM user_choices WHERE user_id = $1 AND node_id = $2",
        )
        .bind(user_id)
        .bind(more_drafts[2].node_id)
        .fetch_one(&pool)
        .await
        .unwrap(),
        0
    );
    sqlx::query("UPDATE world_states SET state = $3 WHERE user_id = $1 AND novel_id = $2")
        .bind(user_id)
        .bind(novel_id)
        .bind(valid_state)
        .execute(&pool)
        .await
        .unwrap();
    more_drafts[2].expected_world_state_fingerprint = world_state_repo
        .get_or_create(user_id, novel_id)
        .await
        .unwrap()
        .fingerprint();
    choice_repo.commit_choice(&more_drafts[2]).await.unwrap();

    let non_monotonic_node = NarrativeNode::new(
        novel_id,
        4,
        "A second decision at an already committed chapter".into(),
        vec![NarrativeChoice {
            index: 0,
            text: "Rewrite the past".into(),
            hint: "Rejected".into(),
            generated_consequence: None,
        }],
    )
    .for_user(user_id);
    node_repo.save(&non_monotonic_node).await.unwrap();
    let non_monotonic_draft = ChoiceCommit {
        user_id,
        novel_id,
        node_id: non_monotonic_node.id,
        chapter_number: 4,
        choice_index: 0,
        choice_text: "Rewrite the past".into(),
        expected_world_state_fingerprint: world_state_repo
            .get_or_create(user_id, novel_id)
            .await
            .unwrap()
            .fingerprint(),
        transition: transition(4, "这条同章选择不应进入已提交前缀。"),
        rewritten_chapter_content: "Rejected same-chapter rewrite".into(),
    };
    let non_monotonic_error = choice_repo
        .commit_choice(&non_monotonic_draft)
        .await
        .unwrap_err();
    assert!(matches!(
        non_monotonic_error.downcast_ref::<WorldStateError>(),
        Some(WorldStateError::TimelineConflict(_))
    ));
    assert!(choice_repo
        .find_user_choice(user_id, non_monotonic_node.id)
        .await
        .unwrap()
        .is_none());

    let competing_node = NarrativeNode::new(
        novel_id,
        5,
        "Competing decision".into(),
        vec![
            NarrativeChoice {
                index: 0,
                text: "Left".into(),
                hint: "Take the left path".into(),
                generated_consequence: None,
            },
            NarrativeChoice {
                index: 1,
                text: "Right".into(),
                hint: "Take the right path".into(),
                generated_consequence: None,
            },
        ],
    );
    node_repo.save(&competing_node).await.unwrap();
    let left_draft = ChoiceCommit {
        user_id,
        novel_id,
        node_id: competing_node.id,
        chapter_number: 5,
        choice_index: 0,
        choice_text: "Left".into(),
        expected_world_state_fingerprint: world_state_repo
            .get_or_create(user_id, novel_id)
            .await
            .unwrap()
            .fingerprint(),
        transition: transition(5, "角色选择左路。"),
        rewritten_chapter_content: "原著开篇。角色选择左路。".into(),
    };
    let right_draft = ChoiceCommit {
        choice_index: 1,
        choice_text: "Right".into(),
        transition: transition(5, "角色选择右路。"),
        rewritten_chapter_content: "原著开篇。角色选择右路。".into(),
        ..left_draft.clone()
    };
    let (left_result, right_result) = tokio::join!(
        choice_repo.commit_choice(&left_draft),
        choice_repo.commit_choice(&right_draft)
    );
    let (committed, rejected) = match (left_result, right_result) {
        (Ok(committed), Err(rejected)) | (Err(rejected), Ok(committed)) => (committed, rejected),
        outcomes => panic!("expected one committed choice and one rejection, got {outcomes:?}"),
    };
    assert!(rejected
        .to_string()
        .contains("player chapter conflicts with the committed choice"));
    assert!(matches!(
        rejected.downcast_ref::<WorldStateError>(),
        Some(WorldStateError::TimelineConflict(_))
    ));
    match committed.choice.choice_index {
        0 => assert_eq!(committed.player_chapter_content, "原著开篇。角色选择左路。"),
        1 => assert_eq!(committed.player_chapter_content, "原著开篇。角色选择右路。"),
        index => panic!("unexpected competing choice index {index}"),
    }
    let competing_choice_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM user_choices WHERE user_id = $1 AND node_id = $2")
            .bind(user_id)
            .bind(competing_node.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(competing_choice_count, 1);

    let world_context = WorldEntryContext {
        series_setting: None,
        model_version: 1,
        checkpoint_chapter: 5,
        unlocked_through_chapter: 6,
        characters: vec![WorldCharacterRef {
            id: character_id,
            name: "Hero".into(),
        }],
        locations: vec![WorldEntityRef {
            id: "north-tower".into(),
            name: "North Tower".into(),
        }],
        factions: vec![WorldEntityRef {
            id: "wardens".into(),
            name: "Wardens".into(),
        }],
        hard_rules: vec![WorldRuleRef {
            id: "rule-1".into(),
            description: "The dead remain dead.".into(),
        }],
        dead_character_ids: vec![],
        threads: vec![WorldEntityRef {
            id: "thread-1".into(),
            name: "Find the hidden path".into(),
        }],
        scheduled_events: vec![ScheduledCanonEvent {
            id: "event-2".into(),
            sequence: 2,
            summary: "The wardens defend the tower.".into(),
            character_ids: vec![character_id],
            location_ids: vec!["north-tower".into()],
            faction_ids: vec!["wardens".into()],
            death_character_ids: vec![],
            source_chapters: vec![6],
        }],
        character_goals: vec![CharacterGoalRef {
            id: "goal-1".into(),
            character_id,
            description: "Protect the tower.".into(),
            source_chapters: vec![1],
        }],
    };
    let started = world_state_repo
        .start_open_world(user_id, novel_id, &world_context, None)
        .await
        .unwrap();
    assert_eq!(started.open_world().unwrap().unwrap().turn_number, 0);
    let mut drifted_context = world_context.clone();
    drifted_context.model_version = 2;
    let resumed = world_state_repo
        .start_open_world(user_id, novel_id, &drifted_context, None)
        .await
        .unwrap();
    assert_eq!(resumed, started);
    assert_eq!(
        resumed
            .open_world()
            .unwrap()
            .unwrap()
            .entry_context
            .model_version,
        1
    );

    let world_turn_repo = PgWorldTurnRepository::new(pool.clone());
    let action = WorldAction {
        kind: WorldActionKind::Investigate,
        target_id: Some("thread-1".into()),
        intent: "追查塔中的隐秘道路".into(),
    };
    let claim = WorldTurnClaim {
        expected_source_chapter: None,
        id: Uuid::new_v4(),
        user_id,
        novel_id,
        request_fingerprint: vec![7; 32],
        action: action.clone(),
        expected_turn_number: 0,
        resolution: None,
    };
    let attempt = match world_turn_repo.begin_turn(&claim).await.unwrap() {
        BeginWorldTurn::Acquired { attempt, .. } => attempt,
        result => panic!("unexpected world turn reservation: {result:?}"),
    };
    let recoverable = world_turn_repo
        .recoverable_turn(user_id, novel_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(recoverable.turn_id, claim.id);
    assert_eq!(recoverable.action, action);
    assert_eq!(recoverable.expected_turn_number, 0);
    assert!(world_turn_repo
        .recoverable_turn(Uuid::new_v4(), novel_id)
        .await
        .unwrap()
        .is_none());
    assert!(world_turn_repo
        .recoverable_turn(user_id, Uuid::new_v4())
        .await
        .unwrap()
        .is_none());
    sqlx::query("UPDATE world_turns SET action = '{\"kind\":\"travel\"}'::jsonb WHERE id = $1")
        .bind(claim.id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(world_turn_repo
        .recoverable_turn(user_id, novel_id)
        .await
        .is_err());
    sqlx::query("UPDATE world_turns SET action = $2 WHERE id = $1")
        .bind(claim.id)
        .bind(serde_json::to_value(&action).unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let competing = WorldTurnClaim {
        id: Uuid::new_v4(),
        request_fingerprint: vec![8; 32],
        ..claim.clone()
    };
    assert!(matches!(
        world_turn_repo.begin_turn(&competing).await.unwrap(),
        BeginWorldTurn::InProgress { .. }
    ));
    let world_transition = WorldTurnTransition {
        schema_version: WORLD_TURN_SCHEMA_VERSION,
        prompt_version: WORLD_TURN_PROMPT_VERSION.into(),
        canon_model_version: 1,
        canonical_checkpoint_chapter: 5,
        rendered_narrative: "你在塔中找到一条隐秘道路，守门人开始相信你的判断。".into(),
        events: vec![
            TransitionEvent {
                summary: "玩家找到隐秘道路".into(),
                actor_character_ids: vec![],
                location_id: Some("north-tower".into()),
            },
            TransitionEvent {
                summary: "守门人继续巡视北塔".into(),
                actor_character_ids: vec![character_id],
                location_id: Some("north-tower".into()),
            },
        ],
        relationship_changes: vec![RelationshipChange {
            character_id,
            delta: 5,
            reason: "共享隐秘道路".into(),
        }],
        location_changes: vec![],
        thread_changes: vec![],
        player_location_id: None,
        inventory_additions: vec!["隐秘地图".into()],
        inventory_removals: vec![],
        knowledge_discoveries: vec!["北塔有隐秘道路".into()],
        faction_changes: vec![FactionStandingChange {
            faction_id: "wardens".into(),
            delta: 5,
            reason: "帮助守军".into(),
        }],
        attribute_changes: vec![],
        canonical_event_change: None,
    };
    let before_world_commit = acknowledged("world_turn");
    let completed = world_turn_repo
        .complete_turn(&claim, attempt, &world_transition, &world_context)
        .await
        .unwrap();
    assert!(world_turn_repo
        .recoverable_turn(user_id, novel_id)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        completed
            .world_state
            .open_world()
            .unwrap()
            .unwrap()
            .turn_number,
        1
    );
    assert_eq!(
        completed
            .world_state
            .player_entity()
            .unwrap()
            .unwrap()
            .inventory,
        vec!["旧地图", "隐秘地图"]
    );
    assert_eq!(
        world_state_repo
            .get_or_create(user_id, novel_id)
            .await
            .unwrap(),
        completed.world_state
    );
    assert_eq!(acknowledged("world_turn") - before_world_commit, 1);
    let before_world_replay = acknowledged("world_turn");
    match world_turn_repo.begin_turn(&claim).await.unwrap() {
        BeginWorldTurn::Completed {
            result: replayed,
            memory_projection,
        } => {
            assert_eq!(*replayed, completed);
            assert_eq!(memory_projection, MemoryProjectionStatus::Pending);
        }
        result => panic!("completed world turn did not replay: {result:?}"),
    }
    assert!(world_turn_repo
        .finish_memory_projection(claim.id, user_id, novel_id, MemoryProjectionStatus::Saved,)
        .await
        .unwrap());
    let advanced_replay = WorldTurnClaim {
        expected_turn_number: 1,
        ..claim.clone()
    };
    match world_turn_repo.begin_turn(&claim).await.unwrap() {
        BeginWorldTurn::Completed {
            result: replayed,
            memory_projection,
        } => {
            assert_eq!(*replayed, completed);
            assert_eq!(memory_projection, MemoryProjectionStatus::Saved);
        }
        result => panic!("exact completed world turn did not replay: {result:?}"),
    }
    assert!(matches!(
        world_turn_repo.begin_turn(&advanced_replay).await.unwrap(),
        BeginWorldTurn::Conflict
    ));
    assert!(!world_turn_repo
        .finish_memory_projection(claim.id, user_id, novel_id, MemoryProjectionStatus::Skipped,)
        .await
        .unwrap());
    let conflicting_reuse = WorldTurnClaim {
        action: WorldAction {
            intent: "不同动作".into(),
            ..action.clone()
        },
        ..claim.clone()
    };
    assert!(matches!(
        world_turn_repo
            .begin_turn(&conflicting_reuse)
            .await
            .unwrap(),
        BeginWorldTurn::Conflict
    ));
    assert!(matches!(
        world_turn_repo.begin_turn(&competing).await.unwrap(),
        BeginWorldTurn::Stale
    ));
    let current_journal = world_turn_repo
        .journal(user_id, novel_id, 100)
        .await
        .unwrap();
    assert_eq!(current_journal.len(), 1);
    assert_eq!(
        current_journal[0].transition.prompt_version,
        WORLD_TURN_PROMPT_VERSION
    );
    assert_eq!(
        current_journal[0].transition.rendered_narrative,
        "你在塔中找到一条隐秘道路，守门人开始相信你的判断。"
    );

    assert_eq!(acknowledged("world_turn"), before_world_replay);
    let before_world_rollback = acknowledged("world_turn");
    let rollback_claim = WorldTurnClaim {
        id: Uuid::new_v4(),
        request_fingerprint: vec![9; 32],
        expected_turn_number: 1,
        ..claim.clone()
    };
    let rollback_attempt = match world_turn_repo.begin_turn(&rollback_claim).await.unwrap() {
        BeginWorldTurn::Acquired { attempt, .. } => attempt,
        result => panic!("unexpected rollback reservation: {result:?}"),
    };
    assert_eq!(
        world_turn_repo
            .recoverable_turn(user_id, novel_id)
            .await
            .unwrap()
            .unwrap()
            .turn_id,
        rollback_claim.id
    );
    let rollback_transition = WorldTurnTransition {
        inventory_additions: vec![],
        inventory_removals: vec!["不存在的物品".into()],
        knowledge_discoveries: vec![],
        faction_changes: vec![],
        relationship_changes: vec![],
        rendered_narrative: "你试图使用一件并不存在的物品，世界拒绝了这次变化。".into(),
        events: vec![TransitionEvent {
            summary: "无效物品操作".into(),
            actor_character_ids: vec![],
            location_id: Some("north-tower".into()),
        }],
        ..world_transition.clone()
    };
    assert!(world_turn_repo
        .complete_turn(
            &rollback_claim,
            rollback_attempt,
            &rollback_transition,
            &world_context,
        )
        .await
        .is_err());
    let (persisted_turn, rollback_status): (i64, String) = sqlx::query_as(
        "SELECT (state #>> '{open_world,turn_number}')::BIGINT, \
                (SELECT status FROM world_turns WHERE id = $3) \
         FROM world_states WHERE user_id = $1 AND novel_id = $2",
    )
    .bind(user_id)
    .bind(novel_id)
    .bind(rollback_claim.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(persisted_turn, 1);
    assert_eq!(rollback_status, "in_progress");
    assert_eq!(acknowledged("world_turn"), before_world_rollback);
    assert!(world_turn_repo
        .fail_turn(rollback_claim.id, rollback_attempt, "test_cleanup")
        .await
        .unwrap());
    assert!(world_turn_repo
        .recoverable_turn(user_id, novel_id)
        .await
        .unwrap()
        .is_none());

    let rendered = metrics.render();
    let mut samples = rendered
        .lines()
        .filter(|line| line.starts_with("novelworld_durable_commit_acknowledgements_total"))
        .collect::<Vec<_>>();
    samples.sort_unstable();
    assert_eq!(
        samples,
        [
            "novelworld_durable_commit_acknowledgements_total{operation=\"chat\"} 3",
            "novelworld_durable_commit_acknowledgements_total{operation=\"world_turn\"} 1",
        ]
    );
    delete_fixture_user(&pool, user_id).await;
}

// ─── H4: world-turn idempotency and race contracts on real PostgreSQL ───
//
// These tests prove zero duplicate commit across retry/reordering races and
// completed-key replay semantics at the persistence layer (H4 exit evidence).

#[tokio::test]
async fn player_checkpoint_race_elects_exactly_one_timeline() {
    let pool = connect_test_pool(4).await;
    let user_id = Uuid::new_v4();
    let novel_id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, $3)")
        .bind(user_id)
        .bind(format!("player-race-{user_id}@test.invalid"))
        .bind("not-a-real-password-hash")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO novels (id, user_id, title, total_chapters, status) \
         VALUES ($1, $2, $3, 2, 'ready')",
    )
    .bind(novel_id)
    .bind(user_id)
    .bind("Player checkpoint race")
    .execute(&pool)
    .await
    .unwrap();
    let repo = PgWorldStateRepository::new(pool.clone());
    repo.get_or_create(user_id, novel_id).await.unwrap();
    let at_chapter_one = PlayerEntity::new(
        user_id,
        novel_id,
        1,
        "云舟".into(),
        "来自边城的地图学徒。".into(),
        vec!["辨认古地图".into()],
        Some("north-tower".into()),
        vec!["旧地图".into()],
    )
    .unwrap();
    let at_chapter_two = PlayerEntity::new(
        user_id,
        novel_id,
        2,
        at_chapter_one.name.clone(),
        at_chapter_one.background.clone(),
        at_chapter_one.capabilities.clone(),
        at_chapter_one.location_id.clone(),
        at_chapter_one.inventory.clone(),
    )
    .unwrap();

    let (left, right) = tokio::join!(
        repo.create_player_entity(&at_chapter_one),
        repo.create_player_entity(&at_chapter_two)
    );
    let results = [left, right];
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    let error = results
        .iter()
        .find_map(|result| result.as_ref().err())
        .expect("one checkpoint must lose the race");
    assert!(matches!(
        error.downcast_ref::<WorldStateError>(),
        Some(WorldStateError::TimelineConflict(_))
    ));
    let stored = repo
        .get_or_create(user_id, novel_id)
        .await
        .unwrap()
        .player_entity()
        .unwrap()
        .unwrap();
    assert!([1, 2].contains(&stored.canonical_checkpoint_chapter));

    delete_fixture_user(&pool, user_id).await;
}

#[tokio::test]
async fn open_world_and_choice_race_linearizes_without_partial_commit() {
    let pool = connect_test_pool(4).await;
    let user_id = Uuid::new_v4();
    let novel_id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, $3)")
        .bind(user_id)
        .bind(format!("choice-world-race-{user_id}@test.invalid"))
        .bind("not-a-real-password-hash")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO novels (id, user_id, title, total_chapters, status) \
         VALUES ($1, $2, $3, 1, 'ready')",
    )
    .bind(novel_id)
    .bind(user_id)
    .bind("Choice and world race")
    .execute(&pool)
    .await
    .unwrap();

    let world_repo = PgWorldStateRepository::new(pool.clone());
    world_repo.get_or_create(user_id, novel_id).await.unwrap();
    let player = PlayerEntity::new(
        user_id,
        novel_id,
        1,
        "云舟".into(),
        "来自边城的地图学徒。".into(),
        vec!["辨认古地图".into()],
        Some("north-tower".into()),
        vec![],
    )
    .unwrap();
    world_repo.create_player_entity(&player).await.unwrap();
    let context = WorldEntryContext {
        series_setting: None,
        model_version: 1,
        checkpoint_chapter: 1,
        unlocked_through_chapter: 1,
        characters: vec![],
        locations: vec![WorldEntityRef {
            id: "north-tower".into(),
            name: "North Tower".into(),
        }],
        factions: vec![],
        hard_rules: vec![],
        dead_character_ids: vec![],
        threads: vec![],
        scheduled_events: vec![],
        character_goals: vec![],
    };
    let node_repo = PgNarrativeNodeRepository::new(pool.clone());
    let choice_repo = PgUserChoiceRepository::new(pool.clone());
    let node = NarrativeNode::new(
        novel_id,
        1,
        "The last branch before entry".into(),
        vec![NarrativeChoice {
            index: 0,
            text: "Enter".into(),
            hint: "Continue".into(),
            generated_consequence: None,
        }],
    );
    node_repo.save(&node).await.unwrap();
    let draft = ChoiceCommit {
        user_id,
        novel_id,
        node_id: node.id,
        chapter_number: 1,
        choice_index: 0,
        choice_text: "Enter".into(),
        expected_world_state_fingerprint: world_repo
            .get_or_create(user_id, novel_id)
            .await
            .unwrap()
            .fingerprint(),
        transition: transition(1, "你在进入世界前作出了最后选择。"),
        rewritten_chapter_content: "你在进入世界前作出了最后选择。".into(),
    };

    let (choice_result, world_result) = tokio::join!(
        choice_repo.commit_choice(&draft),
        world_repo.start_open_world(user_id, novel_id, &context, None)
    );
    let started = world_result.unwrap();
    assert!(started.open_world().unwrap().is_some());
    let persisted_choice_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM user_choices WHERE user_id = $1 AND node_id = $2")
            .bind(user_id)
            .bind(node.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let persisted_chapter_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM player_chapters \
         WHERE user_id = $1 AND novel_id = $2 AND chapter_number = 1",
    )
    .bind(user_id)
    .bind(novel_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    match choice_result {
        Ok(_) => {
            assert_eq!(persisted_choice_count, 1);
            assert_eq!(persisted_chapter_count, 1);
        }
        Err(error) => {
            assert!(matches!(
                error.downcast_ref::<WorldStateError>(),
                Some(WorldStateError::TimelineConflict(_))
            ));
            assert_eq!(persisted_choice_count, 0);
            assert_eq!(persisted_chapter_count, 0);
        }
    }

    let frozen_node = NarrativeNode::new(
        novel_id,
        2,
        "A branch submitted after entry".into(),
        vec![NarrativeChoice {
            index: 0,
            text: "Too late".into(),
            hint: "Rejected".into(),
            generated_consequence: None,
        }],
    );
    node_repo.save(&frozen_node).await.unwrap();
    let frozen_draft = ChoiceCommit {
        node_id: frozen_node.id,
        chapter_number: 2,
        choice_text: "Too late".into(),
        transition: transition(2, "这条选择不应提交。"),
        rewritten_chapter_content: "这条选择不应提交。".into(),
        ..draft
    };
    let frozen_error = choice_repo.commit_choice(&frozen_draft).await.unwrap_err();
    assert!(matches!(
        frozen_error.downcast_ref::<WorldStateError>(),
        Some(WorldStateError::TimelineConflict(_))
    ));
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM user_choices WHERE user_id = $1 AND node_id = $2",
        )
        .bind(user_id)
        .bind(frozen_node.id)
        .fetch_one(&pool)
        .await
        .unwrap(),
        0
    );

    delete_fixture_user(&pool, user_id).await;
}

#[tokio::test]
async fn legacy_orphan_choice_blocks_sealed_world_boundaries_and_exact_replay() {
    let pool = connect_test_pool(4).await;
    let user_id = Uuid::new_v4();
    let novel_id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, $3)")
        .bind(user_id)
        .bind(format!("legacy-orphan-choice-{user_id}@test.invalid"))
        .bind("not-a-real-password-hash")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO novels (id, user_id, title, total_chapters, status) \
         VALUES ($1, $2, $3, 7, 'ready')",
    )
    .bind(novel_id)
    .bind(user_id)
    .bind("Legacy orphan choice")
    .execute(&pool)
    .await
    .unwrap();

    let world_repo = PgWorldStateRepository::new(pool.clone());
    let node_repo = PgNarrativeNodeRepository::new(pool.clone());
    let choice_repo = PgUserChoiceRepository::new(pool.clone());
    let turn_repo = PgWorldTurnRepository::new(pool.clone());
    let initial = world_repo.get_or_create(user_id, novel_id).await.unwrap();
    let node = NarrativeNode::new(
        novel_id,
        7,
        "A durable late choice".into(),
        vec![NarrativeChoice {
            index: 0,
            text: "Take the hidden road".into(),
            hint: "Commit the branch".into(),
            generated_consequence: None,
        }],
    );
    node_repo.save(&node).await.unwrap();
    let draft = ChoiceCommit {
        user_id,
        novel_id,
        node_id: node.id,
        chapter_number: 7,
        choice_index: 0,
        choice_text: "Take the hidden road".into(),
        expected_world_state_fingerprint: initial.fingerprint(),
        transition: transition(7, "你选择了隐藏道路。"),
        rewritten_chapter_content: "你选择了隐藏道路。".into(),
    };
    choice_repo.commit_choice(&draft).await.unwrap();

    // Supported legacy shape: the durable choice survived, but its JSONB
    // projection did not. No authority boundary may seal or mutate this state.
    sqlx::query(
        "UPDATE world_states SET state = jsonb_set(state, '{choices}', '[]'::jsonb) \
         WHERE user_id = $1 AND novel_id = $2",
    )
    .bind(user_id)
    .bind(novel_id)
    .execute(&pool)
    .await
    .unwrap();
    let corrupted_before: serde_json::Value =
        sqlx::query_scalar("SELECT state FROM world_states WHERE user_id = $1 AND novel_id = $2")
            .bind(user_id)
            .bind(novel_id)
            .fetch_one(&pool)
            .await
            .unwrap();

    let player = PlayerEntity::new(
        user_id,
        novel_id,
        1,
        "云舟".into(),
        "来自边城的地图学徒。".into(),
        vec!["辨认古地图".into()],
        Some("north-tower".into()),
        vec![],
    )
    .unwrap();
    let player_error = world_repo.create_player_entity(&player).await.unwrap_err();
    assert!(matches!(
        player_error.downcast_ref::<WorldStateError>(),
        Some(WorldStateError::TimelineConflict(message))
            if message.contains("durable branch choices")
    ));

    let context = WorldEntryContext {
        series_setting: None,
        model_version: 1,
        checkpoint_chapter: 1,
        unlocked_through_chapter: 1,
        characters: vec![],
        locations: vec![WorldEntityRef {
            id: "north-tower".into(),
            name: "North Tower".into(),
        }],
        factions: vec![],
        hard_rules: vec![],
        dead_character_ids: vec![],
        threads: vec![],
        scheduled_events: vec![],
        character_goals: vec![],
    };
    let world_error = world_repo
        .start_open_world(user_id, novel_id, &context, None)
        .await
        .unwrap_err();
    assert!(matches!(
        world_error.downcast_ref::<WorldStateError>(),
        Some(WorldStateError::TimelineConflict(message))
            if message.contains("durable branch choices")
    ));

    let claim = world_turn_claim(user_id, novel_id);
    let turn_error = turn_repo.begin_turn(&claim).await.unwrap_err();
    assert!(matches!(
        turn_error.downcast_ref::<WorldStateError>(),
        Some(WorldStateError::TimelineConflict(message))
            if message.contains("durable branch choices")
    ));
    let replay_error = choice_repo.commit_choice(&draft).await.unwrap_err();
    assert!(matches!(
        replay_error.downcast_ref::<WorldStateError>(),
        Some(WorldStateError::TimelineConflict(message))
            if message.contains("durable branch choices")
    ));

    let corrupted_after: serde_json::Value =
        sqlx::query_scalar("SELECT state FROM world_states WHERE user_id = $1 AND novel_id = $2")
            .bind(user_id)
            .bind(novel_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(corrupted_after, corrupted_before);
    assert!(corrupted_after["choices"].as_array().unwrap().is_empty());
    assert!(corrupted_after.get("player_entity").is_none());
    assert!(corrupted_after.get("open_world").is_none());
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM user_choices WHERE user_id = $1 AND node_id = $2",
        )
        .bind(user_id)
        .bind(node.id)
        .fetch_one(&pool)
        .await
        .unwrap(),
        1
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM world_turns WHERE user_id = $1 AND novel_id = $2",
        )
        .bind(user_id)
        .bind(novel_id)
        .fetch_one(&pool)
        .await
        .unwrap(),
        0
    );

    let keyed_choice = serde_json::json!({
        "node_id": node.id,
        "chapter": 7,
        "choice_index": 0,
        "choice": "Take the hidden road",
        "consequence": draft.transition.rendered_narrative,
        "canon_model_version": draft.transition.canon_model_version,
        "canonical_checkpoint_chapter": draft.transition.canonical_checkpoint_chapter,
    });
    for malformed_choices in [
        serde_json::json!([{
            "chapter": 7,
            "choice": "Take the hidden road",
        }]),
        serde_json::json!(["not-an-object"]),
        serde_json::json!([keyed_choice.clone(), keyed_choice.clone()]),
    ] {
        sqlx::query(
            "UPDATE world_states SET state = jsonb_set(state, '{choices}', $3) \
             WHERE user_id = $1 AND novel_id = $2",
        )
        .bind(user_id)
        .bind(novel_id)
        .bind(malformed_choices)
        .execute(&pool)
        .await
        .unwrap();
        let state_before: serde_json::Value = sqlx::query_scalar(
            "SELECT state FROM world_states WHERE user_id = $1 AND novel_id = $2",
        )
        .bind(user_id)
        .bind(novel_id)
        .fetch_one(&pool)
        .await
        .unwrap();

        assert!(matches!(
            world_repo
                .create_player_entity(&player)
                .await
                .unwrap_err()
                .downcast_ref::<WorldStateError>(),
            Some(WorldStateError::TimelineConflict(_))
        ));
        assert!(matches!(
            world_repo
                .start_open_world(user_id, novel_id, &context, None)
                .await
                .unwrap_err()
                .downcast_ref::<WorldStateError>(),
            Some(WorldStateError::TimelineConflict(_))
        ));
        assert!(matches!(
            turn_repo
                .begin_turn(&claim)
                .await
                .unwrap_err()
                .downcast_ref::<WorldStateError>(),
            Some(WorldStateError::TimelineConflict(_))
        ));

        let state_after: serde_json::Value = sqlx::query_scalar(
            "SELECT state FROM world_states WHERE user_id = $1 AND novel_id = $2",
        )
        .bind(user_id)
        .bind(novel_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(state_after, state_before);
        assert!(state_after.get("player_entity").is_none());
        assert!(state_after.get("open_world").is_none());
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM world_turns WHERE user_id = $1 AND novel_id = $2",
            )
            .bind(user_id)
            .bind(novel_id)
            .fetch_one(&pool)
            .await
            .unwrap(),
            0
        );
    }

    delete_fixture_user(&pool, user_id).await;
}

#[tokio::test]
async fn world_turn_complete_rechecks_durable_choice_projection() {
    let pool = connect_test_pool(4).await;
    let (user_id, novel_id, context) = seed_world_turn(&pool).await;
    let turn_repo = PgWorldTurnRepository::new(pool.clone());
    let claim = world_turn_claim(user_id, novel_id);
    let attempt = world_turn_acquire(&turn_repo, &claim).await;
    let state_before: serde_json::Value =
        sqlx::query_scalar("SELECT state FROM world_states WHERE user_id = $1 AND novel_id = $2")
            .bind(user_id)
            .bind(novel_id)
            .fetch_one(&pool)
            .await
            .unwrap();

    let node = NarrativeNode::new(
        novel_id,
        7,
        "A choice lost from the projection".into(),
        vec![NarrativeChoice {
            index: 0,
            text: "Late branch".into(),
            hint: "Must not cross the turn commit".into(),
            generated_consequence: None,
        }],
    );
    PgNarrativeNodeRepository::new(pool.clone())
        .save(&node)
        .await
        .unwrap();
    let choice_transition = transition(7, "这条旧选择没有 JSONB 投影。");
    sqlx::query(
        "INSERT INTO user_choices (\
             user_id, novel_id, node_id, chapter_number, choice_index, \
             choice_text, consequence, transition\
         ) VALUES ($1, $2, $3, 7, 0, $4, $5, $6)",
    )
    .bind(user_id)
    .bind(novel_id)
    .bind(node.id)
    .bind("Late branch")
    .bind(&choice_transition.rendered_narrative)
    .bind(serde_json::to_value(&choice_transition).unwrap())
    .execute(&pool)
    .await
    .unwrap();

    let error = turn_repo
        .complete_turn(&claim, attempt, &world_turn_transition(), &context)
        .await
        .unwrap_err();
    assert!(matches!(
        error.downcast_ref::<WorldStateError>(),
        Some(WorldStateError::TimelineConflict(message))
            if message.contains("durable branch choices")
    ));
    let state_after: serde_json::Value =
        sqlx::query_scalar("SELECT state FROM world_states WHERE user_id = $1 AND novel_id = $2")
            .bind(user_id)
            .bind(novel_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(state_after, state_before);
    let turn_status: (String, i64) =
        sqlx::query_as("SELECT status, attempt FROM world_turns WHERE id = $1")
            .bind(claim.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(turn_status, ("in_progress".into(), attempt));
    assert!(turn_repo
        .fail_turn(claim.id, attempt, "commit_error")
        .await
        .unwrap());
    assert_eq!(
        sqlx::query_as::<_, (String, Option<String>)>(
            "SELECT status, failure_code FROM world_turns WHERE id = $1",
        )
        .bind(claim.id)
        .fetch_one(&pool)
        .await
        .unwrap(),
        ("failed".into(), Some("commit_error".into()))
    );

    delete_fixture_user(&pool, user_id).await;
}

async fn seed_ready_novel(pool: &PgPool, email_prefix: &str, title: &str) -> (Uuid, Uuid) {
    let user_id = Uuid::new_v4();
    let novel_id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, $3)")
        .bind(user_id)
        .bind(format!("{email_prefix}-{user_id}@test.invalid"))
        .bind("not-a-real-password-hash")
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO novels (id, user_id, title, total_chapters, status) \
         VALUES ($1, $2, $3, 1, 'ready')",
    )
    .bind(novel_id)
    .bind(user_id)
    .bind(title)
    .execute(pool)
    .await
    .unwrap();
    (user_id, novel_id)
}

async fn seed_character(pool: &PgPool, novel_id: Uuid) -> Uuid {
    let character_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO characters (id, novel_id, name, first_appearance_chapter) \
         VALUES ($1, $2, 'Revision Witness', 1)",
    )
    .bind(character_id)
    .bind(novel_id)
    .execute(pool)
    .await
    .unwrap();
    character_id
}

#[tokio::test]
async fn postgres_memory_layer_pages_partition_the_visible_order() {
    let pool = connect_test_pool(2).await;
    let (reader, book) = seed_ready_novel(&pool, "memory-pages", "Memory pages").await;
    let (other_reader, other_book) =
        seed_ready_novel(&pool, "memory-pages-hidden", "Hidden memories").await;
    let target = seed_character(&pool, book).await;
    let other_target = seed_character(&pool, book).await;
    let repo = Arc::new(PgMemoryRepository::new(pool.clone()));
    let id = |index| Uuid::from_u128((target.as_u128() & !0xff) | index);
    let summary = |index| format!("Summary {index}");
    let timestamp =
        |seconds: i64| chrono::DateTime::from_timestamp(1_700_000_000 + seconds, 0).unwrap();
    for index in 0..=23 {
        let (importance, seconds) = match index {
            0 => (8, 2),
            22 => (9, 0),
            23 => (7, 3),
            _ => (8, 1),
        };
        let mut row = Memory::new_permanent(target, reader, book, summary(index), importance, 1);
        row.layer = MemoryLayer::Mid;
        row.id = id(index);
        row.created_at = timestamp(seconds);
        row.persona_source_chapter_high_water = Some(1);
        repo.save(&row).await.unwrap();
    }

    for (reader, book, target, layer, chapter, source) in [
        (other_reader, book, target, "mid", Some(1), Some(1)),
        (reader, other_book, target, "mid", Some(1), Some(1)),
        (reader, book, other_target, "mid", Some(1), Some(1)),
        (reader, book, target, "long", Some(1), Some(1)),
        (reader, book, target, "mid", Some(2), Some(1)),
        (reader, book, target, "mid", None, None),
        (reader, book, target, "mid", Some(1), None),
    ] {
        sqlx::query(
            "INSERT INTO character_memories
                 (user_id, novel_id, character_id, layer, chapter_number,
                  persona_source_chapter_high_water, importance, content)
             VALUES ($1, $2, $3, $4::memory_layer, $5, $6, 10, 'Hidden memory')",
        )
        .bind(reader)
        .bind(book)
        .bind(target)
        .bind(layer)
        .bind(chapter)
        .bind(source)
        .execute(&pool)
        .await
        .unwrap();
    }

    let expected: Vec<_> = [22, 0]
        .into_iter()
        .chain((1..=21).rev())
        .chain([23])
        .map(|index| (id(index), summary(index)))
        .collect();
    let page = async |limit, offset| {
        repo.find_by_layer(target, reader, book, MemoryLayer::Mid, 1, limit, offset)
            .await
            .unwrap()
            .into_iter()
            .map(|row| (row.id, row.content))
            .collect::<Vec<_>>()
    };
    let top_five = page(5, 0).await;
    for size in [1, 2, 3, 5, 7, 24, 30] {
        let mut rows = Vec::new();
        for offset in (0..expected.len()).step_by(size) {
            rows.extend(page(size as i64, offset as i64).await);
        }
        assert_eq!(rows, expected, "page size {size}");
        assert!(page(size as i64, expected.len() as i64).await.is_empty());
    }
    assert_eq!(top_five, expected[..5]);
    assert_eq!(page(5, 0).await, top_five);

    let manager = MemoryManager {
        memory_repo: repo,
        chat_repo: Arc::new(PgChatRepository::new(pool.clone())),
        cache: Arc::new(NoopMessageCache),
        llm: Arc::new(UnusedChatSummarizer),
        embedding: Arc::new(NoopEmbeddingGenerator),
    };
    let (context, selection) = manager
        .build_context_with_semantic(target, reader, book, None, 1, "System", "Question")
        .await
        .unwrap();
    let block = context
        .iter()
        .find(|(role, content)| role == "system" && content.starts_with("## 之前对话的摘要"))
        .unwrap();
    let selected: Vec<String> = serde_json::from_str(block.1.lines().last().unwrap()).unwrap();
    assert_eq!(selection.mid, 5);
    assert_eq!(
        selected,
        top_five
            .into_iter()
            .map(|(_, text)| text)
            .collect::<Vec<_>>()
    );

    sqlx::query("DELETE FROM users WHERE id IN ($1, $2)")
        .bind(reader)
        .bind(other_reader)
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn postgres_chat_and_memory_provenance_is_noninterfering() {
    let pool = connect_test_pool(2).await;
    let (reader, book) = seed_ready_novel(&pool, "provenance-reader", "Shared book").await;
    let (other_reader, other_book) =
        seed_ready_novel(&pool, "provenance-other-reader", "Other book").await;
    let novels = NovelPgRepository::new(pool.clone());
    for user in [reader, other_reader] {
        assert!(novels
            .attach_to_user(user, book, DeviationMode::Canon)
            .await
            .unwrap());
    }
    let target = seed_character(&pool, book).await;
    let other_target = seed_character(&pool, book).await;
    let identity_a = seed_character(&pool, book).await;
    let identity_b = seed_character(&pool, book).await;
    let chat = PgChatRepository::new(pool.clone());
    let memory = PgMemoryRepository::new(pool.clone());

    let check_chat = async || {
        for (identity, marker) in [
            (None, "self-visible"),
            (Some(identity_a), "identity-visible"),
        ] {
            let recent = chat
                .find_recent(target, reader, book, identity, 1, 2)
                .await
                .unwrap();
            assert_eq!(
                recent
                    .iter()
                    .map(|message| message.content.as_str())
                    .collect::<Vec<_>>(),
                [marker, "visible reply"],
                "recent history for {identity:?}"
            );
            let history = chat
                .find_by_character_user(target, reader, book, identity, 1, 2, 0, true)
                .await
                .unwrap();
            assert_eq!(
                history
                    .iter()
                    .map(|message| message.content.as_str())
                    .collect::<Vec<_>>(),
                ["visible reply", marker],
                "paged history for {identity:?}"
            );
            assert_eq!(
                chat.count(target, reader, book, identity, 1).await.unwrap(),
                2
            );
        }
    };

    for (index, (user_id, novel_id, character_id, identity, chapter, source, marker)) in [
        (reader, book, target, None, 1, 1, "self-visible"),
        (
            reader,
            book,
            target,
            Some(identity_a),
            1,
            1,
            "identity-visible",
        ),
        (other_reader, book, target, None, 1, 1, "foreign-reader"),
        // Keep the target fixed across book IDs so the novel predicate has independent coverage.
        (reader, other_book, target, None, 1, 1, "foreign-book"),
        (reader, book, other_target, None, 1, 1, "foreign-target"),
        (
            reader,
            book,
            target,
            Some(identity_b),
            1,
            1,
            "other-identity",
        ),
        (reader, book, target, None, 2, 1, "future-chapter"),
        (reader, book, target, None, 2, 2, "future-source"),
    ]
    .into_iter()
    .enumerate()
    {
        if index == 2 {
            check_chat().await;
        }
        let request_fingerprint = sqlx::query_scalar("SELECT sha256(convert_to($1, 'UTF8'))")
            .bind(marker)
            .fetch_one(&pool)
            .await
            .unwrap();
        let claim = ChatTurnClaim {
            id: Uuid::new_v4(),
            user_id,
            character_id,
            novel_id,
            request_fingerprint,
            chapter_context: chapter,
            persona_source_chapter_high_water: Some(source),
            reader_identity: Some("Same display name".into()),
            reader_identity_type: if identity.is_some() {
                "character"
            } else {
                "self"
            }
            .into(),
            reader_character_id: identity,
            deviation_mode: "canon".into(),
            world_revision: [1; 32],
        };
        let BeginChatTurn::Acquired { attempt, .. } = chat.begin_turn(&claim).await.unwrap() else {
            panic!("expected claim for {marker}");
        };
        let messages = [("user", marker), ("character", "visible reply")].map(|(role, content)| {
            let mut message = ChatMessage::new(
                user_id,
                character_id,
                novel_id,
                role.into(),
                content.into(),
                claim.reader_identity.clone(),
                Some(chapter),
            )
            .with_turn_id(claim.id);
            message.created_at =
                chrono::DateTime::from_timestamp(1_700_000_000 + index as i64, 0).unwrap();
            message
        });
        chat.complete_turn(&claim, attempt, &messages[0], &messages[1])
            .await
            .unwrap();
    }

    // Historical rows can lack a source marker or carry messages without a completed claim.
    for (status, source, marker) in [
        ("completed", None::<i32>, "legacy-unproven-turn"),
        ("failed", Some(1), "failed-turn"),
    ] {
        let turn = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO chat_turns
                 (id, user_id, novel_id, character_id, request_fingerprint, chapter_context,
                  persona_source_chapter_high_water, reader_identity_type, deviation_mode,
                  status, completed_at, failure_code)
             VALUES ($1, $2, $3, $4, sha256(convert_to($5, 'UTF8')), 1, $6, 'self', 'canon', $7,
                     CASE WHEN $7 = 'completed' THEN NOW() END,
                     CASE WHEN $7 = 'failed' THEN 'synthetic_failure' END)",
        )
        .bind(turn)
        .bind(reader)
        .bind(book)
        .bind(target)
        .bind(marker)
        .bind(source)
        .bind(status)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO chat_messages
                 (turn_id, user_id, novel_id, character_id, role, content, chapter_context)
             VALUES ($1, $2, $3, $4, 'user', $5, 1)",
        )
        .bind(turn)
        .bind(reader)
        .bind(book)
        .bind(target)
        .bind(marker)
        .execute(&pool)
        .await
        .unwrap();
    }
    check_chat().await;

    let mut query_vector = vec![0.0; 1536];
    query_vector[0] = 1.0;
    let check_memory = async || {
        let direct = memory
            .find_by_layer(target, reader, book, MemoryLayer::Long, 1, 2, 0)
            .await
            .unwrap();
        assert_eq!(
            direct
                .iter()
                .map(|row| row.content.as_str())
                .collect::<Vec<_>>(),
            ["visible-important", "visible-similar"]
        );
        let semantic = memory
            .search_similar(target, reader, book, &query_vector, 1, 2)
            .await
            .unwrap();
        assert_eq!(
            semantic
                .iter()
                .map(|row| row.content.as_str())
                .collect::<Vec<_>>(),
            ["visible-similar", "visible-important"]
        );
    };

    let future_id = Uuid::new_v4();
    for (index, (user, novel, character, chapter, importance, angle, marker)) in [
        (reader, book, target, 1, 8, 2.0, "visible-important"),
        (reader, book, target, 1, 6, 1.0, "visible-similar"),
        (
            other_reader,
            book,
            target,
            1,
            10,
            0.0,
            "foreign-reader-memory",
        ),
        (
            reader,
            other_book,
            target,
            1,
            10,
            0.0,
            "foreign-book-memory",
        ),
        (
            reader,
            book,
            other_target,
            1,
            10,
            0.0,
            "foreign-target-memory",
        ),
        (reader, book, target, 2, 10, 0.0, "future-memory"),
    ]
    .into_iter()
    .enumerate()
    {
        if index == 2 {
            check_memory().await;
        }
        let mut row =
            Memory::new_permanent(character, user, novel, marker.into(), importance, chapter);
        if chapter == 2 {
            row.id = future_id;
        }
        row.layer = MemoryLayer::Long;
        row.persona_source_chapter_high_water = Some(chapter);
        let mut embedding = query_vector.clone();
        embedding[1] = angle;
        row.embedding = Some(embedding);
        memory.save(&row).await.unwrap();
    }
    let inserted = sqlx::query(
        "INSERT INTO character_memories
             (character_id, user_id, novel_id, layer, content, importance, chapter_number, embedding)
         SELECT character_id, user_id, novel_id, 'long', 'legacy-unproven-memory', 10, 1, embedding
         FROM character_memories WHERE id = $1",
    )
    .bind(future_id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(inserted.rows_affected(), 1);
    check_memory().await;
}

#[tokio::test]
async fn player_creation_replay_preserves_evolved_attributes() {
    let pool = connect_test_pool(4).await;
    let (user_id, novel_id) = seed_ready_novel(&pool, "evolved-player", "Evolved player").await;
    let repo = PgWorldStateRepository::new(pool.clone());
    repo.get_or_create(user_id, novel_id).await.unwrap();
    let rules = serde_json::from_value(serde_json::json!({
        "mode": "advanced",
        "canon_model_version": 1,
        "template_schema_version": 1,
        "template_prompt_version": "novel-game-rules-v1",
        "attributes": {"vigor": 12, "insight": 10, "influence": 8}
    }))
    .unwrap();
    let original = PlayerEntity::new_with_rules(
        user_id,
        novel_id,
        1,
        "云舟".into(),
        "地图学徒".into(),
        vec!["识图".into()],
        None,
        vec![],
        rules,
    )
    .unwrap();
    repo.create_player_entity(&original).await.unwrap();
    let mut state = repo.get_or_create(user_id, novel_id).await.unwrap();
    let mut evolved = original.clone();
    evolved.rules.attributes.insert("insight".into(), 12);
    state.state["player_entity"] = serde_json::to_value(&evolved).unwrap();
    repo.update(&state).await.unwrap();
    let before = repo.get_or_create(user_id, novel_id).await.unwrap();

    assert_eq!(repo.create_player_entity(&original).await.unwrap(), evolved);
    // The handler's replay path passes the already persisted player to the repository.
    assert_eq!(repo.create_player_entity(&evolved).await.unwrap(), evolved);
    let mut different_initial = evolved.clone();
    different_initial
        .initial_rule_attributes
        .as_mut()
        .unwrap()
        .insert("insight".into(), 11);
    assert!(matches!(
        repo.create_player_entity(&different_initial)
            .await
            .unwrap_err()
            .downcast_ref::<WorldStateError>(),
        Some(WorldStateError::TimelineConflict(_))
    ));
    let after = repo.get_or_create(user_id, novel_id).await.unwrap();
    assert_eq!(after.state, before.state);
    assert_eq!(after.updated_at, before.updated_at);
    delete_fixture_user(&pool, user_id).await;
}

/// Holds the `world_states` row lock on a connection outside the repository pool.
async fn hold_world_state_row_lock(user_id: Uuid, novel_id: Uuid) -> PgConnection {
    let mut holder = PgConnection::connect(&db_url()).await.unwrap();
    sqlx::query("BEGIN").execute(&mut holder).await.unwrap();
    sqlx::query("SELECT 1 FROM world_states WHERE user_id = $1 AND novel_id = $2 FOR UPDATE")
        .bind(user_id)
        .bind(novel_id)
        .execute(&mut holder)
        .await
        .unwrap();
    holder
}

async fn world_state_row(pool: &PgPool, user_id: Uuid, novel_id: Uuid) -> WorldState {
    PgWorldStateRepository::new(pool.clone())
        .get_or_create(user_id, novel_id)
        .await
        .unwrap()
}

async fn world_writer_settings(pool: &PgPool) -> (i32, String, String) {
    sqlx::query_as(
        "SELECT pg_backend_pid(), current_setting('lock_timeout'), current_setting('statement_timeout')",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn assert_bounded_lock_failure<T: std::fmt::Debug>(
    pool: &PgPool,
    user_id: Uuid,
    novel_id: Uuid,
    (lock_timeout, statement_timeout): (&str, &str),
    call: impl std::future::Future<Output = anyhow::Result<T>>,
) -> (i32, String, String) {
    let before = world_state_row(pool, user_id, novel_id).await;
    sqlx::query(
        "SELECT set_config('lock_timeout', $1, false), set_config('statement_timeout', $2, false)",
    )
    .bind(lock_timeout)
    .bind(statement_timeout)
    .execute(pool)
    .await
    .unwrap();
    let session = world_writer_settings(pool).await;
    assert_eq!(
        (session.1.as_str(), session.2.as_str()),
        (lock_timeout, statement_timeout)
    );
    let mut holder = hold_world_state_row_lock(user_id, novel_id).await;
    let error = tokio::time::timeout(std::time::Duration::from_secs(10), call)
        .await
        .expect("the row-lock wait must be bounded")
        .unwrap_err();
    let code = error
        .downcast_ref::<sqlx::Error>()
        .and_then(sqlx::Error::as_database_error)
        .and_then(|database| database.code().map(|code| code.into_owned()));
    assert_eq!(code.as_deref(), Some("55P03"), "{error:#}");
    assert_eq!(world_writer_settings(pool).await, session);
    sqlx::query("ROLLBACK").execute(&mut holder).await.unwrap();

    let after = world_state_row(pool, user_id, novel_id).await;
    assert_eq!(after.state, before.state);
    assert_eq!(after.updated_at, before.updated_at);
    session
}

fn lock_bound_player(user_id: Uuid, novel_id: Uuid) -> PlayerEntity {
    PlayerEntity::new(
        user_id,
        novel_id,
        1,
        "云舟".into(),
        "来自边城的地图学徒。".into(),
        vec!["辨认古地图".into()],
        Some("north-tower".into()),
        vec![],
    )
    .unwrap()
}

#[tokio::test]
async fn player_creation_row_lock_wait_is_bounded_and_writes_nothing() {
    let pool = connect_test_pool(1).await;
    let repo = PgWorldStateRepository::new(pool.clone());
    for inherited in [("0", "0"), ("1s", "8s")] {
        let (user_id, novel_id) = seed_ready_novel(&pool, "player-lock", "Player lock bound").await;
        let player = lock_bound_player(user_id, novel_id);
        let session = assert_bounded_lock_failure(
            &pool,
            user_id,
            novel_id,
            inherited,
            repo.create_player_entity(&player),
        )
        .await;
        assert_eq!(repo.create_player_entity(&player).await.unwrap(), player);
        assert_eq!(world_writer_settings(&pool).await, session);
        assert!(world_state_row(&pool, user_id, novel_id)
            .await
            .player_entity()
            .unwrap()
            .is_some());
        sqlx::query("DELETE FROM novels WHERE id = $1")
            .bind(novel_id)
            .execute(&pool)
            .await
            .unwrap();
        delete_fixture_user(&pool, user_id).await;
    }
}

#[tokio::test]
async fn world_entry_row_lock_wait_is_bounded_and_writes_nothing() {
    let pool = connect_test_pool(1).await;
    let repo = PgWorldStateRepository::new(pool.clone());
    let context = WorldEntryContext {
        series_setting: None,
        model_version: 1,
        checkpoint_chapter: 1,
        unlocked_through_chapter: 1,
        characters: vec![],
        locations: vec![WorldEntityRef {
            id: "north-tower".into(),
            name: "North Tower".into(),
        }],
        factions: vec![],
        hard_rules: vec![],
        dead_character_ids: vec![],
        threads: vec![],
        scheduled_events: vec![],
        character_goals: vec![],
    };
    for inherited in [("0", "0"), ("1s", "8s")] {
        let (user_id, novel_id) = seed_ready_novel(&pool, "world-lock", "World lock bound").await;
        repo.get_or_create(user_id, novel_id).await.unwrap();
        repo.create_player_entity(&lock_bound_player(user_id, novel_id))
            .await
            .unwrap();
        assert!(world_state_row(&pool, user_id, novel_id)
            .await
            .open_world()
            .unwrap()
            .is_none());
        let session = assert_bounded_lock_failure(
            &pool,
            user_id,
            novel_id,
            inherited,
            repo.start_open_world(user_id, novel_id, &context, None),
        )
        .await;
        let started = repo
            .start_open_world(user_id, novel_id, &context, None)
            .await
            .unwrap();
        assert!(started.open_world().unwrap().is_some());
        assert_eq!(world_writer_settings(&pool).await, session);
        sqlx::query("DELETE FROM novels WHERE id = $1")
            .bind(novel_id)
            .execute(&pool)
            .await
            .unwrap();
        delete_fixture_user(&pool, user_id).await;
    }
}

async fn seed_world_turn(pool: &PgPool) -> (Uuid, Uuid, WorldEntryContext) {
    let (user_id, novel_id) = seed_ready_novel(pool, "world-turn", "World turn contract").await;
    let context = world_turn_entry_context();
    start_world_turn_reader(
        &PgWorldStateRepository::new(pool.clone()),
        user_id,
        novel_id,
        &context,
        None,
    )
    .await;
    (user_id, novel_id, context)
}

fn world_turn_entry_context() -> WorldEntryContext {
    WorldEntryContext {
        series_setting: None,
        model_version: 1,
        checkpoint_chapter: 1,
        unlocked_through_chapter: 2,
        characters: vec![],
        locations: vec![
            WorldEntityRef {
                id: "north-tower".into(),
                name: "North Tower".into(),
            },
            WorldEntityRef {
                id: "harbor".into(),
                name: "Harbor".into(),
            },
        ],
        factions: vec![],
        hard_rules: vec![],
        dead_character_ids: vec![],
        threads: vec![],
        scheduled_events: vec![ScheduledCanonEvent {
            id: "siege-event".into(),
            sequence: 1,
            summary: "围城开始".into(),
            character_ids: vec![],
            location_ids: vec!["north-tower".into()],
            faction_ids: vec![],
            death_character_ids: vec![],
            source_chapters: vec![2],
        }],
        character_goals: vec![],
    }
}

async fn start_world_turn_reader(
    world_state_repo: &PgWorldStateRepository,
    user_id: Uuid,
    novel_id: Uuid,
    context: &WorldEntryContext,
    template: Option<&NarrativeGameRuleTemplate>,
) -> WorldState {
    world_state_repo
        .get_or_create(user_id, novel_id)
        .await
        .unwrap();
    let rules = template.map_or_else(PlayerRuleProfile::narrative, |template| {
        let profile = PlayerRuleProfile {
            mode: ResolutionMode::Advanced,
            canon_model_version: Some(template.canon_model_version),
            template_schema_version: Some(template.schema_version),
            template_prompt_version: Some(template.prompt_version.clone()),
            attributes: template
                .attributes
                .iter()
                .map(|attribute| (attribute.key.clone(), attribute.default_score))
                .collect(),
            series_binding: None,
        };
        profile
            .validate_initial_allocation_against(template)
            .unwrap();
        profile
    });
    let player = PlayerEntity::new_with_rules(
        user_id,
        novel_id,
        1,
        "云舟".into(),
        "来自边城的地图学徒。".into(),
        vec!["辨认古地图".into()],
        Some("north-tower".into()),
        vec!["旧地图".into()],
        rules,
    )
    .unwrap();
    world_state_repo
        .create_player_entity(&player)
        .await
        .unwrap();
    world_state_repo
        .start_open_world(user_id, novel_id, context, template)
        .await
        .unwrap()
}

const PENDING_PROJECTION_SCAN_TEST_LOCK: i64 = 0x4E57_5052_4F4A;

async fn pending_projection_scan_guard(pool: &PgPool) -> sqlx::Transaction<'_, sqlx::Postgres> {
    let mut guard = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(PENDING_PROJECTION_SCAN_TEST_LOCK)
        .execute(&mut *guard)
        .await
        .unwrap();
    guard
}

fn world_turn_transition() -> WorldTurnTransition {
    WorldTurnTransition {
        schema_version: WORLD_TURN_SCHEMA_VERSION,
        prompt_version: WORLD_TURN_PROMPT_VERSION.into(),
        canon_model_version: 1,
        canonical_checkpoint_chapter: 1,
        rendered_narrative: "你在北塔找到一条隐秘道路。".into(),
        events: vec![TransitionEvent {
            summary: "玩家找到隐秘道路".into(),
            actor_character_ids: vec![],
            location_id: Some("north-tower".into()),
        }],
        relationship_changes: vec![],
        location_changes: vec![],
        thread_changes: vec![],
        player_location_id: Some("north-tower".into()),
        inventory_additions: vec![],
        inventory_removals: vec![],
        knowledge_discoveries: vec![],
        faction_changes: vec![],
        attribute_changes: vec![],
        canonical_event_change: None,
    }
}

fn world_turn_action() -> WorldAction {
    WorldAction {
        kind: WorldActionKind::Travel,
        target_id: Some("north-tower".into()),
        intent: "前往北塔".into(),
    }
}

fn world_turn_claim(user_id: Uuid, novel_id: Uuid) -> WorldTurnClaim {
    world_turn_claim_at(user_id, novel_id, 0)
}

fn world_turn_claim_at(user_id: Uuid, novel_id: Uuid, expected_turn_number: i64) -> WorldTurnClaim {
    WorldTurnClaim {
        expected_source_chapter: None,
        id: Uuid::new_v4(),
        user_id,
        novel_id,
        request_fingerprint: vec![7; 32],
        action: world_turn_action(),
        expected_turn_number,
        resolution: None,
    }
}

fn world_turn_action_to(location_id: &str, intent: &str) -> WorldAction {
    WorldAction {
        kind: WorldActionKind::Travel,
        target_id: Some(location_id.into()),
        intent: intent.into(),
    }
}

async fn world_turn_acquire(repo: &PgWorldTurnRepository, claim: &WorldTurnClaim) -> i64 {
    match repo.begin_turn(claim).await.unwrap() {
        BeginWorldTurn::Acquired { attempt, .. } => attempt,
        result => panic!("unexpected reservation: {result:?}"),
    }
}

#[tokio::test]
async fn chat_branch_commit_during_provider_generation_is_revision_fenced() {
    let pool = connect_test_pool(8).await;
    let (user_id, novel_id) =
        seed_ready_novel(&pool, "branch-chat-race", "Branch chat revision race").await;
    let character_id = seed_character(&pool, novel_id).await;
    let (turn_id, revision_before, llm, chat) = begin_blocked_chat(
        &pool,
        user_id,
        novel_id,
        character_id,
        "Tell me what happens next",
    )
    .await;

    let node = NarrativeNode::new(
        novel_id,
        1,
        "A branch chosen while the provider is running".into(),
        vec![NarrativeChoice {
            index: 0,
            text: "Take the hidden road".into(),
            hint: "Commit the branch".into(),
            generated_consequence: None,
        }],
    );
    PgNarrativeNodeRepository::new(pool.clone())
        .save(&node)
        .await
        .unwrap();
    PgUserChoiceRepository::new(pool.clone())
        .commit_choice(&ChoiceCommit {
            user_id,
            novel_id,
            node_id: node.id,
            chapter_number: 1,
            choice_index: 0,
            choice_text: "Take the hidden road".into(),
            expected_world_state_fingerprint: revision_before,
            transition: transition(1, "你在模型生成期间选择了隐藏道路。"),
            rewritten_chapter_content: "你在模型生成期间选择了隐藏道路。".into(),
        })
        .await
        .unwrap();
    assert_stale_chat(&pool, turn_id, llm.as_ref(), chat).await;

    delete_fixture_user(&pool, user_id).await;
}

#[tokio::test]
async fn chat_world_turn_commit_during_provider_generation_is_revision_fenced() {
    let pool = connect_test_pool(8).await;
    let (user_id, novel_id, context) = seed_world_turn(&pool).await;
    let character_id = seed_character(&pool, novel_id).await;
    let (chat_turn_id, _revision_before, llm, chat) = begin_blocked_chat(
        &pool,
        user_id,
        novel_id,
        character_id,
        "What changed in the world?",
    )
    .await;

    let turn_repo = PgWorldTurnRepository::new(pool.clone());
    let world_claim = world_turn_claim(user_id, novel_id);
    let attempt = world_turn_acquire(&turn_repo, &world_claim).await;
    turn_repo
        .complete_turn(&world_claim, attempt, &world_turn_transition(), &context)
        .await
        .unwrap();
    assert_stale_chat(&pool, chat_turn_id, llm.as_ref(), chat).await;

    delete_fixture_user(&pool, user_id).await;
}

#[tokio::test]
async fn world_turn_confirmation_is_scoped_read_only_and_tracks_reclaims() {
    let pool = connect_test_pool(4).await;
    let (user_id, novel_id, _) = seed_world_turn(&pool).await;
    let (other_user_id, other_novel_id, _) = seed_world_turn(&pool).await;
    let repo = PgWorldTurnRepository::new(pool.clone());
    let claim = world_turn_claim(user_id, novel_id);
    let attempt = world_turn_acquire(&repo, &claim).await;
    let snapshot = || {
        sqlx::query_scalar::<_, serde_json::Value>(
            "SELECT jsonb_build_object('turn',to_jsonb(t),'world',to_jsonb(w)) \
             FROM world_turns t JOIN world_states w \
             ON w.user_id=t.user_id AND w.novel_id=t.novel_id WHERE t.id=$1",
        )
        .bind(claim.id)
        .fetch_one(&pool)
    };
    let wrong_turn = Uuid::new_v4();
    let confirm = || async {
        let mut exact = None;
        for mask in 0..8 {
            let result = repo
                .confirm_turn(
                    [user_id, other_user_id][mask & 1],
                    [novel_id, other_novel_id][(mask >> 1) & 1],
                    [claim.id, wrong_turn][(mask >> 2) & 1],
                )
                .await
                .unwrap();
            if mask == 0 {
                exact = Some(result.expect("exact scope must see the turn"));
            } else {
                assert!(
                    result.is_none(),
                    "scope mismatch {mask:03b} returned a turn"
                );
            }
        }
        exact.unwrap()
    };
    let before = snapshot().await.unwrap();
    let confirmation = confirm().await;
    assert_eq!(confirmation.status, WorldTurnStatus::InProgress);
    assert_eq!(confirmation.memory_projection_status, None);
    assert_eq!(confirmation.source_chapter_high_water, Some(2));
    assert_eq!(snapshot().await.unwrap(), before);

    assert!(repo
        .fail_turn(claim.id, attempt, "invalid_transition")
        .await
        .unwrap());
    let failed = snapshot().await.unwrap();
    for _ in 0..2 {
        let confirmation = confirm().await;
        assert_eq!(confirmation.status, WorldTurnStatus::Failed);
        assert_eq!(confirmation.memory_projection_status, None);
        assert_eq!(
            serde_json::to_value(confirmation).unwrap(),
            serde_json::json!({ "turn_id": claim.id, "status": "failed" })
        );
    }
    assert_eq!(snapshot().await.unwrap(), failed);
    assert_eq!(world_turn_acquire(&repo, &claim).await, attempt + 1);
    let reclaimed = snapshot().await.unwrap();
    assert_eq!(confirm().await.status, WorldTurnStatus::InProgress);
    assert_eq!(snapshot().await.unwrap(), reclaimed);

    sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind(vec![user_id, other_user_id])
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn world_turn_confirmation_reads_projection_states_without_returning_content() {
    let pool = connect_test_pool(4).await;
    let scan_guard = pending_projection_scan_guard(&pool).await;
    let repo = PgWorldTurnRepository::new(pool.clone());
    for terminal in [
        MemoryProjectionStatus::Saved,
        MemoryProjectionStatus::Skipped,
    ] {
        let (user_id, novel_id, context) = seed_world_turn(&pool).await;
        let claim = world_turn_claim(user_id, novel_id);
        let attempt = world_turn_acquire(&repo, &claim).await;
        repo.complete_turn(&claim, attempt, &world_turn_transition(), &context)
            .await
            .unwrap();
        let snapshot = || {
            sqlx::query_scalar::<_, serde_json::Value>(
                "SELECT jsonb_build_object('turn',to_jsonb(t),'world',to_jsonb(w)) \
                 FROM world_turns t JOIN world_states w \
                 ON w.user_id=t.user_id AND w.novel_id=t.novel_id WHERE t.id=$1",
            )
            .bind(claim.id)
            .fetch_one(&pool)
        };
        let before = snapshot().await.unwrap();
        let pending = repo
            .confirm_turn(user_id, novel_id, claim.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(pending.status, WorldTurnStatus::Completed);
        assert_eq!(
            pending.memory_projection_status,
            Some(MemoryProjectionStatus::Pending)
        );
        assert_eq!(snapshot().await.unwrap(), before);

        assert!(repo
            .finish_memory_projection(claim.id, user_id, novel_id, terminal)
            .await
            .unwrap());
        let finished = snapshot().await.unwrap();
        let confirmation = repo
            .confirm_turn(user_id, novel_id, claim.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(confirmation.status, WorldTurnStatus::Completed);
        assert_eq!(confirmation.memory_projection_status, Some(terminal));
        assert_eq!(
            serde_json::to_value(confirmation).unwrap(),
            serde_json::json!({
                "turn_id": claim.id,
                "status": "completed",
                "memory_projection_status": terminal,
            })
        );
        assert_eq!(snapshot().await.unwrap(), finished);
        sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(user_id)
            .execute(&pool)
            .await
            .unwrap();
    }
    scan_guard.rollback().await.unwrap();
}

#[tokio::test]
async fn world_turn_concurrent_same_key_acquires_exactly_once() {
    let pool = connect_test_pool(4).await;
    let (user_id, novel_id, _context) = seed_world_turn(&pool).await;
    let repo = PgWorldTurnRepository::new(pool.clone());
    let claim = world_turn_claim(user_id, novel_id);
    // Real concurrent race on the same key: the loser's INSERT blocks on the
    // partial unique index and then observes the committed in_progress row.
    let (first, second) = tokio::join!(repo.begin_turn(&claim), repo.begin_turn(&claim));
    let results = [first.unwrap(), second.unwrap()];
    let acquired = results
        .iter()
        .filter(|result| matches!(result, BeginWorldTurn::Acquired { .. }))
        .count();
    let in_progress = results
        .iter()
        .filter(|result| matches!(result, BeginWorldTurn::InProgress { .. }))
        .count();
    assert_eq!(acquired, 1, "exactly one begin must acquire the key");
    assert_eq!(in_progress, 1, "the loser must observe InProgress");
    let status: String = sqlx::query_scalar("SELECT status FROM world_turns WHERE id = $1")
        .bind(claim.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "in_progress");
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM world_turns WHERE id = $1")
            .bind(claim.id)
            .fetch_one(&pool)
            .await
            .unwrap(),
        1,
        "a key race must never insert two rows"
    );
    delete_fixture_user(&pool, user_id).await;
}

#[tokio::test(flavor = "current_thread")]
async fn world_turn_completed_key_replays_and_cannot_commit_twice() {
    let recorder = metrics_exporter_prometheus::PrometheusBuilder::new().build_recorder();
    let metrics = recorder.handle();
    let _recorder_guard = metrics::set_default_local_recorder(&recorder);
    let acknowledged = |operation: &str| -> u64 {
        let key = format!(
            "novelworld_durable_commit_acknowledgements_total{{operation=\"{operation}\"}} "
        );
        metrics
            .render()
            .lines()
            .find_map(|line| line.strip_prefix(&key).map(|value| value.parse().unwrap()))
            .unwrap_or(0)
    };
    let pool = connect_test_pool(4).await;
    let (user_id, novel_id, context) = seed_world_turn(&pool).await;
    let repo = PgWorldTurnRepository::new(pool.clone());
    let claim = world_turn_claim(user_id, novel_id);
    let transition = world_turn_transition();
    let attempt = world_turn_acquire(&repo, &claim).await;
    let read_durable_turn = || {
        sqlx::query_as::<_, (String, i64, i64, String)>(
            "SELECT w.status, (s.state #>> '{open_world,turn_number}')::BIGINT, \
                    w.attempt, w.memory_projection_status \
             FROM world_turns w \
             JOIN world_states s ON s.user_id = w.user_id AND s.novel_id = w.novel_id \
             WHERE w.id = $1",
        )
        .bind(claim.id)
        .fetch_one(&pool)
    };
    let before_commit = acknowledged("world_turn");
    let completed = repo
        .complete_turn(&claim, attempt, &transition, &context)
        .await
        .unwrap();
    let durable = read_durable_turn().await.unwrap();
    assert_eq!(
        (durable.0.as_str(), durable.1, durable.2, durable.3.as_str()),
        ("completed", 1, 1, "pending")
    );
    assert_eq!(acknowledged("world_turn") - before_commit, 1);
    let before_replay = acknowledged("world_turn");
    // Completed-key replay returns the stored result, entity-equal.
    let replayed = match repo.begin_turn(&claim).await.unwrap() {
        BeginWorldTurn::Completed {
            result: replayed, ..
        } => *replayed,
        result => panic!("unexpected replay: {result:?}"),
    };
    assert_eq!(replayed, completed);
    assert_eq!(read_durable_turn().await.unwrap(), durable);
    for token in [attempt, attempt + 1] {
        assert!(repo
            .complete_turn(&claim, token, &transition, &context)
            .await
            .is_err());
    }
    assert_eq!(read_durable_turn().await.unwrap(), durable);
    assert_eq!(acknowledged("world_turn"), before_replay);
    let rendered = metrics.render();
    let samples = rendered
        .lines()
        .filter(|line| line.starts_with("novelworld_durable_commit_acknowledgements_total"))
        .collect::<Vec<_>>();
    assert_eq!(
        samples,
        ["novelworld_durable_commit_acknowledgements_total{operation=\"world_turn\"} 1"]
    );
    delete_fixture_user(&pool, user_id).await;
}

#[tokio::test]
async fn world_turn_pending_projection_blocks_only_new_keys_until_terminal() {
    for terminal in [
        MemoryProjectionStatus::Saved,
        MemoryProjectionStatus::Skipped,
    ] {
        let pool = connect_test_pool(4).await;
        let scan_guard = pending_projection_scan_guard(&pool).await;
        let (user_id, novel_id, context) = seed_world_turn(&pool).await;
        let repo = PgWorldTurnRepository::new(pool.clone());
        let original = world_turn_claim(user_id, novel_id);
        let attempt = world_turn_acquire(&repo, &original).await;
        assert!(
            !repo
                .rotate_pending_memory_projections(100)
                .await
                .unwrap()
                .iter()
                .any(|result| result.turn_id == original.id),
            "an in-progress turn must not be a projection candidate"
        );
        let completed = repo
            .complete_turn(&original, attempt, &world_turn_transition(), &context)
            .await
            .unwrap();
        assert!(repo
            .rotate_pending_memory_projections(100)
            .await
            .unwrap()
            .contains(&completed));
        let successor = world_turn_claim_at(user_id, novel_id, 1);
        let stale_successor = world_turn_claim_at(user_id, novel_id, 0);

        match repo.begin_turn(&original).await.unwrap() {
            BeginWorldTurn::Completed {
                result,
                memory_projection,
            } => {
                assert_eq!(*result, completed);
                assert_eq!(memory_projection, MemoryProjectionStatus::Pending);
            }
            result => panic!("pending exact replay was not prioritized: {result:?}"),
        }
        assert!(matches!(
            repo.begin_turn(&successor).await.unwrap(),
            BeginWorldTurn::InProgress {
                retry_after_seconds: 1..
            }
        ));
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM world_turns WHERE id = $1")
                .bind(successor.id)
                .fetch_one(&pool)
                .await
                .unwrap(),
            0,
            "a blocked successor must not reserve a row"
        );
        assert!(matches!(
            repo.begin_turn(&stale_successor).await.unwrap(),
            BeginWorldTurn::Stale
        ));
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM world_turns WHERE id = $1")
                .bind(stale_successor.id)
                .fetch_one(&pool)
                .await
                .unwrap(),
            0,
            "an old-view successor must not reserve a row"
        );

        assert!(repo
            .finish_memory_projection(original.id, user_id, novel_id, terminal)
            .await
            .unwrap());
        assert!(
            !repo
                .rotate_pending_memory_projections(100)
                .await
                .unwrap()
                .iter()
                .any(|result| result.turn_id == original.id),
            "a terminal projection must not be scanned again"
        );
        assert!(matches!(
            repo.begin_turn(&stale_successor).await.unwrap(),
            BeginWorldTurn::Stale
        ));
        let successor_attempt = world_turn_acquire(&repo, &successor).await;
        assert!(repo
            .fail_turn(successor.id, successor_attempt, "test_cleanup")
            .await
            .unwrap());
        assert!(
            !repo
                .rotate_pending_memory_projections(100)
                .await
                .unwrap()
                .iter()
                .any(|result| result.turn_id == successor.id),
            "a failed turn must not be a projection candidate"
        );

        sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(user_id)
            .execute(&pool)
            .await
            .unwrap();
        scan_guard.rollback().await.unwrap();
    }
}

#[tokio::test]
async fn pending_projection_scan_rotates_past_an_unresolved_batch() {
    let pool = connect_test_pool(4).await;
    let scan_guard = pending_projection_scan_guard(&pool).await;
    let repo = PgWorldTurnRepository::new(pool.clone());
    let mut turns = Vec::new();

    for ordinal in 0..3 {
        let (user_id, novel_id, context) = seed_world_turn(&pool).await;
        let claim = world_turn_claim(user_id, novel_id);
        let attempt = world_turn_acquire(&repo, &claim).await;
        repo.complete_turn(&claim, attempt, &world_turn_transition(), &context)
            .await
            .unwrap();
        let scan_position = chrono::DateTime::from_timestamp(-2_208_988_800 + ordinal, 0).unwrap();
        sqlx::query("UPDATE world_turns SET updated_at = $2 WHERE id = $1")
            .bind(claim.id)
            .bind(scan_position)
            .execute(&pool)
            .await
            .unwrap();
        turns.push((claim.id, user_id, novel_id));
    }

    let turn_ids = turns.iter().map(|turn| turn.0).collect::<Vec<_>>();
    let mut observed = Vec::new();
    for _ in 0..20 {
        let batch = repo.rotate_pending_memory_projections(2).await.unwrap();
        assert!(batch.len() <= 2);
        for result in batch {
            if turn_ids.contains(&result.turn_id) && !observed.contains(&result.turn_id) {
                observed.push(result.turn_id);
            }
        }
        if observed.len() == turn_ids.len() {
            break;
        }
    }
    assert_eq!(
        observed, turn_ids,
        "bounded rotation must preserve scan order and prevent unresolved rows from starving the tail"
    );

    for (turn_id, user_id, novel_id) in turns {
        assert!(repo
            .finish_memory_projection(turn_id, user_id, novel_id, MemoryProjectionStatus::Skipped,)
            .await
            .unwrap());
        sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(user_id)
            .execute(&pool)
            .await
            .unwrap();
    }
    scan_guard.rollback().await.unwrap();
}

#[tokio::test]
async fn malformed_pending_projection_does_not_block_a_valid_candidate() {
    let pool = connect_test_pool(4).await;
    let scan_guard = pending_projection_scan_guard(&pool).await;
    let repo = PgWorldTurnRepository::new(pool.clone());
    let mut turns = Vec::new();

    for ordinal in 0..2 {
        let (user_id, novel_id, context) = seed_world_turn(&pool).await;
        let claim = world_turn_claim(user_id, novel_id);
        let attempt = world_turn_acquire(&repo, &claim).await;
        repo.complete_turn(&claim, attempt, &world_turn_transition(), &context)
            .await
            .unwrap();
        let scan_position = chrono::DateTime::from_timestamp(-5_364_662_400 + ordinal, 0).unwrap();
        sqlx::query("UPDATE world_turns SET updated_at = $2 WHERE id = $1")
            .bind(claim.id)
            .bind(scan_position)
            .execute(&pool)
            .await
            .unwrap();
        turns.push((claim.id, user_id, novel_id));
    }
    sqlx::query("UPDATE world_turns SET result = '{}'::jsonb WHERE id = $1")
        .bind(turns[0].0)
        .execute(&pool)
        .await
        .unwrap();

    let mut valid_seen = false;
    for _ in 0..20 {
        valid_seen |= repo
            .rotate_pending_memory_projections(2)
            .await
            .unwrap()
            .iter()
            .any(|result| result.turn_id == turns[1].0);
        if valid_seen {
            break;
        }
    }
    assert!(
        valid_seen,
        "an invalid row must not poison the valid candidate"
    );
    let malformed_status: String =
        sqlx::query_scalar("SELECT memory_projection_status FROM world_turns WHERE id = $1")
            .bind(turns[0].0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(malformed_status, "pending");

    assert!(repo
        .finish_memory_projection(
            turns[1].0,
            turns[1].1,
            turns[1].2,
            MemoryProjectionStatus::Skipped,
        )
        .await
        .unwrap());
    for (_, user_id, _) in turns {
        sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(user_id)
            .execute(&pool)
            .await
            .unwrap();
    }
    scan_guard.rollback().await.unwrap();
}

#[tokio::test]
async fn world_turn_pending_projection_keeps_the_unique_slot_across_commit() {
    let pool = connect_test_pool(4).await;
    let (user_id, novel_id, _context) = seed_world_turn(&pool).await;
    let repo = Arc::new(PgWorldTurnRepository::new(pool.clone()));
    let original = world_turn_claim(user_id, novel_id);
    world_turn_acquire(repo.as_ref(), &original).await;

    // Hold the status transition open after PostgreSQL has changed the partial
    // unique-index entry but before commit. A competing INSERT must wait, then
    // still conflict with the completed+pending row after this transaction
    // commits; it must never slip into the released in-progress slot.
    let mut commit = pool.begin().await.unwrap();
    sqlx::query(
        "UPDATE world_turns \
         SET status = 'completed', lease_expires_at = NULL, \
             transition = '{}'::jsonb, result = '{}'::jsonb, \
             completed_at = NOW(), updated_at = NOW() \
         WHERE id = $1",
    )
    .bind(original.id)
    .execute(&mut *commit)
    .await
    .unwrap();

    let successor = world_turn_claim(user_id, novel_id);
    let successor_id = successor.id;
    let competing_repo = repo.clone();
    let mut competing =
        tokio::spawn(async move { competing_repo.begin_turn(&successor).await.unwrap() });
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(150), &mut competing)
            .await
            .is_err(),
        "the competing reservation must wait for the committing slot owner"
    );

    commit.commit().await.unwrap();
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(2), competing)
        .await
        .expect("competing reservation did not resume after commit")
        .unwrap();
    assert!(matches!(
        outcome,
        BeginWorldTurn::InProgress {
            retry_after_seconds: 1..
        }
    ));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM world_turns WHERE id = $1")
            .bind(successor_id)
            .fetch_one(&pool)
            .await
            .unwrap(),
        0,
        "the waiting reservation must not create a second row"
    );

    delete_fixture_user(&pool, user_id).await;
}

#[tokio::test]
async fn world_turn_persists_and_exactly_replays_the_server_action_check() {
    let pool = connect_test_pool(4).await;
    let (user_id, novel_id, context) = seed_world_turn(&pool).await;
    let repo = PgWorldTurnRepository::new(pool.clone());
    let resolution = ActionCheck {
        series_binding: None,
        schema_version: 1,
        canon_model_version: 1,
        template_prompt_version: "novel-game-rules-v1".into(),
        attribute_key: "vigor".into(),
        attribute_label: "身法".into(),
        score: 12,
        modifier: 1,
        roll: 14,
        difficulty_class: 13,
        total: 15,
        succeeded: true,
        adjudication: None,
    };
    let claim = WorldTurnClaim {
        expected_source_chapter: None,
        resolution: Some(resolution.clone()),
        ..world_turn_claim(user_id, novel_id)
    };
    let attempt = world_turn_acquire(&repo, &claim).await;
    let completed = repo
        .complete_turn(&claim, attempt, &world_turn_transition(), &context)
        .await
        .unwrap();
    let (replayed, memory_projection) = match repo.begin_turn(&claim).await.unwrap() {
        BeginWorldTurn::Completed {
            result,
            memory_projection,
        } => (*result, memory_projection),
        outcome => panic!("unexpected replay: {outcome:?}"),
    };
    let journal = repo.journal(user_id, novel_id, 10).await.unwrap();

    assert_eq!(completed.resolution, Some(resolution.clone()));
    assert_eq!(replayed, completed);
    assert_eq!(memory_projection, MemoryProjectionStatus::Pending);
    assert_eq!(journal[0].resolution, Some(resolution.clone()));
    assert_eq!(
        sqlx::query_scalar::<_, serde_json::Value>(
            "SELECT resolution FROM world_turns WHERE id = $1",
        )
        .bind(claim.id)
        .fetch_one(&pool)
        .await
        .unwrap(),
        serde_json::to_value(resolution).unwrap(),
    );

    delete_fixture_user(&pool, user_id).await;
}

fn pending_world_turn_check() -> ActionCheck {
    ActionCheck {
        series_binding: None,
        schema_version: 1,
        canon_model_version: 1,
        template_prompt_version: "novel-game-rules-v1".into(),
        attribute_key: "vigor".into(),
        attribute_label: "身法".into(),
        score: 12,
        modifier: 1,
        roll: 14,
        difficulty_class: 13,
        total: 15,
        succeeded: true,
        adjudication: None,
    }
    .with_pending_adjudication()
}

#[tokio::test]
async fn world_turn_adjudication_cas_freezes_exact_resolution_before_commit_and_replay() {
    let pool = connect_test_pool(4).await;
    let (user_id, novel_id, context) = seed_world_turn(&pool).await;
    let repo = PgWorldTurnRepository::new(pool.clone());
    let pending = pending_world_turn_check();
    let claim = WorldTurnClaim {
        expected_source_chapter: None,
        resolution: Some(pending.clone()),
        ..world_turn_claim(user_id, novel_id)
    };
    let attempt = world_turn_acquire(&repo, &claim).await;
    assert!(repo
        .complete_turn(&claim, attempt, &world_turn_transition(), &context)
        .await
        .is_err());
    for invalid in [
        WorldTurnClaim {
            user_id: Uuid::new_v4(),
            ..claim.clone()
        },
        WorldTurnClaim {
            expected_turn_number: 1,
            ..claim.clone()
        },
        WorldTurnClaim {
            request_fingerprint: vec![8; 32],
            ..claim.clone()
        },
    ] {
        assert!(repo
            .settle_adjudication(&invalid, attempt, AdjudicationDecision::EasyCheck)
            .await
            .unwrap()
            .is_none());
    }
    assert!(repo
        .settle_adjudication(&claim, attempt + 1, AdjudicationDecision::EasyCheck)
        .await
        .unwrap()
        .is_none());
    let (easy, hard) = tokio::join!(
        repo.settle_adjudication(&claim, attempt, AdjudicationDecision::EasyCheck),
        repo.settle_adjudication(&claim, attempt, AdjudicationDecision::HardCheck),
    );
    let easy = easy.unwrap();
    let hard = hard.unwrap();
    assert_ne!(
        easy.is_some(),
        hard.is_some(),
        "only one settlement may win"
    );
    let frozen = easy.or(hard).unwrap();
    let different =
        if frozen.adjudication.as_ref().unwrap().decision == AdjudicationDecision::EasyCheck {
            AdjudicationDecision::HardCheck
        } else {
            AdjudicationDecision::EasyCheck
        };
    let forged = WorldTurnClaim {
        resolution: Some(pending.settle_adjudication(different).unwrap()),
        ..claim.clone()
    };
    assert!(repo
        .complete_turn(&forged, attempt, &world_turn_transition(), &context)
        .await
        .is_err());
    let settled = WorldTurnClaim {
        resolution: Some(frozen.clone()),
        ..claim.clone()
    };
    let mut transition = world_turn_transition();
    if !frozen.succeeded {
        transition.events = vec![TransitionEvent {
            summary: "玩家行动检定失败，主要意图未实现".into(),
            actor_character_ids: vec![],
            location_id: None,
        }];
        transition.player_location_id = None;
    }
    let completed = repo
        .complete_turn(&settled, attempt, &transition, &context)
        .await
        .unwrap();
    assert_eq!(completed.resolution, Some(frozen.clone()));
    match repo.begin_turn(&claim).await.unwrap() {
        BeginWorldTurn::Completed { result, .. } => assert_eq!(*result, completed),
        other => panic!("unexpected replay: {other:?}"),
    }
    assert!(repo
        .settle_adjudication(&claim, attempt, AdjudicationDecision::TemplateFallback)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        repo.journal(user_id, novel_id, 10).await.unwrap()[0].resolution,
        Some(frozen)
    );
    delete_fixture_user(&pool, user_id).await;
}

#[tokio::test]
async fn world_turn_adjudication_reclaim_fences_old_attempt_and_preserves_frozen_fallback() {
    let pool = connect_test_pool(4).await;
    let (user_id, novel_id, _) = seed_world_turn(&pool).await;
    let repo = PgWorldTurnRepository::new(pool.clone());
    let pending = pending_world_turn_check();
    let claim = WorldTurnClaim {
        expected_source_chapter: None,
        resolution: Some(pending.clone()),
        ..world_turn_claim(user_id, novel_id)
    };
    let attempt = world_turn_acquire(&repo, &claim).await;
    sqlx::query(
        "UPDATE world_turns SET lease_expires_at = NOW() - INTERVAL '1 minute' WHERE id = $1",
    )
    .bind(claim.id)
    .execute(&pool)
    .await
    .unwrap();
    assert!(repo
        .settle_adjudication(&claim, attempt, AdjudicationDecision::AutomaticSuccess)
        .await
        .unwrap()
        .is_none());
    let (reclaimed, next_attempt) = match repo.begin_turn(&claim).await.unwrap() {
        BeginWorldTurn::Acquired { claim, attempt } => (*claim, attempt),
        other => panic!("unexpected reclaim: {other:?}"),
    };
    assert_eq!(next_attempt, attempt + 1);
    assert_eq!(reclaimed.resolution, Some(pending.clone()));
    assert!(repo
        .settle_adjudication(&claim, attempt, AdjudicationDecision::Impossible)
        .await
        .unwrap()
        .is_none());
    let fallback = repo
        .settle_adjudication(
            &reclaimed,
            next_attempt,
            AdjudicationDecision::TemplateFallback,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (fallback.roll, fallback.total, fallback.difficulty_class),
        (pending.roll, pending.total, pending.difficulty_class)
    );
    assert!(repo
        .fail_turn(claim.id, next_attempt, "llm_error")
        .await
        .unwrap());
    match repo.begin_turn(&claim).await.unwrap() {
        BeginWorldTurn::Acquired { claim, attempt } => {
            assert_eq!(attempt, next_attempt + 1);
            assert_eq!(claim.resolution, Some(fallback));
        }
        other => panic!("unexpected frozen reclaim: {other:?}"),
    }
    delete_fixture_user(&pool, user_id).await;
}

#[tokio::test]
async fn legacy_world_turn_replays_and_remains_in_the_journal() {
    let pool = connect_test_pool(4).await;
    let (user_id, novel_id, context) = seed_world_turn(&pool).await;
    let repo = PgWorldTurnRepository::new(pool.clone());
    let claim = world_turn_claim(user_id, novel_id);
    let mut transition = world_turn_transition();
    transition.prompt_version = "world-turn-v1".into();
    let attempt = world_turn_acquire(&repo, &claim).await;

    let completed = repo
        .complete_turn(&claim, attempt, &transition, &context)
        .await
        .unwrap();
    let replayed = match repo.begin_turn(&claim).await.unwrap() {
        BeginWorldTurn::Completed {
            result: replayed, ..
        } => *replayed,
        result => panic!("unexpected replay: {result:?}"),
    };
    let journal = repo.journal(user_id, novel_id, 10).await.unwrap();

    assert_eq!(replayed, completed);
    assert_eq!(journal.len(), 1);
    assert_eq!(journal[0].transition.prompt_version, "world-turn-v1");
    assert_eq!(
        journal[0].transition.rendered_narrative,
        transition.rendered_narrative
    );
    delete_fixture_user(&pool, user_id).await;
}

#[tokio::test]
async fn world_turn_renew_fences_stale_attempts() {
    let pool = connect_test_pool(4).await;
    let (user_id, novel_id, _context) = seed_world_turn(&pool).await;
    let repo = PgWorldTurnRepository::new(pool.clone());
    let claim = world_turn_claim(user_id, novel_id);
    let attempt = match repo.begin_turn(&claim).await.unwrap() {
        BeginWorldTurn::Acquired { attempt, .. } => attempt,
        result => panic!("unexpected reservation: {result:?}"),
    };
    assert!(repo.renew_turn(claim.id, attempt).await.unwrap());
    // A valid renew must actually extend the lease deadline.
    let deadline: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("SELECT lease_expires_at FROM world_turns WHERE id = $1")
            .bind(claim.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(
        deadline > chrono::Utc::now() + chrono::Duration::minutes(1),
        "a valid renew must extend the lease"
    );
    assert!(
        !repo.renew_turn(claim.id, attempt + 1).await.unwrap(),
        "a stale attempt must not renew the lease"
    );
    assert!(repo.renew_turn(claim.id, attempt).await.unwrap());
    delete_fixture_user(&pool, user_id).await;
}

#[tokio::test]
async fn world_turn_expired_lease_is_reclaimed_or_superseded() {
    let pool = connect_test_pool(4).await;
    let (user_id, novel_id, _context) = seed_world_turn(&pool).await;
    let repo = PgWorldTurnRepository::new(pool.clone());
    let claim = world_turn_claim(user_id, novel_id);
    let attempt = match repo.begin_turn(&claim).await.unwrap() {
        BeginWorldTurn::Acquired { attempt, .. } => attempt,
        result => panic!("unexpected reservation: {result:?}"),
    };
    // Force lease expiry instead of waiting out the 2-minute lease.
    sqlx::query(
        "UPDATE world_turns SET lease_expires_at = NOW() - INTERVAL '1 minute' WHERE id = $1",
    )
    .bind(claim.id)
    .execute(&pool)
    .await
    .unwrap();
    // Same-key reclaim bumps the attempt atomically.
    let reclaimed = match repo.begin_turn(&claim).await.unwrap() {
        BeginWorldTurn::Acquired { attempt, .. } => attempt,
        result => panic!("unexpected reclaim: {result:?}"),
    };
    assert_eq!(reclaimed, attempt + 1);
    // A fresh key while an expired active row exists supersedes it.
    sqlx::query(
        "UPDATE world_turns SET lease_expires_at = NOW() - INTERVAL '1 minute' WHERE id = $1",
    )
    .bind(claim.id)
    .execute(&pool)
    .await
    .unwrap();
    let fresh = WorldTurnClaim {
        id: Uuid::new_v4(),
        ..claim.clone()
    };
    assert!(matches!(
        repo.begin_turn(&fresh).await.unwrap(),
        BeginWorldTurn::Acquired { .. }
    ));
    let (status, failure_code): (String, Option<String>) =
        sqlx::query_as("SELECT status, failure_code FROM world_turns WHERE id = $1")
            .bind(claim.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(status, "failed");
    assert_eq!(failure_code.as_deref(), Some("superseded"));
    delete_fixture_user(&pool, user_id).await;
}

#[tokio::test]
async fn world_turn_failed_key_reclaim_supersedes_expired_other_owner() {
    let pool = connect_test_pool(4).await;
    let (user_id, novel_id, _context) = seed_world_turn(&pool).await;
    let repo = PgWorldTurnRepository::new(pool.clone());
    let failed = world_turn_claim(user_id, novel_id);
    let failed_attempt = world_turn_acquire(&repo, &failed).await;
    assert!(repo
        .fail_turn(failed.id, failed_attempt, "llm_error")
        .await
        .unwrap());

    let active = WorldTurnClaim {
        id: Uuid::new_v4(),
        request_fingerprint: vec![8; 32],
        ..failed.clone()
    };
    assert_eq!(world_turn_acquire(&repo, &active).await, 1);
    sqlx::query(
        "UPDATE world_turns SET lease_expires_at = NOW() - INTERVAL '1 minute' WHERE id = $1",
    )
    .bind(active.id)
    .execute(&pool)
    .await
    .unwrap();

    let recovered_attempt = match repo.begin_turn(&failed).await.unwrap() {
        BeginWorldTurn::Acquired { attempt, .. } => attempt,
        result => panic!("failed key was not recovered: {result:?}"),
    };
    assert_eq!(recovered_attempt, failed_attempt + 1);
    let (active_status, active_failure): (String, Option<String>) =
        sqlx::query_as("SELECT status, failure_code FROM world_turns WHERE id = $1")
            .bind(active.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(active_status, "failed");
    assert_eq!(active_failure.as_deref(), Some("superseded"));

    delete_fixture_user(&pool, user_id).await;
}

#[tokio::test]
async fn world_turn_failed_key_reclaim_preserves_live_other_owner() {
    let pool = connect_test_pool(4).await;
    let (user_id, novel_id, _context) = seed_world_turn(&pool).await;
    let repo = PgWorldTurnRepository::new(pool.clone());
    let failed = world_turn_claim(user_id, novel_id);
    let failed_attempt = world_turn_acquire(&repo, &failed).await;
    assert!(repo
        .fail_turn(failed.id, failed_attempt, "llm_error")
        .await
        .unwrap());

    let active = WorldTurnClaim {
        id: Uuid::new_v4(),
        request_fingerprint: vec![8; 32],
        ..failed.clone()
    };
    assert_eq!(world_turn_acquire(&repo, &active).await, 1);
    let before: Vec<String> = sqlx::query_scalar(
        "SELECT ROW(id, status, attempt, failure_code, lease_expires_at, updated_at)::text \
         FROM world_turns WHERE id = ANY($1) ORDER BY id",
    )
    .bind(vec![failed.id, active.id])
    .fetch_all(&pool)
    .await
    .unwrap();

    assert!(matches!(
        repo.begin_turn(&failed).await.unwrap(),
        BeginWorldTurn::InProgress {
            retry_after_seconds: 1..
        }
    ));
    let after: Vec<String> = sqlx::query_scalar(
        "SELECT ROW(id, status, attempt, failure_code, lease_expires_at, updated_at)::text \
         FROM world_turns WHERE id = ANY($1) ORDER BY id",
    )
    .bind(vec![failed.id, active.id])
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        after, before,
        "a live owner and the failed key must not change"
    );

    delete_fixture_user(&pool, user_id).await;
}

#[tokio::test]
async fn world_turn_generated_journals_rebuild_each_reader_state() {
    let pool = connect_test_pool(4).await;
    let mut count = 0;
    for mask in 0_u8..128 {
        if mask.count_ones() == 3 {
            check_reader_journal_order(
                &pool,
                std::array::from_fn(|step| usize::from((mask >> step) & 1)),
            )
            .await;
            count += 1;
        }
    }
    assert_eq!(count, 35);
}

async fn check_reader_journal_order(pool: &sqlx::PgPool, order: [usize; 7]) {
    let (owner, novel) = seed_ready_novel(pool, "world-turn", "World turn contract").await;
    let reader = insert_test_user(pool, "world-turn-reader").await;
    let catalog = NovelPgRepository::new(pool.clone());
    for user in [owner, reader] {
        catalog
            .attach_to_user(user, novel, DeviationMode::Creative)
            .await
            .unwrap();
    }
    let context = world_turn_entry_context();
    let template: NarrativeGameRuleTemplate =
        serde_json::from_value(serde_json::to_value(test_basic_game_rule_template(novel)).unwrap())
            .unwrap();
    let users = [owner, reader];
    let state_repo = PgWorldStateRepository::new(pool.clone());
    let repo = PgWorldTurnRepository::new(pool.clone());
    let checkpoints = [
        start_world_turn_reader(&state_repo, owner, novel, &context, Some(&template)).await,
        start_world_turn_reader(&state_repo, reader, novel, &context, Some(&template)).await,
    ];
    let mut authorities = checkpoints.clone();
    let mut histories: [Vec<(WorldTurnClaim, WorldTurnResult)>; 2] = [Vec::new(), Vec::new()];

    // Interleave distinct clocks and leave the other reader's projection pending.
    for index in order {
        let user = users[index];
        let turn = histories[index].len();
        let other = 1 - index;
        if let Some((previous, _)) = histories[index].last() {
            assert!(
                repo.finish_memory_projection(
                    previous.id,
                    user,
                    novel,
                    MemoryProjectionStatus::Skipped,
                )
                .await
                .unwrap()
            );
        }
        let mut request = world_turn_claim_at(user, novel, turn as i64);
        request.request_fingerprint = vec![((index + 1) * 10 + turn) as u8; 32];
        let mut transition = world_turn_transition();
        match turn {
            0 => {
                transition.rendered_narrative = "你赶到北塔,目睹围城开始。".into();
                transition.events[0].summary = "玩家目睹围城".into();
                transition.inventory_additions = vec![format!("隐秘地图-{index}")];
                transition.canonical_event_change = Some(CanonicalEventChange {
                    event_id: "siege-event".into(),
                    status: CanonicalEventStatus::Witnessed,
                    reason: "玩家目睹围城".into(),
                });
            }
            1 => {
                request.action = world_turn_action_to("harbor", "前往港湾");
                transition.rendered_narrative = "你在港湾发现走私船的暗号。".into();
                transition.events[0].summary = "玩家发现暗号".into();
                transition.events[0].location_id = Some("harbor".into());
                transition.player_location_id = Some("harbor".into());
                transition.knowledge_discoveries = vec![format!("港湾有走私暗号-{index}")];
            }
            2 => {
                transition.rendered_narrative = "你抵达北塔，丢掉了旧地图。".into();
                transition.events[0].summary = "玩家丢掉旧地图".into();
                transition.inventory_removals = vec!["旧地图".into()];
            }
            _ => {
                request.action = WorldAction {
                    kind: WorldActionKind::Investigate,
                    target_id: Some("harbor".into()),
                    intent: "调查走私暗号".into(),
                };
                transition.rendered_narrative = "你在港湾查明了走私船的去向。".into();
                transition.events[0].summary = "玩家查明走私船去向".into();
                transition.events[0].location_id = Some("harbor".into());
                transition.player_location_id = None;
                transition.knowledge_discoveries = vec!["查明走私船去向".into()];
            }
        }

        let decision = match (index, turn) {
            (1, 1) => AdjudicationDecision::EasyCheck,
            (0, 2) => AdjudicationDecision::HardCheck,
            _ => AdjudicationDecision::TemplateFallback,
        };
        let player = authorities[index].player_entity().unwrap().unwrap();
        request.resolution = Some(
            resolve_action_check(&template, &player.rules, request.action.kind, 14)
                .unwrap()
                .with_pending_adjudication(),
        );
        let mut attempt = world_turn_acquire(&repo, &request).await;
        let frozen = repo
            .settle_adjudication(&request, attempt, decision)
            .await
            .unwrap()
            .unwrap();
        let lost = decision == AdjudicationDecision::HardCheck;
        assert_eq!(frozen.succeeded, !lost);
        assert_eq!(frozen.roll, 14);
        let claim = WorldTurnClaim {
            resolution: Some(frozen),
            ..request.clone()
        };
        if decision == AdjudicationDecision::EasyCheck {
            assert!(repo
                .fail_turn(request.id, attempt, "test_retry")
                .await
                .unwrap());
            let BeginWorldTurn::Acquired {
                claim: resumed,
                attempt: next_attempt,
            } = repo.begin_turn(&request).await.unwrap()
            else {
                panic!("failed to reclaim turn {turn} for reader {index}");
            };
            assert_eq!(*resumed, claim);
            assert_eq!(next_attempt, attempt + 1);
            attempt = next_attempt;
        }

        let mut invalid = transition.clone();
        if !lost {
            invalid
                .inventory_removals
                .push("missing inventory item".into());
        }
        let rejected = repo
            .complete_turn(&claim, attempt, &invalid, &context)
            .await
            .unwrap_err();
        let reason = if lost {
            "failed action must not change player state"
        } else {
            "player does not hold inventory item"
        };
        assert!(rejected.to_string().contains(reason), "{rejected:#}");
        assert_eq!(
            state_repo.get(user, novel).await.unwrap().unwrap(),
            authorities[index],
        );
        assert_eq!(repo.journal(user, novel, 100).await.unwrap().len(), turn);

        if lost {
            transition.rendered_narrative = "你试图前往北塔，但未能抵达。".into();
            transition.events = vec![TransitionEvent {
                summary: "玩家行动检定失败，主要意图未实现".into(),
                actor_character_ids: vec![],
                location_id: None,
            }];
            transition.player_location_id = None;
            transition.inventory_removals.clear();
        }
        let completed = repo
            .complete_turn(&claim, attempt, &transition, &context)
            .await
            .unwrap();
        if lost {
            assert_eq!(
                completed.world_state.player_entity().unwrap(),
                authorities[index].player_entity().unwrap(),
            );
        }
        assert_eq!(completed.resolution, claim.resolution);
        assert_eq!(completed.transition, transition);
        if (index, turn) == (0, 0) {
            assert_eq!(
                repo.begin_turn(&WorldTurnClaim {
                    user_id: reader,
                    ..request.clone()
                })
                .await
                .unwrap(),
                BeginWorldTurn::Conflict,
            );
            assert_eq!(
                repo.begin_turn(&WorldTurnClaim {
                    id: Uuid::new_v4(),
                    ..request.clone()
                })
                .await
                .unwrap(),
                BeginWorldTurn::Stale,
            );
        }

        authorities[index] = state_repo.get(user, novel).await.unwrap().unwrap();
        assert_eq!(authorities[index], completed.world_state);
        assert_eq!(
            state_repo.get(users[other], novel).await.unwrap().unwrap(),
            authorities[other],
        );
        histories[index].push((request, completed));
    }

    // Replay the ordered deltas with persisted checks, and compare every prefix.
    for (index, mut rebuilt) in checkpoints.into_iter().enumerate() {
        let journal = repo.journal(users[index], novel, 100).await.unwrap();
        assert_eq!(journal.len(), histories[index].len());
        for limit in 1..histories[index].len() {
            assert_eq!(
                repo.journal(users[index], novel, limit)
                    .await
                    .unwrap()
                    .iter()
                    .map(|entry| (entry.turn_number, entry.turn_id))
                    .collect::<Vec<_>>(),
                histories[index]
                    .iter()
                    .enumerate()
                    .skip(histories[index].len() - limit)
                    .map(|(offset, (request, _))| (offset as i64 + 1, request.id))
                    .collect::<Vec<_>>(),
                "reader {index}, limit {limit}, order {order:?}",
            );
        }
        for (offset, (entry, (request, completed))) in
            journal.iter().zip(&histories[index]).enumerate()
        {
            assert_eq!(entry.turn_number, offset as i64 + 1);
            assert_eq!(entry.turn_id, request.id);
            assert_eq!(entry.action, request.action);
            assert_eq!(entry.transition, completed.transition);
            assert_eq!(entry.resolution, completed.resolution);
            rebuilt
                .apply_world_turn_with_check(
                    entry.turn_id,
                    &entry.action,
                    &entry.transition,
                    &context,
                    entry.resolution.as_ref(),
                )
                .unwrap();
            assert_eq!(rebuilt.state, completed.world_state.state);
            let session = rebuilt.open_world().unwrap().unwrap();
            assert_eq!(session.turn_number, entry.turn_number);
            assert_eq!(session.world_time, entry.turn_number);
            assert_eq!(
                session.canonical_events[0].status,
                CanonicalEventStatus::Witnessed
            );
        }
        let player = rebuilt.player_entity().unwrap().unwrap();
        assert_eq!(
            player.location_id.as_deref(),
            Some(if index == 0 { "harbor" } else { "north-tower" })
        );
        assert!(player.inventory.contains(&format!("隐秘地图-{index}")));
        assert_eq!(
            player.inventory.iter().any(|item| item == "旧地图"),
            index == 0
        );
        assert!(player
            .discovered_knowledge
            .contains(&format!("港湾有走私暗号-{index}")));

        // Exact-key reuse after later commits returns the original terminal result.
        let (first, original) = &histories[index][0];
        assert_eq!(
            repo.begin_turn(first).await.unwrap(),
            BeginWorldTurn::Completed {
                result: Box::new(original.clone()),
                memory_projection: MemoryProjectionStatus::Skipped,
            }
        );
        assert_eq!(
            state_repo.get(users[index], novel).await.unwrap().unwrap(),
            authorities[index]
        );
    }
    sqlx::query("DELETE FROM users WHERE id = $1 OR id = $2")
        .bind(reader)
        .bind(owner)
        .execute(pool)
        .await
        .unwrap();
}

static SUMMARY_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct RecordingSummary {
    inputs: Mutex<Vec<String>>,
    fail: bool,
    output: Option<String>,
}

#[async_trait::async_trait]
impl TextSummarizer for RecordingSummary {
    async fn summarize(&self, _: Uuid, _: &str, text: &str) -> anyhow::Result<String> {
        self.inputs.lock().unwrap().push(text.to_owned());
        anyhow::ensure!(!self.fail, "synthetic summary failure");
        Ok(self.output.clone().unwrap_or_else(|| text.to_owned()))
    }
}

async fn summary_test_scope(pool: &PgPool) -> (Uuid, Uuid, Uuid) {
    let (user, novel, character) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    sqlx::query("INSERT INTO users (id, email, password_hash) VALUES ($1, $2, 'synthetic')")
        .bind(user)
        .bind(format!("summary-{user}@test.invalid"))
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO novels (id, user_id, title) VALUES ($1, $2, 'Summary lifecycle')")
        .bind(novel)
        .bind(user)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO characters (id, novel_id, name) VALUES ($1, $2, 'Summary witness')")
        .bind(character)
        .bind(novel)
        .execute(pool)
        .await
        .unwrap();
    (user, novel, character)
}

async fn commit_summary_test_turn(
    repository: &PgChatRepository,
    scope: (Uuid, Uuid, Uuid),
    number: i32,
    chapter: i32,
    as_character: bool,
) -> (ChatTurnClaim, [ChatMessage; 2]) {
    let (user, novel, character) = scope;
    let claim = ChatTurnClaim {
        id: Uuid::new_v4(),
        user_id: user,
        novel_id: novel,
        character_id: character,
        request_fingerprint: vec![1; 32],
        chapter_context: chapter,
        persona_source_chapter_high_water: Some(1),
        reader_identity: Some("Reader".into()),
        reader_identity_type: if as_character { "character" } else { "self" }.into(),
        reader_character_id: as_character.then_some(character),
        deviation_mode: "canon".into(),
        world_revision: [1; 32],
    };
    let BeginChatTurn::Acquired { attempt, .. } = repository.begin_turn(&claim).await.unwrap()
    else {
        panic!("expected test chat claim");
    };
    let messages = ["user", "character"].map(|role| {
        let mut message = ChatMessage::new(
            user,
            character,
            novel,
            role.into(),
            format!("window-{}-turn-{number}-{role}", (number - 1) / 10 + 1),
            Some("Reader".into()),
            Some(chapter),
        )
        .with_turn_id(claim.id);
        message.persona_source_chapter_high_water = Some(1);
        message
    });
    repository
        .complete_turn(&claim, attempt, &messages[0], &messages[1])
        .await
        .unwrap();
    (claim, messages)
}

fn summary_test_handler(
    pool: &PgPool,
    scope: (Uuid, Uuid, Uuid),
    summarizer: Arc<RecordingSummary>,
) -> AgentCommandHandler {
    let mut handler = causal_chat_handler(
        pool,
        scope.0,
        scope.1,
        scope.2,
        Arc::new(BlockingChatCompletion::default()),
    );
    handler.memory_manager = Arc::new(MemoryManager {
        memory_repo: Arc::new(PgMemoryRepository::new(pool.clone())),
        chat_repo: Arc::new(PgChatRepository::new(pool.clone())),
        cache: Arc::new(NoopMessageCache),
        llm: summarizer,
        embedding: Arc::new(NoopEmbeddingGenerator),
    });
    handler
}

#[tokio::test]
async fn summary_windows_recover_unsent_sources_and_fence_terminal_outcomes() {
    let _summary_test = SUMMARY_TEST_LOCK.lock().await;
    use agent_service::domain::repositories::{SummaryOutcome, SummaryWindowRepository};
    let pool = connect_test_pool(5).await;
    let scope = summary_test_scope(&pool).await;
    let repository = PgChatRepository::new(pool.clone());
    let summary = Arc::new(RecordingSummary {
        inputs: Mutex::new(vec![]),
        fail: false,
        output: None,
    });
    let handler = summary_test_handler(&pool, scope, summary.clone());
    let (_, stopped) = tokio::sync::watch::channel(false);

    // A legacy completed row and a new character turn never enter the epoch.
    let legacy = Uuid::new_v4();
    sqlx::query("INSERT INTO chat_turns (id, user_id, novel_id, character_id, request_fingerprint, world_revision, chapter_context, persona_source_chapter_high_water, reader_identity_type, deviation_mode, status, completed_at) VALUES ($1,$2,$3,$4,$5,$5,1,1,'self','canon','completed',NOW())")
        .bind(legacy).bind(scope.0).bind(scope.1).bind(scope.2).bind(vec![1u8;32])
        .execute(&pool).await.unwrap();
    let (character_claim, _) = commit_summary_test_turn(&repository, scope, 99, 1, true).await;
    let mut claims = Vec::new();
    for number in 1..=10 {
        let (claim, messages) =
            commit_summary_test_turn(&repository, scope, number, 1, false).await;
        handler
            .memory_manager
            .project_completed_turn(messages[0].clone(), messages[1].clone(), None, Some(1))
            .await
            .unwrap();
        claims.push(claim);
    }
    assert!(
        summary.inputs.lock().unwrap().is_empty(),
        "post-commit projection is cache-only"
    );
    let unenrolled: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM chat_turns WHERE id IN ($1,$2) AND summary_sequence IS NULL AND summary_state='none'")
        .bind(legacy).bind(character_claim.id).fetch_one(&pool).await.unwrap();
    assert_eq!(unenrolled.0, 2);
    let first = repository
        .due_windows()
        .await
        .unwrap()
        .into_iter()
        .find(|w| w.user_id == scope.0)
        .unwrap();
    assert_eq!(first.sequence, 10);
    let (a, b) = tokio::join!(
        repository.claim_window(&first),
        repository.claim_window(&first)
    );
    let owners: Vec<_> = [a.unwrap(), b.unwrap()].into_iter().flatten().collect();
    assert_eq!(owners.len(), 1);
    let stale = owners[0].clone();
    sqlx::query(
        "UPDATE chat_turns SET summary_lease_expires_at = NOW() - INTERVAL '1 second' WHERE id=$1",
    )
    .bind(first.id)
    .execute(&pool)
    .await
    .unwrap();
    assert!(!repository.start_summary_dispatch(&stale).await.unwrap());
    assert!(!repository.defer_window(&stale, true).await.unwrap());
    assert!(!repository
        .fail_summary(&stale, SummaryOutcome::SourceInvalid)
        .await
        .unwrap());
    repository.due_windows().await.unwrap();

    // Retained first window is not replaced when later commits cross another boundary.
    drop(handler);
    for number in 11..=20 {
        commit_summary_test_turn(&repository, scope, number, 1, false).await;
    }
    let handler = summary_test_handler(&pool, scope, summary.clone());
    let restarted = PgChatRepository::new(pool.clone());
    handler
        .recover_summary_windows(&restarted, &stopped)
        .await
        .unwrap();
    handler
        .recover_summary_windows(&restarted, &stopped)
        .await
        .unwrap();
    {
        let inputs = summary.inputs.lock().unwrap();
        assert_eq!(inputs.len(), 2);
        assert!(inputs[0].contains("window-1-turn-1-user"));
        assert!(!inputs[0].contains("window-2"));
        assert!(inputs[1].contains("window-2-turn-11-user"));
        assert!(!inputs[1].contains("window-1"));
        assert!(inputs.iter().all(|text| text.lines().count() == 20));
    }
    let saved: (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM character_memories WHERE user_id=$1 AND layer='mid'")
            .bind(scope.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(saved.0, 2);
    assert!(matches!(
        repository.begin_turn(&claims[9]).await.unwrap(),
        BeginChatTurn::Completed { .. }
    ));
    assert_eq!(
        summary.inputs.lock().unwrap().len(),
        2,
        "exact replay schedules no summary"
    );

    // A dispatched provider failure is retained unknown, never another logical call.
    for number in 21..=30 {
        commit_summary_test_turn(&repository, scope, number, 1, false).await;
    }
    let failing = Arc::new(RecordingSummary {
        inputs: Mutex::new(vec![]),
        fail: true,
        output: None,
    });
    let handler = summary_test_handler(&pool, scope, failing.clone());
    handler
        .recover_summary_windows(&repository, &stopped)
        .await
        .unwrap();
    handler
        .recover_summary_windows(&repository, &stopped)
        .await
        .unwrap();
    assert_eq!(failing.inputs.lock().unwrap().len(), 1);
    let unknown: (String, String) = sqlx::query_as("SELECT summary_state, summary_failure_code FROM chat_turns WHERE user_id=$1 AND summary_sequence=30")
        .bind(scope.0).fetch_one(&pool).await.unwrap();
    assert_eq!(unknown, ("unknown".into(), "dispatch_unknown".into()));

    // An expired dispatched owner cannot publish or obtain a new dispatch.
    for number in 31..=40 {
        commit_summary_test_turn(&repository, scope, number, 1, false).await;
    }
    let candidate = repository
        .due_windows()
        .await
        .unwrap()
        .into_iter()
        .find(|w| w.user_id == scope.0)
        .unwrap();
    let dispatched = repository.claim_window(&candidate).await.unwrap().unwrap();
    assert!(repository
        .start_summary_dispatch(&dispatched)
        .await
        .unwrap());
    let sources = repository.summary_sources(&dispatched).await.unwrap();
    let result = dispatched
        .memory("bounded summary".into(), &sources)
        .unwrap();
    sqlx::query(
        "UPDATE chat_turns SET summary_lease_expires_at = NOW() - INTERVAL '1 second' WHERE id=$1",
    )
    .bind(dispatched.id)
    .execute(&pool)
    .await
    .unwrap();
    assert!(!repository
        .finish_summary(&dispatched, &result)
        .await
        .unwrap());
    assert!(!repository
        .start_summary_dispatch(&dispatched)
        .await
        .unwrap());
    repository.due_windows().await.unwrap();
    assert!(repository.claim_window(&candidate).await.unwrap().is_none());
    assert!(!repository.defer_window(&dispatched, true).await.unwrap());

    // A successful save whose caller loses the ACK remains one atomic result.
    for number in 41..=50 {
        commit_summary_test_turn(&repository, scope, number, 1, false).await;
    }
    let candidate = repository
        .due_windows()
        .await
        .unwrap()
        .into_iter()
        .find(|w| w.user_id == scope.0)
        .unwrap();
    let owner = repository.claim_window(&candidate).await.unwrap().unwrap();
    repository.start_summary_dispatch(&owner).await.unwrap();
    let result = owner
        .memory(
            "one durable result".into(),
            &repository.summary_sources(&owner).await.unwrap(),
        )
        .unwrap();
    assert!(repository.finish_summary(&owner, &result).await.unwrap());
    assert!(!repository.finish_summary(&owner, &result).await.unwrap());
    assert!(!repository
        .fail_summary(&owner, SummaryOutcome::DispatchUnknown)
        .await
        .unwrap());
    let exact: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM character_memories WHERE id=$1")
        .bind(owner.memory_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(exact.0, 1);

    // Deleting the principal prevents late publication and removes already saved Mid.
    for number in 51..=60 {
        commit_summary_test_turn(&repository, scope, number, 1, false).await;
    }
    let candidate = repository
        .due_windows()
        .await
        .unwrap()
        .into_iter()
        .find(|w| w.user_id == scope.0)
        .unwrap();
    let owner = repository.claim_window(&candidate).await.unwrap().unwrap();
    repository.start_summary_dispatch(&owner).await.unwrap();
    let result = owner
        .memory(
            "cannot orphan".into(),
            &repository.summary_sources(&owner).await.unwrap(),
        )
        .unwrap();
    sqlx::query("DELETE FROM users WHERE id=$1")
        .bind(scope.0)
        .execute(&pool)
        .await
        .unwrap();
    assert!(!repository.finish_summary(&owner, &result).await.unwrap());
    let remaining: (i64, i64) = sqlx::query_as("SELECT (SELECT COUNT(*) FROM chat_turns WHERE user_id=$1), (SELECT COUNT(*) FROM character_memories WHERE user_id=$1)")
        .bind(scope.0).fetch_one(&pool).await.unwrap();
    assert_eq!(remaining, (0, 0));
}

/// Simulates a lost control/result ACK after the real owner transaction commits.
struct SummaryLostAck {
    repository: PgChatRepository,
    dispatch: bool,
    save: bool,
    previous_owner: Option<agent_service::domain::repositories::SummaryWindow>,
}

#[async_trait::async_trait]
impl agent_service::domain::repositories::SummaryWindowRepository for SummaryLostAck {
    async fn due_windows(
        &self,
    ) -> anyhow::Result<Vec<agent_service::domain::repositories::SummaryWindow>> {
        self.repository.due_windows().await
    }
    async fn claim_window(
        &self,
        window: &agent_service::domain::repositories::SummaryWindow,
    ) -> anyhow::Result<Option<agent_service::domain::repositories::SummaryWindow>> {
        let owner = self.repository.claim_window(window).await?;
        if let Some(stale) = self.previous_owner.as_ref().filter(|_| owner.is_some()) {
            assert!(
                !self.repository.start_summary_dispatch(stale).await?,
                "previous owner must not dispatch the reclaimed window"
            );
        }
        Ok(owner)
    }
    async fn defer_window(
        &self,
        window: &agent_service::domain::repositories::SummaryWindow,
        claimed: bool,
    ) -> anyhow::Result<bool> {
        self.repository.defer_window(window, claimed).await
    }
    async fn summary_sources(
        &self,
        window: &agent_service::domain::repositories::SummaryWindow,
    ) -> anyhow::Result<Vec<agent_service::domain::repositories::SummarySource>> {
        self.repository.summary_sources(window).await
    }
    async fn start_summary_dispatch(
        &self,
        window: &agent_service::domain::repositories::SummaryWindow,
    ) -> anyhow::Result<bool> {
        let changed = self.repository.start_summary_dispatch(window).await?;
        if self.dispatch {
            assert!(changed);
            anyhow::bail!("synthetic lost dispatch ACK");
        }
        Ok(changed)
    }
    async fn finish_summary(
        &self,
        window: &agent_service::domain::repositories::SummaryWindow,
        memory: &Memory,
    ) -> anyhow::Result<bool> {
        let changed = self.repository.finish_summary(window, memory).await?;
        if self.save {
            assert!(changed);
            anyhow::bail!("synthetic lost save ACK");
        }
        Ok(changed)
    }
    async fn fail_summary(
        &self,
        window: &agent_service::domain::repositories::SummaryWindow,
        outcome: agent_service::domain::repositories::SummaryOutcome,
    ) -> anyhow::Result<bool> {
        self.repository.fail_summary(window, outcome).await
    }
}

#[tokio::test]
async fn summary_worker_lost_ack_never_creates_a_second_logical_call() {
    let _summary_test = SUMMARY_TEST_LOCK.lock().await;
    use agent_service::domain::repositories::{
        SummaryOutcome, SummaryWindow, SummaryWindowRepository,
    };
    let pool = connect_test_pool(5).await;
    let (_, stopped) = tokio::sync::watch::channel(false);
    #[derive(Clone, Copy, Debug)]
    enum Release {
        Expire,
        Defer,
    }
    let words: [&[Release]; 7] = [
        &[],
        &[Release::Expire],
        &[Release::Defer],
        &[Release::Expire, Release::Expire],
        &[Release::Expire, Release::Defer],
        &[Release::Defer, Release::Expire],
        &[Release::Defer, Release::Defer],
    ];
    let histories = words.into_iter().flat_map(|word| {
        [(true, false), (false, true), (false, false)]
            .into_iter()
            .map(move |(dispatch, save)| (word, dispatch, save))
    });
    let expected_input = (1..=10)
        .flat_map(|number| {
            ["user", "character"].map(move |role| format!("{role}: window-1-turn-{number}-{role}"))
        })
        .collect::<Vec<_>>()
        .join("\n");
    const RESULT: &str = "One durable summary of the original ten turns.";
    for (word, dispatch, save) in histories {
        let scope = summary_test_scope(&pool).await;
        let repository = PgChatRepository::new(pool.clone());
        for number in 1..10 {
            commit_summary_test_turn(&repository, scope, number, 1, false).await;
        }
        let (last, _) = commit_summary_test_turn(&repository, scope, 10, 1, false).await;
        let due = async || {
            repository
                .due_windows()
                .await
                .unwrap()
                .into_iter()
                .find(|w| w.user_id == scope.0)
        };
        let original = due().await.unwrap();
        assert_eq!(
            (
                original.id,
                original.user_id,
                original.novel_id,
                original.character_id,
                original.sequence,
                original.attempt
            ),
            (last.id, scope.0, scope.1, scope.2, 10, 0)
        );
        let at_attempt = |attempt| SummaryWindow {
            attempt,
            ..original.clone()
        };
        let mut candidate = original.clone();
        let mut previous_owner = None;
        let expire = async |attempt| {
            assert_eq!(sqlx::query(
                "UPDATE chat_turns SET summary_lease_expires_at=NOW()-INTERVAL '1 second' \
                 WHERE id=$1 AND summary_claim_attempt=$2 AND summary_state IN ('claimed','dispatched')"
            ).bind(original.id).bind(attempt).execute(&pool).await.unwrap().rows_affected(), 1);
        };
        for release in word {
            let owner = repository.claim_window(&candidate).await.unwrap().unwrap();
            assert_eq!(owner, at_attempt(candidate.attempt + 1));
            if let Some(stale) = &previous_owner {
                assert!(!repository.start_summary_dispatch(stale).await.unwrap());
            }
            match release {
                Release::Expire => expire(owner.attempt).await,
                Release::Defer => {
                    assert!(repository.defer_window(&owner, true).await.unwrap());
                    assert!(due().await.is_none());
                    assert_eq!(
                        sqlx::query(
                            "UPDATE chat_turns SET summary_next_attempt_at=NOW() \
                         WHERE id=$1 AND summary_state='pending' AND summary_claim_attempt=$2"
                        )
                        .bind(owner.id)
                        .bind(owner.attempt)
                        .execute(&pool)
                        .await
                        .unwrap()
                        .rows_affected(),
                        1
                    );
                }
            }
            assert!(!repository.start_summary_dispatch(&owner).await.unwrap());
            assert!(!repository.defer_window(&owner, true).await.unwrap());
            assert!(!repository
                .fail_summary(&owner, SummaryOutcome::SourceInvalid)
                .await
                .unwrap());
            assert_eq!(due().await, Some(at_attempt(owner.attempt)));
            assert!(
                repository.claim_window(&candidate).await.unwrap().is_none(),
                "stale pending observation must not reclaim a due window"
            );
            candidate = at_attempt(owner.attempt);
            previous_owner = Some(owner);
        }

        let summary = Arc::new(RecordingSummary {
            inputs: Mutex::new(vec![]),
            fail: false,
            output: Some(RESULT.into()),
        });
        let handler = summary_test_handler(&pool, scope, summary.clone());
        let lost = SummaryLostAck {
            repository: PgChatRepository::new(pool.clone()),
            dispatch,
            save,
            previous_owner,
        };
        let read_state = async || {
            sqlx::query_as::<_, (Uuid, i64, Uuid, i64, String, Option<String>, bool)>(
                "SELECT id, summary_sequence, summary_memory_id, summary_claim_attempt,
                        summary_state, summary_failure_code, summary_lease_expires_at IS NOT NULL
                 FROM chat_turns WHERE user_id=$1 AND summary_sequence=10",
            )
            .bind(scope.0)
            .fetch_one(&pool)
            .await
            .unwrap()
        };
        let attempt = candidate.attempt + 1;
        let expected_state = |phase: &str, failure: Option<&str>, leased| {
            (
                original.id,
                original.sequence,
                original.memory_id,
                attempt,
                phase.to_owned(),
                failure.map(str::to_owned),
                leased,
            )
        };
        let read_memory = async || {
            sqlx::query_as::<
                _,
                (
                    Uuid,
                    Uuid,
                    Uuid,
                    String,
                    String,
                    i16,
                    Option<i32>,
                    Option<i32>,
                ),
            >(
                "SELECT id, novel_id, character_id, layer::text, content, importance, chapter_number,
                        persona_source_chapter_high_water FROM character_memories WHERE user_id=$1",
            )
            .bind(scope.0)
            .fetch_all(&pool)
            .await
            .unwrap()
        };
        let expected_memory = (!dispatch).then_some((
            original.memory_id,
            scope.1,
            scope.2,
            "mid".to_owned(),
            RESULT.to_owned(),
            6,
            Some(1),
            Some(1),
        ));
        assert!(read_memory().await.is_empty());
        let result = handler.recover_summary_windows(&lost, &stopped).await;
        match (dispatch, save) {
            (true, _) => assert_eq!(
                result.unwrap_err().to_string(),
                "synthetic lost dispatch ACK"
            ),
            (_, true) => assert_eq!(result.unwrap_err().to_string(), "synthetic lost save ACK"),
            _ => result.unwrap(),
        }
        let before = expected_state(
            if dispatch { "dispatched" } else { "saved" },
            None,
            dispatch,
        );
        let expected_calls = (!dispatch).then_some(expected_input.clone());
        assert_eq!(read_state().await, before, "{word:?}");
        assert_eq!(read_memory().await, expected_memory.as_slice());
        assert_eq!(*summary.inputs.lock().unwrap(), expected_calls.as_slice());

        handler
            .recover_summary_windows(&repository, &stopped)
            .await
            .unwrap();
        assert_eq!(read_state().await, before);
        if dispatch {
            expire(attempt).await;
        }
        let restarted = PgChatRepository::new(pool.clone());
        for _ in 0..2 {
            handler
                .recover_summary_windows(&restarted, &stopped)
                .await
                .unwrap();
            assert!(due().await.is_none());
            assert!(restarted.claim_window(&candidate).await.unwrap().is_none());
            assert_eq!(read_memory().await, expected_memory.as_slice());
            assert_eq!(*summary.inputs.lock().unwrap(), expected_calls.as_slice());
            let terminal = if dispatch {
                expected_state("unknown", Some("dispatch_unknown"), false)
            } else {
                before.clone()
            };
            assert_eq!(read_state().await, terminal);
        }
        delete_fixture_user(&pool, scope.0).await;
    }
}

struct SummaryReading(Mutex<ReadingContext>);
#[async_trait::async_trait]
impl ReadingContextPort for SummaryReading {
    async fn find(&self, novel: Uuid, user: Uuid) -> anyhow::Result<Option<ReadingContext>> {
        let reading = self.0.lock().unwrap();
        Ok((reading.novel_id == novel && reading.user_id == user).then(|| reading.clone()))
    }
}
struct SwitchDuringSummary(Arc<SummaryReading>);
#[async_trait::async_trait]
impl TextSummarizer for SwitchDuringSummary {
    async fn summarize(&self, _: Uuid, _: &str, _: &str) -> anyhow::Result<String> {
        self.0 .0.lock().unwrap().current_chapter = 1;
        Ok("response before a concurrent rewind".into())
    }
}
struct MisroutedSummaryCharacter(CharacterInfo);
#[async_trait::async_trait]
impl CharacterInfoRepository for MisroutedSummaryCharacter {
    async fn find_by_id(&self, _: Uuid, _: Uuid) -> anyhow::Result<Option<CharacterInfo>> {
        Ok(Some(self.0.clone()))
    }

    async fn find_canon_grounding(
        &self,
        novel_id: Uuid,
        character_id: Uuid,
        checkpoint_chapter: i32,
        _user_id: Uuid,
    ) -> anyhow::Result<Option<CharacterCanonGrounding>> {
        Ok(Some(CharacterCanonGrounding {
            novel_id,
            model_version: 1,
            checkpoint_chapter,
            character_id,
            goals: vec![],
            relationships: vec![],
        }))
    }
}
struct UnavailableSummaryCache(bool);
#[async_trait::async_trait]
impl agent_service::domain::ports::MessageCache for UnavailableSummaryCache {
    async fn push_turn(
        &self,
        _: Uuid,
        _: Uuid,
        _: &ChatMessage,
        _: &ChatMessage,
    ) -> anyhow::Result<bool> {
        anyhow::ensure!(!self.0, "synthetic cache unavailable");
        Ok(false)
    }
    async fn clear(&self, _: Uuid, _: Uuid) -> anyhow::Result<()> {
        Ok(())
    }
    async fn clear_user(&self, _: Uuid) -> anyhow::Result<()> {
        Ok(())
    }
    async fn clear_novel(&self, _: Uuid, _: Uuid) -> anyhow::Result<()> {
        Ok(())
    }
    async fn allow_user(&self, _: Uuid) -> anyhow::Result<()> {
        Ok(())
    }
    async fn allow_novel(&self, _: Uuid, _: Uuid) -> anyhow::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn summary_worker_preserves_eligibility_and_optional_cache_boundaries() {
    let _summary_test = SUMMARY_TEST_LOCK.lock().await;
    let pool = connect_test_pool(5).await;
    let scope = summary_test_scope(&pool).await;
    let repository = PgChatRepository::new(pool.clone());
    let (_, stopped) = tokio::sync::watch::channel(false);
    let mut last = None;
    for number in 1..=10 {
        last = Some(
            commit_summary_test_turn(
                &repository,
                scope,
                number,
                if number == 1 { 3 } else { 2 },
                false,
            )
            .await,
        );
    }
    let summary = Arc::new(RecordingSummary {
        inputs: Mutex::new(vec![]),
        fail: false,
        output: None,
    });
    let mut handler = summary_test_handler(&pool, scope, summary.clone());
    let reading = Arc::new(SummaryReading(Mutex::new(ReadingContext {
        user_id: scope.0,
        novel_id: scope.1,
        current_chapter: 1,
        reader_identity: Some("Reader".into()),
        reader_identity_type: "self".into(),
        reader_character_id: None,
        deviation_mode: "canon".into(),
    })));
    handler.reading_context = reading.clone();
    let (_, messages) = last.unwrap();
    for cache_error in [false, true] {
        Arc::get_mut(&mut handler.memory_manager).unwrap().cache =
            Arc::new(UnavailableSummaryCache(cache_error));
        let projected = handler
            .memory_manager
            .project_completed_turn(messages[0].clone(), messages[1].clone(), None, Some(1))
            .await;
        assert_eq!(projected.is_err(), cache_error);
        handler
            .recover_summary_windows(&repository, &stopped)
            .await
            .unwrap();
        assert!(
            summary.inputs.lock().unwrap().is_empty(),
            "rewind defers regardless of cache status"
        );
        sqlx::query("UPDATE chat_turns SET summary_next_attempt_at=NOW() WHERE user_id=$1 AND summary_state='pending'")
            .bind(scope.0).execute(&pool).await.unwrap();
    }
    // Even a plausible same-novel response with the wrong character ID is refused.
    reading.0.lock().unwrap().current_chapter = 3;
    let original = handler.character_repo.clone();
    let mut wrong = original
        .find_by_id(scope.2, scope.0)
        .await
        .unwrap()
        .unwrap();
    wrong.id = Uuid::new_v4();
    handler.character_repo = Arc::new(MisroutedSummaryCharacter(wrong));
    handler
        .recover_summary_windows(&repository, &stopped)
        .await
        .unwrap();
    assert!(summary.inputs.lock().unwrap().is_empty());
    handler.character_repo = original;
    sqlx::query("UPDATE chat_turns SET summary_next_attempt_at=NOW() WHERE user_id=$1 AND summary_state='pending'")
        .bind(scope.0).execute(&pool).await.unwrap();
    // A switched identity is valid but cannot authorize self-memory projection.
    {
        let mut current = reading.0.lock().unwrap();
        current.reader_identity_type = "character".into();
        current.reader_character_id = Some(scope.2);
        current.reader_identity = Some("Revision Witness".into());
    }
    handler
        .recover_summary_windows(&repository, &stopped)
        .await
        .unwrap();
    assert!(summary.inputs.lock().unwrap().is_empty());
    {
        let mut current = reading.0.lock().unwrap();
        current.reader_identity_type = "self".into();
        current.reader_character_id = None;
        current.reader_identity = Some("Reader".into());
    }
    sqlx::query("UPDATE chat_turns SET summary_next_attempt_at=NOW() WHERE user_id=$1 AND summary_state='pending'")
        .bind(scope.0).execute(&pool).await.unwrap();
    handler
        .recover_summary_windows(&repository, &stopped)
        .await
        .unwrap();
    assert_eq!(summary.inputs.lock().unwrap().len(), 1);
    let provenance:(i32,i32)=sqlx::query_as("SELECT chapter_number,persona_source_chapter_high_water FROM character_memories WHERE user_id=$1 AND layer='mid'")
        .bind(scope.0).fetch_one(&pool).await.unwrap();
    assert_eq!(
        provenance,
        (3, 1),
        "rewind cannot lower the actual source high-water"
    );

    for number in 11..=20 {
        commit_summary_test_turn(&repository, scope, number, 3, false).await;
    }
    Arc::get_mut(&mut handler.memory_manager).unwrap().llm =
        Arc::new(SwitchDuringSummary(reading.clone()));
    handler
        .recover_summary_windows(&repository, &stopped)
        .await
        .unwrap();
    let state:(String,String)=sqlx::query_as("SELECT summary_state,summary_failure_code FROM chat_turns WHERE user_id=$1 AND summary_sequence=20")
        .bind(scope.0).fetch_one(&pool).await.unwrap();
    assert_eq!(state, ("failed".into(), "eligibility_changed".into()));
    let count: (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM character_memories WHERE user_id=$1 AND layer='mid'")
            .bind(scope.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count.0, 1);
    delete_fixture_user(&pool, scope.0).await;
}

#[tokio::test]
async fn summary_worker_invalid_sources_outputs_and_collision_are_terminal() {
    use agent_service::domain::repositories::SummaryWindowRepository;
    let _summary_test = SUMMARY_TEST_LOCK.lock().await;
    let pool = connect_test_pool(5).await;
    let (_, stopped) = tokio::sync::watch::channel(false);
    for (case, output) in [
        ("source", None),
        ("empty", Some(String::new())),
        ("oversize", Some("x".repeat(4001))),
        ("collision", Some("new summary".into())),
    ] {
        let scope = summary_test_scope(&pool).await;
        let repository = PgChatRepository::new(pool.clone());
        for number in 1..=10 {
            commit_summary_test_turn(&repository, scope, number, 1, false).await;
        }
        let window = repository
            .due_windows()
            .await
            .unwrap()
            .into_iter()
            .find(|w| w.user_id == scope.0)
            .unwrap();
        if case == "source" {
            sqlx::query("DELETE FROM chat_messages WHERE id=(SELECT id FROM chat_messages WHERE user_id=$1 LIMIT 1)")
                .bind(scope.0).execute(&pool).await.unwrap();
        }
        if case == "collision" {
            sqlx::query("INSERT INTO character_memories (id,user_id,novel_id,character_id,layer,content,importance,chapter_number,persona_source_chapter_high_water) VALUES ($1,$2,$3,$4,'mid','existing fact',6,1,1)")
                .bind(window.memory_id).bind(scope.0).bind(scope.1).bind(scope.2).execute(&pool).await.unwrap();
        }
        let summary = Arc::new(RecordingSummary {
            inputs: Mutex::new(vec![]),
            fail: false,
            output,
        });
        let handler = summary_test_handler(&pool, scope, summary.clone());
        let result = handler.recover_summary_windows(&repository, &stopped).await;
        assert_eq!(result.is_err(), case == "collision");
        if case == "collision" {
            let stored: (String,) =
                sqlx::query_as("SELECT content FROM character_memories WHERE id=$1")
                    .bind(window.memory_id)
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            assert_eq!(
                stored.0, "existing fact",
                "a fixed-ID collision cannot UPSERT private memory"
            );
            sqlx::query("UPDATE chat_turns SET summary_lease_expires_at=NOW()-INTERVAL '1 second' WHERE id=$1")
                .bind(window.id).execute(&pool).await.unwrap();
        }
        handler
            .recover_summary_windows(&repository, &stopped)
            .await
            .unwrap();
        assert_eq!(
            summary.inputs.lock().unwrap().len(),
            usize::from(case != "source")
        );
        let status: (String, String) =
            sqlx::query_as("SELECT summary_state,summary_failure_code FROM chat_turns WHERE id=$1")
                .bind(window.id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(
            status,
            match case {
                "source" => ("failed".into(), "source_invalid".into()),
                "collision" => ("unknown".into(), "dispatch_unknown".into()),
                _ => ("failed".into(), "output_invalid".into()),
            }
        );
        delete_fixture_user(&pool, scope.0).await;
    }
}

#[path = "../../../services/novel-service/tests/support/world_series_contract.rs"]
mod world_series_contract;

#[tokio::test]
async fn private_series_rules_preserve_provenance_budget_and_erasure() {
    let pool = connect_test_pool(8).await;
    let (user, source) = seed_game_rule_model(&pool, "series-contract").await;
    let other = insert_test_user(&pool, "series-contract-other").await;
    world_series_contract::run(&pool, user, other, source).await;
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    for sql in [
        "SELECT COUNT(*) FROM user_world_series WHERE user_id = $1",
        "SELECT COUNT(*) FROM user_novel_world_series WHERE user_id = $1",
        "SELECT COUNT(*) FROM series_match_decisions WHERE user_id = $1",
    ] {
        let count: i64 = sqlx::query_scalar(sql)
            .bind(user)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 0, "account erasure must remove private series rows");
    }
    delete_fixture_user(&pool, other).await;
}

#[path = "../../../services/novel-service/tests/support/community_series_contract.rs"]
mod community_series_contract;

#[tokio::test]
async fn community_series_consensus_preserves_consent_privacy_and_erasure() {
    let pool = connect_test_pool(8).await;
    let (recipient, source) = seed_game_rule_model(&pool, "community-recipient").await;
    let mut donors = Vec::new();
    for i in 0..4 {
        donors.push(insert_test_user(&pool, &format!("community-donor-{i}")).await);
    }
    let target = community_series_contract::run(&pool, recipient, &donors, source).await;
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(donors[2])
        .execute(&pool)
        .await
        .unwrap();
    let consent_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM world_series_contributions WHERE user_id = $1")
            .bind(donors[2])
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(consent_count, 0);
    use novel_service::domain::repositories::WorldSeriesRepository;
    let repo = novel_service::infrastructure::persistence::world_series_pg_repo::PgWorldSeriesRepository::new(pool.clone());
    assert!(repo
        .community_candidates(recipient, target)
        .await
        .unwrap()
        .is_empty());
    for user in donors.into_iter().chain(std::iter::once(recipient)) {
        delete_fixture_user(&pool, user).await;
    }
}

fn source_delta_at(
    from: i32,
) -> narrative_service::domain::entities::world_source::WorldSourceDelta {
    use narrative_service::domain::entities::world_source::{SourceDefinition, WorldSourceDelta};
    WorldSourceDelta {
        model_version: 1,
        checkpoint_chapter: 1,
        from_source_chapter: from,
        target_chapter: from + 1,
        characters: vec![],
        locations: vec![],
        factions: vec![],
        hard_rules: vec![],
        threads: vec![],
        character_goals: vec![],
        scheduled_events: vec![SourceDefinition {
            definition: ScheduledCanonEvent {
                id: format!("new-source-event-{}", from + 1),
                sequence: from,
                summary: "援军抵达城外".into(),
                character_ids: vec![],
                location_ids: vec!["north-tower".into()],
                faction_ids: vec![],
                death_character_ids: vec![],
                source_chapters: vec![from + 1],
            },
            source_chapters: vec![from + 1],
        }],
    }
}

fn adjacent_world_source(
    expected_turn_number: i64,
) -> narrative_service::domain::entities::world_source::WorldSourceCommand {
    narrative_service::domain::entities::world_source::WorldSourceCommand {
        expected_turn_number,
        expected_source_chapter: 2,
        target_chapter: 3,
    }
}

#[tokio::test]
async fn world_source_row_lock_wait_is_bounded_and_writes_nothing() {
    let pool = connect_test_pool(1).await;
    let states = PgWorldStateRepository::new(pool.clone());
    let command = adjacent_world_source(0);
    let delta = source_delta_at(2);
    // The inherited statement timeout must be shorter than the writer's lock bound.
    for inherited in [("0", "0"), ("1s", "2s")] {
        let (user, novel, _) = seed_world_turn(&pool).await;
        let key = Uuid::new_v4();
        let extend = || states.extend_world_source(key, user, novel, &command, &delta);
        let session = assert_bounded_lock_failure(&pool, user, novel, inherited, extend()).await;
        assert_eq!(
            states
                .confirm_source_operation(user, novel, key)
                .await
                .unwrap(),
            None
        );
        let operation = extend().await.unwrap();
        assert_eq!(operation.command, command);
        assert_eq!(operation.source_context.unlocked_through_chapter, 3);
        assert_eq!(world_writer_settings(&pool).await, session);
        delete_fixture_user(&pool, user).await;
    }
}

#[tokio::test]
async fn world_source_busy_preserves_outstanding_turn_authority() {
    use narrative_service::domain::entities::world_source::{WorldSourceError, WorldSourceReceipt};

    #[derive(Debug, Clone, Copy)]
    enum Occupancy {
        Live,
        Expired,
        Pending,
    }

    let pool = connect_test_pool(1).await;
    let scan_pool = connect_test_pool(1).await;
    let scan_guard = pending_projection_scan_guard(&scan_pool).await;
    let states = PgWorldStateRepository::new(pool.clone());
    let turns = PgWorldTurnRepository::new(pool.clone());
    let delta = source_delta_at(2);

    for reclaimed in [false, true] {
        for (terminal, expire_before_failure) in [
            (None, false),
            (None, true),
            (Some(MemoryProjectionStatus::Saved), false),
            (Some(MemoryProjectionStatus::Skipped), false),
        ] {
            let (user, novel, context) = seed_world_turn(&pool).await;
            let mut claim = world_turn_claim(user, novel);
            claim.expected_source_chapter = Some(2);
            let snapshot = || {
                sqlx::query_as::<_, (serde_json::Value, serde_json::Value, Option<bool>)>(
                    "SELECT to_jsonb(w), to_jsonb(t), t.lease_expires_at <= NOW()
                     FROM world_turns t JOIN world_states w USING (user_id, novel_id) WHERE t.id=$1",
                )
                .bind(claim.id)
                .fetch_one(&pool)
            };
            let check_busy = async |occupancy: Occupancy, attempt: i64| {
                let (clock, status, expired) = match occupancy {
                    Occupancy::Live => (0, "in_progress", Some(false)),
                    Occupancy::Expired => (0, "in_progress", Some(true)),
                    Occupancy::Pending => (1, "completed", None),
                };
                let (world, turn, lease_expired) = snapshot().await.unwrap();
                assert_eq!(turn["status"], status);
                assert_eq!(turn["expected_source_chapter"], 2);
                assert_eq!(turn["attempt"], attempt);
                assert_eq!(turn["memory_projection_status"], "pending");
                assert_eq!(lease_expired, expired);
                let state: WorldState = serde_json::from_value(world.clone()).unwrap();
                let session = state.open_world().unwrap().unwrap();
                assert_eq!(
                    (
                        session.turn_number,
                        session.context().unlocked_through_chapter
                    ),
                    (clock, 2)
                );

                let key = Uuid::new_v4();
                let command = adjacent_world_source(clock);
                let error = states
                    .extend_world_source(key, user, novel, &command, &delta)
                    .await;
                assert!(
                    matches!(error.as_ref().err().and_then(|error| error.downcast_ref::<WorldSourceError>()), Some(WorldSourceError::Busy)),
                    "source admission must be busy at {occupancy:?} on attempt {attempt}: {error:?}"
                );
                assert_eq!(
                    states
                        .confirm_source_operation(user, novel, key)
                        .await
                        .unwrap(),
                    None
                );
                assert_eq!(snapshot().await.unwrap(), (world, turn, lease_expired));
                (key, command)
            };
            let acquire = async |attempt: i64, expire: bool| {
                assert_eq!(world_turn_acquire(&turns, &claim).await, attempt);
                let blocked = check_busy(Occupancy::Live, attempt).await;
                if !expire {
                    return blocked;
                }
                sqlx::query("UPDATE world_turns SET lease_expires_at = 'epoch' WHERE id = $1")
                    .bind(claim.id)
                    .execute(&pool)
                    .await
                    .unwrap();
                // Observe the expired owner before any replacement request runs.
                check_busy(Occupancy::Expired, attempt).await
            };
            if reclaimed {
                acquire(1, true).await;
            }
            let attempt = if reclaimed { 2 } else { 1 };
            let blocked = acquire(attempt, expire_before_failure).await;
            let (key, command) = if let Some(terminal) = terminal {
                turns
                    .complete_turn(&claim, attempt, &world_turn_transition(), &context)
                    .await
                    .unwrap();
                let blocked = check_busy(Occupancy::Pending, attempt).await;
                assert!(turns
                    .finish_memory_projection(claim.id, user, novel, terminal)
                    .await
                    .unwrap());
                blocked
            } else {
                assert!(turns
                    .fail_turn(claim.id, attempt, "test_cleanup")
                    .await
                    .unwrap());
                blocked
            };
            let extend = || states.extend_world_source(key, user, novel, &command, &delta);
            let operation = extend().await.unwrap();
            let receipt = WorldSourceReceipt {
                operation_id: key,
                expected_turn_number: command.expected_turn_number,
                previous_source_chapter: 2,
                source_chapter: 3,
            };
            assert_eq!(
                states
                    .confirm_source_operation(user, novel, key)
                    .await
                    .unwrap(),
                Some(receipt)
            );
            let current = world_state_row(&pool, user, novel).await;
            let session = current.open_world().unwrap().unwrap();
            assert_eq!(session.turn_number, command.expected_turn_number);
            assert_eq!(session.context().unlocked_through_chapter, 3);
            assert_eq!(extend().await.unwrap(), operation);
            assert_eq!(world_state_row(&pool, user, novel).await, current);
            delete_fixture_user(&pool, user).await;
        }
    }
    scan_guard.rollback().await.unwrap();
}

#[tokio::test]
async fn world_source_exact_replay_keeps_history_new_turn_uses_new_source_and_erasure_cascades() {
    use narrative_service::domain::entities::world_source::{
        WorldSourceCommand, WorldSourceError, WorldSourceReceipt,
    };
    let pool = connect_test_pool(5).await;
    let (user, novel, context) = seed_world_turn(&pool).await;
    let states = PgWorldStateRepository::new(pool.clone());
    let turns = PgWorldTurnRepository::new(pool.clone());
    let old_claim = world_turn_claim(user, novel);
    let attempt = world_turn_acquire(&turns, &old_claim).await;
    let old_result = turns
        .complete_turn(&old_claim, attempt, &world_turn_transition(), &context)
        .await
        .unwrap();
    let command = WorldSourceCommand {
        expected_turn_number: 1,
        expected_source_chapter: 2,
        target_chapter: 3,
    };
    let key = Uuid::new_v4();
    let blocked = states
        .extend_world_source(key, user, novel, &command, &source_delta_at(2))
        .await
        .unwrap_err();
    assert!(matches!(
        blocked.downcast_ref::<WorldSourceError>(),
        Some(WorldSourceError::Busy)
    ));
    assert_eq!(
        states
            .confirm_source_operation(user, novel, key)
            .await
            .unwrap(),
        None
    );
    turns
        .finish_memory_projection(old_claim.id, user, novel, MemoryProjectionStatus::Saved)
        .await
        .unwrap();
    let before = states.get_or_create(user, novel).await.unwrap();
    let op = states
        .extend_world_source(key, user, novel, &command, &source_delta_at(2))
        .await
        .unwrap();
    let receipt = WorldSourceReceipt {
        operation_id: key,
        expected_turn_number: 1,
        previous_source_chapter: 2,
        source_chapter: 3,
    };
    assert_eq!(
        states
            .confirm_source_operation(user, novel, key)
            .await
            .unwrap(),
        Some(receipt.clone())
    );
    let current = states.get_or_create(user, novel).await.unwrap();
    let session = current.open_world().unwrap().unwrap();
    assert_eq!(session.entry_context, context);
    assert_eq!(session.turn_number, 1);
    assert_eq!(session.world_time, 1);
    assert_eq!(session.context().unlocked_through_chapter, 3);
    assert_eq!(
        session.canonical_events[0],
        before.open_world().unwrap().unwrap().canonical_events[0]
    );
    assert_eq!(
        current.player_entity().unwrap(),
        before.player_entity().unwrap()
    );
    assert!(matches!(
        turns
            .begin_turn(&world_turn_claim_at(user, novel, 1))
            .await
            .unwrap(),
        BeginWorldTurn::Stale
    ));
    let mut modern = world_turn_claim_at(user, novel, 1);
    modern.expected_source_chapter = Some(3);
    let attempt = world_turn_acquire(&turns, &modern).await;
    turns
        .complete_turn(
            &modern,
            attempt,
            &world_turn_transition(),
            session.context(),
        )
        .await
        .unwrap();
    turns
        .finish_memory_projection(modern.id, user, novel, MemoryProjectionStatus::Saved)
        .await
        .unwrap();
    let after = states.get_or_create(user, novel).await.unwrap();
    assert_eq!(
        after.open_world().unwrap().unwrap().canonical_events[1].status,
        CanonicalEventStatus::Occurred
    );
    let replay = states
        .extend_world_source(key, user, novel, &command, &source_delta_at(2))
        .await
        .unwrap();
    assert_eq!(replay, op);
    let read_only_pool = PgPoolOptions::new()
        .after_connect(|connection, _| {
            Box::pin(async move {
                sqlx::query("SET default_transaction_read_only = on")
                    .execute(connection)
                    .await?;
                Ok(())
            })
        })
        .connect(&db_url())
        .await
        .unwrap();
    let reader = PgWorldStateRepository::new(read_only_pool);
    assert_eq!(
        reader
            .confirm_source_operation(user, novel, key)
            .await
            .unwrap(),
        Some(receipt)
    );
    for (user, novel, key) in [
        (Uuid::new_v4(), novel, key),
        (user, Uuid::new_v4(), key),
        (user, novel, Uuid::new_v4()),
    ] {
        assert_eq!(
            reader
                .confirm_source_operation(user, novel, key)
                .await
                .unwrap(),
            None
        );
    }
    assert_eq!(reader.get(user, novel).await.unwrap(), Some(after.clone()));
    assert_eq!(states.get_or_create(user, novel).await.unwrap(), after);
    match turns.begin_turn(&old_claim).await.unwrap() {
        BeginWorldTurn::Completed { result, .. } => assert_eq!(*result, old_result),
        result => panic!("old completed claim lost replay: {result:?}"),
    }
    assert_eq!(
        turns.journal(user, novel, 10).await.unwrap()[1].expected_source_chapter,
        Some(3)
    );
    let wrong = WorldSourceCommand {
        expected_turn_number: 2,
        ..command
    };
    assert!(matches!(
        states
            .extend_world_source(key, user, novel, &wrong, &source_delta_at(2))
            .await
            .unwrap_err()
            .downcast_ref::<WorldSourceError>(),
        Some(WorldSourceError::KeyConflict)
    ));
    use futures::TryStreamExt;
    use narrative_service::domain::ports::AccountExportPort;
    let exported =
        narrative_service::infrastructure::persistence::account_export::PgAccountExport::new(
            pool.clone(),
        )
        .export_user(user)
        .try_collect::<Vec<_>>()
        .await
        .unwrap();
    assert!(exported
        .iter()
        .any(|record| record.kind == "world_source_operation"
            && record.data["id"] == key.to_string()));
    sqlx::query("DELETE FROM world_states WHERE user_id=$1 AND novel_id=$2")
        .bind(user)
        .bind(novel)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(reader.get(user, novel).await.unwrap(), None);
    assert_eq!(
        reader
            .confirm_source_operation(user, novel, key)
            .await
            .unwrap(),
        None
    );
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM world_source_operations WHERE id=$1")
        .bind(key)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
    delete_fixture_user(&pool, user).await;
}

#[tokio::test]
async fn world_source_completion_reclaim_and_supersession_share_world_first_lock_order() {
    use narrative_service::domain::entities::world_source::{WorldSourceCommand, WorldSourceError};
    let pool = connect_test_pool(8).await;
    for mode in ["complete", "reclaim", "supersede"] {
        let (user, novel, context) = seed_world_turn(&pool).await;
        let turns = PgWorldTurnRepository::new(pool.clone());
        let claim = world_turn_claim(user, novel);
        let attempt = world_turn_acquire(&turns, &claim).await;
        if mode != "complete" {
            sqlx::query(
                "UPDATE world_turns SET lease_expires_at=NOW()-INTERVAL '1 second' WHERE id=$1",
            )
            .bind(claim.id)
            .execute(&pool)
            .await
            .unwrap();
        }
        let mut guard = pool.begin().await.unwrap();
        sqlx::query("SELECT 1 FROM world_states WHERE user_id=$1 AND novel_id=$2 FOR UPDATE")
            .bind(user)
            .bind(novel)
            .execute(&mut *guard)
            .await
            .unwrap();
        let barrier = Arc::new(tokio::sync::Barrier::new(3));
        let gate = barrier.clone();
        let p = pool.clone();
        let source = tokio::spawn(async move {
            gate.wait().await;
            PgWorldStateRepository::new(p)
                .extend_world_source(
                    Uuid::new_v4(),
                    user,
                    novel,
                    &WorldSourceCommand {
                        expected_turn_number: 0,
                        expected_source_chapter: 2,
                        target_chapter: 3,
                    },
                    &source_delta_at(2),
                )
                .await
        });
        let gate = barrier.clone();
        let p = pool.clone();
        let old_id = claim.id;
        let writer = tokio::spawn(async move {
            gate.wait().await;
            let turns = PgWorldTurnRepository::new(p);
            if mode == "complete" {
                turns
                    .complete_turn(&claim, attempt, &world_turn_transition(), &context)
                    .await
                    .unwrap();
            } else {
                let candidate = if mode == "reclaim" {
                    claim
                } else {
                    world_turn_claim(user, novel)
                };
                assert!(matches!(
                    turns.begin_turn(&candidate).await.unwrap(),
                    BeginWorldTurn::Acquired { .. }
                ));
            }
        });
        barrier.wait().await;
        guard.commit().await.unwrap();
        let rejected = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            writer.await.unwrap();
            source.await.unwrap().unwrap_err()
        })
        .await
        .expect("mixed authority writers must not deadlock");
        assert!(matches!(
            rejected.downcast_ref::<WorldSourceError>(),
            Some(WorldSourceError::Busy)
        ));
        if mode == "supersede" {
            let failure: Option<String> =
                sqlx::query_scalar("SELECT failure_code FROM world_turns WHERE id=$1")
                    .bind(old_id)
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            assert_eq!(failure.as_deref(), Some("superseded"));
        }
        delete_fixture_user(&pool, user).await;
    }
}

async fn source_race_pool(name: &str) -> PgPool {
    PgPoolOptions::new()
        .max_connections(2)
        .connect_with(
            db_url()
                .parse::<sqlx::postgres::PgConnectOptions>()
                .unwrap()
                .application_name(name),
        )
        .await
        .unwrap()
}

async fn source_wait_for_database_lock(observer: &PgPool, name: &str) {
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            let waiting:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE application_name=$1 AND wait_event_type='Lock')")
                .bind(name).fetch_one(observer).await.unwrap();
            if waiting {break;}
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }).await.expect("first writer must actually be waiting on the held world authority");
}

async fn hold_source_race_authority(
    pool: &PgPool,
    user: Uuid,
    novel: Uuid,
) -> sqlx::Transaction<'_, sqlx::Postgres> {
    let mut guard = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM world_states WHERE user_id=$1 AND novel_id=$2 FOR UPDATE")
        .bind(user)
        .bind(novel)
        .execute(&mut *guard)
        .await
        .unwrap();
    guard
}

async fn queue_source_race_writers(
    pool: &PgPool,
    first: &str,
    second: &str,
    release_second: &tokio::sync::Semaphore,
) {
    source_wait_for_database_lock(pool, first).await;
    release_second.add_permits(1);
    source_wait_for_database_lock(pool, second).await;
}

#[tokio::test]
async fn world_source_deterministic_database_queue_proves_both_admission_reservation_orders() {
    use narrative_service::domain::entities::world_source::{WorldSourceCommand, WorldSourceError};
    let pool = connect_test_pool(4).await;
    let source_expectations = [
        (None, true, false),
        (Some(1), false, false),
        (Some(2), true, false),
        (Some(3), false, true),
        (Some(4), false, false),
    ];
    let histories = [true, false].into_iter().flat_map(|source_first| {
        [0, 1].into_iter().flat_map(move |expected_turn| {
            source_expectations.into_iter().map(
                move |(expected_source, turn_first_grants, source_first_grants)| {
                    let grants = if source_first {
                        source_first_grants
                    } else {
                        turn_first_grants
                    };
                    (
                        source_first,
                        expected_turn,
                        expected_source,
                        expected_turn == 0 && grants,
                    )
                },
            )
        })
    });
    let (mut acquired, mut stale, mut admitted, mut busy, mut both) = (0, 0, 0, 0, 0);
    for (source_first, expected_turn, expected_source, should_grant) in histories {
        let (user, novel, _) = seed_world_turn(&pool).await;
        let source_name = format!("nw467-source-{}", Uuid::new_v4());
        let turn_name = format!("nw467-turn-{}", Uuid::new_v4());
        let source_pool = source_race_pool(&source_name).await;
        let turn_pool = source_race_pool(&turn_name).await;
        let guard = hold_source_race_authority(&pool, user, novel).await;
        let source_gate = Arc::new(tokio::sync::Semaphore::new(usize::from(source_first)));
        let turn_gate = Arc::new(tokio::sync::Semaphore::new(usize::from(!source_first)));
        let operation_id = Uuid::new_v4();
        let command = WorldSourceCommand {
            expected_turn_number: 0,
            expected_source_chapter: 2,
            target_chapter: 3,
        };
        let request = command.clone();
        let gate = source_gate.clone();
        let source = tokio::spawn(async move {
            gate.acquire().await.unwrap().forget();
            PgWorldStateRepository::new(source_pool)
                .extend_world_source(operation_id, user, novel, &request, &source_delta_at(2))
                .await
        });
        let mut claim = world_turn_claim_at(user, novel, expected_turn);
        claim.expected_source_chapter = expected_source;
        let submitted = claim.clone();
        let gate = turn_gate.clone();
        let turn = tokio::spawn(async move {
            gate.acquire().await.unwrap().forget();
            PgWorldTurnRepository::new(turn_pool)
                .begin_turn(&submitted)
                .await
        });
        let (first, second, release_second) = if source_first {
            (&source_name, &turn_name, &turn_gate)
        } else {
            (&turn_name, &source_name, &source_gate)
        };
        queue_source_race_writers(&pool, first, second, release_second).await;
        guard.commit().await.unwrap();
        let (source, turn) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            (source.await.unwrap(), turn.await.unwrap().unwrap())
        })
        .await
        .expect("both exact database queue orders must finish");
        let should_admit = source_first || !should_grant;
        let history = (source_first, expected_turn, expected_source);
        match (should_grant, turn) {
            (
                true,
                BeginWorldTurn::Acquired {
                    claim: granted,
                    attempt,
                },
            ) => {
                assert_eq!((*granted, attempt), (claim.clone(), 1), "{history:?}");
                acquired += 1;
            }
            (false, BeginWorldTurn::Stale) => stale += 1,
            (_, wrong) => panic!("unexpected reservation {wrong:?} for {history:?}"),
        }
        if should_admit {
            let operation = source.unwrap();
            assert_eq!(operation.operation_id, operation_id, "{history:?}");
            assert_eq!((operation.user_id, operation.novel_id), (user, novel));
            assert_eq!(operation.command, command);
            admitted += 1;
            both += usize::from(should_grant);
        } else {
            assert!(
                matches!(
                    source.unwrap_err().downcast_ref::<WorldSourceError>(),
                    Some(WorldSourceError::Busy)
                ),
                "{history:?}"
            );
            busy += 1;
        }

        let operations: Vec<(Uuid, i64, i32, i32)> = sqlx::query_as(
            "SELECT id, expected_turn_number, previous_source_chapter, source_chapter
             FROM world_source_operations WHERE user_id=$1 AND novel_id=$2",
        )
        .bind(user)
        .bind(novel)
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            operations,
            should_admit.then_some((operation_id, 0, 2, 3)).as_slice(),
            "{history:?}",
        );
        let turns: Vec<(Uuid, i64, Option<i32>, String, i64)> = sqlx::query_as(
            "SELECT id, expected_turn_number, expected_source_chapter, status, attempt
             FROM world_turns WHERE user_id=$1 AND novel_id=$2",
        )
        .bind(user)
        .bind(novel)
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            turns,
            should_grant
                .then_some((
                    claim.id,
                    expected_turn,
                    expected_source,
                    "in_progress".into(),
                    1
                ))
                .as_slice(),
            "{history:?}",
        );
        let state = PgWorldStateRepository::new(pool.clone())
            .get(user, novel)
            .await
            .unwrap()
            .unwrap();
        let session = state.open_world().unwrap().unwrap();
        assert_eq!(
            session.context().unlocked_through_chapter,
            if should_admit { 3 } else { 2 },
            "{history:?}"
        );
        assert_eq!(
            session.source_context.is_some(),
            should_admit,
            "{history:?}"
        );
        assert_eq!(session.turn_number, 0, "{history:?}");
        delete_fixture_user(&pool, user).await;
    }
    assert_eq!((acquired, stale, admitted, busy, both), (3, 17, 18, 2, 1));
}

#[tokio::test]
async fn world_source_complete_and_expired_reclaim_database_queue_has_no_reverse_order_deadlock() {
    let pool = connect_test_pool(4).await;
    for reclaim_first in [true, false] {
        let (user, novel, context) = seed_world_turn(&pool).await;
        let claim = world_turn_claim(user, novel);
        let turns = PgWorldTurnRepository::new(pool.clone());
        let attempt = world_turn_acquire(&turns, &claim).await;
        sqlx::query(
            "UPDATE world_turns SET lease_expires_at=NOW()-INTERVAL '1 second' WHERE id=$1",
        )
        .bind(claim.id)
        .execute(&pool)
        .await
        .unwrap();
        let reclaim_name = format!("nw467-reclaim-{}", Uuid::new_v4());
        let complete_name = format!("nw467-complete-{}", Uuid::new_v4());
        let reclaim_pool = source_race_pool(&reclaim_name).await;
        let complete_pool = source_race_pool(&complete_name).await;
        let guard = hold_source_race_authority(&pool, user, novel).await;
        let reclaim_gate = Arc::new(tokio::sync::Semaphore::new(usize::from(reclaim_first)));
        let complete_gate = Arc::new(tokio::sync::Semaphore::new(usize::from(!reclaim_first)));
        let gate = reclaim_gate.clone();
        let old = claim.clone();
        let reclaim = tokio::spawn(async move {
            gate.acquire().await.unwrap().forget();
            PgWorldTurnRepository::new(reclaim_pool)
                .begin_turn(&old)
                .await
        });
        let gate = complete_gate.clone();
        let complete = tokio::spawn(async move {
            gate.acquire().await.unwrap().forget();
            PgWorldTurnRepository::new(complete_pool)
                .complete_turn(&claim, attempt, &world_turn_transition(), &context)
                .await
        });
        let (first, second, release_second) = if reclaim_first {
            (&reclaim_name, &complete_name, &complete_gate)
        } else {
            (&complete_name, &reclaim_name, &reclaim_gate)
        };
        queue_source_race_writers(&pool, first, second, release_second).await;
        guard.commit().await.unwrap();
        let (reclaim, complete) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            (reclaim.await.unwrap().unwrap(), complete.await.unwrap())
        })
        .await
        .expect("world-first completion/reclaim must not deadlock");
        assert!(matches!(
            reclaim,
            BeginWorldTurn::Acquired { attempt: 2, .. }
        ));
        let error = complete.unwrap_err();
        if let Some(sqlx::Error::Database(database)) = error.downcast_ref::<sqlx::Error>() {
            assert_ne!(database.code().as_deref(), Some("40P01"));
        }
        assert!(
            error.to_string().contains("turn.status ==")
                || error.to_string().contains("turn.attempt =="),
            "{error:?}"
        );
        delete_fixture_user(&pool, user).await;
    }
}

#[derive(Default)]
struct ScriptedCanonLlm {
    replies: Vec<Option<String>>,
    prompts: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl LlmPort for ScriptedCanonLlm {
    async fn chat_json(&self, _: Uuid, task: NovelLlmTask, prompt: &str) -> anyhow::Result<String> {
        assert!(matches!(task, NovelLlmTask::CanonExtraction));
        let mut prompts = self.prompts.lock().unwrap();
        let reply = self.replies.get(prompts.len()).cloned().flatten();
        prompts.push(prompt.into());
        reply.ok_or_else(|| anyhow::anyhow!("synthetic canon provider is unavailable"))
    }
}

const PROMPT_UPGRADE_TITLE: &str = "Prompt upgrade novel";
const PROMPT_UPGRADE_SOURCE: &str = "Vey breaks the seal. The letter names the heir.";

fn prompt_upgrade_evidence(excerpt: &str) -> ExtractedEvidence {
    ExtractedEvidence {
        excerpt: excerpt.into(),
        confidence: 0.9,
    }
}

fn prompt_upgrade_extraction() -> ChunkExtraction {
    let event = |summary: &str, caused_by: Vec<usize>| ExtractedEvent {
        summary: summary.into(),
        caused_by,
        locations: vec![],
        characters: vec!["Vey".into()],
        factions: vec![],
        evidence: prompt_upgrade_evidence(summary),
    };
    ChunkExtraction {
        arc: ExtractedArc {
            key: "sealed-letter".into(),
            title: "The sealed letter".into(),
            summary: "Vey opens a letter that names an heir.".into(),
            evidence: prompt_upgrade_evidence(PROMPT_UPGRADE_SOURCE),
        },
        events: vec![
            event("Vey breaks the seal.", vec![]),
            event("The letter names the heir.", vec![0]),
        ],
        locations: vec![],
        factions: vec![],
        world_rules: vec![],
        character_goals: vec![],
        character_states: vec![ExtractedState {
            name: "Vey".into(),
            state: "Vey holds the opened letter.".into(),
            evidence: prompt_upgrade_evidence("Vey breaks the seal."),
        }],
        relationships: vec![],
        deaths: vec![],
        threads: vec![],
        ending: Some(ExtractedEnding {
            summary: "The letter names the heir.".into(),
            faction_states: vec![],
            location_states: vec![],
            evidence: prompt_upgrade_evidence("The letter names the heir."),
        }),
    }
}

/// Seed a failed enriched import whose next claim goes straight to Canon.
async fn seed_enriched_canon_import(
    pool: &PgPool,
    label: &str,
) -> (Uuid, Uuid, Vec<Character>, CanonSourceChunk) {
    let user_id = insert_test_user(pool, label).await;
    let novel_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO novels (id, user_id, title, world_summary, genre, total_chapters, status) \
         VALUES ($1, $2, $3, 'world', 'genre', 1, 'error'::novel_status)",
    )
    .bind(novel_id)
    .bind(user_id)
    .bind(PROMPT_UPGRADE_TITLE)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO chapters (novel_id, chapter_number, content) VALUES ($1, 1, $2)")
        .bind(novel_id)
        .bind(PROMPT_UPGRADE_SOURCE)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO characters (novel_id, name, first_appearance_chapter) VALUES ($1, 'Vey', 1)",
    )
    .bind(novel_id)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO novel_import_jobs (novel_id, stage, status, attempt, failure_code) \
         VALUES ($1, 'enriched', 'failed', 0, 'canon_analysis_failed')",
    )
    .bind(novel_id)
    .execute(pool)
    .await
    .unwrap();
    let characters = CharacterPgRepository::new(pool.clone())
        .find_by_novel(novel_id)
        .await
        .unwrap();
    let chapters = ChapterPgRepository::new(pool.clone())
        .find_by_novel(novel_id)
        .await
        .unwrap();
    let chunk = canon_story_extractor::build_scan_plan(&chapters)
        .unwrap()
        .pop()
        .unwrap();
    (user_id, novel_id, characters, chunk)
}

async fn seed_prompt_checkpoint(
    pool: &PgPool,
    novel_id: Uuid,
    prompt_version: &str,
    source_content: &str,
    extraction_json: &str,
) {
    sqlx::query(
        "INSERT INTO canon_extraction_checkpoints ( \
             novel_id, model_version, prompt_version, chapter_number, chunk_index, \
             is_final, source_content, extraction \
         ) VALUES ($1, 1, $2, 1, 0, TRUE, $3, $4::text::jsonb)",
    )
    .bind(novel_id)
    .bind(prompt_version)
    .bind(source_content)
    .bind(extraction_json)
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn canon_prompt_upgrade_keeps_existing_canon_and_ignores_old_checkpoints() {
    let pool = connect_test_pool(4).await;
    let old_chunk = "canon-chunk-v12";
    let old_grouping = "canon-event-grouping-v5";
    let old_model = "canon-chunk-v12+event-grouping-v5";
    let chunk_version = canon_story_extractor::CANON_CHUNK_PROMPT_VERSION;
    let grouping_version = canon_story_extractor::CANON_EVENT_SELECTION_PROMPT_VERSION;
    assert_ne!(chunk_version, old_chunk);
    assert_ne!(grouping_version, old_grouping);
    assert_ne!(
        canon_story_extractor::CANON_EXTRACTION_PROMPT_VERSION,
        old_model
    );

    // (stored old Canon, chunk checkpoint version, grouping checkpoint
    // version, expected provider calls, expected terminal job status)
    let cases = [
        (true, None, None, 0, "completed"),
        (false, Some(old_chunk), Some(old_grouping), 1, "failed"),
        (false, Some(chunk_version), Some(old_grouping), 1, "failed"),
        // Control: current checkpoints resume without a provider call.
        (
            false,
            Some(chunk_version),
            Some(grouping_version),
            0,
            "completed",
        ),
    ];
    for (position, (existing_canon, chunk_checkpoint, grouping_checkpoint, calls, terminal)) in
        cases.into_iter().enumerate()
    {
        let (user_id, novel_id, characters, chunk) =
            seed_enriched_canon_import(&pool, &format!("canon-prompt-upgrade-{position}")).await;
        let chunk_json = serde_json::to_string(&prompt_upgrade_extraction()).unwrap();
        let mut parsed = canon_story_extractor::parse_chunk(&chunk_json, &chunk).unwrap();
        canon_story_extractor::canonicalize_character_references(&mut parsed, &characters).unwrap();
        let extracted = vec![(chunk.clone(), parsed)];
        let existing_model = existing_canon.then(|| {
            let mut model =
                canon_story_extractor::assemble_model(novel_id, 1, &extracted, &characters)
                    .unwrap();
            model.prompt_version = old_model.into();
            model
        });
        if let Some(model) = &existing_model {
            sqlx::query(
                "INSERT INTO canon_story_models \
                     (id, novel_id, model_version, schema_version, prompt_version, content) \
                 VALUES ($1, $2, 1, $3, $4, $5::text::jsonb)",
            )
            .bind(model.id)
            .bind(novel_id)
            .bind(model.schema_version)
            .bind(&model.prompt_version)
            .bind(serde_json::to_string(&model.content).unwrap())
            .execute(&pool)
            .await
            .unwrap();
        }
        if let Some(version) = chunk_checkpoint {
            seed_prompt_checkpoint(&pool, novel_id, version, &chunk.content, &chunk_json).await;
        }
        if let Some(version) = grouping_checkpoint {
            let prompt = canon_story_extractor::build_event_selection_prompt(
                PROMPT_UPGRADE_TITLE,
                &extracted,
            )
            .unwrap();
            seed_prompt_checkpoint(&pool, novel_id, version, &prompt, r#"{"groups":[[0,1]]}"#)
                .await;
        }

        let snapshot = || {
            sqlx::query_as::<_, (Uuid, i32, i32, String, String)>(
                "SELECT id, model_version, schema_version, prompt_version, content::text \
                 FROM canon_story_models WHERE novel_id = $1",
            )
            .bind(novel_id)
            .fetch_all(&pool)
        };
        let before = snapshot().await.unwrap();

        let llm = Arc::new(ScriptedCanonLlm::default());
        let mut handler = blocking_import_handler(&pool, None);
        Arc::get_mut(&mut handler).unwrap().llm = llm.clone();
        handler.retry_import(user_id, novel_id).await.unwrap();
        let state = poll_import_state(&pool, novel_id, |state| {
            matches!(state.2.as_str(), "completed" | "failed")
        })
        .await;
        assert_eq!(state.2, terminal, "case {position}");
        assert_eq!(llm.prompts.lock().unwrap().len(), calls, "case {position}");

        let stored = snapshot().await.unwrap();
        match &existing_model {
            // Existing Canon is neither re-extracted nor rewritten: identity,
            // versions, and stored content are byte-for-byte unchanged.
            Some(model) => {
                assert_eq!(before.len(), 1);
                assert_eq!(
                    (&before[0].0, before[0].1, &before[0].3),
                    (&model.id, 1, &old_model.to_owned())
                );
                assert_eq!(before[0].2, model.schema_version);
                assert_eq!(
                    serde_json::from_str::<serde_json::Value>(&before[0].4).unwrap(),
                    // Parse the inserted text too, so f32 confidences compare
                    // through the same decimal representation.
                    serde_json::from_str::<serde_json::Value>(
                        &serde_json::to_string(&model.content).unwrap()
                    )
                    .unwrap()
                );
                assert_eq!(stored, before);
            }
            None if terminal == "completed" => assert_eq!(
                stored.iter().map(|row| row.3.as_str()).collect::<Vec<_>>(),
                [canon_story_extractor::CANON_EXTRACTION_PROMPT_VERSION]
            ),
            None => assert!(stored.is_empty(), "case {position}"),
        }
        delete_fixture_user(&pool, user_id).await;
    }
}

#[tokio::test]
async fn canon_current_checkpoint_recovery_replaces_invalid_evidence_and_resumes() {
    let pool = connect_test_pool(4).await;
    let canon = PgCanonStoryModelRepository::new(pool.clone());
    let chunk_version = canon_story_extractor::CANON_CHUNK_PROMPT_VERSION;
    let grouping_version = canon_story_extractor::CANON_EVENT_SELECTION_PROMPT_VERSION;
    let valid_grouping = r#"{"groups":[[0,1]]}"#;

    for (invalid_chunk, invalid_grouping) in
        [(true, true), (true, false), (false, true), (false, false)]
    {
        let case = format!("canon-current-checkpoint-{invalid_chunk}-{invalid_grouping}");
        let (user_id, novel_id, characters, chunk) = seed_enriched_canon_import(&pool, &case).await;
        let chunk_prompt =
            canon_story_extractor::build_prompt(PROMPT_UPGRADE_TITLE, &chunk, &characters).unwrap();
        let valid_extraction = prompt_upgrade_extraction();
        let fresh_chunk = serde_json::to_string(&valid_extraction).unwrap();
        let grouping_prompt = canon_story_extractor::build_event_selection_prompt(
            PROMPT_UPGRADE_TITLE,
            &[(chunk.clone(), valid_extraction.clone())],
        )
        .unwrap();
        let mut stored_chunk = valid_extraction;
        if invalid_chunk {
            // Arc evidence is outside the grouping input, so the key stays the same.
            stored_chunk.arc.evidence.excerpt = "The king orders the gates closed.".into();
        }
        seed_prompt_checkpoint(
            &pool,
            novel_id,
            chunk_version,
            &chunk.content,
            &serde_json::to_string(&stored_chunk).unwrap(),
        )
        .await;
        seed_prompt_checkpoint(
            &pool,
            novel_id,
            grouping_version,
            &grouping_prompt,
            if invalid_grouping {
                r#"{"groups":[[2]]}"#
            } else {
                valid_grouping
            },
        )
        .await;

        let fail_grouping_once = invalid_chunk && invalid_grouping;
        let mut replies = Vec::new();
        let mut expected = Vec::new();
        if invalid_chunk {
            replies.push(Some(fresh_chunk.clone()));
            expected.push(chunk_prompt.as_str());
        }
        if invalid_grouping {
            if fail_grouping_once {
                replies.push(None);
            }
            replies.push(Some(valid_grouping.into()));
            expected.push(grouping_prompt.as_str());
        }

        let llm = Arc::new(ScriptedCanonLlm {
            replies,
            prompts: Mutex::default(),
        });
        let mut handler = blocking_import_handler(&pool, None);
        Arc::get_mut(&mut handler).unwrap().llm = llm.clone();
        let terminal = |state: &(String, String, String, Option<String>, i64)| {
            matches!(state.2.as_str(), "failed" | "completed")
        };
        handler.retry_import(user_id, novel_id).await.unwrap();
        let mut state = poll_import_state(&pool, novel_id, terminal).await;
        assert_eq!(*llm.prompts.lock().unwrap(), expected, "{case}");
        if fail_grouping_once {
            assert_eq!(
                state,
                (
                    "error".into(),
                    "enriched".into(),
                    "failed".into(),
                    Some("canon_provider_failed".into()),
                    1
                )
            );
            assert!(canon.find_latest(novel_id).await.unwrap().is_none());
            let saved = canon
                .find_import_checkpoint(novel_id, 1, chunk_version, 1, 0, &chunk.content)
                .await
                .unwrap()
                .unwrap();
            let json = |raw: &str| serde_json::from_str::<serde_json::Value>(raw).unwrap();
            assert_eq!(
                json(&saved),
                json(&fresh_chunk),
                "repaired chunk must survive the grouping failure"
            );

            handler.retry_import(user_id, novel_id).await.unwrap();
            state = poll_import_state(&pool, novel_id, terminal).await;
            expected.push(grouping_prompt.as_str());
            assert_eq!(*llm.prompts.lock().unwrap(), expected, "{case} after retry");
        }
        assert_eq!(
            state,
            (
                "ready".into(),
                "completed".into(),
                "completed".into(),
                None,
                1
            ),
            "{case}"
        );
        let model = canon.find_latest(novel_id).await.unwrap().unwrap();
        assert_eq!(model.model_version, 1);
        assert_eq!(
            model.prompt_version,
            canon_story_extractor::CANON_EXTRACTION_PROMPT_VERSION
        );
        assert_eq!(model.content.events.len(), 1);
        assert_eq!(model.content.events[0].character_ids, [characters[0].id]);
        let source = [SourceCitation {
            chapter_number: 1,
            excerpt: PROMPT_UPGRADE_SOURCE.into(),
        }];
        assert_eq!(model.content.events[0].evidence.provenance, source);
        assert_eq!(model.content.arcs[0].evidence.provenance, source);

        let remaining: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM canon_extraction_checkpoints WHERE novel_id = $1",
        )
        .bind(novel_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(remaining, 0, "{case}");
        delete_fixture_user(&pool, user_id).await;
    }
}
