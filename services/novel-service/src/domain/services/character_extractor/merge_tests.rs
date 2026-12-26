use super::*;

// The resolver and merge sequence from 1ff2287 serve as the differential oracle.
fn linear_resolve(
    key: &str,
    incoming_aliases: Option<&HashSet<String>>,
    candidates: &[MergeCandidate],
) -> Option<usize> {
    if let Some(index) = candidates.iter().position(|candidate| candidate.key == key) {
        return Some(index);
    }
    let mut matches = candidates.iter().enumerate().filter(|(_, candidate)| {
        candidate.alias_keys.contains(key)
            || incoming_aliases.is_some_and(|aliases| aliases.contains(&candidate.key))
    });
    let (index, _) = matches.next()?;
    matches.next().is_none().then_some(index)
}

fn linear_merge(
    mut base: ExtractionResult,
    chunks: Vec<ChunkExtractionResult>,
) -> ExtractionResult {
    let mut merged = Vec::new();
    let mut relationships = std::mem::take(&mut base.relationships);
    let batches = std::iter::once(std::mem::take(&mut base.characters)).chain(
        chunks.into_iter().map(|chunk| {
            relationships.extend(chunk.relationships);
            chunk.characters
        }),
    );

    for batch in batches {
        for mut character in batch {
            normalize_character(&mut character);
            let key = normalize(&character.name);
            let alias_keys = character
                .aliases
                .iter()
                .map(|alias| normalize(alias))
                .collect();
            if let Some(index) = linear_resolve(&key, Some(&alias_keys), &merged) {
                let existing = &mut merged[index];
                existing.alias_keys.insert(key);
                existing.alias_keys.extend(alias_keys);
                merge_character(&mut existing.character, character);
                existing.mentions += 1;
            } else {
                merged.push(MergeCandidate {
                    character,
                    key,
                    alias_keys,
                    mentions: 1,
                });
            }
        }
    }

    merged.sort_by(|left, right| {
        right
            .mentions
            .cmp(&left.mentions)
            .then_with(|| role_rank(&right.character.role).cmp(&role_rank(&left.character.role)))
            .then_with(|| {
                left.character
                    .first_appearance_chapter
                    .cmp(&right.character.first_appearance_chapter)
            })
            .then_with(|| left.character.name.cmp(&right.character.name))
    });
    // SPEC 5.4 cost bound: keep the 50 most prominent characters. The sort
    // ranks by merge mentions (a proxy for cross-chapter presence), then
    // role, first appearance, and name, so the cap is deterministic. Canon
    // enrichment is bounded to these characters; a provider that names an
    // uncapped character in canon output fails the existing fail-closed
    // validation with a bounded retryable error.
    merged.truncate(MAX_EXTRACTED_CHARACTERS);
    let mut seen = HashSet::new();
    base.relationships = relationships
        .into_iter()
        .filter_map(|mut relationship| {
            let from = linear_resolve(&normalize(&relationship.from_character), None, &merged)?;
            let to = linear_resolve(&normalize(&relationship.to_character), None, &merged)?;
            if from == to {
                return None;
            }
            relationship.relationship_type = relationship.relationship_type.trim().to_owned();
            relationship.description = relationship.description.trim().to_owned();
            // Only an identical statement is a duplicate: a same-type change in
            // authority or obligation carries a different description.
            let key = (
                from,
                to,
                relationship.relationship_type.to_lowercase(),
                relationship.description.clone(),
            );
            if !seen.insert(key) {
                return None;
            }
            relationship.from_character = merged[from].character.name.clone();
            relationship.to_character = merged[to].character.name.clone();
            Some(relationship)
        })
        .collect();
    base.characters = merged
        .into_iter()
        .map(|candidate| candidate.character)
        .collect();
    base.world_summary = base.world_summary.trim().to_owned();
    base.genre = base.genre.trim().to_owned();
    base
}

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

