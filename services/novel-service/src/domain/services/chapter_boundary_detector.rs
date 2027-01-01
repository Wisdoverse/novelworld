use std::fmt::Write;

use serde::Deserialize;
use thiserror::Error;

use crate::domain::entities::chapter::Chapter;

const MIN_REPAIR_CHARS: usize = 60_000;
const MAX_REPAIR_CHARS: usize = 220_000;
const MAX_BOUNDARIES: usize = 32;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChapterBoundaryDetection {
    pub boundaries: Vec<ChapterBoundary>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChapterBoundary {
    pub line: usize,
}

#[derive(Debug, Error)]
#[error("{0}")]
pub struct ChapterBoundaryError(String);

pub fn plan_repairs(chapters: &[Chapter]) -> Vec<(usize, usize)> {
    if chapters.len() < 4 {
        return Vec::new();
    }
    let sizes = chapters.iter().map(Chapter::word_count).collect::<Vec<_>>();
    let mut sorted = sizes.clone();
    sorted.sort_unstable();
    let median = sorted[sorted.len() / 2];
    let threshold = MIN_REPAIR_CHARS.max(median.saturating_mul(2));
    let typical_sizes = &sorted[..sorted.partition_point(|&size| size <= threshold)];
    let typical_size = typical_sizes
        .iter()
        .copied()
        .sum::<usize>()
        .checked_div(typical_sizes.len())
        .unwrap_or(MIN_REPAIR_CHARS);

    sizes
        .into_iter()
        .enumerate()
        .filter(|&(_, size)| size > threshold)
        .map(|(index, size)| {
            let expected_parts = size
                .saturating_add(typical_size / 2)
                .checked_div(typical_size.max(1))
                .unwrap_or(2)
                .clamp(2, MAX_BOUNDARIES + 1);
            (index, expected_parts - 1)
        })
        .collect()
}

pub fn build_prompt(
    chapter: &Chapter,
    expected_boundaries: usize,
) -> Result<String, ChapterBoundaryError> {
    let source_chars = chapter.content.chars().count();
    if source_chars > MAX_REPAIR_CHARS {
        return Err(ChapterBoundaryError(format!(
            "oversized chapter repair source exceeds {MAX_REPAIR_CHARS} characters"
        )));
    }
    let mut prompt = String::with_capacity(chapter.content.len() + 1024);
    write!(
        prompt,
        r#"You repair chapter boundaries in damaged plain-text novels.

SOURCE begins at an already known chapter boundary. It may contain later chapters whose heading text was lost during PDF/OCR/TXT conversion.

Return JSON only:
{{"boundaries":[{{"line":123}}]}}

Rules:
- Exclude the first/source chapter; return only the start of each later chapter.
- Return exactly {expected_boundaries} boundaries: the surrounding book's reliable chapters indicate that SOURCE contains {} chapters.
- `line` is the displayed L-number of the first prose line of a later chapter.
- Report only real chapter transitions, not page headers, page numbers, scene changes, letters, quotations, or all-caps dialogue.
- Preserve source order. Return line numbers only; never copy SOURCE text.

SOURCE:
<<<SOURCE_START>>>
"#,
        expected_boundaries + 1,
    )
    .expect("formatting into a String succeeds");
    let mut line_number = 0usize;
    for line in chapter.content.split_inclusive('\n') {
        if line.trim().is_empty() {
            continue;
        }
        line_number += 1;
        write!(prompt, "[L{line_number}] {line}").expect("formatting into a String succeeds");
        if !line.ends_with('\n') {
            prompt.push('\n');
        }
    }
    prompt.push_str("\n<<<SOURCE_END>>>");
    Ok(prompt)
}

fn source_line_starts(source: &str) -> impl Iterator<Item = usize> + '_ {
    let mut offset = 0usize;
    source.split_inclusive('\n').filter_map(move |line| {
        let start = offset;
        offset += line.len();
        line.chars().any(|c| !c.is_whitespace()).then_some(start)
    })
}

pub fn validate_detection(
    detection: &ChapterBoundaryDetection,
    source: &str,
    expected_boundaries: usize,
) -> Result<(), ChapterBoundaryError> {
    validated_offsets(detection, source, expected_boundaries).map(|_| ())
}

