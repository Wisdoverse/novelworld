import Init

namespace NovelWorld.WorldActors

def selectCandidate [DecidableEq α] (eligible : α → Prop) [DecidablePred eligible]
    (cap : Nat) (chosen : List α) (candidate : α) : List α :=
  if chosen.length < cap ∧ eligible candidate ∧ candidate ∉ chosen then
    chosen ++ [candidate]
  else chosen

def Valid (eligible : α → Prop) (cap : Nat) (chosen : List α) : Prop :=
  chosen.length ≤ cap ∧ chosen.Nodup ∧ ∀ id ∈ chosen, eligible id

theorem selectCandidate_preserves [DecidableEq α] (eligible : α → Prop) [DecidablePred eligible]
    (cap : Nat) (chosen : List α) (candidate : α)
    (valid : Valid eligible cap chosen) :
    Valid eligible cap (selectCandidate eligible cap chosen candidate) := by
  obtain ⟨bound, unique, living⟩ := valid
  unfold selectCandidate
  split
  · rename_i h
    obtain ⟨space, allowed, fresh⟩ := h
    refine ⟨by simpa using Nat.succ_le_of_lt space, ?_, ?_⟩
    · refine List.nodup_append.mpr ⟨unique, by simp, ?_⟩
      intro id seen other inside same
      have eq := List.mem_singleton.mp inside
      exact fresh (by simpa [← eq, ← same] using seen)
    · intro id seen
      rcases List.mem_append.mp seen with old | new
      · exact living id old
      · simpa [List.mem_singleton.mp new] using allowed
  · exact ⟨bound, unique, living⟩

theorem scan_preserves [DecidableEq α] (eligible : α → Prop) [DecidablePred eligible]
    (cap : Nat) (chosen candidates : List α) (valid : Valid eligible cap chosen) :
    Valid eligible cap (candidates.foldl (selectCandidate eligible cap) chosen) := by
  induction candidates generalizing chosen with
  | nil => exact valid
  | cons id ids ih => exact ih _ (selectCandidate_preserves eligible cap chosen id valid)

example : ([1, 2, 3, 4, 5].foldl (selectCandidate (fun (_ : Nat) => True) 4) []) = [1, 2, 3, 4] :=
  by decide

end NovelWorld.WorldActors
