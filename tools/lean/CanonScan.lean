import Init

namespace CanonScan

structure Scalar where
  widthMinusOne : Fin 4
  punctuation : Bool
  deriving DecidableEq

def Scalar.bytes (scalar : Scalar) : Nat := scalar.widthMinusOne.val + 1

def byteLength : List Scalar → Nat
  | [] => 0
  | scalar :: rest => scalar.bytes + byteLength rest

def fit (budget : Nat) : List Scalar → Nat
  | [] => 0
  | scalar :: rest =>
    if scalar.bytes ≤ budget then fit (budget - scalar.bytes) rest + 1 else 0

theorem fitted_prefix (source : List Scalar) (budget : Nat) :
    fit budget source ≤ source.length ∧ byteLength (source.take (fit budget source)) ≤ budget := by
  induction source generalizing budget with
  | nil => simp [fit, byteLength]
  | cons scalar rest ih =>
    by_cases h : scalar.bytes ≤ budget
    · obtain ⟨lengthBound, byteBound⟩ := ih (budget - scalar.bytes)
      simp only [fit, ite_eq_left h, List.length_cons, List.take_succ_cons, byteLength]
      omega
    · simp [fit, h, byteLength]

theorem fit_keeps_a_complete_remainder (source : List Scalar) (budget : Nat)
    (fits : byteLength source ≤ budget) : fit budget source = source.length := by
  induction source generalizing budget with
  | nil => rfl
  | cons scalar rest ih =>
    simp only [byteLength] at fits
    have firstFits : scalar.bytes ≤ budget := by omega
    have restFits : byteLength rest ≤ budget - scalar.bytes := by omega
    simp [fit, firstFits, ih _ restFits]

theorem fit_stops_before_a_scalar_that_does_not_fit (source : List Scalar) (budget : Nat)
    {next : Scalar} (remains : (source.drop (fit budget source)).head? = some next) :
    budget < byteLength (source.take (fit budget source)) + next.bytes := by
  induction source generalizing budget with
  | nil => simp [fit] at remains
  | cons scalar rest ih =>
    by_cases h : scalar.bytes ≤ budget
    · simp only [fit, ite_eq_left h, List.drop_succ_cons] at remains
      have cannotFit := ih (budget - scalar.bytes) remains
      simp only [fit, ite_eq_left h, List.take_succ_cons, byteLength]
      omega
    · simp [fit, h] at remains
      simp [fit, h, byteLength, ← remains, Nat.lt_of_not_ge h]

structure Boundary where
  scalars : Nat
  bytes : Nat
  punctuation : Bool
  deriving DecidableEq

def boundaries (scalars bytes : Nat) : List Scalar → List Boundary
  | [] => []
  | scalar :: rest => ⟨scalars + 1, bytes + scalar.bytes, scalar.punctuation⟩ ::
      boundaries (scalars + 1) (bytes + scalar.bytes) rest

theorem boundary_counts_are_ordered (source : List Scalar) (scalars bytes : Nat)
    (boundary : Boundary) (member : boundary ∈ boundaries scalars bytes source) :
    scalars < boundary.scalars ∧ boundary.scalars ≤ scalars + source.length := by
  induction source generalizing scalars bytes with
  | nil => simp [boundaries] at member
  | cons scalar rest ih =>
    simp only [boundaries, List.mem_cons] at member
    obtain rfl | later := member
    · simp
    · have h := ih (scalars + 1) (bytes + scalar.bytes) later
      simp only [List.length_cons]
      omega

theorem boundary_marks_a_complete_scalar_prefix (source : List Scalar) (scalars bytes : Nat)
    (boundary : Boundary) (member : boundary ∈ boundaries scalars bytes source) :
    boundary.bytes = bytes + byteLength (source.take (boundary.scalars - scalars)) := by
  induction source generalizing scalars bytes with
  | nil => simp [boundaries] at member
  | cons scalar rest ih =>
    simp only [boundaries, List.mem_cons] at member
    obtain rfl | later := member
    · simp [byteLength]
    · have h := ih (scalars + 1) (bytes + scalar.bytes) later
      have positive := (boundary_counts_are_ordered _ _ _ _ later).1
      have step : boundary.scalars - scalars = boundary.scalars - (scalars + 1) + 1 := by omega
      rw [step, List.take_succ_cons, byteLength]
      omega

