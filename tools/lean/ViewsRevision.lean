import Init

namespace NovelWorld.ViewsRevision

structure Reading where
  user : Nat
  novel : Nat
  chapter : Int
  readerName : Option String
  characterMode : Bool
  character : Option Nat
  deviationMode : String
  deriving DecidableEq

structure Expected where
  chapter : Int
  character : Option Nat
  deriving DecidableEq

structure Observation where
  reading : Reading
  -- World identity, branch and fingerprint are outside ReadingContext.
  world : Nat
  worldRevision : Nat
  validScopeAndIdentity : Bool
  deriving DecidableEq

inductive Result where
  | unavailable | revisionConflict | published (guarded : Bool)
  deriving DecidableEq

def expectedMatches (expected : Expected) (reading : Reading) : Bool :=
  decide (expected.chapter = reading.chapter ∧ expected.character = reading.character)

def history (expected : Option Expected) (before after : Option Observation) : Result :=
  match before with
  | none => .unavailable
  | some start =>
    if !start.validScopeAndIdentity then .unavailable
    else if !(expected.all (fun supplied => expectedMatches supplied start.reading)) then .revisionConflict
    else if after.map Observation.reading = some start.reading then .published expected.isSome
    else .revisionConflict

theorem guarded_response (expected : Expected) (start : Observation)
    (after : Option Observation)
    (success : history (some expected) (some start) after = .published true) :
    start.validScopeAndIdentity = true ∧ expected.chapter = start.reading.chapter ∧
      expected.character = start.reading.character ∧ after.map Observation.reading = some start.reading := by
  by_cases valid : start.validScopeAndIdentity = true
  · cases verified : expectedMatches expected start.reading
    · simp [history, valid, verified] at success
    · have h : expected.chapter = start.reading.chapter ∧
          expected.character = start.reading.character := of_decide_eq_true verified
      by_cases stable : after.map Observation.reading = some start.reading
      · exact ⟨valid, h.1, h.2, stable⟩
      · simp [history, valid, verified, stable] at success
  · simp [history, valid] at success

theorem initial_mismatch (expected : Expected) (start : Observation) (after : Option Observation)
    (valid : start.validScopeAndIdentity = true) (mismatch : expectedMatches expected start.reading = false) :
    history (some expected) (some start) after = .revisionConflict := by
  simp [history, valid, mismatch]

theorem changed_reading_rejects (expected : Option Expected) (start : Observation)
    (after : Option Observation) (valid : start.validScopeAndIdentity = true)
    (changed : after.map Observation.reading ≠ some start.reading) :
    history expected (some start) after = .revisionConflict := by
  simp [history, valid, changed]

-- #876's final send comparison is a separate premise from the history guard.
def sendCanCommit (claimed : Nat) (final : Option Nat) (readingLease repositoryAccepted : Bool) : Bool :=
  decide (final = some claimed) && readingLease && repositoryAccepted

theorem commit_requires_matching_final_revision {claimed : Nat} {final : Option Nat}
    {lease write : Bool} (success : sendCanCommit claimed final lease write = true) :
    final = some claimed ∧ lease = true ∧ write = true := by
  simpa [sendCanCommit, Bool.and_eq_true, and_assoc] using success

private def start : Observation := ⟨⟨1, 2, 4, none, false, none, "canon"⟩, 7, 10, true⟩
private def guard : Expected := ⟨4, none⟩

example : history (some guard) (some start) (some start) = .published true ∧
    history none (some start) (some start) = .published false := by decide

-- Both a new revision of the same world and a substituted world can pass
-- the history comparison if their reader contexts compare equal.
example : history (some guard) (some start) (some {start with worldRevision := 11}) = .published true ∧
    history (some guard) (some start) (some {start with world := 9, worldRevision := 20}) = .published true ∧
    sendCanCommit 10 (some 11) true true = false ∧ sendCanCommit 10 none true true = false := by decide

example : history (some guard) (some start)
    (some {start with reading := {start.reading with chapter := 3}}) = .revisionConflict := by decide

end NovelWorld.ViewsRevision
