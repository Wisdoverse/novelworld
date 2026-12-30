use crate::domain::entities::chapter::chapters_are_importable;
use crate::domain::entities::novel::Novel;
use crate::domain::services::novel_parser::NovelParserService;
use crate::domain::value_objects::{AvatarStatus, CharacterRole, DeviationMode, NovelStatus};
use uuid::Uuid;

#[test]
fn test_chapter_split_chinese_headers() {
    let text = r#"第一章 少年出山

林枫站在山巅，眺望远方的城市。他知道，属于自己的旅程即将开始。师父说过，山下的世界远比山上复杂。但他不怕。他收拾好行囊，踏上了下山的路。一路上鸟鸣花香，春意盎然。他走了整整一天，终于看到了城门。城门上写着三个大字。

第二章 初入江湖

城里的一切对林枫来说都很新鲜。高楼大厦、车水马龙，与山中的宁静截然不同。他在客栈住了下来，准备明天去武馆报名。客栈掌柜是个和蔼的老人，给了他一碗热汤。林枫喝完汤，感到浑身暖洋洋的。他躺在床上，想着明天的事情，不知不觉就睡着了。

第三章 风云际会

第二天一早，林枫来到了城中最大的武馆。门口排着长队，都是来报名的年轻人。他注意到人群中有一个气质不凡的少女，身穿白色长裙，手持一柄长剑。少女回头看了他一眼，嘴角微微上扬。林枫心想，这江湖果然有趣得很。"#;

    let novel_id = Uuid::new_v4();
    let chapters = NovelParserService::parse_chapters(novel_id, text).unwrap();

    assert_eq!(chapters.len(), 3);
    assert_eq!(chapters[0].chapter_number, 1);
    assert_eq!(chapters[1].chapter_number, 2);
    assert_eq!(chapters[2].chapter_number, 3);
    assert!(chapters[0].title.as_ref().unwrap().contains("少年出山"));
    assert!(chapters[0].content.contains("林枫"));
}

#[test]
fn test_chapter_split_english_headers() {
    let text = r#"Chapter 1 The Beginning

Once upon a time in a land far away, there lived a young hero. He was brave and kind. The village loved him dearly. He spent his days training with the old master who taught him everything he knew about swordsmanship and the ancient arts. Every morning he would wake before dawn and practice his forms.

Chapter 2 The Journey

The hero set out on a grand adventure. He traveled through forests and over mountains. Along the way he met many friends and faced many challenges. Each day brought new surprises and new lessons to learn.

Chapter 3 The Return

After many months the hero finally returned home. He was stronger and wiser. The village celebrated his return with a great feast that lasted three days and three nights."#;

    let novel_id = Uuid::new_v4();
    let chapters = NovelParserService::parse_chapters(novel_id, text).unwrap();

    assert_eq!(chapters.len(), 3);
    assert!(chapters[0]
        .title
        .as_ref()
        .unwrap()
        .contains("The Beginning"));
}

#[test]
fn test_chapter_split_mixed_english_number_styles_and_indentation() {
    let body =
        "The students crossed the old castle and continued their journey together. ".repeat(3);
    let text = format!(
        "\u{3000}\u{3000}CHAPTER ONE\n{body}\n\
         - CHAPTER T W o -\n{body}\n\
         Chapter sixteen, this is ordinary prose and not a heading.\n{body}\n\
         Chapter 3: The Third Trial\n{body}\n\
         CHAPTER FOUR - THE RETURN\n{body}"
    );

    let chapters = NovelParserService::parse_chapters(Uuid::new_v4(), &text).unwrap();

    assert_eq!(chapters.len(), 4);
    assert!(chapters[0].title.as_ref().unwrap().contains("CHAPTER ONE"));
    assert!(chapters[1].title.as_ref().unwrap().contains("T W o"));
    assert!(chapters[1].content.contains("ordinary prose"));
    assert!(chapters[2].title.as_ref().unwrap().contains("Chapter 3"));
}

#[test]
fn test_chapter_split_renumbers_after_dropping_short_chapters() {
    let body = "The hero walked on through the quiet valley for a very long while, \
                thinking about everything that had happened along the way.";
    let text = format!(
        "Chapter 1 The Beginning\n\n{body}\n\n\
         Chapter 2 Contents\n\nA short table of contents.\n\n\
         Chapter 3 The Return\n\n{body}"
    );

    let chapters = NovelParserService::parse_chapters(Uuid::new_v4(), &text).unwrap();

    assert_eq!(chapters.len(), 2);
    assert_eq!(chapters[0].chapter_number, 1);
    assert_eq!(chapters[1].chapter_number, 2);
    assert!(chapters[1].title.as_ref().unwrap().contains("The Return"));
    assert!(chapters_are_importable(&chapters));
}

