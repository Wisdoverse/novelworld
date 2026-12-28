use anyhow::{bail, ensure, Result};
use async_trait::async_trait;
use chrono::Utc;
use std::collections::VecDeque;
use std::sync::{
    atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicUsize, Ordering},
    Arc, Mutex,
};
use std::time::Duration;
use tokio::sync::{watch, Notify};
use uuid::Uuid;

use crate::application::handlers::{
    journey_memory_id, CreatePlayerEntityCommand, NarrativeCommandHandler, NarrativeError,
};
use crate::domain::entities::game_rules::{
    basic_attribute, ActionAdjudicationContext, AdjudicationDecision, GameActionRule,
    GameAttribute, GameRuleTemplate, PlayerRuleProfile, ResolutionMode, BASIC_ACTION_DESCRIPTION,
    BASIC_GAME_RULE_PROMPT_VERSION, GAME_RULE_PROMPT_VERSION,
};
use crate::domain::entities::world_source::{
    WorldSourceCommand, WorldSourceDelta, WorldSourceOperation, WorldSourceReceipt,
};
use crate::domain::entities::{
    narrative_node::{NarrativeChoice, NarrativeNode, WorldState},
    player_entity::PlayerEntity,
    world_session::{
        WorldAction, WorldActionKind, WorldCharacterRef, WorldEntryContext, WorldTurnTransition,
    },
};
use crate::domain::ports::{
    ActionAdjudicationPort, ActionSuggestionPort, AgentMemoryPort, DiceRollerPort, LlmPort,
    NarrativeLlmTask,
};
use crate::domain::repositories::{
    BeginWorldTurn, ChapterInfo, ChapterReadRepository, CharacterBrief, CharacterContextReadModel,
    CharacterContextSnapshotRepository, ChoiceCommit, ChoiceCommitResult, MemoryProjectionStatus,
    NarrativeNodeRepository, NovelInfo, PlayerChapter, PlayerChapterOrigin,
    PlayerChapterRepository, PlayerEntryContext, ReadingProgressSnapshot, RecoverableWorldTurn,
    UserChoiceRecord, UserChoiceRepository, WorldStateRepository, WorldTurnClaim,
    WorldTurnJournalEntry, WorldTurnRepository, WorldTurnResult, WorldTurnStatus,
};
use crate::domain::services::narrative_transition::{
    CanonContext, CanonEntityRef, NarrativeTransition, TransitionEvent,
};

const ANCHOR: &str = "城门在暮色中缓缓关闭，守卫举起火把照亮石阶。";

struct ScriptedConsequence {
    replies: Mutex<VecDeque<Result<String>>>,
    prompts: Mutex<Vec<String>>,
}

#[async_trait]
impl LlmPort for ScriptedConsequence {
    async fn chat_longform(&self, _user_id: Uuid, _system: &str, _prompt: &str) -> Result<String> {
        panic!("ordinary choice must use the structured transition task");
    }

    async fn chat_json(
        &self,
        _user_id: Uuid,
        task: NarrativeLlmTask,
        prompt: &str,
    ) -> Result<String> {
        assert!(matches!(task, NarrativeLlmTask::NarrativeTransition));
        self.prompts.lock().unwrap().push(prompt.into());
        self.replies
            .lock()
            .unwrap()
            .pop_front()
            .expect("choice exceeded its scripted responses")
    }
}

struct CountingSuggester(AtomicUsize);

struct TestAdjudicator {
    calls: AtomicUsize,
    decision: Option<AdjudicationDecision>,
    block: AtomicBool,
    entered: Notify,
    release: Notify,
}

impl TestAdjudicator {
    fn new(decision: Option<AdjudicationDecision>) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            decision,
            block: AtomicBool::new(false),
            entered: Notify::new(),
            release: Notify::new(),
        }
    }
}

#[async_trait]
impl ActionAdjudicationPort for TestAdjudicator {
    async fn adjudicate(
        &self,
        context: &ActionAdjudicationContext,
    ) -> Result<Option<AdjudicationDecision>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        assert_eq!(context.location.as_deref(), Some("城门"));
        if self.block.load(Ordering::SeqCst) {
            self.entered.notify_one();
            self.release.notified().await;
        }
        Ok(self.decision)
    }
}

fn advanced_adjudication_fixture() -> Arc<ToctouFixture> {
    advanced_adjudication_fixture_with_prompt_version(BASIC_GAME_RULE_PROMPT_VERSION)
}

fn advanced_adjudication_fixture_with_prompt_version(prompt_version: &str) -> Arc<ToctouFixture> {
    let fixture = Arc::new(ToctouFixture::new(false));
    let template = game_rule_template(fixture.novel_id, 1, prompt_version, fixture.source_chapter);
    let mut state = fixture.world_state.lock().unwrap();
    let mut player = state.player_entity().unwrap().unwrap();
    player.rules = PlayerRuleProfile {
        series_binding: None,
        mode: ResolutionMode::Advanced,
        canon_model_version: Some(1),
        template_schema_version: Some(1),
        template_prompt_version: Some(template.prompt_version.clone()),
        attributes: template
            .attributes
            .iter()
            .map(|item| (item.key.clone(), item.default_score))
            .collect(),
    };
    state.state["player_entity"] = serde_json::to_value(player).unwrap();
    let mut context = fixture.entry_context(fixture.source_chapter, None);
    context
        .locations
        .push(crate::domain::entities::world_session::WorldEntityRef {
            id: "city-gate".into(),
            name: "城门".into(),
        });
    state
        .start_open_world_with_rules(&context, Some(&template))
        .unwrap();
    drop(state);
    fixture
        .acquire_next_world_turn
        .store(true, Ordering::SeqCst);
    fixture
}

fn game_rule_template(
    novel_id: Uuid,
    canon_model_version: i32,
    prompt_version: &str,
    source_chapter: i32,
) -> GameRuleTemplate {
    let is_basic = prompt_version == BASIC_GAME_RULE_PROMPT_VERSION;
    let attributes = ["vigor", "insight", "influence"]
        .into_iter()
        .map(|key| GameAttribute {
            key: key.into(),
            label: if is_basic {
                basic_attribute(key).unwrap().0.into()
            } else {
                key.into()
            },
            description: if is_basic {
                basic_attribute(key).unwrap().1.into()
            } else {
                "来自小说的能力".into()
            },
            default_score: 10,
            source_chapters: vec![source_chapter],
        })
        .collect();
    GameRuleTemplate {
        series: None,
        novel_id,
        canon_model_version,
        schema_version: 1,
        prompt_version: prompt_version.into(),
        minimum_score: 8,
        maximum_score: 15,
        point_budget: 30,
        attributes,
        action_rules: [
            WorldActionKind::Travel,
            WorldActionKind::Investigate,
            WorldActionKind::Converse,
            WorldActionKind::Ally,
            WorldActionKind::Oppose,
            WorldActionKind::AdvanceThread,
            WorldActionKind::ResolveThread,
            WorldActionKind::PursueGoal,
        ]
        .into_iter()
        .map(|kind| GameActionRule {
            kind,
            attribute_key: "vigor".into(),
            difficulty_class: 13,
            description: if is_basic {
                BASIC_ACTION_DESCRIPTION.into()
            } else {
                "行动需要符合已知世界规则".into()
            },
            source_chapters: vec![source_chapter],
        })
        .collect(),
    }
}

fn adjudication_action() -> WorldAction {
    WorldAction {
        kind: WorldActionKind::PursueGoal,
        target_id: None,
        intent: "在城门旁观察脚印".into(),
    }
}

#[tokio::test]
async fn player_profiles_create_and_reload_with_their_exact_pinned_prompt_version() {
    for prompt_version in [GAME_RULE_PROMPT_VERSION, BASIC_GAME_RULE_PROMPT_VERSION] {
        let fixture = Arc::new(ToctouFixture::new(false));
        fixture.clear_world_state();
        *fixture.player_entry_context.lock().unwrap() = Some(PlayerEntryContext {
            checkpoint_chapter: 2,
            name_available: true,
            locations: vec![CanonEntityRef {
                id: "city-gate".into(),
                name: "城门".into(),
            }],
        });
        let template = game_rule_template(fixture.novel_id, 1, prompt_version, 2);
        let profile = PlayerRuleProfile {
            series_binding: None,
            mode: ResolutionMode::Advanced,
            canon_model_version: Some(1),
            template_schema_version: Some(1),
            template_prompt_version: Some(prompt_version.into()),
            attributes: template
                .attributes
                .iter()
                .map(|attribute| (attribute.key.clone(), attribute.default_score))
                .collect(),
        };

        let player = fixture
            .handler()
            .create_player_entity(
                fixture.user_id,
                fixture.novel_id,
                CreatePlayerEntityCommand {
                    checkpoint_chapter: Some(2),
                    name: "云舟".into(),
                    background: "远行者".into(),
                    capabilities: vec!["观察".into()],
                    location_id: Some("city-gate".into()),
                    inventory: vec![],
                    rules: profile,
                },
            )
            .await
            .unwrap();
        assert_eq!(
            player.rules.template_prompt_version.as_deref(),
            Some(prompt_version)
        );

        let entry = fixture
            .handler()
            .get_player_entry(fixture.user_id, fixture.novel_id, None)
            .await
            .unwrap();
        assert_eq!(entry.game_rules.unwrap().prompt_version, prompt_version);
    }
}

