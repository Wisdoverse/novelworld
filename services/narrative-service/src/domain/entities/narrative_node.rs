use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::domain::entities::game_rules::{
    ActionCheck, GameRuleTemplate, MAX_EVOLVED_ATTRIBUTE_SCORE, MIN_EVOLVED_ATTRIBUTE_SCORE,
};
use crate::domain::entities::player_entity::PlayerEntity;
use crate::domain::entities::world_session::{
    CanonicalEventStatus, CharacterWorldContext, WorldAction, WorldActionKind, WorldEntryContext,
    WorldHistoryItem, WorldSession, WorldTurnTransition, MAX_CHARACTER_CONTEXT_REFERENCES,
    MAX_CHARACTER_CONTEXT_SOURCE_CHAPTERS, MAX_CHARACTER_CONTEXT_TEXT_CHARS, MAX_CHARACTER_GOALS,
    MAX_CHARACTER_RECENT_EVENTS, MAX_CHARACTER_WORLD_CONTEXT_CHARS,
};
use crate::domain::services::narrative_transition::NarrativeTransition;

/// Narrative node (a key branch point).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NarrativeNode {
    pub id: Uuid,
    /// Runtime-generated nodes are player-scoped. `None` is retained only so
    /// already-committed legacy shared nodes remain exactly replayable.
    pub user_id: Option<Uuid>,
    pub novel_id: Uuid,
    pub chapter_number: i32,
    /// Node description (the situation that triggers a branch).
    pub description: String,
    /// Exact source excerpt after which the choice is rendered inline.
    pub anchor_quote: Option<String>,
    /// Available branch choices.
    pub choices: Vec<NarrativeChoice>,
    pub created_at: DateTime<Utc>,
}

/// Branch choice.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NarrativeChoice {
    pub index: i32,
    pub text: String,
    /// Short, spoiler-free preview after a choice.
    pub hint: String,
    /// AI-generated continuation after a choice (generated on demand).
    pub generated_consequence: Option<String>,
}

impl NarrativeNode {
    pub fn new(
        novel_id: Uuid,
        chapter_number: i32,
        description: String,
        choices: Vec<NarrativeChoice>,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            user_id: None,
            novel_id,
            chapter_number,
            description,
            anchor_quote: None,
            choices,
            created_at: Utc::now(),
        }
    }

    pub fn with_anchor_quote(mut self, anchor_quote: String) -> Self {
        self.anchor_quote = Some(anchor_quote);
        self
    }

    pub fn for_user(mut self, user_id: Uuid) -> Self {
        self.user_id = Some(user_id);
        self
    }
}

/// Persistent world state, following the parallel-ai-engine approach.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldState {
    pub user_id: Uuid,
    pub novel_id: Uuid,
    /// JSONB storage for all choices, relationship changes, and world events.
    pub state: serde_json::Value,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, thiserror::Error)]
