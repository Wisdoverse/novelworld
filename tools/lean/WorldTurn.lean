import Init

namespace WorldTurn

structure Request where
  fingerprint : Nat
  turn : Nat
  source : Nat
  deriving DecidableEq, Repr

structure Claim where
  key : Nat
  request : Request
  attempt : Nat
  deriving DecidableEq, Repr

structure Entry where
  claim : Claim
  witnessed : Bool
  deriving DecidableEq, Repr

inductive Slot where
  | idle
  | live (claim : Claim)
  | expired (claim : Claim)
  | projection (entry : Entry) (acknowledged : Bool)
  deriving DecidableEq, Repr

structure KeyRecord where
  request : Request
  attempt : Nat
  superseded : Bool := false

structure State where
  source : Nat := 1
  clock : Nat := 0
  journal : List Entry := []
  grants : Nat := 0
  slot : Slot := .idle
  keys : Nat → Option KeyRecord := fun _ => none
  facts : List Nat := []

def initial : State := {}

def entryFor (s : State) (key : Nat) : Option Entry :=
  s.journal.find? (fun entry => entry.claim.key == key)

def setKey (keys : Nat → Option KeyRecord) (key : Nat) (record : KeyRecord) :
    Nat → Option KeyRecord :=
  fun other => if other = key then some record else keys other

def grant (s : State) (key : Nat) (request : Request) : State :=
  let attempt := ((s.keys key).map KeyRecord.attempt).getD 0 + 1
  let keys := match s.slot with
    | .expired old =>
        if old.key = key then s.keys
        else setKey s.keys old.key ⟨old.request, old.attempt, true⟩
    | _ => s.keys
  { s with slot := .live ⟨key, request, attempt⟩, grants := s.grants + 1,
           keys := setKey keys key ⟨request, attempt, false⟩ }

inductive BeginResult where
  | conflict | stale | busy | granted
  | replay (entry : Entry)
  deriving DecidableEq, Repr

def beginTurn (s : State) (key : Nat) (request : Request) : State × BeginResult :=
  match entryFor s key with
  | some entry => if request = entry.claim.request then (s, .replay entry) else (s, .conflict)
  | none =>
      if ((s.keys key).map (fun row => row.request != request || row.superseded)).getD false then
        (s, .conflict)
      else if request.turn ≠ s.clock ∨ request.source ≠ s.source then (s, .stale)
      else match s.slot with
        | .live _ | .projection _ _ => (s, .busy)
        | .idle | .expired _ => (grant s key request, .granted)

inductive Action where
  | begin (key : Nat) (request : Request)
  | expire
  | renew (key token : Nat)
  | fail (key token : Nat)
  | complete (key token : Nat) (witnessed : Bool)
  | writeFact (key : Nat) (visible : Bool)
  | acknowledgeFact (key : Nat)
  | finishSaved (key : Nat)
  | finishSkipped (key : Nat) (visible : Bool)
  | admitSource (next : Nat)
  deriving Repr

def step (s : State) : Action → State
  | .begin key request => (beginTurn s key request).1
  | .expire => match s.slot with
      | .live c => { s with slot := .expired c }
      | _ => s
  | .renew key token => match s.slot with
      | .expired c =>
          if key = c.key ∧ token = c.attempt then { s with slot := .live c } else s
      | _ => s
  | .fail key token => match s.slot with
      | .live c | .expired c =>
          if key = c.key ∧ token = c.attempt then { s with slot := .idle } else s
      | _ => s
  | .complete key token witnessed => match s.slot with
      | .live c =>
          if key = c.key ∧ token = c.attempt ∧ c.request.turn = s.clock ∧
              c.request.source = s.source then
            let entry : Entry := ⟨c, witnessed⟩
            { s with clock := s.clock + 1, journal := entry :: s.journal,
                     slot := .projection entry false }
          else s
      | _ => s
  | .writeFact key visible => match s.slot with
      | .projection entry _ =>
          if key = entry.claim.key ∧ entry.witnessed = true ∧ visible = true ∧ key ∉ s.facts then
            { s with facts := key :: s.facts }
          else s
      | _ => s
  | .acknowledgeFact key => match s.slot with
      | .projection entry _ =>
          if key = entry.claim.key ∧ key ∈ s.facts then
            { s with slot := .projection entry true }
          else s
      | _ => s
  | .finishSaved key => match s.slot with
      | .projection entry true => if key = entry.claim.key then { s with slot := .idle } else s
      | _ => s
  | .finishSkipped key visible => match s.slot with
      | .projection entry _ =>
          if key = entry.claim.key ∧ (entry.witnessed = false ∨ visible = false) then
            { s with slot := .idle }
          else s
      | _ => s
  | .admitSource next =>
      if s.slot = .idle ∧ next = s.source + 1 then { s with source := next } else s

