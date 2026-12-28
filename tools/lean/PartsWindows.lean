import Init

namespace PartsWindows

abbrev Scalar := Fin 4

def width (scalar : Scalar) : Nat := scalar.val + 1

def byteLength : List Scalar → Nat
  | [] => 0
  | scalar :: rest => width scalar + byteLength rest

def floorCount (budget : Nat) : List Scalar → Nat
  | [] => 0
  | scalar :: rest =>
    if width scalar ≤ budget then floorCount (budget - width scalar) rest + 1 else 0

def ceilingCount (target : Nat) : List Scalar → Nat
  | [] => 0
  | scalar :: rest =>
    if target = 0 then 0 else ceilingCount (target - width scalar) rest + 1

private theorem width_bounds (scalar : Scalar) : 1 ≤ width scalar ∧ width scalar ≤ 4 := by
  have := scalar.isLt
  simp only [width]
  omega

private theorem byte_length_append (left right : List Scalar) :
    byteLength (left ++ right) = byteLength left + byteLength right := by
  induction left with
  | nil => simp [byteLength]
  | cons scalar rest ih => simp [byteLength, ih, Nat.add_assoc]

private theorem take_byte_monotone (source : List Scalar) {m n : Nat} (h : m ≤ n) :
    byteLength (source.take m) ≤ byteLength (source.take n) := by
  have parts := congrArg byteLength (List.take_append_drop m (source.take n))
  rw [byte_length_append, List.take_take, Nat.min_eq_left h] at parts
  omega

theorem floor_boundary_is_maximal (source : List Scalar) (budget : Nat) :
    let count := floorCount budget source
    count ≤ source.length ∧ byteLength (source.take count) ≤ budget ∧
      (count < source.length → budget < byteLength (source.take (count + 1))) := by
  induction source generalizing budget with
  | nil => simp [floorCount, byteLength]
  | cons scalar rest ih =>
    by_cases fits : width scalar ≤ budget
    · have h := ih (budget - width scalar)
      simp only [floorCount, ite_eq_left fits, List.length_cons, List.take_succ_cons, byteLength]
      obtain ⟨len, bytes, nextTooLarge⟩ := h
      refine ⟨by omega, by omega, ?_⟩
      intro beforeEnd
      have next := nextTooLarge (by omega)
      omega
    · simp [floorCount, fits, byteLength, Nat.lt_of_not_ge fits]

theorem ceiling_boundary_is_first_and_rounds_at_most_three (source : List Scalar)
    (target : Nat) (inside : target ≤ byteLength source) :
    let count := ceilingCount target source
    count ≤ source.length ∧ target ≤ byteLength (source.take count) ∧
      byteLength (source.take count) ≤ target + 3 ∧
      (0 < count → byteLength (source.take (count - 1)) < target) := by
  induction source generalizing target with
  | nil => simp [ceilingCount, byteLength] at inside ⊢; omega
  | cons scalar rest ih =>
    by_cases zero : target = 0
    · simp [ceilingCount, zero, byteLength]
    · have room : target - width scalar ≤ byteLength rest := by simp [byteLength] at inside; omega
      have result := ih (target - width scalar) room
      have scalarBound := (width_bounds scalar).2
      simp only [ceilingCount, ite_eq_right zero, List.length_cons, List.take_succ_cons, byteLength]
      obtain ⟨len, lower, upper, previous⟩ := result
      have roundedUpper : width scalar + byteLength (rest.take (ceilingCount (target - width scalar) rest))
          ≤ target + 3 := by
        by_cases fits : width scalar ≤ target
        · omega
        · have empty : target - width scalar = 0 := by omega
          cases rest <;> simp [ceilingCount, empty, byteLength] <;> omega
      refine ⟨by omega, by omega, roundedUpper, ?_⟩
      intro _
      simp only [Nat.add_sub_cancel]
      cases hcount : ceilingCount (target - width scalar) rest with
      | zero => simp [byteLength]; omega
      | succ count =>
        have strict := previous (by omega)
        simp [hcount, List.take_succ_cons, byteLength] at strict ⊢
        omega

def overlap (budget : Nat) : Nat := min 256 (budget / 4)

def nextStart (source : List Scalar) (endCount overlapBytes : Nat) : Nat :=
  let first := source.take endCount
  ceilingCount (byteLength first - overlapBytes) first

