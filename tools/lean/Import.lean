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

-- One fixed prepublication workload. A key denotes a matching, accepted checkpoint.
structure Recovery where
  lease : State
  committed : List Nat
  dispatched : List Nat

inductive RecoveryAction where
  | expire | claim | lose
  | request (key : Nat)
  | commit (token key : Nat)

def recover (cap : Nat) (r : Recovery) : RecoveryAction → Recovery
  | .expire => { r with lease := step cap r.lease .expire }
  | .claim => { r with lease := step cap r.lease .claim }
  | .lose => r
  | .request key =>
      if key ∈ r.committed then r else { r with dispatched := key :: r.dispatched }
  | .commit token key =>
      if owns r.lease token ∧ r.lease.stage = .enriched then
        { r with committed := key :: r.committed }
      else r

theorem expired_checkpoint_owner_can_commit (expired : r.lease.job = .expired)
    (enriched : r.lease.stage = .enriched) :
    (recover cap r (.commit r.lease.attempt key)).committed = key :: r.committed := by
  simp [recover, owns, expired, enriched]

theorem checkpoint_requires_enriched (stage : r.lease.stage ≠ .enriched) :
    recover cap r (.commit token key) = r := by
  simp [recover, stage]

theorem takeover_fences_checkpoint (expired : r.lease.job = .expired)
    (room : r.lease.attempt < cap) :
    recover cap (recover cap r .claim) (.commit r.lease.attempt key) = recover cap r .claim := by
  simp [recover, step, claimable, owns, expired, room]

theorem recovery_preserves_reuse (cap : Nat) (r : Recovery) (key : Nat)
    (committed : key ∈ r.committed) (actions : List RecoveryAction) :
    let resumed := actions.foldl (recover cap) r
    key ∈ resumed.committed ∧ resumed.dispatched.count key = r.dispatched.count key := by
  induction actions generalizing r with
  | nil => exact ⟨committed, rfl⟩
  | cons action rest ih =>
    have preserve : key ∈ (recover cap r action).committed ∧
        (recover cap r action).dispatched.count key = r.dispatched.count key := by
      cases action with
      | expire | claim | lose => exact ⟨committed, rfl⟩
      | request requested =>
        by_cases same : requested = key
        · subst requested
          simp [recover, committed]
        · by_cases cached : requested ∈ r.committed <;>
            simp [recover, cached, committed, same]
      | commit token saved =>
        by_cases guard : owns r.lease token ∧ r.lease.stage = .enriched <;>
          simp [recover, guard, committed]
    exact ⟨(ih _ preserve.1).1, (ih _ preserve.1).2.trans preserve.2⟩

theorem checkpoint_commit_suppresses_recovery (owned : owns r.lease token)
    (enriched : r.lease.stage = .enriched) (actions : List RecoveryAction) :
    let resumed := actions.foldl (recover cap) (recover cap r (.commit token key))
    resumed.dispatched.count key = r.dispatched.count key := by
  have stored : key ∈ (recover cap r (.commit token key)).committed := by
    simp [recover, owned, enriched]
  simpa [recover, owned, enriched] using
    (recovery_preserves_reuse cap (recover cap r (.commit token key)) key stored actions).2

-- A dispatch and worker loss before the durable checkpoint commit permit a repeat.
example :
    (([.request 7, .lose, .expire, .claim, .request 7] : List RecoveryAction).foldl
      (recover 3) ⟨⟨.live, .enriched, 1, false⟩, [], []⟩).dispatched = [7, 7] := by decide

end Import
