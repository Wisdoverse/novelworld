import Init

namespace WorldEvolutionReplay

structure Scope where
  user : Nat
  novel : Nat
  deriving DecidableEq

structure World where
  turn : Nat
  time : Nat
  originSource : Nat
  source : Option Nat
  playerCheckpoint : Nat
  latestChoice : Nat
  inventory : List Nat
  playerLocation : Option Nat
  events : List (Nat × Nat × Nat)
  deriving DecidableEq

structure Transition where
  take : List Nat
  give : List Nat
  destination : Option Nat
  eventPayloads : List Nat
  deriving DecidableEq

structure Entry where
  id : Nat
  expectedTurn : Nat
  expectedSource : Option Nat
  frozenCheck : Option Nat
  transition : Transition
  deriving DecidableEq

structure Completion where
  entry : Entry
  submittedCheck : Option Nat

def removeStock : List Nat → List Nat → Option (List Nat)
  | inventory, [] => some inventory
  | inventory, item :: rest =>
    if item ∈ inventory then removeStock (inventory.erase item) rest else none

def effectiveSource (world : World) : Nat := world.source.getD world.originSource

def sourceMatches (world : World) (expected : Option Nat) : Bool :=
  match expected with
  | none => world.source.isNone
  | some chapter => chapter == effectiveSource world

def reduce (world : World) (entry : Entry) : Option World := do
  if entry.id = 0 || entry.expectedTurn ≠ world.turn || !sourceMatches world entry.expectedSource then none
  else
    let inventory ← removeStock world.inventory entry.transition.take
    let turn := world.turn + 1
    let time := world.time + 1
    some { world with
      turn := turn, time := time, inventory := inventory ++ entry.transition.give,
      playerLocation := entry.transition.destination.or world.playerLocation,
      events := world.events ++ entry.transition.eventPayloads.map (fun event => (turn, time, event)) }

theorem commit_ticks_clocks (world next : World) (entry : Entry)
    (accepted : reduce world entry = some next) :
    next.turn = world.turn + 1 ∧ next.time = world.time + 1 := by
  simp only [reduce] at accepted
  split at accepted
  · contradiction
  · cases h : removeStock world.inventory entry.transition.take
    · simp [h] at accepted
    · simp [h] at accepted
      subst next
      simp

structure Timeline where
  world : World
  journal : List Entry
  deriving DecidableEq

def complete (timeline : Timeline) (completion : Completion) : Timeline × Bool :=
  if completion.submittedCheck ≠ completion.entry.frozenCheck then (timeline, false)
  else
    match reduce timeline.world completion.entry with
    | none => (timeline, false)
    | some next => (⟨next, timeline.journal ++ [completion.entry]⟩, true)

theorem rejected_completion_preserves_checkpoint (timeline : Timeline) (completion : Completion)
    (rejected : (complete timeline completion).2 = false) :
    (complete timeline completion).1 = timeline := by
  by_cases check : completion.submittedCheck = completion.entry.frozenCheck
  · cases h : reduce timeline.world completion.entry <;> simp_all [complete]
  · simp [complete, check]

def replay : World → List Entry → Option World
  | world, [] => some world
  | world, entry :: rest => (reduce world entry).bind (replay · rest)

theorem replay_append (world : World) (first suffix : List Entry) :
    replay world (first ++ suffix) = (replay world first).bind (replay · suffix) := by
  induction first generalizing world with
  | nil => rfl
  | cons entry rest ih =>
    cases h : reduce world entry <;> simp [replay, h, ih]

def runLocal (timeline : Timeline) : List Completion → Timeline
  | [] => timeline
  | completion :: rest => runLocal (complete timeline completion).1 rest

theorem rejected_prefix_preserves_checkpoint (timeline : Timeline) (attempts : List Completion)
    (rejected : ∀ attempt ∈ attempts, (complete timeline attempt).2 = false) :
    runLocal timeline attempts = timeline := by
  induction attempts with
  | nil => rfl
  | cons first rest ih =>
    have ignored := rejected_completion_preserves_checkpoint timeline first (rejected first (by simp))
    simp only [runLocal, ignored]
    exact ih (fun attempt member => rejected attempt (by simp [member]))

theorem completed_journal_replays (checkpoint : World) (timeline : Timeline)
    (history : List Completion) (already : replay checkpoint timeline.journal = some timeline.world) :
    let result := runLocal timeline history
    replay checkpoint result.journal = some result.world := by
  induction history generalizing timeline with
  | nil => exact already
  | cons completion rest ih =>
    apply ih
    by_cases check : completion.submittedCheck = completion.entry.frozenCheck
    · cases h : reduce timeline.world completion.entry <;>
        simp [complete, check, h, replay_append, already, replay]
    · simpa [complete, check] using already

