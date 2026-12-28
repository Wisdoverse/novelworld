import Init

namespace WorldEvolutionHandoff

structure Scope where
  user : Nat
  novel : Nat
  deriving DecidableEq

structure Route where
  chapter : Option Nat
  historyKey : Nat
  deriving DecidableEq

inductive Identity where
  | self | character | unknown
  deriving DecidableEq

structure Flight where
  scope : Scope
  route : Route
  operation : Nat
  expectedTurn : Nat
  previousSource : Nat
  target : Nat
  originChapter : Nat
  entryChapter : Nat
  manual : Bool := false

structure Reader where
  scope : Scope
  route : Route
  identity : Identity
  pendingKey : Option Nat
  mounted : Bool := true
  aborted : Bool := false

def current (flight : Flight) (reader : Reader) : Bool :=
  !reader.aborted && reader.mounted && reader.scope == flight.scope &&
  reader.route == flight.route && reader.identity == .self &&
  reader.pendingKey == some flight.operation

structure Receipt where
  operation : Nat
  expectedTurn : Nat
  previousSource : Nat
  admittedSource : Nat
  deriving DecidableEq

def receiptMatches (flight : Flight) (receipt : Receipt) : Bool :=
  receipt.operation == flight.operation && receipt.expectedTurn == flight.expectedTurn &&
  receipt.previousSource == flight.previousSource && receipt.admittedSource == flight.target

structure WorldState where
  scope : Scope
  updated : Nat
  deriving DecidableEq

structure World where
  playerScope : Scope
  state : WorldState
  player : Nat
  location : Option Nat
  turn : Option Nat
  source : Option Nat
  deriving DecidableEq

def inScope (scope : Scope) (view : World) : Bool :=
  view.playerScope == scope && view.state.scope == scope

def admissibleWorld (flight : Flight) (view : World) : Bool :=
  inScope flight.scope view && view.source.any (· ≥ flight.target) &&
  view.turn.any (· ≥ flight.expectedTurn)

structure Progress where
  scope : Scope
  identity : Identity
  chapter : Option Nat
  lastRead : Nat
  deriving DecidableEq

structure Cancellation where
  reader : Reader
  cachedProgress : Option Progress := none
  cachedWorldState : Option WorldState := none
  cachedWorld : Option World := none

structure Schedule where
  receiptReader : Reader
  receipt : Option Receipt
  worldReader : Reader
  world : Option World
  progressReader : Reader
  progress : Option Progress
  cancellation : Cancellation

inductive Effect where
  | readReceipt | saveHint | readWorld | readProgress | cancelExactReads
  | publishProgress | publishWorld | navigate (chapter : Nat)
  deriving DecidableEq

def minProgress (flight : Flight) (source : Nat) : Nat :=
  max (if flight.manual then flight.entryChapter else flight.originChapter)
    (max source flight.entryChapter)

def newerProgress (flight : Flight) (fresh : Progress) (cached : Option Progress) : Bool :=
  cached.any (fun prior => prior.scope == flight.scope && prior.lastRead > fresh.lastRead)

def newerWorld (flight : Flight) (view : World) (cancel : Cancellation) : Bool :=
  cancel.cachedWorldState.any (fun prior => prior.scope == flight.scope && prior.updated > view.state.updated)
  || cancel.cachedWorld.any (fun prior => inScope flight.scope prior &&
     ((prior.turn.getD 0) > view.turn.getD 0 || (prior.source.getD 0) > view.source.getD 0 ||
      prior.state.updated > view.state.updated))

def finish (flight : Flight) (view : World) (progress : Progress) (canceled : Cancellation) :
    List Effect :=
  let source := view.source.getD 0
  let chapter := progress.chapter.getD 0
  if !current flight canceled.reader || newerProgress flight progress canceled.cachedProgress then []
  else if progress.identity != .self || chapter < minProgress flight source then [.publishProgress]
  else if newerWorld flight view canceled then []
  else [.publishProgress, .publishWorld, .navigate (max source (max flight.target chapter))]

