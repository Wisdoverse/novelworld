import Init

namespace NovelWorld.TimingLease

inductive Claim where
  | turn (id attempt : Nat)
  | novelImport (id attempt : Nat)
  | gameRules (id modelVersion : Nat) (promptVersion : String) (attempt : Nat)
  deriving DecidableEq

inductive Reply where
  | granted | denied | error
  deriving DecidableEq

inductive Phase where
  | waiting (due : Nat)
  | renewing (nextDue : Nat)
  | stopped
  | lost
  deriving DecidableEq

inductive Event where
  | tick (now : Nat)
  | stopSelected
  | reply (result : Reply)

def period : Nat := 30000

def initial (firstTick : Nat) : Phase := .waiting (firstTick + period)

-- Tokio starts the next period at the delayed observation when lateness exceeds 5 ms.
def nextDue (due now : Nat) : Nat :=
  (if due + 5 < now then now else due) + period

def step (claim : Claim) (phase : Phase) (event : Event) : Phase × Option Claim :=
  match phase, event with
  | .waiting due, .tick now =>
    if due ≤ now then (.renewing (nextDue due now), some claim) else (phase, none)
  | .waiting _, .stopSelected => (.stopped, none)
  | .renewing next, .reply .granted => (.waiting next, none)
  | .renewing _, .reply .denied | .renewing _, .reply .error => (.lost, none)
  | _, _ => (phase, none)

def trace (claim : Claim) (phase : Phase) : List Event → List (Option Claim)
  | [] => []
  | event :: rest =>
    let (next, work) := step claim phase event
    work :: trace claim next rest

theorem before_first_tick (claim : Claim) {first now : Nat} (h : now < first + period) :
    step claim (initial first) (.tick now) = (initial first, none) := by
  simp [step, initial, Nat.not_le.mpr h]

theorem delayed_tick_preserves_claim (claim : Claim) {due now : Nat} (h : due + 5 < now) :
    step claim (.waiting due) (.tick now) =
      (.renewing (now + period), some claim) := by
  have eligible : due ≤ now := by omega
  simp [step, nextDue, eligible, h]

theorem first_eligible (claim : Claim) (first : Nat) :
    step claim (initial first) (.tick (first + period)) =
      (.renewing (first + period + period), some claim) := by
  simp [initial, step, nextDue]

theorem terminal_trace (claim : Claim) (events : List Event) :
    trace claim .lost events = events.map (fun _ => none) ∧
    trace claim .stopped events = events.map (fun _ => none) := by
  induction events with
  | nil => exact ⟨rfl, rfl⟩
  | cons event rest ih =>
    cases event <;> simp [trace, step, ih.1, ih.2]

theorem failed_renewal (claim : Claim) (due : Nat) {result : Reply}
    (h : result ≠ .granted) :
    step claim (.renewing due) (.reply result) = (.lost, none) := by
  cases result <;> simp_all [step]

theorem idle_stop (claim : Claim) (due : Nat) (events : List Event) :
    trace claim (.waiting due) (.stopSelected :: events) =
      none :: events.map (fun _ => none) := by
  simp [trace, step, (terminal_trace claim events).2]

theorem in_flight_stop (claim : Claim) (due : Nat) :
    step claim (.renewing due) .stopSelected = (.renewing due, none) := rfl

inductive Operation where
  | absent | polling | completed | interrupted
  deriving DecidableEq

def begin (lossObserved : Bool) : Operation :=
  if lossObserved then .absent else .polling

def poll (operationReady lossReady : Bool) : Operation :=
  if operationReady then .completed
  else if lossReady then .interrupted else .polling

theorem later_run_after_notice : begin true = .absent := rfl

theorem pending_operation_interrupted (claim : Claim) (due : Nat) {result : Reply}
    (h : result ≠ .granted) :
    (step claim (.renewing due) (.reply result)).1 = .lost ∧
    poll false true = .interrupted := by
  rw [failed_renewal claim due h]
  exact ⟨rfl, rfl⟩

-- A stop that is ready can lose to an eligible tick. The selected renewal can finish.
example :
    trace (.gameRules 3 4 "pinned" 2) (initial 0)
      [.tick 29999, .tick 95000, .stopSelected, .reply .granted, .stopSelected, .tick 125000] =
      [none, some (.gameRules 3 4 "pinned" 2), none, none, none, none] := by decide

-- Loss cannot preempt an operation that is first to return Ready in the same poll.
example : poll true true ≠ .interrupted := by decide

-- Delayed eligibility alone gives no upper bound on when a renewal starts.
example : trace (.turn 1 4) (initial 0) [.tick 1000000] = [some (.turn 1 4)] := by decide

end NovelWorld.TimingLease
