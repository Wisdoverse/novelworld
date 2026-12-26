use super::*;

fn profile(name: &str, aliases: &[&str], role: &str) -> ExtractedCharacter {
    ExtractedCharacter {
        name: name.into(),
        aliases: aliases.iter().map(|alias| (*alias).into()).collect(),
        role: role.into(),
        description: format!(" Profile of {name} "),
        personality: String::new(),
        background: String::new(),
        speaking_style: String::new(),
        appearance: String::new(),
        first_appearance_chapter: Some(3),
    }
}

#[test]
fn indexed_lookup_matches_linear_lookup_for_generated_owners() {
    let keys = ["Élodie Laurent", "曹爽", "何进"];
    for mask in 0..64 {
        let candidates = keys
            .iter()
            .enumerate()
            .map(|(owner, name)| MergeCandidate {
                character: profile(name, &[], "supporting"),
                key: normalize(name),
                alias_keys: ["the  General", "曹爽"]
                    .into_iter()
                    .enumerate()
                    .filter(|(alias, _)| mask & (1 << (owner * 2 + alias)) != 0)
                    .map(|(_, alias)| normalize(alias))
                    .collect(),
                mentions: 1,
            })
            .collect::<Vec<_>>();
        let index = MergeIndex::from_candidates(&candidates);
        for name in ["ÉLODIE　LAURENT", "the General", "曹爽", "何进", "Unknown"] {
            let key = normalize(name);
            for links in 0..8 {
                let aliases = keys
                    .iter()
                    .enumerate()
                    .filter(|(owner, _)| links & (1 << owner) != 0)
                    .map(|(_, alias)| normalize(alias))
                    .collect();
                assert_eq!(
                    index.resolve(&key, &aliases),
                    resolve_candidate(&key, Some(&aliases), &candidates),
                    "name {name}, owner alias mask {mask}, incoming links {links}"
                );
            }
        }
    }
}

#[test]
fn large_cast_keeps_profile_evidence_and_resolves_only_retained_relationships() {
    let mut characters = (0..52)
        .map(|number| profile(&format!("Filler {number:02}"), &[], "supporting"))
        .collect::<Vec<_>>();
    characters.extend([
        profile("Retained A", &["Shared", "Shared at cap"], "protagonist"),
        profile("Retained B", &["Shared"], "supporting"),
        profile("Discarded", &["Shared at cap", "Dropped Endpoint"], "minor"),
        profile("Retained A", &["Retained B"], "supporting"),
        profile("RETAINED　B", &[], "protagonist"),
        profile("Fresh  Key", &["Retained A"], "supporting"),
        profile("fresh key", &["Late alias"], "supporting"),
        profile("late  alias", &[], "supporting"),
        profile("Shared", &[], "protagonist"),
    ]);
    let relationships = [
        ("Shared at cap", "Retained B", "only remaining owner"),
        ("Discarded", "Retained B", "discarded canonical name"),
        ("Dropped Endpoint", "Retained B", "discarded alias"),
        ("Retained B", "Retained A", "canonical precedence"),
        ("late alias", "Retained B", "only remaining owner"),
        (
            "Shared",
            "Retained B",
            "ambiguous alias created a new profile",
        ),
    ]
    .map(|(from, to, description)| CharacterRelationship {
        from_character: from.into(),
        to_character: to.into(),
        relationship_type: " ally ".into(),
        description: description.into(),
        strength: 50,
        first_appearance_chapter: Some(4),
    });
    let result = merge_extractions(
        ExtractionResult {
            characters: vec![],
            world_summary: " World ".into(),
            genre: " Fantasy ".into(),
            relationships: vec![],
        },
        vec![ChunkExtractionResult {
            characters,
            relationships: relationships.into(),
        }],
    );
    validate_extraction(&result).unwrap();
    let expected_names = ["Retained A", "Retained B", "Shared"]
        .into_iter()
        .map(str::to_owned)
        .chain((0..47).map(|number| format!("Filler {number:02}")))
        .collect::<Vec<_>>();
    assert_eq!(
        result
            .characters
            .iter()
            .map(|c| &c.name)
            .collect::<Vec<_>>(),
        expected_names.iter().collect::<Vec<_>>()
    );
    let first = &result.characters[0];
    assert_eq!(first.description, "Profile of Retained A");
    assert_eq!(
        first.aliases,
        [
            "Shared",
            "Shared at cap",
            "Retained B",
            "Fresh  Key",
            "fresh key",
            "Late alias",
            "late  alias"
        ]
    );
    let second = &result.characters[1];
    assert_eq!(second.role, "protagonist");
    assert_eq!(second.aliases, ["Shared", "RETAINED　B"]);
    let endpoints = result
        .relationships
        .iter()
        .map(|link| (link.from_character.as_str(), link.to_character.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        endpoints,
        [
            ("Retained A", "Retained B"),
            ("Retained B", "Retained A"),
            ("Shared", "Retained B")
        ]
    );
}