def run (s : State) (actions : List Action) : State :=
  actions.foldl step s

def consistent (s : State) : Prop :=
  s.clock = s.journal.length ∧ s.facts.Nodup

theorem begin_preserves (h : consistent s) : consistent (beginTurn s key req).1 := by
  unfold beginTurn
  split
  · split <;> exact h
  · split
    · exact h
    · split
      · exact h
      · split <;> simpa [consistent, grant] using h

theorem step_consistent (h : consistent s) :
    consistent (step s action) := by
  cases action with
  | begin => exact begin_preserves h
  | expire => cases slotEq : s.slot <;> simpa [step, slotEq, consistent] using h
  | renew | fail | acknowledgeFact | finishSaved | finishSkipped | admitSource =>
      simp only [step]
      repeat' first | split
      all_goals simpa [consistent] using h
  | complete =>
      simp only [step]
      split
      · split
        · simpa [consistent, Nat.succ_eq_add_one] using h
        · exact h
      · exact h
  | writeFact =>
      simp only [step]
      split
      · split
        · rename_i guard
          exact ⟨h.1, List.nodup_cons.mpr ⟨guard.2.2.2, h.2⟩⟩
        · exact h
      · exact h

theorem trace_consistent (actions : List Action) : consistent (run initial actions) := by
  have preserve (s : State) (h : consistent s) : consistent (run s actions) := by
    induction actions generalizing s with
    | nil => exact h
    | cons action rest ih => exact ih _ (step_consistent (action := action) h)
  exact preserve initial (by simp [consistent, initial])

def sourceConsistent (s : State) : Prop :=
  match s.slot with
  | .idle => True
  | .live claim | .expired claim => claim.request.source = s.source
  | .projection entry _ => entry.claim.request.source = s.source

