import Init

namespace WorldEvolutionCheck

def modifier (score : Int) : Int := (score - 10) / 2

theorem modifier_is_floor (score : Int) :
    2 * modifier score ≤ score - 10 ∧ score - 10 < 2 * (modifier score + 1) := by
  unfold modifier
  omega

inductive Decision where
  | template | pending | templateFallback | easy | standard | hard | impossible | automaticSuccess
  deriving DecidableEq

structure Check where
  binding : Nat
  score : Int
  roll : Int
  templateDC : Int
  decision : Decision
  deriving DecidableEq

def Check.total (check : Check) : Int := check.roll + modifier check.score

def Check.dc (check : Check) : Int :=
  match check.decision with
  | .easy => max 5 (check.templateDC - 5)
  | .hard => min 30 (check.templateDC + 5)
  | _ => check.templateDC

def Check.succeeded (check : Check) : Bool :=
  match check.decision with
  | .impossible => false
  | .automaticSuccess => true
  | _ => decide (check.total ≥ check.dc)

def resolve (binding : Nat) (score roll dc : Int) : Option Check :=
  if 1 ≤ score ∧ score ≤ 20 ∧ 1 ≤ roll ∧ roll ≤ 20 ∧ 5 ≤ dc ∧ dc ≤ 30 then
    some ⟨binding, score, roll, dc, .template⟩
  else none

def settle (check : Check) (decision : Decision) : Option Check :=
  if check.decision = .pending ∧ decision ≠ .pending ∧ decision ≠ .template then
    some { check with decision := decision }
  else none

def committedCheck (frozen presented : Option Check) : Bool :=
  decide (frozen = presented) && !(presented.any fun check => check.decision == .pending)

theorem equality_at_dc_succeeds (check : Check) (ordinary : check.decision = .template)
    (boundary : check.total = check.dc) : check.succeeded = true := by
  simp [Check.succeeded, ordinary, boundary]

theorem settlement_preserves_roll_and_binding (before after : Check) (decision : Decision)
    (settled : settle before decision = some after) :
    after.binding = before.binding ∧ after.score = before.score ∧ after.roll = before.roll ∧
    after.total = before.total ∧ after.templateDC = before.templateDC ∧
    ∀ next, settle after next = none := by
  by_cases eligible : before.decision = .pending ∧ decision ≠ .pending ∧ decision ≠ .template
  · simp [settle, eligible] at settled
    subst after
    simp [settle, Check.total, eligible.2.1]
  · simp [settle, eligible] at settled

theorem settlement_retains_resolved_adjudication (before after : Check) (decision : Decision)
    (accepted : settle before decision = some after) :
    after.decision = decision ∧ after.decision ≠ .pending ∧ after.decision ≠ .template := by
  by_cases eligible : before.decision = .pending ∧ decision ≠ .pending ∧ decision ≠ .template
  · simp [settle, eligible] at accepted
    subst after
    exact ⟨rfl, eligible.2⟩
  · simp [settle, eligible] at accepted

theorem fallback_cannot_replay_as_unadjudicated_template (check : Check) :
    let plain := { check with decision := .template }
    let fallback := { check with decision := .templateFallback }
    plain.dc = fallback.dc ∧ plain.succeeded = fallback.succeeded ∧
    committedCheck (some plain) (some fallback) = false := by
  simp [Check.dc, Check.succeeded, Check.total, committedCheck]

theorem completion_requires_the_frozen_check (frozen presented : Option Check)
    (committed : committedCheck frozen presented = true) : presented = frozen := by
  exact (of_decide_eq_true (Bool.and_eq_true_iff.mp committed).1).symm

inductive Action where
  | travel (destination : Nat)
  | ally (target : Nat)
  | oppose (target : Nat)
  | advanceThread (target : Nat)
  | resolveThread (target : Nat)
  | other
  deriving DecidableEq

inductive Effect where
  | relationship (target : Nat) (delta : Int)
  | thread (target : Nat) (resolved : Bool)
  | worldLocation (location : Nat)
  | inventoryGain (item : Nat)
  | inventoryLoss (item : Nat)
  | knowledge (fact : Nat)
  | faction (id : Nat)
  | attribute (id : Nat)
  | canonicalOverride (id : Nat)
  deriving DecidableEq

structure Proposal where
  playerLocation : Option Nat := none
  effects : List Effect := []
  deriving DecidableEq

def succeeded (check : Option Check) : Bool := check.all Check.succeeded

def normalize (action : Action) (check : Option Check) (proposal : Proposal) : Proposal :=
  if !succeeded check then {} else
  match action with
  | .travel _ => proposal
  | _ => { proposal with playerLocation := none }

def requiresEffect (action : Action) (effects : List Effect) : Bool :=
  match action with
  | .ally target => effects.any fun
    | .relationship id delta => id == target && delta > 0
    | _ => false
  | .oppose target => effects.any fun
    | .relationship id delta => id == target && delta < 0
    | _ => false
  | .advanceThread target => effects.any fun
    | .thread id _ => id == target
    | _ => false
  | .resolveThread target => effects.any fun
    | .thread id resolved => id == target && resolved
    | _ => false
  | _ => true

