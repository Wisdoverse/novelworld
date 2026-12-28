use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::domain::events::NovelEvent;
use crate::domain::value_objects::{DeviationMode, NovelStatus};

/// Novel aggregate root.
/// DDD: the aggregate root maintains invariants, and all state changes go through its methods.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Novel {
    pub id: Uuid,
    /// Immutable uploader attribution. Access is granted by the user's shelf,
    /// never by comparing this value.
    #[serde(skip_serializing)]
    pub user_id: Uuid,
    pub title: String,
    pub author: Option<String>,
    pub cover_url: Option<String>,
    pub description: Option<String>,
    pub world_summary: Option<String>,
    pub genre: Option<String>,
    /// Internal object-storage locator. Public Novel responses must never
    /// expose uploader identifiers or storage namespace details.
    #[serde(skip_serializing)]
    pub file_key: Option<String>,
    pub total_chapters: i32,
    pub status: NovelStatus,
    #[serde(serialize_with = "serialize_public_parse_error")]
    pub parse_error: Option<String>,
    pub deviation_mode: DeviationMode,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,

    #[serde(skip)]
    pub domain_events: Vec<NovelEvent>,
}

/// Historic rows may predate static import errors. Never serialize their raw
/// provider or internal text into an authenticated reader response.
pub fn public_parse_error(error: Option<&str>) -> Option<&str> {
    error.map(|error| match error {
        "The retained source file is missing; re-upload the source"
        | "Source storage is unavailable; retry the import"
        | "No parsed chapters are available; re-upload the source"
        | "The retained source file cannot be parsed; re-upload the source"
        | "Import provider budget exhausted; re-upload the source"
        | "Import exceeded the processing budget; re-upload a shorter source"
        | "AI response reached its output limit; import a shorter source"
        | "AI provider balance is unavailable; contact the site administrator before retrying"
        | "AI provider balance is unavailable; contact the site administrator, then re-upload the source"
        | "AI provider rejected the request; contact the site administrator before retrying"
        | "AI provider rejected the request; contact the site administrator, then re-upload the source"
        | "Chapter boundary analysis did not finish; retry the import"
        | "Character analysis did not finish; retry the import"
        | "Story model analysis did not finish; retry the import"
        | "AI request for story model analysis failed; retry the import"
        | "AI story model response could not be validated; retry the import"
        | "AI story model response could not be validated; re-upload the source"
        | "Story model checkpoint could not be saved; retry the import"
        | "Previous import failed; retry or re-upload the source"
        | "Import processing failed; retry the import" => error,
        _ => "Import processing failed; retry the import",
    })
}

fn serialize_public_parse_error<S: serde::Serializer>(
    error: &Option<String>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    public_parse_error(error.as_deref()).serialize(serializer)
}

impl Novel {
    /// Factory method that creates a novel in the pending state.
    pub fn create(user_id: Uuid, title: String, author: Option<String>) -> Self {
        let now = Utc::now();
        let mut novel = Self {
            id: Uuid::new_v4(),
            user_id,
            title,
            author,
            cover_url: None,
            description: None,
            world_summary: None,
            genre: None,
            file_key: None,
            total_chapters: 0,
            status: NovelStatus::Pending,
            parse_error: None,
            deviation_mode: DeviationMode::Canon,
            created_at: now,
            updated_at: now,
            domain_events: vec![],
        };
        novel.domain_events.push(NovelEvent::Created {
            novel_id: novel.id,
            user_id,
        });
        novel
    }

    /// Start parsing.
    pub fn start_parsing(&mut self) {
        self.status = NovelStatus::Parsing;
        self.parse_error = None;
        self.updated_at = Utc::now();
    }

    /// Mark parsing as complete.
    pub fn mark_ready(&mut self, total_chapters: i32, world_summary: String, genre: String) {
        self.status = NovelStatus::Ready;
        self.total_chapters = total_chapters;
        self.world_summary = Some(world_summary);
        self.genre = Some(genre);
        self.updated_at = Utc::now();
        self.domain_events.push(NovelEvent::ParseCompleted {
            novel_id: self.id,
            total_chapters,
        });
    }

    /// Persist completed source enrichment while canonical extraction is still running.
    pub fn record_enrichment(&mut self, total_chapters: i32, world_summary: String, genre: String) {
        self.total_chapters = total_chapters;
        self.world_summary = Some(world_summary);
        self.genre = Some(genre);
        self.updated_at = Utc::now();
    }

    /// Mark parsing as failed.
    pub fn mark_error(&mut self, error: String) {
        self.status = NovelStatus::Error;
        self.parse_error = Some(error.clone());
        self.updated_at = Utc::now();
        self.domain_events.push(NovelEvent::ParseFailed {
            novel_id: self.id,
            error,
        });
    }

    /// Set the story deviation mode.
    pub fn set_deviation_mode(&mut self, mode: DeviationMode) {
        self.deviation_mode = mode;
        self.updated_at = Utc::now();
    }

    pub fn retain_source_file(&mut self, key: String) {
        self.file_key = Some(key);
        self.updated_at = Utc::now();
    }

    /// Take and clear domain events.
    pub fn take_events(&mut self) -> Vec<NovelEvent> {
        std::mem::take(&mut self.domain_events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_serialization_preserves_legacy_guidance_and_redacts_near_matches() {
        let mut novel = Novel::create(Uuid::nil(), "Source".into(), None);
        let legacy = "Previous import failed; retry or re-upload the source";
        let fallback = "Import processing failed; retry the import";
        let mut check = |stored: Option<&str>, expected: Option<&str>| {
            novel.parse_error = stored.map(str::to_owned);
            let value = serde_json::to_value(&novel).unwrap();
            assert_eq!(
                value.get("parse_error"),
                Some(&serde_json::json!(expected)),
                "{stored:?}"
            );
            novel.parse_error = serde_json::from_value(value["parse_error"].clone()).unwrap();
            assert_eq!(serde_json::to_value(&novel).unwrap(), value, "{stored:?}");
        };
        check(None, None);
        check(Some(legacy), Some(legacy));
        check(Some(fallback), Some(fallback));
        for near_match in [
            format!("{legacy}: private provider detail"),
            format!("private provider detail: {legacy}"),
            format!(" \t{legacy}\n"),
            format!("{legacy}\u{00a0}"),
            legacy.replace('-', "‑"),
            "私有详情".into(),
            String::new(),
        ] {
            check(Some(&near_match), Some(fallback));
        }
        for boundary in legacy
            .char_indices()
            .map(|(index, _)| index)
            .chain([legacy.len()])
        {
            let (before, after) = legacy.split_at(boundary);
            let private = format!("{before}[private provider detail]{after}");
            check(Some(&private), Some(fallback));
        }
    }

    #[test]
    fn public_serialization_omits_internal_ownership_and_storage_fields() {
        let mut novel = Novel::create(Uuid::new_v4(), "Private source".into(), None);
        novel.retain_source_file("source-files/private-user/private-novel".into());
        novel.parse_error = Some("private provider response: /internal/path".into());

        let value = serde_json::to_value(novel).unwrap();

        assert!(value.get("user_id").is_none());
        assert!(value.get("file_key").is_none());
        assert_eq!(value["title"], "Private source");
        assert_eq!(
            value["parse_error"],
            "Import processing failed; retry the import"
        );
    }
}