theorem replay_ticks_for_each_journal_entry (checkpoint world : World) (journal : List Entry)
    (result : replay checkpoint journal = some world) :
    world.turn = checkpoint.turn + journal.length ∧ world.time = checkpoint.time + journal.length := by
  induction journal generalizing checkpoint with
  | nil =>
    simp [replay] at result
    subst world
    simp
  | cons entry rest ih =>
    cases h : reduce checkpoint entry with
    | none => simp [replay, h] at result
    | some updated =>
      obtain ⟨turn, time⟩ := commit_ticks_clocks checkpoint updated entry h
      obtain ⟨finalTurn, finalTime⟩ := ih updated (by simpa [replay, h] using result)
      simp only [List.length_cons]
      omega

abbrev Repository := Scope → Timeline

def applyScoped (store : Repository) (scope : Scope) (completion : Completion) : Repository :=
  fun reader => if reader = scope then (complete (store reader) completion).1 else store reader

def runScoped (store : Repository) : List (Scope × Completion) → Repository
  | [] => store
  | (scope, completion) :: rest => runScoped (applyScoped store scope completion) rest

def selected (scope : Scope) (history : List (Scope × Completion)) : List Completion :=
  (history.filter (fun request => request.1 == scope)).map Prod.snd

theorem histories_observe_only_their_own_scope (store : Repository) (scope : Scope)
    (history : List (Scope × Completion)) :
    runScoped store history scope = runLocal (store scope) (selected scope history) := by
  induction history generalizing store with
  | nil => rfl
  | cons next rest ih =>
    rcases next with ⟨owner, completion⟩
    simp only [runScoped, ih, selected, List.filter_cons]
    by_cases same : owner = scope
    · subst owner
      simp [applyScoped, runLocal]
    · simp [applyScoped, Ne.symm same, same]

inductive Status where
  | inProgress | completed | failed
  deriving DecidableEq

inductive Projection where
  | pending | saved | skipped
  deriving DecidableEq

structure StatusRow where
  scope : Scope
  id : Nat
  status : Status
  projection : Projection
  deriving DecidableEq

structure StatusView where
  status : Status
  projection : Option Projection
  source : Option Nat
  deriving DecidableEq

def readStatus (store : Repository) (rows : List StatusRow) (scope : Scope) (id : Nat) :
    Repository × List StatusRow × Option StatusView :=
  let matching := rows.find? (fun row => row.scope == scope && row.id == id)
  (store, rows, matching.map fun row =>
    ⟨row.status, if row.status = .completed then some row.projection else none,
     some (max (effectiveSource (store scope).world)
       (max (store scope).world.playerCheckpoint (store scope).world.latestChoice))⟩)

theorem status_leaves_both_stores_unchanged (store : Repository) (rows : List StatusRow)
    (scope : Scope) (id : Nat) :
    (readStatus store rows scope id).1 = store ∧
    (readStatus store rows scope id).2.1 = rows := by
  exact ⟨rfl, rfl⟩

theorem status_does_not_expose_foreign_row (store : Repository) (scope : Scope) (id : Nat)
    (rows : List StatusRow) (foreign : ∀ row ∈ rows, row.scope ≠ scope ∨ row.id ≠ id) :
    (readStatus store rows scope id).2.2 = none := by
  induction rows with
  | nil => rfl
  | cons row rest ih =>
    have head := foreign row (by simp)
    have tail := ih (fun other mem => foreign other (by simp [mem]))
    have misses : (row.scope == scope && row.id == id) = false := by
      rcases head with different | different <;> simp [different]
    simpa only [readStatus, List.find?_cons, misses, Bool.false_eq_true, ite_false] using tail

namespace RestrictedChoiceView

inductive Key where
  | choices | events | player | session | extension (name : Nat)
  deriving DecidableEq

inductive Field where
  | array (payload : List Nat) | chapter (value : Int) | invalid
  deriving DecidableEq

structure Snapshot where
  scope : Scope
  updatedAt : Nat
  fields : List (Key × Field)
  deriving DecidableEq

inductive Error where
  | invalidChoices | invalidPlayer | invalidSession | identityUnavailable | needsPlayer
  | chapterUnavailable | behind
  deriving DecidableEq

def field (world : Snapshot) (key : Key) : Option Field :=
  (world.fields.find? (fun entry => entry.1 == key)).map Prod.snd

