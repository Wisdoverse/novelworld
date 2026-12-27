import Init

namespace NovelWorld.SourceDecisions

inductive SummaryOutcome where
  | success
  | truncated
  | failure
  deriving DecidableEq, Repr

structure Sample where
  sourceBytes : Nat
  outcome : SummaryOutcome

structure SummaryRun where
  dispatched : List Nat
  outcome : SummaryOutcome
  deriving DecidableEq, Repr

def eligible : Option Nat → Nat → Bool
  | none, _ => true
  | some previous, bytes => decide (0 < bytes ∧ bytes < previous)

def summarize (previous : Option Nat) : List Sample → SummaryRun
  | [] => ⟨[], .truncated⟩
  | sample :: rest =>
    if eligible previous sample.sourceBytes then
      match sample.outcome with
      | .truncated =>
        let next := summarize (some sample.sourceBytes) rest
        ⟨sample.sourceBytes :: next.dispatched, next.outcome⟩
      | .success => ⟨[sample.sourceBytes], .success⟩
      | .failure => ⟨[sample.sourceBytes], .failure⟩
    else summarize previous rest

def IsSmaller (previous bytes : Nat) : Prop :=
  0 < bytes ∧ bytes < previous

theorem eligible_after_truncation (previous bytes : Nat) :
    eligible (some previous) bytes = true ↔ IsSmaller previous bytes := by
  simp [eligible, IsSmaller]

theorem dispatch_bound (previous : Option Nat) (samples : List Sample) :
    (summarize previous samples).dispatched.length ≤ samples.length := by
  induction samples generalizing previous with
  | nil => simp [summarize]
  | cons sample rest ih =>
    by_cases h : eligible previous sample.sourceBytes
    · cases hOutcome : sample.outcome <;>
        simp [summarize, h, hOutcome, ih]
    · simp [summarize, h]
      exact Nat.le_succ_of_le (ih previous)

theorem dispatch_spacing (previous : Option Nat) (samples : List Sample) :
    (summarize previous samples).dispatched.Pairwise IsSmaller ∧
      (∀ bound, previous = some bound →
        ∀ bytes ∈ (summarize previous samples).dispatched, IsSmaller bound bytes) := by
  induction samples generalizing previous with
  | nil => simp [summarize]
  | cons sample rest ih =>
    by_cases h : eligible previous sample.sourceBytes
    · have first : ∀ bound, previous = some bound → IsSmaller bound sample.sourceBytes := by
        intro bound eq
        subst previous
        exact (eligible_after_truncation bound sample.sourceBytes).mp h
      cases hOutcome : sample.outcome with
      | success => simpa [summarize, h, hOutcome] using first
      | failure => simpa [summarize, h, hOutcome] using first
      | truncated =>
        obtain ⟨ordered, smaller⟩ := ih (some sample.sourceBytes)
        simp only [summarize, h, ite_true, hOutcome, List.pairwise_cons, List.mem_cons]
        refine ⟨⟨smaller _ rfl, ordered⟩, ?_⟩
        intro bound eq bytes member
        rcases member with head | tail
        · subst bytes
          exact first bound eq
        · have hs := smaller _ rfl bytes tail
          exact ⟨hs.1, Nat.lt_trans hs.2 (first bound eq).2⟩
    · simpa [summarize, h] using ih previous

def summaryLimits : List Nat := [8000, 4000, 2000]

theorem maximum_summary_dispatches (sample : Nat → Sample) :
    (summarize none (summaryLimits.map sample)).dispatched.length ≤ 3 := by
  simpa [summaryLimits] using dispatch_bound none (summaryLimits.map sample)

theorem skip_equal_fallback (previous : Nat) (result : SummaryOutcome) (rest : List Sample) :
    summarize (some previous) (⟨previous, result⟩ :: rest) = summarize (some previous) rest := by
  simp [summarize, eligible]

theorem skip_empty_fallback (previous : Nat) (result : SummaryOutcome) (rest : List Sample) :
    summarize (some previous) (⟨0, result⟩ :: rest) = summarize (some previous) rest := by
  simp [summarize, eligible]

