import Init

namespace BudgetDispatch

structure Config where
  binding : Nat
  maxOrdinal : Nat
  quote : Nat × Nat × Nat
  model : Nat
  inputLimit : Nat
  outputLimit : Nat
  deadline : Nat
  physicalLimit : Option Nat := none

structure State where
  now : Nat := 0
  sent : Nat := 0
  retries : Nat := 0
  jsonMode : Bool := true
  deriving DecidableEq

structure Grant where
  binding : Nat
  attempt : Nat
  ordinal : Nat
  reservation : Nat × Nat × Nat
  deriving DecidableEq

structure Usage where
  model : Nat
  input : Nat
  output : Nat
  cachedInput : Option Nat
  deriving DecidableEq

structure Settlement where
  binding : Nat
  attempt : Nat
  usage : Usage
  deriving DecidableEq

inductive Reply where
  | success (usage : Option Usage) (ack : Option Settlement)
  | emptyJson (complete : Bool) (usage : Option Usage) (ack : Option Settlement) (settlementDelay : Nat)
  | retryableOrHttp (status : Nat) (retryAfter : Option Nat) (wakeDelay : Nat)
  | terminal

structure Observation where
  grant : Option Grant
  grantDelay : Nat
  responseDelay : Nat
  reply : Reply
  postDelay : Nat

def allowed (cfg : Config) (s : State) : Prop :=
  s.sent < cfg.physicalLimit.getD (s.sent + 1)

instance (cfg : Config) (s : State) : Decidable (allowed cfg s) :=
  inferInstanceAs (Decidable (_ < _))

def validGrant (cfg : Config) (s : State) (obs : Observation) : Prop :=
  s.now + obs.postDelay + obs.grantDelay < cfg.deadline ∧
  match obs.grant with
  | none => False
  | some ack =>
    ack.binding = cfg.binding ∧ ack.attempt = s.sent + 1 ∧
    0 < ack.ordinal ∧ ack.ordinal ≤ cfg.maxOrdinal ∧ ack.reservation = cfg.quote

instance (cfg : Config) (s : State) (obs : Observation) : Decidable (validGrant cfg s obs) := by
  unfold validGrant
  cases obs.grant <;> infer_instance

def validSettlement (cfg : Config) (s : State) (usage : Option Usage)
    (ack : Option Settlement) : Bool :=
  match usage, ack with
  | some usage, some ack =>
    decide (s.now < cfg.deadline ∧ usage.model = cfg.model ∧
      usage.input ≤ cfg.inputLimit ∧ usage.output ≤ cfg.outputLimit ∧
      usage.cachedInput.getD 0 ≤ usage.input ∧
      ack = ⟨cfg.binding, s.sent, usage⟩)
  | _, _ => false

def retryDelay (attempt : Nat) (retryAfter : Option Nat) : Nat :=
  match retryAfter with
  | some delay => min delay 120
  | none => 2 ^ attempt

def mayRetry (status retries : Nat) : Prop := retries < 3 ∧ (status = 429 ∨ status ≥ 500)

instance (status retries : Nat) : Decidable (mayRetry status retries) :=
  inferInstanceAs (Decidable (_ ∧ (_ ∨ _)))

structure Decision where
  settled : Bool := false
  next : Option State := none

def afterDispatch (cfg : Config) (s : State) (reply : Reply) : Decision :=
  match reply with
  | .success usage ack => ⟨validSettlement cfg s usage ack, none⟩
  | .emptyJson complete usage ack delay =>
    if s.jsonMode && complete && validSettlement cfg s usage ack then
      ⟨true, some { s with jsonMode := false, now := s.now + delay }⟩
    else {}
  | .retryableOrHttp status retryAfter wakeDelay =>
    if mayRetry status s.retries then
      let now := s.now + retryDelay s.retries retryAfter + wakeDelay
      ⟨false, some { s with retries := s.retries + 1, now := now }⟩
    else {}
  | .terminal => {}

