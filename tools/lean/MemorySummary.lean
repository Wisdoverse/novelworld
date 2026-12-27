import Init

namespace NovelWorld.MemorySummary

structure Scalar where
  utf8 : List UInt8
  deriving DecidableEq, Repr

def encode (chars : List Scalar) : List UInt8 := chars.flatMap Scalar.utf8

structure Slice where
  bytes : List UInt8
  scalarCount : Nat
  deriving DecidableEq, Repr

def copyBody (quota : Nat) (chars : List Scalar) : Slice :=
  let kept := chars.take quota
  ⟨encode kept, kept.length⟩

def byteEndpoint (quota : Nat) (chars : List Scalar) : Nat :=
  (encode chars).length - (encode (chars.drop quota)).length

def borrowBody (quota : Nat) (chars : List Scalar) : Slice :=
  ⟨(encode chars).take (byteEndpoint quota chars), chars.length - (chars.drop quota).length⟩

theorem encode_split (quota : Nat) (chars : List Scalar) :
    encode chars = encode (chars.take quota) ++ encode (chars.drop quota) := by
  have split := congrArg encode (List.take_append_drop quota chars)
  simpa only [encode, List.flatMap_append] using split.symm

theorem byte_endpoint_exact (quota : Nat) (chars : List Scalar) :
    byteEndpoint quota chars = (encode (chars.take quota)).length := by
  unfold byteEndpoint
  have split := congrArg List.length (encode_split quota chars)
  simp only [List.length_append] at split
  omega

theorem copy_borrow_equal (quota : Nat) (chars : List Scalar) :
    copyBody quota chars = borrowBody quota chars := by
  unfold copyBody borrowBody
  rw [byte_endpoint_exact]
  have cut : (encode chars).take (encode (chars.take quota)).length = encode (chars.take quota) := by
    rw [encode_split quota chars]
    exact List.take_left
  rw [cut]
  congr 1
  simp
  omega

theorem scalar_boundary_progress (chars : List Scalar) (index : Nat)
    (bytesPositive : ∀ scalar ∈ chars, 0 < scalar.utf8.length)
    (inBounds : index < chars.length) :
    (encode (chars.take index)).length < (encode (chars.take (index + 1))).length := by
  induction chars generalizing index with
  | nil => simp at inBounds
  | cons scalar rest ih =>
    cases index with
    | zero => simpa [encode] using bytesPositive scalar List.mem_cons_self
    | succ index =>
      simp only [List.take_succ_cons, encode, List.flatMap_cons, List.length_append]
      exact Nat.add_lt_add_left (ih index
        (fun s h => bytesPositive s (List.mem_cons_of_mem _ h)) (by simpa using inBounds)) _

structure Line where
  header : List Scalar
  content : List Scalar
  deriving DecidableEq, Repr

structure SelectedLine where
  input : Line
  bytes : List UInt8
  scalarCount : Nat

def separator (hasNewer : Bool) : Nat := if hasNewer then 1 else 0

def prefixCharge (hasNewer : Bool) (line : Line) : Nat := line.header.length + separator hasNewer

def select (body : Nat → List Scalar → Slice) (remaining : Nat) (hasNewer : Bool) :
    List Line → List SelectedLine
  | [] => []
  | next :: older =>
    let overhead := prefixCharge hasNewer next
    if overhead < remaining then
      let used := body (remaining - overhead) next.content
      ⟨next, encode next.header ++ used.bytes, next.header.length + used.scalarCount⟩ ::
        select body (remaining - (overhead + used.scalarCount)) true older
    else []

def chronologicalBytes (selected : List SelectedLine) : List UInt8 :=
  List.intercalate [10] (selected.reverse.map SelectedLine.bytes)

def summaryInput (body : Nat → List Scalar → Slice) (budget : Nat) (ordered : List Line) : List UInt8 :=
  chronologicalBytes (select body budget false ordered.reverse)

theorem summary_copy_borrow_equal (budget : Nat) (ordered : List Line) :
    summaryInput copyBody budget ordered = summaryInput borrowBody budget ordered := by
  have same : copyBody = borrowBody := funext fun quota => funext (copy_borrow_equal quota)
  rw [same]

