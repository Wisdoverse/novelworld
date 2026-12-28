import Init

namespace WorldAuthority

structure Definition where
  id : Nat
  chapters : List Int
  deriving DecidableEq

def linked (catalog : List Definition) (links : List Nat) : Option (List Int) :=
  if links.all (fun id => catalog.any (fun item => item.id == id)) then
    some (catalog.flatMap fun item => if links.contains item.id then item.chapters else [])
  else none

theorem linked_missing_iff (catalog : List Definition) (links : List Nat) :
    linked catalog links = none ↔
      ∃ id ∈ links, ∀ item ∈ catalog, item.id ≠ id := by
  simp [linked, List.all_eq_true, List.any_eq_true]

theorem linked_member_iff {catalog : List Definition} {links : List Nat} {chapters : List Int}
    (accepted : linked catalog links = some chapters) (chapter : Int) :
    chapter ∈ chapters ↔
      ∃ item ∈ catalog, item.id ∈ links ∧ chapter ∈ item.chapters := by
  unfold linked at accepted
  split at accepted
  · have result := Option.some.inj accepted
    rw [← result, List.mem_flatMap]
    constructor
    · rintro ⟨item, member, included⟩
      by_cases named : item.id ∈ links
      · exact ⟨item, member, named, by simpa [List.contains_iff_mem, named] using included⟩
      · simp [named] at included
    · rintro ⟨item, member, named, included⟩
      exact ⟨item, member, by simpa [List.contains_iff_mem, named] using included⟩
  · simp at accepted

def bounded (target : Int) (chapters : List Int) : Bool :=
  !chapters.isEmpty && chapters.all (fun chapter => decide (1 ≤ chapter ∧ chapter ≤ target))

structure Death where
  character : Nat
  chapters : List Int

def deathAuthority (target : Int) (characters : List Definition) :
    List Death → Option (List Int)
  | [] => some []
  | death :: rest => do
    if !bounded target death.chapters then none else
      let first ← characters.find? (fun item => item.id == death.character)
      let later ← deathAuthority target characters rest
      some (death.chapters ++ first.chapters ++ later)

theorem death_step_iff (target : Int) (characters : List Definition)
    (death : Death) (rest : List Death) (chapters : List Int) :
    deathAuthority target characters (death :: rest) = some chapters ↔
      bounded target death.chapters = true ∧
      ∃ first later, characters.find? (fun item => item.id == death.character) = some first ∧
        deathAuthority target characters rest = some later ∧
        chapters = death.chapters ++ first.chapters ++ later := by
  by_cases boundedDeath : bounded target death.chapters = true
  · cases found : characters.find? (fun item => item.id == death.character) <;>
      cases remaining : deathAuthority target characters rest <;>
      simp [deathAuthority, boundedDeath, found, remaining] <;> exact eq_comm
  · simp [deathAuthority, boundedDeath]

theorem death_character_is_first (characters : List Definition) (id : Nat) (first : Definition) :
    characters.find? (fun item => item.id == id) = some first ↔
      first.id = id ∧ ∃ before after, characters = before ++ first :: after ∧
        ∀ item ∈ before, item.id ≠ id := by
  simpa using
    (List.find?_eq_some_iff_append (xs := characters) (p := fun item => item.id == id)
      (b := first))

def eventAuthority (checkpoint target : Int) (own : List Int)
    (characters locations factions : List Definition)
    (characterLinks locationLinks factionLinks : List Nat) (deaths : List Death) :
    Option (List Int) := do
  if !(bounded target own && own.all (fun chapter => decide (checkpoint < chapter))) then none else
    let characterSources ← linked characters characterLinks
    let locationSources ← linked locations locationLinks
    let factionSources ← linked factions factionLinks
    let deathSources ← deathAuthority target characters deaths
    some (own ++ characterSources ++ locationSources ++ factionSources ++ deathSources)

theorem event_authority_iff (checkpoint target : Int) (own chapters : List Int)
    (characters locations factions : List Definition)
    (characterLinks locationLinks factionLinks : List Nat) (deaths : List Death) :
    eventAuthority checkpoint target own characters locations factions
      characterLinks locationLinks factionLinks deaths = some chapters ↔
      (bounded target own = true ∧ ∀ chapter ∈ own, checkpoint < chapter) ∧
      ∃ a b c d,
        linked characters characterLinks = some a ∧
        linked locations locationLinks = some b ∧
        linked factions factionLinks = some c ∧
        deathAuthority target characters deaths = some d ∧
        chapters = own ++ a ++ b ++ c ++ d := by
  unfold eventAuthority
  by_cases eligible : (bounded target own &&
      own.all (fun chapter => decide (checkpoint < chapter))) = true
  · have gate : bounded target own = true ∧ ∀ chapter ∈ own, checkpoint < chapter := by
      simpa using eligible
    cases ca : linked characters characterLinks <;>
      cases lo : linked locations locationLinks <;>
      cases fa : linked factions factionLinks <;>
      cases de : deathAuthority target characters deaths <;>
      simp [gate.1] <;> exact fun _ => eq_comm
  · have gate : ¬ (bounded target own = true ∧ ∀ chapter ∈ own, checkpoint < chapter) := by
      simpa using eligible
    simp [eligible, gate]

example : eventAuthority 1 7 [4] [⟨1, [2]⟩, ⟨1, [3]⟩, ⟨2, [1]⟩, ⟨2, [6]⟩]
    [] [] [1, 1] [] [] [⟨2, [5]⟩, ⟨1, [7]⟩] =
    some [4, 2, 3, 5, 1, 7, 2] := by decide

end WorldAuthority
