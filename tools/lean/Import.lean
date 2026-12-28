import Init

namespace Import

inductive Job where
  | pending | live | expired | failed | exhausted | completed
  deriving DecidableEq, Repr

inductive Stage where
  | source | chapters | enriched | completed
  deriving DecidableEq, Repr

structure State where
  job : Job
  stage : Stage
  attempt : Nat
  ready : Bool
  deriving DecidableEq, Repr

inductive Action where
  | claim | exhaust | expire
  | renew (token : Nat)
  | replaceChapters (token : Nat)
  | enrich (token : Nat)
  | fail (token : Nat)
  | publish (token : Nat)
  deriving Repr

def initial (fromSource : Bool) : State :=
  ⟨.pending, if fromSource then .source else .chapters, 0, false⟩

def claimable (job : Job) : Prop :=
  job = .pending ∨ job = .failed ∨ job = .expired

instance (job : Job) : Decidable (claimable job) :=
  inferInstanceAs (Decidable (_ ∨ _ ∨ _))

def owns (s : State) (token : Nat) : Prop :=
  token = s.attempt ∧ (s.job = .live ∨ s.job = .expired)

instance (s : State) (token : Nat) : Decidable (owns s token) :=
  inferInstanceAs (Decidable (_ ∧ (_ ∨ _)))

def step (cap : Nat) (s : State) : Action → State
  | .claim =>
      if claimable s.job ∧ s.attempt < cap then
        { s with job := .live, attempt := s.attempt + 1 }
      else s
  | .exhaust =>
      if claimable s.job ∧ cap ≤ s.attempt then { s with job := .exhausted } else s
  | .expire =>
      if s.job = .live then { s with job := .expired } else s
  | .renew token =>
      if owns s token then { s with job := .live } else s
  | .replaceChapters token =>
      if owns s token ∧ s.stage = .source then { s with stage := .chapters } else s
  | .enrich token =>
      if owns s token ∧ (s.stage = .chapters ∨ s.stage = .enriched) then
        { s with job := .live, stage := .enriched }
      else s
  | .fail token =>
      if owns s token then { s with job := .failed } else s
  | .publish token =>
      if owns s token ∧ s.stage = .enriched then
        { s with job := .completed, stage := .completed, ready := true }
      else s

def run (cap : Nat) (s : State) (actions : List Action) : State :=
  actions.foldl (step cap) s

def consistent (cap : Nat) (s : State) : Prop :=
  s.attempt ≤ cap ∧ (s.stage = .completed ↔ s.job = .completed) ∧
    (s.ready = true ↔ s.job = .completed)

theorem step_consistent (h : consistent cap s) :
    consistent cap (step cap s action) := by
  cases action <;> simp only [step] <;> split <;>
    simp_all [consistent, claimable, owns]
  case claim.isTrue =>
    rename_i guard
    refine ⟨by have := guard.2; omega, ?_⟩
    rcases guard.1 with e | e | e <;> simp [e]
  case exhaust.isTrue =>
    rename_i guard
    rcases guard.1 with e | e | e <;> simp [e]
  case renew.isTrue | fail.isTrue =>
    rename_i guard
    rcases guard.2 with e | e <;> simp [e]
  case enrich.isTrue =>
    rename_i guard
    rcases guard.1.2 with e | e <;> simp [e]

theorem trace_consistent (cap : Nat) (fromSource : Bool) (actions : List Action) :
    consistent cap (run cap (initial fromSource) actions) := by
  have preserve (s : State) (h : consistent cap s) :
      consistent cap (run cap s actions) := by
    induction actions generalizing s with
    | nil => exact h
    | cons action rest ih => exact ih _ (step_consistent (action := action) h)
  apply preserve
  cases fromSource <;> simp [initial, consistent]

theorem live_final_survives_claim (live : s.job = .live) :
    run cap s [.claim, .exhaust] = s := by
  simp [run, step, claimable, live]

theorem stale_attempt_cannot_write (stale : token ≠ s.attempt) :
    step cap s (.renew token) = s ∧
    step cap s (.replaceChapters token) = s ∧
    step cap s (.enrich token) = s ∧
    step cap s (.fail token) = s ∧
    step cap s (.publish token) = s := by
  simp [step, owns, stale]

theorem replace_chapters_stutters (chapters : s.stage = .chapters) :
    step cap s (.replaceChapters token) = s := by
  simp [step, chapters]

theorem completed_step_fixed (done : s.job = .completed) : step cap s action = s := by
  cases action <;> simp [step, claimable, owns, done]

theorem publication_terminal (done : s.job = .completed) :
    run cap s actions = s := by
  induction actions with
  | nil => rfl
  | cons action rest ih =>
    simpa [run, completed_step_fixed (cap := cap) (action := action) done] using ih

theorem exhausted_step_fixed (done : s.job = .exhausted) : step cap s action = s := by
  cases action <;> simp [step, claimable, owns, done]

theorem exhaustion_terminal (done : s.job = .exhausted) :
    run cap s actions = s := by
  induction actions with
  | nil => rfl
  | cons action rest ih =>
    simpa [run, exhausted_step_fixed (cap := cap) (action := action) done] using ih

theorem final_expiry_order (expired : s.job = .expired) (atCap : s.attempt = cap) :
    run cap s [.renew s.attempt, .claim, .exhaust] = { s with job := .live } ∧
    run cap s [.claim, .exhaust, .renew s.attempt] = { s with job := .exhausted } := by
  simp [run, step, claimable, owns, expired, atCap]

example : run 3 ⟨.expired, .chapters, 3, false⟩ [.renew 3, .claim, .exhaust] =
    ⟨.live, .chapters, 3, false⟩ := by decide

theorem renewed_before_takeover (expired : s.job = .expired) :
    (step cap s (.renew s.attempt)).job = .live := by
  simp [step, owns, expired]

example : run 3 (initial true)
    [.claim, .expire, .claim, .fail 2, .claim, .exhaust, .replaceChapters 3, .enrich 3, .publish 3]
    = ⟨.completed, .completed, 3, true⟩ := by decide

example : (run 3 (initial false) [.claim, .fail 1, .claim, .fail 2, .claim, .expire, .exhaust]).job
    = .exhausted := by decide

example : (run 3 (initial false) [.claim, .fail 1, .claim, .fail 2, .claim, .fail 3, .exhaust]).job
    = .exhausted := by decide

example : run 3 (initial false) [.claim, .enrich 1, .expire, .enrich 1, .claim] =
    ⟨.live, .enriched, 1, false⟩ := by decide

end Import