theorem strict_prefix_boundary (body : Nat → List Scalar → Slice) (remaining : Nat)
    (hasNewer : Bool) (message : Line) (older : List Line) :
    select body remaining hasNewer (message :: older) = [] ↔
      remaining ≤ prefixCharge hasNewer message := by
  by_cases fits : prefixCharge hasNewer message < remaining
  · simp only [select, ite_eq_left fits, List.cons_ne_nil, false_iff]
    exact Nat.not_le_of_lt fits
  · simp [select, fits, Nat.le_of_not_gt fits]

def charged (hasNewer : Bool) : List SelectedLine → Nat
  | [] => 0
  | next :: older => next.scalarCount + separator hasNewer + charged true older

theorem separator_accounting (hasNewer : Bool) (lines : List SelectedLine) :
    charged hasNewer lines = (lines.map SelectedLine.scalarCount).sum +
      (if hasNewer then lines.length else lines.length - 1) := by
  induction lines generalizing hasNewer with
  | nil => cases hasNewer <;> rfl
  | cons line rest ih =>
    have tail := ih true
    cases hasNewer <;> simp [charged, separator, tail] <;> omega

theorem selection_budget (body : Nat → List Scalar → Slice)
    (bounded : ∀ limit chars, (body limit chars).scalarCount ≤ limit)
    (remaining : Nat) (hasNewer : Bool) (newestFirst : List Line) :
    charged hasNewer (select body remaining hasNewer newestFirst) ≤ remaining := by
  induction newestFirst generalizing remaining hasNewer with
  | nil => simp [select, charged]
  | cons line rest ih =>
    by_cases fits : prefixCharge hasNewer line < remaining
    · simp only [select, ite_eq_left fits, charged]
      have bodyFits := bounded (remaining - prefixCharge hasNewer line) line.content
      have tailFits := ih (remaining - (prefixCharge hasNewer line +
        (body (remaining - prefixCharge hasNewer line) line.content).scalarCount)) true
      unfold prefixCharge at bodyFits tailFits fits ⊢
      omega
    · simp [select, fits, charged]

theorem borrowed_summary_budget (budget : Nat) (ordered : List Line) :
    charged false (select borrowBody budget false ordered.reverse) ≤ budget := by
  apply selection_budget
  intro limit chars
  rw [← copy_borrow_equal]
  simpa [copyBody] using (Nat.min_le_left limit chars.length)

theorem selected_prefix (body : Nat → List Scalar → Slice)
    (remaining : Nat) (hasNewer : Bool) (newestFirst : List Line) :
    let selected := select body remaining hasNewer newestFirst
    selected.map SelectedLine.input = newestFirst.take selected.length := by
  induction newestFirst generalizing remaining hasNewer with
  | nil => rfl
  | cons line rest ih =>
    by_cases fits : prefixCharge hasNewer line < remaining
    · simp [select, fits, ih]
    · simp [select, fits]

theorem chronological_suffix (body : Nat → List Scalar → Slice)
    (budget : Nat) (ordered : List Line) :
    ∃ older, older ++ ((select body budget false ordered.reverse).reverse.map SelectedLine.input) =
      ordered := by
  let selected := select body budget false ordered.reverse
  have kept := selected_prefix body budget false ordered.reverse
  refine ⟨(ordered.reverse.drop selected.length).reverse, ?_⟩
  change _ ++ (selected.reverse.map SelectedLine.input) = ordered
  rw [List.map_reverse, kept, ← List.reverse_append, List.take_append_drop, List.reverse_reverse]

def selectedChars (line : SelectedLine) : List Scalar :=
  line.input.header ++ line.input.content.take (line.scalarCount - line.input.header.length)

theorem copied_line_exact (remaining : Nat) (hasNewer : Bool) (newestFirst : List Line) :
    ∀ line ∈ select copyBody remaining hasNewer newestFirst,
      line.bytes = encode (selectedChars line) ∧ line.scalarCount = (selectedChars line).length := by
  induction newestFirst generalizing remaining hasNewer with
  | nil => simp [select]
  | cons item rest ih =>
    by_cases valid : prefixCharge hasNewer item < remaining
    · simp only [select, ite_eq_left valid, List.mem_cons]
      intro line chosen
      rcases chosen with current | earlier
      · subst line
        simp [selectedChars, copyBody, encode, ← List.take_eq_take_min]
      · exact ih _ true _ earlier
    · simp [select, valid]

