import Init

namespace PartsBlocks

inductive RenderedByte where
  | label (chapter : Int) | source | separator

def blockLimit : Nat := 24_000

structure Part where
  chapter : Int
  decimalBytesMinusOne : Fin 11
  sourceBytes : Nat
  deriving DecidableEq

def Part.header (part : Part) : Nat := 10 + (part.decimalBytesMinusOne.val + 1)

def Part.cost (part : Part) : Nat := part.header + part.sourceBytes

def Part.payloadBudget (part : Part) : Nat := blockLimit - part.header

def renderPart (part : Part) : List RenderedByte :=
  List.replicate part.header (.label part.chapter) ++ List.replicate part.sourceBytes .source

def render : List Part → List RenderedByte
  | [] => []
  | [last] => renderPart last
  | first :: second :: rest =>
    renderPart first ++ [.separator, .separator] ++ render (second :: rest)

def renderedBytes : List Part → Nat
  | [] => 0
  | [last] => last.cost
  | first :: second :: rest => first.cost + 2 + renderedBytes (second :: rest)

theorem rendered_length_charges_every_header_and_separator (parts : List Part) :
    (render parts).length = renderedBytes parts := by
  induction parts with
  | nil => rfl
  | cons first rest ih => cases rest <;> simp [render, renderPart, renderedBytes, Part.cost, ih] <;> omega

theorem i32_chapter_label_has_room (part : Part) :
    11 ≤ part.header ∧ part.header ≤ 21 ∧ 23_979 ≤ part.payloadBudget := by
  have digits := part.decimalBytesMinusOne.isLt
  simp only [Part.header, Part.payloadBudget, blockLimit]
  omega

theorem a_fitted_part_includes_the_entire_header (part : Part)
    (fits : part.sourceBytes ≤ part.payloadBudget) :
    part.cost ≤ blockLimit ∧ (renderPart part).length = part.header + part.sourceBytes := by
  have size := (i32_chapter_label_has_room part).2.1
  simp only [Part.payloadBudget, blockLimit] at fits
  exact ⟨by simp only [Part.cost, blockLimit]; omega, by simp [renderPart]⟩

private theorem current_bytes_are_zero_only_for_empty (parts : List Part) :
    renderedBytes parts = 0 ↔ parts = [] := by
  cases parts with
  | nil => simp [renderedBytes]
  | cons first rest =>
    have head := (i32_chapter_label_has_room first).1
    cases rest <;> simp only [renderedBytes, Part.cost, List.cons_ne_nil, iff_false] <;> omega

private theorem append_part_cost (pending : List Part) (next : Part) :
    renderedBytes (pending ++ [next]) =
      if pending.isEmpty then next.cost else renderedBytes pending + next.cost + 2 := by
  induction pending with
  | nil => rfl
  | cons first rest ih =>
    cases rest with
    | nil => simp [renderedBytes]; omega
    | cons second tail =>
      have later : renderedBytes ((second :: tail) ++ [next]) =
          renderedBytes (second :: tail) + next.cost + 2 := by simpa using ih
      change first.cost + 2 + renderedBytes ((second :: tail) ++ [next]) =
        renderedBytes (first :: second :: tail) + next.cost + 2
      rw [later, renderedBytes]
      omega

def startsChunk (used : Nat) (part : Part) : Bool :=
  decide (used = 0 ∨ blockLimit < used + part.cost + 2)

def countFrom (used : Nat) : List Part → Nat
  | [] => 0
  | first :: rest =>
    if startsChunk used first then 1 + countFrom first.cost rest
    else countFrom (used + first.cost + 2) rest

def buildFrom (pending : List Part) : List Part → List (List Part)
  | [] => if pending.isEmpty then [] else [pending]
  | first :: rest =>
    if startsChunk (renderedBytes pending) first then
      if pending.isEmpty then buildFrom [first] rest else pending :: buildFrom [first] rest
    else buildFrom (pending ++ [first]) rest

def countChunks (parts : List Part) : Nat := countFrom 0 parts

def buildChunks (parts : List Part) : List (List Part) := buildFrom [] parts

theorem counting_matches_the_constructed_chunks (pending parts : List Part) :
    (buildFrom pending parts).length = countFrom (renderedBytes pending) parts +
      (if pending.isEmpty then 0 else 1) := by
  induction parts generalizing pending with
  | nil => cases pending <;> simp [buildFrom, countFrom]
  | cons first rest ih =>
    cases empty : pending.isEmpty with
    | true =>
      have nil : pending = [] := List.isEmpty_iff.mp empty
      subst pending
      simp [buildFrom, countFrom, renderedBytes, startsChunk, ih, Nat.add_comm]
    | false =>
      by_cases boundary : startsChunk (renderedBytes pending) first
      · simp [buildFrom, countFrom, empty, boundary, ih, renderedBytes, Nat.add_comm]
      · have tail : (pending ++ [first]).isEmpty = false := by simp
        simp [buildFrom, countFrom, empty, boundary, ih, append_part_cost, tail]

theorem constructing_chunks_keeps_parts_in_order (pending parts : List Part) :
    (buildFrom pending parts).flatten = pending ++ parts := by
  induction parts generalizing pending with
  | nil => cases pending <;> simp [buildFrom]
  | cons first rest ih =>
    by_cases start : startsChunk (renderedBytes pending) first
    · cases pending <;> simp [buildFrom, start, ih]
    · simp [buildFrom, start, ih, List.append_assoc]

