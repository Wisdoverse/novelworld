import Init

namespace NovelWorld.CatalogClues

structure Citation where
  chapter : Nat
  excerpt : List Char

structure Entity where
  -- Order-preserving code for the trimmed name.
  key : Nat
  name : List Char
  nameAllowed : Bool
  citations : List Citation

def containsLiteral (name : List Char) : List Char → Bool
  | [] => name.isEmpty
  | head :: tail => name.isPrefixOf (head :: tail) || containsLiteral name tail

def attested (chapterOne : Bool) (entity : Entity) : Bool :=
  entity.nameAllowed &&
    (!chapterOne || entity.citations.all (fun citation => citation.chapter == 1)) &&
    entity.citations.any (fun citation => containsLiteral entity.name citation.excerpt)

theorem accepted_requires_literal (chapterOne : Bool) (entity : Entity)
    (eligible : attested chapterOne entity = true) :
    ∃ citation ∈ entity.citations, containsLiteral entity.name citation.excerpt = true := by
  simp [attested, Bool.and_eq_true, List.any_eq_true] at eligible
  exact eligible.2

theorem chapter_one_requires_only_chapter_one (entity : Entity)
    (eligible : attested true entity = true) :
    ∀ citation ∈ entity.citations, citation.chapter = 1 := by
  simp [attested, Bool.and_eq_true, List.all_eq_true, and_assoc] at eligible
  exact eligible.2.1

def insert (key : Nat) : List Nat → List Nat
  | [] => [key]
  | head :: tail =>
    if key = head then head :: tail
    else if key < head then key :: head :: tail
    else head :: insert key tail

theorem mem_insert {value key : Nat} {keys : List Nat} :
    value ∈ insert key keys ↔ value = key ∨ value ∈ keys := by
  induction keys with
  | nil => simp [insert]
  | cons head tail ih =>
    by_cases same : key = head
    · subst head
      simp [insert]
    · by_cases before : key < head
      · simp [insert, same, before]
      · simp [insert, same, before, ih, or_left_comm]

theorem insert_preserves_order (key : Nat) (keys : List Nat) (sorted : keys.Pairwise (· < ·)) :
    (insert key keys).Pairwise (· < ·) := by
  induction keys with
  | nil => simp [insert]
  | cons head tail ih =>
    by_cases same : key = head
    · simpa [insert, same] using sorted
    · obtain ⟨less, tailSorted⟩ := List.pairwise_cons.mp sorted
      by_cases before : key < head
      · simp only [insert, ite_eq_right same, ite_eq_left before]
        apply List.pairwise_cons.mpr
        refine ⟨?_, sorted⟩
        intro value present
        rcases List.mem_cons.mp present with equality | present
        · exact equality ▸ before
        · exact Nat.lt_trans before (less value present)
      · simp only [insert, ite_eq_right same, ite_eq_right before]
        apply List.pairwise_cons.mpr
        refine ⟨?_, ih tailSorted⟩
        intro value present
        rcases mem_insert.mp present with equality | present
        · subst value
          omega
        · exact less value present

def uniqueNames (chapterOne : Bool) : List Entity → List Nat
  | [] => []
  | entity :: rest =>
    if attested chapterOne entity then insert entity.key (uniqueNames chapterOne rest)
    else uniqueNames chapterOne rest

theorem unique_names_in_order (chapterOne : Bool) (entities : List Entity) :
    (uniqueNames chapterOne entities).Pairwise (· < ·) := by
  induction entities with
  | nil => simp [uniqueNames]
  | cons entity rest ih =>
    simp only [uniqueNames]
    split
    · exact insert_preserves_order _ _ ih
    · exact ih

theorem unique_names_attestation (chapterOne : Bool) (entities : List Entity) (key : Nat) :
    key ∈ uniqueNames chapterOne entities ↔
      ∃ entity ∈ entities, entity.key = key ∧ attested chapterOne entity = true := by
  induction entities with
  | nil => simp [uniqueNames]
  | cons entity rest ih =>
    by_cases accepted : attested chapterOne entity = true
    · simp [uniqueNames, accepted, mem_insert, ih, eq_comm (a := key)]
    · simp [uniqueNames, accepted, ih]

def chapterOneNames (entities : List Entity) : List Nat := (uniqueNames true entities).take 6

theorem take_insert_take (limit key : Nat) (keys : List Nat) :
    (insert key (keys.take limit)).take limit = (insert key keys).take limit := by
  induction limit generalizing keys with
  | zero => simp
  | succ limit ih =>
    cases keys with
    | nil => simp
    | cons head tail =>
      by_cases same : key = head
      · simp [insert, same, List.take_take]
      · by_cases before : key < head
        · cases limit <;> simp [insert, same, before, List.take_take]
        · simp [insert, same, before, ih]

