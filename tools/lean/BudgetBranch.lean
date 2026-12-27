import Init

namespace BudgetBranch

inductive Authority where
  | sourceHidden | identityChanged | committedWinner | cachedWinner | ineligible | authorized
  deriving DecidableEq

def authority (sourceVisible isSelf committed cached eligible : Bool) : Authority :=
  if !sourceVisible then .sourceHidden
  else if !isSelf then .identityChanged
  else if committed then .committedWinner
  else if cached then .cachedWinner
  else if !eligible then .ineligible
  else .authorized

inductive Reply where
  | valid | rejectedContract | providerFailure
  deriving DecidableEq

structure Observation where
  sourceVisible : Bool
  isSelf : Bool
  committed : Bool
  cached : Bool
  eligible : Bool
  reply : Reply

def Observation.authority (obs : Observation) : Authority :=
  BudgetBranch.authority obs.sourceVisible obs.isSelf obs.committed obs.cached obs.eligible

inductive Result where
  | exhausted | awaiting | blocked (reason : Authority) | generated | failure
  deriving DecidableEq

-- The returned list is exactly the observations that led to logical model calls.
def run : Nat → List Observation → List Observation × Result
  | 0, _ => ([], .exhausted)
  | _ + 1, [] => ([], .awaiting)
  | left + 1, obs :: rest =>
    match obs.authority with
    | .authorized =>
      match obs.reply with
      | .valid => ([obs], .generated)
      | .providerFailure => ([obs], .failure)
      | .rejectedContract =>
        let next := run left rest
        (obs :: next.1, next.2)
    | reason => ([], .blocked reason)

theorem call_bound (left : Nat) (observations : List Observation) :
    (run left observations).1.length ≤ left := by
  induction left generalizing observations with
  | zero => simp [run]
  | succ left ih =>
    cases observations with
    | nil => simp [run]
    | cons obs rest =>
      have bound := ih rest
      cases h : obs.authority <;> cases reply : obs.reply <;>
        simp [run, h, reply] <;> omega

theorem dispatch_rechecks_authority (left : Nat) (observations : List Observation)
    (obs : Observation) (sent : obs ∈ (run left observations).1) :
    obs.authority = .authorized := by
  induction left generalizing observations with
  | zero => simp [run] at sent
  | succ left ih =>
    cases observations with
    | nil => simp [run] at sent
    | cons current rest =>
      cases h : current.authority <;> cases reply : current.reply <;>
        simp [run, h, reply] at sent
      · simpa [sent] using h
      · rcases sent with equal | later
        · simpa [equal] using h
        · exact ih rest later
      · simpa [sent] using h

theorem provider_failure_is_terminal (left : Nat) (obs : Observation) (rest : List Observation)
    (authorized : obs.authority = .authorized) (failed : obs.reply = .providerFailure) :
    run (left + 1) (obs :: rest) = ([obs], .failure) := by
  simp [run, authorized, failed]

theorem rejection_rechecks_changed_authority (left : Nat) (first next : Observation)
    (rest : List Observation) (authorized : first.authority = .authorized)
    (rejected : first.reply = .rejectedContract) (changed : next.authority ≠ .authorized) :
    run (left + 2) (first :: next :: rest) = ([first], .blocked next.authority) := by
  simp [run, authorized, rejected]

def rejected : Observation := ⟨true, true, false, false, true, .rejectedContract⟩
def valid : Observation := { rejected with reply := .valid }

example : (run 3 [rejected, rejected, rejected, valid]).1.length = 3 := by decide
example : (run 3 [rejected, valid]).2 = .generated := by decide
example : (run 3 [rejected, { valid with sourceVisible := false }]).2 =
    .blocked .sourceHidden := by decide
example : (run 3 [rejected, { valid with isSelf := false }]).1.length = 1 := by decide
example : (run 3 [rejected, { valid with eligible := false }]).2 =
    .blocked .ineligible := by decide
example : (run 3 [rejected, { valid with cached := true }]).2 =
    .blocked .cachedWinner := by decide

end BudgetBranch