structure Applied where
  location : Option Nat
  effects : List Effect
  deriving DecidableEq

def applyStored (current : Option Nat) (locations : List Nat) (action : Action)
    (check : Option Check) (next : Proposal) : Option Applied :=
  if check.any (fun check => check.decision == .pending) then none else
  if !succeeded check && next != ({} : Proposal) then none else
  let valid := match action with
    | .travel target =>
      locations.contains target && (!succeeded check || next.playerLocation == some target)
    | _ => next.playerLocation.isNone && (!succeeded check || requiresEffect action next.effects)
  if valid then some ⟨next.playerLocation.or current, next.effects⟩ else none

def apply (current : Option Nat) (locations : List Nat) (action : Action)
    (check : Option Check) (proposal : Proposal) : Option Applied :=
  applyStored current locations action check (normalize action check proposal)

theorem successful_travel_uses_exact_destination
    (current : Option Nat) (locations : List Nat) (target : Nat) (check : Option Check)
    (proposal : Proposal) (out : Applied) (success : succeeded check = true)
    (applied : apply current locations (.travel target) check proposal = some out) :
    target ∈ locations ∧ proposal.playerLocation = some target ∧ out.location = some target := by
  by_cases pending : check.any (fun check => check.decision == .pending)
  · simp [apply, applyStored, pending] at applied
  by_cases known : target ∈ locations
  · by_cases exactTarget : proposal.playerLocation = some target
    · simp [apply, applyStored, pending, known, normalize, success, exactTarget] at applied
      simp [← applied, known, exactTarget]
    · simp [apply, applyStored, pending, known, normalize, success, exactTarget] at applied
  · simp [apply, applyStored, pending, known, normalize, success] at applied

theorem failed_check_erases_proposed_mutations (action : Action) (check : Check) (proposal : Proposal)
    (failure : check.succeeded = false) : normalize action (some check) proposal = {} := by
  simp [normalize, succeeded, failure]

theorem failed_targeted_turn_can_commit (current : Option Nat) (locations : List Nat)
    (action : Action) (check : Check) (proposal : Proposal)
    (failure : check.succeeded = false) (frozen : check.decision ≠ .pending)
    (allowed : ∀ target, action = .travel target → target ∈ locations) :
    apply current locations action (some check) proposal = some ⟨current, []⟩ := by
  have erased := failed_check_erases_proposed_mutations action check proposal failure
  cases action <;> simp_all [apply, applyStored, succeeded]

theorem nontravel_preserves_player_location (current : Option Nat) (locations : List Nat)
    (action : Action) (check : Option Check) (proposal : Proposal) (out : Applied)
    (nontravel : ∀ target, action ≠ .travel target)
    (applied : apply current locations action check proposal = some out) :
    out.location = current := by
  by_cases pending : check.any (fun check => check.decision == .pending)
  · simp [apply, applyStored, pending] at applied
  by_cases success : succeeded check
  all_goals
    cases action <;> simp [apply, applyStored, pending, normalize, success] at nontravel applied ⊢
    all_goals first
    | contradiction
    | exact congrArg Applied.location applied.2.symm
    | exact congrArg Applied.location applied.symm

def frozenSuccess : Check := ⟨9, 9, 10, 9, .template⟩
def frozenFailure : Check := { frozenSuccess with roll := 1 }
def drift : Proposal := ⟨some 3, [.relationship 4 (-1), .thread 5 true, .inventoryGain 6]⟩

example : modifier 9 = -1 := by decide
example : frozenSuccess.total = frozenSuccess.dc ∧ frozenSuccess.succeeded = true := by decide
example : (settle { frozenSuccess with decision := .pending } .hard).map Check.dc = some 14 := by decide

example : settle { frozenSuccess with decision := .pending } .templateFallback =
    some { frozenSuccess with decision := .templateFallback } := by decide
example : settle { frozenSuccess with decision := .pending } .template = none := by decide
example : committedCheck (some frozenSuccess)
    (some { frozenSuccess with decision := .templateFallback }) = false := by decide
example : committedCheck (some frozenSuccess) (some { frozenSuccess with roll := 11 }) = false := by decide
example : apply (some 1) [1, 2, 3] (.travel 2) (some frozenSuccess) drift = none := by decide
example : apply (some 1) [1, 2, 3] (.travel 2) none { drift with playerLocation := some 2 } =
    some ⟨some 2, drift.effects⟩ := by decide
example : apply (some 1) [1, 2, 3] (.resolveThread 5) (some frozenFailure) drift =
    some ⟨some 1, []⟩ := by decide
example : (apply (some 1) [1, 2, 3] .other none drift).map Applied.location = some (some 1) := by decide
example : applyStored (some 1) [1, 2, 3] .other none drift = none := by decide

end WorldEvolutionCheck
