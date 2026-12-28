import Init

namespace JourneySource

def stage (split : Nat) (base candidate : Version) (number : Nat) : Version :=
  if number < split then base else candidate

theorem exact_stage_coverage (required : List Nat) (unique : required.Nodup)
    (rows : List (Nat × Version)) (split : Nat) (base candidate : Version) :
    let numbers := rows.map Prod.fst
    let staged := ∀ row ∈ rows, row.2 = stage split base candidate row.1
    (numbers.length = required.length ∧ numbers.Nodup ∧ numbers ⊆ required ∧ staged) ↔
      (numbers.Perm required ∧ staged) := by
  dsimp
  constructor
  · rintro ⟨len, nodup, subset, staged⟩
    refine ⟨(List.perm_ext_iff_of_nodup nodup unique).2 (fun n => ⟨fun h => subset h, ?_⟩), staged⟩
    intro member
    by_cases present : n ∈ rows.map Prod.fst
    · exact present
    · exfalso
      have extra : (n :: rows.map Prod.fst).Nodup := List.nodup_cons.mpr ⟨present, nodup⟩
      have included : n :: rows.map Prod.fst ⊆ required := by
        intro other h
        rcases List.mem_cons.mp h with rfl | h
        · exact member
        · exact subset h
      have bound := extra.length_le_of_subset included
      simp only [List.length_cons] at bound
      omega
  · rintro ⟨perm, staged⟩
    exact ⟨perm.length_eq, perm.nodup_iff.mpr unique,
      fun _ member => perm.mem_iff.mp member, staged⟩

theorem staged_rows_cover_table
    (required : List Nat) (rows : List (Nat × Version))
    (split : Nat) (base candidate : Version) :
    ((rows.map Prod.fst).Perm required ∧
        ∀ row ∈ rows, row.2 = stage split base candidate row.1) ↔
      rows.Perm (required.map fun number => (number, stage split base candidate number)) := by
  let rowFor := fun number => (number, stage split base candidate number)
  constructor
  · rintro ⟨perm, staged⟩
    have fixed : (rows.map Prod.fst).map rowFor = rows := by
      rw [List.map_map]
      conv => rhs; rw [← List.map_id rows]
      apply List.map_congr_left
      intro row member
      exact Prod.ext rfl (staged row member).symm
    rw [← fixed]
    exact perm.map rowFor
  · intro perm
    constructor
    · simpa [List.map_map, Function.comp_def] using perm.map Prod.fst
    · intro row member
      obtain ⟨number, _, rfl⟩ := List.mem_map.mp (perm.mem_iff.mp member)
      rfl

theorem boundary_separates_distinct_versions :
    stage 6 false true 5 = false ∧ stage 6 false true 6 = true := by decide

theorem duplicate_does_not_cover_stage :
    ¬ ([0, 0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11] : List Nat).Perm (List.range 12) := by
  intro perm
  have one : 1 ∈ List.range 12 := by decide
  have absent : 1 ∉ ([0, 0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11] : List Nat) := by decide
  exact absent (perm.mem_iff.mpr one)

def checkpoint (finalChapter : Nat) (keys citations : List Nat) : Option Nat :=
  keys.find? (fun key => key < finalChapter && citations.any (· ≤ key))

theorem first_key_can_lack_visible_evidence :
    ([1, 2] : List Nat).head? = some 1 ∧ checkpoint 4 [1, 2] [3, 2] = some 2 := by decide

end JourneySource