def spent (s : State) (obs : Observation) : State :=
  { s with sent := s.sent + 1, now := s.now + obs.postDelay + obs.grantDelay + obs.responseDelay }

structure Dispatch where
  before : State
  observed : Observation
  settled : Bool

def run (cfg : Config) (s : State) : List Observation → List Dispatch
  | [] => []
  | obs :: rest =>
    if allowed cfg s ∧ validGrant cfg s obs then
      let action := afterDispatch cfg (spent s obs) obs.reply
      let tail := match action.next with
        | none => []
        | some next => run cfg next rest
      ⟨s, obs, action.settled⟩ :: tail
    else []

theorem every_dispatch_has_grant (cfg : Config) (s : State) (observations : List Observation)
    (entry : Dispatch) (sent : entry ∈ run cfg s observations) :
    allowed cfg entry.before ∧ validGrant cfg entry.before entry.observed := by
  induction observations generalizing s with
  | nil => simp [run] at sent
  | cons obs rest ih =>
    by_cases h : allowed cfg s ∧ validGrant cfg s obs
    · simp [run, h] at sent
      rcases sent with equal | later
      · simpa [equal] using h
      · cases n : (afterDispatch cfg (spent s obs) obs.reply).next with
        | none => simp [n] at later
        | some next => exact ih next (by simpa [n] using later)
    · simp [run, h] at sent

def available (s : State) : Nat := 4 - s.retries + if s.jsonMode then 1 else 0

theorem continuation_spends_allowance (cfg : Config) (s : State) (obs : Observation)
    (next : State) (initially : s.retries ≤ 3)
    (cont : (afterDispatch cfg (spent s obs) obs.reply).next = some next) :
    next.sent = s.sent + 1 ∧ available next + 1 = available s ∧
    next.retries ≤ 3 ∧ (next.jsonMode = true → s.jsonMode = true) := by
  cases h : obs.reply with
  | success => simp [afterDispatch, h] at cont
  | terminal => simp [afterDispatch, h] at cont
  | emptyJson complete usage ack delay =>
    have mode : (spent s obs).jsonMode = s.jsonMode := rfl
    by_cases valid : s.jsonMode && complete && validSettlement cfg (spent s obs) usage ack
    · simp [afterDispatch, h, mode, valid] at cont
      subst next
      have json : s.jsonMode = true := (Bool.and_eq_true_iff.mp (Bool.and_eq_true_iff.mp valid).1).1
      simp [spent, available, json]
      omega
    · simp [afterDispatch, h, mode, valid] at cont
  | retryableOrHttp status header wake =>
    have counts : (spent s obs).retries = s.retries := rfl
    by_cases retry : mayRetry status s.retries
    · simp [afterDispatch, h, counts, retry] at cont
      subst next
      unfold mayRetry at retry
      cases hmode : s.jsonMode <;> simp [spent, available, hmode] <;> omega
    · simp [afterDispatch, h, counts, retry] at cont

theorem dispatch_limits (cfg : Config) (s : State) (observations : List Observation)
    (validStart : s.retries ≤ 3)
    (hardLimit : ∀ cap, cfg.physicalLimit = some cap → s.sent ≤ cap) :
    (run cfg s observations).length ≤ available s ∧
    ∀ cap, cfg.physicalLimit = some cap → s.sent + (run cfg s observations).length ≤ cap := by
  induction observations generalizing s with
  | nil => simpa [run] using hardLimit
  | cons obs rest ih =>
    by_cases admitted : allowed cfg s ∧ validGrant cfg s obs
    · simp [run, admitted]
      cases n : (afterDispatch cfg (spent s obs) obs.reply).next with
      | none =>
        simp only [List.length_nil]
        have remaining : 0 < available s := by unfold available; omega
        exact ⟨by simp; omega, by
          intro cap h
          have a := admitted.1
          simp [allowed, h] at a
          simp
          omega⟩
      | some next =>
        change (run cfg next rest).length + 1 ≤ available s ∧
          ∀ cap, cfg.physicalLimit = some cap → s.sent + ((run cfg next rest).length + 1) ≤ cap
        obtain ⟨used, less, nextRetries, _⟩ :=
          continuation_spends_allowance cfg s obs next validStart n
        have capBound cap (configured : cfg.physicalLimit = some cap) : next.sent ≤ cap := by
          have allowedNow := admitted.1
          simp [allowed, configured] at allowedNow
          omega
        obtain ⟨soft, hard⟩ := ih next nextRetries capBound
        exact ⟨by omega, by intro cap h; have bound := hard cap h; omega⟩
    · simpa [run, admitted] using (show 0 ≤ available s ∧
        ∀ cap, cfg.physicalLimit = some cap → s.sent ≤ cap from
          ⟨Nat.zero_le _, hardLimit⟩)

