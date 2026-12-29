import Init

namespace OpsGateway

def standardMethods : List String :=
  ["GET", "HEAD", "POST", "PUT", "DELETE", "CONNECT", "OPTIONS", "TRACE", "PATCH", "QUERY"]

def methodLabels : List String := standardMethods ++ ["OTHER"]

def methodLabel (token : String) : String :=
  if standardMethods.contains token then token else "OTHER"

def pathLabel (matched : Option String) (_ : String) : String := matched.getD "unmatched"

def paths (templates : List String) : List String := templates ++ ["unmatched"]

def counterSupport (templates : List String) (statuses : List Nat) : List (String × String × Nat) :=
  methodLabels.flatMap fun method =>
    (paths templates).flatMap fun path => statuses.map fun status => (method, path, status)

def durationSupport (templates : List String) : List (String × String) :=
  methodLabels.flatMap fun method => (paths templates).map fun path => (method, path)

theorem every_method_has_a_bounded_label (token : String) : methodLabel token ∈ methodLabels := by
  by_cases known : token ∈ standardMethods <;> simp [methodLabel, methodLabels, known]

theorem every_bucket_is_realized (label : String) (known : label ∈ methodLabels) :
    methodLabel label = label := by
  simp only [methodLabels, List.mem_append, List.mem_singleton] at known
  rcases known with standard | other
  · simp [methodLabel, standard]
  · subst label
    decide

theorem raw_path_does_not_change_label (matched : Option String) (first second : String) :
    pathLabel matched first = pathLabel matched second :=
  rfl

theorem counter_labels_are_in_support (templates : List String) (statuses : List Nat)
    (token raw : String) (matched : Option String) (status : Nat)
    (routed : ∀ template, matched = some template → template ∈ templates) (emitted : status ∈ statuses) :
    (methodLabel token, pathLabel matched raw, status) ∈ counterSupport templates statuses := by
  have boundedPath : pathLabel matched raw ∈ paths templates := by
    cases h : matched with
    | none => simp [pathLabel, paths]
    | some template => simp [pathLabel, paths, routed template h]
  exact List.mem_flatMap.mpr ⟨_, every_method_has_a_bounded_label token,
    List.mem_flatMap.mpr ⟨_, boundedPath, List.mem_map.mpr ⟨_, emitted, rfl⟩⟩⟩

theorem flat_map_length_of_constant_rows (keys : List α) (rows : α → List β) (size : Nat)
    (constant : ∀ key, (rows key).length = size) :
    (keys.flatMap rows).length = keys.length * size := by
  induction keys with
  | nil => simp
  | cons key rest ih => simp [constant, ih, Nat.succ_mul, Nat.add_comm]

theorem support_cardinality (templates : List String) (statuses : List Nat) :
    (counterSupport templates statuses).length = 11 * (templates.length + 1) * statuses.length ∧
    (durationSupport templates).length = 11 * (templates.length + 1) := by
  have sourceSize : methodLabels.length = 11 := by decide
  have pathSize : (paths templates).length = templates.length + 1 := by simp [paths]
  constructor
  · unfold counterSupport
    rw [flat_map_length_of_constant_rows _ _ ((templates.length + 1) * statuses.length)]
    · simp [sourceSize, Nat.mul_assoc]
    · intro method
      rw [flat_map_length_of_constant_rows _ _ statuses.length]
      · rw [pathSize]
      · intro path
        simp
  · unfold durationSupport
    rw [flat_map_length_of_constant_rows _ _ (templates.length + 1)]
    · rw [sourceSize]
    · intro method
      simp [paths]

inductive Ending where
  | returned | canceled | unwound
  deriving DecidableEq

inductive Event where
  | entered (id : Nat)
  | left (id : Nat) (ending : Ending)
  | unpolledDrop (id : Nat)

def returned : Event → Bool
  | .left _ .returned => true
  | _ => false

structure Metrics where
  active : List Nat := []
  inFlight : Int := 0
  responseCount : Nat := 0
  deriving DecidableEq

def paired (state : Metrics) : Event → Bool
  | .entered id | .unpolledDrop id => !state.active.contains id
  | .left id _ => state.active.contains id

def step (state : Metrics) : Event → Metrics
  | .entered id => { state with active := id :: state.active, inFlight := state.inFlight + 1 }
  | .left id ending =>
    { active := state.active.erase id, inFlight := state.inFlight - 1
      responseCount := state.responseCount + if ending = .returned then 1 else 0 }
  | .unpolledDrop _ => state

def valid (state : Metrics) : Prop :=
  state.active.Nodup ∧ state.inFlight = state.active.length