def rows (world : Snapshot) : Except Error (List Nat) :=
  match field world .choices with
  | none => .error .invalidChoices
  | some value =>
    match value with
    | .array values => .ok values
    | .chapter _ | .invalid => .error .invalidChoices

def project (world : Snapshot) : Except Error Snapshot := do
  let values ← rows world
  pure { world with fields := [(.choices, .array values), (.events, .array [])] }

theorem restricted_exact_fields (world : Snapshot) (values : List Nat)
    (array : rows world = .ok values) :
    project world = .ok ⟨world.scope, world.updatedAt,
      [(.choices, .array values), (.events, .array [])]⟩ := by
  unfold project
  rw [array]
  rfl

def recheck (identity : Except Error Bool) (world : Snapshot) : Except Error Snapshot := do
  if ← identity then pure world else project world

theorem recheck_cannot_unredact (world : Snapshot) (values : List Nat)
    (array : rows world = .ok values) (selfReader : Bool) :
    (project world).bind (recheck (.ok selfReader)) = project world := by
  rw [restricted_exact_fields world values array]
  cases selfReader <;> rfl

-- Treat the validator as a function of the exact payload, including failure.
abbrev ChoiceCeiling := List Nat → Except Error (Option Int)

def choiceScalar (decode : ChoiceCeiling) (world : Snapshot) : Except Error (Option Int) :=
  (rows world).bind decode

def component (key : Key) (error : Error) (world : Snapshot) : Except Error (Option Int) :=
  match field world key with
  | none => .ok none
  | some value =>
    match value with
    | .chapter chapter => .ok (some chapter)
    | .array _ | .invalid => .error error

def highWater (decode : ChoiceCeiling) (world : Snapshot) : Except Error (Option Int) := do
  let choice ← choiceScalar decode world
  let player ← component .player .invalidPlayer world
  let session ← component .session .invalidSession world
  pure ((choice.toList ++ player.toList ++ session.toList).max?)

theorem projected_high_water (decode : ChoiceCeiling) (world : Snapshot) :
    (project world).bind (highWater decode) = choiceScalar decode world := by
  unfold project choiceScalar
  generalize rows world = selected
  cases selected with
  | error => rfl
  | ok values =>
    simp only [Except.bind, pure, Except.pure]
    unfold highWater choiceScalar
    change (decode values).bind _ = decode values
    cases decode values with
    | error => rfl
    | ok ceiling => cases ceiling <;> rfl

inductive Read where
  | identity | currentChapter
  deriving DecidableEq

def checkSource (ceiling : Except Error (Option Int)) (chapter : Option Int) :
    List Read × Except Error Unit :=
  match ceiling with
  | .error error => ([], .error error)
  | .ok none => ([], .ok ())
  | .ok (some source) =>
    ([.currentChapter], match chapter with
      | none => .error .chapterUnavailable
      | some observed => if observed < source then .error .behind else .ok ())

-- Only the restricted ceiling expression changes. The full self path and
-- the two earlier gates are shared. Successful admission retains the input.
def observe (decode : ChoiceCeiling) (restricted : Snapshot → Except Error (Option Int))
    (world : Snapshot) (identity : Except Error Bool) (chapter : Option Int) :
    List Read × Except Error Snapshot :=
  match component .player .invalidPlayer world with
  | .error error => ([], .error error)
  | .ok player =>
    match identity with
    | .error error => ([.identity], .error error)
    | .ok selfReader =>
      if selfReader && player.isNone then ([.identity], .error .needsPlayer)
      else
        let checked := checkSource (if selfReader then highWater decode world else restricted world) chapter
        (.identity :: checked.1, checked.2.map (fun _ => world))

theorem restricted_observations_preserved (decode : ChoiceCeiling)
    (world : Snapshot) (identity : Except Error Bool) (chapter : Option Int) :
    observe decode (fun snapshot => (project snapshot).bind (highWater decode)) world identity chapter =
      observe decode (choiceScalar decode) world identity chapter := by
  unfold observe
  cases component .player .invalidPlayer world with
  | error => rfl
  | ok player =>
    cases identity with
    | error => rfl
    | ok selfReader =>
      cases selfReader with
      | true => rfl
      | false =>
        exact congrArg (fun ceiling =>
          let checked := checkSource ceiling chapter
          (Read.identity :: checked.1, checked.2.map (fun _ => world)))
          (projected_high_water decode world)

def sample : Snapshot := ⟨⟨1, 2⟩, 3,
  [(.choices, .array [9]), (.events, .array [8]), (.player, .chapter 1),
    (.session, .invalid), (.extension 5, .invalid)]⟩