def boundaryFloor (budget : Nat) : List Nat → Nat
  | [] => 0
  | boundary :: rest =>
    if boundary ≤ budget then max boundary (boundaryFloor budget rest) else boundaryFloor budget rest

theorem boundary_floor_monotone (small large : Nat) (boundaries : List Nat) (bounds : small ≤ large) :
    boundaryFloor small boundaries ≤ boundaryFloor large boundaries := by
  induction boundaries with
  | nil => simp [boundaryFloor]
  | cons boundary rest ih =>
    by_cases smallEnough : boundary ≤ small
    · have largeEnough := Nat.le_trans smallEnough bounds
      simp only [boundaryFloor, ite_eq_left smallEnough, ite_eq_left largeEnough]
      exact Nat.max_le_of_le_of_le (Nat.le_max_left _ _) (Nat.le_trans ih (Nat.le_max_right _ _))
    · by_cases largeEnough : boundary ≤ large
      · simp only [boundaryFloor, ite_eq_right smallEnough, ite_eq_left largeEnough]
        exact Nat.le_trans ih (Nat.le_max_right _ _)
      · simpa [boundaryFloor, smallEnough, largeEnough] using ih

theorem sample_quota_monotone (small large count overhead : Nat) (bounds : small ≤ large) :
    small / count - overhead ≤ large / count - overhead :=
  Nat.sub_le_sub_right (Nat.div_le_div_right bounds) overhead

structure SampleChapter where
  headerBytes : Nat
  scalarBoundaries : List Nat

def retainedPrefixes (limit : Nat) (chapters : List SampleChapter) : List Nat :=
  chapters.map fun chapter =>
    boundaryFloor (limit / chapters.length - (chapter.headerBytes + 2)) chapter.scalarBoundaries

private theorem sum_map_le (xs : List α) (short long : α → Nat)
    (bounds : ∀ chapter ∈ xs, short chapter ≤ long chapter) :
    (xs.map short).sum ≤ (xs.map long).sum := by
  induction xs with
  | nil => simp
  | cons chapter rest ih =>
    simp only [List.map_cons, List.sum_cons]
    exact Nat.add_le_add (bounds _ List.mem_cons_self)
      (ih fun c h => bounds c (List.mem_cons_of_mem _ h))

private theorem sum_map_eq (xs : List α) (short long : α → Nat)
    (bounds : ∀ chapter ∈ xs, short chapter ≤ long chapter)
    (totals : (xs.map short).sum = (xs.map long).sum) :
    xs.map short = xs.map long := by
  induction xs with
  | nil => rfl
  | cons chapter rest ih =>
    have head := bounds chapter List.mem_cons_self
    have tailBounds := fun c h => bounds c (List.mem_cons_of_mem _ h)
    have tail := sum_map_le rest short long tailBounds
    simp only [List.map_cons, List.sum_cons] at totals
    have sameHead : short chapter = long chapter := by omega
    have sameTail : (rest.map short).sum = (rest.map long).sum := by omega
    simp only [List.map_cons, sameHead, ih tailBounds sameTail]

theorem retained_bytes_monotone (small large : Nat) (chapters : List SampleChapter)
    (bounds : small ≤ large) : (retainedPrefixes small chapters).sum ≤
      (retainedPrefixes large chapters).sum := by
  unfold retainedPrefixes
  exact sum_map_le chapters _ _ fun chapter _ =>
    boundary_floor_monotone _ _ _ (sample_quota_monotone _ _ _ _ bounds)

theorem equal_sample_totals (small large : Nat) (chapters : List SampleChapter) (bounds : small ≤ large)
    (totals : (retainedPrefixes small chapters).sum = (retainedPrefixes large chapters).sum) :
    retainedPrefixes small chapters = retainedPrefixes large chapters := by
  unfold retainedPrefixes at totals ⊢
  exact sum_map_eq chapters _ _ (fun chapter _ =>
    boundary_floor_monotone _ _ _ (sample_quota_monotone _ _ _ _ bounds)) totals