def lineFeed : Scalar := ⟨[10]⟩

private theorem joined_bytes_exact (chunks : List (List Scalar)) :
    encode ([lineFeed].intercalate chunks) = [10].intercalate (chunks.map encode) := by
  induction chunks with
  | nil => rfl
  | cons first later ih =>
    cases later with
    | nil => simp
    | cons next rest =>
      simp only [List.intercalate_cons_cons, List.map_cons]
      have appendEncoding (a b : List Scalar) : encode (a ++ b) = encode a ++ encode b := by
        simp [encode]
      rw [appendEncoding, appendEncoding, ih]
      rfl

private theorem joined_scalar_count (chunks : List (List Scalar)) :
    ([lineFeed].intercalate chunks).length = (chunks.map List.length).sum + (chunks.length - 1) := by
  induction chunks with
  | nil => rfl
  | cons first later ih =>
    cases later with
    | nil => simp
    | cons next rest =>
      simp only [List.intercalate_cons_cons, List.length_append, List.length_cons,
        List.length_nil, List.map_cons, List.sum_cons]
      simp only [List.map_cons, List.sum_cons, List.length_cons] at ih
      omega

theorem summary_as_bounded_scalars (budget : Nat) (ordered : List Line) :
    let chars := [lineFeed].intercalate
      ((select copyBody budget false ordered.reverse).reverse.map selectedChars)
    summaryInput borrowBody budget ordered = encode chars ∧ chars.length ≤ budget := by
  let selected := select copyBody budget false ordered.reverse
  let chunks := selected.reverse.map selectedChars
  change summaryInput borrowBody budget ordered = encode ([lineFeed].intercalate chunks) ∧
    ([lineFeed].intercalate chunks).length ≤ budget
  have faithful (line : SelectedLine) (member : line ∈ selected.reverse) :
      line.bytes = encode (selectedChars line) ∧ line.scalarCount = (selectedChars line).length :=
    copied_line_exact _ _ _ line (List.mem_reverse.mp member)
  have bytes : chunks.map encode = selected.reverse.map SelectedLine.bytes := by
    simp only [chunks, List.map_map]
    exact List.map_congr_left (fun a h => (faithful a h).1.symm)
  have sizes : chunks.map List.length = selected.reverse.map SelectedLine.scalarCount := by
    simp only [chunks, List.map_map]
    exact List.map_congr_left (fun a h => (faithful a h).2.symm)
  constructor
  · rw [← summary_copy_borrow_equal, joined_bytes_exact, bytes]
    rfl
  · rw [joined_scalar_count, sizes]
    have budgetProof := selection_budget copyBody
      (fun quota chars => by simpa [copyBody] using (Nat.min_le_left quota chars.length))
      budget false ordered.reverse
    change charged false selected ≤ budget at budgetProof
    rw [separator_accounting] at budgetProof
    simpa [chunks, List.map_reverse, List.sum_reverse] using budgetProof

def é : Scalar := ⟨[195, 169]⟩
def compass : Scalar := ⟨[240, 159, 167, 173]⟩
def ascii (byte : UInt8) : Scalar := ⟨[byte]⟩

example : byteEndpoint 1 [é, compass] = 2 := by decide
example : (borrowBody 2 [é, compass, ascii 65]).bytes = [195, 169, 240, 159, 167, 173] := by decide
example : (borrowBody 1 [compass, ascii 65]).bytes = [240, 159, 167, 173] := by decide

def smallWindow : List Line := [⟨[ascii 65], [ascii 67]⟩, ⟨[ascii 66], []⟩]

example : summaryInput borrowBody 3 smallWindow = [66] := by decide
example : summaryInput borrowBody 4 smallWindow = [65, 67, 10, 66] := by decide
example : summaryInput borrowBody 2 [⟨[ascii 65], []⟩] = [65] := by decide

end NovelWorld.MemorySummary
