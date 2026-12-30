import Init

namespace EventGroups

/-- The ordered half-open intervals obtained by scanning chunk sizes. -/
inductive Interval : Nat → List Nat → Nat → Nat → Prop where
  | here : Interval start (size :: sizes) start (start + size)
  | later : Interval (start + size) sizes lo hi → Interval start (size :: sizes) lo hi

private theorem start_le_lo (interval : Interval start sizes lo hi) : start ≤ lo := by
  induction interval with
  | here => exact Nat.le_refl _
  | later _ ih => omega

/-- The source gate checks the upper bound in the interval containing the first index. -/
def accepts (start : Nat) (sizes : List Nat) (first : Nat) (tail : List Nat) : Bool :=
  match sizes with
  | [] => true
  | size :: rest =>
    let stop := start + size
    if start ≤ first ∧ first < stop then
      tail.all fun index => decide (index < stop)
    else
      accepts stop rest first tail

def Local (start : Nat) (sizes : List Nat) (first : Nat) (tail : List Nat) : Prop :=
  ∃ lo hi, Interval start sizes lo hi ∧ lo ≤ first ∧ first < hi ∧
    ∀ index ∈ tail, lo ≤ index ∧ index < hi

/-- The parser supplies a valid first index and an increasing group before the gate. -/
theorem accepts_iff_local (start : Nat) (sizes : List Nat) (first : Nat) (tail : List Nat)
    (lower : start ≤ first) (upper : first < start + sizes.sum)
    (ordered : ∀ index ∈ tail, first < index) :
    accepts start sizes first tail = true ↔ Local start sizes first tail := by
  induction sizes generalizing start with
  | nil => simp at upper; omega
  | cons size rest ih =>
    have total : first < start + size + rest.sum := by simpa [List.sum_cons, Nat.add_assoc] using upper
    by_cases inside : first < start + size
    · simp [accepts, lower, inside, List.all_eq_true]
      constructor
      · intro bounded
        exact ⟨start, start + size, .here, lower, inside,
          fun index member => ⟨by have := ordered index member; omega, bounded index member⟩⟩
      · rintro ⟨lo, hi, interval, firstLo, _, bounded⟩ index member
        cases interval with
        | here => exact (bounded index member).2
        | later later => have := start_le_lo later; omega
    · have nextLower : start + size ≤ first := by omega
      simp [accepts, inside, ih (start + size) nextLower total]
      constructor
      · rintro ⟨lo, hi, interval, bounds⟩
        exact ⟨lo, hi, .later interval, bounds⟩
      · rintro ⟨lo, hi, interval, firstLo, firstHi, bounded⟩
        cases interval with
        | here => omega
        | later later => exact ⟨lo, hi, later, firstLo, firstHi, bounded⟩

-- The empty prefix and gap consume no indexes. The first pair stays local.
example : accepts 0 [0, 2, 0, 1] 0 [1] = true := by decide
-- Index 2 is the first index of the last chunk, so an inclusive upper bound fails.
example : accepts 0 [0, 2, 0, 1] 1 [2] = false := by decide

/-- Each emitted candidate contributes at least 100 encoded bytes. -/
theorem prompt_byte_gate (count bytes : Nat) (keys : 100 * count ≤ bytes) :
    (2 ≤ count ∧ bytes ≤ 16000) ↔
      (2 ≤ count ∧ count ≤ 160 ∧ bytes ≤ 16000) := by
  omega

end EventGroups
