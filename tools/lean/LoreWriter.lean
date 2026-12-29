import Init

namespace NovelWorld.LoreWriter

def width : Nat := 1200
def stride : Nat := 1050

def starts (remaining base : Nat) : List Nat :=
  if remaining = 0 then []
  else base :: if remaining ≤ width then [] else starts (remaining - stride) (base + stride)
termination_by remaining
decreasing_by simp_all [width, stride] <;> omega

theorem empty_source_has_no_window (base : Nat) : starts 0 base = [] := by
  rw [starts]
  simp

theorem fitting_source_has_one_window (remaining base : Nat)
    (nonempty : remaining ≠ 0) (fits : remaining ≤ width) :
    starts remaining base = [base] := by
  rw [starts]
  simp [nonempty, fits]

theorem nonfinal_step_keeps_exact_overlap (remaining base : Nat) (more : width < remaining) :
    starts remaining base = base :: starts (remaining - stride) (base + stride) ∧
    0 < remaining - stride ∧ remaining - stride < remaining ∧
    base + width - (base + stride) = 150 := by
  have positive : remaining ≠ 0 := by simp [width] at more; omega
  refine ⟨?_, ?_⟩
  · rw [starts]
    simp [positive, Nat.not_le_of_lt more]
  · simp [width, stride] at more ⊢
    omega

theorem final_window_is_first_to_reach_end (remaining base : Nat) (nonempty : remaining > 0) :
    ∃ earlier last, starts remaining base = earlier ++ [last] ∧
      base ≤ last ∧ last < base + remaining ∧ base + remaining ≤ last + width ∧
      ∀ start ∈ earlier, start + width < base + remaining := by
  by_cases fits : remaining ≤ width
  · have positive : remaining ≠ 0 := by omega
    refine ⟨[], base, ?_, Nat.le_refl _, by omega, by omega, ?_⟩
    · rw [starts]
      simp [positive, fits]
    · simp
  · have more : width < remaining := by omega
    have progress := nonfinal_step_keeps_exact_overlap remaining base more
    have total : base + stride + (remaining - stride) = base + remaining := by
      simp [width, stride] at *
      omega
    obtain ⟨earlier, last, h, lower, present, covers, before⟩ :=
      final_window_is_first_to_reach_end (remaining - stride) (base + stride) progress.2.1
    refine ⟨base :: earlier, last, by rw [progress.1, h]; rfl, by omega,
      by omega, by omega, ?_⟩
    intro start member
    rcases List.mem_cons.mp member with rfl | earlierMember
    · omega
    · rw [← total]
      exact before start earlierMember
termination_by remaining
decreasing_by simp_all [width, stride] <;> omega

theorem short_byte_suffix_fits_scalar_budget (widths : List Nat) (budget : Nat)
    (positive : ∀ bytes ∈ widths, 1 ≤ bytes) (fits : widths.sum ≤ budget) :
    widths.take budget = widths := by
  apply List.take_of_length_le
  have length_le_sum (remaining : List Nat)
      (each : ∀ bytes ∈ remaining, 1 ≤ bytes) : remaining.length ≤ remaining.sum := by
    induction remaining with
    | nil => simp
    | cons size rest ih =>
      have first := each size (by simp)
      have tail := ih (fun bytes member => each bytes (by simp [member]))
      simp only [List.length_cons, List.sum_cons]
      omega
  exact Nat.le_trans (length_le_sum widths positive) fits

-- These trim predicates suffice for the three synthetic counterexamples below.
def trim (isBlank : Char → Bool) (source : List Char) : List Char :=
  ((source.dropWhile isBlank).reverse.dropWhile isBlank).reverse

def slice (source : List Char) (start : Nat) : List Char :=
  (source.drop start).take width

def writerRows (source : List Char)
    (isBlank : Char → Bool := fun c => c == ' ' || c == '\t') : List (List Char × Nat) :=
  ((starts source.length 0).filterMap fun start =>
    let text := trim isBlank (slice source start)
    if text.isEmpty then none else some text).zipIdx