-- Each entry records whether an admitted reservation obtained a usable grant.
def reservations (cfg : Config) (s : State) : List Observation → List Bool
  | [] => []
  | obs :: rest =>
    if allowed cfg s ∧ s.now + obs.postDelay < cfg.deadline then
      if validGrant cfg s obs then
        true :: match (afterDispatch cfg (spent s obs) obs.reply).next with
          | none => []
          | some next => reservations cfg next rest
      else [false]
    else []

theorem reservation_limits (cfg : Config) (s : State) (observations : List Observation)
    (validStart : s.retries ≤ 3)
    (hardLimit : ∀ cap, cfg.physicalLimit = some cap → s.sent ≤ cap) :
    (reservations cfg s observations).length ≤ available s ∧
    ∀ cap, cfg.physicalLimit = some cap → s.sent + (reservations cfg s observations).length ≤ cap := by
  induction observations generalizing s with
  | nil => simpa [reservations] using hardLimit
  | cons obs rest ih =>
    by_cases admitted : allowed cfg s ∧ s.now + obs.postDelay < cfg.deadline
    · have hardStep cap (h : cfg.physicalLimit = some cap) : s.sent + 1 ≤ cap := by
        have a := admitted.1
        simp [allowed, h] at a
        omega
      have softStep : 1 ≤ available s := by unfold available; omega
      by_cases granted : validGrant cfg s obs
      · cases n : (afterDispatch cfg (spent s obs) obs.reply).next with
        | none => simpa [reservations, admitted, granted, n] using And.intro softStep hardStep
        | some next =>
          obtain ⟨used, less, nextRetries, _⟩ :=
            continuation_spends_allowance cfg s obs next validStart n
          obtain ⟨soft, hard⟩ := ih next nextRetries (by simpa [used] using hardStep)
          simp [reservations, admitted, granted, n]
          exact ⟨by omega, by intro cap h; have bound := hard cap h; omega⟩
      · simpa [reservations, admitted, granted] using And.intro softStep hardStep
    · simpa [reservations, admitted] using (show 0 ≤ available s ∧
        ∀ cap, cfg.physicalLimit = some cap → s.sent ≤ cap from
          ⟨Nat.zero_le _, hardLimit⟩)

theorem reservations_match_dispatches (cfg : Config) (s : State)
    (observations : List Observation) :
    ∃ tail : List Bool, (tail = [] ∨ tail = [false]) ∧
      reservations cfg s observations = List.replicate (run cfg s observations).length true ++ tail := by
  induction observations generalizing s with
  | nil => exact ⟨[], Or.inl rfl, rfl⟩
  | cons obs rest ih =>
    by_cases admitted : allowed cfg s ∧ s.now + obs.postDelay < cfg.deadline
    · by_cases grant : validGrant cfg s obs
      · cases n : (afterDispatch cfg (spent s obs) obs.reply).next with
        | none =>
          exact ⟨[], Or.inl rfl, by simp [reservations, run, admitted.1, admitted.2, grant, n]⟩
        | some next =>
          obtain ⟨tail, terminal, trace⟩ := ih next
          exact ⟨tail, terminal, by simp [reservations, run, admitted.1, admitted.2, grant, n,
            trace, List.replicate_succ]⟩
      · exact ⟨[false], Or.inr rfl, by simp [reservations, run, admitted, grant]⟩
    · have blocked : ¬ (allowed cfg s ∧ validGrant cfg s obs) := by
        intro ⟨allowedNow, grant⟩
        have timely := grant.1
        exact admitted ⟨allowedNow, by omega⟩
      exact ⟨[], Or.inl rfl, by simp [reservations, run, admitted, blocked]⟩

