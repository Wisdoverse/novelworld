import Init

namespace CanonAdmission

def quote : Nat := 1048576 * 4 + 8192 * 12
def actual : Nat := 10 * 4 + 2 * 12
def cap : Nat := 10000000

-- Observations describe the successful fixture: a held permit, one grant, and
-- acknowledgement before the permit admits the next caller.
theorem next_grant_fits (settled pending : Nat)
    (callRemains : settled < 4) (noOtherGrant : pending = 0) :
    pending + 1 = 1 ∧ settled * actual + (pending + 1) * quote ≤ cap := by
  subst pending
  simp [actual, quote, cap]
  omega

theorem settlement_replaces_quote (settled : Nat) :
    settled * actual + quote - quote + actual = (settled + 1) * actual := by
  unfold actual
  omega

example : 4 * actual = 256 := by decide
example : 2 * quote ≤ cap ∧ cap < 3 * quote := by decide

end CanonAdmission