def confirm (flight : Flight) (s : Schedule) : List Effect :=
  .readReceipt ::
  match s.receipt with
  | none => []
  | some receipt =>
    if current flight s.receiptReader && receiptMatches flight receipt then
      .saveHint :: .readWorld ::
      match s.world with
      | none => []
      | some view =>
        if current flight s.worldReader && admissibleWorld flight view then
          .readProgress ::
          match s.progress with
          | none => []
          | some progress =>
            if current flight s.progressReader && progress.scope == flight.scope && progress.chapter.isSome then
              .cancelExactReads :: finish flight view progress s.cancellation
            else []
        else []
    else []

theorem final_navigation_requires_current_progress (flight : Flight) (view : World)
    (progress : Progress) (canceled : Cancellation) (chapter : Nat)
    (navigate : Effect.navigate chapter ∈ finish flight view progress canceled) :
    current flight canceled.reader = true ∧ progress.identity = .self ∧
    minProgress flight (view.source.getD 0) ≤ progress.chapter.getD 0 ∧
    chapter = max (view.source.getD 0) (max flight.target (progress.chapter.getD 0)) := by
  simp only [finish] at navigate
  split at navigate
  · simp at navigate
  rename_i handoff
  split at navigate
  · simp at navigate
  rename_i behind
  split at navigate
  · simp at navigate
  simp_all

theorem navigation_requires_current_scoped_evidence (flight : Flight) (s : Schedule) (chapter : Nat)
    (navigate : Effect.navigate chapter ∈ confirm flight s) :
    current flight s.receiptReader = true ∧ current flight s.worldReader = true ∧
    current flight s.progressReader = true ∧ current flight s.cancellation.reader = true ∧
    ∃ receipt view progress,
      s.receipt = some receipt ∧ s.world = some view ∧ s.progress = some progress ∧
      receiptMatches flight receipt = true ∧ admissibleWorld flight view = true ∧
      progress.scope = flight.scope ∧ progress.chapter.isSome = true := by
  cases r : s.receipt with
  | none => simp [confirm, r] at navigate
  | some receipt =>
    by_cases receiptOK : current flight s.receiptReader && receiptMatches flight receipt
    · cases w : s.world with
      | none => simp [confirm, r, receiptOK, w] at navigate
      | some world =>
        by_cases worldOK : current flight s.worldReader && admissibleWorld flight world
        · cases p : s.progress with
          | none => simp [confirm, r, receiptOK, w, worldOK, p] at navigate
          | some progress =>
            by_cases progressOK : current flight s.progressReader && progress.scope == flight.scope &&
                progress.chapter.isSome
            · have final : Effect.navigate chapter ∈ finish flight world progress s.cancellation := by
                simpa [confirm, r, receiptOK, w, worldOK, p, progressOK] using navigate
              obtain ⟨receiptCurrent, matched⟩ := Bool.and_eq_true_iff.mp receiptOK
              obtain ⟨worldCurrent, scopedWorld⟩ := Bool.and_eq_true_iff.mp worldOK
              obtain ⟨progressScoped, chapterPresent⟩ := Bool.and_eq_true_iff.mp progressOK
              obtain ⟨progressCurrent, scopedProgress⟩ := Bool.and_eq_true_iff.mp progressScoped
              exact ⟨receiptCurrent, worldCurrent, progressCurrent,
                (final_navigation_requires_current_progress _ _ _ _ _ final).1,
                receipt, world, progress, rfl, rfl, rfl, matched, scopedWorld,
                by simpa using scopedProgress, chapterPresent⟩
            · simp [confirm, r, receiptOK, w, worldOK, p, progressOK] at navigate
        · simp [confirm, r, receiptOK, w, worldOK] at navigate
    · simp [confirm, r, receiptOK] at navigate

theorem wrong_receipt_stops_before_writing_hint (flight : Flight) (s : Schedule) (receipt : Receipt)
    (present : s.receipt = some receipt) (wrong : receiptMatches flight receipt = false) :
    confirm flight s = [.readReceipt] := by
  simp [confirm, present, wrong]

theorem rewind_only_publishes_progress (flight : Flight) (view : World) (progress : Progress)
    (cancel : Cancellation) (stays : current flight cancel.reader = true)
    (fresh : newerProgress flight progress cancel.cachedProgress = false)
    (rewound : progress.chapter.getD 0 < minProgress flight (view.source.getD 0)) :
    finish flight view progress cancel = [.publishProgress] := by
  simp [finish, stays, fresh, rewound]