fn validated_offsets(
    detection: &ChapterBoundaryDetection,
    source: &str,
    expected_boundaries: usize,
) -> Result<Vec<usize>, ChapterBoundaryError> {
    if expected_boundaries == 0
        || expected_boundaries > MAX_BOUNDARIES
        || detection.boundaries.len() != expected_boundaries
    {
        return Err(ChapterBoundaryError(format!(
            "expected exactly {expected_boundaries} missing chapter boundaries"
        )));
    }
    let lookup_error = || {
        ChapterBoundaryError("boundary line must identify a displayed non-empty source line".into())
    };
    let order_error = || {
        ChapterBoundaryError("boundary lines must be ordered after the source chapter start".into())
    };
    let mut displayed = source_line_starts(source);
    let mut starts = Vec::with_capacity(expected_boundaries + 2);
    starts.push(0);
    let mut previous_line = 0;
    for boundary in &detection.boundaries {
        let index = boundary.line.checked_sub(1).ok_or_else(lookup_error)?;
        let skip = index.checked_sub(previous_line).ok_or_else(order_error)?;
        let position = displayed.nth(skip).ok_or_else(lookup_error)?;
        if position <= *starts.last().expect("source start exists") {
            return Err(order_error());
        }
        starts.push(position);
        previous_line = boundary.line;
    }
    starts.push(source.len());
    if starts
        .windows(2)
        .any(|range| source[range[0]..range[1]].trim().chars().count() <= 100)
    {
        return Err(ChapterBoundaryError(
            "detected chapter content is too short".into(),
        ));
    }
    Ok(starts)
}

