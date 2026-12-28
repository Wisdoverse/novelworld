import Init

namespace HistoryReplay

inductive Layer where
  | short | mid | long | permanent
  deriving DecidableEq

structure Scope where
  character : Nat
  reader : Nat
  novel : Nat
  chapter : Option Int
  importance : Int
  deriving DecidableEq

structure Presentation where
  supplied : String
  canonical : Option String

structure Stored where
  layer : Layer
  scope : Scope
  content : String
  createdAt : Nat
  embedding : Option (List Int)
  persona : Option Int
  deriving DecidableEq

-- A conflict may be followed by a missing row. Existing rows here are only
-- from the lookup by the proposed primary key.
inductive Reserve where
  | inserted
  | conflict (found : Option Stored)

inductive Outcome where
  | invalidPayload | inserted | missingAfterConflict | conflict | replayed
  deriving DecidableEq

def sameFields (wanted : Scope) (existing : Stored) : Bool :=
  decide (existing.layer = .permanent ∧
    existing.scope.character = wanted.character ∧ existing.scope.reader = wanted.reader ∧
    existing.scope.novel = wanted.novel ∧ existing.scope.chapter = wanted.chapter ∧
    existing.scope.importance = wanted.importance)

def authenticatedPayload (wanted : Scope) (presentation : Presentation) : Option String :=
  if wanted.chapter.any (fun chapter => decide (1 ≤ chapter)) && decide (wanted.importance = 7)
  then presentation.canonical else none

def save (wanted : Scope) (presentation : Presentation) (reservation : Reserve) : Outcome :=
  match authenticatedPayload wanted presentation with
  | none => .invalidPayload
  | some canonical =>
    match reservation with
    | .inserted => .inserted
    | .conflict none => .missingAfterConflict
    | .conflict (some row) =>
      if sameFields wanted row && decide (row.content = canonical) then .replayed else .conflict

theorem replay_requires_exact_stored_scope_and_bytes {wanted : Scope}
    {presentation : Presentation} {reservation : Reserve} :
    save wanted presentation reservation = .replayed ↔
      ∃ (row : Stored) (canonical : String), reservation = .conflict (some row) ∧
        authenticatedPayload wanted presentation = some canonical ∧ row.layer = .permanent ∧
        row.scope = wanted ∧ row.content = canonical := by
  cases reservation with
  | inserted => cases hp : authenticatedPayload wanted presentation <;> simp [save, hp]
  | conflict found =>
    cases found with
    | none => cases hp : authenticatedPayload wanted presentation <;> simp [save, hp]
    | some row =>
      cases hp : authenticatedPayload wanted presentation with
      | none => simp [save, hp]
      | some canonical =>
        cases row with
        | mk layer found content createdAt embedding persona =>
          cases found
          cases wanted
          simp [save, hp, sameFields, and_assoc]

theorem identical_ingress_canonicalization_has_identical_outcome (wanted : Scope)
    (left right : Presentation) (reservation : Reserve)
    (equal : left.canonical = right.canonical) :
    save wanted left reservation = save wanted right reservation := by
  simp [save, authenticatedPayload, equal]

theorem ignored_metadata_preserves_conflict_outcome (wanted : Scope) (presentation : Presentation)
    (stored : Stored) (time : Nat) (embedding : Option (List Int)) (persona : Option Int) :
    save wanted presentation (.conflict (some stored)) =
      save wanted presentation (.conflict (some { stored with
        createdAt := time, embedding := embedding, persona := persona })) := by
  cases authenticatedPayload wanted presentation <;> rfl

theorem invalid_ingress_stops_before_reservation (wanted : Scope) (presentation : Presentation)
    (invalid : presentation.canonical = none) (reservation : Reserve) :
    save wanted presentation reservation = .invalidPayload := by
  simp [save, authenticatedPayload, invalid]

theorem missing_row_cannot_replay (wanted : Scope) (presentation : Presentation) (payload : String)
    (authenticated : authenticatedPayload wanted presentation = some payload) :
    save wanted presentation (.conflict none) = .missingAfterConflict := by
  simp [save, authenticated]

theorem accepted_ingress_has_positive_chapter_and_fixed_importance (wanted : Scope)
    (presentation : Presentation) (payload : String)
    (valid : authenticatedPayload wanted presentation = some payload) :
    wanted.importance = 7 ∧ ∃ chapter, wanted.chapter = some chapter ∧ 1 ≤ chapter := by
  cases h : wanted.chapter <;> simp [authenticatedPayload, h] at valid
  exact ⟨valid.1.2, _, rfl, valid.1.1⟩

private def wanted : Scope := ⟨7, 8, 9, some 3, 7⟩
private def canonical : String := "{\"turn_number\":3}"
private def normalized : Presentation := ⟨canonical, some canonical⟩
private def alternate : Presentation := ⟨"{ \"turn_number\": 3 }", some canonical⟩
private def existing : Stored := ⟨.permanent, wanted, canonical, 12, none, none⟩

-- Text snippets stand for the full, authenticated payload with this turn number.
example : save wanted normalized .inserted = .inserted ∧
    save wanted alternate (.conflict (some existing)) = .replayed ∧
    save wanted alternate (.conflict (some { existing with
      createdAt := 4
      embedding := some [1, 2]
      persona := some 3 })) = .replayed := by decide

example : save wanted alternate (.conflict (some { existing with layer := .mid })) = .conflict ∧
    save wanted alternate (.conflict (some { existing with scope := { wanted with reader := 5 } })) =
      .conflict ∧
    save wanted alternate (.conflict (some { existing with content := alternate.supplied })) =
      .conflict ∧
    save wanted alternate (.conflict (some { existing with content := "malformed" })) = .conflict ∧
    save wanted alternate (.conflict (some { existing with scope := { wanted with chapter := none } })) =
      .conflict ∧
    save { wanted with chapter := none } alternate .inserted = .invalidPayload ∧
    save wanted alternate (.conflict none) = .missingAfterConflict ∧
    save wanted ⟨"malformed", none⟩ .inserted = .invalidPayload := by decide

end HistoryReplay
