import Init

namespace ChatLatency

def below (hold : Nat) (samples : List Nat) : Nat :=
  samples.countP fun latency => decide (latency < hold)

def held (hold : Nat) (samples : List Nat) : Nat :=
  samples.countP fun latency => decide (hold ≤ latency)

theorem at_rank_iff (samples : List Nat) (hold k : Nat) (within : k < samples.length)
    (sorted : samples.Pairwise (· ≤ ·)) :
    hold ≤ samples[k] ↔ below hold samples ≤ k := by
  induction samples generalizing k with
  | nil => simp at within
  | cons first rest ih =>
    obtain ⟨afterFirst, restSorted⟩ := List.pairwise_cons.mp sorted
    by_cases low : first < hold
    · cases k with
      | zero => simp [below, low, Nat.not_le.mpr low]
      | succ k =>
        have inRest : k < rest.length := by simpa using within
        simpa [below, low] using ih k inRest restSorted
    · have high : hold ≤ first := Nat.le_of_not_gt low
      have allHigh : ∀ a ∈ first :: rest, hold ≤ a := by
        intro a member
        obtain rfl | inRest := List.mem_cons.mp member
        · exact high
        · exact Nat.le_trans high (afterFirst a inRest)
      have zero : below hold (first :: rest) = 0 := by
        apply List.countP_eq_zero.mpr
        intro a member
        simp [Nat.not_lt.mpr (allHigh a member)]
      simp [zero, allHigh _ (List.getElem_mem within)]

theorem held_rank_floor (samples : List Nat) (hold k : Nat) (within : k < samples.length)
    (sorted : samples.Pairwise (· ≤ ·))
    (enough : samples.length - k ≤ held hold samples) :
    hold ≤ samples[k] := by
  apply (at_rank_iff samples hold k within sorted).mpr
  have split : samples.length = below hold samples + held hold samples := by
    simpa [below, held, Nat.not_lt] using
      (List.length_eq_countP_add_countP (fun n : Nat => decide (n < hold)) (l := samples))
  omega

def p95Index (count : Nat) : Nat := (95 * count + 99) / 100 - 1

def oneSecond : Nat := 10000000000000000
def archivedP95 : Nat := 11009956419998161

theorem study_floor (samples : List Nat) (size : samples.length = 200)
    (sorted : samples.Pairwise (· ≤ ·)) (enough : 11 ≤ held oneSecond samples) :
    oneSecond ≤ samples[p95Index samples.length]'(by simp [size, p95Index]) := by
  have bound : p95Index samples.length < samples.length := by simp [size, p95Index]
  apply held_rank_floor samples oneSecond _ bound sorted
  simpa [size, p95Index] using enough

theorem study_targets_impossible (candidate : Nat) (floor : oneSecond ≤ candidate) :
    archivedP95 < 100 * candidate ∧ 3 * archivedP95 < 4 * candidate := by
  unfold archivedP95 oneSecond at *
  omega

theorem study_percentile_targets (samples : List Nat) (size : samples.length = 200)
    (sorted : samples.Pairwise (· ≤ ·)) (enough : 11 ≤ held oneSecond samples) :
    let candidate := samples[p95Index samples.length]'(by simp [size, p95Index])
    archivedP95 < 100 * candidate ∧ 3 * archivedP95 < 4 * candidate :=
  study_targets_impossible _ (study_floor samples size sorted enough)

set_option maxRecDepth 1024 in
theorem ten_holds_counterexample :
    let samples := List.replicate 190 0 ++ List.replicate 10 oneSecond
    samples.length = 200 ∧ samples.Pairwise (· ≤ ·) ∧
      held oneSecond samples = 10 ∧ samples[p95Index 200]? = some 0 := by
  dsimp only
  refine ⟨by simp, List.pairwise_append.mpr ⟨?_, ?_, ?_⟩, by decide +kernel⟩
  · exact List.pairwise_replicate.mpr (.inr (Nat.le_refl _))
  · exact List.pairwise_replicate.mpr (.inr (Nat.le_refl _))
  · intro a member b _
    rw [List.eq_of_mem_replicate member]
    exact Nat.zero_le b

end ChatLatency