fn history(fillers: usize, seed: usize) -> (ExtractionResult, Vec<ChunkExtractionResult>) {
    let mut characters = (0..fillers)
        .map(|number| {
            let name = format!("Filler {:02}", (number + seed) % fillers);
            let alias = format!("Filler alias {number:02}");
            profile(&name, &[&alias], "supporting")
        })
        .collect::<Vec<_>>();
    characters.extend([
        profile("Élodie  Laurent", &[], "protagonist"),
        profile("何进", &["The General", "Shared at cap"], "protagonist"),
        profile("曹爽", &["the  General"], "protagonist"),
        profile(
            "Discarded Owner",
            &["Shared at cap", "Dropped Endpoint"],
            "minor",
        ),
        profile("何进", &["Élodie Laurent", "North Gate"], "protagonist"),
        profile(" ÉLODIE　LAURENT ", &["Scout"], "supporting"),
        profile("north  gate", &["何进", "New Title"], "supporting"),
        profile("New  Title", &[" Aide "], "supporting"),
        profile("Fresh  Key", &["何进"], "supporting"),
        profile("fresh key", &[], "supporting"),
        profile("The General", &[], "minor"),
        profile("The General", &["何进"], "minor"),
        profile("Conflicting aliases", &["何进", "曹爽"], "minor"),
        profile("Aide", &["曹爽"], "minor"),
        profile("New Title", &[], "supporting"),
    ]);
    let mut variants = [
        ("AIDE", "何进", "minor"),
        ("élodie Laurent", "Scout", "antagonist"),
        ("何进", "梁　月", "supporting"),
        ("梁 月", "梁月", "supporting"),
        ("Scout", "Another title", "protagonist"),
        ("Somebody new", "曹爽", "supporting"),
    ];
    let variant_count = variants.len();
    variants.rotate_left(seed % variant_count);
    for (number, (name, alias, role)) in variants.into_iter().enumerate() {
        let mut character = profile(name, &[alias], role);
        character.first_appearance_chapter = [None, Some(1), Some(3)][(seed + number) % 3];
        character.personality = format!(" Trait {number} ");
        characters.push(character);
    }
    let relationships = [
        ("Shared at cap", "曹爽", "alias becomes unique at the cap"),
        ("Dropped Endpoint", "曹爽", "discarded alias"),
        ("Discarded Owner", "曹爽", "discarded canonical name"),
        (" ÉLODIE LAURENT ", "曹爽", "canonical precedence"),
        ("Scout", "曹爽", "canonical precedence"),
        ("Scout", "曹爽", "changed obligation"),
        ("North Gate", "何进", "self relationship"),
        ("The General", "曹爽", "shared title"),
        ("Aide", "Someone unknown", "unknown endpoint"),
    ]
    .into_iter()
    .enumerate()
    .map(|(number, (from, to, description))| CharacterRelationship {
        from_character: from.into(),
        to_character: to.into(),
        relationship_type: [" ally ", "ALLY"][number % 2].into(),
        description: format!(" {description} "),
        strength: 50 + number as i32,
        first_appearance_chapter: Some(4),
    })
    .collect();

    let base_count = seed % 4;
    let base = ExtractionResult {
        characters: characters.drain(..base_count).collect(),
        world_summary: " World ".into(),
        genre: " Fantasy ".into(),
        relationships: vec![],
    };
    let mut chunks = characters
        .chunks(3 + seed % 8)
        .map(|characters| ChunkExtractionResult {
            characters: characters.to_vec(),
            relationships: vec![],
        })
        .collect::<Vec<_>>();
    chunks[0].relationships = relationships;
    (base, chunks)
}

#[test]
fn generated_histories_match_the_linear_merge() {
    for fillers in [0, 44, 48, 50, 51, 60] {
        for seed in 0..16 {
            let (base, chunks) = history(fillers, seed);
            validate_extraction(&base).unwrap();
            for chunk in &chunks {
                validate_chunk_extraction(chunk).unwrap();
            }
            let actual = merge_extractions(base, chunks);
            let (base, chunks) = history(fillers, seed);
            let expected = linear_merge(base, chunks);
            assert_eq!(
                serde_json::to_value(&actual).unwrap(),
                serde_json::to_value(&expected).unwrap(),
                "filler count {fillers}, seed {seed}"
            );
            validate_extraction(&actual).unwrap();
        }
    }
}