def sampleDecoder : ChoiceCeiling := fun rows =>
  if rows.contains 0 then .error .invalidChoices else .ok ((rows.map Int.ofNat).max?)

example : (project sample).bind (recheck (.ok true)) =
    .ok ⟨sample.scope, sample.updatedAt, [(.choices, .array [9]), (.events, .array [])]⟩ := by rfl

example : observe sampleDecoder (choiceScalar sampleDecoder) sample (.ok false) (some 8) =
    ([.identity, .currentChapter], .error .behind) := by rfl

example : observe sampleDecoder (choiceScalar sampleDecoder)
    { sample with fields := [(.choices, .array [])] } (.ok false) none =
    ([.identity], .ok ⟨sample.scope, sample.updatedAt, [(.choices, .array [])]⟩) := by rfl

example : observe sampleDecoder (choiceScalar sampleDecoder)
    { sample with fields := [(.choices, .array [9, 0])] } (.ok false) none =
    ([.identity], .error .invalidChoices) := by rfl

example : project { sample with fields := [] } = .error .invalidChoices := by rfl
example : project { sample with fields := [(.choices, .invalid)] } =
    .error .invalidChoices := by rfl

example : observe sampleDecoder (choiceScalar sampleDecoder)
    { sample with fields := [(.player, .invalid)] } (.error .identityUnavailable) none =
    ([], .error .invalidPlayer) := by rfl

example : observe sampleDecoder (choiceScalar sampleDecoder)
    { sample with fields := [] } (.ok true) none = ([.identity], .error .needsPlayer) := by rfl

end RestrictedChoiceView

inductive Reply where
  | rejectedTransition
  | acceptedTransition (validConsequence : Bool)
  | providerFailure
  | oversized
  deriving DecidableEq

inductive Choice where
  | awaiting | exhausted | accepted | invalidConsequence | providerFailure | oversized
  deriving DecidableEq

def choiceCall : Nat → List Reply → Nat × Choice
  | 0, _ => (0, .exhausted)
  | _ + 1, [] => (0, .awaiting)
  | fuel + 1, reply :: rest =>
    match reply with
    | .providerFailure => (1, .providerFailure)
    | .oversized => (1, .oversized)
    | .acceptedTransition valid => (1, if valid then .accepted else .invalidConsequence)
    | .rejectedTransition =>
      let next := choiceCall fuel rest
      (next.1 + 1, next.2)

theorem choice_dispatch_limit (fuel : Nat) (replies : List Reply) :
    (choiceCall fuel replies).1 ≤ fuel := by
  induction fuel generalizing replies with
  | zero => simp [choiceCall]
  | succ fuel ih =>
    cases replies with
    | nil => simp [choiceCall]
    | cons reply rest =>
      have bound := ih rest
      cases reply <;> simp [choiceCall] <;> omega

theorem choice_stops_on_terminal_outcome (fuel : Nat) (reply : Reply) (rest : List Reply)
    (terminal : reply ≠ .rejectedTransition) :
    choiceCall (fuel + 1) (reply :: rest) = choiceCall (fuel + 1) [reply] := by
  cases reply <;> simp_all [choiceCall]

def checkpoint : World := ⟨2, 8, 2, some 3, 2, 1, [1, 2], some 4, []⟩
def timeline : Timeline := ⟨checkpoint, []⟩
def badRemoval : Entry := ⟨9, 2, some 3, some 1, ⟨[1, 3], [8], some 9, [7]⟩⟩
def proper : Completion :=
  ⟨{ badRemoval with transition := { badRemoval.transition with take := [1] } }, some 1⟩

example : sourceMatches { checkpoint with source := none } (some 2) = true := by decide
example : sourceMatches { checkpoint with source := none } none = true := by decide
example : sourceMatches checkpoint none = false := by decide
example : complete timeline ⟨badRemoval, some 1⟩ = (timeline, false) := by decide
example : (runLocal timeline [⟨badRemoval, some 1⟩, proper]).world.inventory = [2, 8] := by decide
example : runScoped (fun _ => timeline) [(⟨1, 2⟩, proper)] ⟨4, 2⟩ = timeline := by decide
example : (readStatus (fun _ => timeline) [⟨⟨1, 2⟩, 9, .completed, .saved⟩] ⟨4, 2⟩ 9).2.2 =
    none := by decide
example : choiceCall 3 [.rejectedTransition, .rejectedTransition, .rejectedTransition,
    .acceptedTransition true] = (3, .exhausted) := by decide
example : choiceCall 3 [.rejectedTransition, .providerFailure, .acceptedTransition true] =
    (2, .providerFailure) := by decide