theorem rounded_overlap_preserves_a_forward_boundary (source : List Scalar)
    (endCount overlapBytes : Nat) (available : overlapBytes < byteLength (source.take endCount)) :
    let endBytes := byteLength (source.take endCount)
    let next := nextStart source endCount overlapBytes
    0 < next ∧ next ≤ endCount ∧
      endBytes - overlapBytes ≤ byteLength (source.take next) ∧
      byteLength (source.take next) ≤ endBytes ∧
      endBytes - byteLength (source.take next) ≤ overlapBytes ∧
      overlapBytes ≤ endBytes - byteLength (source.take next) + 3 := by
  let first := source.take endCount
  let raw := byteLength first - overlapBytes
  let next := ceilingCount raw first
  have info := ceiling_boundary_is_first_and_rounds_at_most_three first raw (Nat.sub_le _ _)
  obtain ⟨bound, lower, upper, _⟩ := info
  have firstLen : first.length ≤ endCount := by simp [first, Nat.min_le_left]
  have within : next ≤ endCount := by omega
  have subprefix : first.take next = source.take next := by
    simp [first, List.take_take, Nat.min_eq_left within]
  rw [subprefix] at lower upper
  have room := take_byte_monotone source within
  change raw ≤ byteLength (source.take next) at lower
  change byteLength (source.take next) ≤ raw + 3 at upper
  change overlapBytes < byteLength first at available
  have positive : 0 < next := by
    by_cases zero : next = 0
    · simp [zero, byteLength] at lower
      simp only [raw] at lower
      omega
    · omega
  change 0 < next ∧ next ≤ endCount ∧ raw ≤ byteLength (source.take next) ∧
    byteLength (source.take next) ≤ byteLength first ∧
      byteLength first - byteLength (source.take next) ≤ overlapBytes ∧
      overlapBytes ≤ byteLength first - byteLength (source.take next) + 3
  change byteLength (source.take next) ≤ byteLength first at room
  exact ⟨positive, within, lower, room, by simp only [raw] at lower; omega,
    by simp only [raw] at upper; omega⟩

private theorem unfinished_floor_is_within_three (source : List Scalar) (budget : Nat)
    (notFinal : floorCount budget source < source.length) :
    budget ≤ byteLength (source.take (floorCount budget source)) + 3 := by
  have ⟨_, _, Next⟩ := floor_boundary_is_maximal source budget
  have over := Next notFinal
  have after := List.take_add_one (l := source) (i := floorCount budget source)
  rw [after, byte_length_append] at over
  have nextWidth : byteLength (source[floorCount budget source]?.toList) ≤ 4 := by
    cases h : source[floorCount budget source]? with
    | none => simp [byteLength]
    | some scalar => simpa [byteLength] using (width_bounds scalar).2
  omega

theorem unfinished_window_advances_and_has_no_gap (source : List Scalar) (budget : Nat)
    (enough : 5 ≤ budget) (notFinal : floorCount budget source < source.length) :
    0 < nextStart source (floorCount budget source) (overlap budget) ∧
      nextStart source (floorCount budget source) (overlap budget) ≤ floorCount budget source := by
  have room := unfinished_floor_is_within_three source budget notFinal
  have quota : overlap budget ≤ budget / 4 := Nat.min_le_right _ _
  have available : overlap budget < byteLength (source.take (floorCount budget source)) := by omega
  have step := rounded_overlap_preserves_a_forward_boundary source (floorCount budget source)
    (overlap budget) available
  exact ⟨step.1, step.2.1⟩

structure Window where
  start : Nat
  finish : Nat
  deriving DecidableEq

def windowsFrom (budget : Nat) : Nat → Nat → List Scalar → List Window
  | 0, _, _ | _, _, [] => []
  | fuel + 1, start, scalar :: rest =>
    let source := scalar :: rest
    let count := floorCount budget source
    let current := ⟨start, start + count⟩
    if count = source.length then [current]
    else
      let next := nextStart source count (overlap budget)
      current :: windowsFrom budget fuel (start + next) (source.drop next)

def scanWindows (budget : Nat) (source : List Scalar) : List Window :=
  if source.isEmpty then [⟨0, 0⟩] else windowsFrom budget source.length 0 source

