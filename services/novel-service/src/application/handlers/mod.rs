use anyhow::Result;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use futures::{stream, StreamExt};
use serde::{de::DeserializeOwned, Serialize};
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet, VecDeque},
    future::Future,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use tokio::sync::{watch, OwnedSemaphorePermit, Semaphore};
use tracing::{error, info, warn, Instrument};
use uuid::Uuid;

use crate::application::commands::ImportNovelCommand;
use crate::application::{stop_requested, wake_unless_stopped};
use crate::domain::entities::{
    chapter::{chapters_are_importable, Chapter},
    character::Character,
    game_rule_template::{
        supported_novel_prompt_version, GameRuleTemplate, BASIC_GAME_RULE_PROMPT_VERSION,
    },
    novel::Novel,
};
use crate::domain::ports::{
    DocumentTextExtractor, ImagePort, LlmOutputTruncated, LlmPort, LlmProviderFailure,
    LlmProviderFailureKind, NovelLlmTask, PrivacyCleanupPort, SourceFileStorage, TextTranslator,
};
use crate::domain::repositories::{
    BeginChapterTranslation, BeginGameRuleGeneration, CanonExtractionCheckpoint,
    CanonStoryModelRepository, ChapterRepository, ChapterTranslationKey,
    ChapterTranslationRepository, CharacterRelationshipRecord, CharacterRepository, ImportClaim,
    LoreExcerpt, NovelRepository, ReadingProgressRecord, ReadingProgressRepository,
    SourceFileDeletionRepository, IMPORT_BUDGET_EXHAUSTED_MESSAGE, MAX_IMPORT_ATTEMPTS,
};
use crate::domain::services::{
    canon_story_context::{
        build_character_canon_grounding, build_source_relationship_graph, build_world_source_delta,
        CharacterCanonGrounding, SourceRelationshipGraph, WorldSourceDelta,
        MAX_GROUNDING_SOURCE_CHAPTERS,
    },
    canon_story_extractor, chapter_boundary_detector, game_rule_generator, node_detector,
};
use crate::domain::services::{
    character_extractor::{
        build_chunk_extraction_prompt, build_extraction_prompt,
        build_representative_sample_and_source_bytes, build_scan_plan, chunk_response_schema,
        count_scan_chunks, first_appearances, json_object_payload, merge_extractions,
        needs_chunk_scan, source_name_offset, summary_response_schema, validate_chunk_extraction,
        validate_extraction, ChunkExtractionResult, ExtractionResult, ScanChunk,
        CHARACTER_CHUNK_SCHEMA_VERSION, CHARACTER_SUMMARY_SCHEMA_VERSION, MAX_WORLD_SUMMARY_CHARS,
    },
    novel_parser::NovelParserService,
};
use crate::domain::value_objects::{
    AvatarStatus, CharacterRole, DeviationMode, ImportStage, NovelStatus, ReaderIdentityType,
};

pub struct NovelCommandHandler {
    pub novel_repo: Arc<dyn NovelRepository>,
    pub chapter_repo: Arc<dyn ChapterRepository>,
    pub character_repo: Arc<dyn CharacterRepository>,
    pub canon_repo: Arc<dyn CanonStoryModelRepository>,
    pub llm: Arc<dyn LlmPort>,
    pub image_client: Arc<dyn ImagePort>,
    pub privacy_cleanup: Arc<dyn PrivacyCleanupPort>,
    pub source_storage: Option<Arc<dyn SourceFileStorage>>,
    pub source_deletions: Arc<dyn SourceFileDeletionRepository>,
    pub document_extractor: Arc<dyn DocumentTextExtractor>,
    pub acceptance_permits: Arc<Semaphore>,
    pub import_permits: Arc<Semaphore>,
    pub active_import_users: Arc<Mutex<HashSet<Uuid>>>,
}

pub const MAX_BATCH_IMPORTS: usize = 5;

struct ImportAdmission {
    _permit: OwnedSemaphorePermit,
    active_users: Arc<Mutex<HashSet<Uuid>>>,
    user_id: Uuid,
}

struct PreparedImport {
    novel: Novel,
    chapters: Vec<Chapter>,
    source_bytes: Option<bytes::Bytes>,
}

impl Drop for ImportAdmission {
    fn drop(&mut self) {
        if let Ok(mut users) = self.active_users.lock() {
            users.remove(&self.user_id);
        }
    }
}

fn try_import_admission(
    permits: &Arc<Semaphore>,
    active_users: &Arc<Mutex<HashSet<Uuid>>>,
    user_id: Uuid,
) -> std::result::Result<ImportAdmission, ImportCapacityUnavailable> {
    let permit = permits
        .clone()
        .try_acquire_owned()
        .map_err(|_| ImportCapacityUnavailable)?;
    let mut users = active_users.lock().map_err(|_| ImportCapacityUnavailable)?;
    if !users.insert(user_id) {
        return Err(ImportCapacityUnavailable);
    }
    drop(users);
    Ok(ImportAdmission {
        _permit: permit,
        active_users: active_users.clone(),
        user_id,
    })
}

async fn validated_json<T>(
    llm: &dyn LlmPort,
    budget: &ImportLlmDispatchBudget,
    user_id: Uuid,
    task: NovelLlmTask,
    prompt: &str,
    schema: Option<(&str, &serde_json::Value)>,
    validate: impl Fn(&T) -> Result<()>,
) -> Result<T>
where
    T: DeserializeOwned,
{
    let mut current_prompt = Cow::Borrowed(prompt);
    let mut attempt = 1;
    loop {
        // Transport retries already live in the shared client. This loop is
        // only for a fresh model response after JSON/schema validation fails.
        let raw = if let Some((name, schema)) = schema {
            budget
                .chat_json_with_schema(llm, user_id, task, current_prompt.as_ref(), name, schema)
                .await?
        } else {
            budget
                .chat_json(llm, user_id, task, current_prompt.as_ref())
                .await?
        };
        let result = serde_json::from_str::<T>(json_object_payload(&raw))
            .map_err(anyhow::Error::from)
            .and_then(|value| {
                validate(&value)?;
                Ok(value)
            });
        match result {
            Ok(value) => return Ok(value),
            Err(error) => {
                tracing::warn!(attempt, task = ?task, "LLM JSON output failed validation");
                if attempt == 3 {
                    return Err(error);
                }
                current_prompt = Cow::Owned(format!(
                    "{prompt}\n\nCORRECTION REQUIRED: the previous response failed validation: {error}. Return a new JSON object that fixes this error. Do not repeat the rejected value."
                ));
                attempt += 1;
            }
        }
    }
}

async fn extract_character_summary(
    llm: &dyn LlmPort,
    budget: &ImportLlmDispatchBudget,
    user_id: Uuid,
    title: &str,
    chapters: &[Chapter],
) -> Result<ExtractionResult> {
    let mut last_truncation = None;
    for sample_limit in [8_000, 4_000, 2_000] {
        let (sample_text, source_bytes) =
            build_representative_sample_and_source_bytes(chapters, sample_limit);
        if let Some((previous_source_bytes, _)) = &last_truncation {
            if source_bytes == 0 || source_bytes >= *previous_source_bytes {
                continue;
            }
            warn!(
                sample_limit,
                reason = "character_summary_truncated",
                "retrying smaller character summary sample"
            );
        }
        let prompt = build_extraction_prompt(title, &sample_text);
        match validated_json(
            llm,
            budget,
            user_id,
            NovelLlmTask::CharacterExtraction,
            &prompt,
            Some((CHARACTER_SUMMARY_SCHEMA_VERSION, &summary_response_schema())),
            |result: &ExtractionResult| validate_extraction(result).map_err(Into::into),
        )
        .await
        {
            Ok(result) => return Ok(result),
            Err(error) if import_error::<LlmOutputTruncated>(&error).is_some() => {
                last_truncation = Some((source_bytes, error));
            }
            Err(error) => return Err(error),
        }
    }
    Err(last_truncation
        .expect("the first summary dispatch returned truncation")
        .1)
}

async fn extract_character_scan_chunk(
    llm: &dyn LlmPort,
    budget: &ImportLlmDispatchBudget,
    user_id: Uuid,
    title: &str,
    index: usize,
    chunk: ScanChunk,
) -> Result<Vec<ChunkExtractionResult>> {
    let mut pending = VecDeque::from([(chunk, 0)]);
    let mut extracted = Vec::new();
    while let Some((chunk, depth)) = pending.pop_front() {
        let prompt = build_chunk_extraction_prompt(title, &chunk.render(), index);
        match validated_json(
            llm,
            budget,
            user_id,
            NovelLlmTask::CharacterExtraction,
            &prompt,
            Some((CHARACTER_CHUNK_SCHEMA_VERSION, &chunk_response_schema())),
            |result: &ChunkExtractionResult| validate_chunk_extraction(result).map_err(Into::into),
        )
        .await
        {
            Ok(result) => extracted.push(result),
            Err(error)
                if import_error::<LlmOutputTruncated>(&error).is_some()
                    && depth < MAX_CHARACTER_SCAN_SPLIT_DEPTH =>
            {
                let Some((left, right)) = chunk.split() else {
                    return Err(error);
                };
                warn!(
                    chunk_index = index,
                    split_depth = depth + 1,
                    reason = "character_scan_truncated",
                    "splitting character scan chunk"
                );
                pending.push_front((right, depth + 1));
                pending.push_front((left, depth + 1));
            }
            Err(error) => return Err(error),
        }
    }
    Ok(extracted)
}

fn canon_retry_prompt(base_prompt: &str, validation_error: &str) -> String {
    format!(
        "{base_prompt}\n\nCORRECTION REQUIRED: the previous response was rejected because {validation_error}. Return a completely new JSON object. Fix that validation error; copy every evidence excerpt directly from SOURCE."
    )
}