theorem retained_indices_are_contiguous (source : List Char) (isBlank : Char → Bool) :
    (writerRows source isBlank).map Prod.snd = List.range (writerRows source isBlank).length := by
  simp [writerRows, List.range_eq_range']

def migrationRows (source : List Char) : List (List Char × Nat) :=
  (List.range ((max 1 source.length + stride - 1) / stride)).filterMap fun index =>
    let text := trim (· == ' ') (slice source (index * stride))
    if text.isEmpty then none else some (text, index)

set_option maxRecDepth 8192 in
theorem final_overlap_only_tail_differs_from_migration :
    (writerRows (List.replicate 1051 'x')).length = 1 ∧
      (migrationRows (List.replicate 1051 'x')).length = 2 := by
  have one : starts 1051 0 = [0] := fitting_source_has_one_window _ _ (by decide) (by decide)
  simp only [writerRows, List.length_replicate, one]
  decide

theorem tab_only_window_differs_from_migration :
    writerRows ['\t'] = [] ∧ migrationRows ['\t'] = [(['\t'], 0)] := by
  have one : starts 1 0 = [0] := fitting_source_has_one_window _ _ (by decide) (by decide)
  simp only [writerRows, List.length_cons, List.length_nil, one]
  decide

set_option maxRecDepth 8192 in
theorem skipped_blank_leaves_no_writer_index_gap :
    writerRows (List.replicate 1200 ' ' ++ ['x']) = [(['x'], 0)] ∧
      migrationRows (List.replicate 1200 ' ' ++ ['x']) = [(['x'], 1)] := by
  have windows : starts 1201 0 = [0, 1050] := by
    have step := (nonfinal_step_keeps_exact_overlap 1201 0 (by decide)).1
    rw [step, fitting_source_has_one_window _ _ (by decide) (by decide)]
    rfl
  simp only [writerRows, List.length_append, List.length_replicate, List.length_cons,
    List.length_nil, Nat.reduceAdd, windows]
  decide

-- Each candidate is either a normalized word or a raw bigram in emission order.
def distinctFrom [DecidableEq α] (seen : List α) : List α → List α
  | [] => []
  | term :: rest =>
    if term ∈ seen then distinctFrom seen rest
    else term :: distinctFrom (term :: seen) rest

def boundedTerms [DecidableEq α] : Nat → List α → List α → List α
  | 0, _, _ => []
  | _ + 1, _, [] => []
  | budget + 1, seen, term :: rest =>
    if term ∈ seen then boundedTerms (budget + 1) seen rest
    else term :: boundedTerms budget (term :: seen) rest

theorem bounded_terms_are_ordered_prefix [DecidableEq α]
    (candidates seen : List α) (budget : Nat) :
    boundedTerms budget seen candidates = (distinctFrom seen candidates).take budget := by
  induction candidates generalizing seen budget with
  | nil => cases budget <;> simp [boundedTerms, distinctFrom]
  | cons term rest ih =>
    cases budget with
    | zero => simp [boundedTerms]
    | succ budget => by_cases present : term ∈ seen <;> simp [boundedTerms, distinctFrom, present, ih]

theorem bounded_terms_respect_limit [DecidableEq α]
    (candidates seen : List α) (budget : Nat) :
    (boundedTerms budget seen candidates).length ≤ budget := by
  simpa [bounded_terms_are_ordered_prefix] using
    Nat.min_le_left budget (distinctFrom seen candidates).length

def insertNew (terms : List Nat) (term : Nat) : List Nat :=
  if term ∈ terms then terms else terms ++ [term]

def legacyBigrams (limit : Nat) (terms : List Nat) : List Nat → List Nat
  | [] => terms
  | bigram :: rest =>
    let next := insertNew terms bigram
    if next.length = limit then next else legacyBigrams limit next rest

theorem legacy_word_then_bigrams_can_overflow :
    let seen := List.range 31
    (legacyBigrams 32 (insertNew seen 31) [32, 33]).length = 34 ∧
      boundedTerms 1 seen [31, 32, 33] = [31] := by decide

end NovelWorld.LoreWriter
