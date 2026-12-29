import Init

namespace ReaderAuthority

structure TextShape where
  characters : Nat
  trimmed : Bool
  disallowedControl : Bool
  deriving DecidableEq, Repr

def bounded (text : TextShape) (limit : Nat) : Bool :=
  decide (0 < text.characters ∧ text.characters ≤ limit) && text.trimmed && !text.disallowedControl

structure Target where
  key : Nat
  shape : TextShape
  uuid : Option Nat := none
  deriving DecidableEq, Repr

inductive Kind where
  | travel | investigate | converse | ally | oppose | advanceThread | resolveThread | pursueGoal
  deriving DecidableEq, Repr

structure Action where
  kind : Kind
  target : Option Target
  intent : TextShape
  deriving DecidableEq, Repr

structure DisplayedWorld where
  turn : Nat
  entrySource : Nat
  admittedSource : Option Nat
  checkpoint : Nat
  playerCheckpoint : Nat := 1
  choices : List Nat := []
  eventsWithChapter : List Nat := []
  locations : List Nat := []
  characters : List Nat := []
  sourceDead : List Nat := []
  worldDead : List Nat := []
  threads : List Nat := []
  openThreads : List Nat := []
  scheduledEvents : List Nat := []
  goals : List Nat := []

def effectiveSource (w : DisplayedWorld) : Nat :=
  w.admittedSource.getD w.entrySource

def sourceMatches (w : DisplayedWorld) (expected : Option Nat) : Bool :=
  match expected with
  | none => w.admittedSource.isNone
  | some chapter => chapter == effectiveSource w

def targetIn (target : Option Target) (keys : List Nat) : Bool :=
  target.any (fun item => keys.contains item.key)

def legalTarget (w : DisplayedWorld) (a : Action) : Bool :=
  match a.kind with
  | .travel => targetIn a.target w.locations
  | .converse | .ally | .oppose =>
      (a.target.bind Target.uuid).any (fun id =>
        w.characters.contains id && !w.sourceDead.contains id && !w.worldDead.contains id)
  | .advanceThread | .resolveThread => targetIn a.target w.threads && targetIn a.target w.openThreads
  | .investigate => targetIn a.target (w.locations ++ w.threads ++ w.scheduledEvents)
  | .pursueGoal => a.target.isNone || targetIn a.target w.goals

def legalAction (w : DisplayedWorld) (a : Action) : Bool :=
  (w.choices ++ w.eventsWithChapter).all (fun chapter => decide (0 < chapter ∧ chapter ≤ w.checkpoint)) &&
    bounded a.intent 500 && (a.target.map (fun target => bounded target.shape 200)).getD true &&
    legalTarget w a

structure ActiveTurn where
  key : Nat
  expectedTurn : Nat
  expectedSource : Option Nat
  action : Action
  deriving DecidableEq, Repr

def recoverable (w : DisplayedWorld) (active : Option ActiveTurn) : Option ActiveTurn :=
  active.filter fun turn =>
    turn.expectedTurn == w.turn &&
      sourceMatches w turn.expectedSource && legalAction w turn.action

theorem recoverable_matches_display (exposed : recoverable w active = some turn) :
    active = some turn ∧ turn.expectedTurn = w.turn ∧
      (match turn.expectedSource with
      | none => w.admittedSource = none
      | some chapter => chapter = effectiveSource w) ∧
      legalAction w turn.action = true := by
  cases a : active with
  | none => simp [recoverable, a] at exposed
  | some candidate =>
    simp [recoverable, a, Option.filter] at exposed
    rcases exposed with ⟨⟨⟨_, _⟩, _⟩, equal⟩
    subst turn
    cases source : candidate.expectedSource <;> simp_all [sourceMatches]

theorem closed_thread_is_illegal (kind : a.kind = .advanceThread ∨ a.kind = .resolveThread)
    (closed : targetIn a.target w.openThreads = false) : legalAction w a = false := by
  rcases kind with h | h <;> simp [legalAction, legalTarget, h, closed]

def intent : TextShape := ⟨7, true, false⟩
def legacy : DisplayedWorld := { turn := 0, entrySource := 2, admittedSource := none, checkpoint := 1,
                                 locations := [10], threads := [11], openThreads := [] }
def original : ActiveTurn := ⟨4, 0, none, ⟨.pursueGoal, none, intent⟩⟩
def admitted : DisplayedWorld := { legacy with admittedSource := some 3 }

example : recoverable legacy (some original) = some original := by decide
example : recoverable admitted (some original) = none := by decide
example : recoverable admitted (some { original with expectedSource := some 3 }) =
    some { original with expectedSource := some 3 } := by decide
example : recoverable legacy (some { original with expectedTurn := 1 }) = none := by decide
example : recoverable legacy (some { original with action := ⟨.travel, some ⟨9, intent, none⟩, intent⟩ })
    = none := by decide