theorem step_source_consistent (h : sourceConsistent s) : sourceConsistent (step s action) := by
  cases action with
  | begin key request =>
      simp only [step, beginTurn]
      split
      · split <;> exact h
      · split
        · exact h
        · split
          · exact h
          · rename_i current
            have source : request.source = s.source := Decidable.byContradiction
              (fun stale => current (Or.inr stale))
            split <;> first | exact h | simpa [sourceConsistent, grant] using source
  | expire | renew | fail | complete | writeFact | acknowledgeFact | finishSaved | finishSkipped
  | admitSource =>
      cases slotEq : s.slot <;> simp only [step, slotEq] <;>
        (repeat' first | split) <;> simp_all [sourceConsistent]

theorem trace_source_consistent (actions : List Action) : sourceConsistent (run initial actions) := by
  have preserve (s : State) (h : sourceConsistent s) : sourceConsistent (run s actions) := by
    induction actions generalizing s with
    | nil => exact h
    | cons action rest ih => exact ih _ (step_source_consistent (action := action) h)
  exact preserve initial (by simp [sourceConsistent, initial])

theorem outstanding_blocks_source (occupied : s.slot ≠ .idle) :
    step s (.admitSource next) = s := by
  simp [step, occupied]

def writerEntry (clock : Nat) : State :=
  { initial with source := 2, clock }

def queuedRequest (fingerprint turn : Nat) (source : Option Nat) : Request :=
  ⟨fingerprint, turn, source.getD 2⟩

theorem queued_source_first (clock key fingerprint turn : Nat) (source : Option Nat) :
    let advanced := step (writerEntry clock) (.admitSource 3)
    let reservation := beginTurn advanced key (queuedRequest fingerprint turn source)
    reservation.2 = (if turn = clock ∧ source = some 3 then .granted else .stale) ∧
      reservation.1.source = 3 ∧ reservation.1.clock = clock := by
  cases source <;> simp [writerEntry, queuedRequest, step, beginTurn, grant, entryFor, initial]
  all_goals split <;> simp_all <;> omega

theorem queued_turn_first (clock key fingerprint turn : Nat) (source : Option Nat) :
    let reservation := beginTurn (writerEntry clock) key (queuedRequest fingerprint turn source)
    let granted := turn = clock ∧ source.getD 2 = 2
    let final := step reservation.1 (.admitSource 3)
    reservation.2 = (if granted then .granted else .stale) ∧
      final.source = (if granted then 2 else 3) ∧ final.clock = clock := by
  simp [writerEntry, queuedRequest, step, beginTurn, grant, entryFor, initial]
  split <;> simp_all <;> omega

example :
    let advanced := step (writerEntry 0) (.admitSource 3)
    advanced.source = 3 ∧
      (beginTurn advanced 11 (queuedRequest 8 0 (some 3))).2 = .granted := by decide

example :
    (beginTurn (step (writerEntry 0) (.admitSource 3)) 11 (queuedRequest 8 0 none)).2 = .stale :=
  by decide

theorem stale_completion_cannot_write (live : s.slot = .live claim)
    (stale : key ≠ claim.key ∨ token ≠ claim.attempt) :
    step s (.complete key token witnessed) = s := by
  rcases stale with stale | stale <;> simp [step, live, stale]

theorem expired_completion_cannot_write (expired : s.slot = .expired claim) :
    step s (.complete key token witnessed) = s := by
  simp [step, expired]

theorem exact_replay_cannot_write (stored : entryFor s key = some entry)
    (exactRequest : request = entry.claim.request) :
    beginTurn s key request = (s, .replay entry) := by
  simp [beginTurn, stored, exactRequest]

theorem fact_retry_cannot_duplicate (pending : s.slot = .projection entry acknowledged)
    (existsFact : key ∈ s.facts) : step s (.writeFact key visible) = s := by
  simp [step, pending, existsFact]

theorem finishSaved_requires_ack (pending : s.slot = .projection entry false) :
    step s (.finishSaved key) = s := by
  simp [step, pending]

theorem absent_fact_cannot_acknowledge_or_save
    (pending : s.slot = .projection entry false) (absent : key ∉ s.facts) :
    run s [.acknowledgeFact key, .finishSaved key] = s := by
  simp [run, step, pending, absent]

theorem pending_projection_recovers_after_lost_ack
    (pending : s.slot = .projection entry false) (committed : entry.claim.key ∈ s.facts) :
    run s [.writeFact entry.claim.key true, .acknowledgeFact entry.claim.key,
      .finishSaved entry.claim.key] = { s with slot := .idle } := by
  simp [run, step, pending, committed]

def firstRequest : Request := ⟨8, 0, 1⟩

example :
    let expired := run initial [.begin 5 firstRequest, .expire, .admitSource 2]
    (expired.slot, expired.source) = (.expired ⟨5, firstRequest, 1⟩, 1) ∧
      (run expired [.fail 5 1, .admitSource 2]).source = 2 := by decide

def completed : State := run initial
  [.begin 5 firstRequest, .expire, .begin 5 firstRequest,
   .complete 5 1 true, .complete 5 2 true]

example : (completed.clock, completed.journal.length, completed.grants) = (1, 1, 2) := by decide

example : (run completed [.admitSource 2]).source = 1 := by decide

example : (run completed [.acknowledgeFact 5, .finishSaved 5, .admitSource 2]).source = 1 := by decide

def afterFactRecovery : State := run completed
  [.writeFact 5 true, .writeFact 5 true, .acknowledgeFact 5, .finishSaved 5, .admitSource 2]

example : (afterFactRecovery.source, afterFactRecovery.facts, afterFactRecovery.grants) = (2, [5], 2) := by decide

example : (beginTurn afterFactRecovery 5 firstRequest).2 =
    .replay ⟨⟨5, firstRequest, 2⟩, true⟩ := by decide

example : (run completed [.writeFact 5 true, .finishSkipped 5 false]).facts = [5] := by decide

def rotateOne : List α → List α
  | [] => []
  | first :: rest => rest ++ [first]

def rotate (n : Nat) (queue : List α) : List α :=
  match n with
  | 0 => queue
  | n + 1 => rotate n (rotateOne queue)

theorem rotate_selected_prefix (beforeItems rest : List α) :
    rotate beforeItems.length (beforeItems ++ rest) = rest ++ beforeItems := by
  induction beforeItems generalizing rest with
  | nil => simp [rotate]
  | cons first tail ih =>
      simpa [rotate, rotateOne, List.append_assoc] using ih (rest ++ [first])

theorem scanner_reaches (beforeItems suffix : List α) (target : α) :
    (rotate beforeItems.length (beforeItems ++ target :: suffix)).head? = some target := by
  rw [rotate_selected_prefix]
  rfl

example : (rotate 2 [3, 5, 7]).head? = some 7 := by decide

structure LocalResultRow (Metadata : Type u) (Json : Type v) where
  metadata : Metadata
  result : Option Json

def takeCompletedResult (decode : Metadata → Json → Except Error Result) (missing : Error)
    (eligible : Bool) (row : LocalResultRow Metadata Json) :
    Option (Except Error Result) × LocalResultRow Metadata Json :=
  if eligible then
    let taken := row.result
    let remaining := { row with result := none }
    let outcome := taken.elim (.error missing) (decode remaining.metadata)
    (some outcome, remaining)
  else (none, row)

theorem completed_result_is_single_use
    (decode : Metadata → Json → Except Error Result) (missing : Error)
    (row : LocalResultRow Metadata Json) :
    let (observed, remaining) := takeCompletedResult decode missing true row
    observed = some (match row.result with
      | none => .error missing
      | some json => decode row.metadata json) ∧
    remaining.metadata = row.metadata ∧ remaining.result = none ∧
    takeCompletedResult decode missing true remaining = (some (.error missing), remaining) := by
  cases row with
  | mk metadata result => cases result <;> exact ⟨rfl, rfl, rfl, rfl⟩

theorem ineligible_keeps_completed_result
    (decode : Metadata → Json → Except Error Result) (missing : Error)
    (row : LocalResultRow Metadata Json) :
    takeCompletedResult decode missing false row = (none, row) := rfl

-- Keys encode distinct reader/novel pairs. Each action is one atomic local step.
abbrev ReaderNovel := Nat × Nat

def routedStep (states : ReaderNovel → State) (entry : ReaderNovel × Action)
    (key : ReaderNovel) : State :=
  if entry.1 = key then step (states key) entry.2 else states key

theorem scoped_run (states : ReaderNovel → State) (actions : List (ReaderNovel × Action))
    (key : ReaderNovel) :
    (actions.foldl routedStep states) key =
      run (states key) ((actions.filter (fun entry => entry.1 == key)).map Prod.snd) := by
  induction actions generalizing states with
  | nil => rfl
  | cons entry rest ih =>
    rw [List.foldl_cons, ih]
    by_cases same : entry.1 = key <;> simp [same, routedStep, run]

example :
    let routed := ([((1, 2), Action.admitSource 2)] : List (ReaderNovel × Action))
    ((routed.foldl routedStep (fun _ => initial)) (1, 1)).source = 1 := by decide

def promptHistoryTail (history : List α) : List α :=
  history.drop (history.length - 8)

theorem prompt_history_slice (history : Array α) :
    (history.extract (history.size - 8) history.size).toList = promptHistoryTail history.toList := by
  simp only [promptHistoryTail, Array.toList_extract]
  apply List.take_of_length_le
  simp

theorem prompt_history_index (history : List α) (index : Nat) :
    (promptHistoryTail history)[index]? = history[history.length - 8 + index]? := by
  exact List.getElem?_drop

theorem prompt_history_length (history : List α) :
    (promptHistoryTail history).length = min history.length 8 := by
  simp only [promptHistoryTail, List.length_drop]
  omega

def projectPromptHistory (choiceError : α → Option ε) (eventError : β → Option ε)
    (choices : List α) (events : List β) : Except ε (List α × List β) :=
  match choices.findSome? choiceError with
  | some error => .error error
  | none => match events.findSome? eventError with
    | some error => .error error
    | none => .ok (promptHistoryTail choices, promptHistoryTail events)

theorem prompt_first_choice_error (choiceError : α → Option ε) (eventError : β → Option ε)
    (before after : List α) (events : List β) (item : α) (error : ε)
    (priorGood : before.findSome? choiceError = none) (bad : choiceError item = some error) :
    projectPromptHistory choiceError eventError (before ++ item :: after) events = .error error := by
  simp [projectPromptHistory, priorGood, bad]

theorem prompt_first_event_error (choiceError : α → Option ε) (eventError : β → Option ε)
    (choices : List α) (before after : List β) (item : β) (error : ε)
    (choicesGood : choices.findSome? choiceError = none)
    (priorGood : before.findSome? eventError = none) (bad : eventError item = some error) :
    projectPromptHistory choiceError eventError choices (before ++ item :: after) = .error error := by
  simp [projectPromptHistory, choicesGood, priorGood, bad]

example : promptHistoryTail (List.range 9) = [1, 2, 3, 4, 5, 6, 7, 8] := by decide

example :
    let good := List.replicate 8 (none : Option Nat)
    projectPromptHistory id id (some 1 :: good) (some 2 :: good) = .error 1 ∧
      projectPromptHistory id id (none :: good) (some 2 :: good) = .error 2 := by
  exact ⟨rfl, rfl⟩

end WorldTurn