pub enum WorldStateError {
    #[error("timeline conflict: {0}")]
    TimelineConflict(String),
    #[error("world state choices must be an array")]
    InvalidChoices,
    #[error("world state {0} must be an object")]
    InvalidObject(&'static str),
    #[error("world state {0} must be an array")]
    InvalidArray(&'static str),
    #[error("invalid narrative transition: {0}")]
    InvalidTransition(String),
    #[error("invalid player entity: {0}")]
    InvalidPlayerEntity(String),
    #[error("invalid world session: {0}")]
    InvalidWorldSession(String),
}

impl WorldState {
    pub fn new(user_id: Uuid, novel_id: Uuid) -> Self {
        Self {
            user_id,
            novel_id,
            state: serde_json::json!({
                "choices": [],
                "relationships": {},
                "world_events": [],
                "reader_reputation": {}
            }),
            updated_at: Utc::now(),
        }
    }

    pub fn fingerprint(&self) -> [u8; 32] {
        Sha256::digest(self.state.to_string().as_bytes()).into()
    }

    pub fn latest_choice_chapter(&self) -> Result<Option<i32>, WorldStateError> {
        let choices = self
            .state
            .get("choices")
            .and_then(serde_json::Value::as_array)
            .ok_or(WorldStateError::InvalidChoices)?;
        choices.iter().try_fold(None, |latest, choice| {
            let chapter = choice
                .get("chapter")
                .and_then(serde_json::Value::as_i64)
                .and_then(|chapter| i32::try_from(chapter).ok())
                .filter(|chapter| *chapter >= 1)
                .ok_or(WorldStateError::InvalidChoices)?;
            Ok(latest.max(Some(chapter)))
        })
    }

    /// Highest source chapter represented anywhere in the user-visible world
    /// state. Consumers compare this with current reading progress and omit the
    /// whole derived state after a rewind rather than partially leaking it.
    pub fn source_chapter_high_water(&self) -> Result<Option<i32>, WorldStateError> {
        let choice = self.latest_choice_chapter()?;
        let player = self
            .player_entity()?
            .map(|player| player.canonical_checkpoint_chapter);
        let source = self
            .open_world()?
            .map(|session| session.context().unlocked_through_chapter);
        Ok(choice.max(player).max(source))
    }

    /// 记录读者的选择
    pub fn record_choice(
        &mut self,
        node_id: Uuid,
        chapter: i32,
        choice_index: i32,
        choice_text: &str,
        consequence: &str,
    ) -> Result<bool, WorldStateError> {
        self.player_entity()?;
        let choices = self
            .state
            .get_mut("choices")
            .and_then(serde_json::Value::as_array_mut)
            .ok_or(WorldStateError::InvalidChoices)?;
        let node_id_string = node_id.to_string();

        if choices.iter().any(|choice| {
            choice.get("node_id").and_then(serde_json::Value::as_str)
                == Some(node_id_string.as_str())
        }) {
            return Ok(false);
        }

        if let Some(legacy) = choices.iter_mut().find(|choice| {
            choice.get("node_id").is_none()
                && choice.get("chapter").and_then(serde_json::Value::as_i64)
                    == Some(i64::from(chapter))
                && choice.get("choice").and_then(serde_json::Value::as_str) == Some(choice_text)
        }) {
            let object = legacy
                .as_object_mut()
                .ok_or(WorldStateError::InvalidChoices)?;
            object.insert("node_id".into(), node_id_string.into());
            object.insert("choice_index".into(), choice_index.into());
            object.insert("consequence".into(), consequence.into());
            self.updated_at = Utc::now();
            return Ok(true);
        }

        choices.push(serde_json::json!({
            "node_id": node_id,
            "chapter": chapter,
            "choice_index": choice_index,
            "choice": choice_text,
            "consequence": consequence,
            "timestamp": Utc::now().to_rfc3339(),
        }));
        self.updated_at = Utc::now();
        Ok(true)
    }

    pub fn apply_choice_transition(
        &mut self,
        node_id: Uuid,
        chapter: i32,
        choice_index: i32,
        choice_text: &str,
        transition: &NarrativeTransition,
    ) -> Result<bool, WorldStateError> {
        self.player_entity()?;
        transition
            .validate_shape()
            .map_err(|error| WorldStateError::InvalidTransition(error.to_string()))?;
        let mut next = self.state.clone();
        let node_id_string = node_id.to_string();
        {
            let choices = array_section(&mut next, "choices")?;
            if choices.iter().any(|choice| {
                choice.get("node_id").and_then(serde_json::Value::as_str)
                    == Some(node_id_string.as_str())
            }) {
                return Ok(false);
            }
            if let Some(legacy) = choices.iter_mut().find(|choice| {
                choice.get("node_id").is_none()
                    && choice.get("chapter").and_then(serde_json::Value::as_i64)
                        == Some(i64::from(chapter))
                    && choice.get("choice").and_then(serde_json::Value::as_str) == Some(choice_text)
            }) {
                let object = legacy
                    .as_object_mut()
                    .ok_or(WorldStateError::InvalidChoices)?;
                object.insert("node_id".into(), node_id_string.clone().into());
                object.insert("choice_index".into(), choice_index.into());
                object.insert(
                    "consequence".into(),
                    transition.rendered_narrative.clone().into(),
                );
                object.insert(
                    "canon_model_version".into(),
                    transition.canon_model_version.into(),
                );
                object.insert(
                    "canonical_checkpoint_chapter".into(),
                    transition.canonical_checkpoint_chapter.into(),
                );
            } else {
                choices.push(serde_json::json!({
                    "node_id": node_id,
                    "chapter": chapter,
                    "choice_index": choice_index,
                    "choice": choice_text,
                    "consequence": transition.rendered_narrative,
                    "canon_model_version": transition.canon_model_version,
                    "canonical_checkpoint_chapter": transition.canonical_checkpoint_chapter,
                }));
            }
        }
        {
            let relationships = relationship_section(&mut next)?;
            for change in &transition.relationship_changes {
                let key = change.character_id.to_string();
                let score = relationship_score(relationships.get(&key), change.delta);
                relationships.insert(
                    key,
                    serde_json::json!({
                        "score": score,
                        "last_change": change.reason,
                    }),
                );
            }
        }
        {
            let events = array_section(&mut next, "world_events")?;
            for (index, event) in transition.events.iter().enumerate() {
                events.push(serde_json::json!({
                    "id": format!("{node_id}:event:{index}"),
                    "chapter": chapter,
                    "summary": event.summary,
                    "actor_character_ids": event.actor_character_ids,
                    "location_id": event.location_id,
                }));
            }
        }
        {
            let locations = object_section(&mut next, "locations")?;
            for change in &transition.location_changes {
                locations.insert(
                    change.location_id.clone(),
                    serde_json::json!({
                        "state": change.state,
                        "reason": change.reason,
                    }),
                );
            }
        }
        {
            let threads = object_section(&mut next, "threads")?;
            for change in &transition.thread_changes {
                threads.insert(
                    change.thread_id.clone(),
                    serde_json::json!({
                        "status": change.status.to_str(),
                        "description": change.description,
                        "origin": "player",
                    }),
                );
            }
        }
        self.state = next;
        self.updated_at = Utc::now();
        Ok(true)
    }

    pub fn player_entity(&self) -> Result<Option<PlayerEntity>, WorldStateError> {
        let root = self
            .state
            .as_object()
            .ok_or(WorldStateError::InvalidObject("root"))?;
        let Some(value) = root.get("player_entity") else {
            return Ok(None);
        };
        if value.is_null() {
            return Err(WorldStateError::InvalidPlayerEntity(
                "player entity must be an object".into(),
            ));
        }
        let entity = PlayerEntity::deserialize(value)
            .map_err(|error| WorldStateError::InvalidPlayerEntity(error.to_string()))?;
        entity
            .validate()
            .map_err(|error| WorldStateError::InvalidPlayerEntity(error.to_string()))?;
        if entity.user_id != self.user_id || entity.novel_id != self.novel_id {
            return Err(WorldStateError::InvalidPlayerEntity(
                "player scope does not match world state".into(),
            ));
        }
        Ok(Some(entity))
    }

    pub fn open_world(&self) -> Result<Option<WorldSession>, WorldStateError> {
        let root = self
            .state
            .as_object()
            .ok_or(WorldStateError::InvalidObject("root"))?;
        let Some(value) = root.get("open_world") else {
            return Ok(None);
        };
        let session = WorldSession::deserialize(value)
            .map_err(|error| WorldStateError::InvalidWorldSession(error.to_string()))?;
        session
            .validate()
            .map_err(|error| WorldStateError::InvalidWorldSession(error.to_string()))?;
        if session
            .game_rules
            .as_ref()
            .is_some_and(|template| !template.applies_to_novel(self.novel_id))
        {
            return Err(WorldStateError::InvalidWorldSession(
                "game rule template belongs to another novel".into(),
            ));
        }
        Ok(Some(session))
    }

    pub fn start_open_world(
        &mut self,
        context: &WorldEntryContext,
    ) -> Result<WorldSession, WorldStateError> {
        self.start_open_world_with_rules(context, None)
    }

    pub fn start_open_world_with_rules(
        &mut self,
        context: &WorldEntryContext,
        game_rules: Option<&GameRuleTemplate>,
    ) -> Result<WorldSession, WorldStateError> {
        context
            .validate()
            .map_err(|error| WorldStateError::InvalidWorldSession(error.to_string()))?;
        let player = self.player_entity()?.ok_or_else(|| {
            WorldStateError::InvalidWorldSession("PlayerEntity must be created first".into())
        })?;
        if player.canonical_checkpoint_chapter != context.checkpoint_chapter {
            return Err(WorldStateError::TimelineConflict(
                "player checkpoint does not match world entry".into(),
            ));
        }
        if let Some(existing) = self.open_world()? {
            // The stored entry context is the pinned canonical checkpoint;
            // a later model must not rewrite it on an idempotent start.
            if existing.game_rules.as_ref() != game_rules {
                return Err(WorldStateError::InvalidWorldSession(
                    "existing world session uses different game rules".into(),
                ));
            }
            return Ok(existing);
        }

        if let Some(template) = game_rules {
            if !template.applies_to_novel(self.novel_id) {
                return Err(WorldStateError::InvalidWorldSession(
                    "game rule template belongs to another novel".into(),
                ));
            }
            player
                .rules
                .validate_against(template)
                .map_err(|error| WorldStateError::InvalidWorldSession(error.to_string()))?;
        }
        self.validate_world_entry_checkpoint(context.checkpoint_chapter)?;
        let session = WorldSession::from_context_with_rules(context, game_rules)
            .map_err(|error| WorldStateError::InvalidWorldSession(error.to_string()))?;
        let mut next = self.state.clone();
        {
            let threads = object_section(&mut next, "threads")?;
            for thread in &context.threads {
                threads.entry(thread.id.clone()).or_insert_with(|| {
                    serde_json::json!({
                        "status": "open",
                        "description": thread.name,
                        "origin": "canon",
                    })
                });
            }
        }
        next.as_object_mut()
            .ok_or(WorldStateError::InvalidObject("root"))?
            .insert(
                "open_world".into(),
                serde_json::to_value(&session)
                    .map_err(|error| WorldStateError::InvalidWorldSession(error.to_string()))?,
            );
        self.state = next;
        self.updated_at = Utc::now();
        Ok(session)
    }

    pub fn validate_world_entry_checkpoint(
        &self,
        checkpoint_chapter: i32,
    ) -> Result<(), WorldStateError> {
        let choices = self
            .state
            .get("choices")
            .and_then(serde_json::Value::as_array)
            .ok_or(WorldStateError::InvalidChoices)?;
        for choice in choices {
            let chapter = choice
                .get("chapter")
                .and_then(serde_json::Value::as_i64)
                .and_then(|chapter| i32::try_from(chapter).ok())
                .ok_or(WorldStateError::InvalidChoices)?;
            if !(1..=checkpoint_chapter).contains(&chapter) {
                return Err(WorldStateError::TimelineConflict(
                    "world entry checkpoint precedes a committed branch choice".into(),
                ));
            }
        }
        if let Some(events) = self
            .state
            .get("world_events")
            .and_then(serde_json::Value::as_array)
        {
            for event in events {
                let Some(chapter_value) = event.get("chapter") else {
                    continue;
                };
                let chapter = chapter_value
                    .as_i64()
                    .and_then(|chapter| i32::try_from(chapter).ok())
                    .ok_or_else(|| {
                        WorldStateError::InvalidWorldSession(
                            "world event chapter is invalid".into(),
                        )
                    })?;
                if !(1..=checkpoint_chapter).contains(&chapter) {
                    return Err(WorldStateError::TimelineConflict(
                        "world entry checkpoint precedes a committed branch event".into(),
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn apply_world_turn(
        &mut self,
        turn_id: Uuid,
        action: &WorldAction,
        transition: &WorldTurnTransition,
        context: &WorldEntryContext,
    ) -> Result<(), WorldStateError> {
        self.apply_world_turn_with_check(turn_id, action, transition, context, None)
    }

    pub fn apply_world_turn_with_check(
        &mut self,
        turn_id: Uuid,
        action: &WorldAction,
        transition: &WorldTurnTransition,
        context: &WorldEntryContext,
        resolution: Option<&ActionCheck>,
    ) -> Result<(), WorldStateError> {
        if turn_id.is_nil() {
            return Err(WorldStateError::InvalidWorldSession(
                "world turn ID must not be nil".into(),
            ));
        }
        let mut session = self.open_world()?.ok_or_else(|| {
            WorldStateError::InvalidWorldSession("world session has not started".into())
        })?;
        if transition.prompt_version != "world-turn-v1" {
            self.validate_world_action(action, context)?;
        }
        transition
            .validate_against_with_check(action, context, &session, resolution)
            .map_err(|error| WorldStateError::InvalidWorldSession(error.to_string()))?;
        let mut player = self.player_entity()?.ok_or_else(|| {
            WorldStateError::InvalidWorldSession("PlayerEntity is missing".into())
        })?;
        if session.game_rules.is_some()
            && resolution.is_some_and(|check| {
                player.rules.attributes.get(&check.attribute_key) != Some(&check.score)
            })
        {
            return Err(WorldStateError::InvalidWorldSession(
                "action check score no longer matches the player".into(),
            ));
        }

        for removed in &transition.inventory_removals {
            let index = player
                .inventory
                .iter()
                .position(|item| item == removed)
                .ok_or_else(|| {
                    WorldStateError::InvalidWorldSession(format!(
                        "player does not hold inventory item {removed}"
                    ))
                })?;
            player.inventory.remove(index);
        }
        player
            .inventory
            .extend(transition.inventory_additions.iter().cloned());
        player
            .discovered_knowledge
            .extend(transition.knowledge_discoveries.iter().cloned());
        if let Some(location_id) = &transition.player_location_id {
            player.location_id = Some(location_id.clone());
        }
        for change in &transition.relationship_changes {
            let relationship = player
                .relationships
                .entry(change.character_id)
                .or_insert_with(
                    || crate::domain::entities::player_entity::RelationshipState {
                        score: 50,
                        last_change: change.reason.clone(),
                    },
                );
            relationship.score = (relationship.score + change.delta).clamp(0, 100);
            relationship.last_change = change.reason.clone();
            session
                .character_perceptions
                .insert(change.character_id, change.reason.clone());
        }
        for change in &transition.faction_changes {
            let standing = player
                .faction_standing
                .entry(change.faction_id.clone())
                .or_insert(0);
            *standing = (*standing + change.delta).clamp(-100, 100);
        }
        if player.rules.mode == crate::domain::entities::game_rules::ResolutionMode::Advanced
            && player.initial_rule_attributes.is_none()
        {
            player.initial_rule_attributes = Some(player.rules.attributes.clone());
        }
        for change in &transition.attribute_changes {
            let score = player
                .rules
                .attributes
                .get_mut(&change.attribute_key)
                .ok_or_else(|| {
                    WorldStateError::InvalidWorldSession(
                        "attribute change does not match the player profile".into(),
                    )
                })?;
            let next = score.checked_add(change.delta).filter(|score| {
                (MIN_EVOLVED_ATTRIBUTE_SCORE..=MAX_EVOLVED_ATTRIBUTE_SCORE).contains(score)
            });
            *score = next.ok_or_else(|| {
                WorldStateError::InvalidWorldSession("attribute change exceeds score bounds".into())
            })?;
        }
        player
            .validate()
            .map_err(|error| WorldStateError::InvalidPlayerEntity(error.to_string()))?;
        if let Some(template) = &session.game_rules {
            player
                .rules
                .validate_against(template)
                .map_err(|error| WorldStateError::InvalidPlayerEntity(error.to_string()))?;
        }

        let next_turn_number = session.turn_number.checked_add(1).ok_or_else(|| {
            WorldStateError::InvalidWorldSession("world turn counter overflowed".into())
        })?;
        let next_world_time = session
            .world_time
            .checked_add(1)
            .ok_or_else(|| WorldStateError::InvalidWorldSession("world time overflowed".into()))?;

        let mut canonical_deaths = Vec::new();
        if let Some(index) = session
            .canonical_events
            .iter()
            .position(|event| event.status.is_pending())
        {
            let precondition_failed = session.canonical_events[index]
                .event
                .character_ids
                .iter()
                .any(|id| session.dead_character_ids.contains(id));
            let event = &mut session.canonical_events[index];
            if let Some(change) = &transition.canonical_event_change {
                event.status = change.status;
                event.reason = Some(change.reason.clone());
            } else if precondition_failed {
                event.status = CanonicalEventStatus::Prevented;
                event.reason =
                    Some("canonical precondition failed because an actor is dead".into());
            } else {
                event.status = CanonicalEventStatus::Occurred;
                event.reason = Some("canonical mainline advanced".into());
            }
            event.advanced_at_world_time = Some(next_world_time);
            if matches!(
                event.status,
                CanonicalEventStatus::Occurred
                    | CanonicalEventStatus::Witnessed
                    | CanonicalEventStatus::Assisted
            ) {
                canonical_deaths = event.event.death_character_ids.clone();
            }
        }
        for character_id in canonical_deaths {
            if !session.dead_character_ids.contains(&character_id) {
                session.dead_character_ids.push(character_id);
            }
        }
        session.turn_number = next_turn_number;
        session.world_time = next_world_time;
        session
            .validate()
            .map_err(|error| WorldStateError::InvalidWorldSession(error.to_string()))?;

        let root = self
            .state
            .as_object_mut()
            .ok_or(WorldStateError::InvalidObject("root"))?;
        let player_value = serde_json::to_value(&player)
            .map_err(|error| WorldStateError::InvalidPlayerEntity(error.to_string()))?;
        let session_value = serde_json::to_value(&session)
            .map_err(|error| WorldStateError::InvalidWorldSession(error.to_string()))?;

        // Check every section before writing. The helpers only initialize missing keys.
        if root
            .get("world_events")
            .is_some_and(|events| !events.is_array())
        {
            return Err(WorldStateError::InvalidArray("world_events"));
        }
        for key in ["locations", "threads"] {
            if root.get(key).is_some_and(|section| !section.is_object()) {
                return Err(WorldStateError::InvalidObject(key));
            }
        }

        root.insert("player_entity".into(), player_value);
        root.insert("open_world".into(), session_value);
        {
            let events = array_section(&mut self.state, "world_events")?;
            for (index, event) in transition.events.iter().enumerate() {
                events.push(serde_json::json!({
                    "id": format!("{turn_id}:event:{index}"),
                    "origin": "player",
                    "turn_id": turn_id,
                    "turn_number": session.turn_number,
                    "world_time": session.world_time,
                    "summary": event.summary,
                    "actor_character_ids": event.actor_character_ids,
                    "location_id": event.location_id,
                }));
            }
        }
        {
            let locations = object_section(&mut self.state, "locations")?;
            for change in &transition.location_changes {
                locations.insert(
                    change.location_id.clone(),
                    serde_json::json!({
                        "state": change.state,
                        "reason": change.reason,
                        "origin": "player",
                        "turn_id": turn_id,
                    }),
                );
            }
        }
        {
            let threads = object_section(&mut self.state, "threads")?;
            for change in &transition.thread_changes {
                threads.insert(
                    change.thread_id.clone(),
                    serde_json::json!({
                        "status": change.status.to_str(),
                        "description": change.description,
                        "origin": "player",
                        "turn_id": turn_id,
                    }),
                );
            }
        }
        self.updated_at = Utc::now();
        Ok(())
    }

    pub fn validate_world_action(
        &self,
        action: &WorldAction,
        context: &WorldEntryContext,
    ) -> Result<(), WorldStateError> {
        let session = self.open_world()?.ok_or_else(|| {
            WorldStateError::InvalidWorldSession("world session has not started".into())
        })?;
        if session.context() != context {
            return Err(WorldStateError::InvalidWorldSession(
                "world entry context does not match the current session".into(),
            ));
        }
        self.validate_world_entry_checkpoint(session.context().checkpoint_chapter)?;
        session
            .validate_action(action)
            .map_err(|error| WorldStateError::InvalidWorldSession(error.to_string()))?;
        if matches!(
            action.kind,
            WorldActionKind::AdvanceThread | WorldActionKind::ResolveThread
        ) {
            let target = action.target_id.as_deref().ok_or_else(|| {
                WorldStateError::InvalidWorldSession("thread target is required".into())
            })?;
            let is_open = self
                .state
                .get("threads")
                .and_then(serde_json::Value::as_object)
                .and_then(|threads| threads.get(target))
                .and_then(|thread| thread.get("status"))
                .and_then(serde_json::Value::as_str)
                == Some("open");
            if !is_open {
                return Err(WorldStateError::InvalidWorldSession(
                    "thread target is not open".into(),
                ));
            }
        }
        Ok(())
    }

    pub fn character_world_context(
        &self,
        character_id: Uuid,
    ) -> Result<Option<CharacterWorldContext>, WorldStateError> {
        let Some(session) = self.open_world()? else {
            return Ok(None);
        };
        self.validate_world_entry_checkpoint(session.context().checkpoint_chapter)?;
        if !session
            .context()
            .characters
            .iter()
            .any(|character| character.id == character_id)
        {
            return Ok(None);
        }
        let player = self.player_entity()?.ok_or_else(|| {
            WorldStateError::InvalidWorldSession("PlayerEntity is missing".into())
        })?;
        let recent_player_events = self
            .state
            .get("world_events")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .rev()
            .filter_map(|value| parse_world_history_item(value, character_id))
            .take(MAX_CHARACTER_RECENT_EVENTS)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        // Thread rows currently carry no character witness provenance. Keep
        // the wire field but fail closed instead of sharing every open thread.
        let active_threads = vec![];
        let context = CharacterWorldContext {
            user_id: self.user_id,
            novel_id: self.novel_id,
            character_id,
            character_alive: !session.dead_character_ids.contains(&character_id),
            canon_model_version: session.context().model_version,
            checkpoint_chapter: session.context().checkpoint_chapter,
            source_chapter_high_water: session.context().unlocked_through_chapter,
            turn_number: session.turn_number,
            world_time: session.world_time,
            player_id: player.id,
            player_name: player.name,
            player_location_id: player.location_id,
            relationship: player
                .relationships
                .get(&character_id)
                .cloned()
                .map(|mut value| {
                    value.last_change =
                        leading_chars(&value.last_change, MAX_CHARACTER_CONTEXT_TEXT_CHARS);
                    value
                }),
            goals: session
                .context()
                .character_goals
                .iter()
                .filter(|goal| goal.character_id == character_id)
                .map(bounded_character_goal)
                .take(MAX_CHARACTER_GOALS)
                .collect(),
            perception_of_player: session
                .character_perceptions
                .get(&character_id)
                .map(|value| leading_chars(value, MAX_CHARACTER_CONTEXT_TEXT_CHARS)),
            current_canonical_event: session
                .canonical_events
                .iter()
                .find(|event| event.status.is_pending())
                .filter(|event| event.event.character_ids.contains(&character_id))
                .map(|event| bounded_canonical_event(event, character_id)),
            recent_actions: vec![],
            recent_player_events,
            active_threads,
        };
        Ok(Some(fit_character_world_context(context)))
    }

    /// Update a character relationship.
    pub fn update_relationship(
        &mut self,
        character_name: &str,
        delta: i32,
        reason: &str,
    ) -> Result<(), WorldStateError> {
        self.player_entity()?;
        let relationships = relationship_section(&mut self.state)?;
        let score = relationship_score(relationships.get(character_name), delta);
        relationships.insert(
            character_name.into(),
            serde_json::json!({
                "score": score,
                "last_change": reason,
            }),
        );
        self.updated_at = Utc::now();
        Ok(())
    }

    /// Get the relationship score for a character (0-100).
    pub fn get_relationship_score(&self, character_name: &str) -> i32 {
        let relationship = self
            .state
            .get("player_entity")
            .and_then(|player| player.get("relationships"))
            .or_else(|| self.state.get("relationships"))
            .and_then(|relationships| relationships.get(character_name));
        relationship_score(relationship, 0)
    }
}

fn parse_world_history_item(
    value: &serde_json::Value,
    character_id: Uuid,
) -> Option<WorldHistoryItem> {
    let object = value.as_object()?;
    if object.get("origin")?.as_str()? != "player" {
        return None;
    }
    let id = object.get("id")?.as_str()?;
    let turn_id = Uuid::parse_str(object.get("turn_id")?.as_str()?).ok()?;
    let turn_number = object.get("turn_number")?.as_i64()?;
    let world_time = object.get("world_time")?.as_i64()?;
    let summary = object.get("summary")?.as_str()?;
    let location_id = object
        .get("location_id")
        .and_then(serde_json::Value::as_str);
    let mut actors = [character_id; MAX_CHARACTER_CONTEXT_REFERENCES];
    let mut kept = 1;
    let mut witnessed = false;
    for actor in object.get("actor_character_ids")?.as_array()? {
        let actor = Uuid::deserialize(actor).ok()?;
        if actor == character_id {
            witnessed = true;
        } else if kept < actors.len() {
            actors[kept] = actor;
            kept += 1;
        }
    }
    if !witnessed {
        return None;
    }
    Some(WorldHistoryItem {
        id: id.to_owned(),
        turn_id,
        turn_number,
        world_time,
        summary: leading_chars(summary, MAX_CHARACTER_CONTEXT_TEXT_CHARS),
        actor_character_ids: actors[..kept].to_vec(),
        location_id: location_id.map(str::to_owned),
    })
}

fn bounded_character_goal(
    goal: &crate::domain::entities::world_session::CharacterGoalRef,
) -> crate::domain::entities::world_session::CharacterGoalRef {
    let mut goal = goal.clone();
    goal.description = leading_chars(&goal.description, MAX_CHARACTER_CONTEXT_TEXT_CHARS);
    keep_recent(
        &mut goal.source_chapters,
        MAX_CHARACTER_CONTEXT_SOURCE_CHAPTERS,
    );
    goal
}

fn bounded_canonical_event(
    event: &crate::domain::entities::world_session::CanonicalEventState,
    character_id: Uuid,
) -> crate::domain::entities::world_session::CanonicalEventState {
    let mut event = event.clone();
    event.event.summary = leading_chars(&event.event.summary, MAX_CHARACTER_CONTEXT_TEXT_CHARS);
    event.reason = event
        .reason
        .as_deref()
        .map(|reason| leading_chars(reason, MAX_CHARACTER_CONTEXT_TEXT_CHARS));
    event.event.character_ids = bounded_character_ids(&event.event.character_ids, character_id);
    event
        .event
        .location_ids
        .truncate(MAX_CHARACTER_CONTEXT_REFERENCES);
    event
        .event
        .faction_ids
        .truncate(MAX_CHARACTER_CONTEXT_REFERENCES);
    event
        .event
        .death_character_ids
        .retain(|id| event.event.character_ids.contains(id));
    event
        .event
        .death_character_ids
        .truncate(MAX_CHARACTER_CONTEXT_REFERENCES);
    keep_recent(
        &mut event.event.source_chapters,
        MAX_CHARACTER_CONTEXT_SOURCE_CHAPTERS,
    );
    event
}

fn bounded_character_ids(ids: &[Uuid], character_id: Uuid) -> Vec<Uuid> {
    let mut selected = Vec::with_capacity(MAX_CHARACTER_CONTEXT_REFERENCES);
    if ids.contains(&character_id) {
        selected.push(character_id);
    }
    let remaining = MAX_CHARACTER_CONTEXT_REFERENCES.saturating_sub(selected.len());
    selected.extend(
        ids.iter()
            .copied()
            .filter(|id| *id != character_id)
            .take(remaining),
    );
    selected
}

fn keep_recent<T>(values: &mut Vec<T>, maximum: usize) {
    let discard = values.len().saturating_sub(maximum);
    values.drain(..discard);
}

fn leading_chars(value: &str, maximum: usize) -> String {
    value.chars().take(maximum).collect()
}

fn serialized_chars(context: &CharacterWorldContext) -> usize {
    serde_json::to_string(context)
        .map(|value| value.chars().count())
        .unwrap_or(usize::MAX)
}

pub(crate) fn fit_character_world_context(
    mut context: CharacterWorldContext,
) -> CharacterWorldContext {
    while serialized_chars(&context) > MAX_CHARACTER_WORLD_CONTEXT_CHARS {
        if context.recent_player_events.len() > 1 {
            context.recent_player_events.remove(0);
            continue;
        }
        if context.recent_actions.len() > 1 {
            context.recent_actions.remove(0);
            continue;
        }
        if context.perception_of_player.take().is_some() {
            continue;
        }
        if context.relationship.take().is_some() {
            continue;
        }
        if context.active_threads.pop().is_some() {
            continue;
        }
        if context.goals.pop().is_some() {
            continue;
        }
        if context.current_canonical_event.take().is_some() {
            continue;
        }
        if context.recent_player_events.pop().is_some() {
            continue;
        }
        if context.recent_actions.pop().is_some() {
            continue;
        }
        break;
    }
    debug_assert!(serialized_chars(&context) <= MAX_CHARACTER_WORLD_CONTEXT_CHARS);
    context
}

fn relationship_score(relationship: Option<&serde_json::Value>, delta: i32) -> i32 {
    relationship
        .and_then(|value| value.get("score"))
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(50)
        .saturating_add(i64::from(delta))
        .clamp(0, 100) as i32
}

fn relationship_section(
    state: &mut serde_json::Value,
) -> Result<&mut serde_json::Map<String, serde_json::Value>, WorldStateError> {
    let root = state
        .as_object_mut()
        .ok_or(WorldStateError::InvalidObject("root"))?;
    if root
        .get("player_entity")
        .is_some_and(|player| !player.is_null())
    {
        let player = root
            .get_mut("player_entity")
            .and_then(serde_json::Value::as_object_mut)
            .ok_or(WorldStateError::InvalidObject("player_entity"))?;
        player
            .entry("relationships")
            .or_insert_with(|| serde_json::json!({}));
        return player
            .get_mut("relationships")
            .and_then(serde_json::Value::as_object_mut)
            .ok_or(WorldStateError::InvalidObject(
                "player_entity.relationships",
            ));
    }
    root.entry("relationships")
        .or_insert_with(|| serde_json::json!({}));
    root.get_mut("relationships")
        .and_then(serde_json::Value::as_object_mut)
        .ok_or(WorldStateError::InvalidObject("relationships"))
}

fn array_section<'a>(
    state: &'a mut serde_json::Value,
    key: &'static str,
) -> Result<&'a mut Vec<serde_json::Value>, WorldStateError> {
    let root = state
        .as_object_mut()
        .ok_or(WorldStateError::InvalidObject("root"))?;
    root.entry(key).or_insert_with(|| serde_json::json!([]));
    root.get_mut(key)
        .and_then(serde_json::Value::as_array_mut)
        .ok_or(WorldStateError::InvalidArray(key))
}

fn object_section<'a>(
    state: &'a mut serde_json::Value,
    key: &'static str,
) -> Result<&'a mut serde_json::Map<String, serde_json::Value>, WorldStateError> {
    let root = state
        .as_object_mut()
        .ok_or(WorldStateError::InvalidObject("root"))?;
    root.entry(key).or_insert_with(|| serde_json::json!({}));
    root.get_mut(key)
        .and_then(serde_json::Value::as_object_mut)
        .ok_or(WorldStateError::InvalidObject(key))
}

#[cfg(test)]
mod causality_tests {
    use super::*;
    use crate::domain::entities::player_entity::PlayerEntity;
    use crate::domain::entities::world_session::{WorldEntityRef, WorldTurnTransition};
    use crate::domain::services::narrative_transition::{
        NarrativeTransition, ThreadChange, ThreadStatus, TransitionEvent,
    };

    fn transition(thread_id: &str) -> NarrativeTransition {
        NarrativeTransition {
            schema_version: 1,
            prompt_version: "narrative-transition-v1".into(),
            canon_model_version: 1,
            canonical_checkpoint_chapter: 1,
            rendered_narrative: "分支后续".into(),
            events: vec![TransitionEvent {
                summary: "事件".into(),
                actor_character_ids: vec![],
                location_id: None,
            }],
            relationship_changes: vec![],
            location_changes: vec![],
            thread_changes: vec![ThreadChange {
                thread_id: thread_id.into(),
                status: ThreadStatus::Open,
                description: "新的事件线".into(),
            }],
        }
    }

    #[test]
    fn relationship_scores_match_the_wide_sum() {
        use crate::domain::services::narrative_transition::RelationshipChange;
        use serde_json::json;

        let character = Uuid::new_v4();
        let key = character.to_string();
        let cases = [
            (Some(json!({"score": 105})), 105),
            (None, 50),
            (Some(json!({})), 50),
            (Some(json!([])), 50),
            (Some(json!({"score": null})), 50),
            (Some(json!({"score": "35"})), 50),
            (Some(json!({"score": 35.0})), 50),
            (Some(json!({"score": u64::MAX})), 50),
            (Some(json!({"score": i64::MIN})), i64::MIN),
            (Some(json!({"score": -5})), -5),
            (Some(json!({"score": 0})), 0),
            (Some(json!({"score": 50})), 50),
            (Some(json!({"score": 100})), 100),
            (Some(json!({"score": i32::MAX})), i64::from(i32::MAX)),
            (Some(json!({"score": i64::MAX})), i64::MAX),
        ];
        for (relationship, score) in cases {
            let mut initial = WorldState::new(Uuid::new_v4(), Uuid::new_v4());
            if let Some(relationship) = relationship {
                initial.state["relationships"][&key] = relationship;
            }
            let expected = |delta| (i128::from(score) + i128::from(delta)).clamp(0, 100) as i32;
            assert_eq!(
                initial.get_relationship_score(&key),
                expected(0),
                "getter at {score}"
            );
            for delta in [i32::MIN, -10, -20, -1, 0, 1, 10, 20, i32::MAX] {
                let expected_entry = json!({"score": expected(delta), "last_change": "change"});
                let mut direct = initial.clone();
                direct.update_relationship(&key, delta, "change").unwrap();
                assert_eq!(
                    direct.state["relationships"][&key], expected_entry,
                    "direct at {score} with delta {delta}"
                );
                if delta != 0 && (-20..=20).contains(&delta) {
                    let mut choice = initial.clone();
                    let mut proposal = transition("siege");
                    proposal.relationship_changes.push(RelationshipChange {
                        character_id: character,
                        delta,
                        reason: "change".into(),
                    });
                    let node = Uuid::new_v4();
                    assert!(choice
                        .apply_choice_transition(node, 1, 0, "选择", &proposal)
                        .unwrap());
                    assert_eq!(
                        choice.state["relationships"][&key], expected_entry,
                        "choice at {score} with delta {delta}"
                    );
                    let applied = choice.clone();
                    assert!(!choice
                        .apply_choice_transition(node, 1, 0, "选择", &proposal)
                        .unwrap());
                    assert_eq!(choice, applied);
                }
            }
        }
    }

    fn state_with_player(user_id: Uuid, novel_id: Uuid) -> WorldState {
        let mut state = WorldState::new(user_id, novel_id);
        let player = PlayerEntity::new(
            user_id,
            novel_id,
            1,
            "云舟".into(),
            "学徒".into(),
            vec!["识图".into()],
            Some("gate".into()),
            vec![],
        )
        .unwrap();
        state.state["player_entity"] = serde_json::to_value(player).unwrap();
        state
    }

    #[test]
    fn fingerprint_is_stable_and_changes_with_prompt_visible_state() {
        let mut state = WorldState::new(Uuid::new_v4(), Uuid::new_v4());
        let original = state.fingerprint();
        assert_eq!(state.fingerprint(), original);

        state.state["reader_reputation"]["watch"] = serde_json::json!(1);
        assert_ne!(state.fingerprint(), original);
    }

    #[test]
    fn source_high_water_tracks_the_latest_committed_choice() {
        use serde_json::json;

        let mut state = WorldState::new(Uuid::new_v4(), Uuid::new_v4());
        state.state["choices"] = serde_json::json!([
            {"chapter": 1},
            {"chapter": 4}
        ]);

        assert_eq!(state.latest_choice_chapter().unwrap(), Some(4));
        assert_eq!(state.source_chapter_high_water().unwrap(), Some(4));

        state.state["choices"] = json!([]);
        assert_eq!(state.latest_choice_chapter().unwrap(), None);
        assert_eq!(state.source_chapter_high_water().unwrap(), None);
        for first in [1, 4, i32::MAX] {
            for next in [1, 4, i32::MAX] {
                state.state["choices"] =
                    json!([{"chapter": first}, {"chapter": next}, {"chapter": first}]);
                let maximum = Some(first.max(next));
                assert_eq!(state.latest_choice_chapter().unwrap(), maximum);
                assert_eq!(state.source_chapter_high_water().unwrap(), maximum);
            }
        }

        state.state["player_entity"] = json!(null);
        state.state["open_world"] = json!(false);
        let overflow = i64::from(i32::MAX) + 1;
        for bad in [None, Some(-1), Some(0), Some(overflow)] {
            state.state["choices"] = json!([{"chapter": i32::MAX}, {"chapter": bad}]);
            assert!(matches!(
                state.latest_choice_chapter(),
                Err(WorldStateError::InvalidChoices)
            ));
            let high_water = state.source_chapter_high_water();
            assert!(matches!(high_water, Err(WorldStateError::InvalidChoices)));
        }
        state.state["choices"] = json!([{"chapter": i32::MAX}]);
        let high_water = state.source_chapter_high_water();
        assert!(matches!(
            high_water,
            Err(WorldStateError::InvalidPlayerEntity(_))
        ));
        state.state.as_object_mut().unwrap().remove("player_entity");
        let high_water = state.source_chapter_high_water();
        assert!(matches!(
            high_water,
            Err(WorldStateError::InvalidWorldSession(_))
        ));

        state.state["choices"] = json!([{"chapter": 0}, {}]);
        let entry = state.validate_world_entry_checkpoint(4);
        assert!(matches!(entry, Err(WorldStateError::TimelineConflict(_))));
        assert!(matches!(
            state.latest_choice_chapter(),
            Err(WorldStateError::InvalidChoices)
        ));
        state.state["choices"].as_array_mut().unwrap().reverse();
        let entry = state.validate_world_entry_checkpoint(4);
        assert!(matches!(entry, Err(WorldStateError::InvalidChoices)));
    }

    #[test]
    fn world_history_actor_projection_matches_full_decode() {
        use serde_json::json;

        let viewer = Uuid::from_u128(0xabc);
        let others = [1, 1, 2, 3, 4].map(Uuid::from_u128);
        let mut event = json!({
            "origin": "player", "id": "event", "turn_id": viewer,
            "turn_number": 1, "world_time": 1, "summary": "A witnessed event",
        });
        for position in 0..=others.len() + 1 {
            let mut actors: Vec<_> = others.into_iter().map(|id| json!(id)).collect();
            if position <= actors.len() {
                actors.insert(
                    position,
                    json!(viewer.simple().to_string().to_ascii_uppercase()),
                );
            }
            for tail in [None, Some(json!(viewer)), Some(json!("malformed uuid"))] {
                event["actor_character_ids"] =
                    json!(actors.iter().cloned().chain(tail).collect::<Vec<_>>());
                let expected =
                    serde_json::from_value::<Vec<Uuid>>(event["actor_character_ids"].clone())
                        .ok()
                        .filter(|ids| ids.contains(&viewer))
                        .map(|ids| bounded_character_ids(&ids, viewer));
                assert_eq!(
                    parse_world_history_item(&event, viewer).map(|event| event.actor_character_ids),
                    expected,
                    "viewer position {position}, actors {}",
                    event["actor_character_ids"],
                );
            }
        }
    }

    fn check_choice_thread_history(legacy: bool) {
        for previous in [
            None,
            Some(serde_json::json!({"status": "open", "origin": "canon", "description": "旧线"})),
            Some(
                serde_json::json!({"status": "resolved", "origin": "player", "description": "旧线"}),
            ),
            Some(serde_json::json!({"status": "open", "description": "旧线"})),
        ] {
            for status in [ThreadStatus::Open, ThreadStatus::Resolved] {
                let mut state = state_with_player(Uuid::new_v4(), Uuid::new_v4());
                if legacy {
                    state.state["choices"] =
                        serde_json::json!([{"chapter": 1, "choice": "前往城门"}]);
                }
                if let Some(previous) = &previous {
                    state.state["threads"]["siege"] = previous.clone();
                }
                let node_id = Uuid::new_v4();
                let mut change = transition("siege");
                change.thread_changes[0].status = status;
                assert!(state
                    .apply_choice_transition(node_id, 1, 0, "前往城门", &change)
                    .unwrap());
                assert_eq!(
                    state.state["threads"]["siege"],
                    serde_json::json!({"status": status.to_str(), "origin": "player", "description": "新的事件线"})
                );
                let choices = state.state["choices"].as_array().unwrap();
                assert_eq!(choices.len(), 1);
                assert_eq!(choices[0]["node_id"], node_id.to_string());
                assert_eq!(choices[0]["choice_index"], 0);
                assert_eq!(choices[0]["choice"], "前往城门");

                let committed = state.clone();
                let replay_text = if legacy {
                    "前往城门"
                } else {
                    "不同文本"
                };
                assert!(!state
                    .apply_choice_transition(node_id, 1, 0, replay_text, &transition("other"))
                    .unwrap());
                assert_eq!(state, committed);
            }
        }
    }

    #[test]
    fn generated_choice_thread_is_player_provenance_and_exact_replay_is_noop() {
        check_choice_thread_history(false);
    }

    #[test]
    fn legacy_choice_reconstruction_writes_player_thread_provenance() {
        check_choice_thread_history(true);
    }

    fn canon_thread_context() -> WorldEntryContext {
        WorldEntryContext {
            series_setting: None,
            model_version: 1,
            checkpoint_chapter: 1,
            unlocked_through_chapter: 1,
            characters: vec![],
            locations: vec![],
            factions: vec![],
            hard_rules: vec![],
            dead_character_ids: vec![],
            threads: vec![WorldEntityRef {
                id: "canon".into(),
                name: "原著线".into(),
            }],
            scheduled_events: vec![],
            character_goals: vec![],
        }
    }

    #[test]
    fn open_world_entry_preserves_player_thread_and_seeds_untouched_canon_thread() {
        let user_id = Uuid::new_v4();
        let novel_id = Uuid::new_v4();
        let mut state = state_with_player(user_id, novel_id);
        state.state["threads"] = serde_json::json!({
            "branch": {"status": "open", "description": "玩家后续", "origin": "player"}
        });
        let context = canon_thread_context();
        state.start_open_world(&context).unwrap();
        assert_eq!(state.state["threads"]["branch"]["origin"], "player");
        assert_eq!(state.state["threads"]["canon"]["origin"], "canon");
    }

    #[test]
    fn world_turn_preflights_sections_before_writing() {
        use crate::domain::entities::world_session::parse_world_turn_transition;
        use serde_json::json;

        let mut initial = state_with_player(Uuid::new_v4(), Uuid::new_v4());
        let context = canon_thread_context();
        let session = initial.start_open_world(&context).unwrap();
        let action = WorldAction {
            kind: WorldActionKind::PursueGoal,
            target_id: None,
            intent: "继续前进".into(),
        };
        let proposal = r#"{"schema_version":1,"rendered_narrative":"继续前进","events":[{"summary":"来到城门","actor_character_ids":[],"location_id":null}]}"#;
        let transition =
            parse_world_turn_transition(proposal, &action, &context, &session).unwrap();
        let turn_id = Uuid::new_v4();
        let cases = [
            ([None, None, None], None),
            (
                [
                    Some(json!(["旧事件"])),
                    Some(json!({"extra": 1})),
                    Some(json!({"extra": 2})),
                ],
                None,
            ),
            (
                [None, None, Some(json!([]))],
                Some("world state threads must be an object"),
            ),
            (
                [None, Some(json!(null)), Some(json!([]))],
                Some("world state locations must be an object"),
            ),
            (
                [Some(json!({})), Some(json!([])), Some(json!([]))],
                Some("world state world_events must be an array"),
            ),
        ];
        for (sections, expected_error) in cases {
            let mut state = initial.clone();
            let root = state.state.as_object_mut().unwrap();
            for (key, value) in ["world_events", "locations", "threads"]
                .into_iter()
                .zip(sections)
            {
                root.remove(key);
                if let Some(value) = value {
                    root.insert(key.into(), value);
                }
            }
            let before = state.clone();
            let result = state.apply_world_turn(turn_id, &action, &transition, &context);
            if let Some(error) = expected_error {
                assert_eq!(result.unwrap_err().to_string(), error);
                assert_eq!(state, before);
            } else {
                result.unwrap();
                assert_eq!(state.open_world().unwrap().unwrap().turn_number, 1);
                let mut events = before.state["world_events"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                events.push(json!({
                    "id": format!("{turn_id}:event:0"), "turn_id": turn_id, "origin": "player",
                    "summary": "来到城门", "actor_character_ids": [], "location_id": null,
                    "turn_number": 1, "world_time": 1,
                }));
                assert_eq!(state.state["world_events"], json!(events));
                for key in ["locations", "threads"] {
                    assert_eq!(
                        state.state[key],
                        before.state.get(key).cloned().unwrap_or_else(|| json!({}))
                    );
                }
            }
        }
    }

    #[test]
    fn legacy_d20_turn_rejects_advancing_a_closed_current_thread() {
        let user_id = Uuid::new_v4();
        let novel_id = Uuid::new_v4();
        let mut state = state_with_player(user_id, novel_id);
        state.state["threads"]["siege"] =
            serde_json::json!({"status": "resolved", "description": "围城", "origin": "canon"});
        let context = WorldEntryContext {
            series_setting: None,
            model_version: 1,
            checkpoint_chapter: 1,
            unlocked_through_chapter: 1,
            characters: vec![],
            locations: vec![WorldEntityRef {
                id: "gate".into(),
                name: "城门".into(),
            }],
            factions: vec![],
            hard_rules: vec![],
            dead_character_ids: vec![],
            threads: vec![WorldEntityRef {
                id: "siege".into(),
                name: "围城".into(),
            }],
            scheduled_events: vec![],
            character_goals: vec![],
        };
        state.start_open_world(&context).unwrap();
        let action = WorldAction {
            kind: WorldActionKind::AdvanceThread,
            target_id: Some("siege".into()),
            intent: "继续推进围城事件线".into(),
        };
        let narrative = transition("siege");
        let world_transition = WorldTurnTransition {
            schema_version: narrative.schema_version,
            prompt_version: "world-turn-v2".into(),
            canon_model_version: narrative.canon_model_version,
            canonical_checkpoint_chapter: narrative.canonical_checkpoint_chapter,
            rendered_narrative: narrative.rendered_narrative,
            events: narrative.events,
            relationship_changes: narrative.relationship_changes,
            location_changes: narrative.location_changes,
            thread_changes: narrative.thread_changes,
            player_location_id: None,
            inventory_additions: vec![],
            inventory_removals: vec![],
            knowledge_discoveries: vec![],
            faction_changes: vec![],
            attribute_changes: vec![],
            canonical_event_change: None,
        };

        let error = state
            .apply_world_turn_with_check(Uuid::new_v4(), &action, &world_transition, &context, None)
            .unwrap_err();

        assert!(error.to_string().contains("thread target is not open"));
    }
}