#[tokio::test]
async fn player_can_enter_without_an_extracted_location_but_cannot_forge_one() {
    let fixture = Arc::new(ToctouFixture::new(false));
    fixture.clear_world_state();
    *fixture.player_entry_context.lock().unwrap() = Some(PlayerEntryContext {
        checkpoint_chapter: fixture.source_chapter,
        name_available: true,
        locations: vec![],
    });
    let command = CreatePlayerEntityCommand {
        checkpoint_chapter: Some(fixture.source_chapter),
        name: "云舟".into(),
        background: "远行者".into(),
        capabilities: vec!["观察".into()],
        location_id: None,
        inventory: vec![],
        rules: PlayerRuleProfile::narrative(),
    };
    let mut forged = command.clone();
    forged.location_id = Some("future-place".into());
    assert!(matches!(
        fixture
            .handler()
            .create_player_entity(fixture.user_id, fixture.novel_id, forged)
            .await,
        Err(NarrativeError::Validation(_))
    ));
    let created = fixture
        .handler()
        .create_player_entity(fixture.user_id, fixture.novel_id, command.clone())
        .await
        .unwrap();
    assert_eq!(created.location_id, None);
    assert_eq!(
        fixture
            .handler()
            .create_player_entity(fixture.user_id, fixture.novel_id, command)
            .await
            .unwrap(),
        created
    );
    fixture
        .world_state
        .lock()
        .unwrap()
        .start_open_world(&fixture.entry_context(fixture.source_chapter, None))
        .unwrap();
    assert_eq!(
        fixture
            .world_state
            .lock()
            .unwrap()
            .player_entity()
            .unwrap()
            .unwrap()
            .location_id,
        None
    );
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn new_series_profile_requires_membership_but_exact_retry_and_read_use_frozen_binding() {
    use crate::domain::entities::game_rules::{
        SeriesRuleBinding, SeriesRuleContext, SERIES_GAME_RULE_PROMPT_VERSION,
    };
    let fixture = Arc::new(ToctouFixture::new(false));
    fixture.clear_world_state();
    *fixture.player_entry_context.lock().unwrap() = Some(PlayerEntryContext {
        checkpoint_chapter: 2,
        name_available: true,
        locations: vec![CanonEntityRef {
            id: "city-gate".into(),
            name: "城门".into(),
        }],
    });
    let mut template = game_rule_template(Uuid::new_v4(), 7, BASIC_GAME_RULE_PROMPT_VERSION, 99);
    template.prompt_version = SERIES_GAME_RULE_PROMPT_VERSION.into();
    template.series = Some(SeriesRuleContext {
        binding: SeriesRuleBinding {
            series_id: Uuid::new_v4(),
            revision: 1,
        },
        target_novel_id: fixture.novel_id,
        name: "暮城系列".into(),
        background: "古城居民生活在城门附近。".into(),
    });
    let profile = PlayerRuleProfile {
        series_binding: template.binding().cloned(),
        mode: ResolutionMode::Advanced,
        canon_model_version: Some(7),
        template_schema_version: Some(1),
        template_prompt_version: Some(SERIES_GAME_RULE_PROMPT_VERSION.into()),
        attributes: template
            .attributes
            .iter()
            .map(|attribute| (attribute.key.clone(), attribute.default_score))
            .collect(),
    };
    *fixture.series_template.lock().unwrap() = Some(template.clone());
    let command = || CreatePlayerEntityCommand {
        checkpoint_chapter: Some(2),
        name: "云舟".into(),
        background: "远行者".into(),
        capabilities: vec!["观察".into()],
        location_id: Some("city-gate".into()),
        inventory: vec![],
        rules: profile.clone(),
    };
    fixture.series_is_current.store(false, Ordering::SeqCst);
    assert!(matches!(
        fixture
            .handler()
            .create_player_entity(fixture.user_id, fixture.novel_id, command())
            .await,
        Err(NarrativeError::Validation(_))
    ));
    assert!(fixture
        .world_state
        .lock()
        .unwrap()
        .player_entity()
        .unwrap()
        .is_none());
    fixture.series_is_current.store(true, Ordering::SeqCst);
    let created = fixture
        .handler()
        .create_player_entity(fixture.user_id, fixture.novel_id, command())
        .await
        .unwrap();
    fixture.series_is_current.store(false, Ordering::SeqCst);
    let entry = fixture
        .handler()
        .get_player_entry(fixture.user_id, fixture.novel_id, None)
        .await
        .unwrap();
    assert_eq!(entry.game_rules.unwrap(), template);
    let retry = fixture
        .handler()
        .create_player_entity(fixture.user_id, fixture.novel_id, command())
        .await
        .unwrap();
    assert_eq!(retry, created);
    let mut forged = command();
    forged.rules.series_binding.as_mut().unwrap().series_id = Uuid::new_v4();
    assert!(fixture
        .handler()
        .create_player_entity(fixture.user_id, fixture.novel_id, forged)
        .await
        .is_err());
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn narrative_invalid_progress_and_oversized_context_make_zero_semantic_calls() {
    for case in [
        "narrative",
        "invalid",
        "progress",
        "oversized",
        "ambiguous",
        "unconfigured",
    ] {
        let fixture = if case == "narrative" {
            let fixture = Arc::new(ToctouFixture::new(false));
            fixture
                .world_state
                .lock()
                .unwrap()
                .start_open_world(&fixture.entry_context(fixture.source_chapter, None))
                .unwrap();
            fixture
                .acquire_next_world_turn
                .store(true, Ordering::SeqCst);
            fixture
        } else {
            advanced_adjudication_fixture()
        };
        if case == "progress" {
            fixture.current_chapter.store(1, Ordering::SeqCst);
        }
        if case == "oversized" {
            let rules = (0..4)
                .map(
                    |index| crate::domain::entities::world_session::WorldRuleRef {
                        id: format!("rule-{index}"),
                        description: "遵".repeat(800),
                    },
                )
                .collect::<Vec<_>>();
            fixture.world_state.lock().unwrap().state["open_world"]["entry_context"]
                ["hard_rules"] = serde_json::to_value(rules).unwrap();
        }
        if case == "ambiguous" {
            fixture.world_state.lock().unwrap().state["open_world"]["entry_context"]["threads"] =
                serde_json::json!([{ "id": "city-gate", "name": "城门线索" }]);
        }
        let judge = Arc::new(TestAdjudicator::new(Some(
            AdjudicationDecision::AutomaticSuccess,
        )));
        let handler = NarrativeCommandHandler {
            action_adjudicator: (case != "unconfigured")
                .then(|| judge.clone() as Arc<dyn ActionAdjudicationPort>),
            ..fixture.handler()
        };
        let action = if case == "invalid" {
            WorldAction {
                kind: WorldActionKind::Converse,
                target_id: Some(Uuid::new_v4().to_string()),
                intent: "与未知角色交谈".into(),
            }
        } else if case == "ambiguous" {
            WorldAction {
                kind: WorldActionKind::Investigate,
                target_id: Some("city-gate".into()),
                intent: "调查城门线索".into(),
            }
        } else {
            adjudication_action()
        };
        fixture.provider_release.notify_one();
        let result = handler
            .submit_world_turn(Uuid::new_v4(), fixture.user_id, fixture.novel_id, 0, action)
            .await;
        assert_eq!(judge.calls.load(Ordering::SeqCst), 0, "{case}");
        if matches!(case, "invalid" | "progress") {
            assert!(result.is_err(), "{case}");
            assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
        } else {
            let result = result.unwrap();
            if matches!(case, "oversized" | "ambiguous") {
                assert_eq!(
                    result
                        .result
                        .resolution
                        .unwrap()
                        .adjudication
                        .unwrap()
                        .decision,
                    AdjudicationDecision::TemplateFallback
                );
            }
        }
    }
}

#[test]
fn semantic_target_respects_action_kind_with_cross_collection_ids() {
    let fixture = advanced_adjudication_fixture();
    let mut state = fixture.world_state.lock().unwrap();
    state.state["open_world"]["entry_context"]["threads"] =
        serde_json::json!([{ "id": "city-gate", "name": "城门线索" }]);
    let session = state.open_world().unwrap().unwrap();
    let player = state.player_entity().unwrap().unwrap();
    for (kind, expected) in [
        (WorldActionKind::Travel, Some("城门")),
        (WorldActionKind::AdvanceThread, Some("城门线索")),
        (WorldActionKind::ResolveThread, Some("城门线索")),
        (WorldActionKind::Investigate, None),
    ] {
        let action = WorldAction {
            kind,
            target_id: Some("city-gate".into()),
            intent: "行动".into(),
        };
        let check = crate::domain::entities::game_rules::resolve_action_check(
            session.game_rules.as_ref().unwrap(),
            &player.rules,
            kind,
            14,
        )
        .unwrap()
        .with_pending_adjudication();
        let context = crate::domain::entities::game_rules::build_action_adjudication_context(
            &player, &session, &action, &check,
        );
        assert_eq!(
            context.and_then(|context| context.target).as_deref(),
            expected
        );
    }
}

#[tokio::test]
async fn concurrent_same_key_does_not_repeat_an_inflight_semantic_call() {
    let fixture = advanced_adjudication_fixture();
    let judge = Arc::new(TestAdjudicator::new(Some(AdjudicationDecision::EasyCheck)));
    judge.block.store(true, Ordering::SeqCst);
    let handler = Arc::new(NarrativeCommandHandler {
        action_adjudicator: Some(judge.clone()),
        ..fixture.handler()
    });
    let id = Uuid::new_v4();
    let first_handler = handler.clone();
    let first_fixture = fixture.clone();
    fixture.provider_release.notify_one();
    let first = tokio::spawn(async move {
        first_handler
            .submit_world_turn(
                id,
                first_fixture.user_id,
                first_fixture.novel_id,
                0,
                adjudication_action(),
            )
            .await
    });
    tokio::time::timeout(Duration::from_secs(2), judge.entered.notified())
        .await
        .unwrap();
    assert!(matches!(
        handler
            .submit_world_turn(
                id,
                fixture.user_id,
                fixture.novel_id,
                0,
                adjudication_action()
            )
            .await,
        Err(NarrativeError::TurnInProgress { .. })
    ));
    judge.release.notify_one();
    first.await.unwrap().unwrap();
    assert_eq!(judge.calls.load(Ordering::SeqCst), 1);
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn legacy_claims_are_not_reclassified_and_pending_cannot_enter_prompt_or_transition() {
    let fixture = advanced_adjudication_fixture();
    let state = fixture.world_state.lock().unwrap().clone();
    let session = state.open_world().unwrap().unwrap();
    let player = state.player_entity().unwrap().unwrap();
    let check = crate::domain::entities::game_rules::resolve_action_check(
        session.game_rules.as_ref().unwrap(),
        &player.rules,
        WorldActionKind::PursueGoal,
        10,
    )
    .unwrap();
    let pending = check.clone().with_pending_adjudication();
    assert!(
        crate::domain::entities::world_session::build_world_turn_prompt_with_check(
            "小说",
            &player,
            &adjudication_action(),
            &session,
            &state.state,
            &[],
            Some(&pending),
        )
        .is_err()
    );
    let raw = serde_json::json!({"schema_version":1,"rendered_narrative":"玩家静静观察城门。",
        "events":[],"relationship_changes":[],"location_changes":[],"thread_changes":[]})
    .to_string();
    assert!(
        crate::domain::entities::world_session::parse_world_turn_transition_with_check(
            &raw,
            &adjudication_action(),
            &session.entry_context,
            &session,
            Some(&pending),
        )
        .is_err()
    );
    let id = Uuid::new_v4();
    fixture
        .acquire_next_world_turn
        .store(false, Ordering::SeqCst);
    *fixture.acquired_world_turn.lock().unwrap() = Some((
        WorldTurnClaim {
            expected_source_chapter: None,
            id,
            user_id: fixture.user_id,
            novel_id: fixture.novel_id,
            request_fingerprint: vec![0; 32],
            expected_turn_number: 0,
            action: adjudication_action(),
            resolution: Some(check.clone()),
        },
        1,
    ));
    fixture
        .reclaim_acquired_world_turn
        .store(true, Ordering::SeqCst);
    let judge = Arc::new(TestAdjudicator::new(Some(
        AdjudicationDecision::AutomaticSuccess,
    )));
    let handler = NarrativeCommandHandler {
        action_adjudicator: Some(judge.clone()),
        ..fixture.handler()
    };
    fixture.provider_release.notify_one();
    let result = handler
        .submit_world_turn(
            id,
            fixture.user_id,
            fixture.novel_id,
            0,
            adjudication_action(),
        )
        .await
        .unwrap();
    assert_eq!(result.result.resolution, Some(check));
    assert_eq!(judge.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn semantic_judgment_is_frozen_before_prose_and_exact_replay_never_reclassifies() {
    for prompt_version in [GAME_RULE_PROMPT_VERSION, BASIC_GAME_RULE_PROMPT_VERSION] {
        for decision in [
            Some(AdjudicationDecision::Impossible),
            Some(AdjudicationDecision::AutomaticSuccess),
            Some(AdjudicationDecision::EasyCheck),
            Some(AdjudicationDecision::HardCheck),
            None,
        ] {
            let fixture = advanced_adjudication_fixture_with_prompt_version(prompt_version);
            let judge = Arc::new(TestAdjudicator::new(decision));
            let handler = NarrativeCommandHandler {
                action_adjudicator: Some(judge.clone()),
                ..fixture.handler()
            };
            fixture.provider_release.notify_one();
            let id = Uuid::new_v4();
            let response = handler
                .submit_world_turn(
                    id,
                    fixture.user_id,
                    fixture.novel_id,
                    0,
                    adjudication_action(),
                )
                .await
                .unwrap();
            let check = response.result.resolution.as_ref().unwrap();
            assert_eq!(
                check.adjudication.as_ref().unwrap().decision,
                decision.unwrap_or(AdjudicationDecision::TemplateFallback)
            );
            assert_eq!(
                fixture
                    .acquired_world_turn
                    .lock()
                    .unwrap()
                    .as_ref()
                    .unwrap()
                    .0
                    .resolution,
                response.result.resolution
            );
            assert!(fixture.provider_prompts.lock().unwrap()[0].contains("adjudication"));
            if decision == Some(AdjudicationDecision::Impossible) {
                assert_eq!(
                    response.result.transition.events[0].summary,
                    "玩家行动不可行，主要意图未实现"
                );
                assert!(!check.succeeded);
            }
            let replay = handler
                .submit_world_turn(
                    id,
                    fixture.user_id,
                    fixture.novel_id,
                    0,
                    adjudication_action(),
                )
                .await
                .unwrap();
            assert_eq!(replay.result, response.result);
            assert_eq!(judge.calls.load(Ordering::SeqCst), 1);
            assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 1);
        }
    }
}

#[tokio::test]
async fn prose_failure_replays_frozen_judgment_and_crashed_pending_falls_back_without_reclassification(
) {
    for frozen in [true, false] {
        let fixture = advanced_adjudication_fixture();
        let judge = Arc::new(TestAdjudicator::new(Some(AdjudicationDecision::EasyCheck)));
        let handler = NarrativeCommandHandler {
            action_adjudicator: Some(judge.clone()),
            ..fixture.handler()
        };
        let id = Uuid::new_v4();
        if frozen {
            fixture
                .invalid_world_transition
                .store(true, Ordering::SeqCst);
            fixture.provider_release.notify_one();
            assert!(handler
                .submit_world_turn(
                    id,
                    fixture.user_id,
                    fixture.novel_id,
                    0,
                    adjudication_action()
                )
                .await
                .is_err());
            fixture
                .invalid_world_transition
                .store(false, Ordering::SeqCst);
        } else {
            fixture
                .acquire_next_world_turn
                .store(false, Ordering::SeqCst);
            let session = fixture
                .world_state
                .lock()
                .unwrap()
                .open_world()
                .unwrap()
                .unwrap();
            let player = fixture
                .world_state
                .lock()
                .unwrap()
                .player_entity()
                .unwrap()
                .unwrap();
            let pending = crate::domain::entities::game_rules::resolve_action_check(
                session.game_rules.as_ref().unwrap(),
                &player.rules,
                WorldActionKind::PursueGoal,
                10,
            )
            .unwrap()
            .with_pending_adjudication();
            *fixture.acquired_world_turn.lock().unwrap() = Some((
                WorldTurnClaim {
                    expected_source_chapter: None,
                    id,
                    user_id: fixture.user_id,
                    novel_id: fixture.novel_id,
                    request_fingerprint: vec![0; 32],
                    expected_turn_number: 0,
                    action: adjudication_action(),
                    resolution: Some(pending),
                },
                1,
            ));
        }
        fixture
            .reclaim_acquired_world_turn
            .store(true, Ordering::SeqCst);
        fixture.provider_release.notify_one();
        let result = handler
            .submit_world_turn(
                id,
                fixture.user_id,
                fixture.novel_id,
                0,
                adjudication_action(),
            )
            .await
            .unwrap();
        assert_eq!(
            result
                .result
                .resolution
                .unwrap()
                .adjudication
                .unwrap()
                .decision,
            if frozen {
                AdjudicationDecision::EasyCheck
            } else {
                AdjudicationDecision::TemplateFallback
            }
        );
        assert_eq!(judge.calls.load(Ordering::SeqCst), usize::from(frozen));
    }
}

#[tokio::test]
async fn unfrozen_database_outcome_stops_before_prose_and_reclaim_does_not_repeat_the_judge() {
    let fixture = advanced_adjudication_fixture();
    let judge = Arc::new(TestAdjudicator::new(Some(
        AdjudicationDecision::AutomaticSuccess,
    )));
    let handler = NarrativeCommandHandler {
        action_adjudicator: Some(judge.clone()),
        ..fixture.handler()
    };
    fixture
        .adjudication_cas_available
        .store(false, Ordering::SeqCst);
    let id = Uuid::new_v4();
    assert!(matches!(
        handler
            .submit_world_turn(
                id,
                fixture.user_id,
                fixture.novel_id,
                0,
                adjudication_action()
            )
            .await,
        Err(NarrativeError::TurnOutcomeUnknown)
    ));
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
    fixture
        .adjudication_cas_available
        .store(true, Ordering::SeqCst);
    fixture
        .reclaim_acquired_world_turn
        .store(true, Ordering::SeqCst);
    fixture.provider_release.notify_one();
    let result = handler
        .submit_world_turn(
            id,
            fixture.user_id,
            fixture.novel_id,
            0,
            adjudication_action(),
        )
        .await
        .unwrap();
    assert_eq!(
        result
            .result
            .resolution
            .unwrap()
            .adjudication
            .unwrap()
            .decision,
        AdjudicationDecision::TemplateFallback
    );
    assert_eq!(judge.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn judgment_cannot_cross_identity_or_progress_changes_before_prose_or_commit() {
    for identity_change in [false, true] {
        let fixture = advanced_adjudication_fixture();
        let judge = Arc::new(TestAdjudicator::new(Some(
            AdjudicationDecision::AutomaticSuccess,
        )));
        judge.block.store(true, Ordering::SeqCst);
        let handler = NarrativeCommandHandler {
            action_adjudicator: Some(judge.clone()),
            ..fixture.handler()
        };
        let worker_fixture = fixture.clone();
        let request = tokio::spawn(async move {
            handler
                .submit_world_turn(
                    Uuid::new_v4(),
                    worker_fixture.user_id,
                    worker_fixture.novel_id,
                    0,
                    adjudication_action(),
                )
                .await
        });
        tokio::time::timeout(Duration::from_secs(2), judge.entered.notified())
            .await
            .unwrap();
        if identity_change {
            fixture.self_identity.store(false, Ordering::SeqCst);
        } else {
            fixture.current_chapter.store(1, Ordering::SeqCst);
        }
        judge.release.notify_one();
        assert!(request.await.unwrap().is_err());
        assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
        assert_eq!(fixture.complete_turn_calls.load(Ordering::SeqCst), 0);
    }
}

#[async_trait]
impl ActionSuggestionPort for CountingSuggester {
    async fn suggest(
        &self,
        _intent: &str,
        _available: &[WorldActionKind],
    ) -> Result<Option<WorldActionKind>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(Some(WorldActionKind::Travel))
    }
}

#[tokio::test]
async fn action_suggestion_refuses_character_identity_before_model_work() {
    let fixture = Arc::new(ToctouFixture::new(false));
    fixture.self_identity.store(false, Ordering::SeqCst);
    let suggester = CountingSuggester(AtomicUsize::new(0));

    assert!(matches!(
        fixture
            .handler()
            .suggest_world_action(fixture.user_id, fixture.novel_id, "前往城门", &suggester,)
            .await,
        Err(NarrativeError::Conflict(_))
    ));
    assert_eq!(suggester.0.load(Ordering::SeqCst), 0);
}

enum BranchReply {
    Response(String),
    Error,
}

struct ToctouFixture {
    user_id: Uuid,
    other_user_id: Uuid,
    novel_id: Uuid,
    source_chapter: i32,
    available_chapters: Mutex<Vec<i32>>,
    current_chapter: AtomicI32,
    self_identity: AtomicBool,
    progress_snapshot_calls: AtomicUsize,
    saved_progress_snapshot_calls: AtomicUsize,
    saved_progress_missing: AtomicBool,
    block_saved_progress_on_call: AtomicUsize,
    block_progress_snapshot_on_call: AtomicUsize,
    progress_snapshot_entered: Notify,
    progress_snapshot_release: Notify,
    block_next_character_list: AtomicBool,
    character_list_entered: Notify,
    character_list_release: Notify,
    characters: Mutex<Vec<CharacterBrief>>,
    source_operations: Mutex<Vec<WorldSourceOperation>>,
    rewind_after_source_read: AtomicBool,
    rewind_after_source_commit: AtomicBool,
    world_state: Mutex<WorldState>,
    other_world_state: Mutex<WorldState>,
    world_state_read_sequence: Mutex<VecDeque<Option<WorldState>>>,
    nodes: Mutex<Vec<NarrativeNode>>,
    choice: Mutex<Option<UserChoiceRecord>>,
    choice_writes: AtomicUsize,
    player_chapter: Mutex<Option<PlayerChapter>>,
    block_next_player_chapter_read: AtomicBool,
    player_chapter_read_entered: Notify,
    player_chapter_read_release: Notify,
    provider_calls: AtomicUsize,
    invalid_world_transition: AtomicBool,
    branch_replies: Mutex<VecDeque<BranchReply>>,
    provider_prompts: Mutex<Vec<String>>,
    provider_entered: Notify,
    provider_release: Notify,
    block_next_journal: AtomicBool,
    journal_calls: AtomicUsize,
    journal_entered: Notify,
    journal_release: Notify,
    journal: Mutex<Vec<WorldTurnJournalEntry>>,
    recoverable_turn: Mutex<Option<RecoverableWorldTurn>>,
    block_next_node_read: AtomicBool,
    node_read_entered: Notify,
    node_read_release: Notify,
    player_entry_context: Mutex<Option<PlayerEntryContext>>,
    series_template: Mutex<Option<GameRuleTemplate>>,
    series_is_current: AtomicBool,
    block_next_player_entry_context: AtomicBool,
    player_entry_context_entered: Notify,
    player_entry_context_release: Notify,
    completed_world_turn: Mutex<Option<WorldTurnResult>>,
    memory_projection_status: Mutex<MemoryProjectionStatus>,
    acquire_next_world_turn: AtomicBool,
    acquired_world_turn: Mutex<Option<(WorldTurnClaim, i64)>>,
    reclaim_acquired_world_turn: AtomicBool,
    adjudication_cas_available: AtomicBool,
    world_turn_in_progress: AtomicBool,
    world_turn_stale: AtomicBool,
    begin_turn_timeline_conflict: AtomicBool,
    complete_turn_timeline_conflict: AtomicBool,
    failed_turns: Mutex<Vec<(Uuid, i64, String)>>,
    last_expected_turn_number: AtomicI64,
    block_next_complete_turn: AtomicBool,
    complete_turn_entered: Notify,
    complete_turn_release: Notify,
    begin_turn_calls: AtomicUsize,
    complete_turn_calls: AtomicUsize,
    finish_projection_calls: AtomicUsize,
    rotate_projection_calls: AtomicUsize,
    agent_memory_available: AtomicBool,
    lose_agent_memory_ack: AtomicBool,
    agent_memory_calls: AtomicUsize,
    saved_memory_ids: Mutex<Vec<Uuid>>,
    block_next_agent_memory: AtomicBool,
    agent_memory_entered: Notify,
    agent_memory_release: Notify,
}

impl ToctouFixture {
    fn new(with_node: bool) -> Self {
        Self::at_chapter(with_node, 2)
    }

    fn at_chapter(with_node: bool, source_chapter: i32) -> Self {
        let user_id = Uuid::new_v4();
        let other_user_id = Uuid::new_v4();
        let novel_id = Uuid::new_v4();
        let player = PlayerEntity::new(
            user_id,
            novel_id,
            source_chapter,
            "云舟".into(),
            "远行者".into(),
            vec!["观察".into()],
            Some("city-gate".into()),
            vec![],
        )
        .unwrap();
        let mut world_state = WorldState::new(user_id, novel_id);
        world_state.state["player_entity"] = serde_json::to_value(player).unwrap();
        let other_player = PlayerEntity::new(
            other_user_id,
            novel_id,
            source_chapter,
            "霜璃".into(),
            "只向自己公开身份的旧廷密探".into(),
            vec!["解读暗号".into()],
            Some("city-gate".into()),
            vec![],
        )
        .unwrap();
        let mut other_world_state = WorldState::new(other_user_id, novel_id);
        other_world_state.state["player_entity"] = serde_json::to_value(other_player).unwrap();
        let node = with_node.then(|| {
            NarrativeNode::new(
                novel_id,
                source_chapter,
                "城门关闭前必须作出决定。".into(),
                vec![
                    NarrativeChoice {
                        index: 0,
                        text: "留在城内追查线索".into(),
                        hint: "风险更高，但接近真相".into(),
                        generated_consequence: None,
                    },
                    NarrativeChoice {
                        index: 1,
                        text: "趁夜离开城门".into(),
                        hint: "暂时避开守卫".into(),
                        generated_consequence: None,
                    },
                ],
            )
            .with_anchor_quote(ANCHOR.into())
            .for_user(user_id)
        });
        Self {
            user_id,
            other_user_id,
            novel_id,
            source_chapter,
            available_chapters: Mutex::new(vec![source_chapter]),
            current_chapter: AtomicI32::new(source_chapter),
            self_identity: AtomicBool::new(true),
            progress_snapshot_calls: AtomicUsize::new(0),
            saved_progress_snapshot_calls: AtomicUsize::new(0),
            saved_progress_missing: AtomicBool::new(false),
            block_saved_progress_on_call: AtomicUsize::new(0),
            block_progress_snapshot_on_call: AtomicUsize::new(0),
            progress_snapshot_entered: Notify::new(),
            progress_snapshot_release: Notify::new(),
            block_next_character_list: AtomicBool::new(false),
            character_list_entered: Notify::new(),
            character_list_release: Notify::new(),
            characters: Mutex::new(vec![]),
            source_operations: Mutex::new(vec![]),
            rewind_after_source_read: AtomicBool::new(false),
            rewind_after_source_commit: AtomicBool::new(false),
            world_state: Mutex::new(world_state),
            other_world_state: Mutex::new(other_world_state),
            world_state_read_sequence: Mutex::new(VecDeque::new()),
            nodes: Mutex::new(node.into_iter().collect()),
            choice: Mutex::new(None),
            choice_writes: AtomicUsize::new(0),
            player_chapter: Mutex::new(None),
            block_next_player_chapter_read: AtomicBool::new(false),
            player_chapter_read_entered: Notify::new(),
            player_chapter_read_release: Notify::new(),
            provider_calls: AtomicUsize::new(0),
            invalid_world_transition: AtomicBool::new(false),
            branch_replies: Mutex::new(VecDeque::new()),
            provider_prompts: Mutex::new(vec![]),
            provider_entered: Notify::new(),
            provider_release: Notify::new(),
            block_next_journal: AtomicBool::new(false),
            journal_calls: AtomicUsize::new(0),
            journal_entered: Notify::new(),
            journal_release: Notify::new(),
            journal: Mutex::new(vec![]),
            recoverable_turn: Mutex::new(None),
            block_next_node_read: AtomicBool::new(false),
            node_read_entered: Notify::new(),
            node_read_release: Notify::new(),
            player_entry_context: Mutex::new(None),
            series_template: Mutex::new(None),
            series_is_current: AtomicBool::new(true),
            block_next_player_entry_context: AtomicBool::new(false),
            player_entry_context_entered: Notify::new(),
            player_entry_context_release: Notify::new(),
            completed_world_turn: Mutex::new(None),
            memory_projection_status: Mutex::new(MemoryProjectionStatus::Pending),
            acquire_next_world_turn: AtomicBool::new(false),
            acquired_world_turn: Mutex::new(None),
            reclaim_acquired_world_turn: AtomicBool::new(false),
            adjudication_cas_available: AtomicBool::new(true),
            world_turn_in_progress: AtomicBool::new(false),
            world_turn_stale: AtomicBool::new(false),
            begin_turn_timeline_conflict: AtomicBool::new(false),
            complete_turn_timeline_conflict: AtomicBool::new(false),
            failed_turns: Mutex::new(vec![]),
            last_expected_turn_number: AtomicI64::new(-1),
            block_next_complete_turn: AtomicBool::new(false),
            complete_turn_entered: Notify::new(),
            complete_turn_release: Notify::new(),
            begin_turn_calls: AtomicUsize::new(0),
            complete_turn_calls: AtomicUsize::new(0),
            finish_projection_calls: AtomicUsize::new(0),
            rotate_projection_calls: AtomicUsize::new(0),
            agent_memory_available: AtomicBool::new(true),
            lose_agent_memory_ack: AtomicBool::new(false),
            agent_memory_calls: AtomicUsize::new(0),
            saved_memory_ids: Mutex::new(vec![]),
            block_next_agent_memory: AtomicBool::new(false),
            agent_memory_entered: Notify::new(),
            agent_memory_release: Notify::new(),
        }
    }

    fn handler(self: &Arc<Self>) -> NarrativeCommandHandler {
        NarrativeCommandHandler {
            node_repo: self.clone(),
            choice_repo: self.clone(),
            world_state_repo: self.clone(),
            character_context_repo: self.clone(),
            player_chapter_repo: self.clone(),
            chapter_repo: self.clone(),
            world_turn_repo: self.clone(),
            llm: self.clone(),
            agent_memory: self.clone(),
            dice_roller: self.clone(),
            action_adjudicator: None,
        }
    }

    fn chapter() -> ChapterInfo {
        ChapterInfo {
            content: format!("夜色笼罩古城。{ANCHOR}城外传来急促的马蹄声。"),
            is_key_node: true,
            key_node_description: Some("城门关闭前的抉择".into()),
        }
    }

    async fn wait_for_provider(&self) {
        tokio::time::timeout(Duration::from_secs(2), self.provider_entered.notified())
            .await
            .expect("provider was not called");
    }

    async fn release_provider(&self) {
        self.wait_for_provider().await;
        self.provider_release.notify_one();
    }

    async fn wait_for_character_list(&self) {
        tokio::time::timeout(
            Duration::from_secs(2),
            self.character_list_entered.notified(),
        )
        .await
        .expect("character list was not requested");
    }

    async fn wait_for_complete_turn(&self) {
        tokio::time::timeout(
            Duration::from_secs(2),
            self.complete_turn_entered.notified(),
        )
        .await
        .expect("world turn was not committed");
    }

    async fn wait_for_journal(&self) {
        tokio::time::timeout(Duration::from_secs(2), self.journal_entered.notified())
            .await
            .expect("journal was not called");
    }

    async fn wait_for_node_read(&self) {
        tokio::time::timeout(Duration::from_secs(2), self.node_read_entered.notified())
            .await
            .expect("node repository was not called");
    }

    async fn wait_for_player_entry_context(&self) {
        tokio::time::timeout(
            Duration::from_secs(2),
            self.player_entry_context_entered.notified(),
        )
        .await
        .expect("player-entry context was not requested");
    }

    async fn wait_for_agent_memory(&self) {
        tokio::time::timeout(Duration::from_secs(2), self.agent_memory_entered.notified())
            .await
            .expect("agent memory was not called");
    }

    async fn block_node_read_if_requested(&self) {
        if self.block_next_node_read.swap(false, Ordering::SeqCst) {
            self.node_read_entered.notify_one();
            self.node_read_release.notified().await;
        }
    }

    fn clear_world_state(&self) {
        *self.world_state.lock().unwrap() = WorldState::new(self.user_id, self.novel_id);
    }

    fn entry_context(
        &self,
        unlocked_through_chapter: i32,
        character_id: Option<Uuid>,
    ) -> WorldEntryContext {
        WorldEntryContext {
            series_setting: None,
            model_version: 1,
            checkpoint_chapter: self.source_chapter,
            unlocked_through_chapter,
            characters: character_id
                .map(|id| {
                    vec![WorldCharacterRef {
                        id,
                        name: "守门人".into(),
                    }]
                })
                .unwrap_or_default(),
            locations: vec![],
            factions: vec![],
            hard_rules: vec![],
            dead_character_ids: vec![],
            threads: vec![],
            scheduled_events: vec![],
            character_goals: vec![],
        }
    }

    fn with_started_world() -> Self {
        let fixture = Self::new(false);
        fixture
            .world_state
            .lock()
            .unwrap()
            .start_open_world(&fixture.entry_context(fixture.source_chapter, None))
            .unwrap();
        fixture
    }

    fn prepare_pending_witnessed_turn(&self) -> (Uuid, WorldAction) {
        let character_id = Uuid::new_v4();
        *self.characters.lock().unwrap() = vec![CharacterBrief {
            id: character_id,
            role: "protagonist".into(),
            first_appearance_chapter: Some(1),
        }];
        let entry_context = self.entry_context(self.source_chapter, Some(character_id));
        let turn_id = Uuid::new_v4();
        let action = WorldAction {
            kind: WorldActionKind::Converse,
            target_id: Some(character_id.to_string()),
            intent: "向守门人确认城门发生了什么".into(),
        };
        let transition = WorldTurnTransition {
            schema_version: 1,
            prompt_version: "world-turn-v2".into(),
            canon_model_version: 1,
            canonical_checkpoint_chapter: self.source_chapter,
            rendered_narrative: "守门人确认城门已经关闭。".into(),
            events: vec![TransitionEvent {
                summary: "守门人确认城门已经关闭".into(),
                actor_character_ids: vec![character_id],
                location_id: None,
            }],
            relationship_changes: vec![],
            location_changes: vec![],
            thread_changes: vec![],
            player_location_id: None,
            inventory_additions: vec![],
            inventory_removals: vec![],
            knowledge_discoveries: vec![],
            faction_changes: vec![],
            attribute_changes: vec![],
            canonical_event_change: None,
        };
        let mut committed_state = self.world_state.lock().unwrap().clone();
        committed_state.start_open_world(&entry_context).unwrap();
        committed_state
            .apply_world_turn(turn_id, &action, &transition, &entry_context)
            .unwrap();
        *self.world_state.lock().unwrap() = committed_state.clone();
        *self.completed_world_turn.lock().unwrap() = Some(WorldTurnResult {
            turn_id,
            action: action.clone(),
            resolution: None,
            transition,
            world_state: committed_state,
        });
        (turn_id, action)
    }

    fn journal_entry(turn_number: i64) -> WorldTurnJournalEntry {
        let now = Utc::now();
        WorldTurnJournalEntry {
            expected_source_chapter: None,
            turn_id: Uuid::new_v4(),
            turn_number,
            memory_projection_status: MemoryProjectionStatus::Saved,
            action: WorldAction {
                kind: WorldActionKind::PursueGoal,
                target_id: None,
                intent: format!("执行第 {turn_number} 回合"),
            },
            resolution: None,
            transition: WorldTurnTransition {
                schema_version: 1,
                prompt_version: "world-turn-v2".into(),
                canon_model_version: 1,
                canonical_checkpoint_chapter: 2,
                rendered_narrative: format!("第 {turn_number} 回合已经提交。"),
                events: vec![],
                relationship_changes: vec![],
                location_changes: vec![],
                thread_changes: vec![],
                player_location_id: None,
                inventory_additions: vec![],
                inventory_removals: vec![],
                knowledge_discoveries: vec![],
                faction_changes: vec![],
                attribute_changes: vec![],
                canonical_event_change: None,
            },
            created_at: now,
            completed_at: now,
        }
    }

    fn with_turn_number(mut state: WorldState, turn_number: i64) -> WorldState {
        let mut session = state.open_world().unwrap().unwrap();
        session.turn_number = turn_number;
        session.world_time = turn_number;
        state.state["open_world"] = serde_json::to_value(session).unwrap();
        state
    }
}

#[async_trait]
impl NarrativeNodeRepository for ToctouFixture {
    async fn save(&self, node: &NarrativeNode) -> Result<()> {
        let mut stored = self.nodes.lock().unwrap();
        if !stored.iter().any(|existing| {
            existing.user_id == node.user_id
                && existing.novel_id == node.novel_id
                && existing.chapter_number == node.chapter_number
        }) {
            stored.push(node.clone());
        }
        Ok(())
    }

    async fn find_by_chapter(
        &self,
        novel_id: Uuid,
        chapter_number: i32,
        user_id: Option<Uuid>,
    ) -> Result<Option<NarrativeNode>> {
        self.block_node_read_if_requested().await;
        Ok(self
            .nodes
            .lock()
            .unwrap()
            .iter()
            .find(|node| {
                node.novel_id == novel_id
                    && node.chapter_number == chapter_number
                    && node.user_id == user_id
            })
            .cloned())
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<NarrativeNode>> {
        self.block_node_read_if_requested().await;
        Ok(self
            .nodes
            .lock()
            .unwrap()
            .iter()
            .find(|node| node.id == id)
            .cloned())
    }
}

#[async_trait]
impl UserChoiceRepository for ToctouFixture {
    async fn commit_choice(&self, draft: &ChoiceCommit) -> Result<ChoiceCommitResult> {
        let mut choice = self.choice.lock().unwrap();
        if let Some(existing) = choice.as_ref() {
            return Ok(ChoiceCommitResult {
                choice: existing.clone(),
                world_state: self.world_state.lock().unwrap().clone(),
                player_chapter_content: self
                    .player_chapter
                    .lock()
                    .unwrap()
                    .as_ref()
                    .expect("choice replay has a player chapter")
                    .content
                    .clone(),
            });
        }

        let mut world_state = self.world_state.lock().unwrap();
        ensure!(
            world_state.fingerprint() == draft.expected_world_state_fingerprint,
            "stale world state"
        );
        ensure!(
            world_state.apply_choice_transition(
                draft.node_id,
                draft.chapter_number,
                draft.choice_index,
                &draft.choice_text,
                &draft.transition,
            )?,
            "choice was already committed"
        );
        let record = UserChoiceRecord {
            id: Uuid::new_v4(),
            user_id: draft.user_id,
            novel_id: draft.novel_id,
            node_id: draft.node_id,
            chapter_number: draft.chapter_number,
            choice_index: draft.choice_index,
            choice_text: draft.choice_text.clone(),
            consequence: draft.transition.rendered_narrative.clone(),
            transition: draft.transition.clone(),
            created_at: Utc::now(),
        };
        let player_chapter = PlayerChapter {
            user_id: draft.user_id,
            novel_id: draft.novel_id,
            chapter_number: draft.chapter_number,
            content: draft.rewritten_chapter_content.clone(),
            origin: PlayerChapterOrigin::Choice,
            created_at: record.created_at,
        };
        *self.player_chapter.lock().unwrap() = Some(player_chapter.clone());
        *choice = Some(record.clone());
        self.choice_writes.fetch_add(1, Ordering::SeqCst);
        Ok(ChoiceCommitResult {
            choice: record,
            world_state: world_state.clone(),
            player_chapter_content: player_chapter.content,
        })
    }

    async fn find_user_choice(
        &self,
        user_id: Uuid,
        node_id: Uuid,
    ) -> Result<Option<UserChoiceRecord>> {
        Ok(self
            .choice
            .lock()
            .unwrap()
            .clone()
            .filter(|choice| choice.user_id == user_id && choice.node_id == node_id))
    }

    async fn find_by_novel(&self, user_id: Uuid, novel_id: Uuid) -> Result<Vec<UserChoiceRecord>> {
        Ok(self
            .choice
            .lock()
            .unwrap()
            .clone()
            .filter(|choice| choice.user_id == user_id && choice.novel_id == novel_id)
            .into_iter()
            .collect())
    }
}

#[async_trait]
impl WorldStateRepository for ToctouFixture {
    async fn find_source_operation(&self, id: Uuid) -> Result<Option<WorldSourceOperation>> {
        Ok(self
            .source_operations
            .lock()
            .unwrap()
            .iter()
            .find(|op| op.operation_id == id)
            .cloned())
    }
    async fn extend_world_source(
        &self,
        id: Uuid,
        user: Uuid,
        novel: Uuid,
        command: &WorldSourceCommand,
        delta: &WorldSourceDelta,
    ) -> Result<WorldSourceOperation> {
        ensure!(user == self.user_id && novel == self.novel_id);
        let mut state = self.world_state.lock().unwrap();
        state.extend_world_source(command, delta)?;
        let op = WorldSourceOperation {
            operation_id: id,
            user_id: user,
            novel_id: novel,
            command: command.clone(),
            source_context: state.open_world()?.unwrap().context().clone(),
        };
        self.source_operations.lock().unwrap().push(op.clone());
        if self
            .rewind_after_source_commit
            .swap(false, Ordering::SeqCst)
        {
            self.current_chapter
                .store(self.source_chapter, Ordering::SeqCst);
        }
        Ok(op)
    }
    async fn confirm_source_operation(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
        operation_id: Uuid,
    ) -> Result<Option<WorldSourceReceipt>> {
        Ok(self
            .find_source_operation(operation_id)
            .await?
            .filter(|op| op.user_id == user_id && op.novel_id == novel_id)
            .map(|op| WorldSourceReceipt {
                operation_id,
                expected_turn_number: op.command.expected_turn_number,
                previous_source_chapter: op.command.expected_source_chapter,
                source_chapter: op.command.target_chapter,
            }))
    }

    async fn get(&self, user_id: Uuid, novel_id: Uuid) -> Result<Option<WorldState>> {
        ensure!(novel_id == self.novel_id);
        if user_id == self.user_id {
            if let Some(state) = self.world_state_read_sequence.lock().unwrap().pop_front() {
                return Ok(state);
            }
            Ok(Some(self.world_state.lock().unwrap().clone()))
        } else if user_id == self.other_user_id {
            Ok(Some(self.other_world_state.lock().unwrap().clone()))
        } else {
            bail!("unknown test user")
        }
    }

    async fn get_or_create(&self, user_id: Uuid, novel_id: Uuid) -> Result<WorldState> {
        Ok(self
            .get(user_id, novel_id)
            .await?
            .unwrap_or_else(|| WorldState::new(user_id, novel_id)))
    }

    async fn create_player_entity(&self, player: &PlayerEntity) -> Result<PlayerEntity> {
        ensure!(player.user_id == self.user_id && player.novel_id == self.novel_id);
        self.world_state.lock().unwrap().state["player_entity"] = serde_json::to_value(player)?;
        Ok(player.clone())
    }

    async fn start_open_world(
        &self,
        _user_id: Uuid,
        _novel_id: Uuid,
        _context: &WorldEntryContext,
        _game_rules: Option<&crate::domain::entities::game_rules::GameRuleTemplate>,
    ) -> Result<WorldState> {
        bail!("unused")
    }

    async fn update(&self, _state: &WorldState) -> Result<()> {
        bail!("unused")
    }
}

#[async_trait]
impl CharacterContextSnapshotRepository for ToctouFixture {
    async fn read_character_context_snapshot(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
        journal_limit: usize,
    ) -> Result<CharacterContextReadModel> {
        ensure!(novel_id == self.novel_id);
        ensure!((1..=100).contains(&journal_limit));
        let world_state = if user_id == self.user_id {
            self.world_state.lock().unwrap().clone()
        } else if user_id == self.other_user_id {
            self.other_world_state.lock().unwrap().clone()
        } else {
            bail!("unknown test user")
        };
        let choices = self
            .choice
            .lock()
            .unwrap()
            .clone()
            .filter(|choice| choice.user_id == user_id && choice.novel_id == novel_id)
            .into_iter()
            .collect();
        let journal = self
            .journal
            .lock()
            .unwrap()
            .iter()
            .filter(|entry| entry.turn_number > 0)
            .rev()
            .take(journal_limit)
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        Ok(CharacterContextReadModel {
            world_state,
            choices,
            journal,
        })
    }
}

#[async_trait]
impl PlayerChapterRepository for ToctouFixture {
    async fn find(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
        chapter_number: i32,
    ) -> Result<Option<PlayerChapter>> {
        if self
            .block_next_player_chapter_read
            .swap(false, Ordering::SeqCst)
        {
            self.player_chapter_read_entered.notify_one();
            self.player_chapter_read_release.notified().await;
        }
        Ok(self
            .player_chapter
            .lock()
            .unwrap()
            .clone()
            .filter(|chapter| {
                chapter.user_id == user_id
                    && chapter.novel_id == novel_id
                    && chapter.chapter_number == chapter_number
            }))
    }

    async fn save_if_absent(&self, chapter: &PlayerChapter) -> Result<PlayerChapter> {
        let mut stored = self.player_chapter.lock().unwrap();
        Ok(stored.get_or_insert_with(|| chapter.clone()).clone())
    }

    async fn find_latest_before(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
        chapter_number: i32,
    ) -> Result<Option<PlayerChapter>> {
        Ok(self
            .player_chapter
            .lock()
            .unwrap()
            .clone()
            .filter(|chapter| {
                chapter.user_id == user_id
                    && chapter.novel_id == novel_id
                    && chapter.chapter_number < chapter_number
            }))
    }
}

#[async_trait]
impl ChapterReadRepository for ToctouFixture {
    async fn get_world_source_delta(
        &self,
        novel: Uuid,
        checkpoint: i32,
        user: Uuid,
        version: i32,
        from: i32,
        target: i32,
    ) -> Result<Option<WorldSourceDelta>> {
        ensure!(
            novel == self.novel_id && user == self.user_id && checkpoint == self.source_chapter
        );
        if self.rewind_after_source_read.swap(false, Ordering::SeqCst) {
            self.current_chapter
                .store(self.source_chapter, Ordering::SeqCst);
        }
        Ok(Some(WorldSourceDelta {
            model_version: version,
            checkpoint_chapter: checkpoint,
            from_source_chapter: from,
            target_chapter: target,
            characters: vec![],
            locations: vec![],
            factions: vec![],
            hard_rules: vec![],
            threads: vec![],
            scheduled_events: vec![],
            character_goals: vec![],
        }))
    }
    async fn get_chapter(
        &self,
        novel_id: Uuid,
        chapter_number: i32,
        user_id: Uuid,
    ) -> Result<Option<ChapterInfo>> {
        Ok((novel_id == self.novel_id
            && matches!(user_id, id if id == self.user_id || id == self.other_user_id)
            && self
                .available_chapters
                .lock()
                .unwrap()
                .contains(&chapter_number))
        .then(Self::chapter))
    }

    async fn get_novel_info(&self, novel_id: Uuid, user_id: Uuid) -> Result<Option<NovelInfo>> {
        Ok((novel_id == self.novel_id
            && matches!(user_id, id if id == self.user_id || id == self.other_user_id))
        .then(|| NovelInfo {
            id: novel_id,
            title: "暮城".into(),
            deviation_mode: if user_id == self.user_id {
                "canon".into()
            } else {
                "creative".into()
            },
            world_summary: None,
        }))
    }

    async fn get_canon_context(
        &self,
        novel_id: Uuid,
        checkpoint_chapter: i32,
        user_id: Uuid,
    ) -> Result<Option<CanonContext>> {
        Ok((novel_id == self.novel_id
            && matches!(user_id, id if id == self.user_id || id == self.other_user_id)
            && checkpoint_chapter == self.source_chapter)
            .then(|| CanonContext {
                model_version: 1,
                checkpoint_chapter: self.source_chapter,
                characters: vec![],
                locations: vec![],
                hard_rules: vec![],
                dead_character_ids: vec![],
                threads: vec![],
            }))
    }

    async fn get_current_chapter(&self, _novel_id: Uuid, _user_id: Uuid) -> Result<i32> {
        Ok(self.current_chapter.load(Ordering::SeqCst))
    }

    async fn get_reading_progress(
        &self,
        _novel_id: Uuid,
        _user_id: Uuid,
    ) -> Result<ReadingProgressSnapshot> {
        let call = self.progress_snapshot_calls.fetch_add(1, Ordering::SeqCst) + 1;
        if self.block_progress_snapshot_on_call.load(Ordering::SeqCst) == call {
            self.progress_snapshot_entered.notify_one();
            self.progress_snapshot_release.notified().await;
        }
        Ok(ReadingProgressSnapshot {
            current_chapter: self.current_chapter.load(Ordering::SeqCst),
            reader_identity_is_self: self.self_identity.load(Ordering::SeqCst),
        })
    }

    async fn get_saved_reading_progress(
        &self,
        _novel_id: Uuid,
        _user_id: Uuid,
    ) -> Result<Option<ReadingProgressSnapshot>> {
        let call = self
            .saved_progress_snapshot_calls
            .fetch_add(1, Ordering::SeqCst)
            + 1;
        if self.block_saved_progress_on_call.load(Ordering::SeqCst) == call {
            self.progress_snapshot_entered.notify_one();
            self.progress_snapshot_release.notified().await;
        }
        Ok(
            (!self.saved_progress_missing.load(Ordering::SeqCst)).then(|| {
                ReadingProgressSnapshot {
                    current_chapter: self.current_chapter.load(Ordering::SeqCst),
                    reader_identity_is_self: self.self_identity.load(Ordering::SeqCst),
                }
            }),
        )
    }

    async fn list_characters(
        &self,
        _novel_id: Uuid,
        _user_id: Uuid,
    ) -> Result<Vec<CharacterBrief>> {
        if self.block_next_character_list.swap(false, Ordering::SeqCst) {
            self.character_list_entered.notify_one();
            self.character_list_release.notified().await;
        }
        Ok(self.characters.lock().unwrap().clone())
    }

    async fn get_player_entry_context(
        &self,
        _novel_id: Uuid,
        _user_id: Uuid,
        _checkpoint_chapter: Option<i32>,
        _proposed_name: Option<&str>,
    ) -> Result<Option<PlayerEntryContext>> {
        if self
            .block_next_player_entry_context
            .swap(false, Ordering::SeqCst)
        {
            self.player_entry_context_entered.notify_one();
            self.player_entry_context_release.notified().await;
        }
        Ok(self.player_entry_context.lock().unwrap().clone())
    }

    async fn reader_identity_is_self(&self, _novel_id: Uuid, _user_id: Uuid) -> Result<bool> {
        Ok(self.self_identity.load(Ordering::SeqCst))
    }

    async fn get_world_entry_context(
        &self,
        _novel_id: Uuid,
        _checkpoint_chapter: i32,
        _user_id: Uuid,
    ) -> Result<Option<WorldEntryContext>> {
        Ok(None)
    }

    async fn request_game_rule_template(
        &self,
        _novel_id: Uuid,
        _user_id: Uuid,
        _prompt_version: &str,
    ) -> std::result::Result<
        crate::domain::entities::game_rules::GameRuleTemplate,
        crate::domain::repositories::GameRuleTemplateRequestError,
    > {
        Err(
            crate::domain::repositories::GameRuleTemplateRequestError::Unavailable(
                anyhow::anyhow!("game rules are not configured in this test"),
            ),
        )
    }

    async fn get_game_rule_template(
        &self,
        novel_id: Uuid,
        canon_model_version: i32,
        _user_id: Uuid,
        prompt_version: &str,
        series_binding: Option<&crate::domain::entities::game_rules::SeriesRuleBinding>,
        require_current_series: bool,
    ) -> Result<Option<crate::domain::entities::game_rules::GameRuleTemplate>> {
        if let Some(binding) = series_binding {
            if require_current_series && !self.series_is_current.load(Ordering::SeqCst) {
                return Ok(None);
            }
            return Ok(self
                .series_template
                .lock()
                .unwrap()
                .clone()
                .filter(|template| {
                    template.binding() == Some(binding)
                        && template.applies_to_novel(novel_id)
                        && template.canon_model_version == canon_model_version
                        && template.prompt_version == prompt_version
                }));
        }
        if prompt_version != GAME_RULE_PROMPT_VERSION
            && prompt_version != BASIC_GAME_RULE_PROMPT_VERSION
        {
            return Ok(None);
        }
        Ok(Some(game_rule_template(
            novel_id,
            canon_model_version,
            prompt_version,
            2,
        )))
    }
}

impl DiceRollerPort for ToctouFixture {
    fn roll_d20(
        &self,
        _user_id: Uuid,
        _novel_id: Uuid,
        _expected_turn_number: i64,
        _request_fingerprint: &[u8; 32],
    ) -> u8 {
        10
    }
}

#[async_trait]
impl LlmPort for ToctouFixture {
    async fn chat_longform(&self, _user_id: Uuid, _system: &str, prompt: &str) -> Result<String> {
        self.provider_calls.fetch_add(1, Ordering::SeqCst);
        self.provider_prompts.lock().unwrap().push(prompt.into());
        self.provider_entered.notify_one();
        self.provider_release.notified().await;
        Ok("生成的玩家时间线续章在城门外展开，远处的火光映亮了归途。".into())
    }

    async fn chat_json(
        &self,
        _user_id: Uuid,
        task: NarrativeLlmTask,
        prompt: &str,
    ) -> Result<String> {
        self.provider_calls.fetch_add(1, Ordering::SeqCst);
        self.provider_prompts.lock().unwrap().push(prompt.into());
        self.provider_entered.notify_one();
        self.provider_release.notified().await;
        Ok(match task {
            NarrativeLlmTask::BranchGeneration => {
                if let Some(reply) = self.branch_replies.lock().unwrap().pop_front() {
                    match reply {
                        BranchReply::Response(response) => return Ok(response),
                        BranchReply::Error => bail!("synthetic provider error"),
                    }
                }
                let private_variant = prompt.contains("霜璃")
                    && prompt.contains("只向自己公开身份的旧廷密探")
                    && prompt.contains("creative");
                serde_json::json!({
                    "anchor_quote": ANCHOR,
                    "description": if private_variant {
                        "密探在城门关闭前辨认出了暗号。"
                    } else {
                        "远行者在城门关闭前必须决定去留。"
                    },
                    "choices": if private_variant {
                        serde_json::json!([
                            {"text": "按暗号潜入内城", "hint": "启用密探身份"},
                            {"text": "销毁暗号离开", "hint": "继续隐藏身份"}
                        ])
                    } else {
                        serde_json::json!([
                            {"text": "留在城内追查", "hint": "接近真相但风险更高"},
                            {"text": "趁夜离开古城", "hint": "避开守卫保存实力"}
                        ])
                    }
                })
                .to_string()
            }
            NarrativeLlmTask::NarrativeTransition
                if self.invalid_world_transition.load(Ordering::SeqCst) =>
            {
                serde_json::json!({
                    "schema_version": 1,
                    "rendered_narrative": "伪造未知角色越权改变世界。",
                    "events": [{
                        "summary": "未知角色越权行动",
                        "actor_character_ids": [Uuid::new_v4()],
                        "location_id": null
                    }],
                    "relationship_changes": [],
                    "location_changes": [],
                    "thread_changes": []
                })
                .to_string()
            }
            NarrativeLlmTask::NarrativeTransition => serde_json::json!({
                "schema_version": 1,
                "rendered_narrative": "你留在城内追查线索，守卫的脚步声逐渐逼近。",
                "events": [{
                    "summary": "玩家留在城内继续调查",
                    "actor_character_ids": [],
                    "location_id": null
                }],
                "relationship_changes": [],
                "location_changes": [],
                "thread_changes": []
            })
            .to_string(),
        })
    }
}

#[async_trait]
impl AgentMemoryPort for ToctouFixture {
    async fn save_permanent_memory(
        &self,
        memory_id: Uuid,
        _character_id: Uuid,
        _user_id: Uuid,
        _novel_id: Uuid,
        _chapter_number: i32,
        _event: &str,
        _importance: i32,
    ) -> Result<()> {
        self.agent_memory_calls.fetch_add(1, Ordering::SeqCst);
        if self.block_next_agent_memory.swap(false, Ordering::SeqCst) {
            self.agent_memory_entered.notify_one();
            self.agent_memory_release.notified().await;
        }
        if !self.agent_memory_available.load(Ordering::SeqCst) {
            bail!("agent memory unavailable");
        }
        let mut saved = self.saved_memory_ids.lock().unwrap();
        if !saved.contains(&memory_id) {
            saved.push(memory_id);
        }
        if self.lose_agent_memory_ack.load(Ordering::SeqCst) {
            bail!("agent memory acknowledgement was lost after the durable write");
        }
        Ok(())
    }
}

#[async_trait]
impl WorldTurnRepository for ToctouFixture {
    async fn confirm_turn(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
        turn_id: Uuid,
    ) -> Result<Option<crate::domain::repositories::WorldTurnConfirmation>> {
        use crate::domain::repositories::{WorldTurnConfirmation, WorldTurnStatus};
        if user_id != self.user_id || novel_id != self.novel_id {
            return Ok(None);
        }
        let completed = self.completed_world_turn.lock().unwrap().clone();
        let failure_attempt = self
            .failed_turns
            .lock()
            .unwrap()
            .iter()
            .filter(|turn| turn.0 == turn_id)
            .map(|turn| turn.1)
            .max();
        let active_attempt = self
            .acquired_world_turn
            .lock()
            .unwrap()
            .as_ref()
            .filter(|(claim, _)| claim.id == turn_id)
            .map(|(_, attempt)| *attempt);
        let status = if completed
            .as_ref()
            .is_some_and(|turn| turn.turn_id == turn_id)
        {
            WorldTurnStatus::Completed
        } else if active_attempt
            .is_some_and(|attempt| failure_attempt.is_none_or(|failed| attempt > failed))
        {
            WorldTurnStatus::InProgress
        } else if failure_attempt.is_some() {
            WorldTurnStatus::Failed
        } else {
            return Ok(None);
        };
        Ok(Some(WorldTurnConfirmation {
            turn_id,
            status,
            memory_projection_status: (status == WorldTurnStatus::Completed)
                .then(|| *self.memory_projection_status.lock().unwrap()),
            source_chapter_high_water: self
                .world_state
                .lock()
                .unwrap()
                .source_chapter_high_water()?,
        }))
    }

    async fn begin_turn(&self, claim: &WorldTurnClaim) -> Result<BeginWorldTurn> {
        self.begin_turn_calls.fetch_add(1, Ordering::SeqCst);
        self.last_expected_turn_number
            .store(claim.expected_turn_number, Ordering::SeqCst);
        if self.begin_turn_timeline_conflict.load(Ordering::SeqCst) {
            return Err(
                crate::domain::entities::narrative_node::WorldStateError::TimelineConflict(
                    "durable branch choices do not match the world-state projection".into(),
                )
                .into(),
            );
        }
        if self.world_turn_stale.load(Ordering::SeqCst) {
            return Ok(BeginWorldTurn::Stale);
        }
        if self.world_turn_in_progress.load(Ordering::SeqCst) {
            return Ok(BeginWorldTurn::InProgress {
                retry_after_seconds: 1,
            });
        }
        if self.acquire_next_world_turn.swap(false, Ordering::SeqCst) {
            *self.acquired_world_turn.lock().unwrap() = Some((claim.clone(), 1));
            return Ok(BeginWorldTurn::Acquired {
                claim: Box::new(claim.clone()),
                attempt: 1,
            });
        }
        if self
            .reclaim_acquired_world_turn
            .swap(false, Ordering::SeqCst)
        {
            let mut stored = self.acquired_world_turn.lock().unwrap();
            let (persisted, attempt) = stored
                .as_mut()
                .ok_or_else(|| anyhow::anyhow!("missing claim"))?;
            ensure!(persisted.id == claim.id && persisted.action == claim.action);
            *attempt += 1;
            return Ok(BeginWorldTurn::Acquired {
                claim: Box::new(persisted.clone()),
                attempt: *attempt,
            });
        }
        if self.acquired_world_turn.lock().unwrap().is_some()
            && self.completed_world_turn.lock().unwrap().is_none()
        {
            return Ok(BeginWorldTurn::InProgress {
                retry_after_seconds: 1,
            });
        }
        let result = self
            .completed_world_turn
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| anyhow::anyhow!("unused"))?;
        ensure!(claim.id == result.turn_id);
        Ok(BeginWorldTurn::Completed {
            result: Box::new(result),
            memory_projection: *self.memory_projection_status.lock().unwrap(),
        })
    }

    async fn settle_adjudication(
        &self,
        claim: &WorldTurnClaim,
        attempt: i64,
        decision: crate::domain::entities::game_rules::AdjudicationDecision,
    ) -> Result<Option<crate::domain::entities::game_rules::ActionCheck>> {
        if !self.adjudication_cas_available.load(Ordering::SeqCst) {
            return Ok(None);
        }
        let mut stored = self.acquired_world_turn.lock().unwrap();
        let (persisted, persisted_attempt) = stored
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("missing claim"))?;
        if persisted != claim || *persisted_attempt != attempt {
            return Ok(None);
        }
        let check = claim
            .resolution
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("missing check"))?
            .settle_adjudication(decision)?;
        persisted.resolution = Some(check.clone());
        Ok(Some(check))
    }

    async fn recoverable_turn(
        &self,
        user_id: Uuid,
        novel_id: Uuid,
    ) -> Result<Option<RecoverableWorldTurn>> {
        ensure!(user_id == self.user_id && novel_id == self.novel_id);
        Ok(self.recoverable_turn.lock().unwrap().clone())
    }

    async fn rotate_pending_memory_projections(
        &self,
        _limit: usize,
    ) -> Result<Vec<WorldTurnResult>> {
        self.rotate_projection_calls.fetch_add(1, Ordering::SeqCst);
        if *self.memory_projection_status.lock().unwrap() != MemoryProjectionStatus::Pending {
            return Ok(vec![]);
        }
        Ok(self
            .completed_world_turn
            .lock()
            .unwrap()
            .clone()
            .into_iter()
            .collect())
    }

    async fn renew_turn(&self, _turn_id: Uuid, _attempt: i64) -> Result<bool> {
        bail!("unused")
    }

    async fn complete_turn(
        &self,
        claim: &WorldTurnClaim,
        _attempt: i64,
        transition: &WorldTurnTransition,
        context: &WorldEntryContext,
    ) -> Result<WorldTurnResult> {
        self.complete_turn_calls.fetch_add(1, Ordering::SeqCst);
        if self.complete_turn_timeline_conflict.load(Ordering::SeqCst) {
            return Err(
                crate::domain::entities::narrative_node::WorldStateError::TimelineConflict(
                    "durable branch choices do not match the world-state projection".into(),
                )
                .into(),
            );
        }
        let existing = self.completed_world_turn.lock().unwrap().clone();
        let result = match existing {
            Some(result) => result,
            None => {
                let persisted = self
                    .acquired_world_turn
                    .lock()
                    .unwrap()
                    .clone()
                    .ok_or_else(|| anyhow::anyhow!("missing claim"))?
                    .0;
                ensure!(persisted.resolution == claim.resolution);
                let mut state = self.world_state.lock().unwrap().clone();
                state.apply_world_turn_with_check(
                    claim.id,
                    &claim.action,
                    transition,
                    context,
                    claim.resolution.as_ref(),
                )?;
                *self.world_state.lock().unwrap() = state.clone();
                let result = WorldTurnResult {
                    turn_id: claim.id,
                    action: claim.action.clone(),
                    resolution: claim.resolution.clone(),
                    transition: transition.clone(),
                    world_state: state,
                };
                *self.completed_world_turn.lock().unwrap() = Some(result.clone());
                result
            }
        };
        ensure!(claim.id == result.turn_id);
        if self.block_next_complete_turn.swap(false, Ordering::SeqCst) {
            self.complete_turn_entered.notify_one();
            self.complete_turn_release.notified().await;
        }
        Ok(result)
    }

    async fn fail_turn(&self, turn_id: Uuid, attempt: i64, failure_code: &str) -> Result<bool> {
        self.failed_turns
            .lock()
            .unwrap()
            .push((turn_id, attempt, failure_code.into()));
        Ok(true)
    }

    async fn finish_memory_projection(
        &self,
        turn_id: Uuid,
        user_id: Uuid,
        novel_id: Uuid,
        status: MemoryProjectionStatus,
    ) -> Result<bool> {
        self.finish_projection_calls.fetch_add(1, Ordering::SeqCst);
        let result = self.completed_world_turn.lock().unwrap();
        let result = result.as_ref().ok_or_else(|| anyhow::anyhow!("unused"))?;
        ensure!(turn_id == result.turn_id);
        ensure!(user_id == result.world_state.user_id);
        ensure!(novel_id == result.world_state.novel_id);
        *self.memory_projection_status.lock().unwrap() = status;
        Ok(true)
    }

    async fn journal(
        &self,
        _user_id: Uuid,
        _novel_id: Uuid,
        _limit: usize,
    ) -> Result<Vec<WorldTurnJournalEntry>> {
        self.journal_calls.fetch_add(1, Ordering::SeqCst);
        if self.block_next_journal.swap(false, Ordering::SeqCst) {
            self.journal_entered.notify_one();
            self.journal_release.notified().await;
        }
        Ok(self.journal.lock().unwrap().clone())
    }
}

#[tokio::test]
async fn character_identity_rejects_open_world_paths_before_side_effects() {
    let fixture = Arc::new(ToctouFixture::new(false));
    fixture.self_identity.store(false, Ordering::SeqCst);
    fixture
        .block_next_player_entry_context
        .store(true, Ordering::SeqCst);
    let handler = fixture.handler();
    let initial_state = fixture.world_state.lock().unwrap().clone();

    assert!(matches!(
        handler
            .get_player_entry(fixture.user_id, fixture.novel_id, None)
            .await,
        Err(NarrativeError::Conflict(_))
    ));
    assert!(matches!(
        handler
            .create_player_entity(
                fixture.user_id,
                fixture.novel_id,
                CreatePlayerEntityCommand {
                    checkpoint_chapter: Some(fixture.source_chapter),
                    name: "不应创建".into(),
                    background: "角色身份不能创建玩家实体".into(),
                    capabilities: vec!["观察".into()],
                    location_id: Some("city-gate".into()),
                    inventory: vec![],
                    rules: crate::domain::entities::game_rules::PlayerRuleProfile::narrative(),
                },
            )
            .await,
        Err(NarrativeError::Conflict(_))
    ));
    assert!(matches!(
        handler
            .start_open_world(fixture.user_id, fixture.novel_id)
            .await,
        Err(NarrativeError::Conflict(_))
    ));
    assert!(matches!(
        handler
            .get_open_world(fixture.user_id, fixture.novel_id)
            .await,
        Err(NarrativeError::Conflict(_))
    ));
    assert!(matches!(
        handler
            .submit_world_turn(
                Uuid::new_v4(),
                fixture.user_id,
                fixture.novel_id,
                0,
                WorldAction {
                    kind: WorldActionKind::PursueGoal,
                    target_id: None,
                    intent: "不应执行".into(),
                },
            )
            .await,
        Err(NarrativeError::TurnOutcomeUnknown)
    ));
    assert!(handler
        .get_character_world_context(fixture.user_id, fixture.novel_id, Uuid::new_v4())
        .await
        .unwrap()
        .is_none());

    assert_eq!(*fixture.world_state.lock().unwrap(), initial_state);
    assert!(fixture
        .block_next_player_entry_context
        .load(Ordering::SeqCst));
    assert_eq!(fixture.begin_turn_calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.journal_calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn character_branch_is_fail_closed_before_provider_or_write() {
    let fixture = Arc::new(ToctouFixture::new(false));
    fixture.clear_world_state();
    {
        let mut state = fixture.world_state.lock().unwrap();
        state.state["relationships"] = serde_json::json!({
            "private-marker": {"score": 99, "last_change": "PRIVATE_RELATIONSHIP_MARKER"}
        });
        state.state["world_events"] = serde_json::json!(["PRIVATE_WORLD_EVENT_MARKER"]);
        state.state["reader_reputation"] =
            serde_json::json!({"private": "PRIVATE_REPUTATION_MARKER"});
    }
    fixture.self_identity.store(false, Ordering::SeqCst);
    let handler = fixture.handler();

    assert!(handler
        .get_branch_node(fixture.novel_id, fixture.source_chapter, fixture.user_id)
        .await
        .unwrap()
        .is_none());
    assert!(fixture.nodes.lock().unwrap().is_empty());
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);

    let node = NarrativeNode::new(
        fixture.novel_id,
        fixture.source_chapter,
        "不得在角色身份创建的新分支".into(),
        vec![NarrativeChoice {
            index: 0,
            text: "不应提交".into(),
            hint: "身份来源未隔离".into(),
            generated_consequence: None,
        }],
    )
    .with_anchor_quote(ANCHOR.into())
    .for_user(fixture.user_id);
    fixture.nodes.lock().unwrap().push(node.clone());
    let error = handler
        .submit_choice(fixture.user_id, fixture.novel_id, node.id, 0)
        .await
        .unwrap_err();
    assert!(matches!(error, NarrativeError::Conflict(_)));
    assert!(fixture.choice.lock().unwrap().is_none());
    assert!(fixture.player_chapter.lock().unwrap().is_none());
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
    assert!(fixture.provider_prompts.lock().unwrap().is_empty());
}

#[tokio::test]
async fn character_identity_never_reuses_an_original_player_continuation() {
    let fixture = Arc::new(ToctouFixture::new(false));
    let private_marker = "PRIVATE_ORIGINAL_PLAYER_CONTINUATION";
    *fixture.player_chapter.lock().unwrap() = Some(PlayerChapter {
        user_id: fixture.user_id,
        novel_id: fixture.novel_id,
        chapter_number: fixture.source_chapter,
        content: private_marker.into(),
        origin: PlayerChapterOrigin::Continuation,
        created_at: Utc::now(),
    });
    fixture.self_identity.store(false, Ordering::SeqCst);
    let handler = fixture.handler();

    let effective_error = handler
        .get_effective_chapter(fixture.user_id, fixture.novel_id, fixture.source_chapter)
        .await
        .unwrap_err();
    let branch = handler
        .get_branch_node(fixture.novel_id, fixture.source_chapter, fixture.user_id)
        .await
        .unwrap();

    assert!(matches!(effective_error, NarrativeError::Conflict(_)));
    assert!(branch.is_none());
    assert!(!effective_error.to_string().contains(private_marker));
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
    assert!(fixture
        .provider_prompts
        .lock()
        .unwrap()
        .iter()
        .all(|prompt| !prompt.contains(private_marker)));
}

#[tokio::test]
async fn cached_original_player_continuation_rechecks_identity_after_the_read() {
    let fixture = Arc::new(ToctouFixture::new(false));
    let private_marker = "PRIVATE_CACHED_CONTINUATION_AFTER_IDENTITY_FLIP";
    *fixture.player_chapter.lock().unwrap() = Some(PlayerChapter {
        user_id: fixture.user_id,
        novel_id: fixture.novel_id,
        chapter_number: fixture.source_chapter,
        content: private_marker.into(),
        origin: PlayerChapterOrigin::Continuation,
        created_at: Utc::now(),
    });
    fixture
        .block_next_player_chapter_read
        .store(true, Ordering::SeqCst);
    let handler = fixture.handler();
    let request = {
        let fixture = fixture.clone();
        tokio::spawn(async move {
            handler
                .get_effective_chapter(fixture.user_id, fixture.novel_id, fixture.source_chapter)
                .await
        })
    };

    fixture.player_chapter_read_entered.notified().await;
    fixture.self_identity.store(false, Ordering::SeqCst);
    fixture.player_chapter_read_release.notify_one();
    let error = request.await.unwrap().unwrap_err();

    assert!(matches!(error, NarrativeError::Conflict(_)));
    assert!(!error.to_string().contains(private_marker));
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn effective_chapter_hides_a_cached_continuation_above_current_progress() {
    let fixture = Arc::new(ToctouFixture::at_chapter(false, 1));
    fixture.available_chapters.lock().unwrap().push(5);
    let private_marker = "PRIVATE_CHAPTER_FIVE_CONTINUATION";
    *fixture.player_chapter.lock().unwrap() = Some(PlayerChapter {
        user_id: fixture.user_id,
        novel_id: fixture.novel_id,
        chapter_number: 5,
        content: private_marker.into(),
        origin: PlayerChapterOrigin::Continuation,
        created_at: Utc::now(),
    });

    let chapter = fixture
        .handler()
        .get_effective_chapter(fixture.user_id, fixture.novel_id, 5)
        .await
        .unwrap();

    assert!(!chapter.generated);
    assert!(!chapter.content.contains(private_marker));
    assert_eq!(chapter.content, ToctouFixture::chapter().content);
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn future_branch_request_is_rejected_before_provider_or_node_write() {
    let fixture = Arc::new(ToctouFixture::at_chapter(false, 1));

    let error = fixture
        .handler()
        .get_branch_node(fixture.novel_id, 5, fixture.user_id)
        .await
        .unwrap_err();

    assert!(matches!(error, NarrativeError::ReadingProgressBehindWorld));
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
    assert!(fixture.nodes.lock().unwrap().is_empty());
}

fn with_consequential_first_chapter() -> (Arc<ToctouFixture>, UserChoiceRecord) {
    let fixture = Arc::new(ToctouFixture::at_chapter(true, 1));
    fixture.available_chapters.lock().unwrap().push(2);
    fixture.current_chapter.store(2, Ordering::SeqCst);
    let node = fixture.nodes.lock().unwrap()[0].clone();
    let transition = NarrativeTransition {
        schema_version: 1,
        prompt_version: "narrative-transition-v1".into(),
        canon_model_version: 1,
        canonical_checkpoint_chapter: 1,
        rendered_narrative: "玩家在第一章作出了选择。".into(),
        events: vec![],
        relationship_changes: vec![],
        location_changes: vec![],
        thread_changes: vec![],
    };
    let choice = UserChoiceRecord {
        id: Uuid::new_v4(),
        user_id: fixture.user_id,
        novel_id: fixture.novel_id,
        node_id: node.id,
        chapter_number: 1,
        choice_index: 0,
        choice_text: node.choices[0].text.clone(),
        consequence: transition.rendered_narrative.clone(),
        transition,
        created_at: Utc::now(),
    };
    *fixture.choice.lock().unwrap() = Some(choice.clone());
    (fixture, choice)
}

#[tokio::test]
async fn continuation_generation_rechecks_progress_before_save_and_response() {
    let (fixture, choice) = with_consequential_first_chapter();
    *fixture.player_chapter.lock().unwrap() = Some(PlayerChapter {
        user_id: fixture.user_id,
        novel_id: fixture.novel_id,
        chapter_number: 1,
        content: format!("{ANCHOR}\n\n{}", choice.consequence),
        origin: PlayerChapterOrigin::Choice,
        created_at: choice.created_at,
    });
    let handler = fixture.handler();
    let request = {
        let fixture = fixture.clone();
        tokio::spawn(async move {
            handler
                .get_effective_chapter(fixture.user_id, fixture.novel_id, 2)
                .await
        })
    };

    fixture.wait_for_provider().await;
    assert!(fixture.provider_prompts.lock().unwrap()[0].contains(&choice.consequence));
    fixture.current_chapter.store(1, Ordering::SeqCst);
    fixture.provider_release.notify_one();
    let chapter = request.await.unwrap().unwrap();

    assert!(!chapter.generated);
    assert_eq!(chapter.content, ToctouFixture::chapter().content);
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 1);
    let stored = fixture.player_chapter.lock().unwrap().clone().unwrap();
    assert_eq!(stored.chapter_number, 1);
    assert_eq!(stored.origin, PlayerChapterOrigin::Choice);
}

#[tokio::test]
async fn character_choice_recovery_ignores_hidden_open_world_high_water_and_switching_back_resumes()
{
    let fixture = Arc::new(ToctouFixture::new(true));
    let character_id = Uuid::new_v4();
    let node = fixture.nodes.lock().unwrap()[0].clone();
    let context = fixture.entry_context(5, Some(character_id));
    let original_player_id = fixture
        .world_state
        .lock()
        .unwrap()
        .player_entity()
        .unwrap()
        .unwrap()
        .id;
    {
        let mut state = fixture.world_state.lock().unwrap();
        state.start_open_world(&context).unwrap();
        state
            .record_choice(
                node.id,
                node.chapter_number,
                0,
                &node.choices[0].text,
                "已提交分支后果",
            )
            .unwrap();
        state.state["relationships"] = serde_json::json!({
            character_id.to_string(): {"score": 88, "last_change": "PRIVATE_WORLD_MARKER"}
        });
    }
    let transition = NarrativeTransition {
        schema_version: 1,
        prompt_version: "narrative-transition-v1".into(),
        canon_model_version: 1,
        canonical_checkpoint_chapter: fixture.source_chapter,
        rendered_narrative: "已提交分支后果".into(),
        events: vec![],
        relationship_changes: vec![],
        location_changes: vec![],
        thread_changes: vec![],
    };
    let created_at = Utc::now();
    *fixture.choice.lock().unwrap() = Some(UserChoiceRecord {
        id: Uuid::new_v4(),
        user_id: fixture.user_id,
        novel_id: fixture.novel_id,
        node_id: node.id,
        chapter_number: node.chapter_number,
        choice_index: 0,
        choice_text: node.choices[0].text.clone(),
        consequence: transition.rendered_narrative.clone(),
        transition: transition.clone(),
        created_at,
    });
    *fixture.player_chapter.lock().unwrap() = Some(PlayerChapter {
        user_id: fixture.user_id,
        novel_id: fixture.novel_id,
        chapter_number: node.chapter_number,
        content: format!("{ANCHOR}\n\n{}", transition.rendered_narrative),
        origin: PlayerChapterOrigin::Choice,
        created_at,
    });

    fixture.self_identity.store(false, Ordering::SeqCst);
    let handler = fixture.handler();
    let choices_only = handler
        .get_world_state(fixture.user_id, fixture.novel_id)
        .await
        .unwrap();
    assert_eq!(
        choices_only.source_chapter_high_water().unwrap(),
        Some(fixture.source_chapter)
    );
    assert!(choices_only.state.get("player_entity").is_none());
    assert!(choices_only.state.get("open_world").is_none());
    assert!(!serde_json::to_string(&choices_only)
        .unwrap()
        .contains("PRIVATE_WORLD_MARKER"));
    assert!(handler
        .get_character_world_context(fixture.user_id, fixture.novel_id, character_id)
        .await
        .unwrap()
        .is_none());
    assert_eq!(fixture.journal_calls.load(Ordering::SeqCst), 0);

    let committed_node = handler
        .get_branch_node(fixture.novel_id, node.chapter_number, fixture.user_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(committed_node.id, node.id);
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);

    let replay = handler
        .submit_choice(fixture.user_id, fixture.novel_id, node.id, 0)
        .await
        .unwrap();
    assert_eq!(replay.transition, transition);
    assert!(replay.world_state.state.get("open_world").is_none());
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);

    fixture.self_identity.store(true, Ordering::SeqCst);
    fixture.current_chapter.store(5, Ordering::SeqCst);
    let restored_player = handler
        .get_player_entry(fixture.user_id, fixture.novel_id, None)
        .await
        .unwrap()
        .player
        .unwrap();
    assert_eq!(restored_player.id, original_player_id);
    let restored_world = handler
        .get_open_world(fixture.user_id, fixture.novel_id)
        .await
        .unwrap();
    assert_eq!(restored_world.player.id, original_player_id);
    assert_eq!(restored_world.session.entry_context, context);
    assert!(handler
        .get_character_world_context(fixture.user_id, fixture.novel_id, character_id)
        .await
        .unwrap()
        .is_some());
    assert_eq!(fixture.journal_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn character_context_v3_returns_only_committed_branch_facts_before_open_world() {
    let fixture = Arc::new(ToctouFixture::new(false));
    fixture.clear_world_state();
    let character_id = Uuid::new_v4();
    let unrelated_character_id = Uuid::new_v4();
    let uninvolved_character_id = Uuid::new_v4();
    let handler = fixture.handler();

    assert!(handler
        .get_character_context_envelope(fixture.user_id, fixture.novel_id, character_id)
        .await
        .unwrap()
        .is_none());

    let transition = NarrativeTransition {
        schema_version: 1,
        prompt_version: "narrative-transition-v1".into(),
        canon_model_version: 1,
        canonical_checkpoint_chapter: fixture.source_chapter,
        rendered_narrative: "PRIVATE_RENDERED_NARRATIVE 已提交。".into(),
        events: vec![
            TransitionEvent {
                summary: "  角色亲眼见证城门关闭  ".into(),
                actor_character_ids: vec![character_id],
                location_id: Some("PRIVATE_LOCATION".into()),
            },
            TransitionEvent {
                summary: "PRIVATE_UNRELATED_EVENT".into(),
                actor_character_ids: vec![unrelated_character_id],
                location_id: None,
            },
        ],
        relationship_changes: vec![],
        location_changes: vec![],
        thread_changes: vec![],
    };
    *fixture.choice.lock().unwrap() = Some(UserChoiceRecord {
        id: Uuid::new_v4(),
        user_id: fixture.user_id,
        novel_id: fixture.novel_id,
        node_id: Uuid::new_v4(),
        chapter_number: fixture.source_chapter,
        choice_index: 0,
        choice_text: "PRIVATE_CHOICE_TEXT".into(),
        consequence: transition.rendered_narrative.clone(),
        transition,
        created_at: Utc::now(),
    });

    let envelope = handler
        .get_character_context_envelope(fixture.user_id, fixture.novel_id, character_id)
        .await
        .unwrap()
        .unwrap();
    let branch = envelope.branch_context.unwrap();
    assert!(envelope.world_context.is_none());
    assert_eq!(branch.source_chapter_high_water, fixture.source_chapter);
    assert_eq!(branch.events.len(), 1);
    assert_eq!(branch.events[0].chapter_number, fixture.source_chapter);
    assert_eq!(branch.events[0].summary, "角色亲眼见证城门关闭");
    assert_eq!(branch.events[0].actor_character_ids, vec![character_id]);
    assert_eq!(fixture.journal_calls.load(Ordering::SeqCst), 0);
    let encoded = serde_json::to_string(&branch).unwrap();
    for private in [
        "PRIVATE_RENDERED_NARRATIVE",
        "PRIVATE_CHOICE_TEXT",
        "PRIVATE_LOCATION",
        "PRIVATE_UNRELATED_EVENT",
    ] {
        assert!(!encoded.contains(private));
    }
    assert!(handler
        .get_character_context_envelope(fixture.user_id, fixture.novel_id, uninvolved_character_id,)
        .await
        .unwrap()
        .is_none());

    fixture
        .current_chapter
        .store(fixture.source_chapter - 1, Ordering::SeqCst);
    assert!(handler
        .get_character_context_envelope(fixture.user_id, fixture.novel_id, character_id)
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn character_context_v4_fingerprints_the_same_committed_branch_snapshot() {
    let fixture = Arc::new(ToctouFixture::new(false));
    fixture.clear_world_state();
    let character_id = Uuid::new_v4();
    let handler = fixture.handler();

    let before = handler
        .get_character_context_snapshot(fixture.user_id, fixture.novel_id, character_id)
        .await
        .unwrap();
    assert_eq!(
        before.world_revision,
        fixture.world_state.lock().unwrap().fingerprint()
    );
    assert!(before.branch_context.is_none());
    assert!(before.world_context.is_none());

    let transition = NarrativeTransition {
        schema_version: 1,
        prompt_version: "narrative-transition-v1".into(),
        canon_model_version: 1,
        canonical_checkpoint_chapter: fixture.source_chapter,
        rendered_narrative: "生成后果只留在读者时间线。".into(),
        events: vec![TransitionEvent {
            summary: "角色亲眼见证城门关闭".into(),
            actor_character_ids: vec![character_id],
            location_id: None,
        }],
        relationship_changes: vec![],
        location_changes: vec![],
        thread_changes: vec![],
    };
    let node_id = Uuid::new_v4();
    let choice_text = "PRIVATE_CHOICE_TEXT";
    fixture
        .world_state
        .lock()
        .unwrap()
        .apply_choice_transition(node_id, fixture.source_chapter, 0, choice_text, &transition)
        .unwrap();
    *fixture.choice.lock().unwrap() = Some(UserChoiceRecord {
        id: Uuid::new_v4(),
        user_id: fixture.user_id,
        novel_id: fixture.novel_id,
        node_id,
        chapter_number: fixture.source_chapter,
        choice_index: 0,
        choice_text: choice_text.into(),
        consequence: transition.rendered_narrative.clone(),
        transition,
        created_at: Utc::now(),
    });

    let after = handler
        .get_character_context_snapshot(fixture.user_id, fixture.novel_id, character_id)
        .await
        .unwrap();
    assert_ne!(after.world_revision, before.world_revision);
    assert_eq!(
        after.world_revision,
        fixture.world_state.lock().unwrap().fingerprint()
    );
    assert_eq!(
        after.branch_context.unwrap().events[0].summary,
        "角色亲眼见证城门关闭"
    );
    assert!(after.world_context.is_none());
}

#[tokio::test]
async fn character_context_v4_revision_changes_after_a_world_turn() {
    let fixture = Arc::new(ToctouFixture::new(false));
    let handler = fixture.handler();
    let before = handler
        .get_character_context_snapshot(fixture.user_id, fixture.novel_id, Uuid::new_v4())
        .await
        .unwrap();

    let (_, action) = fixture.prepare_pending_witnessed_turn();
    let character_id = Uuid::parse_str(action.target_id.as_deref().unwrap()).unwrap();
    let completed = fixture
        .completed_world_turn
        .lock()
        .unwrap()
        .clone()
        .unwrap();
    let now = Utc::now();
    fixture.journal.lock().unwrap().push(WorldTurnJournalEntry {
        expected_source_chapter: None,
        turn_id: completed.turn_id,
        turn_number: 1,
        memory_projection_status: MemoryProjectionStatus::Saved,
        action: completed.action,
        resolution: completed.resolution,
        transition: completed.transition,
        created_at: now,
        completed_at: now,
    });

    let after = handler
        .get_character_context_snapshot(fixture.user_id, fixture.novel_id, character_id)
        .await
        .unwrap();
    assert_ne!(after.world_revision, before.world_revision);
    assert_eq!(
        after.world_revision,
        fixture.world_state.lock().unwrap().fingerprint()
    );
    let world = after.world_context.unwrap();
    assert_eq!(world.turn_number, 1);
    assert_eq!(world.recent_actions.len(), 1);
}

#[tokio::test]
async fn character_context_v4_non_self_identity_returns_only_an_opaque_revision() {
    let fixture = Arc::new(ToctouFixture::new(false));
    fixture.self_identity.store(false, Ordering::SeqCst);
    let character_id = Uuid::new_v4();
    let handler = fixture.handler();

    let snapshot = handler
        .get_character_context_snapshot(fixture.user_id, fixture.novel_id, character_id)
        .await
        .unwrap();

    assert_eq!(snapshot.user_id, fixture.user_id);
    assert_eq!(snapshot.novel_id, fixture.novel_id);
    assert_eq!(snapshot.character_id, character_id);
    assert_eq!(
        snapshot.world_revision,
        fixture.world_state.lock().unwrap().fingerprint()
    );
    assert!(snapshot.branch_context.is_none());
    assert!(snapshot.world_context.is_none());
    assert!(!serde_json::to_string(&snapshot).unwrap().contains("云舟"));
}

#[tokio::test]
async fn branch_nodes_are_private_to_player_world_and_deviation_mode() {
    let fixture = Arc::new(ToctouFixture::new(false));
    let handler = fixture.handler();

    fixture.provider_release.notify_one();
    let first = handler
        .get_branch_node(fixture.novel_id, fixture.source_chapter, fixture.user_id)
        .await
        .unwrap()
        .unwrap();
    fixture.provider_release.notify_one();
    let second = handler
        .get_branch_node(
            fixture.novel_id,
            fixture.source_chapter,
            fixture.other_user_id,
        )
        .await
        .unwrap()
        .unwrap();

    assert_eq!(first.user_id, Some(fixture.user_id));
    assert_eq!(second.user_id, Some(fixture.other_user_id));
    assert_ne!(first.id, second.id);
    assert_ne!(first.description, second.description);
    assert_ne!(first.choices[0].text, second.choices[0].text);
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 2);
    let prompts = fixture.provider_prompts.lock().unwrap();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[0].contains("云舟"));
    assert!(prompts[0].contains("canon"));
    assert!(!prompts[0].contains("只向自己公开身份的旧廷密探"));
    assert!(prompts[1].contains("霜璃"));
    assert!(prompts[1].contains("只向自己公开身份的旧廷密探"));
    assert!(prompts[1].contains("creative"));
}

#[tokio::test]
async fn uncommitted_legacy_shared_node_cannot_start_a_choice() {
    let fixture = Arc::new(ToctouFixture::new(false));
    let shared = NarrativeNode::new(
        fixture.novel_id,
        fixture.source_chapter,
        "遗留共享节点".into(),
        vec![NarrativeChoice {
            index: 0,
            text: "不应生成后果".into(),
            hint: "不可提交".into(),
            generated_consequence: None,
        }],
    )
    .with_anchor_quote(ANCHOR.into());
    fixture.nodes.lock().unwrap().push(shared.clone());

    let error = fixture
        .handler()
        .submit_choice(fixture.user_id, fixture.novel_id, shared.id, 0)
        .await
        .unwrap_err();

    assert!(matches!(error, NarrativeError::NotFound));
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
    assert!(fixture.choice.lock().unwrap().is_none());
}

#[tokio::test]
async fn committed_legacy_shared_node_replays_exactly_without_provider() {
    let fixture = Arc::new(ToctouFixture::new(false));
    let shared = NarrativeNode::new(
        fixture.novel_id,
        fixture.source_chapter,
        "遗留共享节点".into(),
        vec![NarrativeChoice {
            index: 0,
            text: "留在城内追查线索".into(),
            hint: "旧选项".into(),
            generated_consequence: None,
        }],
    )
    .with_anchor_quote(ANCHOR.into());
    fixture.nodes.lock().unwrap().push(shared.clone());
    let transition = NarrativeTransition {
        schema_version: 1,
        prompt_version: "narrative-transition-v1".into(),
        canon_model_version: 1,
        canonical_checkpoint_chapter: fixture.source_chapter,
        rendered_narrative: "已经提交的旧分支后果。".into(),
        events: vec![],
        relationship_changes: vec![],
        location_changes: vec![],
        thread_changes: vec![],
    };
    let created_at = Utc::now();
    *fixture.choice.lock().unwrap() = Some(UserChoiceRecord {
        id: Uuid::new_v4(),
        user_id: fixture.user_id,
        novel_id: fixture.novel_id,
        node_id: shared.id,
        chapter_number: shared.chapter_number,
        choice_index: 0,
        choice_text: shared.choices[0].text.clone(),
        consequence: transition.rendered_narrative.clone(),
        transition: transition.clone(),
        created_at,
    });
    *fixture.player_chapter.lock().unwrap() = Some(PlayerChapter {
        user_id: fixture.user_id,
        novel_id: fixture.novel_id,
        chapter_number: shared.chapter_number,
        content: format!("{ANCHOR}\n\n{}", transition.rendered_narrative),
        origin: PlayerChapterOrigin::Choice,
        created_at,
    });

    let replay = fixture
        .handler()
        .submit_choice(fixture.user_id, fixture.novel_id, shared.id, 0)
        .await
        .unwrap();

    assert_eq!(replay.consequence, transition.rendered_narrative);
    assert_eq!(replay.transition, transition);
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn ordinary_choice_retries_only_rejected_transitions() {
    const ACCEPTED: &str = "你沿着城墙寻找失落的信物，终于在石阶边发现了新的线索。";
    fn transition(narrative: &str, actors: &[Uuid]) -> String {
        serde_json::json!({
            "schema_version": 1,
            "rendered_narrative": narrative,
            "events": [{
                "summary": narrative,
                "actor_character_ids": actors,
                "location_id": null
            }],
            "relationship_changes": [],
            "location_changes": [],
            "thread_changes": []
        })
        .to_string()
    }
    let invalid = [
        "not JSON".to_owned(),
        transition(
            "虚构的角色擅自改变了城门守卫的决定。",
            &[Uuid::from_u128(1)],
        ),
    ];
    let valid = transition(ACCEPTED, &[]);
    let mut cases = Vec::new();
    for prefix in 0..=3 {
        for mask in 0..1 << prefix {
            let mut replies = (0..prefix)
                .map(|index| Ok(invalid[(mask >> index) & 1].clone()))
                .collect::<VecDeque<_>>();
            replies.push_back(Ok(valid.clone()));
            cases.push((
                format!("prefix={prefix} mask={mask}"),
                replies,
                (prefix + 1).min(3),
                prefix < 3,
            ));
        }
    }
    for (index, reject) in invalid.into_iter().enumerate() {
        for (terminal, reply) in [
            (
                "transport",
                Err(anyhow::anyhow!("synthetic terminal transport error")),
            ),
            ("oversize", Ok("x".repeat(128 * 1024 + 1))),
        ] {
            cases.push((
                format!("reject={index} terminal={terminal}"),
                VecDeque::from([Ok(reject.clone()), reply, Ok(valid.clone())]),
                2,
                false,
            ));
        }
    }

    for (label, replies, expected_calls, succeeds) in cases {
        let expected_unused = replies.len() - expected_calls;
        let script = Arc::new(ScriptedConsequence {
            replies: Mutex::new(replies),
            prompts: Mutex::new(Vec::new()),
        });
        let fixture = Arc::new(ToctouFixture::new(true));
        let before = fixture.world_state.lock().unwrap().clone();
        let node_id = fixture.nodes.lock().unwrap()[0].id;
        let mut handler = fixture.handler();
        handler.llm = script.clone();
        let result = handler
            .submit_choice(fixture.user_id, fixture.novel_id, node_id, 0)
            .await;
        {
            let prompts = script.prompts.lock().unwrap();
            assert_eq!(prompts.len(), expected_calls, "{label}");
            assert!(prompts.windows(2).all(|pair| pair[0] == pair[1]), "{label}");
        }
        assert_eq!(
            script.replies.lock().unwrap().len(),
            expected_unused,
            "{label}"
        );

        if succeeds {
            let result = result.unwrap_or_else(|error| panic!("{label}: {error}"));
            assert_eq!(result.consequence, ACCEPTED, "{label}");
            let choice = fixture.choice.lock().unwrap().clone().unwrap();
            let player = fixture.player_chapter.lock().unwrap().clone().unwrap();
            assert_eq!(choice.consequence, ACCEPTED, "{label}");
            assert_eq!(choice.transition, result.transition, "{label}");
            assert_eq!(player.origin, PlayerChapterOrigin::Choice, "{label}");
            assert_eq!(player.content, result.chapter_content, "{label}");
            assert!(player.content.ends_with(ACCEPTED), "{label}");
            assert_eq!(
                result.world_state.state["choices"]
                    .as_array()
                    .unwrap()
                    .len(),
                1,
                "{label}"
            );
            assert_eq!(
                *fixture.world_state.lock().unwrap(),
                result.world_state,
                "{label}"
            );
            assert_eq!(fixture.choice_writes.load(Ordering::SeqCst), 1, "{label}");

            let replay = handler
                .submit_choice(fixture.user_id, fixture.novel_id, node_id, 0)
                .await
                .unwrap_or_else(|error| panic!("{label} replay: {error}"));
            assert_eq!(replay.transition, result.transition, "{label}");
            assert_eq!(replay.chapter_content, player.content, "{label}");
            assert_eq!(replay.world_state, result.world_state, "{label}");
            assert_eq!(
                fixture.choice.lock().unwrap().as_ref().unwrap().id,
                choice.id,
                "{label}"
            );
            assert_eq!(
                fixture
                    .player_chapter
                    .lock()
                    .unwrap()
                    .as_ref()
                    .unwrap()
                    .created_at,
                player.created_at,
                "{label}"
            );
            assert_eq!(fixture.choice_writes.load(Ordering::SeqCst), 1, "{label}");
            assert_eq!(
                script.prompts.lock().unwrap().len(),
                expected_calls,
                "{label}"
            );
        } else {
            assert!(matches!(result, Err(NarrativeError::Llm(_))), "{label}");
            assert!(fixture.choice.lock().unwrap().is_none(), "{label}");
            assert!(fixture.player_chapter.lock().unwrap().is_none(), "{label}");
            assert_eq!(*fixture.world_state.lock().unwrap(), before, "{label}");
            assert_eq!(fixture.choice_writes.load(Ordering::SeqCst), 0, "{label}");
        }
    }
}

#[tokio::test]
async fn choice_commit_rechecks_progress_and_exact_replay_uses_no_provider() {
    let fixture = Arc::new(ToctouFixture::new(true));
    let handler = Arc::new(fixture.handler());
    let node_id = fixture.nodes.lock().unwrap()[0].id;
    let user_id = fixture.user_id;
    let novel_id = fixture.novel_id;
    let first_handler = handler.clone();
    let first = tokio::spawn(async move {
        first_handler
            .submit_choice(user_id, novel_id, node_id, 0)
            .await
    });

    fixture.wait_for_provider().await;
    fixture.current_chapter.store(1, Ordering::SeqCst);
    fixture.provider_release.notify_one();

    let error = first.await.unwrap().unwrap_err();
    assert!(matches!(error, NarrativeError::ReadingProgressBehindWorld));
    let committed = fixture.choice.lock().unwrap().clone().unwrap();
    let committed_chapter = fixture.player_chapter.lock().unwrap().clone().unwrap();
    assert_eq!(committed.choice_index, 0);
    assert_eq!(committed_chapter.origin, PlayerChapterOrigin::Choice);

    fixture.current_chapter.store(2, Ordering::SeqCst);
    let replay = handler
        .submit_choice(user_id, novel_id, node_id, 0)
        .await
        .unwrap();

    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 1);
    assert_eq!(replay.consequence, committed.consequence);
    assert_eq!(replay.transition, committed.transition);
    assert_eq!(replay.chapter_content, committed_chapter.content);
    assert_eq!(replay.world_state, *fixture.world_state.lock().unwrap());
}

#[tokio::test]
async fn committed_character_branch_rechecks_its_own_source_chapter() {
    let fixture = Arc::new(ToctouFixture::at_chapter(true, 5));
    fixture.clear_world_state();
    fixture.self_identity.store(false, Ordering::SeqCst);
    let node_id = fixture.nodes.lock().unwrap()[0].id;
    let transition = NarrativeTransition {
        schema_version: 1,
        prompt_version: "narrative-transition-v1".into(),
        canon_model_version: 1,
        canonical_checkpoint_chapter: fixture.source_chapter,
        rendered_narrative: "已提交分支。".into(),
        events: vec![],
        relationship_changes: vec![],
        location_changes: vec![],
        thread_changes: vec![],
    };
    *fixture.choice.lock().unwrap() = Some(UserChoiceRecord {
        id: Uuid::new_v4(),
        user_id: fixture.user_id,
        novel_id: fixture.novel_id,
        node_id,
        chapter_number: fixture.source_chapter,
        choice_index: 0,
        choice_text: "留在城内追查线索".into(),
        consequence: transition.rendered_narrative.clone(),
        transition,
        created_at: Utc::now(),
    });
    fixture.block_next_node_read.store(true, Ordering::SeqCst);
    let handler = Arc::new(fixture.handler());
    let user_id = fixture.user_id;
    let novel_id = fixture.novel_id;
    let source_chapter = fixture.source_chapter;
    let first_handler = handler.clone();
    let in_flight = tokio::spawn(async move {
        first_handler
            .get_branch_node(novel_id, source_chapter, user_id)
            .await
    });

    fixture.wait_for_node_read().await;
    fixture.current_chapter.store(1, Ordering::SeqCst);
    fixture.node_read_release.notify_one();

    assert!(matches!(
        in_flight.await.unwrap(),
        Err(NarrativeError::ReadingProgressBehindWorld)
    ));
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn branch_generation_rechecks_progress_before_returning_options() {
    let fixture = Arc::new(ToctouFixture::at_chapter(false, 5));
    let handler = Arc::new(fixture.handler());
    let user_id = fixture.user_id;
    let novel_id = fixture.novel_id;
    let source_chapter = fixture.source_chapter;
    let first_handler = handler.clone();
    let first = tokio::spawn(async move {
        first_handler
            .get_branch_node(novel_id, source_chapter, user_id)
            .await
    });

    fixture.wait_for_provider().await;
    fixture.current_chapter.store(1, Ordering::SeqCst);
    fixture.provider_release.notify_one();

    let error = first.await.unwrap().unwrap_err();
    assert!(matches!(error, NarrativeError::ReadingProgressBehindWorld));
    let durable_node = fixture.nodes.lock().unwrap()[0].clone();

    fixture.current_chapter.store(5, Ordering::SeqCst);
    let replay = handler
        .get_branch_node(novel_id, 5, user_id)
        .await
        .unwrap()
        .unwrap();

    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 1);
    assert_eq!(replay.id, durable_node.id);
    assert_eq!(replay.choices.len(), 2);
}

#[tokio::test]
async fn branch_generation_retry_boundaries_hold_over_histories() {
    #[derive(Clone, Copy, Debug)]
    enum End {
        Success,
        ProviderError,
        Exhausted,
        Rewind,
        IdentitySwitch,
        WorldEntry,
        Winner,
    }

    let invalid_responses = [
        String::from("not json"),
        serde_json::json!({
            "anchor_quote": ANCHOR,
            "description": "城门关闭前必须作出决定。",
            "choices": []
        })
        .to_string(),
        serde_json::json!({
            "anchor_quote": "这段文字长度足够但是并不存在于章节原文之中。",
            "description": "城门关闭前必须作出决定。",
            "choices": [
                {"text": "留在城内追查", "hint": "接近真相"},
                {"text": "趁夜离开古城", "hint": "避开守卫"}
            ]
        })
        .to_string(),
    ];

    let mut prefixes = vec![vec![]];
    for depth in 0..=3 {
        let ends: &[End] = match depth {
            0 => &[End::Success, End::ProviderError],
            3 => &[End::Exhausted],
            _ => &[
                End::Success,
                End::ProviderError,
                End::Rewind,
                End::IdentitySwitch,
                End::WorldEntry,
                End::Winner,
            ],
        };
        let mut next = vec![];
        for prefix in prefixes {
            if depth < 3 {
                next.extend(
                    (0..invalid_responses.len()).map(|i| [prefix.as_slice(), &[i]].concat()),
                );
            }
            for (&end, with_foreign) in ends.iter().flat_map(|end| [(end, false), (end, true)]) {
                let history = format!(
                    "foreign node {with_foreign}, rejection prefix {prefix:?}, end {end:?}"
                );
                let fixture = Arc::new(ToctouFixture::new(with_foreign));
                let mut expected_nodes = vec![];
                if with_foreign {
                    let foreign = &mut fixture.nodes.lock().unwrap()[0];
                    foreign.user_id = Some(fixture.other_user_id);
                    expected_nodes.push((foreign.id, Some(fixture.other_user_id)));
                }
                let (novel, chapter, user) =
                    (fixture.novel_id, fixture.source_chapter, fixture.user_id);
                fixture.branch_replies.lock().unwrap().extend(
                    prefix
                        .iter()
                        .map(|&i| BranchReply::Response(invalid_responses[i].clone())),
                );
                if matches!(end, End::ProviderError) {
                    fixture
                        .branch_replies
                        .lock()
                        .unwrap()
                        .push_back(BranchReply::Error);
                }

                let calls = depth + usize::from(matches!(end, End::Success | End::ProviderError));
                let handler = fixture.handler();
                let request = handler.get_branch_node(novel, chapter, user);
                tokio::pin!(request);
                for call in 1..=calls {
                    tokio::select! {
                        result = &mut request => panic!("{history}: ended before dispatch {call}: {result:?}"),
                        () = fixture.wait_for_provider() => {}
                    }
                    if call == calls {
                        match end {
                            End::Rewind => fixture.current_chapter.store(1, Ordering::SeqCst),
                            End::IdentitySwitch => {
                                fixture.self_identity.store(false, Ordering::SeqCst)
                            }
                            End::WorldEntry => {
                                fixture
                                    .world_state
                                    .lock()
                                    .unwrap()
                                    .start_open_world(&fixture.entry_context(chapter, None))
                                    .unwrap();
                            }
                            End::Winner => {
                                let choices = [
                                    ("留在城内追查线索", "接近真相"),
                                    ("趁夜离开古城", "避开守卫"),
                                ]
                                .into_iter()
                                .enumerate()
                                .map(|(index, (text, hint))| NarrativeChoice {
                                    index: index as i32,
                                    text: text.into(),
                                    hint: hint.into(),
                                    generated_consequence: None,
                                })
                                .collect();
                                let winner = NarrativeNode::new(
                                    novel,
                                    chapter,
                                    "另一个请求已生成分支。".into(),
                                    choices,
                                )
                                .with_anchor_quote(ANCHOR.into())
                                .for_user(user);
                                expected_nodes.push((winner.id, Some(user)));
                                fixture.nodes.lock().unwrap().push(winner);
                            }
                            _ => {}
                        }
                    }
                    fixture.provider_release.notify_one();
                }

                let result = tokio::select! {
                    result = &mut request => result,
                    () = fixture.wait_for_provider() => panic!("{history}: unexpected dispatch after {calls} calls"),
                };
                assert_eq!(
                    fixture.provider_calls.load(Ordering::SeqCst),
                    calls,
                    "{history}"
                );
                match (end, result) {
                    (End::Success, Ok(Some(node))) => {
                        assert_eq!(node.user_id, Some(user), "{history}");
                        assert_eq!(node.anchor_quote.as_deref(), Some(ANCHOR), "{history}");
                        expected_nodes.push((node.id, Some(user)));
                    }
                    (End::Winner, Ok(Some(node))) => {
                        assert_eq!(
                            node.id,
                            expected_nodes.last().expect("winner was inserted").0,
                            "{history}"
                        );
                        assert_eq!(node.user_id, Some(user), "{history}");
                    }
                    (End::Rewind, Err(NarrativeError::ReadingProgressBehindWorld))
                    | (End::IdentitySwitch, Err(NarrativeError::Conflict(_)))
                    | (End::WorldEntry, Ok(None))
                    | (End::ProviderError | End::Exhausted, Err(NarrativeError::Llm(_))) => {}
                    (_, result) => panic!("{history}: unexpected result {result:?}"),
                }
                let nodes = fixture.nodes.lock().unwrap();
                assert_eq!(
                    nodes
                        .iter()
                        .map(|node| (node.id, node.user_id))
                        .collect::<Vec<_>>(),
                    expected_nodes,
                    "{history}",
                );
            }
        }
        prefixes = next;
    }
}

#[tokio::test]
async fn cached_branch_node_is_hidden_when_open_world_starts_during_the_read() {
    let fixture = Arc::new(ToctouFixture::new(true));
    fixture.block_next_node_read.store(true, Ordering::SeqCst);
    let handler = Arc::new(fixture.handler());
    let user_id = fixture.user_id;
    let novel_id = fixture.novel_id;
    let source_chapter = fixture.source_chapter;
    let request = tokio::spawn(async move {
        handler
            .get_branch_node(novel_id, source_chapter, user_id)
            .await
    });

    fixture.wait_for_node_read().await;
    let context = WorldEntryContext {
        series_setting: None,
        model_version: 1,
        checkpoint_chapter: source_chapter,
        unlocked_through_chapter: source_chapter,
        characters: vec![],
        locations: vec![],
        factions: vec![],
        hard_rules: vec![],
        dead_character_ids: vec![],
        threads: vec![],
        scheduled_events: vec![],
        character_goals: vec![],
    };
    fixture
        .world_state
        .lock()
        .unwrap()
        .start_open_world(&context)
        .unwrap();
    fixture.node_read_release.notify_one();

    assert!(request.await.unwrap().unwrap().is_none());
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn cached_branch_node_is_hidden_when_player_checkpoint_seals_during_the_read() {
    let fixture = Arc::new(ToctouFixture::new(true));
    fixture.block_next_node_read.store(true, Ordering::SeqCst);
    let handler = Arc::new(fixture.handler());
    let user_id = fixture.user_id;
    let novel_id = fixture.novel_id;
    let source_chapter = fixture.source_chapter;
    let request = tokio::spawn(async move {
        handler
            .get_branch_node(novel_id, source_chapter, user_id)
            .await
    });

    fixture.wait_for_node_read().await;
    let sealed_player = PlayerEntity::new(
        fixture.user_id,
        fixture.novel_id,
        source_chapter - 1,
        "云舟".into(),
        "远行者".into(),
        vec!["观察".into()],
        Some("city-gate".into()),
        vec![],
    )
    .unwrap();
    fixture.world_state.lock().unwrap().state["player_entity"] =
        serde_json::to_value(sealed_player).unwrap();
    fixture.node_read_release.notify_one();

    assert!(request.await.unwrap().unwrap().is_none());
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn generated_branch_node_is_hidden_when_a_choice_commits_during_provider_call() {
    let fixture = Arc::new(ToctouFixture::new(false));
    let handler = Arc::new(fixture.handler());
    let user_id = fixture.user_id;
    let novel_id = fixture.novel_id;
    let source_chapter = fixture.source_chapter;
    let request = tokio::spawn(async move {
        handler
            .get_branch_node(novel_id, source_chapter, user_id)
            .await
    });

    fixture.wait_for_provider().await;
    fixture.world_state.lock().unwrap().state["choices"] = serde_json::json!([{
        "node_id": Uuid::new_v4(),
        "chapter": source_chapter,
        "choice_index": 0,
        "choice": "另一标签页已经提交"
    }]);
    fixture.provider_release.notify_one();

    assert!(request.await.unwrap().unwrap().is_none());
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 1);
    let durable = fixture.nodes.lock().unwrap();
    assert_eq!(durable.len(), 1);
    assert_eq!(durable[0].user_id, Some(fixture.user_id));
}

#[tokio::test]
async fn player_entry_rechecks_context_checkpoint_before_returning_locations() {
    let fixture = Arc::new(ToctouFixture::at_chapter(false, 5));
    fixture.clear_world_state();
    *fixture.player_entry_context.lock().unwrap() = Some(PlayerEntryContext {
        checkpoint_chapter: 5,
        name_available: true,
        locations: vec![CanonEntityRef {
            id: "city-gate".into(),
            name: "暮城门".into(),
        }],
    });
    fixture
        .block_next_player_entry_context
        .store(true, Ordering::SeqCst);
    let handler = Arc::new(fixture.handler());
    let user_id = fixture.user_id;
    let novel_id = fixture.novel_id;
    let first_handler = handler.clone();
    let in_flight = tokio::spawn(async move {
        first_handler
            .get_player_entry(user_id, novel_id, None)
            .await
    });

    fixture.wait_for_player_entry_context().await;
    fixture.current_chapter.store(1, Ordering::SeqCst);
    fixture.player_entry_context_release.notify_one();

    let error = in_flight.await.unwrap().unwrap_err();
    assert!(matches!(error, NarrativeError::ReadingProgressBehindWorld));

    fixture.current_chapter.store(5, Ordering::SeqCst);
    let restored = handler
        .get_player_entry(user_id, novel_id, None)
        .await
        .unwrap();
    assert_eq!(restored.checkpoint_chapter, 5);
    assert_eq!(restored.locations[0].id, "city-gate");
}

#[tokio::test]
async fn world_turn_confirmation_reads_failed_and_reclaimed_status_without_side_effects() {
    let fixture = Arc::new(ToctouFixture::new(false));
    let context = fixture.entry_context(fixture.source_chapter, None);
    fixture
        .world_state
        .lock()
        .unwrap()
        .start_open_world(&context)
        .unwrap();
    let claim = WorldTurnClaim {
        id: Uuid::new_v4(),
        user_id: fixture.user_id,
        novel_id: fixture.novel_id,
        request_fingerprint: vec![7; 32],
        action: WorldAction {
            kind: WorldActionKind::PursueGoal,
            target_id: None,
            intent: "寻找城门附近的线索".into(),
        },
        resolution: None,
        expected_turn_number: 0,
        expected_source_chapter: None,
    };
    fixture
        .acquire_next_world_turn
        .store(true, Ordering::SeqCst);
    assert!(matches!(
        fixture.begin_turn(&claim).await.unwrap(),
        BeginWorldTurn::Acquired { attempt: 1, .. }
    ));
    assert!(fixture
        .fail_turn(claim.id, 1, "invalid_transition")
        .await
        .unwrap());
    let before = fixture.world_state.lock().unwrap().clone();
    let acquired = fixture.acquired_world_turn.lock().unwrap().clone();
    let failures = fixture.failed_turns.lock().unwrap().clone();
    let handler = fixture.handler();

    for _ in 0..2 {
        let confirmation = handler
            .confirm_world_turn(fixture.user_id, fixture.novel_id, claim.id)
            .await
            .unwrap();
        assert_eq!(confirmation.status, WorldTurnStatus::Failed);
        assert_eq!(confirmation.memory_projection_status, None);
        assert_eq!(
            serde_json::to_value(confirmation).unwrap(),
            serde_json::json!({ "turn_id": claim.id, "status": "failed" })
        );
    }
    assert_eq!(*fixture.world_state.lock().unwrap(), before);
    assert_eq!(*fixture.acquired_world_turn.lock().unwrap(), acquired);
    assert_eq!(*fixture.failed_turns.lock().unwrap(), failures);
    assert_eq!(fixture.begin_turn_calls.load(Ordering::SeqCst), 1);

    fixture
        .reclaim_acquired_world_turn
        .store(true, Ordering::SeqCst);
    assert!(matches!(
        fixture.begin_turn(&claim).await.unwrap(),
        BeginWorldTurn::Acquired { attempt: 2, .. }
    ));
    let confirmation = handler
        .confirm_world_turn(fixture.user_id, fixture.novel_id, claim.id)
        .await
        .unwrap();
    assert_eq!(confirmation.status, WorldTurnStatus::InProgress);
    assert_eq!(confirmation.memory_projection_status, None);
    assert_eq!(fixture.begin_turn_calls.load(Ordering::SeqCst), 2);
    assert_eq!(*fixture.world_state.lock().unwrap(), before);
    assert_eq!(fixture.complete_turn_calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.finish_projection_calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.agent_memory_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn world_turn_confirmation_is_scoped_and_missing_does_not_mean_failed() {
    let fixture = Arc::new(ToctouFixture::new(false));
    let turn_id = Uuid::new_v4();
    fixture
        .failed_turns
        .lock()
        .unwrap()
        .push((turn_id, 1, "invalid_transition".into()));
    let handler = fixture.handler();
    let before = fixture.world_state.lock().unwrap().clone();

    for (user_id, novel_id, requested_id) in [
        (fixture.other_user_id, fixture.novel_id, turn_id),
        (fixture.user_id, Uuid::new_v4(), turn_id),
        (fixture.user_id, fixture.novel_id, Uuid::new_v4()),
    ] {
        assert!(matches!(
            handler
                .confirm_world_turn(user_id, novel_id, requested_id)
                .await,
            Err(NarrativeError::NotFound)
        ));
    }
    fixture.self_identity.store(false, Ordering::SeqCst);
    assert!(matches!(
        handler
            .confirm_world_turn(fixture.user_id, fixture.novel_id, turn_id)
            .await,
        Err(NarrativeError::Conflict(_))
    ));
    assert_eq!(*fixture.world_state.lock().unwrap(), before);
    assert_eq!(fixture.begin_turn_calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.complete_turn_calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.finish_projection_calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.agent_memory_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn world_turn_confirmation_reports_projection_status_without_compensation() {
    let fixture = Arc::new(ToctouFixture::new(false));
    let (turn_id, _) = fixture.prepare_pending_witnessed_turn();
    let handler = fixture.handler();
    let before = fixture.world_state.lock().unwrap().clone();
    let completed = fixture.completed_world_turn.lock().unwrap().clone();

    for projection in [
        MemoryProjectionStatus::Pending,
        MemoryProjectionStatus::Saved,
        MemoryProjectionStatus::Skipped,
    ] {
        *fixture.memory_projection_status.lock().unwrap() = projection;
        let confirmation = handler
            .confirm_world_turn(fixture.user_id, fixture.novel_id, turn_id)
            .await
            .unwrap();
        assert_eq!(confirmation.status, WorldTurnStatus::Completed);
        assert_eq!(confirmation.memory_projection_status, Some(projection));
        assert_eq!(
            serde_json::to_value(confirmation).unwrap(),
            serde_json::json!({
                "turn_id": turn_id,
                "status": "completed",
                "memory_projection_status": projection,
            })
        );
        assert_eq!(
            *fixture.memory_projection_status.lock().unwrap(),
            projection
        );
    }
    assert_eq!(*fixture.world_state.lock().unwrap(), before);
    assert_eq!(*fixture.completed_world_turn.lock().unwrap(), completed);
    assert_eq!(fixture.begin_turn_calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.complete_turn_calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.finish_projection_calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.agent_memory_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn world_turn_confirmation_rechecks_identity_and_saved_progress_in_the_final_snapshot() {
    enum ProgressChange {
        SwitchIdentity,
        Rewind,
        Erasure,
    }
    for change in [
        ProgressChange::SwitchIdentity,
        ProgressChange::Rewind,
        ProgressChange::Erasure,
    ] {
        let fixture = Arc::new(ToctouFixture::new(false));
        let (turn_id, _) = fixture.prepare_pending_witnessed_turn();
        *fixture.memory_projection_status.lock().unwrap() = MemoryProjectionStatus::Saved;
        let before = fixture.world_state.lock().unwrap().clone();
        fixture
            .block_saved_progress_on_call
            .store(2, Ordering::SeqCst);
        let handler = fixture.handler();
        let user_id = fixture.user_id;
        let novel_id = fixture.novel_id;
        let in_flight =
            tokio::spawn(
                async move { handler.confirm_world_turn(user_id, novel_id, turn_id).await },
            );

        tokio::time::timeout(
            Duration::from_secs(2),
            fixture.progress_snapshot_entered.notified(),
        )
        .await
        .expect("confirmation must fence its response with a fresh progress snapshot");
        match change {
            ProgressChange::SwitchIdentity => fixture.self_identity.store(false, Ordering::SeqCst),
            ProgressChange::Rewind => fixture.current_chapter.store(1, Ordering::SeqCst),
            ProgressChange::Erasure => fixture.saved_progress_missing.store(true, Ordering::SeqCst),
        }
        fixture.progress_snapshot_release.notify_one();
        let error = in_flight.await.unwrap().unwrap_err();
        match change {
            ProgressChange::SwitchIdentity => assert!(matches!(error, NarrativeError::Conflict(_))),
            ProgressChange::Rewind => {
                assert!(matches!(error, NarrativeError::ReadingProgressBehindWorld))
            }
            ProgressChange::Erasure => {
                assert!(matches!(error, NarrativeError::NotFound));
                assert!(matches!(
                    fixture
                        .handler()
                        .confirm_world_turn(user_id, novel_id, turn_id)
                        .await,
                    Err(NarrativeError::NotFound)
                ));
            }
        }
        assert_eq!(fixture.progress_snapshot_calls.load(Ordering::SeqCst), 0);
        let expected_reads = if matches!(change, ProgressChange::Erasure) {
            3
        } else {
            2
        };
        assert_eq!(
            fixture.saved_progress_snapshot_calls.load(Ordering::SeqCst),
            expected_reads
        );
        assert_eq!(*fixture.world_state.lock().unwrap(), before);
        assert_eq!(
            *fixture.memory_projection_status.lock().unwrap(),
            MemoryProjectionStatus::Saved
        );
        assert_eq!(fixture.begin_turn_calls.load(Ordering::SeqCst), 0);
        assert_eq!(fixture.complete_turn_calls.load(Ordering::SeqCst), 0);
        assert_eq!(fixture.finish_projection_calls.load(Ordering::SeqCst), 0);
        assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
        assert_eq!(fixture.agent_memory_calls.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test]
async fn world_source_receipt_is_scoped_and_fenced_by_fresh_progress() {
    let fixture = Arc::new(ToctouFixture::with_started_world());
    let chapter = fixture.source_chapter;
    let handler = fixture.handler();
    let key = Uuid::new_v4();
    let user = fixture.user_id;
    let novel = fixture.novel_id;
    fixture.current_chapter.store(chapter + 1, Ordering::SeqCst);
    handler
        .advance_world_source(
            key,
            user,
            novel,
            WorldSourceCommand {
                expected_turn_number: 0,
                expected_source_chapter: chapter,
                target_chapter: chapter + 1,
            },
        )
        .await
        .unwrap();
    let state = fixture.world_state.lock().unwrap().clone();
    for (user, novel, key) in [
        (user, novel, Uuid::new_v4()),
        (fixture.other_user_id, novel, key),
        (user, Uuid::new_v4(), key),
    ] {
        assert!(matches!(
            handler.confirm_world_source(user, novel, key).await,
            Err(NarrativeError::NotFound)
        ));
    }
    assert_eq!(fixture.progress_snapshot_calls.load(Ordering::SeqCst), 0);
    fixture.current_chapter.store(chapter + 2, Ordering::SeqCst);
    let receipt = handler
        .confirm_world_source(user, novel, key)
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(receipt).unwrap(),
        serde_json::json!({
            "operation_id": key,
            "expected_turn_number": 0,
            "previous_source_chapter": chapter,
            "source_chapter": chapter + 1,
        }),
    );

    for rewind in [true, false] {
        let reads = fixture.saved_progress_snapshot_calls.load(Ordering::SeqCst);
        fixture
            .block_saved_progress_on_call
            .store(reads + 2, Ordering::SeqCst);
        let handler = fixture.handler();
        let in_flight =
            tokio::spawn(async move { handler.confirm_world_source(user, novel, key).await });
        tokio::time::timeout(
            Duration::from_secs(2),
            fixture.progress_snapshot_entered.notified(),
        )
        .await
        .expect("receipt must fence its response with fresh progress");
        if rewind {
            fixture.current_chapter.store(chapter, Ordering::SeqCst);
        } else {
            fixture.self_identity.store(false, Ordering::SeqCst);
        }
        fixture.progress_snapshot_release.notify_one();
        let error = in_flight.await.unwrap().unwrap_err();
        if rewind {
            assert!(matches!(error, NarrativeError::ReadingProgressBehindWorld));
            fixture.current_chapter.store(chapter + 1, Ordering::SeqCst);
        } else {
            assert!(matches!(error, NarrativeError::Conflict(_)));
        }
    }
    assert_eq!(*fixture.world_state.lock().unwrap(), state);
    assert_eq!(fixture.source_operations.lock().unwrap().len(), 1);
    assert_eq!(fixture.journal_calls.load(Ordering::SeqCst), 1);
    assert_eq!(fixture.begin_turn_calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.agent_memory_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn open_world_view_returns_not_found_when_the_world_is_missing_or_erased() {
    let fixture = Arc::new(ToctouFixture::new(false));
    let mut initial = fixture.world_state.lock().unwrap().clone();
    initial
        .start_open_world(&fixture.entry_context(fixture.source_chapter, None))
        .unwrap();
    let handler = fixture.handler();
    for reads in [vec![None], vec![Some(initial), None]] {
        fixture
            .world_state_read_sequence
            .lock()
            .unwrap()
            .extend(reads);
        assert!(matches!(
            handler
                .get_open_world(fixture.user_id, fixture.novel_id)
                .await,
            Err(NarrativeError::NotFound)
        ));
    }
    assert_eq!(fixture.journal_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn open_world_view_rechecks_progress_after_loading_the_journal() {
    let fixture = Arc::new(ToctouFixture::new(false));
    let entry_context = WorldEntryContext {
        series_setting: None,
        model_version: 1,
        checkpoint_chapter: 2,
        unlocked_through_chapter: 2,
        characters: vec![],
        locations: vec![],
        factions: vec![],
        hard_rules: vec![],
        dead_character_ids: vec![],
        threads: vec![],
        scheduled_events: vec![],
        character_goals: vec![],
    };
    fixture
        .world_state
        .lock()
        .unwrap()
        .start_open_world(&entry_context)
        .unwrap();
    let durable_state = fixture.world_state.lock().unwrap().clone();
    fixture.block_next_journal.store(true, Ordering::SeqCst);
    let handler = Arc::new(fixture.handler());
    let user_id = fixture.user_id;
    let novel_id = fixture.novel_id;
    let first_handler = handler.clone();
    let in_flight =
        tokio::spawn(async move { first_handler.get_open_world(user_id, novel_id).await });

    fixture.wait_for_journal().await;
    fixture.current_chapter.store(1, Ordering::SeqCst);
    fixture.journal_release.notify_one();

    let error = in_flight.await.unwrap().unwrap_err();
    assert!(matches!(error, NarrativeError::ReadingProgressBehindWorld));
    assert_eq!(*fixture.world_state.lock().unwrap(), durable_state);

    fixture.current_chapter.store(2, Ordering::SeqCst);
    let restored = handler.get_open_world(user_id, novel_id).await.unwrap();

    assert_eq!(fixture.journal_calls.load(Ordering::SeqCst), 2);
    assert_eq!(restored.world_state, durable_state);
    assert_eq!(restored.session.entry_context, entry_context);
}

#[tokio::test]
async fn open_world_view_does_not_mix_a_future_journal_with_an_older_state_snapshot() {
    let fixture = Arc::new(ToctouFixture::new(false));
    let entry_context = WorldEntryContext {
        series_setting: None,
        model_version: 1,
        checkpoint_chapter: 2,
        unlocked_through_chapter: 2,
        characters: vec![],
        locations: vec![],
        factions: vec![],
        hard_rules: vec![],
        dead_character_ids: vec![],
        threads: vec![],
        scheduled_events: vec![],
        character_goals: vec![],
    };
    {
        let mut state = fixture.world_state.lock().unwrap();
        state.start_open_world(&entry_context).unwrap();
        let mut session = state.open_world().unwrap().unwrap();
        session.turn_number = 1;
        session.world_time = 1;
        state.state["open_world"] = serde_json::to_value(session).unwrap();
    }
    fixture
        .journal
        .lock()
        .unwrap()
        .push(ToctouFixture::journal_entry(1));
    fixture.block_next_journal.store(true, Ordering::SeqCst);

    let handler = Arc::new(fixture.handler());
    let user_id = fixture.user_id;
    let novel_id = fixture.novel_id;
    let first_handler = handler.clone();
    let in_flight =
        tokio::spawn(async move { first_handler.get_open_world(user_id, novel_id).await });

    fixture.wait_for_journal().await;
    fixture
        .journal
        .lock()
        .unwrap()
        .push(ToctouFixture::journal_entry(2));
    fixture.journal_release.notify_one();

    let view = in_flight.await.unwrap().unwrap();
    assert_eq!(view.session.turn_number, 1);
    assert_eq!(
        view.journal
            .iter()
            .map(|entry| entry.turn_number)
            .collect::<Vec<_>>(),
        vec![1]
    );
}

#[tokio::test]
async fn open_world_view_recovers_a_context_valid_active_turn_only() {
    let fixture = Arc::new(ToctouFixture::with_started_world());
    let handler = fixture.handler();
    let user = fixture.user_id;
    let novel = fixture.novel_id;
    let chapter = fixture.source_chapter;
    let valid_action = WorldAction {
        kind: WorldActionKind::PursueGoal,
        target_id: None,
        intent: "寻找下一步线索".into(),
    };
    let invalid_action = WorldAction {
        kind: WorldActionKind::Travel,
        target_id: Some("unknown-place".into()),
        intent: "越过未验证目标".into(),
    };

    let next_chapter = chapter + 1;
    for (source, turn_number, wrong_chapter, allows_missing_chapter) in [
        (chapter, 0, next_chapter, true),
        (chapter, 1, next_chapter, true),
        (next_chapter, 1, chapter, false),
    ] {
        *fixture.recoverable_turn.lock().unwrap() = None;
        if source == chapter && turn_number == 1 {
            let mut state = fixture.world_state.lock().unwrap();
            *state = ToctouFixture::with_turn_number(state.clone(), turn_number);
            fixture
                .journal
                .lock()
                .unwrap()
                .push(ToctouFixture::journal_entry(turn_number));
        }
        if source != chapter {
            fixture.current_chapter.store(source, Ordering::SeqCst);
            handler
                .advance_world_source(
                    Uuid::from_u128(1),
                    user,
                    novel,
                    WorldSourceCommand {
                        expected_turn_number: 1,
                        expected_source_chapter: chapter,
                        target_chapter: source,
                    },
                )
                .await
                .unwrap();
        }
        for expected_turn_number in 0..=2 {
            for (expected_source_chapter, chapter_matches) in [
                (None, allows_missing_chapter),
                (Some(source), true),
                (Some(wrong_chapter), false),
            ] {
                for (action, legal) in [(&valid_action, true), (&invalid_action, false)] {
                    let claim = RecoverableWorldTurn {
                        turn_id: Uuid::from_u128(2),
                        action: action.clone(),
                        expected_turn_number,
                        expected_source_chapter,
                    };
                    *fixture.recoverable_turn.lock().unwrap() = Some(claim.clone());
                    let view = handler.get_open_world(user, novel).await.unwrap();
                    let expected =
                        (expected_turn_number == turn_number && chapter_matches && legal)
                            .then_some(claim);
                    let case = (
                        source,
                        turn_number,
                        expected_turn_number,
                        expected_source_chapter,
                        action,
                    );
                    assert_eq!(view.recoverable_turn, expected, "recovery for {case:?}");

                    let wire = expected.map(|turn| {
                        let mut fields = serde_json::json!({
                            "turn_id": turn.turn_id,
                            "action": turn.action,
                            "expected_turn_number": turn.expected_turn_number,
                        });
                        if let Some(chapter) = turn.expected_source_chapter {
                            fields["expected_source_chapter"] = serde_json::json!(chapter);
                        }
                        fields
                    });
                    let serialized = serde_json::to_value(view).unwrap();
                    assert_eq!(
                        serialized.get("recoverable_turn"),
                        wire.as_ref(),
                        "wire for {case:?}"
                    );
                }
            }
        }
    }
}

#[tokio::test]
async fn open_world_view_retries_when_a_turn_completes_between_reads() {
    let fixture = Arc::new(ToctouFixture::with_started_world());
    fixture.block_next_journal.store(true, Ordering::SeqCst);
    let handler = Arc::new(fixture.handler());
    let reader = handler.clone();
    let user_id = fixture.user_id;
    let novel_id = fixture.novel_id;
    let in_flight = tokio::spawn(async move { reader.get_open_world(user_id, novel_id).await });

    fixture.wait_for_journal().await;
    let next = ToctouFixture::with_turn_number(fixture.world_state.lock().unwrap().clone(), 1);
    *fixture.world_state.lock().unwrap() = next;
    fixture
        .journal
        .lock()
        .unwrap()
        .push(ToctouFixture::journal_entry(1));
    fixture.journal_release.notify_one();

    let view = in_flight.await.unwrap().unwrap();
    assert_eq!(view.session.turn_number, 1);
    assert_eq!(
        view.journal
            .iter()
            .map(|entry| entry.turn_number)
            .collect::<Vec<_>>(),
        vec![1]
    );
    assert_eq!(fixture.journal_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn open_world_view_fails_closed_after_repeated_state_drift() {
    let fixture = Arc::new(ToctouFixture::with_started_world());
    let initial = fixture.world_state.lock().unwrap().clone();
    fixture.world_state_read_sequence.lock().unwrap().extend([
        Some(initial.clone()),
        Some(ToctouFixture::with_turn_number(initial.clone(), 1)),
        Some(ToctouFixture::with_turn_number(initial, 2)),
    ]);

    let error = fixture
        .handler()
        .get_open_world(fixture.user_id, fixture.novel_id)
        .await
        .unwrap_err();
    assert!(matches!(error, NarrativeError::Conflict(_)));
    assert_eq!(fixture.journal_calls.load(Ordering::SeqCst), 2);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TurnRejection {
    UnknownTarget,
    DeadTarget,
    PendingProjection,
    StaleRevision,
    ChoiceConflictAtBegin,
    InconsistentCheckpoint,
    InvalidTransition,
    ChoiceConflictAtCommit,
}

async fn check_rejected_world_turn(first: TurnRejection, later: Option<TurnRejection>) {
    use Ordering::SeqCst;
    use TurnRejection::*;

    let case = (first, later);
    let fixture = Arc::new(match first {
        UnknownTarget | DeadTarget => ToctouFixture::new(false),
        InconsistentCheckpoint => ToctouFixture::at_chapter(false, 1),
        _ => ToctouFixture::with_started_world(),
    });
    let mut action = WorldAction {
        kind: WorldActionKind::PursueGoal,
        target_id: None,
        intent: match first {
            UnknownTarget | DeadTarget => "不应越过已提交角色边界",
            PendingProjection => "继续寻找信使",
            StaleRevision => "旧标签页仍停留在先前世界版本",
            ChoiceConflictAtBegin => "不应进入 provider",
            InconsistentCheckpoint => "继续第一章的旅程",
            InvalidTransition => "验证模型输出仍受服务器 schema 约束",
            ChoiceConflictAtCommit => "该回合会在提交边界发现旧选择",
        }
        .into(),
    };
    if matches!(first, UnknownTarget | DeadTarget) {
        let known_character = Uuid::new_v4();
        let mut entry = fixture.entry_context(fixture.source_chapter, Some(known_character));
        let target = if first == DeadTarget {
            entry.dead_character_ids.push(known_character);
            known_character
        } else {
            Uuid::new_v4()
        };
        fixture
            .world_state
            .lock()
            .unwrap()
            .start_open_world(&entry)
            .unwrap();
        action.kind = WorldActionKind::Converse;
        action.target_id = Some(target.to_string());
    }
    if first == InconsistentCheckpoint {
        let entry = fixture.entry_context(1, None);
        let mut world = fixture.world_state.lock().unwrap();
        world.start_open_world(&entry).unwrap();
        world.state["choices"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "node_id": Uuid::new_v4(),
                "chapter": 2,
                "choice_index": 0,
                "choice": "来自不一致旧前缀的未来选择",
                "consequence": "不应成为第一章旅程事实",
            }));
        fixture.current_chapter.store(2, SeqCst);
    }

    fixture
        .world_turn_in_progress
        .store(first == PendingProjection, SeqCst);
    fixture
        .world_turn_stale
        .store(first == StaleRevision, SeqCst);
    fixture
        .begin_turn_timeline_conflict
        .store(first == ChoiceConflictAtBegin, SeqCst);
    fixture.acquire_next_world_turn.store(
        !matches!(
            first,
            PendingProjection | StaleRevision | ChoiceConflictAtBegin
        ),
        SeqCst,
    );
    let armed = [Some(first), later];
    fixture
        .invalid_world_transition
        .store(armed.contains(&Some(InvalidTransition)), SeqCst);
    fixture
        .complete_turn_timeline_conflict
        .store(armed.contains(&Some(ChoiceConflictAtCommit)), SeqCst);

    let revision = if first == StaleRevision { 7 } else { 0 };
    let before = fixture.world_state.lock().unwrap().clone();
    let turn_id = Uuid::new_v4();
    let handler = fixture.handler();
    let user_id = fixture.user_id;
    let novel_id = fixture.novel_id;
    let submit = async move {
        handler
            .submit_world_turn(turn_id, user_id, novel_id, revision, action)
            .await
    };
    let result = match first {
        ChoiceConflictAtCommit => {
            let in_flight = tokio::spawn(submit);
            fixture.release_provider().await;
            in_flight.await.unwrap()
        }
        InvalidTransition => {
            fixture.provider_release.notify_one();
            submit.await
        }
        _ => tokio::select! {
            result = submit => result,
            _ = fixture.provider_entered.notified() => panic!("{case:?}: early rejection reached the provider"),
        },
    };
    let Err(error) = result else {
        panic!("{case:?}: rejected action returned a world");
    };
    assert!(
        match (&error, first) {
            (NarrativeError::Validation(message), UnknownTarget | DeadTarget) => {
                message.ends_with("character target is unknown or dead")
            }
            (
                NarrativeError::TurnInProgress {
                    retry_after_seconds: 1,
                },
                PendingProjection,
            ) => true,
            (NarrativeError::Conflict(message), StaleRevision) => {
                message == "World state advanced; reload before submitting this action"
            }
            (NarrativeError::Conflict(message), ChoiceConflictAtBegin | ChoiceConflictAtCommit) => {
                message == "durable branch choices do not match the world-state projection"
            }
            (NarrativeError::Conflict(message), InconsistentCheckpoint) => {
                message == "world entry checkpoint precedes a committed branch choice"
            }
            (NarrativeError::Llm(error), InvalidTransition) => {
                error
                    .to_string()
                    .ends_with("world event actors do not match selected characters")
            }
            _ => false,
        },
        "{case:?}: unexpected rejection {error:?}"
    );

    let (journal_calls, provider_calls, commit_calls, failure_code) = match first {
        PendingProjection | StaleRevision | ChoiceConflictAtBegin => (0, 0, 0, None),
        UnknownTarget | DeadTarget | InconsistentCheckpoint => (0, 0, 0, Some("validation_error")),
        InvalidTransition => (1, 1, 0, Some("invalid_transition")),
        ChoiceConflictAtCommit => (1, 1, 1, Some("commit_error")),
    };
    let failures = failure_code
        .into_iter()
        .map(|code| (turn_id, 1, code.to_owned()))
        .collect::<Vec<_>>();
    assert_eq!(*fixture.failed_turns.lock().unwrap(), failures, "{case:?}");
    assert_eq!(
        (
            fixture.journal_calls.load(SeqCst),
            fixture.provider_calls.load(SeqCst),
            fixture.complete_turn_calls.load(SeqCst),
        ),
        (journal_calls, provider_calls, commit_calls),
        "{case:?}"
    );
    assert_eq!(fixture.begin_turn_calls.load(SeqCst), 1, "{case:?}");
    assert_eq!(
        fixture.last_expected_turn_number.load(SeqCst),
        revision,
        "{case:?}"
    );
    assert_eq!(*fixture.world_state.lock().unwrap(), before, "{case:?}");
    assert!(
        fixture.completed_world_turn.lock().unwrap().is_none(),
        "{case:?}"
    );
    assert_eq!(fixture.agent_memory_calls.load(SeqCst), 0, "{case:?}");
    assert_eq!(fixture.finish_projection_calls.load(SeqCst), 0, "{case:?}");
}

#[tokio::test]
async fn world_turn_stops_at_first_rejection() {
    use TurnRejection::*;

    for first in [
        UnknownTarget,
        DeadTarget,
        PendingProjection,
        ChoiceConflictAtBegin,
        InconsistentCheckpoint,
    ] {
        for later in [None, Some(InvalidTransition), Some(ChoiceConflictAtCommit)] {
            check_rejected_world_turn(first, later).await;
        }
    }
    for later in [None, Some(ChoiceConflictAtCommit)] {
        check_rejected_world_turn(InvalidTransition, later).await;
    }
    check_rejected_world_turn(ChoiceConflictAtCommit, None).await;
}

#[tokio::test]
async fn client_world_revision_is_the_claim_and_stale_requests_stop_before_provider() {
    use TurnRejection::*;

    for later in [None, Some(InvalidTransition), Some(ChoiceConflictAtCommit)] {
        check_rejected_world_turn(StaleRevision, later).await;
    }
}

#[tokio::test]
async fn post_commit_identity_flip_is_outcome_unknown_and_same_key_replays() {
    let fixture = Arc::new(ToctouFixture::with_started_world());
    let turn_id = Uuid::new_v4();
    let action = WorldAction {
        kind: WorldActionKind::PursueGoal,
        target_id: None,
        intent: "寻找失踪的信使".into(),
    };
    let transition = WorldTurnTransition {
        schema_version: 1,
        prompt_version: "world-turn-v2".into(),
        canon_model_version: 1,
        canonical_checkpoint_chapter: fixture.source_chapter,
        rendered_narrative: "你留在城内追查线索，守卫的脚步声逐渐逼近。".into(),
        events: vec![TransitionEvent {
            summary: "玩家继续追查失踪的信使".into(),
            actor_character_ids: vec![],
            location_id: None,
        }],
        relationship_changes: vec![],
        location_changes: vec![],
        thread_changes: vec![],
        player_location_id: None,
        inventory_additions: vec![],
        inventory_removals: vec![],
        knowledge_discoveries: vec![],
        faction_changes: vec![],
        attribute_changes: vec![],
        canonical_event_change: None,
    };
    let entry_context = fixture.entry_context(fixture.source_chapter, None);
    let mut committed_state = fixture.world_state.lock().unwrap().clone();
    committed_state
        .apply_world_turn(turn_id, &action, &transition, &entry_context)
        .unwrap();
    *fixture.completed_world_turn.lock().unwrap() = Some(WorldTurnResult {
        turn_id,
        action: action.clone(),
        resolution: None,
        transition,
        world_state: committed_state,
    });
    fixture
        .acquire_next_world_turn
        .store(true, Ordering::SeqCst);
    fixture
        .block_next_complete_turn
        .store(true, Ordering::SeqCst);

    let handler = Arc::new(fixture.handler());
    let user_id = fixture.user_id;
    let novel_id = fixture.novel_id;
    let first_handler = handler.clone();
    let first_action = action.clone();
    let first = tokio::spawn(async move {
        first_handler
            .submit_world_turn(turn_id, user_id, novel_id, 0, first_action)
            .await
    });

    fixture.wait_for_provider().await;
    fixture.provider_release.notify_one();
    fixture.wait_for_complete_turn().await;
    fixture.self_identity.store(false, Ordering::SeqCst);
    fixture.complete_turn_release.notify_one();

    assert!(matches!(
        first.await.unwrap(),
        Err(NarrativeError::TurnOutcomeUnknown)
    ));
    assert_eq!(
        *fixture.memory_projection_status.lock().unwrap(),
        MemoryProjectionStatus::Pending
    );
    assert_eq!(fixture.finish_projection_calls.load(Ordering::SeqCst), 0);

    assert!(matches!(
        handler
            .submit_world_turn(turn_id, user_id, novel_id, 0, action.clone())
            .await,
        Err(NarrativeError::TurnOutcomeUnknown)
    ));
    assert_eq!(fixture.begin_turn_calls.load(Ordering::SeqCst), 1);
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 1);

    fixture.self_identity.store(true, Ordering::SeqCst);
    let replay = handler
        .submit_world_turn(turn_id, user_id, novel_id, 0, action)
        .await
        .unwrap();
    assert_eq!(
        replay.memory_projection_status,
        MemoryProjectionStatus::Skipped
    );
    assert_eq!(fixture.begin_turn_calls.load(Ordering::SeqCst), 2);
    assert_eq!(fixture.complete_turn_calls.load(Ordering::SeqCst), 1);
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn pending_projection_stays_pending_if_progress_rewinds_before_acknowledgement() {
    let fixture = Arc::new(ToctouFixture::new(false));
    let entry_context = WorldEntryContext {
        series_setting: None,
        model_version: 1,
        checkpoint_chapter: 2,
        unlocked_through_chapter: 2,
        characters: vec![],
        locations: vec![],
        factions: vec![],
        hard_rules: vec![],
        dead_character_ids: vec![],
        threads: vec![],
        scheduled_events: vec![],
        character_goals: vec![],
    };
    fixture
        .world_state
        .lock()
        .unwrap()
        .start_open_world(&entry_context)
        .unwrap();
    let turn_id = Uuid::new_v4();
    let action = WorldAction {
        kind: WorldActionKind::PursueGoal,
        target_id: None,
        intent: "寻找失踪的信使".into(),
    };
    *fixture.completed_world_turn.lock().unwrap() = Some(WorldTurnResult {
        turn_id,
        action: action.clone(),
        resolution: None,
        transition: WorldTurnTransition {
            schema_version: 1,
            prompt_version: "world-turn-v2".into(),
            canon_model_version: 1,
            canonical_checkpoint_chapter: 2,
            rendered_narrative: "已提交但尚未确认记忆投影。".into(),
            events: vec![],
            relationship_changes: vec![],
            location_changes: vec![],
            thread_changes: vec![],
            player_location_id: None,
            inventory_additions: vec![],
            inventory_removals: vec![],
            knowledge_discoveries: vec![],
            faction_changes: vec![],
            attribute_changes: vec![],
            canonical_event_change: None,
        },
        world_state: fixture.world_state.lock().unwrap().clone(),
    });
    fixture
        .block_next_character_list
        .store(true, Ordering::SeqCst);

    let handler = Arc::new(fixture.handler());
    let user_id = fixture.user_id;
    let novel_id = fixture.novel_id;
    let first_handler = handler.clone();
    let first_action = action.clone();
    let in_flight = tokio::spawn(async move {
        first_handler
            .submit_world_turn(turn_id, user_id, novel_id, 0, first_action)
            .await
    });

    fixture.wait_for_character_list().await;
    fixture.current_chapter.store(1, Ordering::SeqCst);
    fixture.character_list_release.notify_one();

    let error = in_flight.await.unwrap().unwrap_err();
    assert!(matches!(error, NarrativeError::ReadingProgressBehindWorld));
    assert_eq!(
        *fixture.memory_projection_status.lock().unwrap(),
        MemoryProjectionStatus::Pending
    );
    assert_eq!(fixture.finish_projection_calls.load(Ordering::SeqCst), 0);

    assert_eq!(
        handler
            .reconcile_pending_memory_projections_once(&running())
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        *fixture.memory_projection_status.lock().unwrap(),
        MemoryProjectionStatus::Pending
    );

    fixture.current_chapter.store(2, Ordering::SeqCst);
    assert_eq!(
        handler
            .reconcile_pending_memory_projections_once(&running())
            .await
            .unwrap(),
        1
    );
    let replay = handler
        .submit_world_turn(turn_id, user_id, novel_id, 0, action)
        .await
        .unwrap();

    assert_eq!(
        replay.memory_projection_status,
        MemoryProjectionStatus::Skipped
    );
    assert_eq!(
        *fixture.memory_projection_status.lock().unwrap(),
        MemoryProjectionStatus::Skipped
    );
    assert_eq!(fixture.begin_turn_calls.load(Ordering::SeqCst), 2);
    assert_eq!(fixture.finish_projection_calls.load(Ordering::SeqCst), 1);
    assert_eq!(fixture.complete_turn_calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn rewound_exact_replay_stops_before_agent_for_a_witnessed_turn() {
    let fixture = Arc::new(ToctouFixture::new(false));
    let (turn_id, action) = fixture.prepare_pending_witnessed_turn();
    fixture.current_chapter.store(1, Ordering::SeqCst);
    let error = fixture
        .handler()
        .submit_world_turn(turn_id, fixture.user_id, fixture.novel_id, 0, action)
        .await
        .unwrap_err();

    assert!(matches!(error, NarrativeError::ReadingProgressBehindWorld));
    assert_eq!(fixture.agent_memory_calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.begin_turn_calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.finish_projection_calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        *fixture.memory_projection_status.lock().unwrap(),
        MemoryProjectionStatus::Pending
    );
}

#[tokio::test]
async fn pending_projection_recovers_after_agent_returns_without_replaying_the_turn() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Scan {
        IdentityLost,
        Rewound,
        AgentUnavailable,
        AckLost,
        Ready,
    }
    use MemoryProjectionStatus::{Pending, Saved};
    use Ordering::SeqCst;
    use Scan::*;

    let states = [IdentityLost, Rewound, AgentUnavailable, AckLost, Ready];
    let schedules = states.into_iter().flat_map(|first| {
        states
            .into_iter()
            .flat_map(move |second| states.map(|third| [first, second, third, Ready, Ready]))
    });
    for schedule in schedules {
        let fixture = Arc::new(ToctouFixture::new(false));
        let (turn_id, _) = fixture.prepare_pending_witnessed_turn();
        let handler = fixture.handler();
        let journey_namespace = Uuid::from_u128(0x4d5f_215d_111c_5f25_8614_71e8_5f8a_3e63);
        let expected_fact = [Uuid::new_v5(&journey_namespace, turn_id.as_bytes())];
        let mut facts: &[Uuid] = &[];
        let mut attempts = 0;
        let mut saved = false;
        for (pass, state) in schedule.into_iter().enumerate() {
            let prefix = &schedule[..=pass];
            let chapter = if state == Rewound {
                1
            } else {
                fixture.source_chapter
            };
            fixture.current_chapter.store(chapter, SeqCst);
            fixture.self_identity.store(state != IdentityLost, SeqCst);
            fixture
                .agent_memory_available
                .store(state != AgentUnavailable, SeqCst);
            fixture
                .lose_agent_memory_ack
                .store(state == AckLost, SeqCst);

            let reconciled = !saved && state == Ready;
            attempts += match (saved, state) {
                (false, AgentUnavailable | AckLost) => 3,
                (false, Ready) => 1,
                _ => 0,
            };
            if !saved && matches!(state, AckLost | Ready) {
                facts = &expected_fact;
            }
            saved |= reconciled;

            let actual = handler
                .reconcile_pending_memory_projections_once(&running())
                .await
                .unwrap();
            let agent_calls = fixture.agent_memory_calls.load(SeqCst);
            let finishes = fixture.finish_projection_calls.load(SeqCst);
            assert_eq!(
                (actual, agent_calls, finishes),
                (usize::from(reconciled), attempts, usize::from(saved)),
                "reconciled turns, Agent calls, and projection finishes after {prefix:?}",
            );
            let status = *fixture.memory_projection_status.lock().unwrap();
            let ids = fixture.saved_memory_ids.lock().unwrap();
            assert_eq!(
                (status, ids.as_slice()),
                (if saved { Saved } else { Pending }, facts),
                "projection status and fact IDs after {prefix:?}",
            );
            assert_eq!(fixture.begin_turn_calls.load(SeqCst), 0);
            assert_eq!(fixture.complete_turn_calls.load(SeqCst), 0);
            assert_eq!(fixture.provider_calls.load(SeqCst), 0);
        }
    }
}

#[tokio::test]
async fn lost_fact_ack_then_partial_progress_skips_projection_without_recommitting() {
    let fixture = Arc::new(ToctouFixture::new(false));
    let character_id = Uuid::new_v4();
    *fixture.characters.lock().unwrap() = vec![CharacterBrief {
        id: character_id,
        role: "protagonist".into(),
        first_appearance_chapter: Some(1),
    }];
    let source = fixture.source_chapter;
    let final_chapter = source + 1;
    fixture
        .available_chapters
        .lock()
        .unwrap()
        .push(final_chapter);
    fixture
        .current_chapter
        .store(final_chapter, Ordering::SeqCst);
    let mut entry = fixture.entry_context(source, Some(character_id));
    entry
        .character_goals
        .push(crate::domain::entities::world_session::CharacterGoalRef {
            id: "guard-the-gate".into(),
            character_id,
            description: "守住城门".into(),
            source_chapters: vec![source],
        });
    fixture
        .world_state
        .lock()
        .unwrap()
        .start_open_world(&entry)
        .unwrap();
    fixture
        .acquire_next_world_turn
        .store(true, Ordering::SeqCst);
    fixture.lose_agent_memory_ack.store(true, Ordering::SeqCst);

    let handler = fixture.handler();
    let turn_id = Uuid::new_v4();
    let action = WorldAction {
        kind: WorldActionKind::Converse,
        target_id: Some(character_id.to_string()),
        intent: "向守门人确认城门发生了什么".into(),
    };
    let (first, ()) = tokio::join!(
        handler.submit_world_turn(
            turn_id,
            fixture.user_id,
            fixture.novel_id,
            0,
            action.clone()
        ),
        fixture.release_provider(),
    );
    assert!(
        matches!(first, Err(NarrativeError::TurnOutcomeUnknown)),
        "initial submission must reach the lost fact acknowledgement: {first:?}",
    );
    assert_eq!(fixture.complete_turn_calls.load(Ordering::SeqCst), 1);
    assert_eq!(fixture.agent_memory_calls.load(Ordering::SeqCst), 3);
    assert_eq!(fixture.finish_projection_calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        *fixture.memory_projection_status.lock().unwrap(),
        MemoryProjectionStatus::Pending
    );
    let only_fact = vec![journey_memory_id(turn_id)];
    assert_eq!(*fixture.saved_memory_ids.lock().unwrap(), only_fact);
    let committed = fixture.world_state.lock().unwrap().clone();
    assert_eq!(committed.open_world().unwrap().unwrap().turn_number, 1);
    assert_eq!(committed.source_chapter_high_water().unwrap(), Some(source));

    fixture.current_chapter.store(source, Ordering::SeqCst);
    // Novel omits the role at partial progress and Narrative decodes it as empty.
    fixture.characters.lock().unwrap()[0].role.clear();
    fixture.lose_agent_memory_ack.store(false, Ordering::SeqCst);

    assert_eq!(
        handler
            .reconcile_pending_memory_projections_once(&running())
            .await
            .unwrap(),
        1
    );
    let replay = handler
        .submit_world_turn(turn_id, fixture.user_id, fixture.novel_id, 0, action)
        .await
        .unwrap();
    assert_eq!(replay.result.turn_id, turn_id);
    assert_eq!(replay.result.world_state, committed);
    assert_eq!(
        replay.memory_projection_status,
        MemoryProjectionStatus::Skipped
    );
    assert_eq!(
        handler
            .reconcile_pending_memory_projections_once(&running())
            .await
            .unwrap(),
        0
    );
    assert_eq!(*fixture.saved_memory_ids.lock().unwrap(), only_fact);
    assert_eq!(*fixture.world_state.lock().unwrap(), committed);
    assert_eq!(fixture.begin_turn_calls.load(Ordering::SeqCst), 2);
    assert_eq!(fixture.complete_turn_calls.load(Ordering::SeqCst), 1);
    assert_eq!(fixture.agent_memory_calls.load(Ordering::SeqCst), 3);
    assert_eq!(fixture.finish_projection_calls.load(Ordering::SeqCst), 1);
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn projection_stays_pending_when_progress_rewinds_during_agent_write() {
    let fixture = Arc::new(ToctouFixture::new(false));
    let (turn_id, _) = fixture.prepare_pending_witnessed_turn();
    fixture
        .block_next_agent_memory
        .store(true, Ordering::SeqCst);
    let handler = Arc::new(fixture.handler());
    let recovery_handler = handler.clone();
    let recovery = tokio::spawn(async move {
        recovery_handler
            .reconcile_pending_memory_projections_once(&running())
            .await
    });

    fixture.wait_for_agent_memory().await;
    fixture.current_chapter.store(1, Ordering::SeqCst);
    fixture.agent_memory_release.notify_one();
    assert_eq!(recovery.await.unwrap().unwrap(), 0);
    assert_eq!(
        *fixture.memory_projection_status.lock().unwrap(),
        MemoryProjectionStatus::Pending
    );
    assert_eq!(fixture.finish_projection_calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        *fixture.saved_memory_ids.lock().unwrap(),
        vec![journey_memory_id(turn_id)]
    );

    fixture
        .current_chapter
        .store(fixture.source_chapter, Ordering::SeqCst);
    assert_eq!(
        handler
            .reconcile_pending_memory_projections_once(&running())
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        *fixture.memory_projection_status.lock().unwrap(),
        MemoryProjectionStatus::Saved
    );
    assert_eq!(fixture.agent_memory_calls.load(Ordering::SeqCst), 2);
    assert_eq!(fixture.saved_memory_ids.lock().unwrap().len(), 1);
    assert_eq!(fixture.complete_turn_calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn projection_rechecks_identity_and_chapter_in_one_post_agent_snapshot() {
    let fixture = Arc::new(ToctouFixture::new(false));
    let (turn_id, _) = fixture.prepare_pending_witnessed_turn();
    fixture
        .block_progress_snapshot_on_call
        .store(2, Ordering::SeqCst);
    let handler = Arc::new(fixture.handler());
    let recovery_handler = handler.clone();
    let recovery = tokio::spawn(async move {
        recovery_handler
            .reconcile_pending_memory_projections_once(&running())
            .await
    });

    fixture.progress_snapshot_entered.notified().await;
    assert_eq!(fixture.agent_memory_calls.load(Ordering::SeqCst), 1);
    fixture.current_chapter.store(1, Ordering::SeqCst);
    fixture.progress_snapshot_release.notify_one();

    assert_eq!(recovery.await.unwrap().unwrap(), 0);
    assert_eq!(fixture.progress_snapshot_calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        *fixture.memory_projection_status.lock().unwrap(),
        MemoryProjectionStatus::Pending
    );
    assert_eq!(fixture.finish_projection_calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        *fixture.saved_memory_ids.lock().unwrap(),
        vec![journey_memory_id(turn_id)]
    );

    fixture
        .current_chapter
        .store(fixture.source_chapter, Ordering::SeqCst);
    fixture
        .block_progress_snapshot_on_call
        .store(0, Ordering::SeqCst);
    assert_eq!(
        handler
            .reconcile_pending_memory_projections_once(&running())
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        *fixture.memory_projection_status.lock().unwrap(),
        MemoryProjectionStatus::Saved
    );
    assert_eq!(fixture.saved_memory_ids.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn autonomous_projection_and_exact_replay_race_idempotently() {
    let fixture = Arc::new(ToctouFixture::new(false));
    let (turn_id, action) = fixture.prepare_pending_witnessed_turn();
    fixture
        .block_next_agent_memory
        .store(true, Ordering::SeqCst);
    let handler = Arc::new(fixture.handler());
    let recovery_handler = handler.clone();
    let recovery = tokio::spawn(async move {
        recovery_handler
            .reconcile_pending_memory_projections_once(&running())
            .await
    });

    fixture.wait_for_agent_memory().await;
    let replay = handler
        .submit_world_turn(turn_id, fixture.user_id, fixture.novel_id, 0, action)
        .await
        .unwrap();
    assert_eq!(
        replay.memory_projection_status,
        MemoryProjectionStatus::Saved
    );
    fixture.agent_memory_release.notify_one();
    assert_eq!(recovery.await.unwrap().unwrap(), 1);

    assert_eq!(
        *fixture.memory_projection_status.lock().unwrap(),
        MemoryProjectionStatus::Saved
    );
    assert_eq!(fixture.agent_memory_calls.load(Ordering::SeqCst), 2);
    assert_eq!(fixture.finish_projection_calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        *fixture.saved_memory_ids.lock().unwrap(),
        vec![journey_memory_id(turn_id)]
    );
    assert_eq!(fixture.begin_turn_calls.load(Ordering::SeqCst), 1);
    assert_eq!(fixture.complete_turn_calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
}

/// A stop receiver whose sender lives for the whole test binary.
fn running() -> watch::Receiver<bool> {
    static RUNNING: std::sync::OnceLock<watch::Sender<bool>> = std::sync::OnceLock::new();
    RUNNING.get_or_init(|| watch::channel(false).0).subscribe()
}

async fn assert_projection_recovery_stops(worker: tokio::task::JoinHandle<()>) {
    tokio::time::timeout(Duration::from_secs(600), worker)
        .await
        .expect("memory projection recovery did not stop")
        .unwrap();
}

async fn assert_projection_recovery_stops_after_ticks(close: bool) {
    for ticks in [1, 3, 4] {
        let fixture = Arc::new(ToctouFixture::new(false));
        let (stop, stopped) = watch::channel(false);
        let worker = Arc::new(fixture.handler()).spawn_memory_projection_recovery(stopped);
        for tick in 1..=ticks {
            let delay = if tick == 1 { 1 } else { 30 };
            tokio::time::sleep(Duration::from_secs(delay)).await;
            assert_eq!(fixture.rotate_projection_calls.load(Ordering::SeqCst), tick);
        }

        let _sender = if close {
            drop(stop);
            None
        } else {
            stop.send(true).unwrap();
            Some(stop)
        };
        assert_projection_recovery_stops(worker).await;
        assert_eq!(
            fixture.rotate_projection_calls.load(Ordering::SeqCst),
            ticks
        );
    }
}

#[tokio::test(start_paused = true)]
async fn projection_recovery_stops_after_the_signal() {
    assert_projection_recovery_stops_after_ticks(false).await;
}

#[tokio::test(start_paused = true)]
async fn projection_recovery_with_a_signalled_receiver_starts_no_pass() {
    let fixture = Arc::new(ToctouFixture::new(false));
    let (stop, stopped) = watch::channel(false);
    stop.send(true).unwrap();
    assert_projection_recovery_stops(
        Arc::new(fixture.handler()).spawn_memory_projection_recovery(stopped),
    )
    .await;
    assert_eq!(fixture.rotate_projection_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test(start_paused = true)]
async fn projection_recovery_stops_when_the_sender_is_dropped() {
    assert_projection_recovery_stops_after_ticks(true).await;
}

#[tokio::test]
async fn spawned_projection_recovery_runs_an_immediate_pass() {
    let fixture = Arc::new(ToctouFixture::new(false));
    let (turn_id, _) = fixture.prepare_pending_witnessed_turn();
    fixture
        .block_next_agent_memory
        .store(true, Ordering::SeqCst);
    let handler = Arc::new(fixture.handler());
    let worker = handler.spawn_memory_projection_recovery(running());

    fixture.wait_for_agent_memory().await;
    fixture.agent_memory_release.notify_one();
    tokio::time::timeout(Duration::from_secs(2), async {
        while *fixture.memory_projection_status.lock().unwrap() != MemoryProjectionStatus::Saved {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the immediate recovery pass did not finish");
    worker.abort();
    let _ = worker.await;

    assert_eq!(
        *fixture.saved_memory_ids.lock().unwrap(),
        vec![journey_memory_id(turn_id)]
    );
    assert_eq!(fixture.agent_memory_calls.load(Ordering::SeqCst), 1);
    assert_eq!(fixture.finish_projection_calls.load(Ordering::SeqCst), 1);
    assert_eq!(fixture.complete_turn_calls.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn source_progress_rewind_before_commit_changes_no_authority_and_makes_no_provider_call() {
    let fixture = Arc::new(ToctouFixture::new(false));
    let context = fixture.entry_context(2, None);
    fixture
        .world_state
        .lock()
        .unwrap()
        .start_open_world(&context)
        .unwrap();
    let before = fixture.world_state.lock().unwrap().clone();
    fixture.current_chapter.store(3, Ordering::SeqCst);
    fixture
        .rewind_after_source_read
        .store(true, Ordering::SeqCst);
    let error = fixture
        .handler()
        .advance_world_source(
            Uuid::new_v4(),
            fixture.user_id,
            fixture.novel_id,
            WorldSourceCommand {
                expected_turn_number: 0,
                expected_source_chapter: 2,
                target_chapter: 3,
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(error, NarrativeError::ReadingProgressBehindWorld));
    assert_eq!(*fixture.world_state.lock().unwrap(), before);
    assert!(fixture.source_operations.lock().unwrap().is_empty());
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn extended_source_chapter_skips_automatic_continuation_but_replays_stored_chapters() {
    for turn_number in 0..=1 {
        let (fixture, choice) = with_consequential_first_chapter();
        let entry = fixture.entry_context(1, None);
        {
            let mut state = fixture.world_state.lock().unwrap();
            state
                .record_choice(
                    choice.node_id,
                    1,
                    0,
                    &choice.choice_text,
                    &choice.consequence,
                )
                .unwrap();
            state.start_open_world(&entry).unwrap();
            if turn_number == 1 {
                let mut journal_entry = ToctouFixture::journal_entry(1);
                journal_entry.transition.canonical_checkpoint_chapter = 1;
                journal_entry.transition.events.push(TransitionEvent {
                    summary: "玩家回到城门。".into(),
                    actor_character_ids: vec![],
                    location_id: None,
                });
                state
                    .apply_world_turn(
                        journal_entry.turn_id,
                        &journal_entry.action,
                        &journal_entry.transition,
                        &entry,
                    )
                    .unwrap();
                fixture.journal.lock().unwrap().push(journal_entry);
            }
        }
        let journal = fixture.journal.lock().unwrap().clone();
        let handler = fixture.handler();
        let operation = handler
            .advance_world_source(
                Uuid::new_v4(),
                fixture.user_id,
                fixture.novel_id,
                WorldSourceCommand {
                    expected_turn_number: turn_number,
                    expected_source_chapter: 1,
                    target_chapter: 2,
                },
            )
            .await
            .unwrap();
        let snapshot = || {
            (
                fixture.world_state.lock().unwrap().clone(),
                fixture.journal.lock().unwrap().clone(),
                fixture.source_operations.lock().unwrap().clone(),
                serde_json::to_value(&*fixture.choice.lock().unwrap()).unwrap(),
            )
        };
        let before = snapshot();
        let session = before.0.open_world().unwrap().unwrap();
        assert_eq!(session.entry_context, entry);
        assert_eq!(session.context().unlocked_through_chapter, 2);
        assert_eq!(session.turn_number, turn_number);
        assert_eq!(before.1, journal);
        assert_eq!(before.2.len(), 1);
        assert_eq!(before.2[0].operation_id, operation.operation_id);
        assert_eq!(before.3["id"], choice.id.to_string());

        let canonical = ToctouFixture::chapter().content;
        for (stored_chapter, origin, content) in [
            (2, None, ""),
            (
                2,
                Some(PlayerChapterOrigin::Continuation),
                "先前已保存的第二章分支内容。",
            ),
            (
                2,
                Some(PlayerChapterOrigin::Choice),
                "第二章已保存的玩家选择。",
            ),
            (
                1,
                Some(PlayerChapterOrigin::Choice),
                "第一章已保存的玩家选择。",
            ),
        ] {
            let stored = origin.map(|origin| PlayerChapter {
                user_id: fixture.user_id,
                novel_id: fixture.novel_id,
                chapter_number: stored_chapter,
                content: content.into(),
                origin,
                created_at: Utc::now(),
            });
            let expected = if origin.is_some() && stored_chapter == 2 {
                Some(content)
            } else {
                None
            };
            *fixture.player_chapter.lock().unwrap() = stored.clone();
            for _ in 0..2 {
                // A faulty continuation may finish so the provider count can reject it.
                fixture.provider_release.notify_one();
                let chapter = handler
                    .get_effective_chapter(fixture.user_id, fixture.novel_id, 2)
                    .await
                    .unwrap();
                assert_eq!(
                    fixture.provider_calls.load(Ordering::SeqCst),
                    0,
                    "admitted reads must not dispatch continuation"
                );
                assert_eq!(chapter.chapter_number, 2);
                assert_eq!(
                    chapter.generated,
                    expected.is_some(),
                    "{origin:?} at chapter {stored_chapter}"
                );
                assert_eq!(chapter.content, expected.unwrap_or(&canonical));
                assert_eq!(
                    serde_json::to_value(&*fixture.player_chapter.lock().unwrap()).unwrap(),
                    serde_json::to_value(&stored).unwrap(),
                );
                assert_eq!(snapshot(), before);
            }
        }
    }
}

#[tokio::test]
async fn source_progress_postcommit_rewind_keeps_exact_key_and_replay_returns_guarded_current_view()
{
    let fixture = Arc::new(ToctouFixture::new(false));
    let context = fixture.entry_context(2, None);
    fixture
        .world_state
        .lock()
        .unwrap()
        .start_open_world(&context)
        .unwrap();
    fixture.current_chapter.store(3, Ordering::SeqCst);
    fixture
        .rewind_after_source_commit
        .store(true, Ordering::SeqCst);
    let key = Uuid::new_v4();
    let command = WorldSourceCommand {
        expected_turn_number: 0,
        expected_source_chapter: 2,
        target_chapter: 3,
    };
    let handler = fixture.handler();
    assert!(matches!(
        handler
            .advance_world_source(key, fixture.user_id, fixture.novel_id, command.clone())
            .await,
        Err(NarrativeError::WorldSourceOutcomeUnknown)
    ));
    assert_eq!(fixture.source_operations.lock().unwrap().len(), 1);
    fixture.current_chapter.store(3, Ordering::SeqCst);
    let replay = handler
        .advance_world_source(key, fixture.user_id, fixture.novel_id, command.clone())
        .await
        .unwrap();
    assert_eq!(replay.operation_id, key);
    assert_eq!(replay.source_chapter, 3);
    assert_eq!(replay.view.session.entry_context, context);
    assert_eq!(replay.view.session.context().unlocked_through_chapter, 3);
    assert_eq!(fixture.source_operations.lock().unwrap().len(), 1);
    let wrong = WorldSourceCommand {
        expected_turn_number: 1,
        ..command
    };
    assert!(matches!(
        handler
            .advance_world_source(key, fixture.user_id, fixture.novel_id, wrong)
            .await,
        Err(NarrativeError::Conflict(_))
    ));
    assert_eq!(fixture.provider_calls.load(Ordering::SeqCst), 0);
}