theorem guard_preserves_exact_active_count (state : Metrics) (event : Event)
    (consistent : valid state) (pairedEvent : paired state event = true) :
    valid (step state event) := by
  cases event with
  | entered id =>
    have unused : id ∉ state.active := by simpa [paired] using pairedEvent
    simp [valid, step, unused, consistent.1, consistent.2]
  | left id ending =>
    have active : id ∈ state.active := by simpa [paired] using pairedEvent
    have length := List.length_erase_of_mem active
    have pos := List.length_pos_of_mem active
    have amount := consistent.2
    refine ⟨List.erase_sublist.nodup consistent.1, ?_⟩
    change state.inFlight - 1 = ((state.active.erase id).length : Int)
    omega
  | unpolledDrop id => exact consistent

def run (start : Metrics) : List Event → Option Metrics
  | [] => some start
  | event :: rest =>
    if paired start event then run (step start event) rest else none

def activeAfter (request : Nat) (initial : Prop) : List Event → Prop
  | [] => initial
  | .entered id :: rest => activeAfter request (request = id ∨ initial) rest
  | .left id _ :: rest => activeAfter request (request ≠ id ∧ initial) rest
  | .unpolledDrop _ :: rest => activeAfter request initial rest

theorem accepted_histories_preserve_guard_and_response_metrics
    (start finish : Metrics) (history : List Event) (consistent : valid start)
    (accepted : run start history = some finish) :
    valid finish ∧ finish.responseCount = start.responseCount + history.countP returned ∧
    ∀ request, request ∈ finish.active ↔ activeAfter request (request ∈ start.active) history := by
  induction history generalizing start with
  | nil =>
    simp [run] at accepted
    subst finish
    simp [consistent, activeAfter]
  | cons event rest ih =>
    by_cases pairedEvent : paired start event
    · have continued := (show run (step start event) rest = some finish from by
          simpa [run, pairedEvent] using accepted)
      obtain ⟨validFinish, counted, live⟩ :=
        ih _ (guard_preserves_exact_active_count start event consistent pairedEvent) continued
      refine ⟨validFinish, ?_, ?_⟩
      · cases event with
        | entered id => simp [step, returned, counted]
        | left id ending => cases ending <;> simp [step, returned, counted, List.countP_cons, Nat.add_right_comm, Nat.add_assoc]
        | unpolledDrop id => simp [step, returned, counted]
      · intro request
        cases event <;> simpa [step, activeAfter, consistent.1.mem_erase_iff] using live request
    · simp [run, pairedEvent] at accepted

def overlap : List Event :=
  [.entered 1, .entered 2, .unpolledDrop 3, .left 1 .returned, .left 2 .canceled]

example : (run {} overlap).map (fun state => (state.inFlight, state.responseCount)) = some (0, 1) :=
  by decide
example : (run {} [.entered 1, .entered 2, .left 1 .unwound]).map Metrics.active = some [2] :=
  by decide
example : methodLabel "get" = "OTHER" := by decide
example : pathLabel none "/caller-controlled/1" = "unmatched" := by decide

namespace Readiness

structure Bits where
  user : Bool
  novel : Bool
  agent : Bool
  narrative : Bool

def ready (bits : Bits) : Bool :=
  bits.user && bits.novel && bits.agent && bits.narrative

theorem ready_iff_all (bits : Bits) :
    ready bits = true ↔
      bits.user = true ∧ bits.novel = true ∧ bits.agent = true ∧ bits.narrative = true := by
  simp [ready, and_assoc]

structure Snapshot where
  published : Nat
  bits : Bits

def select (ttl now : Nat) (old refreshed : Snapshot) : Snapshot :=
  if now - old.published < ttl then old else refreshed

theorem expired_uses_refresh (ttl now : Nat) (old refreshed : Snapshot)
    (expired : ttl ≤ now - old.published) :
    select ttl now old refreshed = refreshed := by
  simp [select, Nat.not_lt.mpr expired]

theorem fresh_keeps_sample (ttl now : Nat) (old refreshed : Snapshot)
    (fresh : now - old.published < ttl) :
    select ttl now old refreshed = old := by
  simp [select, fresh]

theorem earlier_sample_can_be_older (sample published now : Nat)
    (earlier : sample < published) (publishedBeforeNow : published ≤ now) :
    now - published < now - sample := by
  omega

example :
    let cached := Snapshot.mk 2 ⟨true, true, true, true⟩
    let current := Snapshot.mk 3 ⟨false, true, true, true⟩
    ready (select 2 3 cached current).bits = true ∧ ready current.bits = false :=
  by decide

end Readiness

end OpsGateway