def boundedNames (limit : Nat) (chapterOne : Bool) : List Entity → List Nat
  | [] => []
  | entity :: rest =>
    let keys := boundedNames limit chapterOne rest
    if attested chapterOne entity then (insert entity.key keys).take limit else keys

theorem bounded_names_eq_take (limit : Nat) (chapterOne : Bool) (entities : List Entity) :
    boundedNames limit chapterOne entities = (uniqueNames chapterOne entities).take limit := by
  induction entities with
  | nil => simp [boundedNames, uniqueNames]
  | cons entity rest ih =>
    by_cases accepted : attested chapterOne entity = true
    · simp [boundedNames, uniqueNames, accepted, ih, take_insert_take]
    · simp [boundedNames, uniqueNames, accepted, ih]

example : boundedNames 6 true ([7, 6, 5, 5, 4, 3, 2, 1].map (fun key =>
    ⟨key, ['a'], true, [⟨1, ['a']⟩]⟩)) = [1, 2, 3, 4, 5, 6] := by decide

def privateNames (entities : List Entity) : Option (List Nat) :=
  let names := uniqueNames false entities
  if names.length ≤ 256 then some names else none

theorem chapter_one_cap (entities : List Entity) : (chapterOneNames entities).length ≤ 6 := by
  simp only [chapterOneNames, List.length_take]
  exact Nat.min_le_left _ _

theorem chapter_one_keeps_lowest (entities : List Entity) {kept omitted : Nat}
    (inside : kept ∈ chapterOneNames entities)
    (afterCap : omitted ∈ (uniqueNames true entities).drop 6) : kept < omitted := by
  have ordered := unique_names_in_order true entities
  rw [← List.take_append_drop 6 (uniqueNames true entities)] at ordered
  exact (List.pairwise_append.mp ordered).2.2 kept inside omitted afterCap

theorem private_overflow (entities : List Entity) (h : 256 < (uniqueNames false entities).length) :
    privateNames entities = none := by simp [privateNames, Nat.not_le.mpr h]

theorem private_keeps_all_within_cap (entities : List Entity)
    (h : (uniqueNames false entities).length ≤ 256) :
    privateNames entities = some (uniqueNames false entities) := by simp [privateNames, h]

inductive Row where
  | malformed (version : Nat)
  | valid (version : Nat) (entities : List Entity)

def version : Row → Nat
  | .malformed version | .valid version _ => version

def latest : List Row → Option Row
  | [] => none
  | row :: rest =>
    match latest rest with
    | none => some row
    | some other => if version row < version other then some other else some row

theorem latest_nonempty (head : Row) (tail : List Row) : latest (head :: tail) ≠ none := by
  cases h : latest tail with
  | none => simp [latest, h]
  | some other =>
    by_cases newer : version head < version other <;> simp [latest, h, newer]

theorem latest_has_maximum_version (rows : List Row) (row : Row) (chosen : latest rows = some row) :
    ∀ candidate ∈ rows, version candidate ≤ version row := by
  induction rows generalizing row with
  | nil => simp [latest] at chosen
  | cons first rest ih =>
    cases selected : latest rest with
    | none =>
      cases rest with
      | nil =>
        simp [latest] at chosen
        subst row
        simp
      | cons head tail => exact False.elim (latest_nonempty head tail selected)
    | some other =>
      by_cases newer : version first < version other
      · simp [latest, selected, newer] at chosen
        subst row
        intro candidate present
        rcases List.mem_cons.mp present with equality | present
        · exact equality ▸ Nat.le_of_lt newer
        · exact ih other selected candidate present
      · simp [latest, selected, newer] at chosen
        subst row
        intro candidate present
        rcases List.mem_cons.mp present with equality | present
        · exact equality ▸ Nat.le_refl _
        · exact Nat.le_trans (ih other selected candidate present) (Nat.le_of_not_gt newer)

def clues (rows : List Row) : Except Unit (List Nat × Option (List Nat)) :=
  match latest rows with
  | none => .ok ([], none)
  | some (.malformed _) => .error ()
  | some (.valid _ entities) => .ok (chapterOneNames entities, privateNames entities)

theorem malformed_winner_errors (rows : List Row) (number : Nat)
    (h : latest rows = some (.malformed number)) : clues rows = .error () := by
  simp [clues, h]

private def place (key chapter : Nat) : Entity := ⟨key, ['a'], true, [⟨chapter, ['a']⟩]⟩

example : chapterOneNames ([7, 6, 5, 5, 4, 3, 2, 1].map (fun key => place key 1)) =
    [1, 2, 3, 4, 5, 6] := by decide

example : clues [] = .ok ([], none) ∧ clues [.valid 1 []] = .ok ([], some []) ∧
    clues [.valid 1 [place 1 1], .malformed 2] = .error () := ⟨rfl, rfl, rfl⟩

example : chapterOneNames [place 1 2, ⟨2, ['x'], true, [⟨1, ['a']⟩]⟩, place 3 1] = [3] :=
  by decide

end NovelWorld.CatalogClues