private theorem boundary_order (source : List Scalar) (scalars bytes : Nat) :
    (boundaries scalars bytes source).Pairwise (fun left right => left.scalars < right.scalars) := by
  induction source generalizing scalars bytes with
  | nil => simp [boundaries]
  | cons scalar rest ih =>
    rw [boundaries, List.pairwise_cons]
    exact ⟨fun right member => (boundary_counts_are_ordered _ _ _ _ member).1, ih _ _⟩

private def afterFloor (floor : Nat) (boundary : Boundary) : Bool :=
  boundary.punctuation && decide (floor ≤ boundary.bytes)

def preferred (source : List Scalar) : Option Boundary :=
  ((boundaries 0 0 source).filter (afterFloor (byteLength source * 3 / 4))).getLast?

theorem preferred_punctuation_stays_in_the_last_quarter (source : List Scalar)
    {boundary : Boundary} (selected : preferred source = some boundary) :
    boundary ∈ boundaries 0 0 source ∧ boundary.punctuation = true ∧
      byteLength source * 3 / 4 ≤ boundary.bytes := by
  have found := List.mem_of_getLast? selected
  simpa [afterFloor] using (List.mem_filter.mp found)

theorem preferred_punctuation_is_the_latest_eligible (source : List Scalar)
    {boundary candidate : Boundary} (selected : preferred source = some boundary)
    (member : candidate ∈ boundaries 0 0 source) (punctuation : candidate.punctuation = true)
    (reached : byteLength source * 3 / 4 ≤ candidate.bytes) : candidate.scalars ≤ boundary.scalars := by
  let candidates := (boundaries 0 0 source).filter (afterFloor (byteLength source * 3 / 4))
  have eligible : candidate ∈ candidates := by
    simp [candidates, afterFloor, member, punctuation, reached]
  obtain ⟨earlier, all⟩ := List.getLast?_eq_some_iff.mp selected
  have ordered : candidates.Pairwise (fun left right => left.scalars < right.scalars) :=
    (boundary_order source 0 0).sublist List.filter_sublist
  change candidates = earlier ++ [boundary] at all
  rw [all] at eligible ordered
  obtain before | last := List.mem_append.mp eligible
  · have less := (List.pairwise_append.mp ordered).2.2 candidate before boundary (by simp)
    omega
  · have same : candidate = boundary := by simpa using last
    exact same ▸ Nat.le_refl _

def cut (budget : Nat) (source : List Scalar) : Nat :=
  let hard := fit budget source
  if budget < byteLength source then
    ((preferred (source.take hard)).map Boundary.scalars).getD hard
  else hard

theorem cut_does_not_pass_the_fitted_prefix (budget : Nat) (source : List Scalar) :
    cut budget source ≤ fit budget source := by
  by_cases needsSplit : budget < byteLength source
  · cases h : preferred (source.take (fit budget source)) with
    | none => simp [cut, needsSplit, h]
    | some boundary =>
      have limit := (boundary_counts_are_ordered _ _ _ _
        (preferred_punctuation_stays_in_the_last_quarter _ h).1).2
      have capped : boundary.scalars ≤ fit budget source := by simp at limit; omega
      simpa [cut, needsSplit, h] using capped
  · simp [cut, needsSplit]