#[cfg(test)]
mod validated_json_tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    struct SchemaOnly(AtomicUsize);
    #[async_trait::async_trait]
    impl LlmPort for SchemaOnly {
        async fn chat_json(&self, _: Uuid, _: NovelLlmTask, _: &str) -> Result<String> {
            panic!("schema call must reach the schema-aware port");
        }
        async fn chat_json_with_schema(
            &self,
            _: Uuid,
            _: NovelLlmTask,
            _: &str,
            name: &str,
            schema: &serde_json::Value,
        ) -> Result<String> {
            assert_eq!(name, CHARACTER_SUMMARY_SCHEMA_VERSION);
            assert_eq!(*schema, summary_response_schema());
            self.0.fetch_add(1, Ordering::Relaxed);
            Ok(r#"{"ok":true}"#.into())
        }
    }
    #[tokio::test]
    async fn schema_dispatch_spends_one_import_slot_without_a_legacy_call() {
        let llm = SchemaOnly(AtomicUsize::new(0));
        let budget = ImportLlmDispatchBudget::new(1);
        let schema = summary_response_schema();
        let value: serde_json::Value = validated_json(
            &llm,
            &budget,
            Uuid::nil(),
            NovelLlmTask::CharacterExtraction,
            "source",
            Some((CHARACTER_SUMMARY_SCHEMA_VERSION, &schema)),
            |_| Ok(()),
        )
        .await
        .unwrap();
        assert_eq!(value["ok"], true);
        let error = budget
            .chat_json_with_schema(
                &llm,
                Uuid::nil(),
                NovelLlmTask::CharacterExtraction,
                "source",
                CHARACTER_SUMMARY_SCHEMA_VERSION,
                &schema,
            )
            .await
            .unwrap_err();
        assert!(error.is::<ImportBudgetExceeded>());
        assert_eq!(llm.0.load(Ordering::Relaxed), 1);
    }

    const VALID_SUMMARY: &str =
        r#"{"characters":[],"relationships":[],"world_summary":"world","genre":"fantasy"}"#;

    struct SummaryScript {
        replies: Mutex<VecDeque<Result<String>>>,
        prompts: Mutex<Vec<String>>,
    }

    impl SummaryScript {
        fn new(replies: impl IntoIterator<Item = Result<String>>) -> Self {
            Self {
                replies: Mutex::new(replies.into_iter().collect()),
                prompts: Mutex::new(Vec::new()),
            }
        }

        fn assert_prompts(&self, expected: &[String]) {
            assert!(
                self.replies.lock().unwrap().is_empty(),
                "script not exhausted"
            );
            let prompts = self.prompts.lock().unwrap();
            assert_eq!(prompts.len(), expected.len(), "summary dispatch count");
            for (index, (prompt, expected)) in prompts.iter().zip(expected).enumerate() {
                assert!(
                    prompt == expected,
                    "wrong summary prompt at dispatch {index}"
                );
            }
        }
    }

    #[async_trait::async_trait]
    impl LlmPort for SummaryScript {
        async fn chat_json(&self, _: Uuid, _: NovelLlmTask, _: &str) -> Result<String> {
            panic!("summary dispatch must use the schema-aware port");
        }

        async fn chat_json_with_schema(
            &self,
            user_id: Uuid,
            task: NovelLlmTask,
            prompt: &str,
            name: &str,
            schema: &serde_json::Value,
        ) -> Result<String> {
            assert_eq!(user_id, Uuid::nil());
            assert!(matches!(task, NovelLlmTask::CharacterExtraction));
            assert_eq!(name, CHARACTER_SUMMARY_SCHEMA_VERSION);
            assert_eq!(*schema, summary_response_schema());
            self.prompts.lock().unwrap().push(prompt.into());
            self.replies
                .lock()
                .unwrap()
                .pop_front()
                .expect("unexpected summary dispatch")
        }
    }

    fn summary_truncated(dispatch: usize) -> Result<String> {
        Err(LlmOutputTruncated(anyhow::anyhow!("output limit at dispatch {dispatch}")).into())
    }

    #[tokio::test]
    async fn character_summary_only_dispatches_distinct_nonempty_samples() {
        for (chars, expected_chars) in [
            (100, &[100][..]),
            (661, &[661]),
            (662, &[662]),
            (663, &[663, 662]),
            (1_000, &[1_000, 662]),
            (1_328, &[1_328, 662]),
            (1_329, &[1_329, 662]),
            (1_330, &[1_330, 1_329, 662]),
            (1_600, &[1_600, 1_329, 662]),
            (2_661, &[2_661, 1_329, 662]),
            (2_662, &[2_662, 1_329, 662]),
            (2_663, &[2_662, 1_329, 662]),
        ] {
            let chapters = [Chapter::new(Uuid::nil(), 7, None, "漢".repeat(chars))];
            let llm = SummaryScript::new((1..=expected_chars.len()).map(summary_truncated));
            let budget = ImportLlmDispatchBudget::new(4);
            let error = extract_character_summary(&llm, &budget, Uuid::nil(), "test", &chapters)
                .await
                .unwrap_err();
            let truncated = import_error::<LlmOutputTruncated>(&error).unwrap();
            assert_eq!(
                truncated.0.to_string(),
                format!("output limit at dispatch {}", expected_chars.len())
            );
            let expected = expected_chars
                .iter()
                .map(|&len| {
                    build_extraction_prompt("test", &format!("Chapter 7:\n{}", "漢".repeat(len)))
                })
                .collect::<Vec<_>>();
            llm.assert_prompts(&expected);
            assert_eq!(
                budget.remaining.load(Ordering::Relaxed),
                4 - expected.len(),
                "{chars} Han characters"
            );
        }
    }

    async fn assert_headers_only_summary_stop(chapters: &[Chapter], smaller: Option<Vec<&str>>) {
        let full = chapters
            .iter()
            .map(|chapter| chapter.content.as_str())
            .collect();
        let expected: Vec<_> = std::iter::once(full)
            .chain(smaller)
            .map(|bodies| {
                let sample = chapters
                    .iter()
                    .zip(bodies)
                    .map(|(chapter, body)| format!("Chapter {}:\n{body}", chapter.chapter_number))
                    .collect::<Vec<_>>()
                    .join("\n\n");
                build_extraction_prompt("test", &sample)
            })
            .collect();
        let llm = SummaryScript::new(
            (1..=expected.len())
                .map(summary_truncated)
                .chain([Ok(VALID_SUMMARY.into())]),
        );
        let budget = ImportLlmDispatchBudget::new(3);
        let error = extract_character_summary(&llm, &budget, Uuid::nil(), "test", chapters)
            .await
            .unwrap_err();
        let truncated = error.downcast_ref::<LlmOutputTruncated>().unwrap();
        assert_eq!(
            truncated.0.to_string(),
            format!("output limit at dispatch {}", expected.len()),
            "{} chapters",
            chapters.len()
        );
        let unread = llm.replies.lock().unwrap().pop_front().unwrap().unwrap();
        assert_eq!(unread, VALID_SUMMARY);
        llm.assert_prompts(&expected);
        assert_eq!(budget.remaining.load(Ordering::Relaxed), 3 - expected.len());
    }

    #[tokio::test]
    async fn character_summary_skips_headers_only_fallback() {
        let chapters: Vec<_> = (1..=142)
            .map(|number| Chapter::new(Uuid::nil(), number, None, "漢".into()))
            .collect();
        assert_headers_only_summary_stop(&chapters, None).await;

        // Accepted imports use contiguous chapter numbers. At 118 chapters the
        // 2,000-byte sample drops the last source scalars from all three widths.
        for count in [117, 118] {
            let chapters: Vec<_> = (1..=count)
                .map(|number| {
                    let body = match number {
                        1..=9 => "🦀a",
                        10..=99 => "漢b",
                        _ => "éc",
                    };
                    Chapter::new(Uuid::nil(), number, None, body.into())
                })
                .collect();
            assert!(chapters_are_importable(&chapters));
            let smaller = (count == 117).then(|| {
                [("🦀", 9), ("漢", 90), ("é", 18)]
                    .into_iter()
                    .flat_map(|(body, count)| std::iter::repeat_n(body, count))
                    .collect()
            });
            assert_headers_only_summary_stop(&chapters, smaller).await;
        }

        // Seven-digit identifiers isolate header width beyond the real import cap.
        for (count, has_smaller_sample) in [(95, true), (96, false), (190, true), (191, false)] {
            let chapters: Vec<_> = (1_000_000..1_000_000 + count)
                .zip(["éa", "漢b", "🦀c"].into_iter().cycle())
                .map(|(number, body)| Chapter::new(Uuid::nil(), number, None, body.into()))
                .collect();
            let smaller = has_smaller_sample.then(|| {
                ["é", "", ""]
                    .into_iter()
                    .cycle()
                    .take(chapters.len())
                    .collect()
            });
            assert_headers_only_summary_stop(&chapters, smaller).await;
        }
    }

    #[tokio::test]
    async fn character_summary_skips_equal_middle_and_charges_the_final_dispatch() {
        let chapters = [Chapter::new(Uuid::nil(), 7, None, "漢".repeat(1_000))];
        let ordinary =
            build_extraction_prompt("test", &format!("Chapter 7:\n{}", "漢".repeat(1_000)));
        let smaller = build_extraction_prompt("test", &format!("Chapter 7:\n{}", "漢".repeat(662)));

        let llm = SummaryScript::new([summary_truncated(1), Ok(VALID_SUMMARY.into())]);
        let budget = ImportLlmDispatchBudget::new(2);
        let result = extract_character_summary(&llm, &budget, Uuid::nil(), "test", &chapters)
            .await
            .unwrap();
        assert_eq!(result.world_summary, "world");
        llm.assert_prompts(&[ordinary.clone(), smaller]);
        assert_eq!(budget.remaining.load(Ordering::Relaxed), 0);

        let llm = SummaryScript::new([summary_truncated(1)]);
        let budget = ImportLlmDispatchBudget::new(1);
        let error = extract_character_summary(&llm, &budget, Uuid::nil(), "test", &chapters)
            .await
            .unwrap_err();
        assert!(import_error::<ImportBudgetExceeded>(&error).is_some());
        llm.assert_prompts(&[ordinary]);
        assert_eq!(budget.remaining.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn character_summary_preserves_ordinary_and_correction_dispatch() {
        let chapters = [
            Chapter::new(Uuid::nil(), 1, None, "é".repeat(3_000)),
            Chapter::new(Uuid::nil(), 2, None, "Skipped chapter".into()),
            Chapter::new(Uuid::nil(), 3, None, "漢".repeat(1_000)),
            Chapter::new(Uuid::nil(), 4, None, "a".repeat(3_000)),
        ];
        let ordinary = build_extraction_prompt(
            "test",
            &format!(
                "Chapter 1:\n{}\n\nChapter 3:\n{}\n\nChapter 4:\n{}",
                "é".repeat(1_326),
                "漢".repeat(884),
                "a".repeat(2_653)
            ),
        );
        let invalid = "{}";
        let validation_error = serde_json::from_str::<ExtractionResult>(invalid).unwrap_err();
        let correction = format!("{ordinary}\n\nCORRECTION REQUIRED: the previous response failed validation: {validation_error}. Return a new JSON object that fixes this error. Do not repeat the rejected value.");
        let llm = SummaryScript::new([Ok(invalid.into()), Ok(VALID_SUMMARY.into())]);
        let budget = ImportLlmDispatchBudget::new(3);
        let result = extract_character_summary(&llm, &budget, Uuid::nil(), "test", &chapters)
            .await
            .unwrap();
        assert_eq!(result.world_summary, "world");
        llm.assert_prompts(&[ordinary.clone(), correction]);
        assert_eq!(budget.remaining.load(Ordering::Relaxed), 1);

        let llm = SummaryScript::new([Err(anyhow::anyhow!("synthetic transport failure"))]);
        let budget = ImportLlmDispatchBudget::new(3);
        let error = extract_character_summary(&llm, &budget, Uuid::nil(), "test", &chapters)
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "synthetic transport failure");
        llm.assert_prompts(&[ordinary]);
        assert_eq!(budget.remaining.load(Ordering::Relaxed), 2);
    }

    #[tokio::test]
    async fn validation_stops_after_three_rejections_with_the_original_error() {
        #[derive(Debug, PartialEq, Eq, thiserror::Error)]
        #[error("rejected row {0}")]
        struct Rejected(u64);

        let prompt = "原稿\nCafé";
        let malformed = "{";
        let llm = SummaryScript::new([
            Ok(malformed.into()),
            Ok(r#"{"row":2}"#.into()),
            Ok(r#"{"row":3}"#.into()),
        ]);
        let budget = ImportLlmDispatchBudget::new(4);
        let schema = summary_response_schema();
        let error = validated_json(
            &llm,
            &budget,
            Uuid::nil(),
            NovelLlmTask::CharacterExtraction,
            prompt,
            Some((CHARACTER_SUMMARY_SCHEMA_VERSION, &schema)),
            |value: &serde_json::Value| Err(Rejected(value["row"].as_u64().unwrap()).into()),
        )
        .await
        .unwrap_err();
        assert_eq!(error.downcast_ref::<Rejected>(), Some(&Rejected(3)));

        let correction = |error: &dyn std::fmt::Display| {
            format!("{prompt}\n\nCORRECTION REQUIRED: the previous response failed validation: {error}. Return a new JSON object that fixes this error. Do not repeat the rejected value.")
        };
        let malformed_error = serde_json::from_str::<serde_json::Value>(malformed).unwrap_err();
        llm.assert_prompts(&[
            prompt.into(),
            correction(&malformed_error),
            correction(&Rejected(2)),
        ]);
        assert_eq!(budget.remaining.load(Ordering::Relaxed), 1);
    }

    struct InvalidThenValid {
        calls: AtomicUsize,
        saw_correction: AtomicBool,
    }

    struct TruncateLarge {
        calls: AtomicUsize,
        max_source_chars: usize,
        other_error: bool,
    }

    #[async_trait::async_trait]
    impl LlmPort for TruncateLarge {
        async fn chat_json(
            &self,
            _user_id: Uuid,
            _task: NovelLlmTask,
            prompt: &str,
        ) -> Result<String> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            if self.other_error {
                anyhow::bail!("synthetic transport failure");
            }
            if prompt.matches('Ω').count() > self.max_source_chars {
                return Err(LlmOutputTruncated(anyhow::anyhow!("synthetic output limit")).into());
            }
            if prompt.contains("扫描段落：") {
                Ok(r#"{"characters":[],"relationships":[]}"#.into())
            } else {
                Ok(r#"{"characters":[],"relationships":[],"world_summary":"world","genre":"fantasy"}"#.into())
            }
        }
    }

    #[tokio::test]
    async fn character_truncation_recovers_only_by_shrinking_source_within_budget() {
        let chapters = vec![Chapter::new(Uuid::nil(), 7, None, "Ω".repeat(6_000))];
        let llm = TruncateLarge {
            calls: AtomicUsize::new(0),
            max_source_chars: 3_500,
            other_error: false,
        };
        let budget = ImportLlmDispatchBudget::new(5);
        let summary = extract_character_summary(&llm, &budget, Uuid::nil(), "test", &chapters)
            .await
            .unwrap();
        assert_eq!(summary.world_summary, "world");
        let scans = build_scan_plan(&chapters);
        let scan = extract_character_scan_chunk(
            &llm,
            &budget,
            Uuid::nil(),
            "test",
            0,
            scans.into_iter().next().unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(scan.len(), 2);
        assert_eq!(llm.calls.load(Ordering::Relaxed), 5);
        assert_eq!(budget.remaining.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn character_scan_does_not_split_other_errors_or_exceed_dispatch_budget() {
        let chapters = vec![Chapter::new(Uuid::nil(), 7, None, "Ω".repeat(6_000))];
        let llm = TruncateLarge {
            calls: AtomicUsize::new(0),
            max_source_chars: 0,
            other_error: true,
        };
        let error = extract_character_scan_chunk(
            &llm,
            &ImportLlmDispatchBudget::new(5),
            Uuid::nil(),
            "test",
            0,
            build_scan_plan(&chapters).pop().unwrap(),
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("synthetic transport failure"));
        assert_eq!(llm.calls.load(Ordering::Relaxed), 1);

        let llm = TruncateLarge {
            calls: AtomicUsize::new(0),
            max_source_chars: 0,
            other_error: false,
        };
        let error = extract_character_scan_chunk(
            &llm,
            &ImportLlmDispatchBudget::new(1),
            Uuid::nil(),
            "test",
            0,
            build_scan_plan(&chapters).pop().unwrap(),
        )
        .await
        .unwrap_err();
        assert!(import_error::<ImportBudgetExceeded>(&error).is_some());
        assert_eq!(llm.calls.load(Ordering::Relaxed), 1);

        let llm = TruncateLarge {
            calls: AtomicUsize::new(0),
            max_source_chars: 0,
            other_error: false,
        };
        let error = extract_character_scan_chunk(
            &llm,
            &ImportLlmDispatchBudget::new(20),
            Uuid::nil(),
            "test",
            0,
            build_scan_plan(&chapters).pop().unwrap(),
        )
        .await
        .unwrap_err();
        assert!(import_error::<LlmOutputTruncated>(&error).is_some());
        assert_eq!(llm.calls.load(Ordering::Relaxed), 4);
    }

    #[async_trait::async_trait]
    impl LlmPort for InvalidThenValid {
        async fn chat_json(
            &self,
            _user_id: Uuid,
            _task: NovelLlmTask,
            prompt: &str,
        ) -> Result<String> {
            self.saw_correction
                .fetch_or(prompt.contains("CORRECTION REQUIRED"), Ordering::Relaxed);
            Ok(if self.calls.fetch_add(1, Ordering::Relaxed) == 0 {
                "{".into()
            } else {
                r#"{"ok":true}"#.into()
            })
        }
    }

    #[tokio::test]
    async fn retries_invalid_json_with_a_fresh_model_response() {
        let llm = InvalidThenValid {
            calls: AtomicUsize::new(0),
            saw_correction: AtomicBool::new(false),
        };
        let budget = ImportLlmDispatchBudget::new(3);
        let value: serde_json::Value = validated_json(
            &llm,
            &budget,
            Uuid::nil(),
            NovelLlmTask::CharacterExtraction,
            "prompt",
            None,
            |_| Ok(()),
        )
        .await
        .unwrap();

        assert_eq!(value["ok"], true);
        assert_eq!(llm.calls.load(Ordering::Relaxed), 2);
        assert!(llm.saw_correction.load(Ordering::Relaxed));
    }

    #[tokio::test]
    async fn llm_dispatch_budget_stops_a_schema_retry_before_dispatch() {
        let llm = InvalidThenValid {
            calls: AtomicUsize::new(0),
            saw_correction: AtomicBool::new(false),
        };
        let budget = ImportLlmDispatchBudget::new(1);
        let error = validated_json::<serde_json::Value>(
            &llm,
            &budget,
            Uuid::nil(),
            NovelLlmTask::CharacterExtraction,
            "prompt",
            None,
            |_| Ok(()),
        )
        .await
        .unwrap_err();

        assert!(error.downcast_ref::<ImportBudgetExceeded>().is_some());
        assert_eq!(llm.calls.load(Ordering::Relaxed), 1);
        assert!(!llm.saw_correction.load(Ordering::Relaxed));
    }

    #[test]
    fn canon_retry_feedback_names_the_rule_without_echoing_model_output() {
        let prompt = canon_retry_prompt("BASE", "evidence excerpt is not source-verbatim");
        assert!(prompt.starts_with("BASE\n\nCORRECTION REQUIRED:"));
        assert!(prompt.contains("evidence excerpt is not source-verbatim"));
        assert!(prompt.contains("copy every evidence excerpt directly from SOURCE"));
    }
}

#[derive(Debug, thiserror::Error)]
#[error("Novel import capacity is busy")]
pub struct ImportCapacityUnavailable;

#[derive(Debug, thiserror::Error)]
#[error("Novel upload acceptance is busy")]
pub struct ImportAcceptanceUnavailable;

#[derive(Debug, thiserror::Error)]
#[error("Novel import exceeds the processing budget")]
pub struct ImportBudgetExceeded;

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ImportRetryConflict(pub &'static str);

#[derive(Debug, thiserror::Error)]
#[error("Source file storage is unavailable")]
pub struct SourceFileStorageUnavailable(#[source] pub anyhow::Error);

const MAX_TRANSLATION_BYTES: usize = 48_000;
const TRANSLATION_CHUNK_BYTES: usize = 12_000;
const TRANSLATION_TIMEOUT: Duration = Duration::from_secs(180);
const TRANSLATION_PROFILE: &str = "zh-cn-v1";

#[derive(Debug, thiserror::Error)]
pub enum TranslationError {
    #[error("Translation source must contain 1-48000 bytes")]
    Validation,
    #[error("Translation capacity is busy")]
    Capacity,
    #[error("Translation is already in progress")]
    InProgress { retry_after_seconds: u64 },
    #[error("Chapter not found")]
    ChapterNotFound,
    #[error("Translation source does not match the chapter")]
    SourceMismatch,
    #[error("Translation timed out")]
    Timeout,
    #[error("Translation repository failed")]
    Repository(#[source] anyhow::Error),
    #[error("Translation provider failed")]
    Provider(#[source] anyhow::Error),
}

pub struct TranslateChapterHandler {
    pub chapter_repo: Arc<dyn ChapterRepository>,
    pub translation_repo: Arc<dyn ChapterTranslationRepository>,
    pub translator: Arc<dyn TextTranslator>,
    pub permits: Arc<Semaphore>,
}

impl TranslateChapterHandler {
    pub async fn translate(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
        chapter_number: i32,
        source: &str,
    ) -> std::result::Result<String, TranslationError> {
        if source.trim().is_empty() || source.len() > MAX_TRANSLATION_BYTES {
            return Err(TranslationError::Validation);
        }
        let chapter = self
            .chapter_repo
            .find_by_number(novel_id, chapter_number)
            .await
            .map_err(TranslationError::Repository)?
            .ok_or(TranslationError::ChapterNotFound)?;
        if !chapter.content.starts_with(source) {
            return Err(TranslationError::SourceMismatch);
        }
        if is_predominantly_chinese(source) {
            return Ok(source.to_owned());
        }
        let source_hash = Sha256::digest(source.as_bytes()).to_vec();
        let key = ChapterTranslationKey {
            chapter_id: chapter.id,
            source_sha256: &source_hash,
            profile: TRANSLATION_PROFILE,
        };
        if let Some(content) = self
            .translation_repo
            .find_ready(key)
            .await
            .map_err(TranslationError::Repository)?
        {
            return Ok(content);
        }
        let _permit = self
            .permits
            .try_acquire()
            .map_err(|_| TranslationError::Capacity)?;
        let attempt = match self
            .translation_repo
            .begin(key)
            .await
            .map_err(TranslationError::Repository)?
        {
            BeginChapterTranslation::Ready(content) => return Ok(content),
            BeginChapterTranslation::Acquired { attempt } => attempt,
            BeginChapterTranslation::InProgress {
                retry_after_seconds,
            } => {
                return Err(TranslationError::InProgress {
                    retry_after_seconds,
                })
            }
        };

        let translated =
            match tokio::time::timeout(TRANSLATION_TIMEOUT, self.translate_chunks(user_id, source))
                .await
            {
                Ok(Ok(content)) => content,
                Ok(Err(error)) => {
                    self.fail_translation(key, attempt, "provider").await;
                    return Err(error);
                }
                Err(_) => {
                    self.fail_translation(key, attempt, "timeout").await;
                    return Err(TranslationError::Timeout);
                }
            };

        let completed = self
            .translation_repo
            .complete(key, attempt, &translated)
            .await
            .map_err(TranslationError::Repository)?;
        if completed {
            return Ok(translated);
        }
        if let Some(content) = self
            .translation_repo
            .find_ready(key)
            .await
            .map_err(TranslationError::Repository)?
        {
            return Ok(content);
        }
        Err(TranslationError::Repository(anyhow::anyhow!(
            "translation cache lease was lost before completion"
        )))
    }

    async fn fail_translation(
        &self,
        key: ChapterTranslationKey<'_>,
        attempt: i64,
        failure_code: &str,
    ) {
        match self.translation_repo.fail(key, attempt, failure_code).await {
            Ok(true) => {}
            Ok(false) => warn!(attempt, "translation cache lease was lost before failure"),
            Err(error) => warn!(
                ?error,
                attempt, "translation cache failure could not be recorded"
            ),
        }
    }

    async fn translate_chunks(
        &self,
        user_id: Uuid,
        source: &str,
    ) -> std::result::Result<String, TranslationError> {
        let mut translated = Vec::new();
        for chunk in split_translation_chunks(source, TRANSLATION_CHUNK_BYTES) {
            let value = self
                .translator
                .to_simplified_chinese(user_id, chunk)
                .await
                .map_err(TranslationError::Provider)?;
            let value = value.trim();
            if value.is_empty() {
                return Err(TranslationError::Provider(anyhow::anyhow!(
                    "translation provider returned empty text"
                )));
            }
            translated.push(value.to_owned());
        }
        Ok(translated.join("\n\n"))
    }
}

fn is_predominantly_chinese(source: &str) -> bool {
    // ponytail: script ratio is a hint; use source-language metadata if mixed chapters need exact handling.
    let (mut han, mut letters, mut kana) = (0, 0, 0);
    for character in source.chars() {
        let code = character as u32;
        if character.is_alphabetic() {
            letters += 1;
        }
        if matches!(code, 0x3400..=0x9fff | 0xf900..=0xfaff | 0x20000..=0x2fa1f) {
            han += 1;
        }
        if matches!(code, 0x3040..=0x30ff | 0x31f0..=0x31ff | 0xff66..=0xff9d) {
            kana += 1;
        }
    }
    han > 0 && han * 3 >= letters * 2 && kana * 20 < letters
}

fn split_translation_chunks(source: &str, limit: usize) -> Vec<&str> {
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < source.len() {
        let mut end = (start + limit).min(source.len());
        while end > start && !source.is_char_boundary(end) {
            end -= 1;
        }
        if end < source.len() {
            if let Some(paragraph_end) = source[start..end]
                .rfind("\n\n")
                .filter(|index| *index >= limit / 2)
            {
                end = start + paragraph_end + 2;
            }
        }
        if end == start {
            end = source[start..]
                .char_indices()
                .nth(1)
                .map_or(source.len(), |(offset, _)| start + offset);
        }
        chunks.push(&source[start..end]);
        start = end;
    }
    chunks
}

#[cfg(test)]
mod translation_tests {
    use super::*;
    use std::collections::hash_map::Entry;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct EchoTranslator {
        calls: AtomicUsize,
        delay: Duration,
    }

    struct FixedChapterRepository {
        id: Uuid,
        content: String,
    }

    impl FixedChapterRepository {
        fn new(content: String) -> Self {
            Self {
                id: Uuid::new_v4(),
                content,
            }
        }
    }

    enum CachedTranslationState {
        Translating { attempt: i64 },
        Ready(String),
    }

    type OwnedTranslationKey = (Uuid, Vec<u8>, String);

    #[derive(Default)]
    struct MemoryTranslationRepository {
        values: Mutex<HashMap<OwnedTranslationKey, CachedTranslationState>>,
    }

    impl MemoryTranslationRepository {
        fn owned_key(key: ChapterTranslationKey<'_>) -> OwnedTranslationKey {
            (
                key.chapter_id,
                key.source_sha256.to_vec(),
                key.profile.to_owned(),
            )
        }
    }

    #[async_trait::async_trait]
    impl ChapterTranslationRepository for MemoryTranslationRepository {
        async fn find_ready(&self, key: ChapterTranslationKey<'_>) -> Result<Option<String>> {
            let values = self.values.lock().unwrap();
            Ok(match values.get(&Self::owned_key(key)) {
                Some(CachedTranslationState::Ready(content)) => Some(content.clone()),
                _ => None,
            })
        }

        async fn begin(&self, key: ChapterTranslationKey<'_>) -> Result<BeginChapterTranslation> {
            let mut values = self.values.lock().unwrap();
            Ok(match values.entry(Self::owned_key(key)) {
                Entry::Vacant(entry) => {
                    entry.insert(CachedTranslationState::Translating { attempt: 1 });
                    BeginChapterTranslation::Acquired { attempt: 1 }
                }
                Entry::Occupied(entry) => match entry.get() {
                    CachedTranslationState::Ready(content) => {
                        BeginChapterTranslation::Ready(content.clone())
                    }
                    CachedTranslationState::Translating { .. } => {
                        BeginChapterTranslation::InProgress {
                            retry_after_seconds: 1,
                        }
                    }
                },
            })
        }

        async fn complete(
            &self,
            key: ChapterTranslationKey<'_>,
            attempt: i64,
            translated_content: &str,
        ) -> Result<bool> {
            let mut values = self.values.lock().unwrap();
            let Some(state) = values.get_mut(&Self::owned_key(key)) else {
                return Ok(false);
            };
            match state {
                CachedTranslationState::Translating {
                    attempt: current_attempt,
                } if *current_attempt == attempt => {
                    *state = CachedTranslationState::Ready(translated_content.to_owned());
                    Ok(true)
                }
                _ => Ok(false),
            }
        }

        async fn fail(
            &self,
            key: ChapterTranslationKey<'_>,
            attempt: i64,
            _failure_code: &str,
        ) -> Result<bool> {
            let mut values = self.values.lock().unwrap();
            let owned_key = Self::owned_key(key);
            let matches_attempt = matches!(
                values.get(&owned_key),
                Some(CachedTranslationState::Translating {
                    attempt: current_attempt
                }) if *current_attempt == attempt
            );
            if matches_attempt {
                values.remove(&owned_key);
            }
            Ok(matches_attempt)
        }
    }

    #[async_trait::async_trait]
    impl ChapterRepository for FixedChapterRepository {
        async fn replace_import_nodes(
            &self,
            _novel_id: Uuid,
            _attempt: i64,
            _nodes: &[(i32, String)],
        ) -> Result<bool> {
            Ok(false)
        }

        async fn find_by_novel(&self, _novel_id: Uuid) -> Result<Vec<Chapter>> {
            Ok(Vec::new())
        }

        async fn find_by_number(&self, novel_id: Uuid, number: i32) -> Result<Option<Chapter>> {
            let mut chapter = Chapter::new(novel_id, number, None, self.content.clone());
            chapter.id = self.id;
            Ok(Some(chapter))
        }

        async fn find_by_numbers(&self, _: Uuid, _: &[i32]) -> Result<Vec<Chapter>> {
            unreachable!("translation only looks up a single chapter")
        }

        async fn search_lore(
            &self,
            _novel_id: Uuid,
            _max_chapter: i32,
            _query: &str,
            _limit: usize,
        ) -> Result<Vec<LoreExcerpt>> {
            Ok(Vec::new())
        }
    }

    #[async_trait::async_trait]
    impl TextTranslator for EchoTranslator {
        async fn to_simplified_chinese(&self, _user_id: Uuid, source: &str) -> Result<String> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            tokio::time::sleep(self.delay).await;
            Ok(format!("译：{source}"))
        }
    }

    #[test]
    fn translation_chunks_preserve_utf8_source_and_prefer_paragraphs() {
        let source = format!("第一段。\n\n{}\n\nThe end.", "long text ".repeat(8));
        let chunks = split_translation_chunks(&source, 32);

        assert_eq!(chunks.concat(), source);
        assert!(chunks.len() > 1);
        assert!(chunks
            .iter()
            .all(|chunk| chunk.is_char_boundary(chunk.len())));
    }

    #[tokio::test]
    async fn chinese_source_returns_unchanged_without_a_claim_or_provider_call() {
        let source = "第一章：欢迎来到魔法世界。Harry 抬起头。".to_owned();
        let translator = Arc::new(EchoTranslator {
            calls: AtomicUsize::new(0),
            delay: Duration::ZERO,
        });
        let translation_repo = Arc::new(MemoryTranslationRepository::default());
        let handler = TranslateChapterHandler {
            chapter_repo: Arc::new(FixedChapterRepository::new(source.clone())),
            translation_repo: translation_repo.clone(),
            translator: translator.clone(),
            permits: Arc::new(Semaphore::new(0)),
        };

        assert_eq!(
            handler
                .translate(Uuid::nil(), Uuid::nil(), 1, &source)
                .await
                .unwrap(),
            source
        );
        assert_eq!(translator.calls.load(Ordering::Relaxed), 0);
        assert!(translation_repo.values.lock().unwrap().is_empty());
        assert!(matches!(
            handler
                .translate(Uuid::nil(), Uuid::nil(), 1, "第一章：伪造正文")
                .await,
            Err(TranslationError::SourceMismatch)
        ));
        assert!(is_predominantly_chinese("第一章：繁體中文也不需要翻譯。"));
        assert!(!is_predominantly_chinese("Harry opened the door. 第一章"));
        assert!(!is_predominantly_chinese("彼は学校に行きました。"));
    }

    #[tokio::test]
    async fn translation_counts_alphabetic_roman_numerals_at_the_han_boundary() {
        let triples = (1usize..=42).flat_map(|letters| {
            (0..=2.min(letters))
                .flat_map(move |kana| (0..=letters - kana).map(move |han| (letters, kana, han)))
        });
        let mut count = 0;
        let generated = triples.map(|(letters, kana, han)| {
            count += 1;
            let source = "中".repeat(han) + &"あ".repeat(kana) + &"Ⅰ".repeat(letters - han - kana);
            let skip = han > 0 && han >= (2 * letters).div_ceil(3) && kana <= (letters - 1) / 20;
            let expected = if skip {
                source.clone()
            } else {
                format!("译：{source}")
            };
            (source, expected, usize::from(!skip))
        });
        let controls = [
            ("中Ⅰ", "译：中Ⅰ", 1),
            ("中中Ⅰ", "中中Ⅰ", 0),
            ("中中Ⅰ2026。！", "中中Ⅰ2026。！", 0),
            ("𠀀𠀁Ⅰ", "𠀀𠀁Ⅰ", 0),
            ("123。", "译：123。", 1),
        ]
        .map(|(source, expected, calls)| (source.to_owned(), expected.to_owned(), calls));
        for (source, expected, calls) in generated.chain(controls) {
            let chapter_repo = Arc::new(FixedChapterRepository::new(source.clone()));
            let translation_repo = Arc::new(MemoryTranslationRepository::default());
            let translator = Arc::new(EchoTranslator {
                calls: AtomicUsize::new(0),
                delay: Duration::ZERO,
            });
            let handler = TranslateChapterHandler {
                chapter_repo: chapter_repo.clone(),
                translation_repo: translation_repo.clone(),
                translator: translator.clone(),
                permits: Arc::new(Semaphore::new(1)),
            };

            for _ in 0..2 {
                assert_eq!(
                    handler
                        .translate(Uuid::nil(), Uuid::nil(), 1, &source)
                        .await
                        .unwrap(),
                    expected,
                    "{source}"
                );
            }
            assert_eq!(translator.calls.load(Ordering::Relaxed), calls, "{source}");
            let source_hash = Sha256::digest(source.as_bytes());
            let ready = translation_repo
                .find_ready(ChapterTranslationKey {
                    chapter_id: chapter_repo.id,
                    source_sha256: &source_hash,
                    profile: TRANSLATION_PROFILE,
                })
                .await
                .unwrap();
            assert_eq!(
                ready.as_deref(),
                (calls == 1).then_some(expected.as_str()),
                "{source}"
            );
            assert_eq!(
                translation_repo.values.lock().unwrap().len(),
                calls,
                "{source}"
            );
        }
        assert_eq!(count, 2_709);
    }

    #[tokio::test]
    async fn translation_is_bounded_and_chunks_large_chapters() {
        let source = "English paragraph. ".repeat(900);
        let translator = Arc::new(EchoTranslator {
            calls: AtomicUsize::new(0),
            delay: Duration::ZERO,
        });
        let handler = TranslateChapterHandler {
            chapter_repo: Arc::new(FixedChapterRepository::new(source.clone())),
            translation_repo: Arc::new(MemoryTranslationRepository::default()),
            translator: translator.clone(),
            permits: Arc::new(Semaphore::new(1)),
        };

        assert!(matches!(
            handler.translate(Uuid::nil(), Uuid::nil(), 1, " \n ").await,
            Err(TranslationError::Validation)
        ));
        assert!(matches!(
            handler
                .translate(Uuid::nil(), Uuid::nil(), 1, "other text")
                .await,
            Err(TranslationError::SourceMismatch)
        ));
        let translated = handler
            .translate(Uuid::nil(), Uuid::nil(), 1, &source)
            .await
            .unwrap();

        assert!(translated.starts_with("译："));
        assert!(translator.calls.load(Ordering::Relaxed) > 1);
    }

    #[tokio::test]
    async fn completed_translation_is_reused_and_source_changes_miss() {
        let chapter = "Chapter one continues.".to_owned();
        let translator = Arc::new(EchoTranslator {
            calls: AtomicUsize::new(0),
            delay: Duration::ZERO,
        });
        let handler = TranslateChapterHandler {
            chapter_repo: Arc::new(FixedChapterRepository::new(chapter.clone())),
            translation_repo: Arc::new(MemoryTranslationRepository::default()),
            translator: translator.clone(),
            permits: Arc::new(Semaphore::new(2)),
        };

        let first = handler
            .translate(Uuid::nil(), Uuid::nil(), 1, "Chapter one")
            .await
            .unwrap();
        let cached = handler
            .translate(Uuid::nil(), Uuid::nil(), 1, "Chapter one")
            .await
            .unwrap();
        let changed = handler
            .translate(Uuid::nil(), Uuid::nil(), 1, &chapter)
            .await
            .unwrap();

        assert_eq!(first, cached);
        assert_ne!(first, changed);
        assert_eq!(translator.calls.load(Ordering::Relaxed), 2);
    }

    #[tokio::test]
    async fn concurrent_cold_requests_have_one_translation_owner() {
        let source = "Concurrent chapter".to_owned();
        let translator = Arc::new(EchoTranslator {
            calls: AtomicUsize::new(0),
            delay: Duration::from_millis(25),
        });
        let handler = TranslateChapterHandler {
            chapter_repo: Arc::new(FixedChapterRepository::new(source.clone())),
            translation_repo: Arc::new(MemoryTranslationRepository::default()),
            translator: translator.clone(),
            permits: Arc::new(Semaphore::new(2)),
        };

        let (first, second) = tokio::join!(
            handler.translate(Uuid::nil(), Uuid::nil(), 1, &source),
            handler.translate(Uuid::nil(), Uuid::nil(), 1, &source),
        );
        assert_eq!(first.is_ok() as u8 + second.is_ok() as u8, 1);
        assert!(matches!(
            first.as_ref().err().or_else(|| second.as_ref().err()),
            Some(TranslationError::InProgress { .. })
        ));
        assert_eq!(translator.calls.load(Ordering::Relaxed), 1);

        let cached = handler
            .translate(Uuid::nil(), Uuid::nil(), 1, &source)
            .await
            .unwrap();
        assert!(cached.starts_with("译："));
        assert_eq!(translator.calls.load(Ordering::Relaxed), 1);
    }
}

#[derive(Debug, thiserror::Error)]
#[error("Persisted import chapters cannot be resumed")]
pub struct ImportChaptersUnusable;

#[derive(Debug, thiserror::Error)]
#[error("The retained source file is missing")]
pub struct ImportSourceMissing;

#[derive(Debug, thiserror::Error)]
#[error("The retained source file cannot be parsed")]
struct ImportSourceInvalid(#[source] anyhow::Error);

#[derive(Debug, thiserror::Error)]
enum ImportAnalysisFailed {
    #[error("Chapter boundary analysis failed")]
    ChapterBoundary(#[source] anyhow::Error),
    #[error("Character analysis failed")]
    Character(#[source] anyhow::Error),
    #[error("Story model analysis failed")]
    StoryModel(#[source] anyhow::Error),
}

#[derive(Debug, thiserror::Error)]
#[error("AI request for story model analysis failed")]
struct CanonProviderFailed(#[source] anyhow::Error);

#[derive(Debug, thiserror::Error)]
#[error("AI story model response could not be validated")]
struct CanonValidationFailed(#[source] anyhow::Error);

#[derive(Debug, thiserror::Error)]
#[error("Story model checkpoint could not be saved")]
struct CanonCheckpointFailed(#[source] anyhow::Error);

fn import_error<T: std::error::Error + 'static>(error: &anyhow::Error) -> Option<&T> {
    error.chain().find_map(|cause| cause.downcast_ref::<T>())
}

fn import_failure_guidance(error: &anyhow::Error) -> (&'static str, &'static str) {
    if import_error::<ImportSourceMissing>(error).is_some() {
        (
            "source_missing",
            "The retained source file is missing; re-upload the source",
        )
    } else if import_error::<SourceFileStorageUnavailable>(error).is_some() {
        (
            "source_storage_unavailable",
            "Source storage is unavailable; retry the import",
        )
    } else if import_error::<ImportChaptersUnusable>(error).is_some() {
        (
            "source_unavailable",
            "No parsed chapters are available; re-upload the source",
        )
    } else if import_error::<ImportSourceInvalid>(error).is_some() {
        (
            "source_invalid",
            "The retained source file cannot be parsed; re-upload the source",
        )
    } else if import_error::<ImportBudgetExceeded>(error).is_some() {
        (
            "processing_budget_exceeded",
            "Import exceeded the processing budget; re-upload a shorter source",
        )
    } else if import_error::<LlmOutputTruncated>(error).is_some() {
        (
            "model_output_truncated",
            "AI response reached its output limit; import a shorter source",
        )
    } else if import_error::<LlmProviderFailure>(error)
        .is_some_and(|e| e.kind == LlmProviderFailureKind::BalanceUnavailable)
    {
        (
            "provider_balance_unavailable",
            "AI provider balance is unavailable; contact the site administrator before retrying",
        )
    } else if import_error::<LlmProviderFailure>(error)
        .is_some_and(|e| e.kind == LlmProviderFailureKind::RequestRejected)
    {
        (
            "provider_request_rejected",
            "AI provider rejected the request; contact the site administrator before retrying",
        )
    } else if import_error::<CanonProviderFailed>(error).is_some() {
        (
            "canon_provider_failed",
            "AI request for story model analysis failed; retry the import",
        )
    } else if import_error::<CanonValidationFailed>(error).is_some() {
        (
            "canon_validation_failed",
            "AI story model response could not be validated; retry the import",
        )
    } else if import_error::<CanonCheckpointFailed>(error).is_some() {
        (
            "canon_checkpoint_failed",
            "Story model checkpoint could not be saved; retry the import",
        )
    } else if let Some(step) = import_error::<ImportAnalysisFailed>(error) {
        match step {
            ImportAnalysisFailed::ChapterBoundary(_) => (
                "chapter_analysis_failed",
                "Chapter boundary analysis did not finish; retry the import",
            ),
            ImportAnalysisFailed::Character(_) => (
                "character_analysis_failed",
                "Character analysis did not finish; retry the import",
            ),
            ImportAnalysisFailed::StoryModel(_) => (
                "canon_analysis_failed",
                "Story model analysis did not finish; retry the import",
            ),
        }
    } else {
        (
            "processing_failed",
            "Import processing failed; retry the import",
        )
    }
}

fn import_failure_guidance_for_attempt(
    error: &anyhow::Error,
    attempt: i64,
) -> (&'static str, &'static str) {
    let (code, message) = import_failure_guidance(error);
    if attempt < MAX_IMPORT_ATTEMPTS {
        return (code, message);
    }
    let message = match code {
        "source_missing"
        | "source_unavailable"
        | "source_invalid"
        | "processing_budget_exceeded"
        | "model_output_truncated" => message,
        "canon_validation_failed" => {
            "AI story model response could not be validated; re-upload the source"
        }
        "provider_balance_unavailable" => {
            "AI provider balance is unavailable; contact the site administrator, then re-upload the source"
        }
        "provider_request_rejected" => {
            "AI provider rejected the request; contact the site administrator, then re-upload the source"
        }
        _ => IMPORT_BUDGET_EXHAUSTED_MESSAGE,
    };
    (code, message)
}

#[cfg(test)]
mod import_failure_guidance_tests {
    use super::*;

    #[test]
    fn typed_failures_publish_safe_reader_guidance_across_attempts() {
        const PRIVATE: &str = "private provider detail";
        const EXHAUSTED: &str = "Import provider budget exhausted; re-upload the source";
        const VALIDATION_RETRY: &str =
            "AI story model response could not be validated; retry the import";
        const VALIDATION_EXHAUSTED: &str =
            "AI story model response could not be validated; re-upload the source";

        let cases = [
            (
                anyhow::Error::from(ImportSourceMissing),
                "source_missing",
                "The retained source file is missing; re-upload the source",
                None,
            ),
            (
                SourceFileStorageUnavailable(anyhow::anyhow!(PRIVATE)).into(),
                "source_storage_unavailable",
                "Source storage is unavailable; retry the import",
                Some(EXHAUSTED),
            ),
            (
                ImportChaptersUnusable.into(),
                "source_unavailable",
                "No parsed chapters are available; re-upload the source",
                None,
            ),
            (
                ImportSourceInvalid(anyhow::anyhow!(PRIVATE)).into(),
                "source_invalid",
                "The retained source file cannot be parsed; re-upload the source",
                None,
            ),
            (
                ImportAnalysisFailed::StoryModel(
                    CanonProviderFailed(ImportBudgetExceeded.into()).into(),
                )
                .into(),
                "processing_budget_exceeded",
                "Import exceeded the processing budget; re-upload a shorter source",
                None,
            ),
            (
                ImportAnalysisFailed::Character(
                    LlmOutputTruncated(anyhow::anyhow!(PRIVATE)).into(),
                )
                .into(),
                "model_output_truncated",
                "AI response reached its output limit; import a shorter source",
                None,
            ),
            (
                ImportAnalysisFailed::Character(
                    LlmProviderFailure {
                        kind: LlmProviderFailureKind::BalanceUnavailable,
                        source: anyhow::anyhow!(PRIVATE),
                    }
                    .into(),
                )
                .into(),
                "provider_balance_unavailable",
                "AI provider balance is unavailable; contact the site administrator before retrying",
                Some("AI provider balance is unavailable; contact the site administrator, then re-upload the source"),
            ),
            (
                ImportAnalysisFailed::Character(
                    LlmProviderFailure {
                        kind: LlmProviderFailureKind::RequestRejected,
                        source: anyhow::anyhow!(PRIVATE),
                    }
                    .into(),
                )
                .into(),
                "provider_request_rejected",
                "AI provider rejected the request; contact the site administrator before retrying",
                Some("AI provider rejected the request; contact the site administrator, then re-upload the source"),
            ),
            (
                ImportAnalysisFailed::StoryModel(CanonProviderFailed(anyhow::anyhow!(PRIVATE)).into())
                    .into(),
                "canon_provider_failed",
                "AI request for story model analysis failed; retry the import",
                Some(EXHAUSTED),
            ),
            (
                CanonValidationFailed(anyhow::anyhow!(PRIVATE)).into(),
                "canon_validation_failed",
                VALIDATION_RETRY,
                Some(VALIDATION_EXHAUSTED),
            ),
            (
                ImportAnalysisFailed::StoryModel(
                    CanonValidationFailed(anyhow::anyhow!(PRIVATE)).into(),
                )
                .into(),
                "canon_validation_failed",
                VALIDATION_RETRY,
                Some(VALIDATION_EXHAUSTED),
            ),
            (
                ImportAnalysisFailed::StoryModel(
                    CanonCheckpointFailed(anyhow::anyhow!(PRIVATE)).into(),
                )
                .into(),
                "canon_checkpoint_failed",
                "Story model checkpoint could not be saved; retry the import",
                Some(EXHAUSTED),
            ),
            (
                ImportAnalysisFailed::ChapterBoundary(anyhow::anyhow!(PRIVATE)).into(),
                "chapter_analysis_failed",
                "Chapter boundary analysis did not finish; retry the import",
                Some(EXHAUSTED),
            ),
            (
                ImportAnalysisFailed::Character(anyhow::anyhow!(PRIVATE)).into(),
                "character_analysis_failed",
                "Character analysis did not finish; retry the import",
                Some(EXHAUSTED),
            ),
            (
                ImportAnalysisFailed::StoryModel(anyhow::anyhow!(PRIVATE)).into(),
                "canon_analysis_failed",
                "Story model analysis did not finish; retry the import",
                Some(EXHAUSTED),
            ),
            (
                anyhow::anyhow!(PRIVATE),
                "processing_failed",
                "Import processing failed; retry the import",
                Some(EXHAUSTED),
            ),
        ];

        for (error, code, initial, exhausted) in cases {
            let exhausted = exhausted.unwrap_or(initial);
            let mut error = error;
            for context in [None, Some("private import context")] {
                if let Some(context) = context {
                    error = error.context(context);
                }
                // Provider policy allows three attempts, including the first claim.
                for (attempt, expected) in
                    [(1, initial), (2, initial), (3, exhausted), (4, exhausted)]
                {
                    let actual = import_failure_guidance_for_attempt(&error, attempt);
                    assert_eq!(
                        actual,
                        (code, expected),
                        "attempt {attempt}, context {context:?}"
                    );
                    let mut novel = Novel::create(Uuid::nil(), "Source".into(), None);
                    novel.mark_error(actual.1.into());
                    let value = serde_json::to_value(novel).unwrap();
                    assert_eq!(value["parse_error"], expected, "{code}, attempt {attempt}");
                    assert!(
                        !value.to_string().contains(PRIVATE),
                        "{code}, attempt {attempt}"
                    );
                    assert!(
                        !value.to_string().contains("private import context"),
                        "{code}, attempt {attempt}"
                    );
                }
            }
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ShelfMutationError {
    #[error("Novel not found")]
    NotFound,
    #[error("Novel privacy cleanup is unavailable")]
    PrivacyCleanup(#[source] anyhow::Error),
    #[error("Shelf mutation failed")]
    Repository(#[source] anyhow::Error),
}

#[derive(Debug, Clone, PartialEq)]
pub enum GameRuleTemplateRequest {
    Ready(GameRuleTemplate),
    InProgress { retry_after_seconds: u64 },
}

#[derive(Debug, thiserror::Error)]
pub enum GameRuleTemplateRequestError {
    #[error("Novel not found")]
    NovelNotFound,
    #[error("Canonical story model is unavailable")]
    CanonUnavailable,
    #[error("Canonical sources cannot support game rules")]
    SourcesUnavailable,
    #[error("Game rule generation budget is exhausted")]
    BudgetExhausted,
    #[error("Game rule repository failed")]
    Repository(#[source] anyhow::Error),
}

const MAX_AVATARS_PER_NOVEL: usize = 30;
const MAX_CONCURRENT_AVATAR_REQUESTS: usize = 6;
const MAX_IMPORT_CHAPTERS: usize = 2_048;
const MAX_BOUNDARY_REPAIR_SEGMENTS: usize = 8;
const MAX_BOUNDARY_REPAIR_ROUNDS: usize = 3;
// 16 KiB canon chunks plus 24 KiB character scans keep the supported 5 MiB
// paste limit below this cap while rejecting the next whole-MiB tier.
const MAX_IMPORT_APPLICATION_DISPATCHES: usize = 640;
// Avatar generation happens only after the fenced import commit. Reserve its
// complete projection allowance so fresh LLM responses, including every
// schema/evidence retry and boundary repair, cannot consume those slots.
const MAX_IMPORT_LLM_DISPATCHES: usize = MAX_IMPORT_APPLICATION_DISPATCHES - MAX_AVATARS_PER_NOVEL;
// A dense 24 KiB scan can shrink below 2 KiB before a typed failure.
const MAX_CHARACTER_SCAN_SPLIT_DEPTH: usize = 4;
const LEASE_HEARTBEAT: Duration = Duration::from_secs(30);
const IMPORT_RECOVERY_INTERVAL: Duration = Duration::from_secs(30);

fn shared_avatar_admission() -> Arc<Semaphore> {
    static ADMISSION: OnceLock<Arc<Semaphore>> = OnceLock::new();
    ADMISSION
        .get_or_init(|| Arc::new(Semaphore::new(MAX_CONCURRENT_AVATAR_REQUESTS)))
        .clone()
}

#[derive(Debug)]
struct ImportLlmDispatchBudget {
    remaining: AtomicUsize,
}

impl ImportLlmDispatchBudget {
    fn new(limit: usize) -> Self {
        Self {
            remaining: AtomicUsize::new(limit),
        }
    }

    // Keep this atomic operation compatible with the pinned Rust 1.98 release images.
    #[allow(deprecated)]
    fn spend(&self) -> std::result::Result<(), ImportBudgetExceeded> {
        self.remaining
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |remaining| {
                remaining.checked_sub(1)
            })
            .map(|_| ())
            .map_err(|_| ImportBudgetExceeded)
    }

    async fn chat_json(
        &self,
        llm: &dyn LlmPort,
        user_id: Uuid,
        task: NovelLlmTask,
        prompt: &str,
    ) -> Result<String> {
        // Spend before dispatch. A transport error can have an unknowable
        // provider outcome, so returning the slot would violate the ceiling.
        self.spend()?;
        llm.chat_json(user_id, task, prompt).await
    }

    async fn chat_json_with_schema(
        &self,
        llm: &dyn LlmPort,
        user_id: Uuid,
        task: NovelLlmTask,
        prompt: &str,
        schema_name: &str,
        schema: &serde_json::Value,
    ) -> Result<String> {
        self.spend()?;
        llm.chat_json_with_schema(user_id, task, prompt, schema_name, schema)
            .await
    }
}

#[derive(Debug, thiserror::Error)]
#[error("Novel import lease was lost")]
struct ImportLeaseLost;

struct LeaseGuard {
    lost: watch::Receiver<bool>,
}

impl LeaseGuard {
    fn start<F: Future<Output = ()> + Send + 'static>(
        task: impl FnOnce(watch::Sender<bool>) -> F,
    ) -> Self {
        let (lost, receiver) = watch::channel(false);
        tokio::spawn(task(lost).in_current_span());
        Self { lost: receiver }
    }

    async fn heartbeat(lost: watch::Sender<bool>, renew: impl AsyncFn() -> bool) {
        let mut heartbeat = tokio::time::interval(LEASE_HEARTBEAT);
        heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        heartbeat.tick().await;
        // A renewal inside the tick handler runs to completion after the guard drops.
        while tokio::select! {
            _ = lost.closed() => return,
            _ = heartbeat.tick() => renew().await,
        } {}
        let _ = lost.send(true);
    }

    fn import(repo: Arc<dyn NovelRepository>, novel_id: Uuid, attempt: i64) -> Self {
        Self::start(|lost| {
            Self::heartbeat(lost, async move || {
                match repo.renew_import(novel_id, attempt).await {
                    Ok(true) => return true,
                    Ok(false) => {
                        warn!(%novel_id, attempt, "novel import lease was fenced")
                    }
                    Err(error) => {
                        error!(%novel_id, attempt, error = ?error, "novel import lease renewal failed")
                    }
                }
                false
            })
        })
    }

    fn game_rules(
        repo: Arc<dyn CanonStoryModelRepository>,
        novel_id: Uuid,
        model_version: i32,
        prompt_version: String,
        attempt: i64,
    ) -> Self {
        Self::start(|lost| {
            Self::heartbeat(lost, async move || {
                match repo
                    .renew_game_rule_generation(novel_id, model_version, &prompt_version, attempt)
                    .await
                {
                    Ok(true) => return true,
                    Ok(false) => {
                        warn!(%novel_id, canon_model_version = model_version, attempt, "game rule generation lease was fenced")
                    }
                    Err(error) => {
                        error!(%novel_id, canon_model_version = model_version, attempt, error = ?error, "game rule generation lease renewal failed")
                    }
                }
                false
            })
        })
    }

    async fn run<T>(&mut self, operation: impl Future<Output = T>) -> Option<T> {
        if *self.lost.borrow() {
            return None;
        }
        tokio::select! {
            biased;
            result = operation => Some(result),
            _ = self.wait_until_lost() => None,
        }
    }

    async fn wait_until_lost(&mut self) {
        while !*self.lost.borrow() && self.lost.changed().await.is_ok() {}
    }
}

fn ensure_import_budget(chapters: &[Chapter]) -> std::result::Result<(), ImportBudgetExceeded> {
    if chapters.len() > MAX_IMPORT_CHAPTERS {
        return Err(ImportBudgetExceeded);
    }
    let character_scans = if needs_chunk_scan(chapters) {
        count_scan_chunks(chapters)
    } else {
        0
    };
    let canon_scans =
        canon_story_extractor::count_scan_chunks(chapters).map_err(|_| ImportBudgetExceeded)?;
    let planned_dispatches = 4usize
        .saturating_add(character_scans)
        .saturating_add(canon_scans)
        .saturating_add(MAX_AVATARS_PER_NOVEL);
    (planned_dispatches <= MAX_IMPORT_APPLICATION_DISPATCHES)
        .then_some(())
        .ok_or(ImportBudgetExceeded)
}

fn prepare_import_command(
    cmd: ImportNovelCommand,
    source_retention_enabled: bool,
) -> Result<PreparedImport> {
    let raw_text = cmd
        .raw_content
        .ok_or_else(|| anyhow::anyhow!("Novel content is required"))?;
    let mut novel = Novel::create(cmd.user_id, cmd.title, cmd.author);
    if let Some(mode) = cmd.deviation_mode {
        novel.set_deviation_mode(mode);
    }
    let source_stage = cmd.source_bytes.is_some() && source_retention_enabled;
    let chapters = if source_stage {
        Vec::new()
    } else {
        let chapters = NovelParserService::parse_chapters(novel.id, &raw_text)?;
        ensure_import_budget(&chapters)?;
        chapters
    };
    Ok(PreparedImport {
        novel,
        chapters,
        source_bytes: cmd.source_bytes,
    })
}

impl NovelCommandHandler {
    fn try_admit_import(
        &self,
        user_id: Uuid,
    ) -> std::result::Result<ImportAdmission, ImportCapacityUnavailable> {
        try_import_admission(&self.import_permits, &self.active_import_users, user_id)
    }

    pub async fn remove_from_shelf(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
    ) -> Result<(), ShelfMutationError> {
        let attached = self
            .novel_repo
            .find_for_user(user_id, novel_id)
            .await
            .map_err(ShelfMutationError::Repository)?
            .is_some();
        if !attached {
            return Err(ShelfMutationError::NotFound);
        }
        if let Err(error) = self.privacy_cleanup.clear_novel(user_id, novel_id).await {
            if let Err(rollback_error) = self.privacy_cleanup.allow_novel(user_id, novel_id).await {
                tracing::warn!(error = ?rollback_error, %user_id, %novel_id, "novel privacy cleanup rollback failed");
            }
            return Err(ShelfMutationError::PrivacyCleanup(error));
        }
        if let Err(error) = self.novel_repo.detach_from_user(user_id, novel_id).await {
            if let Err(rollback_error) = self.privacy_cleanup.allow_novel(user_id, novel_id).await {
                tracing::error!(error = ?rollback_error, %user_id, %novel_id, "novel privacy cleanup rollback failed");
            }
            return Err(ShelfMutationError::Repository(error));
        }
        Ok(())
    }

    pub async fn attach_shared_novel(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
        deviation_mode: DeviationMode,
    ) -> Result<(), ShelfMutationError> {
        let attached = self
            .novel_repo
            .attach_to_user(user_id, novel_id, deviation_mode)
            .await
            .map_err(ShelfMutationError::Repository)?;
        if !attached {
            return Err(ShelfMutationError::NotFound);
        }
        if let Err(error) = self.privacy_cleanup.allow_novel(user_id, novel_id).await {
            // Keep the durable shelf association. The cache tombstone fails
            // closed, and retrying this idempotent request repairs projection.
            return Err(ShelfMutationError::PrivacyCleanup(error));
        }
        Ok(())
    }

    pub async fn request_game_rule_template(
        self: &Arc<Self>,
        user_id: Uuid,
        novel_id: Uuid,
        prompt_version: &str,
    ) -> std::result::Result<GameRuleTemplateRequest, GameRuleTemplateRequestError> {
        if !supported_novel_prompt_version(prompt_version) {
            return Err(GameRuleTemplateRequestError::SourcesUnavailable);
        }
        let novel = self
            .novel_repo
            .find_by_id(novel_id)
            .await
            .map_err(GameRuleTemplateRequestError::Repository)?
            .ok_or(GameRuleTemplateRequestError::NovelNotFound)?;
        if prompt_version == BASIC_GAME_RULE_PROMPT_VERSION && novel.status != NovelStatus::Ready {
            return Err(GameRuleTemplateRequestError::CanonUnavailable);
        }
        let model = self
            .canon_repo
            .find_latest(novel_id)
            .await
            .map_err(GameRuleTemplateRequestError::Repository)?
            .ok_or(GameRuleTemplateRequestError::CanonUnavailable)?;
        if let Some(template) = self
            .canon_repo
            .find_game_rule_template(novel_id, model.model_version, prompt_version)
            .await
            .map_err(GameRuleTemplateRequestError::Repository)?
        {
            return Ok(GameRuleTemplateRequest::Ready(template));
        }
        // Reject missing/oversized input before taking any paid-work claim.
        let prompt = if prompt_version == BASIC_GAME_RULE_PROMPT_VERSION {
            game_rule_generator::build_basic_prompt(&novel.title, &model)
        } else {
            game_rule_generator::build_prompt(&novel.title, &model)
        }
        .map_err(|_| GameRuleTemplateRequestError::SourcesUnavailable)?;
        let attempt = match self
            .canon_repo
            .begin_game_rule_generation(novel_id, model.model_version, prompt_version)
            .await
            .map_err(GameRuleTemplateRequestError::Repository)?
        {
            BeginGameRuleGeneration::Ready(template) => {
                return Ok(GameRuleTemplateRequest::Ready(template));
            }
            BeginGameRuleGeneration::InProgress {
                retry_after_seconds,
            } => {
                return Ok(GameRuleTemplateRequest::InProgress {
                    retry_after_seconds,
                });
            }
            BeginGameRuleGeneration::Exhausted => {
                return Err(GameRuleTemplateRequestError::BudgetExhausted);
            }
            BeginGameRuleGeneration::Acquired { attempt } => attempt,
        };

        self.spawn_game_rule_generation(
            user_id,
            novel,
            model,
            prompt_version.into(),
            prompt,
            attempt,
        );
        Ok(GameRuleTemplateRequest::InProgress {
            retry_after_seconds: 2,
        })
    }

    fn spawn_game_rule_generation(
        self: &Arc<Self>,
        user_id: Uuid,
        novel: Novel,
        model: crate::domain::entities::canon_story_model::CanonStoryModel,
        prompt_version: String,
        prompt: String,
        attempt: i64,
    ) {
        let handler = Arc::clone(self);
        let current_span = tracing::Span::current();
        tokio::spawn(
            async move {
                handler
                    .finish_claimed_game_rule_generation(
                        user_id,
                        novel,
                        model,
                        prompt_version,
                        prompt,
                        attempt,
                    )
                    .await;
            }
            .instrument(current_span),
        );
    }

    async fn finish_claimed_game_rule_generation(
        &self,
        user_id: Uuid,
        novel: Novel,
        model: crate::domain::entities::canon_story_model::CanonStoryModel,
        prompt_version: String,
        prompt: String,
        attempt: i64,
    ) {
        let novel_id = novel.id;
        let generation_started = Instant::now();
        match self
            .generate_claimed_game_rule_template(
                user_id,
                &novel,
                &model,
                &prompt_version,
                &prompt,
                attempt,
            )
            .await
        {
            Ok(_) => {
                info!(
                    %novel_id,
                    canon_model_version = model.model_version,
                    attempt,
                    elapsed_ms = generation_started.elapsed().as_millis(),
                    "game rule template generation completed"
                );
            }
            Err(_error) => {
                tracing::error!(
                    %novel_id,
                    canon_model_version = model.model_version,
                    attempt,
                    elapsed_ms = generation_started.elapsed().as_millis(),
                    error_code = "game_rule_generation_failed",
                    "game rule generation failed"
                );
                if let Err(failure_error) = self
                    .canon_repo
                    .fail_game_rule_generation(
                        novel_id,
                        model.model_version,
                        &prompt_version,
                        attempt,
                        "generation_failed",
                    )
                    .await
                {
                    tracing::error!(
                        %novel_id,
                        canon_model_version = model.model_version,
                        attempt,
                        error = ?failure_error,
                        "failed to persist game rule generation failure"
                    );
                }
            }
        }
    }

    async fn generate_claimed_game_rule_template(
        &self,
        user_id: Uuid,
        novel: &Novel,
        model: &crate::domain::entities::canon_story_model::CanonStoryModel,
        prompt_version: &str,
        prompt: &str,
        attempt: i64,
    ) -> Result<GameRuleTemplate> {
        let basic = prompt_version == BASIC_GAME_RULE_PROMPT_VERSION;
        let allowed_source_chapters = if basic {
            game_rule_generator::basic_source_chapters(model)
        } else {
            game_rule_generator::source_chapters(model)
        };
        let mut lease = LeaseGuard::game_rules(
            self.canon_repo.clone(),
            novel.id,
            model.model_version,
            prompt_version.into(),
            attempt,
        );
        anyhow::ensure!(
            prompt.len() <= game_rule_generator::MAX_GAME_RULE_PROMPT_BYTES,
            "game rule prompt exceeds its byte budget"
        );
        let raw = lease
            .run(
                self.llm
                    .chat_json(user_id, NovelLlmTask::GameRuleGeneration, prompt),
            )
            .await
            .ok_or_else(|| anyhow::anyhow!("game rule generation lease was lost"))??;
        let parse = if basic {
            game_rule_generator::parse_basic_template
        } else {
            game_rule_generator::parse_template
        };
        let template = parse(
            &raw,
            novel.id,
            model.model_version,
            &allowed_source_chapters,
        )?;
        let completed = lease
            .run(
                self.canon_repo
                    .complete_game_rule_generation(&template, attempt),
            )
            .await
            .ok_or_else(|| anyhow::anyhow!("game rule generation lease was lost"))??;
        anyhow::ensure!(completed, "game rule generation completion was fenced");
        drop(lease);
        Ok(template)
    }

    pub fn spawn_import_recovery(
        self: &Arc<Self>,
        mut stop: watch::Receiver<bool>,
    ) -> tokio::task::JoinHandle<()> {
        let handler = self.clone();
        let current_span = tracing::Span::current();
        tokio::spawn(
            async move {
                let mut interval = tokio::time::interval(IMPORT_RECOVERY_INTERVAL);
                interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                while wake_unless_stopped(&mut stop, interval.tick()).await {
                    if let Err(error) = handler.recover_imports_once(&stop).await {
                        error!(error = ?error, "novel import recovery scan failed");
                    }
                }
            }
            .instrument(current_span),
        )
    }

    async fn recover_imports_once(self: &Arc<Self>, stop: &watch::Receiver<bool>) -> Result<()> {
        for candidate in self.novel_repo.recoverable_imports(100).await? {
            if stop_requested(stop) {
                break;
            }
            let Ok(admission) = self.try_admit_import(candidate.user_id) else {
                continue;
            };
            match self
                .novel_repo
                .claim_import(candidate.novel_id, candidate.user_id)
                .await
            {
                Ok(Some(claim)) => self.spawn_claimed_import(claim, admission),
                Ok(None) => {}
                Err(error) => {
                    error!(
                        error = ?error,
                        novel_id = %candidate.novel_id,
                        "recoverable novel import claim failed"
                    );
                }
            }
        }
        Ok(())
    }

    /// Accept an import only after deterministic chapters and its durable job
    /// have committed atomically. Provider enrichment remains asynchronous.
    #[tracing::instrument(
        skip(self, cmd),
        fields(user_id = %cmd.user_id)
    )]
    pub async fn handle_import(self: &Arc<Self>, cmd: ImportNovelCommand) -> Result<Uuid> {
        let mut ids = self.handle_import_batch(vec![cmd]).await?;
        Ok(ids.pop().expect("a non-empty import batch returns one id"))
    }

    /// Atomically accept a bounded set of independent Novel aggregates while
    /// using a short-lived acceptance slot. Only the first durable job is claimed
    /// here; the existing recovery loop claims the remaining pending jobs.
    pub async fn handle_import_batch(
        self: &Arc<Self>,
        commands: Vec<ImportNovelCommand>,
    ) -> Result<Vec<Uuid>> {
        anyhow::ensure!(
            !commands.is_empty() && commands.len() <= MAX_BATCH_IMPORTS,
            "import batch must contain 1-{MAX_BATCH_IMPORTS} novels"
        );
        let user_id = commands[0].user_id;
        anyhow::ensure!(
            commands.iter().all(|command| command.user_id == user_id),
            "import batch must belong to one user"
        );
        info!(batch_size = commands.len(), %user_id, "accepting novel import batch");
        let acceptance = self
            .acceptance_permits
            .clone()
            .try_acquire_owned()
            .map_err(|_| ImportAcceptanceUnavailable)?;
        let source_retention_enabled = self.source_storage.is_some();
        let (mut prepared, _acceptance) = tokio::task::spawn_blocking(move || {
            let prepared = commands
                .into_iter()
                .map(|command| prepare_import_command(command, source_retention_enabled))
                .collect::<Result<Vec<_>>>()?;
            Ok::<_, anyhow::Error>((prepared, acceptance))
        })
        .await
        .map_err(|error| anyhow::anyhow!("chapter parser task failed: {error}"))??;

        for import in &mut prepared {
            retain_source_file(
                &mut import.novel,
                import.source_bytes.take(),
                self.source_storage.as_deref(),
                self.source_deletions.as_ref(),
            )
            .await?;
        }
        let imports = prepared
            .into_iter()
            .map(|prepared| (prepared.novel, prepared.chapters))
            .collect::<Vec<_>>();
        let novel_ids = imports
            .iter()
            .map(|(novel, _)| novel.id)
            .collect::<Vec<_>>();
        if let Err(acceptance_error) = self.novel_repo.create_import_batch(&imports).await {
            let mut cleanup_errors = Vec::new();
            for object_key in imports
                .iter()
                .filter_map(|(novel, _)| novel.file_key.as_deref())
            {
                if let Err(cleanup_error) = self
                    .source_deletions
                    .enqueue_cleanup(object_key, Utc::now())
                    .await
                {
                    error!(
                        error = ?cleanup_error,
                        %object_key,
                        "failed to restore source cleanup after import acceptance failure"
                    );
                    cleanup_errors.push(format!("{object_key}: {cleanup_error:#}"));
                }
            }
            if cleanup_errors.is_empty() {
                return Err(acceptance_error);
            }
            return Err(acceptance_error.context(format!(
                "source cleanup could not be restored for {}",
                cleanup_errors.join(", ")
            )));
        }

        let first_novel_id = novel_ids[0];
        if let Ok(admission) = self.try_admit_import(user_id) {
            match self.novel_repo.claim_import(first_novel_id, user_id).await {
                Ok(Some(claim)) => self.spawn_claimed_import(claim, admission),
                Ok(None) => {
                    info!(novel_id = %first_novel_id, "durable novel import was claimed by another worker");
                }
                Err(error) => {
                    error!(error = ?error, novel_id = %first_novel_id, "durable novel import awaits recovery");
                }
            }
        }
        Ok(novel_ids)
    }

    /// Retry enrichment for an owned failed import using the chapters that were
    /// already persisted. The original upload does not need to be sent again.
    pub async fn retry_import(self: &Arc<Self>, user_id: Uuid, novel_id: Uuid) -> Result<()> {
        let novel = self
            .novel_repo
            .find_by_id(novel_id)
            .await?
            .filter(|novel| novel.user_id == user_id)
            .ok_or(ImportRetryConflict("Novel cannot be retried"))?;
        if !matches!(novel.status, NovelStatus::Error) {
            return Err(ImportRetryConflict("Only failed imports can be retried").into());
        }

        let chapters = self.chapter_repo.find_by_novel(novel_id).await?;
        if chapters_are_importable(&chapters) {
            ensure_import_budget(&chapters)?;
        } else if novel.file_key.is_none() || self.source_storage.is_none() {
            return Err(ImportRetryConflict(
                "No parsed chapters are available; re-upload the source",
            )
            .into());
        }
        // A stage-`source` job with a retained key replays the object; the
        // import budget is enforced again after the replayed split.

        let admission = self.try_admit_import(user_id)?;
        let claim = match self.novel_repo.claim_import(novel_id, user_id).await? {
            Some(claim) => claim,
            None => {
                // A live lease can also reject a claim. Read the stored error
                // before telling the reader to upload the source again.
                let novel = self.novel_repo.find_by_id(novel_id).await?;
                if novel
                    .as_ref()
                    .and_then(|novel| novel.parse_error.as_deref())
                    == Some(IMPORT_BUDGET_EXHAUSTED_MESSAGE)
                {
                    return Err(ImportRetryConflict(IMPORT_BUDGET_EXHAUSTED_MESSAGE).into());
                }
                return Err(ImportRetryConflict("Import cannot be retried").into());
            }
        };
        self.spawn_claimed_import(claim, admission);
        Ok(())
    }

    fn spawn_claimed_import(self: &Arc<Self>, claim: ImportClaim, admission: ImportAdmission) {
        let handler = self.clone();
        let current_span = tracing::Span::current();
        tokio::spawn(
            async move {
                handler.run_claimed_import(claim, admission).await;
            }
            .instrument(current_span),
        );
    }

    async fn run_claimed_import(&self, claim: ImportClaim, admission: ImportAdmission) {
        let mut lease = LeaseGuard::import(self.novel_repo.clone(), claim.novel_id, claim.attempt);
        match lease.run(self.process_import(&claim)).await {
            None => tracing::warn!(
                novel_id = %claim.novel_id,
                attempt = claim.attempt,
                "novel import stopped after losing its lease"
            ),
            Some(Err(error)) if import_error::<ImportLeaseLost>(&error).is_some() => {
                tracing::warn!(
                    novel_id = %claim.novel_id,
                    attempt = claim.attempt,
                    "novel import write was fenced"
                );
            }
            Some(Err(error)) => {
                drop(lease);
                let (code, public_error) =
                    import_failure_guidance_for_attempt(&error, claim.attempt);
                error!(
                    error_code = code,
                    novel_id = %claim.novel_id,
                    attempt = claim.attempt,
                    "novel import processing failed"
                );
                if let Err(failure_error) = self
                    .novel_repo
                    .fail_import(claim.novel_id, claim.attempt, code, public_error)
                    .await
                {
                    error!(
                        error = ?failure_error,
                        novel_id = %claim.novel_id,
                        attempt = claim.attempt,
                        "novel import failure could not be recorded"
                    );
                }
            }
            Some(Ok(characters)) => {
                drop(lease);
                // Core import completion is durable. Cosmetic work no longer
                // holds import admission, but it has its own service-wide cap.
                drop(admission);
                self.generate_avatars(claim.novel_id, &characters).await;
            }
        }
    }

    async fn process_import(&self, claim: &ImportClaim) -> Result<Vec<Character>> {
        let llm_budget = Arc::new(ImportLlmDispatchBudget::new(MAX_IMPORT_LLM_DISPATCHES));
        let mut novel = self
            .novel_repo
            .find_by_id(claim.novel_id)
            .await?
            .filter(|novel| novel.user_id == claim.user_id)
            .ok_or_else(|| anyhow::anyhow!("Novel not found"))?;
        let chapters = match claim.stage {
            ImportStage::Source => self.replay_source_chapters(&novel, claim).await?,
            _ => {
                let chapters = self.chapter_repo.find_by_novel(claim.novel_id).await?;
                if !chapters_are_importable(&chapters) {
                    return Err(ImportChaptersUnusable.into());
                }
                chapters
            }
        };
        let chapters = if matches!(claim.stage, ImportStage::Source | ImportStage::Chapters) {
            self.repair_chapter_boundaries(chapters, claim, llm_budget.clone())
                .await
                .map_err(ImportAnalysisFailed::ChapterBoundary)?
        } else {
            chapters
        };
        ensure_import_budget(&chapters)?;

        let characters = match claim.stage {
            ImportStage::Chapters | ImportStage::Source => self
                .enrich_novel_async(&mut novel, &chapters, claim, llm_budget.clone())
                .await
                .map_err(ImportAnalysisFailed::Character)?,
            ImportStage::Enriched => {
                let characters = self.character_repo.find_by_novel(claim.novel_id).await?;
                if characters.is_empty() {
                    return Err(anyhow::anyhow!("enriched import has no characters"));
                }
                characters
            }
            ImportStage::Completed => return Err(ImportLeaseLost.into()),
        };
        self.complete_canon_async(&novel, &chapters, &characters, claim, llm_budget)
            .await
            .map_err(ImportAnalysisFailed::StoryModel)?;
        Ok(characters)
    }

    /// Rebuild deterministic chapters from the retained source object and
    /// fenced-commit them, advancing the durable stage from `source` to
    /// `chapters` before any application provider dispatch.
    async fn replay_source_chapters(
        &self,
        novel: &Novel,
        claim: &ImportClaim,
    ) -> Result<Vec<Chapter>> {
        let key = novel.file_key.clone().ok_or(ImportSourceMissing)?;
        let storage = self.source_storage.as_ref().ok_or(ImportSourceMissing)?;
        let Some(bytes) = storage
            .get(&key)
            .await
            .map_err(SourceFileStorageUnavailable)?
        else {
            return Err(ImportSourceMissing.into());
        };
        let object_bytes = bytes.len();
        let extractor = self.document_extractor.clone();
        let novel_id = novel.id;
        let chapters = tokio::task::spawn_blocking(move || {
            // The bytes were validated at upload under a server-generated,
            // single-writer key, so magic sniffing is sound for replay: ZIP
            // containers are EPUB, `%PDF-` is PDF, everything else is the
            // stored text upload. This never widens the accepted envelope.
            let mime = if bytes.starts_with(b"PK\x03\x04") {
                "application/epub+zip"
            } else if bytes.starts_with(b"%PDF-") {
                "application/pdf"
            } else {
                "text/plain"
            };
            let text = extractor
                .extract_text(None, Some(mime), &bytes)
                .map_err(|error| ImportSourceInvalid(error.into()))?;
            let chapters =
                NovelParserService::parse_chapters(novel_id, &text).map_err(ImportSourceInvalid)?;
            ensure_import_budget(&chapters)?;
            Ok::<_, anyhow::Error>(chapters)
        })
        .await
        .map_err(|error| anyhow::anyhow!("chapter parser task failed: {error}"))??;
        if !self
            .novel_repo
            .replace_import_chapters(claim.novel_id, claim.attempt, &chapters)
            .await?
        {
            return Err(ImportLeaseLost.into());
        }
        info!(
            novel_id = %claim.novel_id,
            key = %key,
            bytes = object_bytes,
            chapters = chapters.len(),
            "novel import replayed retained source chapters"
        );
        Ok(chapters)
    }

    async fn repair_chapter_boundaries(
        &self,
        mut chapters: Vec<Chapter>,
        claim: &ImportClaim,
        llm_budget: Arc<ImportLlmDispatchBudget>,
    ) -> Result<Vec<Chapter>> {
        let mut repaired_segments = 0usize;
        for round in 1..=MAX_BOUNDARY_REPAIR_ROUNDS {
            let plan = chapter_boundary_detector::plan_repairs(&chapters);
            if plan.is_empty() {
                return Ok(chapters);
            }
            repaired_segments = repaired_segments.saturating_add(plan.len());
            if repaired_segments > MAX_BOUNDARY_REPAIR_SEGMENTS {
                return Err(ImportBudgetExceeded.into());
            }
            info!(
                novel_id = %claim.novel_id,
                round,
                segments = plan.len(),
                "repairing suspicious chapter boundaries"
            );
            let user_id = claim.user_id;
            let results = stream::iter(plan)
                .map(|(index, expected_boundaries)| {
                    let llm = self.llm.clone();
                    let llm_budget = llm_budget.clone();
                    let chapter = chapters[index].clone();
                    async move {
                        let prompt =
                            chapter_boundary_detector::build_prompt(&chapter, expected_boundaries)?;
                        let detection: chapter_boundary_detector::ChapterBoundaryDetection =
                            validated_json(
                                llm.as_ref(),
                                llm_budget.as_ref(),
                                user_id,
                                NovelLlmTask::ChapterBoundaryDetection,
                                &prompt,
                                None,
                                |result| {
                                    chapter_boundary_detector::validate_detection(
                                        result,
                                        &chapter.content,
                                        expected_boundaries,
                                    )
                                    .map_err(Into::into)
                                },
                            )
                            .await?;
                        let parts = chapter_boundary_detector::split_chapter(
                            &chapter,
                            &detection,
                            expected_boundaries,
                        )?;
                        Ok::<_, anyhow::Error>((index, parts))
                    }
                })
                .buffer_unordered(2)
                .collect::<Vec<_>>()
                .await
                .into_iter()
                .collect::<Result<Vec<_>>>()?;
            let repairs = results.into_iter().collect::<HashMap<_, _>>();
            let mut repaired = Vec::new();
            for (index, chapter) in chapters.into_iter().enumerate() {
                match repairs.get(&index) {
                    Some(parts) => repaired.extend(parts.iter().cloned()),
                    None => repaired.push(chapter),
                }
            }
            for (index, chapter) in repaired.iter_mut().enumerate() {
                chapter.chapter_number = i32::try_from(index + 1)
                    .map_err(|_| anyhow::anyhow!("chapter number exceeds i32"))?;
            }
            ensure_import_budget(&repaired)?;
            if !self
                .novel_repo
                .replace_import_chapters(claim.novel_id, claim.attempt, &repaired)
                .await?
            {
                return Err(ImportLeaseLost.into());
            }
            info!(
                novel_id = %claim.novel_id,
                round,
                chapters = repaired.len(),
                "repaired chapter boundaries committed"
            );
            chapters = repaired;
        }
        if chapter_boundary_detector::plan_repairs(&chapters).is_empty() {
            Ok(chapters)
        } else {
            anyhow::bail!("suspicious chapter boundaries remain after repair limit")
        }
    }

    #[tracing::instrument(skip_all, fields(novel_id = %novel.id))]
    async fn enrich_novel_async(
        &self,
        novel: &mut Novel,
        chapters: &[Chapter],
        claim: &ImportClaim,
        llm_budget: Arc<ImportLlmDispatchBudget>,
    ) -> Result<Vec<Character>> {
        let novel_id = novel.id;
        let total_chapters = chapters.len() as i32;
        let title = novel.title.clone();

        // Extract characters and world details from representative samples and a chunked full-text scan.
        info!("Extracting characters for novel {}", novel_id);
        let mut base_extraction = extract_character_summary(
            self.llm.as_ref(),
            llm_budget.as_ref(),
            claim.user_id,
            &title,
            chapters,
        )
        .await?;

        let mut chunk_extractions = Vec::new();
        if needs_chunk_scan(chapters) {
            let scans = build_scan_plan(chapters);
            let user_id = claim.user_id;
            let results = stream::iter(scans.into_iter().enumerate())
                .map(|(index, chunk)| {
                    let llm = self.llm.clone();
                    let llm_budget = llm_budget.clone();
                    let title = title.clone();
                    async move {
                        let extracted = extract_character_scan_chunk(
                            llm.as_ref(),
                            llm_budget.as_ref(),
                            user_id,
                            &title,
                            index,
                            chunk,
                        )
                        .await?;
                        Ok::<_, anyhow::Error>((index, extracted))
                    }
                })
                .buffer_unordered(3)
                .collect::<Vec<_>>()
                .await;
            let mut results = results.into_iter().collect::<Result<Vec<_>>>()?;
            results.sort_by_key(|(index, _)| *index);
            chunk_extractions = results
                .into_iter()
                .flat_map(|(_, extractions)| extractions)
                .collect();
            // The representative sample spans unrelated chapters. Use it for
            // global metadata only; source-ordered chunks own character facts.
            base_extraction.characters.clear();
            base_extraction.relationships.clear();
        }
        let extraction = merge_extractions(base_extraction, chunk_extractions);
        validate_extraction(&extraction)?;

        // Save characters.
        let appearances = first_appearances(&extraction.characters, chapters);
        let characters: Vec<Character> = extraction
            .characters
            .iter()
            .zip(appearances)
            .filter_map(|(ec, first_appearance)| {
                let Some(first_appearance) = first_appearance else {
                    tracing::warn!(
                        reason = "missing_source_first_appearance",
                        "omitting character"
                    );
                    return None;
                };
                let Some(mut character) =
                    Character::from_extraction(novel_id, ec, &extraction.world_summary, &title)
                else {
                    tracing::warn!(reason = "invalid_name", "omitting character");
                    return None;
                };
                character.first_appearance_chapter = Some(first_appearance);
                Some(character)
            })
            .collect();

        if characters.is_empty() {
            return Err(anyhow::anyhow!(
                "No extracted character has a verifiable first appearance"
            ));
        }

        let char_name_to_id: HashMap<String, Uuid> = characters
            .iter()
            .map(|character| (character.name.to_lowercase(), character.id))
            .collect();
        let relationships = extraction
            .relationships
            .iter()
            .filter_map(|relationship| {
                let from_id =
                    char_name_to_id.get(&relationship.from_character.trim().to_lowercase());
                let to_id = char_name_to_id.get(&relationship.to_character.trim().to_lowercase());
                Some(CharacterRelationshipRecord {
                    id: Uuid::new_v4(),
                    novel_id,
                    from_character_id: *from_id?,
                    to_character_id: *to_id?,
                    relationship_type: relationship.relationship_type.clone(),
                    description: Some(relationship.description.clone()),
                    strength: relationship.strength,
                })
            })
            .collect::<Vec<_>>();
        if !self
            .character_repo
            .replace_import(novel_id, claim.attempt, &characters, &relationships)
            .await?
        {
            return Err(ImportLeaseLost.into());
        }

        // Detect narrative branch nodes
        info!("Detecting narrative nodes for novel {}", novel_id);
        let chapter_summaries: Vec<(i32, &str)> = chapters
            .iter()
            .map(|c| (c.chapter_number, c.content.as_str()))
            .collect();
        let node_prompt = node_detector::build_node_detection_prompt(&title, &chapter_summaries);
        let chapter_numbers = chapters
            .iter()
            .map(|chapter| chapter.chapter_number)
            .collect::<Vec<_>>();
        let detection: node_detector::NodeDetectionResult = validated_json(
            self.llm.as_ref(),
            llm_budget.as_ref(),
            claim.user_id,
            NovelLlmTask::NarrativeNodeDetection,
            &node_prompt,
            None,
            |result| {
                node_detector::validate_detection(result, chapter_numbers.iter().copied())
                    .map_err(Into::into)
            },
        )
        .await?;
        let nodes = detection
            .nodes
            .iter()
            .map(|node| (node.chapter_number, node.description.clone()))
            .collect::<Vec<_>>();
        if !self
            .chapter_repo
            .replace_import_nodes(novel_id, claim.attempt, &nodes)
            .await?
        {
            return Err(ImportLeaseLost.into());
        }
        info!(
            "Detected {} narrative nodes for novel {}",
            detection.nodes.len(),
            novel_id
        );

        if !self
            .novel_repo
            .record_import_enrichment(
                novel_id,
                claim.attempt,
                total_chapters,
                &extraction.world_summary,
                &extraction.genre,
            )
            .await?
        {
            return Err(ImportLeaseLost.into());
        }
        novel.record_enrichment(
            total_chapters,
            extraction.world_summary.clone(),
            extraction.genre.clone(),
        );
        Ok(characters)
    }

    async fn complete_canon_async(
        &self,
        novel: &Novel,
        chapters: &[Chapter],
        characters: &[Character],
        claim: &ImportClaim,
        llm_budget: Arc<ImportLlmDispatchBudget>,
    ) -> Result<()> {
        if self.canon_repo.find_latest(novel.id).await?.is_none() {
            info!(novel_id = %novel.id, "Extracting canonical story model");
            let chunks = canon_story_extractor::build_scan_plan(chapters)?;
            let user_id = claim.user_id;
            let resolve = canon_story_extractor::character_reference_resolver(characters);
            let results = stream::iter(chunks.into_iter().enumerate())
                .map(|(position, chunk)| {
                    let llm = self.llm.clone();
                    let llm_budget = llm_budget.clone();
                    let canon_repo = self.canon_repo.clone();
                    let title = novel.title.clone();
                    let novel_id = novel.id;
                    let import_attempt = claim.attempt;
                    let resolve = &resolve;
                    async move {
                        let chunk_index = i32::try_from(chunk.chunk_index)
                            .map_err(|_| anyhow::anyhow!("canon chunk index exceeds i32"))?;
                        let parse = |raw: &str| {
                            let mut extraction = canon_story_extractor::parse_chunk(raw, &chunk)?;
                            resolve(&mut extraction)?;
                            Ok::<_, canon_story_extractor::CanonExtractionError>(extraction)
                        };
                        if let Some(checkpoint) = canon_repo
                            .find_import_checkpoint(
                                novel_id,
                                1,
                                canon_story_extractor::CANON_CHUNK_PROMPT_VERSION,
                                chunk.chapter_number,
                                chunk_index,
                                &chunk.content,
                            )
                            .await?
                        {
                            match parse(&checkpoint) {
                                Ok(extraction) => {
                                    info!(
                                        novel_id = %novel_id,
                                        chapter = chunk.chapter_number,
                                        chunk = chunk.chunk_index,
                                        "resumed canonical extraction checkpoint"
                                    );
                                    return Ok::<_, anyhow::Error>((position, chunk, extraction));
                                }
                                Err(error) => tracing::warn!(
                                    novel_id = %novel_id,
                                    chapter = chunk.chapter_number,
                                    chunk = chunk.chunk_index,
                                    reason_code = error.reason_code(),
                                    "discarding invalid canonical extraction checkpoint"
                                ),
                            }
                        }
                        let base_prompt =
                            canon_story_extractor::build_prompt(&title, &chunk, characters)?;
                        let mut prompt = Cow::Borrowed(base_prompt.as_str());
                        let mut attempt = 1;
                        let extraction = loop {
                            let raw = llm_budget
                                .chat_json(
                                    llm.as_ref(),
                                    user_id,
                                    NovelLlmTask::CanonExtraction,
                                    prompt.as_ref(),
                                )
                                .await
                                .map_err(CanonProviderFailed)?;
                            match parse(&raw) {
                                Ok(parsed) => break parsed,
                                Err(error) => {
                                    tracing::warn!(
                                        novel_id = %novel_id,
                                        chapter = chunk.chapter_number,
                                        chunk = chunk.chunk_index,
                                        attempt,
                                        reason_code = error.reason_code(),
                                        "canonical extraction response failed validation"
                                    );
                                    if attempt == 3 {
                                        return Err(CanonValidationFailed(error.into()).into());
                                    }
                                    prompt = Cow::Owned(canon_retry_prompt(
                                        &base_prompt,
                                        &error.to_string(),
                                    ));
                                    attempt += 1;
                                }
                            }
                        };
                        let extraction_json = serde_json::to_string(&extraction)
                            .map_err(|error| CanonCheckpointFailed(error.into()))?;
                        if !canon_repo
                            .save_import_checkpoint(
                                CanonExtractionCheckpoint {
                                    novel_id,
                                    model_version: 1,
                                    prompt_version:
                                        canon_story_extractor::CANON_CHUNK_PROMPT_VERSION,
                                    chapter_number: chunk.chapter_number,
                                    chunk_index,
                                    is_final: chunk.is_final,
                                    source_content: &chunk.content,
                                    extraction_json: &extraction_json,
                                },
                                import_attempt,
                            )
                            .await
                            .map_err(CanonCheckpointFailed)?
                        {
                            return Err(ImportLeaseLost.into());
                        }
                        Ok::<_, anyhow::Error>((position, chunk, extraction))
                    }
                })
                .buffer_unordered(4)
                .collect::<Vec<_>>()
                .await;
            let mut extracted = results.into_iter().collect::<Result<Vec<_>>>()?;
            extracted.sort_by_key(|(position, _, _)| *position);
            let mut extracted = extracted
                .into_iter()
                .map(|(_, chunk, extraction)| (chunk, extraction))
                .collect::<Vec<_>>();
            if let Some(prompt) =
                canon_story_extractor::build_event_selection_prompt(&novel.title, &extracted)
            {
                let final_chunk = &extracted.last().expect("canon chunks are non-empty").0;
                let chapter_number = final_chunk.chapter_number;
                let chunk_index = i32::try_from(final_chunk.chunk_index)
                    .map_err(|_| anyhow::anyhow!("canon chunk index exceeds i32"))?;
                let checkpoint = self
                    .canon_repo
                    .find_import_checkpoint(
                        novel.id,
                        1,
                        canon_story_extractor::CANON_EVENT_SELECTION_PROMPT_VERSION,
                        chapter_number,
                        chunk_index,
                        &prompt,
                    )
                    .await?;
                let mut checkpointed = false;
                let mut selection = match checkpoint {
                    Some(raw) => {
                        match canon_story_extractor::parse_event_selection(&raw, &extracted) {
                            Ok(selection) => {
                                checkpointed = true;
                                info!(
                                    novel_id = %novel.id,
                                    "resumed canonical event selection checkpoint"
                                );
                                Some(selection)
                            }
                            Err(error) => {
                                tracing::warn!(
                                    novel_id = %novel.id,
                                    reason_code = error.reason_code(),
                                    "discarding invalid canonical event selection checkpoint"
                                );
                                None
                            }
                        }
                    }
                    None => None,
                };
                if selection.is_none() {
                    for schema_attempt in 1..=2 {
                        let raw = llm_budget
                            .chat_json(
                                self.llm.as_ref(),
                                claim.user_id,
                                NovelLlmTask::CanonExtraction,
                                &prompt,
                            )
                            .await
                            .map_err(CanonProviderFailed)?;
                        match canon_story_extractor::parse_event_selection(&raw, &extracted) {
                            Ok(parsed) => {
                                selection = Some(parsed);
                                break;
                            }
                            Err(error) if schema_attempt == 1 => {
                                tracing::warn!(
                                    novel_id = %novel.id,
                                    attempt = schema_attempt,
                                    reason_code = error.reason_code(),
                                    "canonical event grouping response failed validation; retrying"
                                );
                            }
                            Err(error) => {
                                tracing::warn!(
                                    novel_id = %novel.id,
                                    attempt = schema_attempt,
                                    reason_code = error.reason_code(),
                                    "canonical event grouping response failed validation"
                                );
                                return Err(CanonValidationFailed(error.into()).into());
                            }
                        }
                    }
                }
                let selection = selection
                    .ok_or_else(|| anyhow::anyhow!("canonical event selection is missing"))?;
                if !checkpointed {
                    let selection_json = serde_json::to_string(&selection)
                        .map_err(|error| CanonCheckpointFailed(error.into()))?;
                    if !self
                        .canon_repo
                        .save_import_checkpoint(
                            CanonExtractionCheckpoint {
                                novel_id: novel.id,
                                model_version: 1,
                                prompt_version:
                                    canon_story_extractor::CANON_EVENT_SELECTION_PROMPT_VERSION,
                                chapter_number,
                                chunk_index,
                                is_final: true,
                                source_content: &prompt,
                                extraction_json: &selection_json,
                            },
                            claim.attempt,
                        )
                        .await
                        .map_err(CanonCheckpointFailed)?
                    {
                        return Err(ImportLeaseLost.into());
                    }
                }
                canon_story_extractor::apply_event_selection(&mut extracted, &selection)
                    .inspect_err(|error| {
                        tracing::warn!(
                            novel_id = %novel.id,
                            reason_code = error.reason_code(),
                            "canonical event grouping could not be applied"
                        );
                    })?;
            }
            let model = canon_story_extractor::assemble_model(novel.id, 1, &extracted, characters)
                .inspect_err(|error| {
                    tracing::warn!(
                        novel_id = %novel.id,
                        reason_code = error.reason_code(),
                        "canonical story model could not be assembled"
                    );
                })?;
            if !self.canon_repo.insert_import(&model, claim.attempt).await? {
                return Err(ImportLeaseLost.into());
            }
        }
        if !self
            .novel_repo
            .complete_import(novel.id, claim.attempt)
            .await?
        {
            return Err(ImportLeaseLost.into());
        }
        info!(
            novel_id = %novel.id,
            chapters = chapters.len(),
            characters = characters.len(),
            "novel import completed"
        );
        Ok(())
    }

    async fn generate_avatars(&self, novel_id: Uuid, characters: &[Character]) {
        // ponytail: discover every character; cap cosmetic avatar cost until demand proves otherwise.
        if characters.len() > MAX_AVATARS_PER_NOVEL {
            info!(
                novel_id = %novel_id,
                skipped = characters.len() - MAX_AVATARS_PER_NOVEL,
                "avatar generation capped; all characters remain available"
            );
        }
        let avatar_jobs = characters
            .iter()
            .take(MAX_AVATARS_PER_NOVEL)
            .filter_map(|character| {
                character
                    .appearance
                    .clone()
                    .map(|appearance| (character.id, appearance))
            });
        let avatar_admission = shared_avatar_admission();
        stream::iter(avatar_jobs)
            .for_each_concurrent(3, |(character_id, appearance)| {
                let character_repo = self.character_repo.clone();
                let image_client = self.image_client.clone();
                let avatar_admission = avatar_admission.clone();
                async move {
                    if let Err(_error) = Self::generate_avatar(
                        character_id,
                        &appearance,
                        character_repo,
                        image_client,
                        avatar_admission,
                    )
                    .await
                    {
                        error!(error_code = "avatar_generation_failed", %character_id, "avatar generation failed");
                    }
                }
            })
            .await;
    }

    async fn generate_avatar(
        character_id: Uuid,
        appearance: &str,
        character_repo: Arc<dyn CharacterRepository>,
        image_client: Arc<dyn ImagePort>,
        avatar_admission: Arc<Semaphore>,
    ) -> Result<()> {
        let _permit = avatar_admission
            .acquire_owned()
            .await
            .map_err(|_| anyhow::anyhow!("avatar admission closed"))?;
        let appearance: String = appearance.chars().take(2_000).collect();
        let prompt = format!(
            "Portrait of a fictional character. {appearance}. \
            Anime/illustration style, high quality, detailed face, \
            dramatic lighting, cosmic background with stars.",
            appearance = appearance
        );
        let url = image_client.generate(&prompt).await?;
        character_repo.set_avatar(character_id, &url).await?;
        Ok(())
    }
}

fn source_file_key(user_id: Uuid, novel_id: Uuid) -> String {
    format!("source-files/{user_id}/{novel_id}")
}

async fn retain_source_file(
    novel: &mut Novel,
    source_bytes: Option<bytes::Bytes>,
    storage: Option<&dyn SourceFileStorage>,
    deletions: &dyn SourceFileDeletionRepository,
) -> Result<()> {
    let (Some(data), Some(storage)) = (source_bytes, storage) else {
        return Ok(());
    };
    let key = source_file_key(novel.user_id, novel.id);
    deletions
        .reserve_upload(&key, Utc::now() + ChronoDuration::minutes(5))
        .await?;
    storage
        .put(&key, data)
        .await
        .map_err(SourceFileStorageUnavailable)?;
    novel.retain_source_file(key);
    Ok(())
}

#[cfg(test)]
mod import_budget_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct AvatarRepository;

    #[async_trait::async_trait]
    impl CharacterRepository for AvatarRepository {
        async fn replace_import(
            &self,
            _novel_id: Uuid,
            _attempt: i64,
            _characters: &[Character],
            _relationships: &[CharacterRelationshipRecord],
        ) -> Result<bool> {
            unreachable!("unused test repository method")
        }

        async fn find_by_novel(&self, _novel_id: Uuid) -> Result<Vec<Character>> {
            unreachable!("unused test repository method")
        }

        async fn find_by_id(&self, _id: Uuid) -> Result<Option<Character>> {
            unreachable!("unused test repository method")
        }

        async fn set_avatar(&self, _character_id: Uuid, _avatar_url: &str) -> Result<()> {
            Ok(())
        }

        async fn find_relationships(
            &self,
            _novel_id: Uuid,
        ) -> Result<Vec<CharacterRelationshipRecord>> {
            unreachable!("unused test repository method")
        }
    }

    #[derive(Default)]
    struct CountingImage {
        active: AtomicUsize,
        maximum: AtomicUsize,
    }

    #[async_trait::async_trait]
    impl ImagePort for CountingImage {
        async fn generate(&self, _prompt: &str) -> Result<String> {
            let active = self.active.fetch_add(1, Ordering::SeqCst) + 1;
            self.maximum.fetch_max(active, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(20)).await;
            self.active.fetch_sub(1, Ordering::SeqCst);
            Ok("https://example.invalid/avatar.png".into())
        }
    }

    struct RecordingStorage {
        events: Arc<Mutex<Vec<&'static str>>>,
        fail: bool,
    }

    #[async_trait::async_trait]
    impl SourceFileStorage for RecordingStorage {
        async fn put(&self, _key: &str, _data: bytes::Bytes) -> Result<()> {
            self.events.lock().unwrap().push("put");
            if self.fail {
                anyhow::bail!("simulated S3 failure");
            }
            Ok(())
        }

        async fn get(&self, _key: &str) -> Result<Option<bytes::Bytes>> {
            self.events.lock().unwrap().push("get");
            Ok(None)
        }

        async fn delete(&self, _key: &str) -> Result<()> {
            Ok(())
        }
    }

    struct RecordingDeletions(Arc<Mutex<Vec<&'static str>>>);

    #[async_trait::async_trait]
    impl SourceFileDeletionRepository for RecordingDeletions {
        async fn reserve_upload(
            &self,
            _object_key: &str,
            _not_before: chrono::DateTime<Utc>,
        ) -> Result<()> {
            self.0.lock().unwrap().push("enqueue");
            Ok(())
        }

        async fn enqueue_cleanup(
            &self,
            _object_key: &str,
            _not_before: chrono::DateTime<Utc>,
        ) -> Result<()> {
            self.0.lock().unwrap().push("cleanup");
            Ok(())
        }

        async fn due(
            &self,
            _limit: i64,
        ) -> Result<Vec<crate::domain::repositories::PendingSourceFileDeletion>> {
            Ok(vec![])
        }

        async fn complete(&self, _object_key: &str, _claim_token: &str) -> Result<()> {
            Ok(())
        }

        async fn retry(
            &self,
            _object_key: &str,
            _claim_token: &str,
            _error: &str,
            _not_before: chrono::DateTime<Utc>,
        ) -> Result<()> {
            Ok(())
        }
    }

    #[test]
    fn import_budget_accepts_paste_limit_and_rejects_provider_fanout() {
        let novel_id = Uuid::new_v4();
        let at_paste_limit = vec![Chapter::new(novel_id, 1, None, "a".repeat(5 * 1024 * 1024))];
        let above_budget = vec![Chapter::new(novel_id, 1, None, "a".repeat(6 * 1024 * 1024))];

        assert_eq!(build_scan_plan(&at_paste_limit).len(), 221);
        assert_eq!(
            canon_story_extractor::build_scan_plan(&at_paste_limit)
                .unwrap()
                .len(),
            328
        );
        assert_eq!(MAX_IMPORT_LLM_DISPATCHES, 610);
        assert!(ensure_import_budget(&at_paste_limit).is_ok());
        assert!(ensure_import_budget(&above_budget).is_err());
    }

    #[test]
    fn import_budget_includes_the_640th_dispatch() {
        // With this ASCII length one more byte starts a new character scan.
        let mut chapters = vec![Chapter::new(Uuid::nil(), 1, None, "a".repeat(5_791_108))];
        assert_eq!(count_scan_chunks(&chapters), 244);
        assert_eq!(
            canon_story_extractor::count_scan_chunks(&chapters).unwrap(),
            362
        );
        assert_eq!(4 + 244 + 362 + MAX_AVATARS_PER_NOVEL, 640);
        assert!(ensure_import_budget(&chapters).is_ok());

        chapters[0].content.push('a');
        assert_eq!(count_scan_chunks(&chapters), 245);
        assert_eq!(
            canon_story_extractor::count_scan_chunks(&chapters).unwrap(),
            362
        );
        assert!(ensure_import_budget(&chapters).is_err());
    }

    #[test]
    fn import_admission_is_per_user_and_service_wide() {
        let permits = Arc::new(Semaphore::new(2));
        let users = Arc::new(Mutex::new(HashSet::new()));
        let first_user = Uuid::new_v4();
        let second_user = Uuid::new_v4();
        let first = try_import_admission(&permits, &users, first_user).unwrap();
        assert!(try_import_admission(&permits, &users, first_user).is_err());
        let second = try_import_admission(&permits, &users, second_user).unwrap();
        assert!(try_import_admission(&permits, &users, Uuid::new_v4()).is_err());
        drop(first);
        drop(second);
        assert!(try_import_admission(&permits, &users, first_user).is_ok());
    }

    #[test]
    fn durable_completion_releases_import_admission_before_optional_work() {
        let permits = Arc::new(Semaphore::new(1));
        let users = Arc::new(Mutex::new(HashSet::new()));
        let user_id = Uuid::new_v4();
        let admission = try_import_admission(&permits, &users, user_id).unwrap();

        drop(admission);
        assert_eq!(permits.available_permits(), 1);
        assert!(!users.lock().unwrap().contains(&user_id));
        let next = try_import_admission(&permits, &users, user_id);
        assert!(next.is_ok());
    }

    #[tokio::test]
    async fn avatar_requests_share_a_service_wide_admission_cap() {
        let permits = Arc::new(Semaphore::new(2));
        let repository: Arc<dyn CharacterRepository> = Arc::new(AvatarRepository);
        let image = Arc::new(CountingImage::default());
        let results = stream::iter(0..6)
            .map(|_| {
                let repository = repository.clone();
                let image_client: Arc<dyn ImagePort> = image.clone();
                let permits = permits.clone();
                async move {
                    NovelCommandHandler::generate_avatar(
                        Uuid::new_v4(),
                        "silver hair",
                        repository,
                        image_client,
                        permits,
                    )
                    .await
                }
            })
            .buffer_unordered(6)
            .collect::<Vec<_>>()
            .await;

        assert!(results.into_iter().all(|result| result.is_ok()));
        assert_eq!(image.maximum.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn source_file_key_ignores_untrusted_file_names() {
        let user_id = Uuid::nil();
        let novel_id = Uuid::from_u128(1);
        assert_eq!(
            source_file_key(user_id, novel_id),
            "source-files/00000000-0000-0000-0000-000000000000/00000000-0000-0000-0000-000000000001"
        );
    }

    #[tokio::test]
    async fn source_retention_queues_cleanup_before_write_and_binds_only_on_success() {
        let events = Arc::new(Mutex::new(vec![]));
        let deletions = RecordingDeletions(events.clone());
        let mut novel = Novel::create(Uuid::new_v4(), "test".into(), None);
        retain_source_file(
            &mut novel,
            Some(bytes::Bytes::from_static(b"novel")),
            Some(&RecordingStorage {
                events: events.clone(),
                fail: false,
            }),
            &deletions,
        )
        .await
        .unwrap();
        assert_eq!(*events.lock().unwrap(), ["enqueue", "put"]);
        assert!(novel.file_key.is_some());

        events.lock().unwrap().clear();
        let mut failed_novel = Novel::create(Uuid::new_v4(), "test".into(), None);
        let error = retain_source_file(
            &mut failed_novel,
            Some(bytes::Bytes::from_static(b"novel")),
            Some(&RecordingStorage {
                events: events.clone(),
                fail: true,
            }),
            &deletions,
        )
        .await
        .unwrap_err();
        assert!(error
            .downcast_ref::<SourceFileStorageUnavailable>()
            .is_some());
        assert_eq!(*events.lock().unwrap(), ["enqueue", "put"]);
        assert!(failed_novel.file_key.is_none());
    }
}

const MAX_READER_IDENTITY_CHARS: usize = 200;
const MAX_LORE_QUERY_CHARS: usize = 1_000;
const MAX_LORE_RESULTS: usize = 5;

#[derive(Debug, thiserror::Error)]
pub enum ReadingProgressError {
    #[error("Novel not found")]
    NotFound,
    #[error("Character not found")]
    CharacterNotFound,
    #[error("Reader identity is unavailable at current progress")]
    IdentityUnavailable,
    #[error("Reading progress or identity changed")]
    Changed,
    #[error("{0}")]
    Validation(String),
    #[error("Reading progress operation failed")]
    Internal(#[source] anyhow::Error),
}

/// Public character contract bounded by the caller's persisted reading progress.
/// The stored `Character` remains canonical; this DTO is the only shape exposed
/// by progress-aware character reads.
#[derive(Debug, Clone, Serialize)]
pub struct ProgressBoundCharacter {
    pub id: Uuid,
    pub novel_id: Uuid,
    pub name: String,
    pub first_appearance_chapter: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chapter_chat_through: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chapter_chat_v1: Option<ChapterChatContextV1>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aliases: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<CharacterRole>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub personality: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaking_style: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub appearance: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar_status: Option<AvatarStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub persona_source_chapter_high_water: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub world_summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<DateTime<Utc>>,
}

const MAX_CHAPTER_CHAT_EXCERPT_CHARS: usize = 1_200;

#[derive(Debug, Clone, Serialize)]
pub struct ChapterChatContextV1 {
    pub through_chapter: i32,
    pub source_chapter: i32,
    pub excerpt: String,
}

impl ProgressBoundCharacter {
    fn partial(character: &Character, first_appearance_chapter: i32) -> Self {
        Self {
            id: character.id,
            novel_id: character.novel_id,
            name: character.name.clone(),
            first_appearance_chapter,
            chapter_chat_through: None,
            chapter_chat_v1: None,
            aliases: None,
            role: None,
            description: None,
            personality: None,
            background: None,
            speaking_style: None,
            appearance: None,
            avatar_url: None,
            avatar_status: None,
            persona_source_chapter_high_water: None,
            world_summary: None,
            created_at: None,
            updated_at: None,
        }
    }

    fn full(
        character: &Character,
        first_appearance_chapter: i32,
        total_chapters: i32,
        world_summary: &str,
    ) -> Self {
        Self {
            id: character.id,
            novel_id: character.novel_id,
            name: character.name.clone(),
            first_appearance_chapter,
            chapter_chat_through: None,
            chapter_chat_v1: None,
            aliases: Some(character.aliases.clone()),
            role: Some(character.role.clone()),
            description: character.description.clone(),
            personality: character.personality.clone(),
            background: character.background.clone(),
            speaking_style: character.speaking_style.clone(),
            appearance: character.appearance.clone(),
            avatar_url: character.avatar_url.clone(),
            avatar_status: Some(character.avatar_status.clone()),
            persona_source_chapter_high_water: Some(total_chapters),
            world_summary: Some(world_summary.to_owned()),
            created_at: Some(character.created_at),
            updated_at: Some(character.updated_at),
        }
    }
}

fn persona_is_complete(novel: &Novel, current_chapter: i32) -> bool {
    novel.status == NovelStatus::Ready
        && novel.total_chapters > 0
        && current_chapter == novel.total_chapters
}

fn progress_bound_character(
    character: &Character,
    novel: &Novel,
    current_chapter: i32,
    canonical_name_source_proven: bool,
) -> Option<ProgressBoundCharacter> {
    if !character_name_is_canonical(&character.name) {
        return None;
    }
    let first_appearance_chapter = character
        .first_appearance_chapter
        .filter(|chapter| (1..=current_chapter).contains(chapter))?;

    if persona_is_complete(novel, current_chapter) {
        let world_summary = novel.world_summary.as_deref().filter(|summary| {
            !summary.trim().is_empty() && summary.chars().count() <= MAX_WORLD_SUMMARY_CHARS
        })?;
        Some(ProgressBoundCharacter::full(
            character,
            first_appearance_chapter,
            novel.total_chapters,
            world_summary,
        ))
    } else {
        canonical_name_source_proven
            .then(|| ProgressBoundCharacter::partial(character, first_appearance_chapter))
    }
}

fn known_character_names<'a>(
    characters: &'a [Character],
    source_chapters: &HashMap<i32, Chapter>,
) -> HashSet<&'a str> {
    if source_chapters.is_empty() {
        return HashSet::new();
    }
    characters
        .iter()
        .flat_map(|character| {
            std::iter::once(character.name.as_str())
                .chain(character.aliases.iter().map(String::as_str))
        })
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect()
}

fn canonical_name_is_source_proven(
    character: &Character,
    known_names: &HashSet<&str>,
    source_chapters: &HashMap<i32, Chapter>,
) -> bool {
    canonical_name_source_match(character, known_names, source_chapters).is_some()
}

fn canonical_name_source_match<'a>(
    character: &Character,
    known_names: &HashSet<&str>,
    source_chapters: &'a HashMap<i32, Chapter>,
) -> Option<(&'a Chapter, usize)> {
    let first = character.first_appearance_chapter?;
    let chapter = source_chapters.get(&first)?;
    if chapter.novel_id != character.novel_id || chapter.chapter_number != first {
        return None;
    }
    let offset = source_name_offset(&chapter.content, &character.name, known_names)?;
    Some((chapter, offset))
}

fn chapter_chat_checkpoint(novel: &Novel, progress: &ReadingProgressRecord) -> Option<i32> {
    (novel.status == NovelStatus::Ready
        && (1..novel.total_chapters).contains(&progress.current_chapter)
        && progress.reader_identity_type == "self"
        && progress.reader_character_id.is_none())
    .then_some(progress.current_chapter)
}

fn chapter_chat_excerpt(source: &str, offset: usize, name: &str) -> Option<String> {
    let name_chars = name.chars().count();
    let surrounding = MAX_CHAPTER_CHAT_EXCERPT_CHARS.checked_sub(name_chars)?;
    let start = source[..offset]
        .char_indices()
        .rev()
        .nth(surrounding / 2)
        .map_or(0, |(start, ch)| start + ch.len_utf8());
    Some(
        source[start..]
            .chars()
            .take(MAX_CHAPTER_CHAT_EXCERPT_CHARS)
            .collect(),
    )
}

fn validate_chapter_number(
    chapter: i32,
    total_chapters: i32,
) -> std::result::Result<(), ReadingProgressError> {
    if chapter < 1 || chapter > total_chapters {
        return Err(ReadingProgressError::Validation(format!(
            "chapter must be between 1 and {total_chapters}"
        )));
    }
    Ok(())
}

fn normalize_identity_name(
    identity_name: Option<String>,
) -> std::result::Result<Option<String>, ReadingProgressError> {
    if identity_name
        .as_deref()
        .is_some_and(|name| name.chars().any(char::is_control))
    {
        return Err(ReadingProgressError::Validation(
            "identity_name must not contain control characters".into(),
        ));
    }
    let identity_name = identity_name
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty());
    if identity_name
        .as_deref()
        .is_some_and(|name| name.chars().count() > MAX_READER_IDENTITY_CHARS)
    {
        return Err(ReadingProgressError::Validation(format!(
            "identity_name must not exceed {MAX_READER_IDENTITY_CHARS} characters"
        )));
    }
    Ok(identity_name)
}

fn character_name_is_canonical(name: &str) -> bool {
    normalize_identity_name(Some(name.to_owned()))
        .is_ok_and(|normalized| normalized.as_deref() == Some(name))
}

fn validate_character_appearance(
    first_appearance_chapter: Option<i32>,
    current_chapter: i32,
) -> std::result::Result<(), ReadingProgressError> {
    if !first_appearance_chapter.is_some_and(|chapter| (1..=current_chapter).contains(&chapter)) {
        return Err(ReadingProgressError::Validation(
            "reader character appearance is unknown or later than the current chapter".into(),
        ));
    }
    Ok(())
}

fn normalize_lore_query(query: &str) -> std::result::Result<String, ReadingProgressError> {
    let query = query.split_whitespace().collect::<Vec<_>>().join(" ");
    if query.is_empty() {
        return Err(ReadingProgressError::Validation(
            "lore query must not be empty".into(),
        ));
    }
    if query.chars().count() > MAX_LORE_QUERY_CHARS {
        return Err(ReadingProgressError::Validation(format!(
            "lore query must not exceed {MAX_LORE_QUERY_CHARS} characters"
        )));
    }
    Ok(query)
}

fn lore_chapter_limit(
    requested: i32,
    current: i32,
) -> std::result::Result<i32, ReadingProgressError> {
    if requested < 1 {
        return Err(ReadingProgressError::Validation(
            "max_chapter must be at least 1".into(),
        ));
    }
    Ok(requested.min(current))
}

pub struct ReadingProgressHandler {
    pub novel_repo: Arc<dyn NovelRepository>,
    pub chapter_repo: Arc<dyn ChapterRepository>,
    pub character_repo: Arc<dyn CharacterRepository>,
    pub canon_repo: Arc<dyn CanonStoryModelRepository>,
    pub progress_repo: Arc<dyn ReadingProgressRepository>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProgressRead {
    Initialize,
    Saved,
    MonotonicAdvance,
}

impl ReadingProgressHandler {
    async fn owned_novel(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
    ) -> std::result::Result<crate::domain::entities::novel::Novel, ReadingProgressError> {
        match self
            .novel_repo
            .find_for_user(user_id, novel_id)
            .await
            .map_err(ReadingProgressError::Internal)?
        {
            Some(novel) => Ok(novel),
            _ => Err(ReadingProgressError::NotFound),
        }
    }

    async fn progress_for_novel(
        &self,
        user_id: Uuid,
        novel: &Novel,
        read: ProgressRead,
    ) -> std::result::Result<ReadingProgressRecord, ReadingProgressError> {
        let progress = self
            .persisted_progress_for_novel(user_id, novel, read)
            .await?;
        if self
            .chapter_repo
            .find_by_number(novel.id, progress.current_chapter)
            .await
            .map_err(ReadingProgressError::Internal)?
            .is_none()
        {
            return Err(ReadingProgressError::Internal(anyhow::anyhow!(
                "persisted reading progress points to a missing chapter"
            )));
        }
        Ok(progress)
    }

    async fn persisted_progress_for_novel(
        &self,
        user_id: Uuid,
        novel: &Novel,
        read: ProgressRead,
    ) -> std::result::Result<ReadingProgressRecord, ReadingProgressError> {
        if novel.total_chapters < 1 {
            return Err(ReadingProgressError::Validation(
                "novel has no readable chapters".into(),
            ));
        }
        let progress = if read == ProgressRead::Saved {
            self.progress_repo
                .get(user_id, novel.id)
                .await
                .map_err(ReadingProgressError::Internal)?
                .ok_or(ReadingProgressError::NotFound)?
        } else {
            self.progress_repo
                .get_or_create(user_id, novel.id, novel.deviation_mode.to_str())
                .await
                .map_err(ReadingProgressError::Internal)?
        };
        validate_chapter_number(progress.current_chapter, novel.total_chapters).map_err(|_| {
            ReadingProgressError::Internal(anyhow::anyhow!(
                "persisted reading progress points outside the novel"
            ))
        })?;
        Ok(progress)
    }

    async fn source_chapters_for(
        &self,
        novel_id: Uuid,
        chapter_numbers: HashSet<i32>,
    ) -> std::result::Result<HashMap<i32, Chapter>, ReadingProgressError> {
        if chapter_numbers.is_empty() {
            return Ok(HashMap::new());
        }
        let numbers = chapter_numbers.iter().copied().collect::<Vec<_>>();
        let rows = self
            .chapter_repo
            .find_by_numbers(novel_id, &numbers)
            .await
            .map_err(ReadingProgressError::Internal)?;
        let mut chapters = HashMap::with_capacity(rows.len());
        for chapter in rows {
            let number = chapter.chapter_number;
            if chapter.novel_id != novel_id
                || !chapter_numbers.contains(&number)
                || chapters.insert(number, chapter).is_some()
            {
                return Err(ReadingProgressError::Internal(anyhow::anyhow!(
                    "chapter evidence query returned invalid rows"
                )));
            }
        }
        Ok(chapters)
    }

    pub async fn get(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
    ) -> std::result::Result<ReadingProgressRecord, ReadingProgressError> {
        self.validated_progress(user_id, novel_id, ProgressRead::Initialize)
            .await
    }

    pub async fn get_saved(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
    ) -> std::result::Result<ReadingProgressRecord, ReadingProgressError> {
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            self.validated_progress(user_id, novel_id, ProgressRead::Saved),
        )
        .await
        .map_err(|_| ReadingProgressError::Internal(anyhow::anyhow!("saved progress deadline")))?
    }

    async fn validated_progress(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
        read: ProgressRead,
    ) -> std::result::Result<ReadingProgressRecord, ReadingProgressError> {
        let novel = self.owned_novel(user_id, novel_id).await?;
        let initial_progress = self.progress_for_novel(user_id, &novel, read).await?;
        let identity_source = if let Some(character_id) = initial_progress.reader_character_id {
            let characters = self
                .character_repo
                .find_by_novel(novel_id)
                .await
                .map_err(ReadingProgressError::Internal)?;
            let chapters = if persona_is_complete(&novel, initial_progress.current_chapter) {
                HashMap::new()
            } else {
                let chapter_numbers = characters
                    .iter()
                    .find(|character| character.id == character_id)
                    .and_then(|character| character.first_appearance_chapter)
                    .filter(|chapter| (1..=initial_progress.current_chapter).contains(chapter))
                    .into_iter()
                    .collect();
                self.source_chapters_for(novel_id, chapter_numbers).await?
            };
            Some((character_id, characters, chapters))
        } else {
            None
        };

        // This is deliberately the final await. The response is projected only
        // from this persisted snapshot and the source evidence loaded above.
        let progress = self
            .persisted_progress_for_novel(user_id, &novel, read)
            .await?;
        // Concurrent monotonic advances need no character source evidence in
        // self mode. Ordinary reads, rewinds and identity changes stay strict.
        if (progress.current_chapter != initial_progress.current_chapter
            && !(read == ProgressRead::MonotonicAdvance
                && initial_progress.reader_identity_type == "self"
                && progress.current_chapter > initial_progress.current_chapter))
            || progress.reader_identity != initial_progress.reader_identity
            || progress.reader_identity_type != initial_progress.reader_identity_type
            || progress.reader_character_id != initial_progress.reader_character_id
        {
            return Err(ReadingProgressError::Internal(anyhow::anyhow!(
                "persisted reading progress changed during validation"
            )));
        }

        let persisted_identity = normalize_identity_name(progress.reader_identity.clone())
            .map_err(|_| ReadingProgressError::IdentityUnavailable)?;
        if persisted_identity != progress.reader_identity {
            return Err(ReadingProgressError::IdentityUnavailable);
        }
        match ReaderIdentityType::from_str(&progress.reader_identity_type) {
            Some(ReaderIdentityType::Self_) if progress.reader_character_id.is_none() => {}
            Some(ReaderIdentityType::Character) => {
                let character_id = progress
                    .reader_character_id
                    .ok_or(ReadingProgressError::IdentityUnavailable)?;
                let Some((loaded_id, characters, source_chapters)) = identity_source.as_ref()
                else {
                    return Err(ReadingProgressError::IdentityUnavailable);
                };
                let Some(character) = (*loaded_id == character_id)
                    .then(|| {
                        characters
                            .iter()
                            .find(|character| character.id == character_id)
                    })
                    .flatten()
                else {
                    return Err(ReadingProgressError::IdentityUnavailable);
                };
                if character.novel_id != novel_id
                    || validate_character_appearance(
                        character.first_appearance_chapter,
                        progress.current_chapter,
                    )
                    .is_err()
                    || !character_name_is_canonical(&character.name)
                {
                    return Err(ReadingProgressError::IdentityUnavailable);
                }
                let known_names = known_character_names(characters, source_chapters);
                if !persona_is_complete(&novel, progress.current_chapter)
                    && !canonical_name_is_source_proven(character, &known_names, source_chapters)
                {
                    return Err(ReadingProgressError::IdentityUnavailable);
                }
                if progress.reader_identity.as_deref() != Some(character.name.as_str()) {
                    return Err(ReadingProgressError::IdentityUnavailable);
                }
            }
            _ => {
                return Err(ReadingProgressError::IdentityUnavailable);
            }
        }
        Ok(progress)
    }

    pub async fn update_chapter(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
        chapter: i32,
    ) -> std::result::Result<(), ReadingProgressError> {
        let novel = self.owned_novel(user_id, novel_id).await?;
        self.progress_for_novel(user_id, &novel, ProgressRead::Initialize)
            .await?;
        validate_chapter_number(chapter, novel.total_chapters)?;
        if self
            .chapter_repo
            .find_by_number(novel_id, chapter)
            .await
            .map_err(ReadingProgressError::Internal)?
            .is_none()
        {
            return Err(ReadingProgressError::Validation(
                "chapter does not exist".into(),
            ));
        }

        self.progress_repo
            .update_chapter(user_id, novel_id, chapter)
            .await
            .map_err(ReadingProgressError::Internal)
    }

    pub async fn advance_chapter(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
        chapter: i32,
        expected_current_chapter: Option<i32>,
    ) -> std::result::Result<ReadingProgressRecord, ReadingProgressError> {
        let novel = self.owned_novel(user_id, novel_id).await?;
        self.validated_progress(user_id, novel_id, ProgressRead::MonotonicAdvance)
            .await?;
        validate_chapter_number(chapter, novel.total_chapters)?;
        if let Some(expected) = expected_current_chapter {
            validate_chapter_number(expected, novel.total_chapters)?;
        }
        if self
            .chapter_repo
            .find_by_number(novel_id, chapter)
            .await
            .map_err(ReadingProgressError::Internal)?
            .is_none()
        {
            return Err(ReadingProgressError::Validation(
                "chapter does not exist".into(),
            ));
        }
        let advanced = self
            .progress_repo
            .advance_chapter(user_id, novel_id, chapter, expected_current_chapter)
            .await
            .map_err(ReadingProgressError::Internal)?;
        if !advanced {
            return Err(ReadingProgressError::Changed);
        }
        self.validated_progress(user_id, novel_id, ProgressRead::MonotonicAdvance)
            .await
    }

    pub async fn world_source_delta(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
        checkpoint: i32,
        model_version: i32,
        from: i32,
        target: i32,
    ) -> std::result::Result<Option<WorldSourceDelta>, ReadingProgressError> {
        let novel = self.owned_novel(user_id, novel_id).await?;
        let before = self.get(user_id, novel_id).await?;
        if model_version < 1
            || checkpoint < 1
            || from < checkpoint
            || from.checked_add(1) != Some(target)
        {
            return Err(ReadingProgressError::Validation(
                "invalid source range".into(),
            ));
        }
        validate_chapter_number(target, novel.total_chapters)?;
        if target > before.current_chapter {
            return Err(ReadingProgressError::Validation(
                "source chapter is not unlocked".into(),
            ));
        }
        if self
            .chapter_repo
            .find_by_number(novel_id, target)
            .await
            .map_err(ReadingProgressError::Internal)?
            .is_none()
        {
            return Ok(None);
        }
        let Some(model) = self
            .canon_repo
            .find_version(novel_id, model_version)
            .await
            .map_err(ReadingProgressError::Internal)?
        else {
            return Ok(None);
        };
        let characters = self
            .character_repo
            .find_by_novel(novel_id)
            .await
            .map_err(ReadingProgressError::Internal)?;
        let chapters = self
            .source_chapters_for(
                novel_id,
                characters
                    .iter()
                    .filter_map(|character| character.first_appearance_chapter)
                    .filter(|chapter| (1..=target).contains(chapter))
                    .collect(),
            )
            .await?;
        let known_names = known_character_names(&characters, &chapters);
        let proven = characters
            .iter()
            .filter(|character| {
                character.novel_id == novel_id
                    && character_name_is_canonical(&character.name)
                    && canonical_name_is_source_proven(character, &known_names, &chapters)
            })
            .cloned()
            .collect::<Vec<_>>();
        let delta = build_world_source_delta(&model, &proven, checkpoint, from, target)
            .map_err(|error| ReadingProgressError::Validation(error.to_string()))?;
        if self
            .chapter_repo
            .find_by_number(novel_id, target)
            .await
            .map_err(ReadingProgressError::Internal)?
            .is_none()
        {
            return Ok(None);
        }
        // Final owner read follows all Canon, lexical-source and chapter-existence I/O.
        let after = self.get(user_id, novel_id).await?;
        if after.current_chapter < target {
            return Err(ReadingProgressError::Validation(
                "source chapter is no longer unlocked".into(),
            ));
        }
        Ok(Some(delta))
    }

    pub async fn search_lore(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
        requested_max_chapter: i32,
        query: &str,
        limit: usize,
    ) -> std::result::Result<Vec<LoreExcerpt>, ReadingProgressError> {
        let query = normalize_lore_query(query)?;
        let novel = self.owned_novel(user_id, novel_id).await?;
        let progress = self
            .progress_for_novel(user_id, &novel, ProgressRead::Initialize)
            .await?;
        let max_chapter = lore_chapter_limit(requested_max_chapter, progress.current_chapter)?;

        self.chapter_repo
            .search_lore(
                novel_id,
                max_chapter,
                &query,
                limit.clamp(1, MAX_LORE_RESULTS),
            )
            .await
            .map_err(ReadingProgressError::Internal)
    }

    pub async fn list_available_characters(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
    ) -> std::result::Result<Vec<ProgressBoundCharacter>, ReadingProgressError> {
        let novel = self.owned_novel(user_id, novel_id).await?;
        let characters = self
            .character_repo
            .find_by_novel(novel_id)
            .await
            .map_err(ReadingProgressError::Internal)?;
        let validated_progress = self
            .progress_for_novel(user_id, &novel, ProgressRead::Initialize)
            .await?;
        let source_chapters = if persona_is_complete(&novel, validated_progress.current_chapter) {
            HashMap::new()
        } else {
            let chapter_numbers = characters
                .iter()
                .filter_map(|character| character.first_appearance_chapter)
                .filter(|chapter| (1..=validated_progress.current_chapter).contains(chapter))
                .collect();
            self.source_chapters_for(novel_id, chapter_numbers).await?
        };
        let progress = self
            .confirm_character_progress(user_id, &novel, validated_progress.current_chapter)
            .await?;
        let chapter_chat_through = chapter_chat_checkpoint(&novel, &progress);
        let known_names = known_character_names(&characters, &source_chapters);
        Ok(characters
            .iter()
            .filter_map(|character| {
                let mut projected = progress_bound_character(
                    character,
                    &novel,
                    progress.current_chapter,
                    canonical_name_is_source_proven(character, &known_names, &source_chapters),
                )?;
                projected.chapter_chat_through = chapter_chat_through;
                Some(projected)
            })
            .collect())
    }

    async fn confirm_character_progress(
        &self,
        user_id: Uuid,
        initial_novel: &Novel,
        initial_chapter: i32,
    ) -> std::result::Result<ReadingProgressRecord, ReadingProgressError> {
        // Recheck ownership and the persisted boundary after all source reads.
        let novel = self.owned_novel(user_id, initial_novel.id).await?;
        let progress = self
            .persisted_progress_for_novel(user_id, &novel, ProgressRead::Initialize)
            .await?;
        if novel.status != initial_novel.status
            || novel.total_chapters != initial_novel.total_chapters
            || progress.user_id != user_id
            || progress.novel_id != novel.id
            || progress.current_chapter != initial_chapter
        {
            return Err(ReadingProgressError::Internal(anyhow::anyhow!(
                "persisted reading boundary changed during character validation"
            )));
        }
        Ok(progress)
    }

    pub async fn list_available_relationships(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
    ) -> std::result::Result<Vec<CharacterRelationshipRecord>, ReadingProgressError> {
        let novel = self.owned_novel(user_id, novel_id).await?;
        if novel.status != NovelStatus::Ready {
            return Ok(Vec::new());
        }
        let validated_progress = self
            .progress_for_novel(user_id, &novel, ProgressRead::Initialize)
            .await?;
        if !persona_is_complete(&novel, validated_progress.current_chapter) {
            return Ok(Vec::new());
        }

        let relationships = self
            .character_repo
            .find_relationships(novel_id)
            .await
            .map_err(ReadingProgressError::Internal)?;
        // Relationship provenance is not persisted, so the whole-novel graph
        // is authorized only at exact completion. Recheck after its final I/O.
        let progress = self
            .persisted_progress_for_novel(user_id, &novel, ProgressRead::Initialize)
            .await?;
        if progress.current_chapter != validated_progress.current_chapter
            || !persona_is_complete(&novel, progress.current_chapter)
        {
            return Err(ReadingProgressError::Internal(anyhow::anyhow!(
                "persisted reading progress changed during relationship validation"
            )));
        }
        Ok(relationships)
    }

    pub async fn get_source_relationship_graph(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
    ) -> std::result::Result<SourceRelationshipGraph, ReadingProgressError> {
        // One read deadline, with no retries or provider work.
        tokio::time::timeout(Duration::from_secs(5), async {
            let novel = self.owned_novel(user_id, novel_id).await?;
            if novel.id != novel_id
                || novel.status != NovelStatus::Ready
                || novel.total_chapters < 1
            {
                return Err(ReadingProgressError::NotFound);
            }
            let progress = self
                .progress_for_novel(user_id, &novel, ProgressRead::Initialize)
                .await?;
            if progress.user_id != user_id || progress.novel_id != novel_id {
                return Err(ReadingProgressError::Internal(anyhow::anyhow!(
                    "source relationship progress scope is invalid"
                )));
            }
            let model = self
                .canon_repo
                .find_version(novel_id, 1)
                .await
                .map_err(ReadingProgressError::Internal)?
                .ok_or(ReadingProgressError::NotFound)?;
            if model.novel_id != novel_id {
                return Err(ReadingProgressError::Internal(anyhow::anyhow!(
                    "source relationship model scope is invalid"
                )));
            }
            let characters = self
                .character_repo
                .find_by_novel(novel_id)
                .await
                .map_err(ReadingProgressError::Internal)?;
            let mut chapter_numbers = characters
                .iter()
                .filter_map(|character| character.first_appearance_chapter)
                .filter(|chapter| (1..=progress.current_chapter).contains(chapter))
                .collect::<HashSet<_>>();
            for relationship in &model.content.relationships {
                if relationship.evidence.provenance.len() > MAX_GROUNDING_SOURCE_CHAPTERS {
                    return Err(ReadingProgressError::Internal(anyhow::anyhow!(
                        "source relationship evidence exceeds its bound"
                    )));
                }
                chapter_numbers.extend(
                    relationship
                        .evidence
                        .provenance
                        .iter()
                        .map(|citation| citation.chapter_number)
                        .filter(|chapter| (1..=progress.current_chapter).contains(chapter)),
                );
            }
            let chapters = self.source_chapters_for(novel_id, chapter_numbers).await?;
            let names = known_character_names(&characters, &chapters);
            let proven = characters
                .iter()
                .filter(|character| {
                    character.novel_id == novel_id
                        && character_name_is_canonical(&character.name)
                        && canonical_name_is_source_proven(character, &names, &chapters)
                })
                .cloned()
                .collect::<Vec<_>>();
            let source = chapters
                .into_iter()
                .map(|(number, chapter)| (number, chapter.content))
                .collect();
            let graph =
                build_source_relationship_graph(&model, &proven, &source, progress.current_chapter)
                    .map_err(|error| ReadingProgressError::Internal(error.into()))?;

            // All source I/O precedes the final shelf, status and progress reads.
            let final_novel = self.owned_novel(user_id, novel_id).await?;
            let final_progress = self
                .persisted_progress_for_novel(user_id, &final_novel, ProgressRead::Initialize)
                .await?;
            if final_novel.id != novel_id
                || final_novel.status != NovelStatus::Ready
                || final_novel.total_chapters != novel.total_chapters
                || final_progress.user_id != user_id
                || final_progress.novel_id != novel_id
                || final_progress.current_chapter != progress.current_chapter
            {
                return Err(ReadingProgressError::Internal(anyhow::anyhow!(
                    "persisted reading boundary changed during source relationship validation"
                )));
            }
            Ok(graph)
        })
        .await
        .map_err(|_| {
            ReadingProgressError::Internal(anyhow::anyhow!(
                "source relationship read deadline exceeded"
            ))
        })?
    }

    pub async fn get_character_canon_grounding(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
        character_id: Uuid,
        requested_checkpoint: i32,
    ) -> std::result::Result<CharacterCanonGrounding, ReadingProgressError> {
        let novel = self.owned_novel(user_id, novel_id).await?;
        if novel.status != NovelStatus::Ready
            || requested_checkpoint != novel.total_chapters
            || novel.total_chapters < 1
        {
            return Err(ReadingProgressError::NotFound);
        }
        let initial_progress = self
            .progress_for_novel(user_id, &novel, ProgressRead::Initialize)
            .await?;
        if initial_progress.current_chapter != requested_checkpoint {
            return Err(ReadingProgressError::NotFound);
        }
        let model = self
            .canon_repo
            .find_version(novel_id, 1)
            .await
            .map_err(ReadingProgressError::Internal)?
            .ok_or(ReadingProgressError::NotFound)?;
        let characters = self
            .character_repo
            .find_by_novel(novel_id)
            .await
            .map_err(ReadingProgressError::Internal)?;
        let grounding = build_character_canon_grounding(
            &model,
            &characters,
            character_id,
            requested_checkpoint,
        )
        .map_err(|error| ReadingProgressError::Internal(error.into()))?;

        let final_novel = self.owned_novel(user_id, novel_id).await?;
        let final_progress = self
            .persisted_progress_for_novel(user_id, &final_novel, ProgressRead::Initialize)
            .await?;
        if final_novel.status != NovelStatus::Ready
            || final_novel.total_chapters != requested_checkpoint
            || final_progress.current_chapter != requested_checkpoint
        {
            return Err(ReadingProgressError::Internal(anyhow::anyhow!(
                "persisted reading boundary changed during canon grounding"
            )));
        }
        Ok(grounding)
    }

    pub async fn get_available_character(
        &self,
        user_id: Uuid,
        character_id: Uuid,
        include_chapter_chat: bool,
    ) -> std::result::Result<ProgressBoundCharacter, ReadingProgressError> {
        let requested = self
            .character_repo
            .find_by_id(character_id)
            .await
            .map_err(ReadingProgressError::Internal)?
            .ok_or(ReadingProgressError::CharacterNotFound)?;
        let novel = self.owned_novel(user_id, requested.novel_id).await?;
        let characters = self
            .character_repo
            .find_by_novel(requested.novel_id)
            .await
            .map_err(ReadingProgressError::Internal)?;
        let character = characters
            .iter()
            .find(|character| character.id == character_id)
            .ok_or(ReadingProgressError::CharacterNotFound)?;
        let validated_progress = self
            .progress_for_novel(user_id, &novel, ProgressRead::Initialize)
            .await?;
        let source_chapters = if persona_is_complete(&novel, validated_progress.current_chapter) {
            HashMap::new()
        } else {
            let chapter_numbers = character
                .first_appearance_chapter
                .filter(|chapter| (1..=validated_progress.current_chapter).contains(chapter))
                .into_iter()
                .collect();
            self.source_chapters_for(novel.id, chapter_numbers).await?
        };
        let progress = self
            .confirm_character_progress(user_id, &novel, validated_progress.current_chapter)
            .await?;
        let known_names = known_character_names(&characters, &source_chapters);
        let source_match = canonical_name_source_match(character, &known_names, &source_chapters);
        let mut projected = progress_bound_character(
            character,
            &novel,
            progress.current_chapter,
            source_match.is_some(),
        )
        .ok_or(ReadingProgressError::CharacterNotFound)?;
        if let (Some(through_chapter), Some((chapter, offset))) = (
            chapter_chat_checkpoint(&novel, &progress).filter(|_| include_chapter_chat),
            source_match,
        ) {
            if let Some(excerpt) = chapter_chat_excerpt(&chapter.content, offset, &character.name) {
                projected.chapter_chat_through = Some(through_chapter);
                projected.chapter_chat_v1 = Some(ChapterChatContextV1 {
                    through_chapter,
                    source_chapter: chapter.chapter_number,
                    excerpt,
                });
            }
        }
        Ok(projected)
    }

    pub async fn set_identity(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
        identity_type: &str,
        identity_name: Option<String>,
        character_id: Option<Uuid>,
    ) -> std::result::Result<(), ReadingProgressError> {
        let novel = self.owned_novel(user_id, novel_id).await?;
        let progress = self
            .progress_for_novel(user_id, &novel, ProgressRead::Initialize)
            .await?;
        let identity_type = ReaderIdentityType::from_str(identity_type).ok_or_else(|| {
            ReadingProgressError::Validation(
                "identity_type must be either self or character".into(),
            )
        })?;

        let identity_name = normalize_identity_name(identity_name)?;

        let (identity_name, character_id) = match identity_type {
            ReaderIdentityType::Self_ => {
                if character_id.is_some() {
                    return Err(ReadingProgressError::Validation(
                        "self identity must not include character_id".into(),
                    ));
                }
                (identity_name, None)
            }
            ReaderIdentityType::Character => {
                let character_id = character_id.ok_or_else(|| {
                    ReadingProgressError::Validation(
                        "character identity requires character_id".into(),
                    )
                })?;
                let characters = self
                    .character_repo
                    .find_by_novel(novel_id)
                    .await
                    .map_err(ReadingProgressError::Internal)?;
                let character = characters
                    .iter()
                    .find(|character| character.id == character_id)
                    .ok_or_else(|| {
                        ReadingProgressError::Validation(
                            "reader character must belong to the novel".into(),
                        )
                    })?;
                validate_character_appearance(
                    character.first_appearance_chapter,
                    progress.current_chapter,
                )?;
                if !character_name_is_canonical(&character.name) {
                    return Err(ReadingProgressError::Validation(
                        "reader character name is invalid".into(),
                    ));
                }
                let chapter_numbers = character
                    .first_appearance_chapter
                    .filter(|chapter| (1..=novel.total_chapters).contains(chapter))
                    .into_iter()
                    .collect();
                let source_chapters = self.source_chapters_for(novel_id, chapter_numbers).await?;
                let known_names = known_character_names(&characters, &source_chapters);
                if !canonical_name_is_source_proven(character, &known_names, &source_chapters) {
                    return Err(ReadingProgressError::Validation(
                        "reader character name is not source-proven".into(),
                    ));
                }
                (
                    normalize_identity_name(Some(character.name.clone()))?,
                    Some(character_id),
                )
            }
        };

        self.progress_repo
            .set_identity(
                user_id,
                novel_id,
                identity_type.to_str(),
                identity_name.as_deref(),
                character_id,
            )
            .await
            .map_err(ReadingProgressError::Internal)
    }
}

#[cfg(test)]
mod reading_progress_validation_tests {
    use super::*;

    fn persona_character() -> Character {
        let mut character =
            Character::new(Uuid::new_v4(), "沈知微".into(), CharacterRole::Protagonist);
        character.aliases = vec!["沈姑娘".into()];
        character.description = Some("她在第二章继承王位。".into());
        character.personality = Some("冷静".into());
        character.background = Some("失落王族".into());
        character.speaking_style = Some("言简意赅".into());
        character.appearance = Some("银色长发".into());
        character.avatar_url = Some("https://example.invalid/avatar.png".into());
        character.avatar_status = AvatarStatus::Ready;
        character.system_prompt = Some("never-public".into());
        character.first_appearance_chapter = Some(1);
        character
    }

    fn ready_novel(novel_id: Uuid, total_chapters: i32) -> Novel {
        let mut novel = Novel::create(Uuid::new_v4(), "故事".into(), None);
        novel.id = novel_id;
        novel.mark_ready(total_chapters, "世界".into(), "奇幻".into());
        novel
    }

    #[test]
    fn chapter_must_exist_inside_the_novel_range() {
        assert!(validate_chapter_number(1, 10).is_ok());
        assert!(validate_chapter_number(10, 10).is_ok());
        assert!(validate_chapter_number(0, 10).is_err());
        assert!(validate_chapter_number(-1, 10).is_err());
        assert!(validate_chapter_number(11, 10).is_err());
    }

    #[test]
    fn identity_name_enforces_unicode_and_control_character_bounds() {
        assert_eq!(
            normalize_identity_name(Some("  Reader  ".into())).unwrap(),
            Some("Reader".into())
        );
        assert!(normalize_identity_name(Some("读".repeat(200))).is_ok());
        assert!(normalize_identity_name(Some("读".repeat(201))).is_err());
        assert!(normalize_identity_name(Some("bad\nname".into())).is_err());
        assert!(character_name_is_canonical("Reader"));
        assert!(!character_name_is_canonical("\u{a0}Reader\u{a0}"));
    }

    #[test]
    fn future_character_cannot_become_reader_identity() {
        assert!(validate_character_appearance(Some(3), 2).is_err());
        assert!(validate_character_appearance(Some(2), 2).is_ok());
        assert!(validate_character_appearance(None, 2).is_err());
        assert!(validate_character_appearance(Some(0), 2).is_err());
        assert!(validate_character_appearance(Some(-1), 2).is_err());
    }

    #[test]
    fn partial_character_json_contains_only_source_proven_identity() {
        let character = persona_character();
        let novel = ready_novel(character.novel_id, 2);

        let partial = progress_bound_character(&character, &novel, 1, true).unwrap();
        assert_eq!(
            serde_json::to_value(partial).unwrap(),
            serde_json::json!({
                "id": character.id,
                "novel_id": character.novel_id,
                "name": "沈知微",
                "first_appearance_chapter": 1,
            })
        );
    }

    #[test]
    fn full_character_json_restores_public_persona_but_never_system_prompt() {
        let character = persona_character();
        let novel = ready_novel(character.novel_id, 2);

        let full = progress_bound_character(&character, &novel, 2, false).unwrap();
        let json = serde_json::to_value(full).unwrap();

        assert_eq!(json["aliases"], serde_json::json!(["沈姑娘"]));
        assert_eq!(json["role"], "protagonist");
        assert_eq!(json["description"], "她在第二章继承王位。");
        assert_eq!(json["avatar_status"], "ready");
        assert_eq!(json["persona_source_chapter_high_water"], 2);
        assert_eq!(json["world_summary"], "世界");
        assert!(json.get("system_prompt").is_none());
        assert!(json.get("created_at").is_some());
        assert!(json.get("updated_at").is_some());
    }

    #[test]
    fn full_persona_requires_ready_final_progress_and_rewind_redacts_again() {
        let character = persona_character();
        let mut novel = Novel::create(Uuid::new_v4(), "故事".into(), None);
        novel.id = character.novel_id;
        novel.start_parsing();
        novel.record_enrichment(2, "世界".into(), "奇幻".into());

        assert!(!persona_is_complete(&novel, 2));
        let parsing_final = progress_bound_character(&character, &novel, 2, true).unwrap();
        assert!(serde_json::to_value(parsing_final)
            .unwrap()
            .get("role")
            .is_none());

        novel.mark_ready(2, "世界".into(), "奇幻".into());
        assert!(!persona_is_complete(&novel, 1));
        assert!(persona_is_complete(&novel, 2));
        let full =
            serde_json::to_value(progress_bound_character(&character, &novel, 2, true).unwrap())
                .unwrap();
        assert!(full.get("role").is_some());
        assert_eq!(full["world_summary"], "世界");

        let rewound =
            serde_json::to_value(progress_bound_character(&character, &novel, 1, true).unwrap())
                .unwrap();
        assert!(rewound.get("role").is_none());
        assert!(rewound.get("persona_source_chapter_high_water").is_none());
        assert!(rewound.get("world_summary").is_none());
    }

    #[test]
    fn full_character_rejects_invalid_world_summary() {
        let character = persona_character();
        let mut novel = ready_novel(character.novel_id, 2);

        for summary in [None, Some(" ".into()), Some("界".repeat(2_001))] {
            novel.world_summary = summary;
            assert!(progress_bound_character(&character, &novel, 2, true).is_none());
        }
    }

    #[test]
    fn partial_character_requires_canonical_name_source_proof() {
        let character = persona_character();
        let novel = ready_novel(character.novel_id, 2);

        assert!(progress_bound_character(&character, &novel, 1, false).is_none());

        let characters = vec![character.clone()];
        let alias_only = HashMap::from([(
            1,
            Chapter::new(character.novel_id, 1, None, "沈姑娘在门外等候。".into()),
        )]);
        let known_names = known_character_names(&characters, &alias_only);
        assert!(!canonical_name_is_source_proven(
            &character,
            &known_names,
            &alias_only
        ));
    }

    #[test]
    fn source_names_skip_empty_chapters_and_preserve_future_aliases() {
        let novel_id = Uuid::new_v4();
        let mut alice = Character::new(novel_id, "Alice".into(), CharacterRole::Protagonist);
        alice.first_appearance_chapter = Some(1);
        let mut future = Character::new(novel_id, "Future".into(), CharacterRole::Supporting);
        future.first_appearance_chapter = Some(2);
        future.aliases = vec![" Lady Alice ".into(), " ".into()];
        let characters = [alice, future];

        assert!(known_character_names(&characters, &HashMap::new()).is_empty());
        let chapters = HashMap::from([(
            1,
            Chapter::new(novel_id, 1, None, "Lady Alice. Alice arrived.".into()),
        )]);
        let names = known_character_names(&characters, &chapters);
        assert_eq!(
            canonical_name_source_match(&characters[0], &names, &chapters)
                .map(|(_, offset)| offset),
            Some(12)
        );
        assert_eq!(names, HashSet::from(["Alice", "Future", "Lady Alice"]));
    }

    #[test]
    fn chapter_chat_excerpt_preserves_a_complete_late_unicode_name() {
        let name = "沈知".repeat(100);
        let source = format!("{} {name}。{}", "夜".repeat(1_400), "行".repeat(1_400));
        let offset = source_name_offset(&source, &name, &HashSet::from([name.as_str()])).unwrap();
        let excerpt = chapter_chat_excerpt(&source, offset, &name).unwrap();
        assert!(source.contains(&excerpt));
        assert!(excerpt.contains(&name));
        assert_eq!(excerpt.chars().count(), MAX_CHAPTER_CHAT_EXCERPT_CHARS);

        let english = "Malice waits. ALICE spoke.";
        let offset =
            source_name_offset(english, "Alice", &HashSet::from(["Alice", "Malice"])).unwrap();
        assert_eq!(&english[offset..], "ALICE spoke.");
        assert_eq!(
            chapter_chat_excerpt(english, offset, "Alice").unwrap(),
            english
        );
    }

    #[test]
    fn lore_queries_are_normalized_and_bounded() {
        assert_eq!(normalize_lore_query("  密室\n蛇怪  ").unwrap(), "密室 蛇怪");
        assert!(normalize_lore_query(" \n ").is_err());
        assert!(normalize_lore_query(&"界".repeat(MAX_LORE_QUERY_CHARS + 1)).is_err());
        assert_eq!(lore_chapter_limit(7, 3).unwrap(), 3);
        assert_eq!(lore_chapter_limit(2, 3).unwrap(), 2);
        assert!(lore_chapter_limit(0, 3).is_err());
    }
}

#[cfg(test)]
mod reading_progress_handler_tests {
    use super::*;
    use crate::domain::entities::canon_story_model::{
        CanonEndingSnapshot, CanonRelationship, CanonStoryContent, CanonStoryModel, CharacterGoal,
        SourceCitation, SourceEvidence, CANON_STORY_SCHEMA_VERSION,
    };
    use std::collections::{BTreeMap, VecDeque};

    #[derive(Clone, Default)]
    struct CallLog {
        entries: Arc<Mutex<Vec<String>>>,
        renewals: Arc<Mutex<VecDeque<Result<bool>>>>,
        checkpoint_saved: Arc<tokio::sync::Notify>,
    }

    impl CallLog {
        fn push(&self, call: impl Into<String>) {
            self.entries.lock().unwrap().push(call.into());
        }

        fn clear(&self) {
            self.entries.lock().unwrap().clear();
        }

        fn renew(&self, call: String) -> Result<bool> {
            self.push(call);
            let mut renewals = self.renewals.lock().unwrap();
            renewals.pop_front().expect("scripted renewal")
        }

        fn assert_eq(&self, expected: &[&str]) {
            let calls = self.entries.lock().unwrap();
            assert_eq!(
                calls.iter().map(String::as_str).collect::<Vec<_>>(),
                expected
            );
        }
    }

    struct TestNovelRepository {
        novel: Novel,
        expected_completion_attempt: Option<i64>,
        readers: HashSet<Uuid>,
        calls: CallLog,
    }

    #[async_trait::async_trait]
    impl NovelRepository for TestNovelRepository {
        async fn observe_import_jobs(
            &self,
        ) -> Result<crate::domain::repositories::ImportJobCounts> {
            unreachable!("unused test repository method")
        }

        async fn create_import(&self, _novel: &Novel, _chapters: &[Chapter]) -> Result<()> {
            unreachable!("unused test repository method")
        }

        async fn create_import_batch(&self, _imports: &[(Novel, Vec<Chapter>)]) -> Result<()> {
            self.calls.push("create");
            Ok(())
        }

        async fn create_source_import(&self, _novel: &Novel) -> Result<()> {
            unreachable!("unused test repository method")
        }

        async fn claim_import(
            &self,
            _novel_id: Uuid,
            _user_id: Uuid,
        ) -> Result<Option<ImportClaim>> {
            self.calls.push("claim");
            Ok(None)
        }

        async fn recoverable_imports(
            &self,
            _limit: i64,
        ) -> Result<Vec<crate::domain::repositories::RecoverableImport>> {
            self.calls.push("recoverable");
            Ok(vec![crate::domain::repositories::RecoverableImport {
                novel_id: self.novel.id,
                user_id: self.novel.user_id,
            }])
        }

        async fn renew_import(&self, novel_id: Uuid, attempt: i64) -> Result<bool> {
            self.calls.renew(format!("{novel_id}:{attempt}"))
        }

        async fn replace_import_chapters(
            &self,
            _novel_id: Uuid,
            _attempt: i64,
            _chapters: &[Chapter],
        ) -> Result<bool> {
            unreachable!("unused test repository method")
        }

        async fn record_import_enrichment(
            &self,
            _novel_id: Uuid,
            _attempt: i64,
            _total_chapters: i32,
            _world_summary: &str,
            _genre: &str,
        ) -> Result<bool> {
            unreachable!("unused test repository method")
        }

        async fn complete_import(&self, novel_id: Uuid, attempt: i64) -> Result<bool> {
            assert_eq!(
                self.expected_completion_attempt,
                Some(attempt),
                "unexpected import completion"
            );
            assert_eq!(self.novel.id, novel_id);
            self.calls.push("complete");
            Ok(true)
        }

        async fn fail_import(
            &self,
            _novel_id: Uuid,
            _attempt: i64,
            _failure_code: &str,
            _public_error: &str,
        ) -> Result<bool> {
            unreachable!("unused test repository method")
        }

        async fn find_by_id(&self, id: Uuid) -> Result<Option<Novel>> {
            self.calls.push("novel");
            Ok((self.novel.id == id).then(|| self.novel.clone()))
        }

        async fn find_for_user(&self, user_id: Uuid, novel_id: Uuid) -> Result<Option<Novel>> {
            self.calls.push("novel");
            Ok(
                (self.readers.contains(&user_id) && self.novel.id == novel_id)
                    .then(|| self.novel.clone()),
            )
        }

        async fn find_by_user(&self, _user_id: Uuid) -> Result<Vec<Novel>> {
            unreachable!("unused test repository method")
        }

        async fn find_ready_for_series(
            &self,
            _user_id: Uuid,
            _exclude_novel_id: Uuid,
            _limit: i64,
        ) -> Result<Vec<Novel>> {
            unreachable!("unused test repository method")
        }

        async fn find_catalog(&self) -> Result<Vec<Novel>> {
            unreachable!("unused test repository method")
        }

        async fn attach_to_user(
            &self,
            _user_id: Uuid,
            _novel_id: Uuid,
            _deviation_mode: DeviationMode,
        ) -> Result<bool> {
            unreachable!("unused test repository method")
        }

        async fn detach_from_user(&self, _user_id: Uuid, _novel_id: Uuid) -> Result<bool> {
            unreachable!("unused test repository method")
        }
    }

    struct TestChapterRepository {
        chapters: HashMap<i32, Chapter>,
        batch_result: Option<Result<Vec<Chapter>, &'static str>>,
        calls: CallLog,
    }

    #[async_trait::async_trait]
    impl ChapterRepository for TestChapterRepository {
        async fn replace_import_nodes(
            &self,
            _novel_id: Uuid,
            _attempt: i64,
            _nodes: &[(i32, String)],
        ) -> Result<bool> {
            unreachable!("unused test repository method")
        }

        async fn find_by_novel(&self, novel_id: Uuid) -> Result<Vec<Chapter>> {
            self.calls.push("chapters");
            let mut chapters = self
                .chapters
                .values()
                .filter(|chapter| chapter.novel_id == novel_id)
                .cloned()
                .collect::<Vec<_>>();
            chapters.sort_by_key(|chapter| chapter.chapter_number);
            Ok(chapters)
        }

        async fn find_by_number(&self, novel_id: Uuid, number: i32) -> Result<Option<Chapter>> {
            self.calls.push(format!("chapter:{number}"));
            Ok(self
                .chapters
                .get(&number)
                .filter(|chapter| chapter.novel_id == novel_id)
                .cloned())
        }

        async fn find_by_numbers(&self, novel_id: Uuid, numbers: &[i32]) -> Result<Vec<Chapter>> {
            let mut numbers = numbers.to_vec();
            numbers.sort_unstable();
            self.calls.push(format!("evidence:{numbers:?}"));
            if let Some(result) = &self.batch_result {
                return result.clone().map_err(anyhow::Error::msg);
            }
            Ok(numbers
                .iter()
                .filter_map(|number| self.chapters.get(number))
                .filter(|chapter| chapter.novel_id == novel_id)
                .cloned()
                .collect())
        }

        async fn search_lore(
            &self,
            _novel_id: Uuid,
            _max_chapter: i32,
            _query: &str,
            _limit: usize,
        ) -> Result<Vec<LoreExcerpt>> {
            unreachable!("unused test repository method")
        }
    }

    struct TestCharacterRepository {
        novel_id: Uuid,
        characters: Vec<Character>,
        relationships: Mutex<Vec<CharacterRelationshipRecord>>,
        relationship_error: Mutex<bool>,
        calls: CallLog,
    }

    #[async_trait::async_trait]
    impl CharacterRepository for TestCharacterRepository {
        async fn replace_import(
            &self,
            _novel_id: Uuid,
            _attempt: i64,
            _characters: &[Character],
            _relationships: &[CharacterRelationshipRecord],
        ) -> Result<bool> {
            unreachable!("unused test repository method")
        }

        async fn find_by_novel(&self, novel_id: Uuid) -> Result<Vec<Character>> {
            self.calls.push("characters");
            Ok(if novel_id == self.novel_id {
                self.characters.clone()
            } else {
                Vec::new()
            })
        }

        async fn find_by_id(&self, id: Uuid) -> Result<Option<Character>> {
            self.calls.push("character");
            Ok(self
                .characters
                .iter()
                .find(|character| character.id == id)
                .cloned())
        }

        async fn set_avatar(&self, _character_id: Uuid, _avatar_url: &str) -> Result<()> {
            unreachable!("unused test repository method")
        }

        async fn find_relationships(
            &self,
            novel_id: Uuid,
        ) -> Result<Vec<CharacterRelationshipRecord>> {
            self.calls.push("relationships");
            anyhow::ensure!(
                !*self.relationship_error.lock().unwrap(),
                "synthetic relationship failure"
            );
            Ok(if novel_id == self.novel_id {
                self.relationships.lock().unwrap().clone()
            } else {
                Vec::new()
            })
        }
    }

    struct TestCanonStoryModelRepository {
        expect_latest: bool,
        expected_import_attempt: Option<i64>,
        saved_checkpoints: Mutex<Vec<String>>,
        model: Mutex<Option<crate::domain::entities::canon_story_model::CanonStoryModel>>,
        calls: CallLog,
    }

    #[async_trait::async_trait]
    impl CanonStoryModelRepository for TestCanonStoryModelRepository {
        async fn find_version(
            &self,
            novel_id: Uuid,
            model_version: i32,
        ) -> Result<Option<crate::domain::entities::canon_story_model::CanonStoryModel>> {
            self.calls.push(format!("canon:{model_version}"));
            Ok(self
                .model
                .lock()
                .unwrap()
                .as_ref()
                .filter(|model| model.novel_id == novel_id && model.model_version == model_version)
                .cloned())
        }

        async fn find_import_checkpoint(
            &self,
            _: Uuid,
            _: i32,
            _: &str,
            _: i32,
            _: i32,
            _: &str,
        ) -> Result<Option<String>> {
            assert!(
                self.expected_import_attempt.is_some(),
                "unexpected checkpoint lookup"
            );
            self.calls.push("find-checkpoint");
            Ok(None)
        }
        async fn save_import_checkpoint(
            &self,
            checkpoint: CanonExtractionCheckpoint<'_>,
            attempt: i64,
        ) -> Result<bool> {
            assert_eq!(self.expected_import_attempt, Some(attempt));
            self.calls.push("save-checkpoint");
            self.saved_checkpoints
                .lock()
                .unwrap()
                .push(checkpoint.extraction_json.to_owned());
            self.calls.checkpoint_saved.notify_one();
            Ok(true)
        }
        async fn insert_import(&self, model: &CanonStoryModel, attempt: i64) -> Result<bool> {
            assert_eq!(self.expected_import_attempt, Some(attempt));
            self.calls.push("insert-model");
            *self.model.lock().unwrap() = Some(model.clone());
            Ok(true)
        }
        async fn find_latest(
            &self,
            novel_id: Uuid,
        ) -> Result<Option<crate::domain::entities::canon_story_model::CanonStoryModel>> {
            assert!(self.expect_latest, "unexpected latest Canon lookup");
            self.calls.push("canon");
            Ok(self
                .model
                .lock()
                .unwrap()
                .as_ref()
                .filter(|model| model.novel_id == novel_id)
                .cloned())
        }
        async fn find_series_clues(
            &self,
            _: &[Uuid],
        ) -> Result<
            std::collections::BTreeMap<Uuid, crate::domain::services::series_matching::BookClues>,
        > {
            unreachable!("unused test repository method")
        }
        async fn begin_game_rule_generation(
            &self,
            _: Uuid,
            _: i32,
            _: &str,
        ) -> Result<BeginGameRuleGeneration> {
            unreachable!("unused test repository method")
        }
        async fn renew_game_rule_generation(
            &self,
            novel_id: Uuid,
            model: i32,
            prompt: &str,
            attempt: i64,
        ) -> Result<bool> {
            self.calls
                .renew(format!("{novel_id}:{model}:{prompt}:{attempt}"))
        }
        async fn complete_game_rule_generation(
            &self,
            _: &GameRuleTemplate,
            _: i64,
        ) -> Result<bool> {
            unreachable!("unused test repository method")
        }
        async fn fail_game_rule_generation(
            &self,
            _: Uuid,
            _: i32,
            _: &str,
            _: i64,
            _: &str,
        ) -> Result<bool> {
            unreachable!("unused test repository method")
        }
        async fn find_game_rule_template(
            &self,
            _: Uuid,
            _: i32,
            _: &str,
        ) -> Result<Option<GameRuleTemplate>> {
            unreachable!("unused test repository method")
        }
    }

    struct TestProgressRepository {
        scripts: Mutex<HashMap<Uuid, VecDeque<ReadingProgressRecord>>>,
        calls: CallLog,
    }

    impl TestProgressRepository {
        fn set_script(&self, user_id: Uuid, records: Vec<ReadingProgressRecord>) {
            self.scripts.lock().unwrap().insert(user_id, records.into());
        }
    }

    #[async_trait::async_trait]
    impl ReadingProgressRepository for TestProgressRepository {
        async fn get(
            &self,
            user_id: Uuid,
            novel_id: Uuid,
        ) -> Result<Option<ReadingProgressRecord>> {
            self.get_or_create(user_id, novel_id, "").await.map(Some)
        }

        async fn get_or_create(
            &self,
            user_id: Uuid,
            novel_id: Uuid,
            _deviation_mode: &str,
        ) -> Result<ReadingProgressRecord> {
            let mut scripts = self.scripts.lock().unwrap();
            let records = scripts
                .get_mut(&user_id)
                .ok_or_else(|| anyhow::anyhow!("missing progress script"))?;
            let record = if records.len() > 1 {
                records.pop_front()
            } else {
                records.front().cloned()
            }
            .ok_or_else(|| anyhow::anyhow!("empty progress script"))?;
            anyhow::ensure!(record.novel_id == novel_id, "progress novel mismatch");
            self.calls
                .push(format!("progress:{}", record.current_chapter));
            Ok(record)
        }

        async fn update_chapter(
            &self,
            _user_id: Uuid,
            _novel_id: Uuid,
            _chapter: i32,
        ) -> Result<()> {
            unreachable!("unused test repository method")
        }

        async fn advance_chapter(
            &self,
            _user_id: Uuid,
            _novel_id: Uuid,
            _chapter: i32,
            _expected_current_chapter: Option<i32>,
        ) -> Result<bool> {
            unreachable!("unused test repository method")
        }

        async fn set_identity(
            &self,
            _user_id: Uuid,
            _novel_id: Uuid,
            _identity_type: &str,
            _identity_name: Option<&str>,
            _character_id: Option<Uuid>,
        ) -> Result<()> {
            unreachable!("unused test repository method")
        }
    }

    fn persona_character(novel_id: Uuid) -> Character {
        let mut character = Character::new(novel_id, "沈知微".into(), CharacterRole::Protagonist);
        character.aliases = vec!["沈姑娘".into()];
        character.description = Some("她在第二章继承王位。".into());
        character.personality = Some("冷静".into());
        character.background = Some("失落王族".into());
        character.speaking_style = Some("言简意赅".into());
        character.appearance = Some("银色长发".into());
        character.avatar_url = Some("https://example.invalid/avatar.png".into());
        character.avatar_status = AvatarStatus::Ready;
        character.system_prompt = Some("never-public".into());
        character.first_appearance_chapter = Some(1);
        character
    }

    fn progress(
        user_id: Uuid,
        novel_id: Uuid,
        current_chapter: i32,
        character: Option<&Character>,
    ) -> ReadingProgressRecord {
        let now = Utc::now();
        ReadingProgressRecord {
            id: Uuid::new_v4(),
            user_id,
            novel_id,
            current_chapter,
            reader_identity: character.map(|character| character.name.clone()),
            reader_identity_type: if character.is_some() {
                "character".into()
            } else {
                "self".into()
            },
            reader_character_id: character.map(|character| character.id),
            deviation_mode: "canon".into(),
            last_read_at: now,
            created_at: now,
        }
    }

    fn handler(
        novel: Novel,
        readers: &[Uuid],
        characters: Vec<Character>,
        chapters: Vec<Chapter>,
        progress_records: Vec<ReadingProgressRecord>,
    ) -> (
        ReadingProgressHandler,
        CallLog,
        Arc<TestCharacterRepository>,
        Arc<TestProgressRepository>,
        Arc<TestCanonStoryModelRepository>,
    ) {
        let calls = CallLog::default();
        let novel_repo = Arc::new(TestNovelRepository {
            expected_completion_attempt: None,
            novel: novel.clone(),
            readers: readers.iter().copied().collect(),
            calls: calls.clone(),
        });
        let chapter_repo = Arc::new(TestChapterRepository {
            chapters: chapters
                .into_iter()
                .map(|chapter| (chapter.chapter_number, chapter))
                .collect(),
            batch_result: None,
            calls: calls.clone(),
        });
        let character_repo = Arc::new(TestCharacterRepository {
            novel_id: novel.id,
            characters,
            relationships: Mutex::new(Vec::new()),
            relationship_error: Mutex::new(false),
            calls: calls.clone(),
        });
        let progress_repo = Arc::new(TestProgressRepository {
            scripts: Mutex::new(progress_records.into_iter().fold(
                HashMap::<Uuid, VecDeque<ReadingProgressRecord>>::new(),
                |mut scripts, record| {
                    scripts.entry(record.user_id).or_default().push_back(record);
                    scripts
                },
            )),
            calls: calls.clone(),
        });
        let canon_repo = Arc::new(TestCanonStoryModelRepository {
            expect_latest: false,
            expected_import_attempt: None,
            saved_checkpoints: Mutex::default(),
            model: Mutex::new(None),
            calls: calls.clone(),
        });
        (
            ReadingProgressHandler {
                novel_repo,
                chapter_repo,
                character_repo: character_repo.clone(),
                canon_repo: canon_repo.clone(),
                progress_repo: progress_repo.clone(),
            },
            calls,
            character_repo,
            progress_repo,
            canon_repo,
        )
    }

    fn ready_novel(novel_id: Uuid, total_chapters: i32) -> Novel {
        let mut novel = Novel::create(Uuid::new_v4(), "故事".into(), None);
        novel.id = novel_id;
        novel.mark_ready(total_chapters, "世界".into(), "奇幻".into());
        novel
    }

    fn canon_model(novel_id: Uuid, character_id: Uuid, other_id: Uuid) -> CanonStoryModel {
        let evidence = SourceEvidence {
            provenance: vec![SourceCitation {
                chapter_number: 2,
                excerpt: "第二章证据".into(),
            }],
            confidence: 1.0,
        };
        CanonStoryModel {
            id: Uuid::new_v4(),
            novel_id,
            model_version: 1,
            schema_version: CANON_STORY_SCHEMA_VERSION,
            prompt_version: "canon-extraction-v1".into(),
            content: CanonStoryContent {
                arcs: vec![],
                events: vec![],
                locations: vec![],
                factions: vec![],
                world_rules: vec![],
                character_goals: vec![CharacterGoal {
                    id: "goal".into(),
                    character_id,
                    description: "保护同伴".into(),
                    evidence: evidence.clone(),
                }],
                relationships: vec![CanonRelationship {
                    id: "relationship".into(),
                    from_character_id: character_id,
                    to_character_id: other_id,
                    kind: "盟友".into(),
                    description: "共同守城".into(),
                    evidence: evidence.clone(),
                }],
                deaths: vec![],
                unresolved_threads: vec![],
                ending: CanonEndingSnapshot {
                    summary: "故事结束".into(),
                    character_states: BTreeMap::new(),
                    faction_states: BTreeMap::new(),
                    location_states: BTreeMap::new(),
                    unresolved_thread_ids: vec![],
                    evidence,
                },
            },
            created_at: Utc::now(),
        }
    }

    #[tokio::test]
    async fn advance_validation_accepts_only_self_forward_progress_with_unchanged_identity() {
        let novel_id = Uuid::new_v4();
        let user_id = Uuid::new_v4();
        let character = persona_character(novel_id);
        let (handler, _, _, repo, _) = handler(
            ready_novel(novel_id, 2),
            &[user_id],
            vec![character.clone()],
            vec![Chapter::new(novel_id, 1, None, "沈知微在庭院里。".into())],
            vec![progress(user_id, novel_id, 1, None)],
        );
        let before = progress(user_id, novel_id, 1, None);
        let after = progress(user_id, novel_id, 2, None);
        repo.set_script(user_id, vec![before.clone(), after.clone()]);
        assert_eq!(
            handler
                .validated_progress(user_id, novel_id, ProgressRead::MonotonicAdvance)
                .await
                .unwrap()
                .current_chapter,
            2
        );
        repo.set_script(user_id, vec![before.clone(), after.clone()]);
        assert!(handler.get(user_id, novel_id).await.is_err());
        let mut renamed = after.clone();
        renamed.reader_identity = Some("新名字".into());
        for (initial, final_progress) in [
            (after.clone(), before.clone()),
            (before.clone(), renamed),
            (before, progress(user_id, novel_id, 2, Some(&character))),
        ] {
            repo.set_script(user_id, vec![initial, final_progress]);
            assert!(handler
                .validated_progress(user_id, novel_id, ProgressRead::MonotonicAdvance)
                .await
                .is_err());
        }
    }

    #[tokio::test]
    async fn world_source_projection_rechecks_progress_after_canon_and_lexical_source_io() {
        let novel_id = Uuid::new_v4();
        let user_id = Uuid::new_v4();
        let character = persona_character(novel_id);
        let (handler, _, _, progress_repo, canon_repo) = handler(
            ready_novel(novel_id, 2),
            &[user_id],
            vec![character.clone()],
            vec![
                Chapter::new(novel_id, 1, None, "沈知微在庭院里。".into()),
                Chapter::new(novel_id, 2, None, "后续剧情。".into()),
            ],
            vec![progress(user_id, novel_id, 2, None)],
        );
        *canon_repo.model.lock().unwrap() =
            Some(canon_model(novel_id, character.id, Uuid::new_v4()));
        let delta = handler
            .world_source_delta(user_id, novel_id, 1, 1, 1, 2)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(delta.characters[0].definition.id, character.id);
        assert_eq!(delta.character_goals[0].definition.id, "goal");
        progress_repo.set_script(
            user_id,
            vec![
                progress(user_id, novel_id, 2, None),
                progress(user_id, novel_id, 2, None),
                progress(user_id, novel_id, 1, None),
                progress(user_id, novel_id, 1, None),
            ],
        );
        assert!(
            matches!(handler.world_source_delta(user_id, novel_id, 1, 1, 1, 2).await,
            Err(ReadingProgressError::Validation(message)) if message.contains("no longer unlocked"))
        );
    }

    #[tokio::test]
    async fn list_and_detail_are_progress_bound_per_user_without_mutating_characters() {
        let novel_id = Uuid::new_v4();
        let character = persona_character(novel_id);
        let mut future = Character::new(novel_id, "顾远".into(), CharacterRole::Supporting);
        future.description = Some("第二章才揭示的角色。".into());
        future.first_appearance_chapter = Some(2);
        let novel = ready_novel(novel_id, 2);
        let full_user = Uuid::new_v4();
        let partial_user = Uuid::new_v4();
        let (handler, calls, character_repo, _, _) = handler(
            novel,
            &[full_user, partial_user],
            vec![character.clone(), future],
            vec![
                Chapter::new(novel_id, 1, None, "沈知微在庭院里。".into()),
                Chapter::new(novel_id, 2, None, "顾远走进大厅。".into()),
            ],
            vec![
                progress(full_user, novel_id, 2, None),
                progress(partial_user, novel_id, 1, None),
            ],
        );

        let full_list = handler
            .list_available_characters(full_user, novel_id)
            .await
            .unwrap();
        calls.assert_eq(&[
            "novel",
            "characters",
            "progress:2",
            "chapter:2",
            "novel",
            "progress:2",
        ]);
        let full_json = serde_json::to_value(
            full_list
                .iter()
                .find(|candidate| candidate.id == character.id)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(full_json["role"], "protagonist");
        assert_eq!(full_json["persona_source_chapter_high_water"], 2);
        assert_eq!(full_json["world_summary"], "世界");
        assert!(full_json.get("system_prompt").is_none());

        calls.clear();
        let partial_list = handler
            .list_available_characters(partial_user, novel_id)
            .await
            .unwrap();
        calls.assert_eq(&[
            "novel",
            "characters",
            "progress:1",
            "chapter:1",
            "evidence:[1]",
            "novel",
            "progress:1",
        ]);
        assert_eq!(partial_list.len(), 1);
        let partial_json = serde_json::to_value(&partial_list[0]).unwrap();
        assert_eq!(
            partial_json,
            serde_json::json!({
                "id": character.id,
                "novel_id": novel_id,
                "name": "沈知微",
                "first_appearance_chapter": 1,
                "chapter_chat_through": 1,
            })
        );

        calls.clear();
        let partial_detail = handler
            .get_available_character(partial_user, character.id, true)
            .await
            .unwrap();
        calls.assert_eq(&[
            "character",
            "novel",
            "characters",
            "progress:1",
            "chapter:1",
            "evidence:[1]",
            "novel",
            "progress:1",
        ]);
        let mut detail_json = serde_json::to_value(partial_detail).unwrap();
        let chapter_chat = detail_json
            .as_object_mut()
            .unwrap()
            .remove("chapter_chat_v1");
        assert_eq!(detail_json, partial_json);
        assert_eq!(
            chapter_chat.unwrap(),
            serde_json::json!({
                "through_chapter": 1,
                "source_chapter": 1,
                "excerpt": "沈知微在庭院里。",
            })
        );

        calls.clear();
        let full_detail = handler
            .get_available_character(full_user, character.id, false)
            .await
            .unwrap();
        calls.assert_eq(&[
            "character",
            "novel",
            "characters",
            "progress:2",
            "chapter:2",
            "novel",
            "progress:2",
        ]);
        assert_eq!(serde_json::to_value(full_detail).unwrap(), full_json);
        assert_eq!(
            character_repo.characters[0].system_prompt.as_deref(),
            Some("never-public")
        );
    }

    #[tokio::test]
    async fn legacy_relationship_progress_matrix() {
        let one = &[(1, true)][..];
        let two = &[(1, false), (2, true)][..];
        let three = &[(1, false), (2, false), (3, true)][..];
        let readers = [Uuid::new_v4(), Uuid::new_v4()];
        let mut cases = 0;
        for (status, ready, checkpoints) in [
            (NovelStatus::Pending, false, &[][..]),
            (NovelStatus::Pending, false, two),
            (NovelStatus::Parsing, false, two),
            (NovelStatus::Error, false, two),
            (NovelStatus::Ready, true, one),
            (NovelStatus::Ready, true, two),
            (NovelStatus::Ready, true, three),
        ] {
            let novel_id = Uuid::new_v4();
            let total = checkpoints.len() as i32;
            let mut novel = Novel::create(Uuid::new_v4(), "故事".into(), None);
            novel.id = novel_id;
            novel.status = status;
            novel.total_chapters = total;
            let from = persona_character(novel_id);
            let mut to = Character::new(novel_id, "顾远".into(), CharacterRole::Supporting);
            to.first_appearance_chapter = Some(total);
            let (kind, description) = match (ready, total) {
                (false, _) => ("秘密", "不可见"),
                (true, 2) => ("同盟", "第二章才建立的关系。"),
                (true, _) => ("同盟", "最后一章才建立的关系。"),
            };
            let relationship = CharacterRelationshipRecord {
                id: Uuid::new_v4(),
                novel_id,
                from_character_id: from.id,
                to_character_id: to.id,
                relationship_type: kind.into(),
                description: Some(description.into()),
                strength: 80,
            };
            let chapters = checkpoints
                .iter()
                .zip(["第一章。", "第二章。", "第三章。"])
                .map(|(&(chapter, _), body)| Chapter::new(novel_id, chapter, None, body.into()))
                .collect();
            let (handler, calls, character_repo, progress_repo, _) =
                handler(novel, &readers, vec![from, to], chapters, vec![]);
            *character_repo.relationships.lock().unwrap() = vec![relationship.clone()];
            if checkpoints.is_empty() {
                let result = handler
                    .list_available_relationships(readers[0], novel_id)
                    .await;
                calls.assert_eq(&["novel"]);
                assert!(result.unwrap().is_empty());
                cases += 1;
                continue;
            }

            for &(initial, at_end) in checkpoints {
                let initial_read = format!("progress:{initial}");
                let chapter_read = format!("chapter:{initial}");
                let other_chapter = if at_end { 1 } else { total };
                for &(final_chapter, still_complete) in checkpoints {
                    let final_read = format!("progress:{final_chapter}");
                    for graph_fails in [false, true] {
                        *character_repo.relationship_error.lock().unwrap() = graph_fails;
                        let full_order = [
                            "novel",
                            &initial_read,
                            &chapter_read,
                            "relationships",
                            &final_read,
                        ];
                        let (call_count, expected_len) =
                            match (ready, at_end, graph_fails, still_complete) {
                                (false, ..) => (1, Some(0)),
                                (true, false, ..) => (3, Some(0)),
                                (true, true, true, _) => (4, None),
                                (true, true, false, false) => (5, None),
                                (true, true, false, true) => (5, Some(1)),
                            };
                        for (reader, other) in [(readers[0], readers[1]), (readers[1], readers[0])]
                        {
                            progress_repo.set_script(
                                other,
                                vec![progress(other, novel_id, other_chapter, None)],
                            );
                            let mut last = progress(reader, novel_id, initial, None);
                            let first = last.clone();
                            last.current_chapter = final_chapter;
                            progress_repo.set_script(reader, vec![first, last]);
                            calls.clear();
                            let result =
                                handler.list_available_relationships(reader, novel_id).await;
                            calls.assert_eq(&full_order[..call_count]);
                            match (result, expected_len) {
                                (Ok(records), Some(len)) => {
                                    assert_eq!(records.len(), len);
                                    if let [record] = records.as_slice() {
                                        assert_eq!(record.id, relationship.id);
                                        assert_eq!(record.description, relationship.description);
                                    }
                                }
                                (Err(ReadingProgressError::Internal(_)), None) => {}
                                (actual, expected) => {
                                    panic!("expected graph size {expected:?}, got {actual:?}")
                                }
                            }
                            cases += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(cases, 105);
    }

    #[tokio::test]
    async fn source_chapter_batch_omits_missing_rows_and_rejects_bad_results() {
        let novel_id = Uuid::new_v4();
        let chapter = Chapter::new(novel_id, 3, None, "Third chapter".into());
        let (mut handler, calls, _, _, _) = handler(
            ready_novel(novel_id, 3),
            &[],
            vec![],
            vec![chapter.clone()],
            vec![],
        );
        assert!(handler
            .source_chapters_for(novel_id, HashSet::new())
            .await
            .unwrap()
            .is_empty());
        calls.assert_eq(&[]);

        let chapters = handler
            .source_chapters_for(novel_id, HashSet::from([1, 3]))
            .await
            .unwrap();
        assert_eq!(chapters.len(), 1);
        assert_eq!(chapters[&3].id, chapter.id);
        calls.assert_eq(&["evidence:[1, 3]"]);

        for result in [
            Ok(vec![Chapter::new(
                Uuid::new_v4(),
                3,
                None,
                "Foreign".into(),
            )]),
            Ok(vec![Chapter::new(novel_id, 2, None, "Unexpected".into())]),
            Ok(vec![chapter.clone(), chapter]),
            Err("database unavailable"),
        ] {
            calls.clear();
            handler.chapter_repo = Arc::new(TestChapterRepository {
                chapters: HashMap::new(),
                batch_result: Some(result),
                calls: calls.clone(),
            });
            assert!(matches!(
                handler
                    .source_chapters_for(novel_id, HashSet::from([1, 3]))
                    .await,
                Err(ReadingProgressError::Internal(_))
            ));
            calls.assert_eq(&["evidence:[1, 3]"]);
        }
        let requested = HashSet::from([1, 3, 5]);
        let rows = [1, 3, 5].map(|n| Chapter::new(novel_id, n, None, format!("Evidence {n}")));
        let mut orders = vec![vec![]];
        for first in 0..3 {
            orders.push(vec![first]);
            for second in 0..3 {
                if first != second {
                    orders.push(vec![first, second]);
                    orders.push(vec![first, second, 3 - first - second]);
                }
            }
        }
        assert_eq!(orders.len(), 16);
        let repository = |result| {
            Arc::new(TestChapterRepository {
                chapters: HashMap::new(),
                batch_result: Some(result),
                calls: calls.clone(),
            })
        };
        for order in orders {
            let returned: Vec<_> = order.iter().map(|&index| rows[index].clone()).collect();
            calls.clear();
            handler.chapter_repo = repository(Ok(returned.clone()));
            let observed = handler
                .source_chapters_for(novel_id, requested.clone())
                .await
                .unwrap();
            assert_eq!(observed.len(), returned.len(), "{order:?}");
            for row in &returned {
                assert_eq!(
                    serde_json::to_value(&observed[&row.chapter_number]).unwrap(),
                    serde_json::to_value(row).unwrap(),
                    "{order:?}"
                );
            }
            calls.assert_eq(&["evidence:[1, 3, 5]"]);

            for position in 0..=returned.len() {
                let unexpected = Chapter::new(novel_id, 2, None, "Unexpected".into());
                let foreign = Chapter::new(Uuid::new_v4(), 3, None, "Foreign".into());
                for fault in [unexpected, foreign]
                    .into_iter()
                    .chain(returned.first().cloned())
                {
                    let mut malformed = returned.clone();
                    malformed.insert(position, fault);
                    calls.clear();
                    handler.chapter_repo = repository(Ok(malformed));
                    let error = handler
                        .source_chapters_for(novel_id, requested.clone())
                        .await
                        .unwrap_err();
                    assert!(matches!(error, ReadingProgressError::Internal(cause)
                        if cause.to_string() == "chapter evidence query returned invalid rows"));
                    calls.assert_eq(&["evidence:[1, 3, 5]"]);
                }
            }
        }

        calls.clear();
        handler.chapter_repo = repository(Err("database unavailable"));
        assert!(handler
            .source_chapters_for(novel_id, HashSet::new())
            .await
            .unwrap()
            .is_empty());
        calls.assert_eq(&[]);
        let error = handler
            .source_chapters_for(novel_id, requested)
            .await
            .unwrap_err();
        assert!(matches!(error, ReadingProgressError::Internal(cause)
            if cause.to_string() == "database unavailable"));
        calls.assert_eq(&["evidence:[1, 3, 5]"]);
    }

    #[tokio::test]
    async fn source_relationship_graph_is_scoped_and_rechecks_progress_after_source_io() {
        let novel_id = Uuid::new_v4();
        let partial_user = Uuid::new_v4();
        let rewinding_user = Uuid::new_v4();
        let outsider = Uuid::new_v4();
        let character = persona_character(novel_id);
        let mut other = Character::new(novel_id, "顾衡".into(), CharacterRole::Supporting);
        other.first_appearance_chapter = Some(1);
        let first = "沈知微与顾衡是邻居。";
        let later = "沈知微与顾衡结为盟友。";
        let mut model = canon_model(novel_id, character.id, other.id);
        model.content.relationships[0].evidence.provenance = vec![SourceCitation {
            chapter_number: 1,
            excerpt: first.into(),
        }];
        model.content.relationships[0].description = "他们是邻居。".into();
        let mut future = model.content.relationships[0].clone();
        future.id = "later".into();
        future.kind = "盟友".into();
        future.description = "第二章结为盟友。".into();
        future.evidence.provenance = vec![SourceCitation {
            chapter_number: 2,
            excerpt: later.into(),
        }];
        model.content.relationships.push(future);
        let (handler, calls, _, _, canon_repo) = handler(
            ready_novel(novel_id, 2),
            &[partial_user, rewinding_user],
            vec![character, other],
            vec![
                Chapter::new(novel_id, 1, None, first.into()),
                Chapter::new(novel_id, 2, None, later.into()),
            ],
            vec![
                progress(partial_user, novel_id, 1, None),
                progress(rewinding_user, novel_id, 2, None),
                progress(rewinding_user, novel_id, 1, None),
            ],
        );
        *canon_repo.model.lock().unwrap() = Some(model.clone());
        assert!(matches!(
            handler
                .get_source_relationship_graph(outsider, novel_id)
                .await,
            Err(ReadingProgressError::NotFound)
        ));
        calls.assert_eq(&["novel"]);
        calls.clear();
        let graph = handler
            .get_source_relationship_graph(partial_user, novel_id)
            .await
            .unwrap();
        assert_eq!(graph.checkpoint_chapter, 1);
        assert_eq!(graph.relationships.len(), 1);
        assert_eq!(graph.relationships[0].description, "他们是邻居。");
        assert_eq!(graph.characters.len(), 2);
        calls.assert_eq(&[
            "novel",
            "progress:1",
            "chapter:1",
            "canon:1",
            "characters",
            "evidence:[1]",
            "novel",
            "progress:1",
        ]);
        calls.clear();
        assert!(matches!(
            handler
                .get_source_relationship_graph(rewinding_user, novel_id)
                .await,
            Err(ReadingProgressError::Internal(_))
        ));
        calls.assert_eq(&[
            "novel",
            "progress:2",
            "chapter:2",
            "canon:1",
            "characters",
            "evidence:[1, 2]",
            "novel",
            "progress:1",
        ]);
        calls.clear();
        model.novel_id = Uuid::new_v4();
        *canon_repo.model.lock().unwrap() = Some(model);
        assert!(matches!(
            handler
                .get_source_relationship_graph(partial_user, novel_id)
                .await,
            Err(ReadingProgressError::NotFound)
        ));
        calls.assert_eq(&["novel", "progress:1", "chapter:1", "canon:1"]);
    }

    #[tokio::test]
    async fn canon_grounding_requires_exact_completion_and_rechecks_after_canon_io() {
        let novel_id = Uuid::new_v4();
        let full_user = Uuid::new_v4();
        let partial_user = Uuid::new_v4();
        let rewinding_user = Uuid::new_v4();
        let character = persona_character(novel_id);
        let mut other = Character::new(novel_id, "顾衡".into(), CharacterRole::Supporting);
        other.first_appearance_chapter = Some(1);
        let full = progress(full_user, novel_id, 2, None);
        let partial = progress(partial_user, novel_id, 1, None);
        let before_rewind = progress(rewinding_user, novel_id, 2, None);
        let after_rewind = progress(rewinding_user, novel_id, 1, None);
        let (handler, calls, _, _, canon_repo) = handler(
            ready_novel(novel_id, 2),
            &[full_user, partial_user, rewinding_user],
            vec![character.clone(), other.clone()],
            vec![
                Chapter::new(novel_id, 1, None, "第一章。".into()),
                Chapter::new(novel_id, 2, None, "第二章。".into()),
            ],
            vec![full, partial, before_rewind, after_rewind],
        );
        *canon_repo.model.lock().unwrap() = Some(canon_model(novel_id, character.id, other.id));

        let grounding = handler
            .get_character_canon_grounding(full_user, novel_id, character.id, 2)
            .await
            .unwrap();
        assert_eq!(grounding.model_version, 1);
        assert_eq!(grounding.goals[0].description, "保护同伴");
        assert_eq!(grounding.relationships[0].other_character_name, "顾衡");
        calls.assert_eq(&[
            "novel",
            "progress:2",
            "chapter:2",
            "canon:1",
            "characters",
            "novel",
            "progress:2",
        ]);

        calls.clear();
        assert!(matches!(
            handler
                .get_character_canon_grounding(partial_user, novel_id, character.id, 2)
                .await,
            Err(ReadingProgressError::NotFound)
        ));
        calls.assert_eq(&["novel", "progress:1", "chapter:1"]);

        calls.clear();
        assert!(matches!(
            handler
                .get_character_canon_grounding(rewinding_user, novel_id, character.id, 2)
                .await,
            Err(ReadingProgressError::Internal(_))
        ));
        calls.assert_eq(&[
            "novel",
            "progress:2",
            "chapter:2",
            "canon:1",
            "characters",
            "novel",
            "progress:1",
        ]);

        calls.clear();
        assert!(matches!(
            handler
                .get_character_canon_grounding(Uuid::new_v4(), novel_id, character.id, 2)
                .await,
            Err(ReadingProgressError::NotFound)
        ));
        calls.assert_eq(&["novel"]);

        *canon_repo.model.lock().unwrap() = None;
        calls.clear();
        assert!(matches!(
            handler
                .get_character_canon_grounding(full_user, novel_id, character.id, 2)
                .await,
            Err(ReadingProgressError::NotFound)
        ));
        calls.assert_eq(&["novel", "progress:2", "chapter:2", "canon:1"]);
    }

    #[tokio::test]
    async fn complete_to_rewind_race_never_returns_a_full_list_or_detail() {
        let novel_id = Uuid::new_v4();
        let character = persona_character(novel_id);
        let novel = ready_novel(novel_id, 2);
        let user_id = Uuid::new_v4();
        let full = progress(user_id, novel_id, 2, None);
        let rewound = progress(user_id, novel_id, 1, None);
        let (handler, calls, _, progress_repo, _) = handler(
            novel,
            &[user_id],
            vec![character.clone()],
            vec![
                Chapter::new(novel_id, 1, None, "沈知微在庭院里。".into()),
                Chapter::new(novel_id, 2, None, "第二章。".into()),
            ],
            vec![full.clone(), rewound.clone()],
        );

        assert!(matches!(
            handler.list_available_characters(user_id, novel_id).await,
            Err(ReadingProgressError::Internal(_))
        ));
        calls.assert_eq(&[
            "novel",
            "characters",
            "progress:2",
            "chapter:2",
            "novel",
            "progress:1",
        ]);

        progress_repo.set_script(user_id, vec![full, rewound]);
        calls.clear();
        assert!(matches!(
            handler
                .get_available_character(user_id, character.id, true)
                .await,
            Err(ReadingProgressError::Internal(_))
        ));
        calls.assert_eq(&[
            "character",
            "novel",
            "characters",
            "progress:2",
            "chapter:2",
            "novel",
            "progress:1",
        ]);
    }

    #[tokio::test]
    async fn stable_alias_only_identity_after_rewind_is_typed_unavailable() {
        let novel_id = Uuid::new_v4();
        let character = persona_character(novel_id);
        let novel = ready_novel(novel_id, 2);
        let user_id = Uuid::new_v4();
        let (handler, calls, _, _, _) = handler(
            novel,
            &[user_id],
            vec![character.clone()],
            vec![
                Chapter::new(novel_id, 1, None, "沈姑娘在庭院里。".into()),
                Chapter::new(novel_id, 2, None, "第二章。".into()),
            ],
            vec![progress(user_id, novel_id, 1, Some(&character))],
        );

        assert!(matches!(
            handler.get(user_id, novel_id).await,
            Err(ReadingProgressError::IdentityUnavailable)
        ));
        calls.assert_eq(&[
            "novel",
            "progress:1",
            "chapter:1",
            "characters",
            "evidence:[1]",
            "progress:1",
        ]);
    }

    mod import_handler_tests {
        use super::*;
        use crate::domain::ports::DocumentExtractionError;
        use crate::domain::repositories::PendingSourceFileDeletion;

        struct Unused;

        #[async_trait::async_trait]
        impl LlmPort for Unused {
            async fn chat_json(&self, _: Uuid, _: NovelLlmTask, _: &str) -> Result<String> {
                unreachable!("an unclaimed import calls no provider")
            }
        }

        #[async_trait::async_trait]
        impl ImagePort for Unused {
            async fn generate(&self, _: &str) -> Result<String> {
                unreachable!("an unclaimed import calls no provider")
            }
        }

        #[async_trait::async_trait]
        impl PrivacyCleanupPort for Unused {
            async fn clear_novel(&self, _: Uuid, _: Uuid) -> Result<()> {
                unreachable!("unused test port method")
            }

            async fn allow_novel(&self, _: Uuid, _: Uuid) -> Result<()> {
                unreachable!("unused test port method")
            }
        }

        impl DocumentTextExtractor for Unused {
            fn extract_text(
                &self,
                _: Option<&str>,
                _: Option<&str>,
                _: &[u8],
            ) -> std::result::Result<String, DocumentExtractionError> {
                unreachable!("unused test port method")
            }
        }

        #[async_trait::async_trait]
        impl SourceFileDeletionRepository for Unused {
            async fn reserve_upload(&self, _: &str, _: DateTime<Utc>) -> Result<()> {
                unreachable!("unused test repository method")
            }

            async fn enqueue_cleanup(&self, _: &str, _: DateTime<Utc>) -> Result<()> {
                unreachable!("unused test repository method")
            }

            async fn due(&self, _: i64) -> Result<Vec<PendingSourceFileDeletion>> {
                unreachable!("unused test repository method")
            }

            async fn complete(&self, _: &str, _: &str) -> Result<()> {
                unreachable!("unused test repository method")
            }

            async fn retry(&self, _: &str, _: &str, _: &str, _: DateTime<Utc>) -> Result<()> {
                unreachable!("unused test repository method")
            }
        }

        fn command_handler(
            novel: Novel,
            chapters: Vec<Chapter>,
        ) -> (Arc<NovelCommandHandler>, CallLog) {
            let calls = CallLog::default();
            let handler = NovelCommandHandler {
                novel_repo: Arc::new(TestNovelRepository {
                    expected_completion_attempt: None,
                    novel: novel.clone(),
                    readers: HashSet::new(),
                    calls: calls.clone(),
                }),
                chapter_repo: Arc::new(TestChapterRepository {
                    chapters: chapters
                        .into_iter()
                        .map(|chapter| (chapter.chapter_number, chapter))
                        .collect(),
                    batch_result: None,
                    calls: calls.clone(),
                }),
                character_repo: Arc::new(TestCharacterRepository {
                    novel_id: novel.id,
                    characters: Vec::new(),
                    relationships: Mutex::new(Vec::new()),
                    relationship_error: Mutex::new(false),
                    calls: calls.clone(),
                }),
                canon_repo: Arc::new(TestCanonStoryModelRepository {
                    expect_latest: false,
                    expected_import_attempt: None,
                    saved_checkpoints: Mutex::default(),
                    model: Mutex::new(None),
                    calls: calls.clone(),
                }),
                llm: Arc::new(Unused),
                image_client: Arc::new(Unused),
                privacy_cleanup: Arc::new(Unused),
                source_storage: None,
                source_deletions: Arc::new(Unused),
                document_extractor: Arc::new(Unused),
                acceptance_permits: Arc::new(Semaphore::new(1)),
                import_permits: Arc::new(Semaphore::new(1)),
                active_import_users: Arc::new(Mutex::new(HashSet::new())),
            };
            (Arc::new(handler), calls)
        }

        fn pending_novel() -> Novel {
            Novel::create(Uuid::new_v4(), "故事".into(), None)
        }

        const CANON_SOURCE: &str = "The bell rang. Tessa closed the gate. The hall fell quiet.";
        const CANON_EXCERPT: &str = "Tessa closed the gate.";
        const UNREAD_EXCERPT: &str = "Tessa closed the gate. The hall fell quiet.";

        struct CanonRejection {
            response: String,
            code: &'static str,
            reason: &'static str,
        }

        fn canon_rejections() -> [CanonRejection; 5] {
            let evidence = |excerpt| CanonRejection {
                response: canon_response(excerpt, true),
                code: "evidence_mismatch",
                reason: "evidence excerpt must be a source-verbatim substring",
            };
            [
                evidence("Rain fell."),
                evidence("The dog barked."),
                evidence("Tessa left."),
                CanonRejection {
                    response: "{!".into(),
                    code: "json_syntax",
                    reason: "chunk JSON is invalid: key must be a string at line 1 column 2",
                },
                CanonRejection {
                    response: canon_response(CANON_EXCERPT, false),
                    code: "shape_invalid",
                    reason: "ending presence must match FINAL_CHUNK",
                },
            ]
        }

        fn short_canon_histories(
            rejections: &[CanonRejection],
        ) -> impl Iterator<Item = Vec<&CanonRejection>> {
            std::iter::once(vec![])
                .chain(rejections.iter().map(|first| vec![first]))
                .chain(rejections.iter().flat_map(move |first| {
                    rejections.iter().map(move |second| vec![first, second])
                }))
        }

        struct ScriptedCanonLlm {
            responses: Mutex<VecDeque<Result<String>>>,
            prompts: Mutex<Vec<String>>,
        }

        #[async_trait::async_trait]
        impl LlmPort for ScriptedCanonLlm {
            async fn chat_json(&self, _: Uuid, task: NovelLlmTask, prompt: &str) -> Result<String> {
                assert!(matches!(task, NovelLlmTask::CanonExtraction));
                self.prompts.lock().unwrap().push(prompt.to_owned());
                self.responses
                    .lock()
                    .unwrap()
                    .pop_front()
                    .expect("unexpected Canon provider request")
            }
        }

        fn canon_response(excerpt: &str, final_chunk: bool) -> String {
            let evidence = serde_json::json!({"excerpt": excerpt, "confidence": 0.9});
            serde_json::json!({
                "arc": {
                    "key": "gate",
                    "title": "The gate",
                    "summary": "The gate closes.",
                    "evidence": evidence,
                },
                "events": [{
                    "summary": "Tessa closed the gate.",
                    "characters": ["Tessa"],
                    "evidence": evidence,
                }],
                "character_states": [{
                    "name": "Tessa",
                    "state": "Tessa finished closing the gate.",
                    "evidence": evidence,
                }],
                "ending": final_chunk.then(|| serde_json::json!({
                    "summary": "The gate is closed.", "evidence": evidence,
                })),
            })
            .to_string()
        }

        async fn run_canon_chunk_script(
            rejections: &[&CanonRejection],
            terminal: Option<Result<String>>,
        ) -> Result<()> {
            let expected_dispatches = rejections.len() + usize::from(terminal.is_some());
            let unread_reply = canon_response(UNREAD_EXCERPT, true);
            let responses = rejections
                .iter()
                .map(|rejection| Ok(rejection.response.clone()))
                .chain(terminal)
                .chain([Ok(unread_reply.clone())])
                .collect();
            let novel = pending_novel();
            let chapters = [Chapter::new(novel.id, 1, None, CANON_SOURCE.into())];
            let characters = [Character::new(
                novel.id,
                "Tessa".into(),
                CharacterRole::Protagonist,
            )];
            let claim = ImportClaim {
                novel_id: novel.id,
                user_id: novel.user_id,
                stage: ImportStage::Enriched,
                attempt: 2,
            };
            let plan = canon_story_extractor::build_scan_plan(&chapters).unwrap();
            let [chunk] = plan.as_slice() else {
                panic!("expected one Canon chunk");
            };
            let initial =
                canon_story_extractor::build_prompt(&novel.title, chunk, &characters).unwrap();
            let (mut handler, calls) = command_handler(novel.clone(), Vec::new());
            let llm = Arc::new(ScriptedCanonLlm {
                responses: Mutex::new(responses),
                prompts: Mutex::default(),
            });
            let canon_repo = Arc::new(TestCanonStoryModelRepository {
                expect_latest: true,
                expected_import_attempt: Some(claim.attempt),
                saved_checkpoints: Mutex::default(),
                model: Mutex::new(None),
                calls: calls.clone(),
            });
            let handler = Arc::get_mut(&mut handler).unwrap();
            handler.llm = llm.clone();
            handler.canon_repo = canon_repo.clone();
            handler.novel_repo = Arc::new(TestNovelRepository {
                expected_completion_attempt: Some(claim.attempt),
                novel: novel.clone(),
                readers: HashSet::new(),
                calls: calls.clone(),
            });
            let budget = Arc::new(ImportLlmDispatchBudget::new(4));
            let result = handler
                .complete_canon_async(&novel, &chapters, &characters, &claim, budget.clone())
                .await;

            let prompts = llm.prompts.lock().unwrap();
            assert_eq!(prompts.len(), expected_dispatches, "Canon chunk dispatches");
            assert!(prompts[0].contains(CANON_SOURCE));
            assert!(!prompts[0].contains("CORRECTION REQUIRED"));
            assert_eq!(prompts[0], initial);
            for (retry, rejection) in prompts[1..].iter().zip(rejections) {
                let reason = rejection.reason;
                let expected = format!(
                    "{initial}\n\nCORRECTION REQUIRED: the previous response was rejected because invalid canonical extraction: {reason}. Return a completely new JSON object. Fix that validation error; copy every evidence excerpt directly from SOURCE."
                );
                assert!(
                    retry == &expected,
                    "incorrect Canon correction prompt for {reason}"
                );
            }
            assert_eq!(
                budget.remaining.load(Ordering::Relaxed),
                4 - expected_dispatches
            );
            let unread = llm.responses.lock().unwrap();
            assert_eq!(unread.len(), 1);
            assert_eq!(unread[0].as_ref().unwrap(), &unread_reply);

            let checkpoints = canon_repo.saved_checkpoints.lock().unwrap();
            let model = canon_repo.model.lock().unwrap();
            if result.is_ok() {
                calls.assert_eq(&[
                    "canon",
                    "find-checkpoint",
                    "save-checkpoint",
                    "insert-model",
                    "complete",
                ]);
                let expected: canon_story_extractor::ChunkExtraction =
                    serde_json::from_str(&canon_response(CANON_EXCERPT, true)).unwrap();
                assert_eq!(
                    checkpoints.as_slice(),
                    [serde_json::to_string(&expected).unwrap()]
                );

                let model = model.as_ref().unwrap();
                assert_eq!(model.novel_id, novel.id);
                assert_eq!(model.model_version, 1);
                assert_eq!(
                    model.prompt_version,
                    canon_story_extractor::CANON_EXTRACTION_PROMPT_VERSION
                );
                assert_eq!(model.content.arcs.len(), 1);
                assert_eq!(model.content.events.len(), 1);
                let expected = [SourceCitation {
                    chapter_number: 1,
                    excerpt: CANON_EXCERPT.into(),
                }];
                for evidence in [
                    &model.content.arcs[0].evidence,
                    &model.content.events[0].evidence,
                    &model.content.ending.evidence,
                ] {
                    assert_eq!(evidence.provenance, expected);
                }
            } else {
                assert!(checkpoints.is_empty(), "checkpoint saved before {result:?}");
                assert!(model.is_none());
                calls.assert_eq(&["canon", "find-checkpoint"]);
            }
            result
        }

        const SCAN_ORDER_EVENTS: [&str; 3] = [
            "Tessa opened the outer gate.",
            "Tessa raised the bridge.",
            "Tessa sealed the keep.",
        ];

        #[derive(Default)]
        struct GatedCanonScan {
            releases: [tokio::sync::Notify; 3],
            grouping: Mutex<Option<serde_json::Value>>,
        }

        #[async_trait::async_trait]
        impl LlmPort for GatedCanonScan {
            async fn chat_json(&self, _: Uuid, task: NovelLlmTask, prompt: &str) -> Result<String> {
                assert!(matches!(task, NovelLlmTask::CanonExtraction));
                if let Some((_, input)) = prompt.split_once("\nSELECTION_INPUT:\n") {
                    let mut grouping = self.grouping.lock().unwrap();
                    assert!(grouping.is_none());
                    *grouping = Some(serde_json::from_str(input)?);
                    return Ok(r#"{"groups":[[0],[1],[2]]}"#.into());
                }
                assert!(
                    !prompt.contains("CORRECTION REQUIRED"),
                    "invalid scripted chunk"
                );
                let index = SCAN_ORDER_EVENTS
                    .iter()
                    .position(|excerpt| prompt.contains(excerpt))
                    .expect("chunk includes its original marker");
                self.releases[index].notified().await;
                let mut reply: serde_json::Value =
                    serde_json::from_str(&canon_response(SCAN_ORDER_EVENTS[index], index == 2))?;
                reply["events"][0]["summary"] = SCAN_ORDER_EVENTS[index].into();
                Ok(reply.to_string())
            }
        }

        #[tokio::test]
        async fn canon_scan_restores_source_order_after_unordered_checkpoints() {
            for order in [[0, 1, 2], [1, 0, 2]] {
                let novel = pending_novel();
                let mut source = String::new();
                for excerpt in &SCAN_ORDER_EVENTS[..2] {
                    source.push_str(excerpt);
                    source.push_str(&"x".repeat(16_000 - excerpt.len()));
                }
                source.push_str(SCAN_ORDER_EVENTS[2]);
                let chapters = [Chapter::new(novel.id, 1, None, source)];
                let characters = [Character::new(
                    novel.id,
                    "Tessa".into(),
                    CharacterRole::Protagonist,
                )];
                let claim = ImportClaim {
                    novel_id: novel.id,
                    user_id: novel.user_id,
                    stage: ImportStage::Enriched,
                    attempt: 2,
                };
                let (mut handler, calls) = command_handler(novel.clone(), Vec::new());
                let llm = Arc::new(GatedCanonScan::default());
                let canon = Arc::new(TestCanonStoryModelRepository {
                    expect_latest: true,
                    expected_import_attempt: Some(claim.attempt),
                    saved_checkpoints: Mutex::default(),
                    model: Mutex::new(None),
                    calls: calls.clone(),
                });
                let handler = Arc::get_mut(&mut handler).unwrap();
                handler.llm = llm.clone();
                handler.canon_repo = canon.clone();
                handler.novel_repo = Arc::new(TestNovelRepository {
                    expected_completion_attempt: Some(claim.attempt),
                    novel: novel.clone(),
                    readers: HashSet::new(),
                    calls,
                });
                let mut scan = Box::pin(handler.complete_canon_async(
                    &novel,
                    &chapters,
                    &characters,
                    &claim,
                    Arc::new(ImportLlmDispatchBudget::new(4)),
                ));
                for (completed, &index) in order[..2].iter().enumerate() {
                    llm.releases[index].notify_one();
                    tokio::select! {
                        result = &mut scan => panic!("scan ended before checkpoint {index}: {result:?}"),
                        saved = tokio::time::timeout(
                            std::time::Duration::from_secs(2), canon.calls.checkpoint_saved.notified(),
                        ) => saved.expect("released chunk checkpoint"),
                    }
                    let checkpoints = canon.saved_checkpoints.lock().unwrap();
                    assert_eq!(checkpoints.len(), completed + 1);
                    let saved: canon_story_extractor::ChunkExtraction =
                        serde_json::from_str(&checkpoints[completed]).unwrap();
                    assert_eq!(saved.events[0].evidence.excerpt, SCAN_ORDER_EVENTS[index]);
                    assert!(llm.grouping.lock().unwrap().is_none());
                }
                llm.releases[2].notify_one();
                tokio::time::timeout(std::time::Duration::from_secs(2), scan)
                    .await
                    .expect("final chunk and grouping")
                    .unwrap();
                let checkpoints = canon.saved_checkpoints.lock().unwrap();
                assert_eq!(
                    checkpoints.len(),
                    4,
                    "three chunks and one grouping checkpoint"
                );
                let last: canon_story_extractor::ChunkExtraction =
                    serde_json::from_str(&checkpoints[2]).unwrap();
                assert_eq!(last.events[0].evidence.excerpt, SCAN_ORDER_EVENTS[2]);
                let grouping = llm.grouping.lock().unwrap();
                let groups = grouping.as_ref().unwrap()["source_chunks"]
                    .as_array()
                    .unwrap();
                assert_eq!(groups.len(), 3);
                let model = canon.model.lock().unwrap();
                let events = &model.as_ref().unwrap().content.events;
                assert_eq!(events.len(), 3);
                for (index, excerpt) in SCAN_ORDER_EVENTS.into_iter().enumerate() {
                    let chunk = &groups[index];
                    assert_eq!(chunk["chapter_number"], 1);
                    assert_eq!(
                        chunk["chunk_index"], index,
                        "grouping source order for {order:?}"
                    );
                    assert_eq!(chunk["candidates"][0]["index"], index);
                    assert_eq!(chunk["candidates"][0]["summary"], excerpt);
                    assert_eq!(chunk["candidates"][0]["evidence_excerpt"], excerpt);
                    assert_eq!(events[index].id, format!("event-{}", index + 1));
                    assert_eq!(events[index].sequence, i32::try_from(index).unwrap() + 1);
                    assert_eq!(events[index].summary, excerpt);
                    assert_eq!(
                        events[index].evidence.provenance,
                        [SourceCitation {
                            chapter_number: 1,
                            excerpt: excerpt.into(),
                        }]
                    );
                }
            }
        }

        #[tokio::test]
        async fn canon_chunk_accepts_verbatim_response_within_three_dispatches() {
            for history in short_canon_histories(&canon_rejections()) {
                run_canon_chunk_script(&history, Some(Ok(canon_response(CANON_EXCERPT, true))))
                    .await
                    .unwrap();
            }
        }

        #[tokio::test]
        async fn canon_chunk_stops_after_three_rejections() {
            let rejections = canon_rejections();
            for first in &rejections {
                for second in &rejections {
                    for third in &rejections {
                        let error = run_canon_chunk_script(&[first, second, third], None)
                            .await
                            .unwrap_err();
                        let failure = error.downcast_ref::<CanonValidationFailed>().unwrap();
                        assert_eq!(
                            failure.to_string(),
                            "AI story model response could not be validated"
                        );
                        let validation = failure
                            .0
                            .downcast_ref::<canon_story_extractor::CanonExtractionError>()
                            .unwrap();
                        assert_eq!(validation.reason_code(), third.code);
                        assert_eq!(
                            validation.to_string(),
                            format!("invalid canonical extraction: {}", third.reason)
                        );
                    }
                }
            }
        }

        #[tokio::test]
        async fn canon_chunk_stops_on_provider_failure() {
            for history in short_canon_histories(&canon_rejections()) {
                let message = format!("connection reset at dispatch {}", history.len() + 1);
                let transport =
                    std::io::Error::new(std::io::ErrorKind::ConnectionReset, message.clone());
                let error = run_canon_chunk_script(&history, Some(Err(transport.into())))
                    .await
                    .unwrap_err();
                let failure = error.downcast_ref::<CanonProviderFailed>().unwrap();
                assert_eq!(
                    failure.to_string(),
                    "AI request for story model analysis failed"
                );
                let transport = failure.0.downcast_ref::<std::io::Error>().unwrap();
                assert_eq!(transport.kind(), std::io::ErrorKind::ConnectionReset);
                assert_eq!(transport.to_string(), message);
            }
        }

        fn count(calls: &CallLog, call: &str) -> usize {
            calls
                .entries
                .lock()
                .unwrap()
                .iter()
                .filter(|seen| *seen == call)
                .count()
        }

        async fn assert_stops(handle: tokio::task::JoinHandle<()>) {
            tokio::time::timeout(Duration::from_secs(600), handle)
                .await
                .expect("import recovery did not stop")
                .unwrap();
        }

        #[tokio::test]
        async fn closed_admission_prevents_recovery_claims() {
            let (handler, calls) = command_handler(pending_novel(), Vec::new());
            let (_stop, running) = watch::channel(false);
            handler.recover_imports_once(&running).await.unwrap();
            calls.assert_eq(&["recoverable", "claim"]);

            calls.clear();
            handler.import_permits.close();
            handler.recover_imports_once(&running).await.unwrap();
            calls.assert_eq(&["recoverable"]);
        }

        #[tokio::test]
        async fn upload_after_closure_returns_ids_and_leaves_the_job_unclaimed() {
            let novel = pending_novel();
            let (handler, calls) = command_handler(novel.clone(), Vec::new());
            handler.import_permits.close();

            let ids = handler
                .handle_import_batch(vec![ImportNovelCommand {
                    user_id: novel.user_id,
                    title: "故事".into(),
                    author: None,
                    raw_content: Some("第一章 开始\n沈知微走进庭院。".into()),
                    source_bytes: None,
                    deviation_mode: None,
                }])
                .await
                .unwrap();

            assert_eq!(ids.len(), 1);
            calls.assert_eq(&["create"]);
        }

        #[tokio::test]
        async fn over_budget_upload_and_retry_fail_before_durable_writes() {
            let mut novel = pending_novel();
            novel.mark_error("provider failed".into());
            let chapter = "a".repeat(3 * 1024 * 1024);
            // Two explicit headers avoid the parser's 3,000-character fallback and chapter cap.
            let source = format!("Chapter 1\n{chapter}\nChapter 2\n{chapter}");
            let chapters = vec![
                Chapter::new(novel.id, 1, None, chapter.clone()),
                Chapter::new(novel.id, 2, None, chapter),
            ];
            let (handler, calls) = command_handler(novel.clone(), chapters);
            let upload = handler
                .handle_import_batch(vec![ImportNovelCommand {
                    user_id: novel.user_id,
                    title: "Test import".into(),
                    author: None,
                    raw_content: Some(source),
                    source_bytes: None,
                    deviation_mode: None,
                }])
                .await
                .unwrap_err();
            assert!(upload.downcast_ref::<ImportBudgetExceeded>().is_some());
            calls.assert_eq(&[]);

            let retry = handler
                .retry_import(novel.user_id, novel.id)
                .await
                .unwrap_err();
            assert!(retry.downcast_ref::<ImportBudgetExceeded>().is_some());
            calls.assert_eq(&["novel", "chapters"]);

            calls.clear();
            let resumed = handler
                .process_import(&ImportClaim {
                    novel_id: novel.id,
                    user_id: novel.user_id,
                    stage: ImportStage::Enriched,
                    attempt: 2,
                })
                .await
                .unwrap_err();
            assert!(resumed.downcast_ref::<ImportBudgetExceeded>().is_some());
            calls.assert_eq(&["novel", "chapters"]);
        }

        #[tokio::test]
        async fn enriched_resume_reuses_persisted_characters_and_canon() {
            let novel = pending_novel();
            let characters = vec![persona_character(novel.id)];
            let chapters = vec![Chapter::new(novel.id, 1, None, "沈知微走进庭院。".into())];
            let (mut handler, calls) = command_handler(novel.clone(), chapters);
            let resume = Arc::get_mut(&mut handler).unwrap();
            resume.novel_repo = Arc::new(TestNovelRepository {
                novel: novel.clone(),
                expected_completion_attempt: Some(2),
                readers: HashSet::new(),
                calls: calls.clone(),
            });
            resume.canon_repo = Arc::new(TestCanonStoryModelRepository {
                expect_latest: true,
                expected_import_attempt: None,
                saved_checkpoints: Mutex::default(),
                model: Mutex::new(Some(canon_model(novel.id, characters[0].id, Uuid::nil()))),
                calls: calls.clone(),
            });
            resume.character_repo = Arc::new(TestCharacterRepository {
                novel_id: novel.id,
                characters: characters.clone(),
                relationships: Mutex::new(Vec::new()),
                relationship_error: Mutex::new(false),
                calls: calls.clone(),
            });

            let resumed = handler
                .process_import(&ImportClaim {
                    novel_id: novel.id,
                    user_id: novel.user_id,
                    stage: ImportStage::Enriched,
                    attempt: 2,
                })
                .await
                .unwrap();
            assert_eq!(resumed.len(), 1);
            assert_eq!(resumed[0].id, characters[0].id);
            calls.assert_eq(&["novel", "chapters", "characters", "canon", "complete"]);
        }

        #[tokio::test]
        async fn enriched_resume_preserves_the_unusable_chapters_error() {
            let novel = pending_novel();
            let chapters = vec![Chapter::new(novel.id, 2, None, "gapped chapters".into())];
            let (handler, calls) = command_handler(novel.clone(), chapters);
            let error = handler
                .process_import(&ImportClaim {
                    novel_id: novel.id,
                    user_id: novel.user_id,
                    stage: ImportStage::Enriched,
                    attempt: 2,
                })
                .await
                .unwrap_err();
            assert!(error.downcast_ref::<ImportChaptersUnusable>().is_some());
            calls.assert_eq(&["novel", "chapters"]);
        }

        #[tokio::test]
        async fn retry_after_closure_is_capacity_unavailable_and_leaves_the_job_failed() {
            let mut novel = pending_novel();
            novel.mark_error("provider failed".into());
            let chapters = vec![Chapter::new(novel.id, 1, None, "沈知微走进庭院。".into())];
            let (handler, calls) = command_handler(novel.clone(), chapters);
            handler.import_permits.close();

            let error = handler
                .retry_import(novel.user_id, novel.id)
                .await
                .unwrap_err();

            assert!(error.downcast_ref::<ImportCapacityUnavailable>().is_some());
            calls.assert_eq(&["novel", "chapters"]);
        }

        fn lease_pair(
            replies: [impl IntoIterator<Item = Result<bool>>; 2],
        ) -> (LeaseGuard, LeaseGuard, [CallLog; 2], Uuid) {
            let novel = pending_novel();
            let id = novel.id;
            let [(imports, import_calls), (rules, rule_calls)] = replies.map(|renewals| {
                let (handler, calls) = command_handler(novel.clone(), Vec::new());
                calls.renewals.lock().unwrap().extend(renewals);
                (handler, calls)
            });
            let repo = rules.canon_repo.clone();
            (
                LeaseGuard::import(imports.novel_repo.clone(), id, 7),
                LeaseGuard::game_rules(repo, id, 3, BASIC_GAME_RULE_PROMPT_VERSION.into(), 9),
                [import_calls, rule_calls],
                id,
            )
        }

        #[tokio::test(start_paused = true)]
        async fn novel_lease_cadence_arguments_and_drop() {
            let replies = || std::iter::repeat_with(|| Ok(true)).take(5);
            let (import, rules, calls, id) = lease_pair([replies(), replies()]);
            let arguments = [format!("{id}:7"), format!("{id}:3:novel-game-rules-v2:9")];
            let assert_calls = |renewals| {
                for (calls, arguments) in calls.iter().zip(&arguments) {
                    calls.assert_eq(&vec![arguments.as_str(); renewals]);
                }
            };
            for (millis, renewals) in [(29_999, 0), (2, 1), (29_998, 1), (2, 2)] {
                tokio::time::sleep(Duration::from_millis(millis)).await;
                assert_calls(renewals);
            }
            tokio::time::advance(Duration::from_secs(91)).await;
            tokio::time::sleep(Duration::from_millis(1)).await;
            assert_calls(3);
            drop((import, rules));
            tokio::time::sleep(Duration::from_secs(60)).await;
            assert_calls(3);
        }

        #[tokio::test(start_paused = true)]
        async fn novel_lease_denial_and_error_interrupt_and_fence() {
            use std::{cell::Cell, future::poll_fn, pin::pin, task::Poll};

            for (denied, ready) in [(false, None), (true, None), (false, Some(()))] {
                let rejected = || Err(anyhow::anyhow!("renewal failed"));
                let (import_reply, rule_reply) = if denied {
                    (Ok(false), rejected())
                } else {
                    (rejected(), Ok(false))
                };
                let (mut import, mut rules, _, _) = lease_pair([[import_reply], [rule_reply]]);
                let released = Cell::new(None);
                let operation = || poll_fn(|_| released.get().map_or(Poll::Pending, Poll::Ready));
                {
                    let work =
                        futures::future::join(import.run(operation()), rules.run(operation()));
                    let mut work = pin!(work);
                    assert!(futures::poll!(work.as_mut()).is_pending());
                    tokio::time::sleep(Duration::from_secs(31)).await;
                    released.set(ready);
                    let results = tokio::time::timeout(Duration::from_secs(1), work)
                        .await
                        .unwrap();
                    assert_eq!(results, (ready, ready), "lease result priority");
                }
                let started = Cell::new(false);
                let start = || async { started.replace(true) };
                let results = futures::future::join(import.run(start()), rules.run(start())).await;
                assert_eq!(results, (None, None), "known lease loss");
                assert!(!started.get(), "work started after known lease loss");
            }
        }

        #[tokio::test(start_paused = true)]
        async fn import_recovery_stops_after_the_signal() {
            let (handler, calls) = command_handler(pending_novel(), Vec::new());
            let (stop, stopped) = watch::channel(false);
            let recovery = handler.spawn_import_recovery(stopped);
            tokio::time::sleep(Duration::from_secs(1)).await;
            assert_eq!(count(&calls, "recoverable"), 1);

            stop.send(true).unwrap();
            assert_stops(recovery).await;
            assert_eq!(count(&calls, "recoverable"), 1);
        }

        #[tokio::test(start_paused = true)]
        async fn import_recovery_with_a_signalled_receiver_starts_no_pass() {
            let (handler, calls) = command_handler(pending_novel(), Vec::new());
            let (stop, stopped) = watch::channel(false);
            stop.send(true).unwrap();
            assert_stops(handler.spawn_import_recovery(stopped)).await;
            assert_eq!(count(&calls, "recoverable"), 0);
        }

        #[tokio::test(start_paused = true)]
        async fn import_recovery_stops_when_the_sender_is_dropped() {
            let (handler, calls) = command_handler(pending_novel(), Vec::new());
            let (stop, stopped) = watch::channel(false);
            let recovery = handler.spawn_import_recovery(stopped);
            tokio::time::sleep(Duration::from_secs(1)).await;

            drop(stop);
            assert_stops(recovery).await;
            assert_eq!(count(&calls, "recoverable"), 1);
        }
    }
}
