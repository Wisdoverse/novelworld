import Init

namespace LocalProbe

inductive Health where
  | ready | retryable | terminal
  deriving DecidableEq

inductive Decision where
  | proceed | timeout | failed | unresolved
  deriving DecidableEq

def evaluate (deadline : Nat) : List (Health × Nat) → Nat × Decision
  | [] => (0, .unresolved)
  | (.ready, _) :: _ => (0, .proceed)
  | (.terminal, _) :: _ => (0, .failed)
  | (.retryable, observed) :: tail =>
    if deadline ≤ observed then (0, .timeout)
    else let (sleeps, decision) := evaluate deadline tail
         (sleeps + 1, decision)

theorem retry_prefix (deadline : Nat) (times : List Nat) (tail : List (Health × Nat))
    (early : ∀ observed ∈ times, observed < deadline) :
    evaluate deadline (times.map (fun time => (.retryable, time)) ++ tail) =
      let (sleeps, decision) := evaluate deadline tail
      (times.length + sleeps, decision) := by
  induction times with
  | nil => simp
  | cons observed rest ih =>
    have below := early observed List.mem_cons_self
    have remain := fun time member => early time (List.mem_cons_of_mem _ member)
    simp [evaluate, Nat.not_le.mpr below, ih remain, Nat.add_assoc, Nat.add_comm, Nat.add_left_comm]

theorem deadline_after_retryable_failure (deadline observed : Nat)
    (tail : List (Health × Nat)) (reached : deadline ≤ observed) :
    evaluate deadline ((.retryable, observed) :: tail) = (0, .timeout) := by
  simp [evaluate, reached]

theorem terminal_outcomes_ignore_clock (deadline observed : Nat) (tail : List (Health × Nat)) :
    evaluate deadline ((.ready, observed) :: tail) = (0, .proceed) ∧
      evaluate deadline ((.terminal, observed) :: tail) = (0, .failed) :=
  ⟨rfl, rfl⟩

theorem deadline_equality_stops_before_success :
    evaluate 1200 [(.retryable, 1199), (.retryable, 1200), (.ready, 1201)] = (1, .timeout) := by
  decide

end LocalProbe