theorem cut_is_positive (budget : Nat) (source : List Scalar) (enough : 4 ≤ budget)
    (nonempty : source ≠ []) : 0 < cut budget source := by
  have positive : 0 < fit budget source := by
    cases source with
    | nil => contradiction
    | cons scalar rest =>
      have canFit : scalar.bytes ≤ budget := by
        have h := scalar.widthMinusOne.isLt
        simp only [Scalar.bytes]
        omega
      simp [fit, canFit]
  by_cases needsSplit : budget < byteLength source
  · cases h : preferred (source.take (fit budget source)) with
    | none => simpa [cut, needsSplit, h] using positive
    | some boundary =>
      have boundaryPos := (boundary_counts_are_ordered _ _ _ _
        (preferred_punctuation_stays_in_the_last_quarter _ h).1).1
      simpa [cut, needsSplit, h] using boundaryPos
  · simpa [cut, needsSplit] using positive

private theorem byteLength_append (first rest : List Scalar) :
    byteLength (first ++ rest) = byteLength first + byteLength rest := by
  induction first with
  | nil => simp [byteLength]
  | cons scalar first ih => simp [byteLength, ih, Nat.add_assoc]

theorem cut_respects_the_byte_budget (budget : Nat) (source : List Scalar) :
    byteLength (source.take (cut budget source)) ≤ budget := by
  obtain ⟨_, maxBytes⟩ := fitted_prefix source budget
  have split := congrArg byteLength (List.take_append_drop (cut budget source)
    (source.take (fit budget source)))
  rw [byteLength_append, List.take_take,
    Nat.min_eq_left (cut_does_not_pass_the_fitted_prefix budget source)] at split
  omega

def scanFrom (budget : Nat) : Nat → List Scalar → List (List Scalar)
  | 0, _ | _, [] => []
  | fuel + 1, scalar :: rest =>
    let source := scalar :: rest
    let count := cut budget source
    source.take count :: scanFrom budget fuel (source.drop count)

def scan (budget : Nat) (source : List Scalar) : List (List Scalar) :=
  scanFrom budget source.length source

theorem scan_covers_the_source_once (budget fuel : Nat) (source : List Scalar)
    (enough : 4 ≤ budget) (fuelBound : source.length ≤ fuel) :
    (scanFrom budget fuel source).flatten = source ∧
      ∀ chunk ∈ scanFrom budget fuel source, chunk ≠ [] ∧ byteLength chunk ≤ budget := by
  induction fuel generalizing source with
  | zero =>
    have empty : source = [] := List.length_eq_zero_iff.mp (by omega)
    simp [empty, scanFrom]
  | succ fuel ih =>
    cases source with
    | nil => simp [scanFrom]
    | cons scalar rest =>
      let source := scalar :: rest
      let count := cut budget source
      have positive : 0 < count := cut_is_positive _ _ enough (by simp [source])
      obtain ⟨flattenRest, validRest⟩ := ih (source.drop count) (by
        simp at fuelBound
        simp [source, List.length_drop]
        omega)
      constructor
      · change source.take count ++ (scanFrom budget fuel (source.drop count)).flatten = source
        rw [flattenRest, List.take_append_drop]
      · intro chunk member
        change chunk ∈ source.take count :: scanFrom budget fuel (source.drop count) at member
        obtain rfl | inRest := List.mem_cons.mp member
        · refine ⟨?_, cut_respects_the_byte_budget _ _⟩
          cases hc : count with
          | zero => omega
          | succ n => simp [source]
        · exact validRest chunk inRest

structure Chapter where
  number : Int
  content : List Scalar

def contiguous (next : Int) : List Chapter → Bool
  | [] => true
  | chapter :: rest => decide (chapter.number = next) && !chapter.content.isEmpty &&
      contiguous (next + 1) rest

def chaptersValid (chapters : List Chapter) : Bool := !chapters.isEmpty && contiguous 1 chapters