theorem windows_keep_endpoints_and_cover_every_position (budget fuel start : Nat)
    (source : List Scalar) (enough : 5 ≤ budget) (fuelFits : source.length ≤ fuel)
    (nonempty : source ≠ []) :
    let windows := windowsFrom budget fuel start source
    windows.head?.map Window.start = some start ∧
      windows.getLast?.map Window.finish = some (start + source.length) ∧
      ∀ index, start ≤ index → index < start + source.length →
        ∃ window ∈ windows, window.start ≤ index ∧ index < window.finish := by
  induction fuel generalizing source start with
  | zero => have empty : source = [] := List.length_eq_zero_iff.mp (by omega); contradiction
  | succ fuel ih =>
    cases source with
    | nil => contradiction
    | cons scalar rest =>
      let source := scalar :: rest
      let count := floorCount budget source
      let next := nextStart source count (overlap budget)
      change source.length ≤ fuel + 1 at fuelFits
      change let windows := windowsFrom budget (fuel + 1) start source
        windows.head?.map Window.start = some start ∧
          windows.getLast?.map Window.finish = some (start + source.length) ∧
          ∀ index, start ≤ index → index < start + source.length →
            ∃ window ∈ windows, window.start ≤ index ∧ index < window.finish
      have unfolded : windowsFrom budget (fuel + 1) start source =
          if count = source.length then [⟨start, start + count⟩] else
            ⟨start, start + count⟩ :: windowsFrom budget fuel (start + next) (source.drop next) := rfl
      rw [unfolded]
      by_cases last : count = source.length
      · simp [last]
        intro index low high
        exact ⟨low, high⟩
      · rw [ite_eq_right last]
        have countBound : count ≤ source.length := (floor_boundary_is_maximal source budget).1
        have left : count < source.length := by omega
        have step : 0 < next ∧ next ≤ count := unfinished_window_advances_and_has_no_gap source budget enough left
        have nextBound : next < source.length := by omega
        have shorter : (source.drop next).length ≤ fuel := by simp [List.length_drop]; omega
        have remaining : source.drop next ≠ [] := by simp [List.drop_eq_nil_iff, nextBound]
        obtain ⟨_, finalNext, covered⟩ := ih (start + next) (source.drop next) shorter remaining
        have finalPosition : start + next + (source.drop next).length = start + source.length := by
          simp [List.length_drop]; omega
        refine ⟨rfl, ?_, ?_⟩
        · obtain ⟨tail, lastWindow, endPosition⟩ := Option.map_eq_some_iff.mp finalNext
          have finish := endPosition.trans finalPosition
          simpa [List.getLast?_cons, lastWindow] using finish
        · intro index low high
          by_cases inFirst : index < start + count
          · exact ⟨⟨start, start + count⟩, by simp, low, inFirst⟩
          · obtain ⟨window, mem, behind, ahead⟩ := covered index (by omega) (by omega)
            exact ⟨window, List.mem_cons_of_mem _ mem, behind, ahead⟩

def windowContents (start : Nat) (source : List Scalar) (window : Window) : List Scalar :=
  (source.drop (window.start - start)).take (window.finish - window.start)

theorem emitted_windows_respect_the_payload_budget (budget fuel start : Nat) (source : List Scalar)
    (window : Window) (member : window ∈ windowsFrom budget fuel start source) :
    start ≤ window.start ∧ byteLength (windowContents start source window) ≤ budget := by
  induction fuel generalizing source start with
  | zero => cases source <;> simp [windowsFrom] at member
  | succ fuel ih =>
    cases source with
    | nil => simp [windowsFrom] at member
    | cons scalar rest =>
      let source := scalar :: rest
      let count := floorCount budget source
      let next := nextStart source count (overlap budget)
      have first : start ≤ (Window.mk start (start + count)).start ∧
          byteLength (windowContents start source ⟨start, start + count⟩) ≤ budget := by
        refine ⟨Nat.le_refl _, ?_⟩
        simpa [windowContents] using (floor_boundary_is_maximal source budget).2.1
      change window ∈ (if count = source.length then [⟨start, start + count⟩] else
        ⟨start, start + count⟩ :: windowsFrom budget fuel (start + next) (source.drop next)) at member
      by_cases final : count = source.length
      · simp [final] at member
        subst window
        simpa [final] using first
      · simp only [ite_eq_right final, List.mem_cons] at member
        obtain rfl | later := member
        · exact first
        · have ⟨beyond, bound⟩ := ih (start + next) (source.drop next) later
          have shifted : next + (window.start - (start + next)) = window.start - start := by omega
          rw [windowContents, List.drop_drop, shifted] at bound
          exact ⟨by omega, bound⟩

theorem empty_source_keeps_one_labelled_window (budget : Nat) :
    scanWindows budget [] = [⟨0, 0⟩] := rfl

theorem scan_windows_keep_source_endpoints (budget : Nat) (source : List Scalar)
    (enough : 5 ≤ budget) (nonempty : source ≠ []) :
    let windows := scanWindows budget source
    windows.head?.map Window.start = some 0 ∧
      windows.getLast?.map Window.finish = some source.length ∧
      ∀ index < source.length, ∃ window ∈ windows, window.start ≤ index ∧ index < window.finish := by
  have notEmpty : source.isEmpty = false := by simpa using nonempty
  simpa [scanWindows, notEmpty] using
    windows_keep_endpoints_and_cover_every_position budget source.length 0 source enough
      (Nat.le_refl _) nonempty

