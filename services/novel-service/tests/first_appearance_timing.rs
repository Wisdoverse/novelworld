use std::{hint::black_box, time::Instant};

use novel_service::domain::{
    entities::chapter::Chapter,
    services::character_extractor::{find_first_appearance, ExtractedCharacter},
};
use serde_json::json;
use uuid::Uuid;

#[test]
#[ignore = "Run with --release --ignored --nocapture to measure the import lookup"]
fn measure_first_appearance() {
    let other_names = [
        "Harriet",
        "Benedict",
        "Louisa",
        "Eleanor",
        "Philip",
        "Marianne",
        "The Ferryman",
        "林清远",
        "裴先生",
        "白夫人",
        "柳如烟",
        "钟掌柜",
        "陆怀安",
        "方先生",
    ];
    for (name, longer, mention, quiet) in [
        (
            "Ann",
            "Ann-Marie",
            "At dusk Ann-Marie brought the ledger to Harriet, who was waiting by the old bridge. ",
            "At dusk Benedict brought the ledger to Harriet, who was waiting by the old bridge. ",
        ),
        (
            "张翼",
            "张翼德",
            "傍晚，张翼德将账本带到石桥边，林清远收起油纸伞，正等着过河的人。",
            "傍晚，裴先生将账本带到石桥边，林清远收起油纸伞，正等着过河的人。",
        ),
    ] {
        let cast: Vec<ExtractedCharacter> = [name, longer]
            .into_iter()
            .chain(other_names)
            .map(|name| {
                serde_json::from_value(json!({"name": name, "aliases": [], "role": "supporting"}))
                    .unwrap()
            })
            .collect();
        let covered = mention.repeat(128);
        for (case, text, expected) in [
            ("early", format!("{name}. {covered}"), Some(1)),
            ("late", format!("{covered} {name}."), Some(1)),
            ("covered", covered, None),
            ("absent", quiet.repeat(128), None),
        ] {
            let size = text.len();
            let chapters = [Chapter::new(Uuid::nil(), 1, None, text)];
            let lookup = || find_first_appearance(black_box(&cast[0]), &cast, &chapters);
            assert_eq!(lookup(), expected);
            let mut samples = [0; 11];
            for sample in &mut samples {
                let start = Instant::now();
                for _ in 0..8 {
                    assert_eq!(black_box(lookup()), expected);
                }
                *sample = start.elapsed().as_nanos() / 8;
            }
            samples.sort_unstable();
            println!(
                "{name} {case} {size} bytes {} ns/lookup",
                samples[samples.len() / 2]
            );
        }
    }
}
