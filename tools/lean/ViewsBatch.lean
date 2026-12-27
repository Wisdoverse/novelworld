import Init

namespace NovelWorld.ViewsBatch

structure Chapter where
  novel : Nat
  number : Int
  id : Nat
  deriving DecidableEq

-- The request is a set. No wire or SQL ordering is promised.
def requestedRows (novel : Nat) (numbers : List Int) (snapshot : List Chapter) : List Chapter :=
  snapshot.filter (fun row => decide (row.novel = novel ∧ row.number ∈ numbers))

def validRows (novel : Nat) (numbers : List Int) (rows : List Chapter) : Prop :=
  (∀ row ∈ rows, row.novel = novel ∧ row.number ∈ numbers) ∧ (rows.map Chapter.number).Nodup

inductive Batch where
  | skipped | failed | loaded (rows : List Chapter)
  deriving DecidableEq

def batch (novel : Nat) (numbers : List Int) (returned : Option (List Chapter)) : Batch :=
  if numbers.isEmpty then .skipped
  else match returned with
    | none => .failed
    | some rows =>
      if (rows.all (fun row => decide (row.novel = novel ∧ row.number ∈ numbers))) &&
          decide ((rows.map Chapter.number).Nodup) then .loaded rows else .failed

theorem empty_request_skips (novel : Nat) (returned : Option (List Chapter)) :
    batch novel [] returned = .skipped := rfl

theorem query_scope (novel : Nat) (numbers : List Int) (snapshot : List Chapter) (row : Chapter) :
    row ∈ requestedRows novel numbers snapshot ↔
      row ∈ snapshot ∧ row.novel = novel ∧ row.number ∈ numbers := by
  simp [requestedRows]

theorem loaded_iff (novel : Nat) (numbers : List Int) (rows : List Chapter) (nonempty : numbers ≠ []) :
    batch novel numbers (some rows) = .loaded rows ↔ validRows novel numbers rows := by
  have requested : numbers.isEmpty = false := by cases numbers <;> simp_all
  simp [batch, requested, List.all_eq_true, Bool.and_eq_true, validRows]

theorem omission_does_not_invalidate (novel : Nat) (number : Int) :
    batch novel [number] (some []) = .loaded [] := rfl

theorem foreign_row_rejected (novel : Nat) (numbers : List Int) (rows : List Chapter)
    (row : Chapter) (nonempty : numbers ≠ []) (present : row ∈ rows) (foreign : row.novel ≠ novel) :
    batch novel numbers (some rows) = .failed := by
  have requested : numbers.isEmpty = false := by cases numbers <;> simp_all
  simp [batch, requested]
  intro checked
  exact False.elim (foreign (checked row present).1)

theorem validity_ignores_row_order (novel : Nat) (numbers : List Int) (a b : List Chapter)
    (same : a.Perm b) : validRows novel numbers a ↔ validRows novel numbers b := by
  have numbered := same.map Chapter.number
  simp only [validRows, numbered.nodup_iff]
  exact and_congr_left (fun _ => ⟨fun h row present => h row (same.mem_iff.mpr present),
    fun h row present => h row (same.mem_iff.mp present)⟩)

private def third : Chapter := ⟨4, 3, 10⟩
private def first : Chapter := ⟨4, 1, 11⟩

example : batch 4 [1, 3] (some [third]) = .loaded [third] ∧
    batch 4 [1, 3] (some [third, first]) = .loaded [third, first] ∧
    batch 4 [3, 1] (some [first, third]) = .loaded [first, third] := by decide

example : batch 4 [1, 3] (some [third, {third with id := 12}]) = .failed ∧
    batch 4 [1, 3] (some [{third with novel := 9}]) = .failed ∧
    batch 4 [1, 3] (some [{third with number := 2}]) = .failed ∧
    batch 4 [1, 3] none = .failed := by decide

end NovelWorld.ViewsBatch
