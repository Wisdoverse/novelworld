import Init

namespace NovelWorld.ViewsHistory

inductive Identity where
  | self | character (id : Nat)
  deriving DecidableEq

structure Scope where
  user : Nat
  novel : Nat
  character : Nat
  deriving DecidableEq

structure Reader where
  scope : Scope
  identity : Identity
  progress : Int

structure Row where
  id : Nat
  scope : Scope
  completed : Bool
  turnIdentity : Option Identity
  messageChapter : Option Int
  turnChapter : Int
  marker : Option Int
  plainInput : Bool
  deriving DecidableEq

def eligible (reader : Reader) (row : Row) : Bool :=
  row.completed && decide (row.scope = reader.scope) &&
    decide (row.turnIdentity = some reader.identity) &&
    decide (row.messageChapter = some row.turnChapter) &&
    row.marker.any (fun mark => decide (1 ≤ mark ∧ mark ≤ row.turnChapter)) &&
    decide (row.turnChapter ≤ reader.progress)

def visible (reader : Reader) (guarded : Bool) (row : Row) : Bool :=
  eligible reader row && (guarded || row.plainInput)

-- The snapshot is already in the #881 total SQL order.
def page (reader : Reader) (guarded : Bool) (snapshot : List Row) (limit offset : Nat) : List Row :=
  ((snapshot.filter (visible reader guarded)).drop offset).take limit

def prompt (reader : Reader) (snapshot : List Row) (limit : Nat)
    (safe : Row → Bool) : List Row :=
  (((snapshot.filter (eligible reader)).take limit).reverse).filter safe

theorem opt_in_changes_only_plain_input (reader : Reader) (row : Row) :
    visible reader true row = eligible reader row ∧
    visible reader false row = (eligible reader row && row.plainInput) := by
  simp [visible]

theorem legacy_filter_is_guarded_subsequence (reader : Reader) (snapshot : List Row) :
    snapshot.filter (visible reader false) = (snapshot.filter (eligible reader)).filter Row.plainInput := by
  induction snapshot with
  | nil => rfl
  | cons row rest ih =>
    by_cases included : eligible reader row = true <;>
      by_cases plain : row.plainInput = true <;>
      simp [visible, included, plain, ih]

theorem page_rows_eligible (reader : Reader) (guarded : Bool) (snapshot : List Row)
    (limit offset : Nat) (row : Row) (onPage : row ∈ page reader guarded snapshot limit offset) :
    row ∈ snapshot ∧ eligible reader row = true ∧ (guarded = true ∨ row.plainInput = true) := by
  have within : row ∈ snapshot.filter (visible reader guarded) :=
    List.mem_of_mem_drop (List.mem_of_mem_take onPage)
  simpa [visible, Bool.and_eq_true, Bool.or_eq_true, and_assoc] using within

theorem page_limit (reader : Reader) (guarded : Bool) (snapshot : List Row) (limit offset : Nat) :
    (page reader guarded snapshot limit offset).length ≤ limit := by
  simp only [page, List.length_take]
  exact Nat.min_le_left _ _

theorem prompt_origin (reader : Reader) (snapshot : List Row) (limit : Nat)
    (safe : Row → Bool) (row : Row) :
    row ∈ prompt reader snapshot limit safe ↔
      row ∈ (snapshot.filter (eligible reader)).take limit ∧ safe row = true := by
  simp [prompt, List.mem_filter]

theorem future_turn_excluded {reader : Reader} {row : Row} (future : reader.progress < row.turnChapter) :
    eligible reader row = false := by simp [eligible, Int.not_le.mpr future]

theorem mismatched_persona_excluded {reader : Reader} {row : Row}
    (mismatch : row.turnIdentity ≠ some reader.identity) :
    eligible reader row = false := by simp [eligible, mismatch]

theorem marker_cannot_exceed_turn {reader : Reader} {row : Row} {mark : Int}
    (present : row.marker = some mark) (mismatch : row.turnChapter < mark) :
    eligible reader row = false := by simp [eligible, present, Int.not_le.mpr mismatch]

private def reader : Reader := ⟨⟨1, 2, 3⟩, .self, 4⟩
private def first : Row := ⟨4, reader.scope, true, some .self, some 4, 4, some 3, false⟩
private def plain : Row := { first with id := 3, plainInput := true }
private def older : Row := { plain with id := 2, messageChapter := some 3, turnChapter := 3 }

-- Filtering the limited prefix would lose the plain row. The opted-in page
-- does not contain every row from the corresponding legacy page.
example : page reader false [first, plain, older] 1 0 = [plain] ∧
    (page reader true [first, plain, older] 1 0).filter Row.plainInput = [] ∧
    plain ∉ page reader true [first, plain, older] 1 0 ∧
    page reader false [first, plain, older] 1 1 = [older] := by decide

example : prompt reader [first, plain, older] 2 (fun _ => true) = [plain, first] ∧
    prompt reader [first, plain, older] 1 Row.plainInput = [] ∧
    page {reader with progress := 3} true [first, plain, older] 5 0 = [older] := by decide

end NovelWorld.ViewsHistory
