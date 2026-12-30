import Init

namespace ReaderProgressFirst

inductive ReaderIdentity where
  | self (name : Option String)
  | character (name : Option String) (characterId : Nat)
  deriving DecidableEq

inductive Mode where
  | canon | creative | remix
  deriving DecidableEq

-- The user and novel key is fixed. IDs and timestamps are opaque values.
structure Row where
  id : Nat
  chapter : Nat
  identity : ReaderIdentity
  mode : Mode
  lastReadAt : Nat
  createdAt : Nat
  deriving DecidableEq

structure Observation where
  row : Row
  inserted : Bool

def initialRow (id : Nat) (mode : Mode) (now : Nat) : Row :=
  ⟨id, 1, .self none, mode, now, now⟩

-- The argument is the scoped row at initialization, after resolution when
-- the INSERT was observed waiting. No same-key write intervenes before get.
def initializeThenRead (post : Option Row) (id : Nat) (mode : Mode) (now : Nat) :
    Observation :=
  match post with
  | some row => ⟨row, false⟩
  | none => ⟨initialRow id mode now, true⟩

theorem same_row_iff_preserved
    (first : Row) (post : Option Row) (id : Nat) (mode : Mode) (now : Nat)
    (fresh : post = none → id ≠ first.id) :
    (initializeThenRead post id mode now).row = first ↔ post = some first := by
  cases post with
  | none =>
    constructor
    · intro equal
      exact False.elim (fresh rfl (congrArg Row.id equal))
    · intro absent
      contradiction
  | some row =>
    simp [initializeThenRead]

theorem inserted_iff_absent (post : Option Row) (id : Nat) (mode : Mode) (now : Nat) :
    (initializeThenRead post id mode now).inserted = true ↔ post = none := by
  cases post <;> simp [initializeThenRead]

theorem identity_change_disagrees
    (first current : Row) (id : Nat) (mode : Mode) (now : Nat)
    (changed : current.identity ≠ first.identity) :
    (initializeThenRead (some current) id mode now).row ≠ first := by
  intro equal
  exact changed (congrArg Row.identity equal)

inductive Resolution where
  | committed (post : Option Row)
  | rolledBack
  | lockOnly

def resolved (first : Row) : Resolution → Option Row
  | .committed post => post
  | .rolledBack | .lockOnly => some first

theorem same_row_after_resolution
    (first : Row) (resolution : Resolution) (id : Nat) (mode : Mode) (now : Nat)
    (fresh : resolved first resolution = none → id ≠ first.id) :
    (initializeThenRead (resolved first resolution) id mode now).row = first ↔
      match resolution with
      | .committed post => post = some first
      | .rolledBack | .lockOnly => True := by
  rw [same_row_iff_preserved first _ id mode now fresh]
  cases resolution <;> simp [resolved]

private def first : Row := { initialRow 4 .canon 10 with chapter := 2 }

example : (initializeThenRead
    (resolved first (.committed (some { first with chapter := 1, lastReadAt := 11 })))
    5 .canon 12).row ≠ first := by decide

example : (initializeThenRead
    (resolved first (.committed (some { first with identity := .character (some "Avery") 9 })))
    5 .canon 12).row ≠ first := by decide

example : (initializeThenRead (resolved first .rolledBack) 5 .canon 12).row = first := by decide
example : (initializeThenRead (resolved first .lockOnly) 5 .canon 12).row = first := by decide

example : (initializeThenRead (resolved first (.committed none)) 5 .canon 12).row =
    initialRow 5 .canon 12 := by decide

-- Deletion differs even when the replacement has the same chapter, identity,
-- mode, and timestamps as the first row.
example : (initializeThenRead
    (resolved (initialRow 4 .canon 10) (.committed none)) 5 .canon 10).row ≠
    initialRow 4 .canon 10 := by decide

end ReaderProgressFirst