pub fn split_chapter(
    chapter: &Chapter,
    detection: &ChapterBoundaryDetection,
    expected_boundaries: usize,
) -> Result<Vec<Chapter>, ChapterBoundaryError> {
    let starts = validated_offsets(detection, &chapter.content, expected_boundaries)?;
    Ok(starts
        .windows(2)
        .enumerate()
        .map(|(index, range)| {
            Chapter::new(
                chapter.novel_id,
                0,
                (index == 0).then(|| chapter.title.clone()).flatten(),
                chapter.content[range[0]..range[1]].trim().to_string(),
            )
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn chapter(content: String) -> Chapter {
        Chapter::new(Uuid::nil(), 1, Some("Chapter One".into()), content)
    }

    #[test]
    fn length_outliers_trigger_repair_without_book_specific_rules() {
        let chapters = vec![
            chapter("a".repeat(30_000)),
            chapter("b".repeat(31_000)),
            chapter("c".repeat(29_000)),
            chapter("d".repeat(79_000)),
            chapter("e".repeat(199_000)),
        ];
        assert_eq!(plan_repairs(&chapters), [(3, 2), (4, 6)]);
    }

    fn legacy_repairs(chapters: &[Chapter], inclusive_threshold: bool) -> Vec<(usize, usize)> {
        if chapters.len() < 4 {
            return Vec::new();
        }
        let lengths = chapters
            .iter()
            .map(|chapter| chapter.content.chars().count())
            .collect::<Vec<_>>();
        let mut sorted = lengths.clone();
        sorted.sort_unstable();
        let threshold = 60_000.max(sorted[sorted.len() / 2] * 2);
        let suspects = lengths
            .iter()
            .enumerate()
            .filter_map(|(index, &length)| {
                (length > threshold || (inclusive_threshold && length == threshold))
                    .then_some(index)
            })
            .collect::<Vec<_>>();
        suspects
            .iter()
            .map(|&index| {
                let typical = lengths
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| !suspects.contains(index))
                    .map(|(_, length)| length)
                    .collect::<Vec<_>>();
                let mean = typical.iter().copied().sum::<usize>() / typical.len();
                let parts = (lengths[index] + mean / 2) / mean.max(1);
                (index, parts.clamp(2, 33) - 1)
            })
            .collect()
    }

    #[test]
    fn repair_plan_matches_original_threshold_and_rounding() {
        let cases = [
            vec![],
            vec![70_000, 1, 200_000],
            vec![0, 0, 0, 80_000],
            vec![1_000, 2_000, 40_000, 80_000],
            vec![20_000, 20_000, 20_001, 70_000],
            vec![20_000, 20_000, 20_000, 60_000, 60_001],
            vec![30_000, 30_000, 31_000, 79_000, 199_000],
        ];
        let generated = (0..24).map(|book| {
            (0..(4 + book % 9))
                .map(|index| (17_003 * (book + 1) * (index + 3)) % 105_011)
                .collect::<Vec<_>>()
        });
        let mut detects_inclusive_threshold = false;
        for lengths in cases.into_iter().chain(generated) {
            let chapters = lengths
                .into_iter()
                .enumerate()
                .map(|(i, length)| chapter(["界", "é", "a", "🌙"][i % 4].repeat(length)))
                .collect::<Vec<_>>();
            let expected = legacy_repairs(&chapters, false);
            assert_eq!(plan_repairs(&chapters), expected);
            detects_inclusive_threshold |= expected != legacy_repairs(&chapters, true);
        }
        assert!(detects_inclusive_threshold);
    }

    #[test]
    fn repair_plan_is_recomputed_after_a_split() {
        let mut chapters = [10_000, 10_000, 40_000, 40_000, 70_000]
            .map(|length| chapter("界".repeat(length)))
            .to_vec();
        chapters.push(chapter(
            [6_001, 6_001, 6_001, 81_001, 80_996]
                .map(|length| "界".repeat(length))
                .join("\n"),
        ));
        assert_eq!(plan_repairs(&chapters), [(5, 4)]);
        let detection = ChapterBoundaryDetection {
            boundaries: (2..=5).map(|line| ChapterBoundary { line }).collect(),
        };
        let source = chapters.pop().unwrap();
        chapters.extend(split_chapter(&source, &detection, 4).unwrap());
        assert_eq!(plan_repairs(&chapters), [(8, 2), (9, 2)]);
    }

    #[test]
    fn source_bound_lines_split_in_order() {
        let anchor =
            "A new morning began beside the silent river, and nobody remembered the warning.";
        let source = format!(
            "CHAPTER ONE\n{}\n{anchor}{}",
            "The first journey continued through the night. ".repeat(8),
            " The second journey crossed the distant hills.".repeat(8)
        );
        let detection = ChapterBoundaryDetection {
            boundaries: vec![ChapterBoundary { line: 3 }],
        };
        let split = split_chapter(&chapter(source), &detection, 1).unwrap();
        assert_eq!(split.len(), 2);
        assert!(split[1].content.starts_with(anchor));
        assert!(split[0].title.is_some());
        assert!(split[1].title.is_none());
    }

    #[test]
    fn empty_detection_is_rejected_for_a_suspicious_segment() {
        let source = "A single long chapter. ".repeat(20);
        let detection = ChapterBoundaryDetection {
            boundaries: Vec::new(),
        };
        assert!(split_chapter(&chapter(source), &detection, 1).is_err());
    }

    #[test]
    fn numbered_source_line_is_mapped_back_to_original_content() {
        let source = format!(
            "{}\nOWL POST\n{}",
            "Before the boundary. ".repeat(12),
            "After the boundary. ".repeat(12)
        );
        let detection = ChapterBoundaryDetection {
            boundaries: vec![ChapterBoundary { line: 2 }],
        };
        let split = split_chapter(&chapter(source), &detection, 1).unwrap();
        assert_eq!(split.len(), 2);
        assert!(split[1].content.starts_with("OWL POST"));
    }

    #[test]
    fn repair_preserves_displayed_bytes_and_ordered_parts() {
        for newline in ["\n", "\r\n"] {
            for final_newline in ["", newline] {
                let lines = ["界", "é", "🌙", "界"].map(|text| format!("  {}", text.repeat(101)));
                let source = lines.join(&format!("{newline}　{newline}")) + final_newline;
                let chapter = chapter(source);
                let mut numbered = String::new();
                for (index, line) in lines.iter().enumerate() {
                    let ending = if index == 3 && final_newline.is_empty() {
                        "\n"
                    } else {
                        newline
                    };
                    write!(numbered, "[L{}] {line}{ending}", index + 1).unwrap();
                }
                for mask in 1u32..8 {
                    let selected = (1..4).filter(|index| mask & (1 << (index - 1)) != 0);
                    let detection = ChapterBoundaryDetection {
                        boundaries: selected
                            .clone()
                            .map(|index| ChapterBoundary { line: index + 1 })
                            .collect(),
                    };
                    let count = mask.count_ones() as usize;
                    let prompt = build_prompt(&chapter, count).unwrap();
                    assert!(prompt.contains(&format!("Return exactly {count} boundaries")));
                    assert_eq!(
                        prompt.split_once("<<<SOURCE_START>>>\n").unwrap().1,
                        format!("{numbered}\n<<<SOURCE_END>>>"),
                    );
                    validate_detection(&detection, &chapter.content, count).unwrap();
                    let split = split_chapter(&chapter, &detection, count).unwrap();
                    let bounds = [0]
                        .into_iter()
                        .chain(selected)
                        .chain([lines.len()])
                        .collect::<Vec<_>>();
                    assert_eq!(split.len(), count + 1);
                    for (index, (part, range)) in split.iter().zip(bounds.windows(2)).enumerate() {
                        assert_eq!(
                            part.content,
                            lines[range[0]..range[1]]
                                .join(&format!("{newline}　{newline}"))
                                .trim()
                        );
                        assert_eq!(
                            part.title,
                            if index == 0 {
                                chapter.title.clone()
                            } else {
                                None
                            }
                        );
                        assert_eq!((part.novel_id, part.chapter_number), (chapter.novel_id, 0));
                        assert!(
                            !part.is_key_node
                                && part.summary.is_none()
                                && part.key_node_description.is_none()
                        );
                    }
                }
            }
        }
        let source = chapter("🌙".repeat(220_000));
        assert!(build_prompt(&source, 1).is_ok());
        let oversized = chapter(source.content + "a");
        assert_eq!(
            build_prompt(&oversized, 1).unwrap_err().to_string(),
            "oversized chapter repair source exceeds 220000 characters",
        );

        for cuts in [32, 33] {
            let source = chapter(vec!["界".repeat(101); cuts + 1].join("\n"));
            let detection = ChapterBoundaryDetection {
                boundaries: (2..=cuts + 1)
                    .map(|line| ChapterBoundary { line })
                    .collect(),
            };
            let validation = validate_detection(&detection, &source.content, cuts);
            let split = split_chapter(&source, &detection, cuts);
            if cuts == 32 {
                validation.unwrap();
                assert_eq!(split.unwrap().len(), 33);
            } else {
                let error = "expected exactly 33 missing chapter boundaries";
                assert_eq!(validation.unwrap_err().to_string(), error);
                assert_eq!(split.unwrap_err().to_string(), error);
            }
        }
    }

    #[test]
    fn repair_rejects_invalid_requests_before_short_content() {
        let line_error = "boundary line must identify a displayed non-empty source line";
        let order_error = "boundary lines must be ordered after the source chapter start";
        let short_error = "detected chapter content is too short";
        for first_length in [100, 101] {
            for leading in ["", "\r\n　\n"] {
                let source = chapter(format!(
                    "{leading}{}\n{}",
                    "🌙".repeat(first_length),
                    "界".repeat(101)
                ));
                for (lines, expected, error) in [
                    (&[2, 0][..], 2, Some(line_error)),
                    (&[2, 4], 2, Some(line_error)),
                    (&[2, usize::MAX], 2, Some(line_error)),
                    (
                        &[1, 999],
                        2,
                        Some(if leading.is_empty() {
                            order_error
                        } else {
                            line_error
                        }),
                    ),
                    (&[2, 2], 2, Some(order_error)),
                    (&[2, 1], 2, Some(order_error)),
                    (
                        &[1],
                        1,
                        Some(if leading.is_empty() {
                            order_error
                        } else {
                            short_error
                        }),
                    ),
                    (&[2], 1, (first_length == 100).then_some(short_error)),
                    (
                        &[],
                        1,
                        Some("expected exactly 1 missing chapter boundaries"),
                    ),
                    (
                        &[],
                        0,
                        Some("expected exactly 0 missing chapter boundaries"),
                    ),
                ] {
                    let detection = ChapterBoundaryDetection {
                        boundaries: lines.iter().map(|&line| ChapterBoundary { line }).collect(),
                    };
                    let validation = validate_detection(&detection, &source.content, expected);
                    let split = split_chapter(&source, &detection, expected);
                    assert_eq!(
                        validation.err().map(|err| err.to_string()).as_deref(),
                        error
                    );
                    assert_eq!(split.err().map(|err| err.to_string()).as_deref(), error);
                }
            }
        }
    }

    #[test]
    fn nonexistent_and_unordered_lines_are_rejected() {
        let source = format!(
            "{}\n{}",
            "Repeated boundary text is deliberately long enough for validation.".repeat(3),
            "Repeated boundary text is deliberately long enough for validation.".repeat(3)
        );
        let nonexistent = ChapterBoundaryDetection {
            boundaries: vec![ChapterBoundary { line: 99 }],
        };
        assert!(validate_detection(&nonexistent, &source, 1).is_err());

        let unordered = ChapterBoundaryDetection {
            boundaries: vec![ChapterBoundary { line: 2 }, ChapterBoundary { line: 1 }],
        };
        assert!(validate_detection(&unordered, &source, 2).is_err());
    }
}
