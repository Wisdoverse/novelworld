import Init

namespace Summary

inductive Phase where
  | pending | claimed | dispatched | saved | failed | unknown
  deriving DecidableEq, Repr

inductive Dispatch where
  | none | awaiting | permitted | lost | called
  deriving DecidableEq, Repr

inductive SaveAck where
  | none | awaiting | received | lost
  deriving DecidableEq, Repr

structure Enrollment where
  input : Nat
  midId : Nat
  deriving DecidableEq, Repr

structure Fact where
  enrollment : Enrollment
  payload : Nat
  deriving DecidableEq, Repr

structure State where
  enrollment : Enrollment
  phase : Phase := .pending
  attempt : Nat := 0
  fresh : Bool := false
  dispatch : Dispatch := .none
  marks : Nat := 0
  calls : Nat := 0
  writes : List Fact := []
  saveAck : SaveAck := .none
  deriving DecidableEq, Repr

def initial (enrollment : Enrollment) : State := { enrollment }

inductive Action where
  | claim (observed : Nat)
  | expire | sweep
  | defer (token : Nat)
  | markDispatch (token : Nat)
  | observeDispatch (token : Nat) (received : Bool)
  | call (token : Nat)
  | failBeforeDispatch (token : Nat)
  | failAfterDispatch (token : Nat) (uncertain : Bool)
  | save (token : Nat) (fact : Fact)
  | observeSave (received : Bool)
  deriving Repr

def owns (s : State) (phase : Phase) (token : Nat) : Prop :=
  s.phase = phase ∧ s.attempt = token ∧ s.fresh = true

instance (s : State) (phase : Phase) (token : Nat) : Decidable (owns s phase token) :=
  inferInstanceAs (Decidable (_ ∧ _ ∧ _))

def step (s : State) : Action → State
  | .claim observed =>
      if s.phase = .pending ∧ s.attempt = observed then
        { s with phase := .claimed, attempt := observed + 1, fresh := true }
      else s
  | .expire =>
      if s.phase = .claimed ∨ s.phase = .dispatched then { s with fresh := false } else s
  | .sweep =>
      if s.fresh = false ∧ s.phase = .claimed then { s with phase := .pending }
      else if s.fresh = false ∧ s.phase = .dispatched then { s with phase := .unknown }
      else s
  | .defer token =>
      if owns s .claimed token then { s with phase := .pending, fresh := false } else s
  | .markDispatch token =>
      if owns s .claimed token then
        { s with phase := .dispatched, dispatch := .awaiting, marks := s.marks + 1 }
      else s
  | .observeDispatch token received =>
      if s.dispatch = .awaiting ∧ s.attempt = token then
        { s with dispatch := if received then .permitted else .lost }
      else s
  | .call token =>
      if s.dispatch = .permitted ∧ s.attempt = token then
        { s with dispatch := .called, calls := s.calls + 1 }
      else s
  | .failBeforeDispatch token =>
      if owns s .claimed token then { s with phase := .failed, fresh := false } else s
  | .failAfterDispatch token uncertain =>
      if owns s .dispatched token ∧ s.dispatch = .called then
        { s with phase := if uncertain then .unknown else .failed, fresh := false }
      else s
  | .save token fact =>
      if owns s .dispatched token ∧ s.dispatch = .called ∧ fact.enrollment = s.enrollment then
        { s with phase := .saved, fresh := false, writes := fact :: s.writes, saveAck := .awaiting }
      else s
  | .observeSave received =>
      if s.saveAck = .awaiting then { s with saveAck := if received then .received else .lost }
      else s

def run (s : State) (actions : List Action) : State :=
  actions.foldl step s

def consistent (s : State) : Prop :=
  s.marks ≤ 1 ∧ s.calls ≤ s.marks ∧
  (s.phase = .pending ∨ s.phase = .claimed → s.marks = 0) ∧
  (s.dispatch = .awaiting ∨ s.dispatch = .permitted → s.calls = 0 ∧ s.marks = 1) ∧
  s.writes.length ≤ 1 ∧ (s.phase = .saved ↔ s.writes.length = 1) ∧
  (∀ fact ∈ s.writes, fact.enrollment = s.enrollment)

theorem step_consistent (h : consistent s) : consistent (step s action) := by
  have noWrites (notSaved : s.phase ≠ .saved) : s.writes = [] := by
    rcases h with ⟨_, _, _, _, count, present, _⟩
    cases empty : s.writes with
    | nil => rfl
    | cons first rest =>
        have atMost : rest.length + 1 ≤ 1 := by simpa [empty] using count
        have one : s.writes.length = 1 := by rw [empty, List.length_cons]; omega
        exact (notSaved (present.mpr one)).elim
  cases action <;> simp only [step] <;> repeat' first | split
  all_goals simp_all [consistent, owns] <;> try omega
  case claim.isTrue | sweep.isTrue =>
    have zero := h.2.2.1
    have budget := h.2.1
    have permitted := h.2.2.2
    refine ⟨by omega, ?_, ?_⟩
    · intro awaiting
      have := (permitted (.inl awaiting)).2
      omega
    · intro acknowledged
      have := (permitted (.inr acknowledged)).2
      omega