theorem plain_continuation_stays_plain (cfg : Config) (s : State) (observations : List Observation)
    (entry : Dispatch) (started : s.jsonMode = false) (valid : s.retries ≤ 3)
    (sent : entry ∈ run cfg s observations) : entry.before.jsonMode = false := by
  induction observations generalizing s with
  | nil => simp [run] at sent
  | cons obs rest ih =>
    by_cases h : allowed cfg s ∧ validGrant cfg s obs
    · simp [run, h] at sent
      rcases sent with equal | later
      · simpa [equal] using started
      · cases n : (afterDispatch cfg (spent s obs) obs.reply).next with
        | none => simp [n] at later
        | some next =>
          obtain ⟨_, _, retries, json⟩ := continuation_spends_allowance cfg s obs next valid n
          have plain : next.jsonMode = false := by cases hmode : next.jsonMode <;> simp_all
          exact ih next plain retries (by simpa [n] using later)
    · simp [run, h] at sent

theorem fallback_requires_settlement (cfg : Config) (s next : State) (reply : Reply)
    (continues : (afterDispatch cfg s reply).next = some next)
    (json : s.jsonMode = true) (plain : next.jsonMode = false) :
    ∃ usage ack delay, reply = .emptyJson true usage ack delay ∧
      validSettlement cfg s usage ack = true ∧
      (afterDispatch cfg s reply).settled = true ∧ next.retries = s.retries := by
  cases reply with
  | success => simp [afterDispatch] at continues
  | terminal => simp [afterDispatch] at continues
  | emptyJson complete usage ack delay =>
    by_cases valid : complete && validSettlement cfg s usage ack
    · simp [afterDispatch, json, valid] at continues
      subst next
      obtain ⟨done, acknowledged⟩ := Bool.and_eq_true_iff.mp valid
      subst complete
      exact ⟨usage, ack, delay, rfl, acknowledged, by simp [afterDispatch, json, acknowledged], rfl⟩
    · simp [afterDispatch, json, valid] at continues
  | retryableOrHttp status header wake =>
    by_cases retry : mayRetry status s.retries <;>
      simp [afterDispatch, retry] at continues
    subst next
    simp [json] at plain

theorem redirect_has_no_continuation (cfg : Config) (s : State)
    (status : Nat) (header : Option Nat) (wake : Nat)
    (redirect : 300 ≤ status ∧ status < 400) :
    (afterDispatch cfg s (.retryableOrHttp status header wake)).next = none := by
  have terminal : ¬ mayRetry status s.retries := by
    unfold mayRetry
    omega
  simp [afterDispatch, terminal]

theorem retry_continuation_within_limit (cfg : Config) (s : State)
    (status : Nat) (header : Option Nat) (wake : Nat) (next : State)
    (continued : (afterDispatch cfg s (.retryableOrHttp status header wake)).next = some next) :
    next.retries ≤ 3 := by
  by_cases admitted : mayRetry status s.retries
  · simp [afterDispatch, admitted] at continued
    subst next
    exact admitted.1
  · simp [afterDispatch, admitted] at continued

theorem admitted_retry_delay_capped (status attempt : Nat) (header : Option Nat)
    (admitted : mayRetry status attempt) : retryDelay attempt header ≤ 120 := by
  cases header with
  | some seconds => exact Nat.min_le_right seconds 120
  | none =>
    have below := admitted.1
    have choices : attempt = 0 ∨ attempt = 1 ∨ attempt = 2 := by omega
    rcases choices with h | h | h <;> subst attempt <;> decide