example : recoverable legacy (some { original with action := ⟨.advanceThread, some ⟨11, intent, none⟩, intent⟩ })
    = none := by decide

structure SavedProgress where
  chapter : Nat
  selfReader : Bool
  deriving DecidableEq, Repr

def highWater (w : DisplayedWorld) : Nat :=
  max (w.choices.foldl max w.playerCheckpoint) (effectiveSource w)

def visible (w : DisplayedWorld) (progress : Option SavedProgress) : Bool :=
  progress.any (fun saved => saved.selfReader && decide (highWater w ≤ saved.chapter))

def publishViewAttempt (w : DisplayedWorld) (active : Option ActiveTurn)
    (fingerprint latest : Nat) (before after : Option SavedProgress) :
    Option (Option ActiveTurn) :=
  if visible w before ∧ fingerprint = latest ∧ visible w after then
    some (recoverable w active)
  else none

theorem final_progress_fences_view (notVisible : visible w after = false) :
    publishViewAttempt w active fingerprint latest before after = none := by
  simp [publishViewAttempt, notVisible]

theorem changed_world_fences_view (changed : fingerprint ≠ latest) :
    publishViewAttempt w active fingerprint latest before after = none := by
  simp [publishViewAttempt, changed]

example : publishViewAttempt admitted (some { original with expectedSource := some 3 }) 8 8
    (some ⟨3, true⟩) (some ⟨2, true⟩) = none := by decide

inductive ChatPath where
  | request | stream
  deriving DecidableEq, Repr

inductive RevisionRead where
  | read (revision : Nat)
  | unavailable
  | leaseLost
  deriving DecidableEq, Repr

inductive ChatResult where
  | staleRevision | unavailableRevision | leaseLost | readingChanged | writeFailed | committed
  deriving DecidableEq, Repr

structure ChatAttempt where
  path : ChatPath
  claimedRevision : Nat
  finalRevision : RevisionRead
  hasExpectedReadingContext : Bool
  chapterChat : Bool
  providerDeltas : Nat
  confirmedReadingLease : Bool
  repositoryAccepted : Bool
  deriving DecidableEq, Repr

def earlyDeltas (a : ChatAttempt) : Nat :=
  if a.path = .stream ∧ !(a.hasExpectedReadingContext || a.chapterChat) then a.providerDeltas else 0

def finishChat (a : ChatAttempt) : ChatResult :=
  match a.finalRevision with
  | .unavailable => .unavailableRevision
  | .leaseLost => .leaseLost
  | .read current =>
      if current ≠ a.claimedRevision then .staleRevision
      else if !a.confirmedReadingLease then .readingChanged
      else if a.repositoryAccepted then .committed else .writeFailed

theorem committed_after_exact_revision (committed : finishChat a = .committed) :
    a.finalRevision = .read a.claimedRevision ∧
    a.confirmedReadingLease = true ∧ a.repositoryAccepted = true := by
  cases readResult : a.finalRevision <;>
    simp [finishChat, readResult] at committed ⊢
  repeat' first | (split at committed <;> simp_all)

theorem unavailable_cannot_commit (unavailable : a.finalRevision = .unavailable) :
    finishChat a = .unavailableRevision := by
  simp [finishChat, unavailable]

theorem stale_cannot_commit (read : a.finalRevision = .read current)
    (stale : current ≠ a.claimedRevision) : finishChat a = .staleRevision := by
  simp [finishChat, read, stale]

def staleStream : ChatAttempt := ⟨.stream, 7, .read 8, false, false, 1, true, true⟩
example : (earlyDeltas staleStream, finishChat staleStream) = (1, .staleRevision) := by decide
example : (earlyDeltas { staleStream with chapterChat := true }, finishChat staleStream) =
    (0, .staleRevision) := by decide
example : finishChat { staleStream with path := .request, finalRevision := .unavailable } =
    .unavailableRevision := by decide
example : finishChat { staleStream with finalRevision := .read 7 } = .committed := by decide

-- Identity matching and scheduled/delayed status are checked before the citation gate.
def investigationEvent (matched eligible : Bool) (ceiling : Nat)
    (current admitted : List Nat) : Bool :=
  matched && eligible && !current.isEmpty && current.all (· ≤ ceiling)
    && !admitted.isEmpty && admitted.all (· ≤ ceiling)

theorem investigation_event_citations (matched eligible : Bool) (ceiling : Nat)
    (current admitted : List Nat)
    (shown : investigationEvent matched eligible ceiling current admitted = true) :
    current ≠ [] ∧ (∀ chapter ∈ current, chapter ≤ ceiling) ∧
    admitted ≠ [] ∧ (∀ chapter ∈ admitted, chapter ≤ ceiling) := by
  cases current <;> cases admitted <;>
    simp_all [investigationEvent, List.all_eq_true, and_assoc]

example : investigationEvent true true 2 [2] [2, 3] = false := by decide
example : investigationEvent true true 2 [2] [2] = true := by decide

end ReaderAuthority