theorem trace_consistent (enrollment : Enrollment) (actions : List Action) :
    consistent (run (initial enrollment) actions) := by
  have preserve (s : State) (h : consistent s) : consistent (run s actions) := by
    induction actions generalizing s with
    | nil => exact h
    | cons action rest ih => exact ih _ (step_consistent (action := action) h)
  exact preserve _ (by simp [consistent, initial])

theorem at_most_one_logical_call (enrollment : Enrollment) (actions : List Action) :
    (run (initial enrollment) actions).calls ≤ 1 :=
  Nat.le_trans (trace_consistent enrollment actions).2.1 (trace_consistent enrollment actions).1

inductive UnsentRelease where
  | expired | deferred

def unsentActions (attempt : Nat) : List UnsentRelease → List Action
  | [] => []
  | .expired :: rest =>
      [.claim attempt, .expire, .sweep] ++ unsentActions (attempt + 1) rest
  | .deferred :: rest =>
      [.claim attempt, .defer (attempt + 1)] ++ unsentActions (attempt + 1) rest

theorem unsent_releases_preserve_enrollment
    (enrolled : Enrollment) (attempt : Nat) (releases : List UnsentRelease) :
    run { initial enrolled with attempt } (unsentActions attempt releases) =
      { initial enrolled with attempt := attempt + releases.length } := by
  induction releases generalizing attempt with
  | nil => simp [run, unsentActions]
  | cons release releases ih =>
    have count : attempt + 1 + releases.length = attempt + (releases.length + 1) := by omega
    cases release <;> simp [unsentActions, run, step, owns, initial] <;>
      simpa [run, initial, count] using ih (attempt + 1)

theorem after_unsent_releases_at_most_one
    (enrolled : Enrollment) (releases : List UnsentRelease) (later : List Action) :
    (run { initial enrolled with attempt := releases.length } later).calls ≤ 1 := by
  have bound := at_most_one_logical_call enrolled (unsentActions 0 releases ++ later)
  have append : run (initial enrolled) (unsentActions 0 releases ++ later) =
      run (run { initial enrolled with attempt := 0 } (unsentActions 0 releases)) later := by
    simp [run, initial, List.foldl_append]
  rwa [append, unsent_releases_preserve_enrollment, Nat.zero_add] at bound

example : (run (initial ⟨10, 4⟩)
    (unsentActions 0 [.expired, .deferred] ++ [.claim 1])).phase = .pending := by decide

theorem unknown_step_stays_terminal (unknown : s.phase = .unknown) :
    (step s action).phase = .unknown := by
  cases action <;> simp [step, owns, unknown] <;> split <;> simp [unknown]

theorem unknown_never_reopens (unknown : s.phase = .unknown) :
    (run s actions).phase = .unknown := by
  induction actions generalizing s with
  | nil => exact unknown
  | cons action rest ih => exact ih (unknown_step_stays_terminal (action := action) unknown)

theorem saved_step_preserves_fact (saved : s.phase = .saved) :
    (step s action).phase = .saved ∧ (step s action).writes = s.writes := by
  cases action <;> simp [step, owns, saved] <;> split <;> simp [saved]

theorem saved_survives_retry (saved : s.phase = .saved) :
    (run s actions).phase = .saved ∧ (run s actions).writes = s.writes := by
  induction actions generalizing s with
  | nil => exact ⟨saved, rfl⟩
  | cons action rest ih =>
      have next := saved_step_preserves_fact (action := action) saved
      have later := ih next.1
      exact ⟨later.1, later.2.trans next.2⟩

def enrollment : Enrollment := ⟨10, 4⟩
def fact : Fact := ⟨enrollment, 14⟩

def afterLostSave : State := run (initial enrollment)
  [.claim 0, .expire, .sweep, .claim 1, .markDispatch 1, .markDispatch 2,
   .observeDispatch 2 true, .call 2, .save 2 fact, .observeSave false,
   .claim 2, .save 2 ⟨enrollment, 15⟩]

example : (afterLostSave.phase, afterLostSave.saveAck, afterLostSave.writes)
    = (.saved, .lost, [fact]) := by decide

def lostDispatchAck : State := run (initial enrollment)
  [.claim 0, .markDispatch 1, .observeDispatch 1 false, .expire, .sweep, .claim 1, .call 1]

example : (lostDispatchAck.phase, lostDispatchAck.calls) = (.unknown, 0) := by decide

def lateCall : State := run (initial enrollment)
  [.claim 0, .markDispatch 1, .observeDispatch 1 true, .expire, .sweep, .call 1, .save 1 fact]

example : (lateCall.phase, lateCall.calls, lateCall.writes) = (.unknown, 1, []) := by decide

end Summary