example : mayRetry 600 0 := by decide

theorem retry_delay_blocks_new_grant (cfg : Config) (s : State) (obs : Observation)
    (status : Nat) (header : Option Nat) (wake : Nat) (next : State)
    (continued : (afterDispatch cfg s (.retryableOrHttp status header wake)).next = some next)
    (tooLate : cfg.deadline ≤ s.now + retryDelay s.retries header) :
    ¬ validGrant cfg next obs := by
  by_cases retry : mayRetry status s.retries
  · simp [afterDispatch, retry] at continued
    subst next
    intro granted
    have timely := granted.1
    simp only at timely
    omega
  · simp [afterDispatch, retry] at continued

def config : Config := ⟨8, 20, (1, 200, 30), 7, 100, 100, 40, none⟩
def request (id : Nat) (reply : Reply) : Observation :=
  ⟨some ⟨8, id, id, (1, 200, 30)⟩, 0, 0, reply, 0⟩
def success (id : Nat) : Reply :=
  .success (some ⟨7, 10, 4, none⟩) (some ⟨8, id, ⟨7, 10, 4, none⟩⟩)
def empty (id : Nat) : Reply :=
  .emptyJson true (some ⟨7, 10, 1, none⟩) (some ⟨8, id, ⟨7, 10, 1, none⟩⟩) 0
def retry : Reply := .retryableOrHttp 503 none 0
def schedule : List Observation :=
  [request 1 retry, request 2 retry, request 3 retry, request 4 (empty 4),
   request 5 retry, request 6 (success 6)]

example : (run config {} schedule).length = 5 := by decide
example : (run {config with physicalLimit := some 4} {} schedule).length = 4 := by decide
example : ((run config {} schedule).map fun entry => (entry.before.jsonMode, entry.settled)) =
    [(true, false), (true, false), (true, false), (true, true), (false, false)] := by decide
example : (run config {} [request 1 (.emptyJson true none none 0), request 2 (success 2)]).length =
    1 := by decide
example : (run config {} [request 1 (.retryableOrHttp 429 (some 40) 0), request 2 (success 2)]).length =
    1 := by decide
example : (run config {} [request 2 (success 2)]).length = 0 := by decide

example : (run config {} [request 1 (.emptyJson false (some ⟨7, 10, 1, none⟩)
    (some ⟨8, 1, ⟨7, 10, 1, none⟩⟩) 0), request 2 (success 2)]).length = 1 := by decide

def failedThird (third : Observation) : List Observation :=
  [request 1 (.retryableOrHttp 429 none 0), request 2 (empty 2), third, request 4 (success 4)]

example : reservations {config with physicalLimit := some 2} {}
    (failedThird {request 3 .terminal with grant := none}) = [true, true] := by decide
example : reservations {config with physicalLimit := some 3} {}
    (failedThird {request 3 .terminal with grant := none}) = [true, true, false] := by decide
example : reservations {config with physicalLimit := some 3} {}
    (failedThird (request 4 .terminal)) = [true, true, false] := by decide
example : ((run {config with physicalLimit := some 3} {}
    (failedThird {request 3 .terminal with grant := none})).map fun entry =>
      (entry.before.jsonMode, entry.settled)) = [(true, false), (true, true)] := by decide
example : (run {config with physicalLimit := some 3} {}
    (failedThird (request 4 .terminal))).length = 2 := by decide

example : reservations config {} [request 1 (.retryableOrHttp 429 (some 40) 0),
    request 2 (success 2)] = [true] := by decide
example : reservations config {} [{request 1 (success 1) with postDelay := 40}] = [] := by decide
example : reservations config {} [{request 1 (success 1) with grantDelay := 40}] = [false] := by decide

end BudgetDispatch