theorem constructed_blocks_fit_the_rendered_limit (pending parts : List Part)
    (pendingFits : renderedBytes pending ≤ blockLimit)
    (partsFit : ∀ part ∈ parts, part.sourceBytes ≤ part.payloadBudget) :
    ∀ chunk ∈ buildFrom pending parts, chunk ≠ [] ∧ (render chunk).length ≤ blockLimit := by
  induction parts generalizing pending with
  | nil =>
    intro chunk member
    cases pending with
    | nil => simp [buildFrom] at member
    | cons first rest =>
      simp [buildFrom] at member
      subst chunk
      simpa [rendered_length_charges_every_header_and_separator] using pendingFits
  | cons first rest ih =>
    have size := (a_fitted_part_includes_the_entire_header first (partsFit first (by simp))).1
    have restFit : ∀ part ∈ rest, part.sourceBytes ≤ part.payloadBudget :=
      fun part member => partsFit part (List.mem_cons_of_mem _ member)
    by_cases start : startsChunk (renderedBytes pending) first
    · intro chunk member
      cases pending with
      | nil =>
        simp [buildFrom, start] at member
        exact ih [first] size restFit chunk member
      | cons head tail =>
        simp [buildFrom, start] at member
        obtain rfl | inRest := member
        · simpa [rendered_length_charges_every_header_and_separator] using pendingFits
        · exact ih [first] size restFit chunk inRest
    · intro chunk member
      simp [buildFrom, start] at member
      have bytesFit : renderedBytes pending + first.cost + 2 ≤ blockLimit := by
        simp [startsChunk] at start
        exact start.2
      have combined : renderedBytes (pending ++ [first]) ≤ blockLimit := by
        rw [append_part_cost]
        split <;> assumption
      exact ih (pending ++ [first]) combined restFit chunk member

theorem block_plan_matches_count_preserves_input_and_fits (parts : List Part)
    (partsFit : ∀ part ∈ parts, part.sourceBytes ≤ part.payloadBudget) :
    (buildChunks parts).length = countChunks parts ∧ (buildChunks parts).flatten = parts ∧
      ∀ chunk ∈ buildChunks parts, chunk ≠ [] ∧ (render chunk).length ≤ blockLimit := by
  refine ⟨?_, ?_, constructed_blocks_fit_the_rendered_limit [] parts (by decide) partsFit⟩
  · simpa [buildChunks, countChunks, renderedBytes] using counting_matches_the_constructed_chunks [] parts
  · simpa [buildChunks] using constructing_chunks_keeps_parts_in_order [] parts

def splitMultipleParts (parts : List Part) : Option (List Part × List Part) :=
  if 1 < parts.length then
    some (parts.take (parts.length / 2), parts.drop (parts.length / 2))
  else none

theorem multiple_part_retry_keeps_order_and_both_halves {parts left right : List Part}
    (found : splitMultipleParts parts = some (left, right)) :
    left ++ right = parts ∧ left ≠ [] ∧ right ≠ [] := by
  simp [splitMultipleParts] at found
  obtain ⟨shape, rfl, rfl⟩ := found
  have halfPositive : 0 < parts.length / 2 := by omega
  have halfBeforeEnd : parts.length / 2 < parts.length := by omega
  refine ⟨List.take_append_drop _ _, ?_, ?_⟩
  · intro empty
    have len := congrArg List.length empty
    simp [List.length_take, Nat.min_eq_left (Nat.le_of_lt halfBeforeEnd)] at len
    omega
  · intro empty
    have len : (parts.drop (parts.length / 2)).length = 0 := congrArg List.length empty
    rw [List.length_drop] at len
    omega

private theorem rendered_nonempty_append (left right : List Part)
    (hasLeft : left ≠ []) (hasRight : right ≠ []) :
    renderedBytes (left ++ right) = renderedBytes left + renderedBytes right + 2 := by
  induction left with
  | nil => contradiction
  | cons first tail ih =>
    cases tail with
    | nil =>
      cases right with
      | nil => contradiction
      | cons second rest => simp [renderedBytes]; omega
    | cons second rest =>
      have later := ih (by simp)
      change first.cost + 2 + renderedBytes ((second :: rest) ++ right) =
        renderedBytes (first :: second :: rest) + renderedBytes right + 2
      rw [later, renderedBytes]
      omega

theorem multiple_part_retry_does_not_increase_either_rendered_size
    {parts left right : List Part} (found : splitMultipleParts parts = some (left, right)) :
    (render left).length ≤ (render parts).length ∧ (render right).length ≤ (render parts).length := by
  obtain ⟨same, hasLeft, hasRight⟩ := multiple_part_retry_keeps_order_and_both_halves found
  have loaded := rendered_nonempty_append left right hasLeft hasRight
  rw [same] at loaded
  simp only [rendered_length_charges_every_header_and_separator]
  omega

private def exactFit : Part := ⟨7, 0, 23_976⟩
private def oneOver : Part := ⟨7, 0, 23_977⟩
private def emptyChapter : Part := ⟨8, 0, 0⟩

example : countChunks [exactFit, emptyChapter] = 1 ∧
    buildChunks [exactFit, emptyChapter] = [[exactFit, emptyChapter]] ∧
    renderedBytes [exactFit, emptyChapter] = blockLimit := by decide

theorem one_more_byte_includes_the_separator_and_starts_a_new_block :
    countChunks [oneOver, emptyChapter] = 2 ∧
      buildChunks [oneOver, emptyChapter] = [[oneOver], [emptyChapter]] := by decide

example : renderedBytes [emptyChapter] = 11 ∧
    splitMultipleParts [emptyChapter, exactFit, oneOver] = some ([emptyChapter], [exactFit, oneOver]) := by decide

end PartsBlocks