theorem valid_chapters_start_at_one_and_are_nonempty (chapters : List Chapter)
    (valid : chaptersValid chapters = true) :
    chapters ≠ [] ∧ ∀ (index : Nat) (chapter : Chapter), chapters[index]? = some chapter →
      chapter.number = Int.ofNat index + 1 ∧ chapter.content ≠ [] := by
  have sequence : ∀ (rows : List Chapter) (next : Int) (index : Nat) (chapter : Chapter),
      contiguous next rows = true → rows[index]? = some chapter →
      chapter.number = Int.ofNat index + next ∧ chapter.content ≠ [] := by
    intro rows
    induction rows with
    | nil => simp
    | cons first rows ih =>
      intro next index chapter okay hit
      simp [contiguous] at okay
      cases index with
      | zero =>
        simp at hit
        subst chapter
        simpa using okay.1
      | succ index =>
        have found := ih (next + 1) index chapter okay.2 (by simpa using hit)
        have cast : Int.ofNat (index + 1) = Int.ofNat index + 1 := rfl
        exact ⟨by rw [cast]; omega, found.2⟩
  simp [chaptersValid] at valid
  exact ⟨valid.1, fun index chapter hit => sequence chapters 1 index chapter valid.2 hit⟩

def flagFinal : List α → List (α × Bool)
  | [] => []
  | [last] => [(last, true)]
  | first :: second :: rest => (first, false) :: flagFinal (second :: rest)

theorem final_flag_marks_only_the_last (chunks : List α) :
    flagFinal chunks = chunks.dropLast.map (fun chunk => (chunk, false)) ++
      chunks.getLast?.toList.map (fun chunk => (chunk, true)) := by
  induction chunks with
  | nil => rfl
  | cons first rest ih => cases rest <;> simp [flagFinal, ih]

structure Chunk where
  chapter : Int
  index : Nat
  content : List Scalar
  deriving DecidableEq

def chapterChunks (budget : Nat) (chapter : Chapter) : List Chunk :=
  ((scan budget chapter.content).zipIdx).map fun (content, index) => ⟨chapter.number, index, content⟩

def scanPlan (budget : Nat) (chapters : List Chapter) : Option (List (Chunk × Bool)) :=
  if chaptersValid chapters then some (flagFinal (chapters.flatMap (chapterChunks budget))) else none

theorem accepted_plan_keeps_order_and_flags_only_the_final_chunk (budget : Nat)
    (chapters : List Chapter) (plan : List (Chunk × Bool))
    (selected : scanPlan budget chapters = some plan) :
    let chunks := chapters.flatMap (chapterChunks budget)
    plan = chunks.dropLast.map (fun chunk => (chunk, false)) ++
      chunks.getLast?.toList.map (fun chunk => (chunk, true)) := by
  simp [scanPlan] at selected
  rw [← selected.2, final_flag_marks_only_the_last]

private theorem chapter_chunks_contents (budget : Nat) (chapter : Chapter) :
    (chapterChunks budget chapter).map Chunk.content = scan budget chapter.content := by
  rw [chapterChunks, List.map_map]
  change ((scan budget chapter.content).zipIdx).map Prod.fst = scan budget chapter.content
  exact List.zipIdx_map_fst _ _

private theorem flags_preserve_contents_and_count (chunks : List α) :
    (flagFinal chunks).map Prod.fst = chunks ∧
      (flagFinal chunks).countP Prod.snd = if chunks.isEmpty then 0 else 1 := by
  induction chunks with
  | nil => simp [flagFinal]
  | cons first rest ih => cases rest <;> simp [flagFinal, ih]