-- These are retained source bytes for the Chapter 7 Han fixtures, without the header.
example : (summarize none [⟨3000, .truncated⟩, ⟨3000, .failure⟩,
    ⟨1986, .success⟩]) = ⟨[3000, 1986], .success⟩ := by decide
example : (summarize none [⟨300, .truncated⟩, ⟨300, .failure⟩,
    ⟨300, .success⟩]).dispatched = [300] := by decide
example : (summarize none [⟨3, .truncated⟩, ⟨0, .success⟩,
    ⟨0, .success⟩]).dispatched = [3] := by decide
example : (summarize none [⟨0, .truncated⟩, ⟨1, .success⟩]).dispatched = [0] := by decide
example : (summarize none [⟨3, .failure⟩, ⟨2, .success⟩]).outcome = .failure := by decide
example : (summarize none [⟨3, .truncated⟩, ⟨2, .truncated⟩,
    ⟨1, .success⟩]).dispatched.length = 3 := by decide

inductive RelationshipMode where
  | complete
  | chunk

structure Relationship where
  sourceNameValid : Bool
  targetNameValid : Bool
  kindValid : Bool
  descriptionNonblank : Bool
  strength : Int
  firstAppearance : Option Int
  sourceKnown : Bool
  targetKnown : Bool

def appearanceValid : Option Int → Bool
  | none => true
  | some chapter => decide (1 ≤ chapter)

def validParts (r : Relationship) : Bool :=
  r.sourceNameValid && r.targetNameValid && r.kindValid &&
    r.descriptionNonblank && decide (0 ≤ r.strength ∧ r.strength ≤ 100) &&
    appearanceValid r.firstAppearance

def validateRelationships (mode : RelationshipMode) (rows : List Relationship) : Bool :=
  rows.all validParts &&
    match mode with
    | .complete => rows.all fun row => row.sourceKnown && row.targetKnown
    | .chunk => true

def SharedRules (r : Relationship) : Prop :=
  r.sourceNameValid = true ∧ r.targetNameValid = true ∧ r.kindValid = true ∧
    r.descriptionNonblank = true ∧ 0 ≤ r.strength ∧ r.strength ≤ 100 ∧
    (∀ chapter, r.firstAppearance = some chapter → 1 ≤ chapter)

theorem valid_parts_exact (r : Relationship) : validParts r = true ↔ SharedRules r := by
  cases h : r.firstAppearance <;>
    simp [validParts, SharedRules, appearanceValid, h, and_assoc]

theorem chunk_rules_exact (rows : List Relationship) :
    validateRelationships .chunk rows = true ↔ ∀ row ∈ rows, SharedRules row := by
  simp [validateRelationships, List.all_eq_true, valid_parts_exact]

theorem complete_rules_exact (rows : List Relationship) :
    validateRelationships .complete rows = true ↔
      (∀ row ∈ rows, SharedRules row) ∧
      (∀ row ∈ rows, row.sourceKnown = true ∧ row.targetKnown = true) := by
  simp [validateRelationships, List.all_eq_true, valid_parts_exact]

def crossChunk : Relationship := ⟨true, true, true, true, 80, some 2, true, false⟩

example : validateRelationships .chunk [crossChunk] = true := by decide
example : validateRelationships .complete [crossChunk] = false := by decide
example : validateRelationships .complete [{ crossChunk with targetKnown := true }] = true := by decide
example : validateRelationships .chunk [{ crossChunk with descriptionNonblank := false }] = false := by decide
example : validateRelationships .complete [{ crossChunk with descriptionNonblank := false, targetKnown := true }] = false := by decide
example : validateRelationships .chunk [{ crossChunk with firstAppearance := some 0 }] = false := by decide
example : validateRelationships .complete [{ crossChunk with firstAppearance := some 0, targetKnown := true }] = false := by decide
example : validateRelationships .chunk [{ crossChunk with firstAppearance := none }] = true := by decide

inductive ExpectedVerdict where
  | matched
  | part
  | absent
  deriving DecidableEq

