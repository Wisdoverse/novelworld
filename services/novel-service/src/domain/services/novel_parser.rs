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
                if let Some(chapters) =
                    Self::split_by_matches(novel_id, raw_text, re.find_iter(raw_text))
                {
                    return Ok(chapters);
                }
            }
        }

        // If no chapter structure is detected, split into 3,000-character chunks.
        Ok(Self::split_by_length(novel_id, raw_text, 3000))
    }

    fn split_by_matches<'t>(
        novel_id: Uuid,
        text: &'t str,
        matches: impl Iterator<Item = regex::Match<'t>>,
    ) -> Option<Vec<Chapter>> {
        let mut matches = matches.peekable();
        let mut current = matches.next()?;
        matches.peek()?;
        let mut chapters = Vec::new();
        loop {
            let next = matches.next();
            let end = next.map_or(text.len(), |heading| heading.start());
            let content = text[current.start()..end].trim();
            // A UTF-8 scalar occupies at most four bytes.
            const MIN_SCALARS: usize = 100;
            if content.len() > 4 * MIN_SCALARS || content.chars().nth(MIN_SCALARS).is_some() {
                chapters.push(Chapter::new(
                    novel_id,
                    (chapters.len() + 1) as i32,
                    Some(current.as_str().trim().to_owned()),
                    content.to_owned(),
                ));
            }
            let Some(next) = next else {
                return Some(chapters);
            };
            current = next;
        }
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