theorem accepted_plan_covers_input_and_marks_one_final_chunk
    (budget : Nat) (chapters : List Chapter) (plan : List (Chunk × Bool))
    (enough : 4 ≤ budget) (accepted : scanPlan budget chapters = some plan) :
    (plan.map (fun entry => entry.1.content)).flatten = (chapters.map Chapter.content).flatten ∧
      plan.countP Prod.snd = 1 ∧
      ∀ entry ∈ plan, entry.1.content ≠ [] ∧ byteLength entry.1.content ≤ budget := by
  let chunks := chapters.flatMap (chapterChunks budget)
  have covered (input : List Chapter) :
      ((input.flatMap (chapterChunks budget)).map Chunk.content).flatten =
        (input.map Chapter.content).flatten := by
    induction input with
    | nil => rfl
    | cons chapter rest ih =>
      have scanned := (scan_covers_the_source_once budget chapter.content.length
        chapter.content enough (Nat.le_refl _)).1
      simp [chapter_chunks_contents, scan, scanned, ih]
  have joined : (chunks.map Chunk.content).flatten = (chapters.map Chapter.content).flatten :=
    covered chapters
  simp [scanPlan] at accepted
  obtain ⟨valid, equality⟩ := accepted
  have inputNotEmpty : (chapters.map Chapter.content).flatten ≠ [] := by
    have shape := valid_chapters_start_at_one_and_are_nonempty chapters valid
    cases chapters with
    | nil => contradiction
    | cons chapter rest =>
      have firstNotEmpty := (shape.2 0 chapter (by simp)).2
      simp [firstNotEmpty]
  have chunksNotEmpty : chunks ≠ [] := by
    intro empty
    exact inputNotEmpty (by simpa [empty] using joined.symm)
  have ⟨projection, count⟩ := flags_preserve_contents_and_count chunks
  subst plan
  refine ⟨?_, ?_, ?_⟩
  · change ((flagFinal chunks).map (Chunk.content ∘ Prod.fst)).flatten = _
    rw [← List.map_map, projection, joined]
  · simpa [chunksNotEmpty] using count
  · intro entry member
    have present : entry.1 ∈ chunks :=
      projection ▸ List.mem_map_of_mem member
    obtain ⟨chapter, _, belongs⟩ := List.mem_flatMap.mp present
    have inScan : entry.1.content ∈ scan budget chapter.content := by
      rw [← chapter_chunks_contents]
      exact List.mem_map_of_mem belongs
    exact (scan_covers_the_source_once budget chapter.content.length chapter.content
      enough (Nat.le_refl _)).2 _ inScan

private def dot : Scalar := ⟨0, true⟩
private def ascii : Scalar := ⟨0, false⟩
private def han : Scalar := ⟨2, false⟩
private def wide : Scalar := ⟨3, false⟩

theorem punctuation_at_floor_is_selected : scan 8 [wide, ascii, dot, ascii, ascii, wide] =
    [[wide, ascii, dot], [ascii, ascii, wide]] := by decide

example : cut 5 [han, han, ascii] = 1 ∧ cut 8 [wide, ascii, dot, ascii, ascii] = 5 := by decide

example : chaptersValid [⟨1, [han]⟩, ⟨2, [wide]⟩] = true ∧
    chaptersValid [⟨1, [han]⟩, ⟨3, [wide]⟩] = false ∧
    chaptersValid [⟨1, []⟩] = false ∧
    flagFinal [[han], [wide]] = [([han], false), ([wide], true)] := by decide

-- A complete scan supplies every tagged value once. A position sort of
-- distinct positions must produce this strict order.
theorem restore_scan_order {α : Type} (source delivery sorted : List (Nat × α))
    (complete : delivery.Perm source) (reordered : sorted.Perm delivery)
    (sourceOrder : source.Pairwise (fun a b => a.1 < b.1))
    (sortedOrder : sorted.Pairwise (fun a b => a.1 < b.1)) : sorted = source := by
  apply List.Perm.eq_of_pairwise (le := fun a b => a.1 < b.1) _ sortedOrder sourceOrder
    (reordered.trans complete)
  intro a b _ _ forward backward
  omega

-- The chapter-only comparator cannot restore two positions in one chapter.
example :
    ([(1, 1), (1, 0), (1, 2)] : List (Nat × Nat)).mergeSort
      (fun a b => a.1 ≤ b.1) ≠ [(1, 0), (1, 1), (1, 2)] := by
  rw [List.mergeSort_of_pairwise]
  · decide
  · decide

end CanonScan