def mayResumeRead (flight : Flight) (before after : Reader) (now delay deadline : Nat) : Bool :=
  current flight before && now + delay < deadline && current flight after

theorem retry_sleep_does_not_restore_obsolete_reader (flight : Flight) (before after : Reader)
    (now delay deadline : Nat) (changed : current flight after = false) :
    mayResumeRead flight before after now delay deadline = false := by
  simp [mayResumeRead, changed]

inductive Projection where
  | pending | saved | skipped
  deriving DecidableEq

structure LatestTurn where
  turn : Nat
  source : Option Nat
  entrySource : Nat
  projection : Projection
  deriving DecidableEq

structure Display where
  scope : Scope
  selfReader : Bool
  visible : Bool
  view : World
  enteredPlayer : Option (Scope × Nat)
  latest : LatestTurn
  activeTurn : Bool
  anyPending : Bool
  currentSource : Option Nat
  routeChapter : Nat
  progressError : Bool
  saveError : Bool
  worldError : Bool

def admittedChapter (d : Display) : Option Nat :=
  let previous := d.latest.source.getD d.latest.entrySource
  if d.selfReader && d.visible && inScope d.scope d.view &&
      d.enteredPlayer == some (d.scope, d.view.player) &&
      d.view.turn == some d.latest.turn && d.latest.projection != .pending &&
      !d.activeTurn && !d.anyPending && previous ≥ 1 &&
      d.currentSource == some (previous + 1) && d.routeChapter == previous + 1 &&
      !d.progressError && !d.saveError && !d.worldError then
    d.currentSource
  else none

inductive Panel where
  | arrival (chapter : Nat) (location : Option Nat)
  | latestNarrative
  | previousNarrative
  deriving DecidableEq

def timelinePanels (d : Display) : List Panel :=
  match admittedChapter d with
  | none => [.latestNarrative]
  | some chapter => [.arrival chapter d.view.location, .previousNarrative]

theorem arrival_preserves_location_and_labels_preceding_narrative
    (d : Display) (chapter : Nat) (admitted : admittedChapter d = some chapter) :
    timelinePanels d = [.arrival chapter d.view.location, .previousNarrative] := by
  simp [timelinePanels, admitted]

def scope : Scope := ⟨1, 2⟩
def operation : Flight := ⟨scope, ⟨some 4, 33⟩, 7, 9, 4, 5, 4, 4, false⟩
def reader : Reader := ⟨scope, operation.route, .self, some 7, true, false⟩
def view : World := ⟨scope, ⟨scope, 2⟩, 8, some 90, some 9, some 5⟩
def progress : Progress := ⟨scope, .self, some 5, 2⟩
def readSchedule : Schedule :=
  ⟨reader, some ⟨7, 9, 4, 5⟩, reader, some view, reader, some progress, { reader := reader }⟩
def readPrefix : List Effect :=
  [.readReceipt, .saveHint, .readWorld, .readProgress, .cancelExactReads]

example : confirm operation readSchedule =
    readPrefix ++ [.publishProgress, .publishWorld, .navigate 5] := by decide
example : confirm operation { readSchedule with receipt := some ⟨7, 9, 3, 5⟩ } = [.readReceipt] :=
  by decide
example : confirm operation { readSchedule with cancellation := { reader := { reader with pendingKey := some 8 } } } =
    readPrefix := by decide
example : confirm operation { readSchedule with progress := some { progress with chapter := some 4 } } =
    readPrefix ++ [.publishProgress] := by decide
example : confirm operation { readSchedule with worldReader := { reader with route := ⟨some 4, 34⟩ } } =
    [.readReceipt, .saveHint, .readWorld] := by decide

def admittedDisplay : Display :=
  ⟨scope, true, true, view, some (scope, 8), ⟨9, some 4, 4, .saved⟩,
   false, false, some 5, 5, false, false, false⟩

example : timelinePanels admittedDisplay = [.arrival 5 (some 90), .previousNarrative] := by decide
example : timelinePanels { admittedDisplay with currentSource := none } = [.latestNarrative] := by decide

end WorldEvolutionHandoff
