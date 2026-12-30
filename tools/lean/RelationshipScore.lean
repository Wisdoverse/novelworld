import Init

namespace RelationshipScore

def clampScore (value : Int) : Int :=
  if value < 0 then 0 else if 100 < value then 100 else value

def saturateI64 (value : Int) : Int :=
  if value < -9223372036854775808 then -9223372036854775808
  else if 9223372036854775807 < value then 9223372036854775807
  else value

-- The two writers pass their signed delta. The getter passes zero.
def score (old : Option Int) (delta : Int) : Int :=
  clampScore (saturateI64 (old.getD 50 + delta))

theorem saturation_preserves_score_clamp (value : Int) :
    clampScore (saturateI64 value) = clampScore value := by
  unfold clampScore saturateI64
  repeat' split
  all_goals omega

theorem score_matches_sum (old : Option Int) (delta : Int) :
    score old delta = clampScore (old.getD 50 + delta) :=
  saturation_preserves_score_clamp (old.getD 50 + delta)

theorem score_bounds (old : Option Int) (delta : Int) :
    0 ≤ score old delta ∧ score old delta ≤ 100 := by
  rw [score_matches_sum]
  unfold clampScore
  split
  · omega
  · split <;> omega

theorem getter_matches_clamp (old : Option Int) :
    score old 0 = clampScore (old.getD 50) := by
  rw [score_matches_sum, Int.add_zero]

example : score (some 105) (-10) = 95 := by decide
example : score (some 9223372036854775807) 0 = 100 := by decide
example : score (some 9223372036854775807) 2147483647 = 100 := by decide
example : score (some (-9223372036854775808)) (-2147483648) = 0 := by decide
example : score none 0 = 50 := by decide
example : score none 2147483647 = 100 := by decide

end RelationshipScore