#[test]
fn test_chapter_split_retained_sections_property() {
    let title_families = [
        ["第一章 初见", "第二章 重逢", "第三章 归来"],
        [
            "Chapter 1 The Beginning",
            "Chapter 2: The Journey",
            "Chapter 3",
        ],
        [
            "　CHAPTER ONE",
            "- cHaPtEr T W o -",
            "CHAPTER THREE - THE RETURN",
        ],
        ["1. The Beginning", "2. The Journey", "3. The Return"],
        ["【初见】", "【重逢】", "【归来】"],
    ];
    let novel_id = Uuid::nil();
    for (titles, fill, dropped) in title_families.into_iter().flat_map(|titles| {
        ['x', 'é', '界', '🎉']
            .into_iter()
            .flat_map(move |fill| [(titles, fill, 99), (titles, fill, 100)])
    }) {
        for retained in 0..8 {
            let mut text = String::from("Ignored preface.\r\n");
            let mut expected = Vec::new();
            for (index, title) in titles.into_iter().enumerate() {
                let survives = retained & (1 << index) != 0;
                let scalar_count = if survives { 101 } else { dropped };
                let body: String =
                    std::iter::repeat_n(fill, scalar_count - title.trim().chars().count() - 2)
                        .collect();
                let section = format!("{title}\n\t{body}");
                text.push_str(&section);
                text.push_str("　 \r\n\r\n");
                if survives {
                    expected.push((title.trim(), section.trim().to_owned()));
                }
            }

            let chapters = NovelParserService::parse_chapters(novel_id, &text).unwrap();
            assert_eq!(
                chapters.len(),
                expected.len(),
                "{titles:?}, mask {retained}"
            );
            for (number, (chapter, (title, content))) in (1..).zip(chapters.iter().zip(expected)) {
                assert_eq!(
                    chapter.chapter_number, number,
                    "{titles:?}, mask {retained}"
                );
                assert_eq!(chapter.novel_id, novel_id);
                assert_eq!(chapter.title.as_deref(), Some(title));
                assert_eq!(chapter.content, content);
                assert_eq!(chapter.word_count(), 101);
            }
            assert_eq!(chapters_are_importable(&chapters), retained != 0);
        }
    }
}

#[test]
fn test_chapter_split_takes_first_pattern_even_when_all_sections_are_dropped() {
    let body = "界".repeat(150);
    let text = format!("Chapter 1\n{body}\nChapter 2\n{body}\n第一章\n第二章\n");
    let chapters = NovelParserService::parse_chapters(Uuid::nil(), &text).unwrap();
    assert!(chapters.is_empty());
}

#[test]
fn test_chapter_split_fallback_by_length() {
    let novel_id = Uuid::nil();
    for len in [0, 1, 2999, 3000, 3001, 5999, 6000, 6001, 10000] {
        for offset in 0..5 {
            let chars: Vec<_> = ['a', 'é', '界', '🎉', ' ']
                .into_iter()
                .cycle()
                .skip(offset)
                .take(len)
                .collect();
            let text: String = chars.iter().collect();
            let chapters = NovelParserService::parse_chapters(novel_id, &text).unwrap();
            assert_eq!(
                chapters.len(),
                len.div_ceil(3000),
                "length {len}, offset {offset}"
            );
            assert_eq!(
                chapters
                    .iter()
                    .map(|chapter| chapter.content.as_str())
                    .collect::<String>(),
                text,
            );
            for (number, (chapter, expected)) in (1..).zip(chapters.iter().zip(chars.chunks(3000)))
            {
                assert_eq!(chapter.chapter_number, number);
                assert_eq!(chapter.novel_id, novel_id);
                assert_eq!(chapter.title, Some(format!("第{number}章")));
                assert!(chapter.content.chars().eq(expected.iter().copied()));
            }
        }
    }
}

#[test]
fn test_chapter_split_fallback_for_ascii_and_a_single_heading() {
    let prefix = "Preface.\nChapter 1: Arrival\n";
    let prose = "We waited for the ferry.\nThe water was quiet.\n".repeat(85);
    for text in [
        "a".repeat(10_000),
        "Chapter 1: Arrival".to_owned(),
        format!("{prefix}{prose}"),
    ] {
        let chapters = NovelParserService::parse_chapters(Uuid::nil(), &text).unwrap();
        assert_eq!(chapters.len(), text.len().div_ceil(3000));
        for (number, (chapter, expected)) in
            (1..).zip(chapters.iter().zip(text.as_bytes().chunks(3000)))
        {
            assert_eq!(chapter.chapter_number, number);
            assert_eq!(chapter.title, Some(format!("第{number}章")));
            assert_eq!(chapter.content.as_bytes(), expected);
        }
    }
}