inductive ExtractedVerdict where
  | matched
  | unaligned
  deriving DecidableEq

def expectedSlots (verdicts : List (Nat × ExpectedVerdict)) : List Nat :=
  (verdicts.filter fun (_, verdict) => decide (verdict = .matched ∨ verdict = .part)).map Prod.fst

def extractedSlots (verdicts : List (Nat × ExtractedVerdict)) : List Nat :=
  (verdicts.filter fun (_, verdict) => decide (verdict = .matched)).map Prod.fst

def characterCountAccepts (expected : List (Nat × ExpectedVerdict))
    (extracted : List (Nat × ExtractedVerdict)) : Bool :=
  decide ((expectedSlots expected).length ≤ (extractedSlots extracted).length)

def requiredTokens : List (Nat × ExpectedVerdict) → List Nat
  | [] => []
  | (_, .absent) :: rest => requiredTokens rest
  | (token, .matched) :: rest | (token, .part) :: rest => token :: requiredTokens rest

def eligibleTokens : List (Nat × ExtractedVerdict) → List Nat
  | [] => []
  | (_, .unaligned) :: rest => eligibleTokens rest
  | (token, .matched) :: rest => token :: eligibleTokens rest

theorem required_tokens_exact (verdicts : List (Nat × ExpectedVerdict)) :
    expectedSlots verdicts = requiredTokens verdicts := by
  induction verdicts with
  | nil => rfl
  | cons head rest ih =>
    obtain ⟨token, verdict⟩ := head
    cases verdict <;> simp [expectedSlots, requiredTokens, ← ih]

theorem eligible_tokens_exact (verdicts : List (Nat × ExtractedVerdict)) :
    extractedSlots verdicts = eligibleTokens verdicts := by
  induction verdicts with
  | nil => rfl
  | cons head rest ih =>
    obtain ⟨token, verdict⟩ := head
    cases verdict <;> simp [extractedSlots, eligibleTokens, ← ih]

def CanAssign (expected extracted : List Nat) : Prop :=
  ∃ assignment : List (Nat × Nat), assignment.map Prod.fst = expected ∧
    (assignment.map Prod.snd).Nodup ∧ assignment.map Prod.snd ⊆ extracted

theorem character_count_iff_distinct_assignment (expected : List (Nat × ExpectedVerdict))
    (extracted : List (Nat × ExtractedVerdict)) (exact : (eligibleTokens extracted).Nodup) :
    characterCountAccepts expected extracted = true ↔
      CanAssign (requiredTokens expected) (eligibleTokens extracted) := by
  simp only [characterCountAccepts, decide_eq_true_eq, required_tokens_exact, eligible_tokens_exact]
  constructor
  · intro enough
    let selected := (eligibleTokens extracted).take (requiredTokens expected).length
    have choice : List.Sublist selected (eligibleTokens extracted) := List.take_sublist _ _
    have size : selected.length = (requiredTokens expected).length := by
      simp [selected, Nat.min_eq_left enough]
    refine ⟨(requiredTokens expected).zip selected, List.map_fst_zip (Nat.le_of_eq size.symm), ?_⟩
    rw [List.map_snd_zip (Nat.le_of_eq size)]
    exact ⟨exact.sublist choice, choice.subset⟩
  · rintro ⟨assignment, expectedExact, unique, subset⟩
    have enough := unique.length_le_of_subset subset
    have size : assignment.length = (requiredTokens expected).length := by
      simpa using congrArg List.length expectedExact
    simpa [size] using enough

example : characterCountAccepts [] [] = true := by decide
example : characterCountAccepts [(0, .part)] [] = false := by decide
example : characterCountAccepts [(0, .matched), (1, .part)]
    [(0, .matched), (1, .matched)] = true := by decide
example : characterCountAccepts [(0, .matched), (1, .part)] [(0, .matched)] = false := by decide
example : characterCountAccepts [(0, .matched)] [(0, .unaligned)] = false := by decide
example : characterCountAccepts [(0, .absent)] [] = true := by decide

end NovelWorld.SourceDecisions
