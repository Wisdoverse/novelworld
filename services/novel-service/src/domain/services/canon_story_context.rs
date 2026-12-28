use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::canon_story_extractor::normalize;
use crate::domain::entities::{
    canon_story_model::{
        validate_evidence, validate_text, validate_token, CanonStoryModel, SourceCitation,
        SourceEvidence, CANON_STORY_SCHEMA_VERSION,
    },
    character::Character,
};

const MAX_CONTEXT_ITEMS: usize = 256;
const MAX_CHARACTER_GOALS: usize = 6;
const MAX_CHARACTER_RELATIONSHIPS: usize = 8;
const MAX_CHARACTER_NAME_CHARS: usize = 100;
const MAX_RELATIONSHIP_KIND_CHARS: usize = 50;
const MAX_GROUNDING_DESCRIPTION_CHARS: usize = 200;
pub(crate) const MAX_GROUNDING_SOURCE_CHAPTERS: usize = 8;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CanonContext {
    pub model_version: i32,
    pub checkpoint_chapter: i32,
    pub characters: Vec<CanonCharacterRef>,
    pub locations: Vec<CanonEntityRef>,
    pub hard_rules: Vec<CanonRuleRef>,
    pub dead_character_ids: Vec<Uuid>,
    pub threads: Vec<CanonEntityRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CanonCharacterRef {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CanonEntityRef {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CanonRuleRef {
    pub id: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CanonEventRef {
    pub id: String,
    pub sequence: i32,
    pub summary: String,
    pub character_ids: Vec<Uuid>,
    pub location_ids: Vec<String>,
    pub faction_ids: Vec<String>,
    pub death_character_ids: Vec<Uuid>,
    pub source_chapters: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CanonCharacterGoalRef {
    pub id: String,
    pub character_id: Uuid,
    pub description: String,
    pub source_chapters: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterCanonGrounding {
    pub novel_id: Uuid,
    pub model_version: i32,
    pub checkpoint_chapter: i32,
    pub character_id: Uuid,
    pub goals: Vec<CharacterCanonGoal>,
    pub relationships: Vec<CharacterCanonRelationship>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterCanonGoal {
    pub description: String,
    pub source_chapters: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterCanonRelationship {
    pub other_character_id: Uuid,
    pub other_character_name: String,
    pub direction: String,
    pub kind: String,
    pub description: String,
    pub source_chapters: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceRelationshipGraph {
    pub novel_id: Uuid,
    pub model_version: i32,
    pub checkpoint_chapter: i32,
    pub characters: Vec<CanonCharacterRef>,
    pub relationships: Vec<SourceRelationship>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceRelationship {
    pub id: String,
    pub from_character_id: Uuid,
    pub to_character_id: Uuid,
    pub kind: String,
    pub description: String,
    pub source_citations: Vec<SourceCitation>,
}

/// Names must carry lexical first-appearance proof from the owning source chapters.
pub fn build_source_relationship_graph(
    model: &CanonStoryModel,
    characters: &[Character],
    source_chapters: &BTreeMap<i32, String>,
    checkpoint_chapter: i32,
) -> Result<SourceRelationshipGraph, CanonContextError> {
    if checkpoint_chapter < 1 {
        return Err(CanonContextError::InvalidCheckpoint);
    }
    if model.id.is_nil()
        || model.novel_id.is_nil()
        || model.model_version != 1
        || model.schema_version != CANON_STORY_SCHEMA_VERSION
    {
        return Err(CanonContextError::InvalidRelationshipSource);
    }
    let mut visible = HashMap::new();
    for character in characters {
        if character.id.is_nil()
            || character.novel_id != model.novel_id
            || !character
                .first_appearance_chapter
                .is_some_and(|chapter| (1..=checkpoint_chapter).contains(&chapter))
            || validate_text("character name", &character.name, 200).is_err()
            || visible
                .insert(character.id, character.name.as_str())
                .is_some()
        {
            return Err(CanonContextError::InvalidRelationshipSource);
        }
    }
    let mut relationships = Vec::new();
    let mut ids = HashSet::new();
    for relationship in &model.content.relationships {
        let evidence = &relationship.evidence;
        if evidence.provenance.is_empty()
            || evidence.provenance.len() > MAX_GROUNDING_SOURCE_CHAPTERS
            || evidence
                .provenance
                .iter()
                .any(|citation| citation.chapter_number < 1)
            || !evidence.confidence.is_finite()
            || !(0.0..=1.0).contains(&evidence.confidence)
        {
            return Err(CanonContextError::InvalidRelationshipSource);
        }
        // A whole first-source fact needs every citation, never a cropped earlier subset.
        if bounded_authority(evidence, checkpoint_chapter).is_none() {
            continue;
        }
        if relationship.from_character_id.is_nil()
            || relationship.to_character_id.is_nil()
            || relationship.from_character_id == relationship.to_character_id
            || validate_token("relationship id", &relationship.id, 100).is_err()
            || validate_token("relationship kind", &relationship.kind, 500).is_err()
            || validate_text(
                "relationship description",
                &relationship.description,
                10_000,
            )
            .is_err()
            || validate_evidence(evidence, source_chapters).is_err()
            || !ids.insert(relationship.id.as_str())
        {
            return Err(CanonContextError::InvalidRelationshipSource);
        }
        if !visible.contains_key(&relationship.from_character_id)
            || !visible.contains_key(&relationship.to_character_id)
        {
            continue;
        }
        relationships.push(SourceRelationship {
            id: relationship.id.clone(),
            from_character_id: relationship.from_character_id,
            to_character_id: relationship.to_character_id,
            kind: relationship.kind.clone(),
            description: relationship.description.clone(),
            source_citations: evidence.provenance.clone(),
        });
        if relationships.len() > MAX_CONTEXT_ITEMS {
            return Err(CanonContextError::TooLarge("relationships"));
        }
    }
    relationships.sort_by(|left, right| {
        let chapter = |item: &SourceRelationship| {
            item.source_citations
                .iter()
                .map(|citation| citation.chapter_number)
                .max()
        };
        chapter(left)
            .cmp(&chapter(right))
            .then_with(|| left.id.cmp(&right.id))
    });
    let used = relationships
        .iter()
        .flat_map(|relationship| [relationship.from_character_id, relationship.to_character_id])
        .collect::<HashSet<_>>();
    let mut characters = visible
        .into_iter()
        .filter(|(id, _)| used.contains(id))
        .map(|(id, name)| CanonCharacterRef {
            id,
            name: name.to_owned(),
        })
        .collect::<Vec<_>>();
    characters.sort_by(|left, right| {
        left.name
            .cmp(&right.name)
            .then_with(|| left.id.cmp(&right.id))
    });
    if characters.len() > MAX_CONTEXT_ITEMS {
        return Err(CanonContextError::TooLarge("characters"));
    }
    Ok(SourceRelationshipGraph {
        novel_id: model.novel_id,
        model_version: model.model_version,
        checkpoint_chapter,
        characters,
        relationships,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldEntryContext {
    pub model_version: i32,
    pub checkpoint_chapter: i32,
    pub unlocked_through_chapter: i32,
    pub characters: Vec<CanonCharacterRef>,
    pub locations: Vec<CanonEntityRef>,
    pub factions: Vec<CanonEntityRef>,
    pub hard_rules: Vec<CanonRuleRef>,
    pub dead_character_ids: Vec<Uuid>,
    pub threads: Vec<CanonEntityRef>,
    pub scheduled_events: Vec<CanonEventRef>,
    pub character_goals: Vec<CanonCharacterGoalRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series_setting: Option<crate::domain::entities::world_series::SeriesSetting>,
}

/// Source authority accompanies the entire definition; later citations are never cropped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceDefinition<T> {
    pub definition: T,
    pub source_chapters: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldSourceDelta {
    pub model_version: i32,
    pub checkpoint_chapter: i32,
    pub from_source_chapter: i32,
    pub target_chapter: i32,
    pub characters: Vec<SourceDefinition<CanonCharacterRef>>,
    pub locations: Vec<SourceDefinition<CanonEntityRef>>,
    pub factions: Vec<SourceDefinition<CanonEntityRef>>,
    pub hard_rules: Vec<SourceDefinition<CanonRuleRef>>,
    pub threads: Vec<SourceDefinition<CanonEntityRef>>,
    pub scheduled_events: Vec<SourceDefinition<CanonEventRef>>,
    pub character_goals: Vec<SourceDefinition<CanonCharacterGoalRef>>,
}

/// `characters` must carry lexical first-appearance proof from the owning chapter repository.
pub fn build_world_source_delta(
    model: &CanonStoryModel,
    characters: &[Character],
    checkpoint: i32,
    from: i32,
    target: i32,
) -> Result<WorldSourceDelta, CanonContextError> {
    if model.model_version < 1
        || checkpoint < 1
        || from < checkpoint
        || from.checked_add(1) != Some(target)
    {
        return Err(CanonContextError::InvalidWorldRange);
    }
    let referenced: HashSet<Uuid> = model
        .content
        .events
        .iter()
        .flat_map(|event| event.character_ids.iter().copied())
        .chain(
            model
                .content
                .character_goals
                .iter()
                .map(|goal| goal.character_id),
        )
        .chain(model.content.deaths.iter().map(|death| death.character_id))
        .chain(
            model
                .content
                .relationships
                .iter()
                .flat_map(|relation| [relation.from_character_id, relation.to_character_id]),
        )
        .chain(model.content.ending.character_states.keys().copied())
        .collect();
    let characters = characters
        .iter()
        .filter_map(|character| {
            let chapter = character.first_appearance_chapter?;
            (character.novel_id == model.novel_id
                && (1..=target).contains(&chapter)
                && referenced.contains(&character.id))
            .then(|| SourceDefinition {
                definition: CanonCharacterRef {
                    id: character.id,
                    name: character.name.clone(),
                },
                source_chapters: vec![chapter],
            })
        })
        .collect::<Vec<_>>();
    let locations = model
        .content
        .locations
        .iter()
        .filter_map(|location| {
            bounded_authority(&location.evidence, target).map(|source_chapters| SourceDefinition {
                definition: CanonEntityRef {
                    id: location.id.clone(),
                    name: location.name.clone(),
                },
                source_chapters,
            })
        })
        .collect::<Vec<_>>();
    let factions = model
        .content
        .factions
        .iter()
        .filter_map(|faction| {
            bounded_authority(&faction.evidence, target).map(|source_chapters| SourceDefinition {
                definition: CanonEntityRef {
                    id: faction.id.clone(),
                    name: faction.name.clone(),
                },
                source_chapters,
            })
        })
        .collect::<Vec<_>>();
    let hard_rules = model
        .content
        .world_rules
        .iter()
        .filter(|rule| rule.hard)
        .filter_map(|rule| {
            bounded_authority(&rule.evidence, target).map(|source_chapters| SourceDefinition {
                definition: CanonRuleRef {
                    id: rule.id.clone(),
                    description: rule.description.clone(),
                },
                source_chapters,
            })
        })
        .collect::<Vec<_>>();
    let threads = model
        .content
        .unresolved_threads
        .iter()
        .filter_map(|thread| {
            bounded_authority(&thread.evidence, target).map(|source_chapters| SourceDefinition {
                definition: CanonEntityRef {
                    id: thread.id.clone(),
                    name: thread.description.clone(),
                },
                source_chapters,
            })
        })
        .collect::<Vec<_>>();
    let character_ids = catalog_index(&characters, |item| &item.id);
    let location_ids = catalog_index(&locations, |item| &item.id);
    let faction_ids = catalog_index(&factions, |item| &item.id);
    let character_goals = model
        .content
        .character_goals
        .iter()
        .filter_map(|goal| {
            let source_chapters = bounded_authority(&goal.evidence, target)?;
            character_ids
                .contains_key(&goal.character_id)
                .then(|| SourceDefinition {
                    definition: CanonCharacterGoalRef {
                        id: goal.id.clone(),
                        character_id: goal.character_id,
                        description: goal.description.clone(),
                        source_chapters: source_chapters.clone(),
                    },
                    source_chapters,
                })
        })
        .collect::<Vec<_>>();
    for (name, count) in [
        ("characters", characters.len()),
        ("locations", locations.len()),
        ("factions", factions.len()),
        ("hard_rules", hard_rules.len()),
        ("threads", threads.len()),
        ("character_goals", character_goals.len()),
    ] {
        if count > MAX_CONTEXT_ITEMS {
            return Err(CanonContextError::TooLarge(name));
        }
    }
    let mut scheduled_events = model
        .content
        .events
        .iter()
        .filter_map(|event| {
            let event_sources = bounded_authority(&event.evidence, target)?;
            if event_sources[0] <= checkpoint {
                return None;
            }
            let mut authority = event_sources.clone();
            add_linked(
                &event.character_ids,
                &characters,
                &character_ids,
                |item| &item.id,
                &mut authority,
            )?;
            add_linked(
                &event.location_ids,
                &locations,
                &location_ids,
                |item| &item.id,
                &mut authority,
            )?;
            add_linked(
                &event.faction_ids,
                &factions,
                &faction_ids,
                |item| &item.id,
                &mut authority,
            )?;
            let mut death_character_ids = Vec::new();
            for death in model
                .content
                .deaths
                .iter()
                .filter(|death| death.event_id == event.id)
            {
                authority.extend(bounded_authority(&death.evidence, target)?);
                let character = &characters[*character_ids.get(&death.character_id)?];
                authority.extend(&character.source_chapters);
                death_character_ids.push(death.character_id);
            }
            authority.sort_unstable();
            authority.dedup();
            Some(SourceDefinition {
                definition: CanonEventRef {
                    id: event.id.clone(),
                    sequence: event.sequence,
                    summary: event.summary.clone(),
                    character_ids: event.character_ids.clone(),
                    location_ids: event.location_ids.clone(),
                    faction_ids: event.faction_ids.clone(),
                    death_character_ids,
                    source_chapters: event_sources,
                },
                source_chapters: authority,
            })
        })
        .collect::<Vec<_>>();
    scheduled_events.sort_by_key(|item| item.definition.sequence);
    if scheduled_events.len() > MAX_CONTEXT_ITEMS {
        return Err(CanonContextError::TooLarge("scheduled_events"));
    }
    Ok(WorldSourceDelta {
        model_version: model.model_version,
        checkpoint_chapter: checkpoint,
        from_source_chapter: from,
        target_chapter: target,
        characters,
        locations,
        factions,
        hard_rules,
        threads,
        scheduled_events,
        character_goals,
    })
}

fn catalog_index<T, K: Eq + std::hash::Hash>(
    items: &[SourceDefinition<T>],
    id: impl Fn(&T) -> &K,
) -> HashMap<&K, usize> {
    // Older input can repeat an ID. Death effects use its first definition.
    let mut index = HashMap::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        index.entry(id(&item.definition)).or_insert(i);
    }
    index
}

fn add_linked<T, K: Eq + std::hash::Hash>(
    links: &[K],
    items: &[SourceDefinition<T>],
    index: &HashMap<&K, usize>,
    id: impl Fn(&T) -> &K,
    authority: &mut Vec<i32>,
) -> Option<()> {
    if links.is_empty() {
        return Some(());
    }
    if items.len() != index.len() {
        // Keep the full authority of repeated definitions on an unvalidated read.
        if links.iter().any(|key| !index.contains_key(key)) {
            return None;
        }
        for item in items {
            if links.contains(id(&item.definition)) {
                authority.extend_from_slice(&item.source_chapters);
            }
        }
    } else {
        let mut included = [false; MAX_CONTEXT_ITEMS];
        for key in links {
            let i = *index.get(key)?;
            if !included[i] {
                included[i] = true;
                authority.extend_from_slice(&items[i].source_chapters);
            }
        }
    }
    Some(())
}

fn bounded_authority(evidence: &SourceEvidence, target: i32) -> Option<Vec<i32>> {
    let chapters = source_chapters(evidence);
    (!chapters.is_empty()
        && chapters
            .iter()
            .all(|chapter| (1..=target).contains(chapter)))
    .then_some(chapters)
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CanonContextError {
    #[error("checkpoint chapter must be positive")]
    InvalidCheckpoint,
    #[error("canon context exceeds {MAX_CONTEXT_ITEMS} items in {0}")]
    TooLarge(&'static str),
    #[error("world checkpoint must be within the unlocked chapter range")]
    InvalidWorldRange,
    #[error("character is not visible at the checkpoint")]
    UnknownCharacter,
    #[error("source relationship evidence is invalid")]
    InvalidRelationshipSource,
}

pub fn build_canon_context(
    model: &CanonStoryModel,
    characters: &[Character],
    checkpoint_chapter: i32,
) -> Result<CanonContext, CanonContextError> {
    if checkpoint_chapter < 1 {
        return Err(CanonContextError::InvalidCheckpoint);
    }
    let characters = characters
        .iter()
        .filter(|character| {
            character
                .first_appearance_chapter
                .is_some_and(|chapter| chapter <= checkpoint_chapter)
        })
        .map(|character| CanonCharacterRef {
            id: character.id,
            name: character.name.clone(),
        })
        .collect::<Vec<_>>();
    let visible_character_ids = characters
        .iter()
        .map(|character| character.id)
        .collect::<HashSet<_>>();
    let locations = model
        .content
        .locations
        .iter()
        .filter(|location| visible_at(&location.evidence, checkpoint_chapter))
        .map(|location| CanonEntityRef {
            id: location.id.clone(),
            name: location.name.clone(),
        })
        .collect::<Vec<_>>();
    let hard_rules = model
        .content
        .world_rules
        .iter()
        .filter(|rule| rule.hard && visible_at(&rule.evidence, checkpoint_chapter))
        .map(|rule| CanonRuleRef {
            id: rule.id.clone(),
            description: rule.description.clone(),
        })
        .collect::<Vec<_>>();
    let mut dead = HashSet::new();
    let dead_character_ids = model
        .content
        .deaths
        .iter()
        .filter(|death| {
            visible_character_ids.contains(&death.character_id)
                && visible_at(&death.evidence, checkpoint_chapter)
                && dead.insert(death.character_id)
        })
        .map(|death| death.character_id)
        .collect::<Vec<_>>();
    let threads = model
        .content
        .unresolved_threads
        .iter()
        .filter(|thread| visible_at(&thread.evidence, checkpoint_chapter))
        .map(|thread| CanonEntityRef {
            id: thread.id.clone(),
            name: thread.description.clone(),
        })
        .collect::<Vec<_>>();

    for (name, count) in [
        ("characters", characters.len()),
        ("locations", locations.len()),
        ("hard_rules", hard_rules.len()),
        ("dead_character_ids", dead_character_ids.len()),
        ("threads", threads.len()),
    ] {
        if count > MAX_CONTEXT_ITEMS {
            return Err(CanonContextError::TooLarge(name));
        }
    }

    Ok(CanonContext {
        model_version: model.model_version,
        checkpoint_chapter,
        characters,
        locations,
        hard_rules,
        dead_character_ids,
        threads,
    })
}

pub fn build_character_canon_grounding(
    model: &CanonStoryModel,
    characters: &[Character],
    character_id: Uuid,
    checkpoint_chapter: i32,
) -> Result<CharacterCanonGrounding, CanonContextError> {
    let context = build_canon_context(model, characters, checkpoint_chapter)?;
    let visible_characters = context
        .characters
        .iter()
        .map(|character| (character.id, character.name.as_str()))
        .collect::<std::collections::HashMap<_, _>>();
    if !visible_characters.contains_key(&character_id) {
        return Err(CanonContextError::UnknownCharacter);
    }

    let goals = model
        .content
        .character_goals
        .iter()
        .filter(|goal| {
            goal.character_id == character_id && visible_at(&goal.evidence, checkpoint_chapter)
        })
        .take(MAX_CHARACTER_GOALS)
        .map(|goal| CharacterCanonGoal {
            description: truncate_chars(&goal.description, MAX_GROUNDING_DESCRIPTION_CHARS),
            source_chapters: source_chapters_through(&goal.evidence, checkpoint_chapter),
        })
        .collect();
    let relationships = model
        .content
        .relationships
        .iter()
        .filter_map(|relationship| {
            if !visible_at(&relationship.evidence, checkpoint_chapter) {
                return None;
            }
            let (other_character_id, direction) = if relationship.from_character_id == character_id
            {
                (relationship.to_character_id, "outgoing")
            } else if relationship.to_character_id == character_id {
                (relationship.from_character_id, "incoming")
            } else {
                return None;
            };
            let other_character_name = visible_characters.get(&other_character_id)?;
            Some(CharacterCanonRelationship {
                other_character_id,
                other_character_name: truncate_chars(
                    other_character_name,
                    MAX_CHARACTER_NAME_CHARS,
                ),
                direction: direction.into(),
                kind: truncate_chars(&relationship.kind, MAX_RELATIONSHIP_KIND_CHARS),
                description: truncate_chars(
                    &relationship.description,
                    MAX_GROUNDING_DESCRIPTION_CHARS,
                ),
                source_chapters: source_chapters_through(
                    &relationship.evidence,
                    checkpoint_chapter,
                ),
            })
        })
        .take(MAX_CHARACTER_RELATIONSHIPS)
        .collect();

    Ok(CharacterCanonGrounding {
        novel_id: model.novel_id,
        model_version: model.model_version,
        checkpoint_chapter,
        character_id,
        goals,
        relationships,
    })
}

pub fn build_world_entry_context(
    model: &CanonStoryModel,
    characters: &[Character],
    checkpoint_chapter: i32,
    unlocked_through_chapter: i32,
) -> Result<WorldEntryContext, CanonContextError> {
    if checkpoint_chapter < 1
        || unlocked_through_chapter < 1
        || checkpoint_chapter > unlocked_through_chapter
    {
        return Err(CanonContextError::InvalidWorldRange);
    }
    let checkpoint = build_canon_context(model, characters, checkpoint_chapter)?;
    let unlocked = build_canon_context(model, characters, unlocked_through_chapter)?;

    let factions = model
        .content
        .factions
        .iter()
        .filter(|faction| visible_at(&faction.evidence, unlocked_through_chapter))
        .map(|faction| CanonEntityRef {
            id: faction.id.clone(),
            name: faction.name.clone(),
        })
        .collect::<Vec<_>>();
    let mut scheduled_events = model
        .content
        .events
        .iter()
        .filter_map(|event| {
            let source_chapters = source_chapters(&event.evidence);
            let first = source_chapters.first().copied()?;
            (first > checkpoint_chapter && first <= unlocked_through_chapter).then(|| {
                let death_character_ids = model
                    .content
                    .deaths
                    .iter()
                    .filter(|death| {
                        death.event_id == event.id
                            && visible_at(&death.evidence, unlocked_through_chapter)
                    })
                    .map(|death| death.character_id)
                    .collect();
                CanonEventRef {
                    id: event.id.clone(),
                    sequence: event.sequence,
                    summary: event.summary.clone(),
                    character_ids: event.character_ids.clone(),
                    location_ids: event.location_ids.clone(),
                    faction_ids: event.faction_ids.clone(),
                    death_character_ids,
                    source_chapters,
                }
            })
        })
        .collect::<Vec<_>>();
    scheduled_events.sort_by_key(|event| event.sequence);
    let character_goals = model
        .content
        .character_goals
        .iter()
        .filter(|goal| visible_at(&goal.evidence, checkpoint_chapter))
        .map(|goal| CanonCharacterGoalRef {
            id: goal.id.clone(),
            character_id: goal.character_id,
            description: goal.description.clone(),
            source_chapters: source_chapters(&goal.evidence),
        })
        .collect::<Vec<_>>();

    for (name, count) in [
        ("factions", factions.len()),
        ("scheduled_events", scheduled_events.len()),
        ("character_goals", character_goals.len()),
    ] {
        if count > MAX_CONTEXT_ITEMS {
            return Err(CanonContextError::TooLarge(name));
        }
    }

    Ok(WorldEntryContext {
        model_version: model.model_version,
        checkpoint_chapter,
        unlocked_through_chapter,
        characters: unlocked.characters,
        locations: unlocked.locations,
        factions,
        hard_rules: unlocked.hard_rules,
        dead_character_ids: checkpoint.dead_character_ids,
        threads: checkpoint.threads,
        scheduled_events,
        character_goals,
        series_setting: None,
    })
}

pub fn original_player_name_available(name: &str, characters: &[Character]) -> bool {
    let proposed = normalize(name);
    !characters.iter().any(|character| {
        normalize(&character.name) == proposed
            || character
                .aliases
                .iter()
                .any(|alias| normalize(alias) == proposed)
    })
}

fn visible_at(evidence: &SourceEvidence, checkpoint_chapter: i32) -> bool {
    evidence
        .provenance
        .iter()
        .any(|citation| citation.chapter_number <= checkpoint_chapter)
}

fn source_chapters(evidence: &SourceEvidence) -> Vec<i32> {
    let mut chapters = evidence
        .provenance
        .iter()
        .map(|citation| citation.chapter_number)
        .collect::<Vec<_>>();
    chapters.sort_unstable();
    chapters.dedup();
    chapters
}

fn source_chapters_through(evidence: &SourceEvidence, checkpoint_chapter: i32) -> Vec<i32> {
    let mut chapters = evidence
        .provenance
        .iter()
        .map(|citation| citation.chapter_number)
        .filter(|chapter| *chapter <= checkpoint_chapter)
        .collect::<Vec<_>>();
    chapters.sort_unstable();
    chapters.dedup();
    chapters.truncate(MAX_GROUNDING_SOURCE_CHAPTERS);
    chapters
}

fn truncate_chars(value: &str, max_chars: usize) -> String {
    value.chars().take(max_chars).collect()
}

#[cfg(test)]
mod tests {
    use super::{
        build_character_canon_grounding, build_world_entry_context, original_player_name_available,
        visible_at,
    };
    use crate::domain::entities::canon_story_model::{
        CanonDeath, CanonEndingSnapshot, CanonEvent, CanonFaction, CanonLocation,
        CanonRelationship, CanonStoryContent, CanonStoryModel, CharacterGoal, SourceCitation,
        SourceEvidence, StoryArc, UnresolvedThread, WorldRule, CANON_STORY_SCHEMA_VERSION,
    };
    use crate::domain::{entities::character::Character, value_objects::CharacterRole};
    use chrono::Utc;
    use std::collections::BTreeMap;
    use uuid::Uuid;

    #[test]
    fn evidence_is_not_visible_before_its_first_source_chapter() {
        let evidence = SourceEvidence {
            provenance: vec![SourceCitation {
                chapter_number: 3,
                excerpt: "第三章证据".into(),
            }],
            confidence: 1.0,
        };

        assert!(!visible_at(&evidence, 2));
        assert!(visible_at(&evidence, 3));
    }

    #[test]
    fn original_player_name_checks_all_canonical_names_and_aliases() {
        let mut character =
            Character::new(Uuid::new_v4(), "林岚".into(), CharacterRole::Protagonist);
        character.aliases = vec!["守门人".into()];

        assert!(!original_player_name_available(
            " 林岚 ",
            std::slice::from_ref(&character)
        ));
        assert!(!original_player_name_available(
            "守门人",
            std::slice::from_ref(&character)
        ));
        assert!(original_player_name_available("云舟", &[character]));
    }

    fn evidence(chapter_number: i32) -> SourceEvidence {
        SourceEvidence {
            provenance: vec![SourceCitation {
                chapter_number,
                excerpt: format!("第{chapter_number}章证据"),
            }],
            confidence: 1.0,
        }
    }

    fn world_event_fixture() -> (CanonStoryModel, Character) {
        let character_id = Uuid::new_v4();
        let novel_id = Uuid::new_v4();
        let model = CanonStoryModel {
            id: Uuid::new_v4(),
            novel_id,
            model_version: 3,
            schema_version: CANON_STORY_SCHEMA_VERSION,
            prompt_version: "canon-extraction-v1".into(),
            content: CanonStoryContent {
                arcs: vec![StoryArc {
                    id: "arc".into(),
                    title: "主线".into(),
                    summary: "主线".into(),
                    event_ids: vec!["past".into(), "next".into(), "locked".into()],
                    evidence: evidence(1),
                }],
                events: vec![
                    CanonEvent {
                        id: "past".into(),
                        sequence: 1,
                        summary: "已经发生".into(),
                        caused_by: vec![],
                        location_ids: vec!["gate".into()],
                        character_ids: vec![character_id],
                        faction_ids: vec!["guard".into()],
                        evidence: evidence(1),
                    },
                    CanonEvent {
                        id: "next".into(),
                        sequence: 2,
                        summary: "即将发生".into(),
                        caused_by: vec!["past".into()],
                        location_ids: vec!["gate".into()],
                        character_ids: vec![character_id],
                        faction_ids: vec!["guard".into()],
                        evidence: evidence(2),
                    },
                    CanonEvent {
                        id: "locked".into(),
                        sequence: 3,
                        summary: "尚未解锁".into(),
                        caused_by: vec!["next".into()],
                        location_ids: vec!["gate".into()],
                        character_ids: vec![character_id],
                        faction_ids: vec!["guard".into()],
                        evidence: evidence(3),
                    },
                ],
                locations: vec![CanonLocation {
                    id: "gate".into(),
                    name: "城门".into(),
                    description: "北门".into(),
                    evidence: evidence(1),
                }],
                factions: vec![CanonFaction {
                    id: "guard".into(),
                    name: "守军".into(),
                    description: "守卫城门".into(),
                    evidence: evidence(1),
                }],
                world_rules: vec![WorldRule {
                    id: "rule".into(),
                    description: "死者不会自然复生".into(),
                    hard: true,
                    evidence: evidence(1),
                }],
                character_goals: vec![CharacterGoal {
                    id: "goal".into(),
                    character_id,
                    description: "守住城门".into(),
                    evidence: evidence(1),
                }],
                relationships: vec![],
                deaths: vec![CanonDeath {
                    id: "death".into(),
                    character_id,
                    event_id: "next".into(),
                    description: "守门人战死".into(),
                    evidence: evidence(2),
                }],
                unresolved_threads: vec![UnresolvedThread {
                    id: "thread".into(),
                    description: "找出内应".into(),
                    evidence: evidence(1),
                }],
                ending: CanonEndingSnapshot {
                    summary: "故事结束".into(),
                    character_states: BTreeMap::from([(character_id, "存活".into())]),
                    faction_states: BTreeMap::from([("guard".into(), "仍在守城".into())]),
                    location_states: BTreeMap::from([("gate".into(), "完好".into())]),
                    unresolved_thread_ids: vec!["thread".into()],
                    evidence: evidence(3),
                },
            },
            created_at: Utc::now(),
        };
        let mut character = Character::new(novel_id, "守门人".into(), CharacterRole::Supporting);
        character.id = character_id;
        character.first_appearance_chapter = Some(1);

        (model, character)
    }

    #[test]
    fn world_entry_schedules_only_unlocked_events_after_the_checkpoint() {
        let (model, character) = world_event_fixture();
        let character_id = character.id;

        let delta =
            super::build_world_source_delta(&model, std::slice::from_ref(&character), 1, 1, 2)
                .unwrap();
        assert_eq!(delta.scheduled_events[0].definition.id, "next");
        assert_eq!(delta.scheduled_events[0].source_chapters, vec![1, 2]);
        assert_eq!(
            delta.scheduled_events[0].definition.death_character_ids,
            vec![character_id]
        );
        assert_eq!(
            delta.scheduled_events[0].definition.source_chapters,
            vec![2]
        );
        let mut mixed = model.clone();
        mixed.content.events[1]
            .evidence
            .provenance
            .push(evidence(10).provenance[0].clone());
        mixed.content.unresolved_threads[0]
            .evidence
            .provenance
            .push(evidence(10).provenance[0].clone());
        mixed.content.character_goals[0]
            .evidence
            .provenance
            .push(evidence(10).provenance[0].clone());
        let early =
            super::build_world_source_delta(&mixed, std::slice::from_ref(&character), 1, 1, 2)
                .unwrap();
        assert!(early.scheduled_events.is_empty());
        assert!(early.threads.is_empty());
        assert!(early.character_goals.is_empty());
        let later =
            super::build_world_source_delta(&mixed, std::slice::from_ref(&character), 1, 9, 10)
                .unwrap();
        assert_eq!(
            later.scheduled_events[0].definition.source_chapters,
            vec![2, 10]
        );
        assert_eq!(later.scheduled_events[0].source_chapters, vec![1, 2, 10]);
        assert_eq!(later.threads[0].source_chapters, vec![1, 10]);
        let mut unsafe_death = model.clone();
        unsafe_death.content.deaths[0].evidence = evidence(10);
        assert!(super::build_world_source_delta(
            &unsafe_death,
            std::slice::from_ref(&character),
            1,
            1,
            2
        )
        .unwrap()
        .scheduled_events
        .is_empty());
        let mut unsafe_link = model.clone();
        unsafe_link.content.locations[0]
            .evidence
            .provenance
            .push(evidence(10).provenance[0].clone());
        assert!(super::build_world_source_delta(
            &unsafe_link,
            std::slice::from_ref(&character),
            1,
            1,
            2
        )
        .unwrap()
        .scheduled_events
        .is_empty());
        unsafe_link.content.locations[0].evidence.provenance.clear();
        assert!(super::build_world_source_delta(
            &unsafe_link,
            std::slice::from_ref(&character),
            1,
            1,
            2
        )
        .unwrap()
        .locations
        .is_empty());
        assert!(super::build_world_source_delta(&model, &[], 1, 1, 2)
            .unwrap()
            .scheduled_events
            .is_empty());
        assert!(
            super::build_world_source_delta(&model, std::slice::from_ref(&character), 1, 1, 3)
                .is_err()
        );
        let mut oversized = model.clone();
        oversized.content.unresolved_threads = (0..257)
            .map(|index| UnresolvedThread {
                id: format!("thread-{index}"),
                description: "bounded thread".into(),
                evidence: evidence(2),
            })
            .collect();
        assert_eq!(
            super::build_world_source_delta(&oversized, std::slice::from_ref(&character), 1, 1, 2),
            Err(super::CanonContextError::TooLarge("threads"))
        );
        let context = build_world_entry_context(&model, &[character], 1, 2).unwrap();
        let legacy_bytes = serde_json::to_vec(&context).unwrap();
        assert!(serde_json::to_value(&context)
            .unwrap()
            .get("series_setting")
            .is_none());
        let restored: super::WorldEntryContext = serde_json::from_slice(&legacy_bytes).unwrap();
        assert_eq!(serde_json::to_vec(&restored).unwrap(), legacy_bytes);

        assert_eq!(context.checkpoint_chapter, 1);
        assert_eq!(context.unlocked_through_chapter, 2);
        assert_eq!(context.scheduled_events.len(), 1);
        assert_eq!(context.scheduled_events[0].id, "next");
        assert_eq!(
            context.scheduled_events[0].death_character_ids,
            vec![character_id]
        );
        assert_eq!(context.scheduled_events[0].source_chapters, vec![2]);
        assert_eq!(context.character_goals[0].id, "goal");
        assert_eq!(context.factions[0].id, "guard");
        assert!(build_world_entry_context(&model, &[], 3, 2).is_err());
    }

    #[test]
    fn world_delta_assembles_complete_event_authority() {
        let (mut model, mut direct) = world_event_fixture();
        let mut death_only = direct.clone();
        death_only.id = Uuid::new_v4();
        death_only.first_appearance_chapter = Some(5);
        let mut later_death_copy = death_only.clone();
        later_death_copy.first_appearance_chapter = Some(6);
        direct.first_appearance_chapter = Some(2);
        let mut direct_copy = direct.clone();
        direct_copy.first_appearance_chapter = Some(8);
        let characters = [
            direct.clone(),
            death_only.clone(),
            direct_copy,
            later_death_copy,
        ];

        let mut event = model.content.events[1].clone();
        event.evidence = evidence(9);
        event.evidence.provenance.extend(evidence(7).provenance);
        event.evidence.provenance.extend(evidence(9).provenance);
        model.content.events = vec![event];
        model.content.locations[0].evidence = evidence(1);
        let mut repeated_location = model.content.locations[0].clone();
        repeated_location.evidence = evidence(3);
        model.content.locations.push(repeated_location);
        model.content.factions[0].evidence = evidence(4);
        model.content.deaths[0].evidence = evidence(7);
        let mut another_death = model.content.deaths[0].clone();
        another_death.id = "death-only".into();
        another_death.character_id = death_only.id;
        another_death.evidence = evidence(10);
        model.content.deaths.push(another_death);

        for mask in 0..8 {
            for repeats in [1, 3] {
                for reverse_deaths in [false, true] {
                    let mut candidate = model.clone();
                    let event = &mut candidate.content.events[0];
                    event.character_ids = vec![direct.id; if mask & 1 == 0 { 0 } else { repeats }];
                    event.location_ids =
                        vec!["gate".into(); if mask & 2 == 0 { 0 } else { repeats }];
                    event.faction_ids =
                        vec!["guard".into(); if mask & 4 == 0 { 0 } else { repeats }];
                    let mut deaths = vec![direct.id, death_only.id];
                    if reverse_deaths {
                        candidate.content.deaths.reverse();
                        deaths.reverse();
                    }

                    let project = |candidate: &CanonStoryModel| {
                        super::build_world_source_delta(candidate, &characters, 1, 9, 10).unwrap()
                    };
                    let delta = project(&candidate);
                    let [scheduled] = delta.scheduled_events.as_slice() else {
                        panic!("expected exactly one event for links {mask}");
                    };
                    let expected: Vec<_> = [
                        (1, mask & 2 != 0),
                        (2, true),
                        (3, mask & 2 != 0),
                        (4, mask & 4 != 0),
                        (5, true),
                        (7, true),
                        (8, mask & 1 != 0),
                        (9, true),
                        (10, true),
                    ]
                    .into_iter()
                    .filter_map(|(chapter, included)| included.then_some(chapter))
                    .collect();
                    assert_eq!(scheduled.source_chapters, expected, "links {mask}");
                    assert_eq!(scheduled.definition.source_chapters, [7, 9]);
                    assert_eq!(scheduled.definition.death_character_ids, deaths);
                    assert_eq!(
                        scheduled.definition.character_ids,
                        candidate.content.events[0].character_ids
                    );
                    assert_eq!(
                        scheduled.definition.location_ids,
                        candidate.content.events[0].location_ids
                    );
                    assert_eq!(
                        scheduled.definition.faction_ids,
                        candidate.content.events[0].faction_ids
                    );

                    for fault in 0..6 {
                        let mut withheld = candidate.clone();
                        let event = &mut withheld.content.events[0];
                        match fault {
                            0 => event.character_ids.push(Uuid::nil()),
                            1 => event.location_ids.push("missing".into()),
                            2 => event.faction_ids.push("missing".into()),
                            3 => {
                                event.location_ids.push("future".into());
                                let mut future = withheld.content.locations[0].clone();
                                future.id = "future".into();
                                future.evidence = evidence(11);
                                withheld.content.locations.push(future);
                            }
                            4 => withheld.content.deaths[0].character_id = Uuid::nil(),
                            _ => withheld.content.deaths[0].evidence = evidence(11),
                        }
                        assert!(
                            project(&withheld).scheduled_events.is_empty(),
                            "fault {fault}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn character_grounding_is_scoped_bounded_and_source_ordered() {
        let novel_id = Uuid::new_v4();
        let character_id = Uuid::new_v4();
        let other_id = Uuid::new_v4();
        let evidence = |chapters: &[i32]| SourceEvidence {
            provenance: chapters
                .iter()
                .map(|chapter_number| SourceCitation {
                    chapter_number: *chapter_number,
                    excerpt: format!("第{chapter_number}章证据"),
                })
                .collect(),
            confidence: 1.0,
        };
        let model = CanonStoryModel {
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
                character_goals: vec![
                    CharacterGoal {
                        id: "goal-visible".into(),
                        character_id,
                        description: "守住城门".into(),
                        evidence: evidence(&[2, 1, 2]),
                    },
                    CharacterGoal {
                        id: "goal-other".into(),
                        character_id: other_id,
                        description: "离开城门".into(),
                        evidence: evidence(&[1]),
                    },
                ],
                relationships: vec![
                    CanonRelationship {
                        id: "relationship-visible".into(),
                        from_character_id: character_id,
                        to_character_id: other_id,
                        kind: "盟友".into(),
                        description: "共同守城".into(),
                        evidence: evidence(&[2, 1, 2]),
                    },
                    CanonRelationship {
                        id: "relationship-future".into(),
                        from_character_id: other_id,
                        to_character_id: character_id,
                        kind: "敌手".into(),
                        description: "后来反目".into(),
                        evidence: evidence(&[3]),
                    },
                ],
                deaths: vec![],
                unresolved_threads: vec![],
                ending: CanonEndingSnapshot {
                    summary: "故事结束".into(),
                    character_states: BTreeMap::new(),
                    faction_states: BTreeMap::new(),
                    location_states: BTreeMap::new(),
                    unresolved_thread_ids: vec![],
                    evidence: evidence(&[3]),
                },
            },
            created_at: Utc::now(),
        };
        let mut character = Character::new(novel_id, "守门人".into(), CharacterRole::Protagonist);
        character.id = character_id;
        character.first_appearance_chapter = Some(1);
        let mut other = Character::new(novel_id, "同伴".into(), CharacterRole::Supporting);
        other.id = other_id;
        other.first_appearance_chapter = Some(1);

        let grounding =
            build_character_canon_grounding(&model, &[character, other], character_id, 2).unwrap();

        assert_eq!(grounding.goals.len(), 1);
        assert_eq!(grounding.goals[0].source_chapters, vec![1, 2]);
        assert_eq!(grounding.relationships.len(), 1);
        assert_eq!(grounding.relationships[0].other_character_name, "同伴");
        assert_eq!(grounding.relationships[0].direction, "outgoing");
        assert_eq!(grounding.relationships[0].source_chapters, vec![1, 2]);
    }

    #[test]
    fn source_relationships_require_whole_visible_matching_source_facts() {
        let novel_id = Uuid::new_v4();
        let mut alice = Character::new(novel_id, "Alice".into(), CharacterRole::Protagonist);
        let mut bob = Character::new(novel_id, "Bob".into(), CharacterRole::Supporting);
        alice.first_appearance_chapter = Some(1);
        bob.first_appearance_chapter = Some(1);
        let source = BTreeMap::from([(1, "Alice and Bob founded the library.".to_owned())]);
        let citation = SourceCitation {
            chapter_number: 1,
            excerpt: source[&1].clone(),
        };
        let relationship = CanonRelationship {
            id: "library-colleagues".into(),
            from_character_id: alice.id,
            to_character_id: bob.id,
            kind: "colleagues".into(),
            description: "They founded the library.".into(),
            evidence: SourceEvidence {
                provenance: vec![citation.clone()],
                confidence: 1.0,
            },
        };
        let mut future = relationship.clone();
        future.id = "future".into();
        future.kind = "former colleagues".into();
        future.description = "Their alliance ends in chapter three.".into();
        future.evidence.provenance[0].chapter_number = 3;
        let mut mixed = future.clone();
        mixed.id = "mixed".into();
        mixed.evidence.provenance.push(citation.clone());
        let mut hidden_endpoint = relationship.clone();
        hidden_endpoint.id = "unproven-endpoint".into();
        hidden_endpoint.to_character_id = Uuid::new_v4();
        let mut model = CanonStoryModel {
            id: Uuid::new_v4(),
            novel_id,
            model_version: 1,
            schema_version: CANON_STORY_SCHEMA_VERSION,
            prompt_version: "canon-extraction-v1".into(),
            created_at: Utc::now(),
            content: CanonStoryContent {
                arcs: vec![],
                events: vec![],
                locations: vec![],
                factions: vec![],
                world_rules: vec![],
                character_goals: vec![],
                relationships: vec![relationship.clone(), future, mixed, hidden_endpoint],
                deaths: vec![],
                unresolved_threads: vec![],
                ending: CanonEndingSnapshot {
                    summary: "Future ending.".into(),
                    character_states: BTreeMap::new(),
                    faction_states: BTreeMap::new(),
                    location_states: BTreeMap::new(),
                    unresolved_thread_ids: vec![],
                    evidence: SourceEvidence {
                        provenance: vec![],
                        confidence: 1.0,
                    },
                },
            },
        };
        let characters = vec![alice, bob];
        let graph =
            super::build_source_relationship_graph(&model, &characters, &source, 1).unwrap();
        assert_eq!(graph.relationships.len(), 1);
        assert_eq!(graph.relationships[0].id, "library-colleagues");
        assert_eq!(graph.relationships[0].description, relationship.description);
        assert_eq!(graph.relationships[0].source_citations, vec![citation]);
        assert_eq!(graph.characters.len(), 2);
        let json = serde_json::to_string(&graph).unwrap();
        assert!(!json.contains("Future ending"));
        assert!(!json.contains("alliance ends"));
        assert!(!json.contains("strength"));
        assert!(!json.contains("confidence"));

        model.content.relationships = vec![relationship.clone()];
        let mut malformed = relationship.clone();
        for citations in [
            vec![],
            vec![SourceCitation {
                chapter_number: 0,
                excerpt: source[&1].clone(),
            }],
            vec![SourceCitation {
                chapter_number: 1,
                excerpt: "Missing source text.".into(),
            }],
            vec![relationship.evidence.provenance[0].clone(); 9],
        ] {
            malformed.evidence.provenance = citations;
            model.content.relationships = vec![malformed.clone()];
            assert!(
                super::build_source_relationship_graph(&model, &characters, &source, 1).is_err()
            );
        }
        malformed = relationship.clone();
        malformed.description = "x".repeat(10_001);
        model.content.relationships = vec![malformed];
        assert!(super::build_source_relationship_graph(&model, &characters, &source, 1).is_err());
        model.content.relationships = vec![relationship.clone(), relationship.clone()];
        assert!(super::build_source_relationship_graph(&model, &characters, &source, 1).is_err());
        model.content.relationships = vec![relationship.clone()];
        let mut foreign = characters.clone();
        foreign[0].novel_id = Uuid::new_v4();
        assert!(super::build_source_relationship_graph(&model, &foreign, &source, 1).is_err());
        assert!(
            super::build_source_relationship_graph(&model, &characters, &BTreeMap::new(), 1)
                .is_err()
        );
        model.content.relationships = (0..=super::MAX_CONTEXT_ITEMS)
            .map(|index| {
                let mut item = relationship.clone();
                item.id = format!("relationship-{index}");
                item
            })
            .collect();
        assert_eq!(
            super::build_source_relationship_graph(&model, &characters, &source, 1),
            Err(super::CanonContextError::TooLarge("relationships")),
        );
    }
}
