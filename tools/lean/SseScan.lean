import Init

namespace SseScan

inductive Byte where
  | other | cr | lf
  deriving DecidableEq

def delimiter : Byte → Bool
  | .other => false
  | .cr | .lf => true

def resumeIndex (before : List Byte) : Nat :=
  before.length - (if before.getLast? = some .cr then 1 else 0)

def nextDelimiter (start : Nat) (buffer : List Byte) : Option Nat :=
  ((buffer.drop start).findIdx? delimiter).map (fun index => start + index)

def drained (buffer : List Byte) : Prop :=
  buffer.findIdx? delimiter = none ∨
    ∃ index, buffer.findIdx? delimiter = some index ∧
      buffer[index]? = some .cr ∧ index + 1 = buffer.length

private theorem deferred_cr_has_a_clean_prefix (before : List Byte) (index : Nat)
    (first : before.findIdx? delimiter = some index) (cr : before[index]? = some .cr)
    (ended : index + 1 = before.length) :
    ∃ leading : List Byte, before = leading ++ [.cr] ∧ leading.findIdx? delimiter = none := by
  have atEnd : before.getLast? = some .cr := by
    rw [List.getLast?_eq_getElem?, show before.length - 1 = index by omega]
    exact cr
  obtain ⟨leading, equality⟩ := List.getLast?_eq_some_iff.mp atEnd
  have lengthEq := congrArg List.length equality
  simp at lengthEq
  refine ⟨leading, equality, ?_⟩
  rw [equality, List.findIdx?_append] at first
  cases prior : leading.findIdx? delimiter with
  | none => rfl
  | some earlier =>
    obtain ⟨bound, _, _⟩ := List.findIdx?_eq_some_iff_getElem.mp prior
    simp [prior] at first
    omega

theorem skipped_prefix_has_no_delimiter (before : List Byte) (valid : drained before) :
    (before.take (resumeIndex before)).findIdx? delimiter = none := by
  obtain clear | ⟨index, first, cr, ended⟩ := valid
  · exact (List.take_sublist (resumeIndex before) before).findIdx?_eq_none clear
  · obtain ⟨leading, rfl, safe⟩ := deferred_cr_has_a_clean_prefix before index first cr ended
    simpa [resumeIndex] using safe

theorem resumed_search_finds_the_same_delimiter (before next : List Byte) (valid : drained before) :
    nextDelimiter (resumeIndex before) (before ++ next) = (before ++ next).findIdx? delimiter := by
  let start := resumeIndex before
  have bound : start ≤ before.length := Nat.sub_le _ _
  have prefixLength : (before.take start).length = start := by
    simp [List.length_take, Nat.min_eq_left bound]
  have clean := skipped_prefix_has_no_delimiter before valid
  have decomposition : before ++ next = before.take start ++ (before.drop start ++ next) := by
    rw [← List.append_assoc, List.take_append_drop]
  have suffix : (before ++ next).drop start = before.drop start ++ next := by
    rw [List.drop_append]
    simp [Nat.sub_eq_zero_of_le bound]
  change (before.take start).findIdx? delimiter = none at clean
  have baseline : (before ++ next).findIdx? delimiter =
      ((before.drop start ++ next).findIdx? delimiter).map (fun index => start + index) := by
    rw [decomposition, List.findIdx?_append, clean, prefixLength]
    simp [Nat.add_comm]
  change (((before ++ next).drop start).findIdx? delimiter).map (fun index => start + index) = _
  rw [suffix, baseline]

def delimiterWidth (eof : Bool) (buffer : List Byte) (index : Nat) : Option Nat :=
  match buffer[index]? with
  | some .lf => some 1
  | some .cr =>
    if index + 1 = buffer.length && !eof then none
    else if buffer[index + 1]? = some .lf then some 2 else some 1
  | _ => none

def scanLine (eof : Bool) (start : Nat) (buffer : List Byte) : Option (Nat × Nat) :=
  (nextDelimiter start buffer).bind fun index =>
    (delimiterWidth eof buffer index).map (fun width => (index, width))

theorem resumed_search_keeps_the_line_cut (before next : List Byte) (valid : drained before) :
    scanLine false (resumeIndex before) (before ++ next) = scanLine false 0 (before ++ next) := by
  unfold scanLine
  rw [resumed_search_finds_the_same_delimiter before next valid]
  simp [nextDelimiter]