#[test]
fn test_chapter_split_two_adjacent_headings_without_prose() {
    for text in [
        "第一章\n第二章",
        "Chapter One\nChapter Two",
        "1.\n2.",
        "【甲】\n【乙】",
    ] {
        let chapters = NovelParserService::parse_chapters(Uuid::nil(), text).unwrap();
        assert!(chapters.is_empty(), "{text:?}");
    }
}

#[test]
fn test_chapter_split_fallback_for_unanchored_markers() {
    for text in [
        "A pause.\nThe text quotes 第一章 and 【甲】",
        "A pause. Another pause.\nThe text quotes 第一章 and 第二章 and 【甲】 and 【乙】",
    ] {
        let chapters = NovelParserService::parse_chapters(Uuid::nil(), text).unwrap();
        assert_eq!(chapters.len(), 1);
        assert_eq!(chapters[0].title.as_deref(), Some("第1章"));
        assert_eq!(chapters[0].content, text);
    }
}

#[test]
fn test_novel_status_transitions() {
    let mut novel = Novel::create(Uuid::new_v4(), "Test".into(), None);
    assert!(matches!(novel.status, NovelStatus::Pending));

    novel.start_parsing();
    assert!(matches!(novel.status, NovelStatus::Parsing));

    novel.record_enrichment(10, "A fantasy world.".into(), "fantasy".into());
    assert!(matches!(novel.status, NovelStatus::Parsing));
    assert_eq!(novel.total_chapters, 10);

    novel.mark_ready(10, "A fantasy world.".into(), "fantasy".into());
    assert!(matches!(novel.status, NovelStatus::Ready));
    assert_eq!(novel.total_chapters, 10);
    assert!(novel.world_summary.is_some());
    assert_eq!(novel.genre.as_deref(), Some("fantasy"));
}

#[test]
fn test_novel_error_status() {
    let mut novel = Novel::create(Uuid::new_v4(), "Broken".into(), None);
    novel.start_parsing();
    novel.mark_error("Parse failed".into());

    assert!(matches!(novel.status, NovelStatus::Error));
    assert_eq!(novel.parse_error.as_deref(), Some("Parse failed"));
}

#[test]
fn test_deviation_mode() {
    let mut novel = Novel::create(Uuid::new_v4(), "Test".into(), None);
    assert!(matches!(novel.deviation_mode, DeviationMode::Canon));

    novel.set_deviation_mode(DeviationMode::Creative);
    assert!(matches!(novel.deviation_mode, DeviationMode::Creative));
}

#[test]
fn api_enums_serialize_as_lowercase_contract_values() {
    assert_eq!(
        serde_json::to_string(&NovelStatus::Error).unwrap(),
        "\"error\""
    );
    assert_eq!(
        serde_json::to_string(&DeviationMode::Canon).unwrap(),
        "\"canon\""
    );
    assert_eq!(
        serde_json::to_string(&CharacterRole::Supporting).unwrap(),
        "\"supporting\""
    );
    assert_eq!(
        serde_json::to_string(&AvatarStatus::Ready).unwrap(),
        "\"ready\""
    );
}

#[test]
fn test_character_role_str_roundtrip() {
    for (role, expected) in [
        (CharacterRole::Protagonist, "protagonist"),
        (CharacterRole::Antagonist, "antagonist"),
        (CharacterRole::Supporting, "supporting"),
        (CharacterRole::Minor, "minor"),
    ] {
        assert_eq!(role.to_str(), expected);
        assert_eq!(CharacterRole::from_str(expected), role);
    }
}

#[test]
fn test_chapter_word_count() {
    use crate::domain::entities::chapter::Chapter;

    let ch = Chapter::new(Uuid::new_v4(), 1, Some("Test".into()), "Hello World".into());
    assert_eq!(ch.word_count(), 11);
}

#[test]
fn test_domain_events() {
    let mut novel = Novel::create(Uuid::new_v4(), "Test".into(), None);
    let events = novel.take_events();
    assert_eq!(events.len(), 1);

    novel.mark_ready(5, "summary".into(), "fantasy".into());
    let events = novel.take_events();
    assert_eq!(events.len(), 1);

    let events = novel.take_events();
    assert_eq!(events.len(), 0);
}

#[test]
fn node_detection_prompt_has_a_total_budget_and_keeps_endpoints() {
    use crate::domain::services::node_detector::build_node_detection_prompt;

    let content = "界".repeat(1_000);
    let chapters: Vec<_> = (1..=100).map(|number| (number, content.as_str())).collect();
    let prompt = build_node_detection_prompt(&"T".repeat(2_000), &chapters);

    assert!(prompt.len() < 25_000);
    assert!(prompt.contains("第 1 章："));
    assert!(prompt.contains("第 100 章："));
    assert!(prompt.contains("必须全部使用自然的简体中文"));
    assert!(prompt.contains("不能替原著角色作决定"));
}
