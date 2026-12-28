use std::sync::LazyLock;

use anyhow::Result;
use regex::Regex;

use crate::domain::entities::chapter::Chapter;
use uuid::Uuid;

/// Novel parsing domain service.
/// Splits raw text into chapters.
pub struct NovelParserService;

impl NovelParserService {
    /// Detect and split chapters automatically.
    pub fn parse_chapters(novel_id: Uuid, raw_text: &str) -> Result<Vec<Chapter>> {
        static PATTERNS: [(Option<char>, LazyLock<Option<Regex>>); 4] = [
            (
                Some('第'),
                LazyLock::new(|| {
                    Regex::new(r"(?m)^第[零一二三四五六七八九十百千\d]+[章节回部集卷篇][^\n]*$")
                        .ok()
                }),
            ),
            (
                None,
                LazyLock::new(|| {
                    Regex::new(r"(?im)^[ \t\u{3000}]*-?[ \t\u{3000}]*chapter[ \t\u{3000}]+(?:\d+(?:[ \t\u{3000}]+[^\r\n]{1,100})?|[a-z](?:[ \t\u{3000}]*[a-z]){1,24})(?:[ \t\u{3000}]*[-:][ \t\u{3000}]*[^\r\n]{0,100})?[ \t\u{3000}]*-?[ \t\u{3000}]*\r?$").ok()
                }),
            ),
            (
                Some('.'),
                LazyLock::new(|| Regex::new(r"(?m)^\d+\.[^\n]{0,50}$").ok()),
            ),
            (
                Some('【'),
                LazyLock::new(|| Regex::new(r"(?m)^【[^】]+】$").ok()),
            ),
        ];
        // Two heading matches require at least two line starts.
        if raw_text.contains('\n') {
            for (marker, pattern) in &PATTERNS {
                // Both headings need their literal marker, regardless of the intervening text.
                if marker.is_some_and(|c| raw_text.matches(c).nth(1).is_none()) {
                    continue;
                }
                let Some(re) = pattern.as_ref() else {
                    continue;
                };
                let splits: Vec<_> = re.find_iter(raw_text).collect();
                if splits.len() >= 2 {
                    return Ok(Self::split_by_matches(novel_id, raw_text, &splits));
                }
            }
        }

        // If no chapter structure is detected, split into 3,000-character chunks.
        Ok(Self::split_by_length(novel_id, raw_text, 3000))
    }

    fn split_by_matches(novel_id: Uuid, text: &str, matches: &[regex::Match]) -> Vec<Chapter> {
        let mut chapters = Vec::new();
        for (i, m) in matches.iter().enumerate() {
            let start = m.start();
            let end = if i + 1 < matches.len() {
                matches[i + 1].start()
            } else {
                text.len()
            };
            let title = m.as_str().trim().to_string();
            let content = text[start..end].trim().to_string();
            if !content.is_empty() {
                // Number chapters in retained order. Skipped table-of-contents pages must not
                // leave gaps, or the import will reject the novel as discontinuous.
                let ch = Chapter::new(novel_id, (chapters.len() + 1) as i32, Some(title), content);
                // Skip chapters shorter than 100 characters; they may be table-of-contents entries.
                if ch.word_count() > 100 {
                    chapters.push(ch);
                }
            }
        }
        chapters
    }

    fn split_by_length(novel_id: Uuid, mut rest: &str, chunk_size: usize) -> Vec<Chapter> {
        let mut chapters = Vec::new();
        while !rest.is_empty() {
            let end = rest
                .char_indices()
                .nth(chunk_size)
                .map_or(rest.len(), |(offset, _)| offset);
            let (content, suffix) = rest.split_at(end);
            let number = (chapters.len() + 1) as i32;
            chapters.push(Chapter::new(
                novel_id,
                number,
                Some(format!("第{number}章")),
                content.to_owned(),
            ));
            rest = suffix;
        }
        chapters
    }
}