theorem successful_scan_stop_iff_drained (buffer : List Byte) :
    scanLine false 0 buffer = none ↔ drained buffer := by
  have fromStart : nextDelimiter 0 buffer = buffer.findIdx? delimiter := by simp [nextDelimiter]
  unfold scanLine
  rw [fromStart]
  cases first : buffer.findIdx? delimiter with
  | none => simp [drained, first]
  | some index =>
    have located := List.of_findIdx?_eq_some first
    cases byte : buffer[index]? with
    | none => simp [byte] at located
    | some value =>
      cases value with
      | other => simp [byte, delimiter] at located
      | lf => simp [delimiterWidth, byte, drained, first]
      | cr =>
        by_cases atEnd : index + 1 = buffer.length
        · simp [delimiterWidth, byte, atEnd, drained, first]
        · by_cases nextLf : buffer[index + 1]? = some Byte.lf <;>
            simp [delimiterWidth, byte, atEnd, nextLf, drained, first]

theorem resumed_stop_leaves_a_drained_buffer (before next : List Byte) (valid : drained before)
    (stopped : scanLine false (resumeIndex before) (before ++ next) = none) :
    drained (before ++ next) := by
  apply (successful_scan_stop_iff_drained (before ++ next)).mp
  exact (resumed_search_keeps_the_line_cut before next valid).symm.trans stopped

theorem pending_cr_must_be_reconsidered :
    scanLine false (resumeIndex [.other, .cr]) [.other, .cr, .lf] = some (1, 2) ∧
    scanLine false 2 [.other, .cr, .lf] = some (2, 1) ∧
    scanLine false 0 [.other, .cr] = none ∧ scanLine true 0 [.other, .cr] = some (1, 1) := by decide

def positionsAtMost (before next : List Byte) : Nat :=
  (before ++ next).length - resumeIndex before

theorem a_push_can_revisit_at_most_one_old_position (before next : List Byte) :
    positionsAtMost before next ≤ next.length + 1 := by
  simp only [positionsAtMost, List.length_append, resumeIndex]
  split <;> omega

private theorem plain_suffix_resume_at_end (before : List Byte)
    (clean : before.findIdx? delimiter = none) : resumeIndex before = before.length := by
  have notCR : before.getLast? ≠ some .cr := by
    intro atEnd
    have member := List.mem_of_getLast? atEnd
    have contra := List.findIdx?_eq_none_iff.mp clean .cr member
    contradiction
  simp [resumeIndex, notCR]

def fragmentedSearch (before : List Byte) : List (List Byte) → Nat
  | [] => 0
  | next :: rest => positionsAtMost before next + fragmentedSearch (before ++ next) rest

theorem fragmented_line_search_is_linear (before : List Byte) (pieces : List (List Byte)) :
    fragmentedSearch before pieces ≤ (pieces.map List.length).sum + pieces.length := by
  induction pieces generalizing before with
  | nil => simp [fragmentedSearch]
  | cons next rest ih =>
    have step := a_push_can_revisit_at_most_one_old_position before next
    have later := ih (before ++ next)
    simp only [fragmentedSearch, List.map_cons, List.sum_cons, List.length_cons]
    omega

theorem delimiter_free_pieces_charge_only_new_bytes (before : List Byte) (pieces : List (List Byte))
    (alreadyClean : before.findIdx? delimiter = none)
    (cleanPieces : ∀ piece ∈ pieces, piece.findIdx? delimiter = none) :
    fragmentedSearch before pieces = (pieces.map List.length).sum := by
  induction pieces generalizing before with
  | nil => rfl
  | cons next rest ih =>
    have nextClean := cleanPieces next (by simp)
    have joinedClean : (before ++ next).findIdx? delimiter = none := by simp [alreadyClean, nextClean]
    have restClean : ∀ piece ∈ rest, piece.findIdx? delimiter = none :=
      fun piece member => cleanPieces piece (List.mem_cons_of_mem _ member)
    simp [fragmentedSearch, positionsAtMost, plain_suffix_resume_at_end before alreadyClean,
      ih (before ++ next) joinedClean restClean]

theorem reset_after_consuming_delimiter_does_not_repeat_positions
    (length start index width : Nat) (earlier : start ≤ index)
    (inside : index + width ≤ length) (nonzero : 1 ≤ width) :
    index - start + 1 + (length - (index + width)) ≤ length - start := by omega

end SseScan