example : choiceCall 3 [.rejectedTransition, .oversized, .acceptedTransition true] =
    (2, .oversized) := by decide
example : choiceCall 3 [.acceptedTransition false, .acceptedTransition true] =
    (1, .invalidConsequence) := by decide

namespace CommitSections

inductive Section (α : Type) where
  | missing | malformed (raw : Nat) | present (value : α)
  deriving DecidableEq

inductive Error where
  | earlier (reason : Nat) | root | player (reason : Nat) | session (reason : Nat)
  | events | locations | threads
  deriving DecidableEq

abbrev Rows := List (Nat × Nat)

structure Snapshot where
  objectRoot : Bool
  player : Nat
  session : Nat
  events : Section (List Nat)
  locations : Section Rows
  threads : Section Rows
  untouched : Nat
  updatedAt : Nat
  deriving DecidableEq

structure Edits where
  player : Except Error Nat
  session : Except Error Nat
  events : List Nat
  locations : Rows
  threads : Rows

def readSection {α : Type} (error : Error) (value : Section (List α)) : Except Error (List α) :=
  match value with
  | .missing => .ok []
  | .malformed _ => .error error
  | .present contents => .ok contents

-- Rows denote valid objects with stable key equality. Both reducers use the
-- same ordered overwrites; the list is a representation of the known keys.
def upsert (before changes : Rows) : Rows :=
  changes.foldl (fun rows change => (rows.filter (fun row => row.1 != change.1)) ++ [change]) before

def staged (before : Snapshot) (edits : Edits) : Except Error Snapshot := do
  if !before.objectRoot then throw .root
  let player ← edits.player
  let next := { before with player }
  let session ← edits.session
  let next := { next with session }
  let events ← readSection .events next.events
  let next := { next with events := .present (events ++ edits.events) }
  let locations ← readSection .locations next.locations
  let next := { next with locations := .present (upsert locations edits.locations) }
  let threads ← readSection .threads next.threads
  return { next with threads := .present (upsert threads edits.threads) }

def preflight (before : Snapshot) (edits : Edits) : Except Error Snapshot := do
  if !before.objectRoot then throw .root
  let player ← edits.player
  let session ← edits.session
  let events ← readSection .events before.events
  let locations ← readSection .locations before.locations
  let threads ← readSection .threads before.threads
  return { before with
    player := player, session := session, events := .present (events ++ edits.events),
    locations := .present (upsert locations edits.locations),
    threads := .present (upsert threads edits.threads) }

theorem staged_equals_preflight (before : Snapshot) (edits : Edits) :
    staged before edits = preflight before edits := by
  rfl

def publish (before : Snapshot) (now : Nat) (next : Except Error Snapshot) :
    Snapshot × Except Error Unit :=
  match next with
  | .error error => (before, .error error)
  | .ok committed => ({ committed with updatedAt := now }, .ok ())

def checkedCommit (before : Snapshot) (edits : Except Error Edits) (now : Nat) :
    Snapshot × Except Error Unit :=
  publish before now (edits.bind (preflight before))

-- Earlier validator results and the successful clock sample are shared inputs.
theorem same_world_and_result (before : Snapshot) (edits : Except Error Edits) (now : Nat) :
    publish before now (edits.bind (staged before)) =
      checkedCommit before edits now := by
  cases edits with
  | error => rfl
  | ok edits =>
    change publish before now (staged before edits) = publish before now (preflight before edits)
    rw [staged_equals_preflight]

theorem failure_preserves_world (before : Snapshot) (edits : Except Error Edits)
    (now : Nat) (error : Error)
    (failed : (checkedCommit before edits now).2 = .error error) :
    checkedCommit before edits now = (before, .error error) := by
  unfold checkedCommit at failed ⊢
  generalize edits.bind (preflight before) = result at failed ⊢
  cases result with
  | ok after => cases failed
  | error reason =>
    cases failed
    rfl

def emptyEdits : Edits := ⟨.ok 5, .ok 6, [], [], []⟩
def absent : Snapshot := ⟨true, 1, 2, .missing, .missing, .missing, 3, 4⟩

example : checkedCommit { absent with threads := .malformed 9 } (.ok emptyEdits) 10 =
    ({ absent with threads := .malformed 9 }, .error .threads) := by rfl

example : (preflight { absent with locations := .malformed 9, threads := .malformed 8 }
    emptyEdits) = .error .locations := by rfl

example : checkedCommit absent (.ok emptyEdits) 10 =
    (⟨true, 5, 6, .present [], .present [], .present [], 3, 10⟩, .ok ()) := by rfl

end CommitSections

end WorldEvolutionReplay