theorem every_scan_window_fits_the_chapter_payload (budget : Nat) (source : List Scalar)
    (window : Window) (member : window ∈ scanWindows budget source) :
    byteLength (windowContents 0 source window) ≤ budget := by
  cases source with
  | nil =>
    simp [scanWindows] at member
    subst window
    simp [windowContents, byteLength]
  | cons scalar rest =>
    change window ∈ windowsFrom budget (scalar :: rest).length 0 (scalar :: rest) at member
    exact (emitted_windows_respect_the_payload_budget _ _ _ _ _ member).2

def retryText (source : List Scalar) : Option (List Scalar × List Scalar) :=
  if byteLength source ≤ 1500 then none else
    let middle := floorCount (byteLength source / 2) source
    let next := nextStart source middle 256
    some (source.take middle, source.drop next)

theorem small_retry_stops (source : List Scalar) (small : byteLength source ≤ 1500) :
    retryText source = none := by simp [retryText, small]

theorem single_part_retry_keeps_both_endpoints_and_bounded_overlap
    {source left right : List Scalar} (split : retryText source = some (left, right)) :
    ∃ middle next, left = source.take middle ∧ right = source.drop next ∧
      0 < next ∧ next ≤ middle ∧ middle < source.length ∧
      left ++ right.drop (middle - next) = source ∧
      byteLength left - byteLength (source.take next) ≤ 256 ∧
      256 ≤ byteLength left - byteLength (source.take next) + 3 := by
  let budget := byteLength source / 2
  let middle := floorCount budget source
  let next := nextStart source middle 256
  have pieces : 1500 < byteLength source ∧ source.take middle = left ∧ source.drop next = right := by
    simpa [retryText, budget, middle, next] using split
  obtain ⟨large, rfl, rfl⟩ := pieces
  have half : budget < byteLength source := by simp only [budget]; omega
  obtain ⟨bound, affordable, _⟩ := floor_boundary_is_maximal source budget
  have beforeEnd : middle < source.length := by
    change middle ≤ source.length at bound
    change byteLength (source.take middle) ≤ budget at affordable
    by_cases equality : middle = source.length
    · simp [equality] at affordable
      omega
    · omega
  have fitted : budget ≤ byteLength (source.take middle) + 3 :=
    unfinished_floor_is_within_three source budget beforeEnd
  have available : 256 < byteLength (source.take middle) := by simp only [budget] at fitted; omega
  obtain ⟨moves, noGap, _, _, overlapMax, overlapMin⟩ :=
    rounded_overlap_preserves_a_forward_boundary source middle 256 available
  refine ⟨middle, next, rfl, rfl, moves, noGap, beforeEnd, ?_, overlapMax, overlapMin⟩
  rw [List.drop_drop, Nat.add_sub_of_le noGap, List.take_append_drop]

private def ascii : Scalar := 0
private def wide : Scalar := 3

example :
    byteLength ([ascii, wide].take (floorCount 4 [ascii, wide])) = 1 ∧
      byteLength ([ascii, wide].take (ceilingCount 4 [ascii, wide])) = 5 ∧
      nextStart [wide, wide, wide, ascii] 3 3 = 3 := by decide

example : scanWindows 12 (List.replicate 20 ascii) = [⟨0, 12⟩, ⟨9, 20⟩] := by decide

example :
    ¬ ((0 : Nat) ≤ 8 ∧ (13 : Nat) ≤ 12) ∧ ¬ ((9 : Nat) ≤ 8 ∧ (13 : Nat) ≤ 20) := by decide

private theorem bytes_of_repeated_scalar (count : Nat) (scalar : Scalar) :
    byteLength (List.replicate count scalar) = width scalar * count := by
  induction count with
  | zero => simp [byteLength]
  | succ count ih => simp [List.replicate_succ, byteLength, ih, Nat.mul_succ, Nat.add_comm]

theorem retry_offers_split_above_minimum (source : List Scalar)
    (large : 1500 < byteLength source) : (retryText source).isSome = true := by
  simp [retryText, Nat.not_le_of_lt large]

example : retryText (List.replicate 1500 ascii) = none ∧
    (retryText (List.replicate 1501 ascii)).isSome = true := by
  constructor
  · apply small_retry_stops
    rw [bytes_of_repeated_scalar]
    decide
  · apply retry_offers_split_above_minimum
    rw [bytes_of_repeated_scalar]
    decide

end PartsWindows
