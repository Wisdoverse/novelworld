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

-- A successful push can only cut a delimiter whose full width is known.
theorem non_eof_cut_survives_suffix (buffer suffix : List Byte) (index width : Nat) (eof : Bool)
    (cut : scanLine false 0 buffer = some (index, width)) :
    index + width ≤ buffer.length ∧ scanLine eof 0 (buffer ++ suffix) = some (index, width) := by
  simp only [scanLine, nextDelimiter, List.drop_zero, Nat.zero_add] at cut ⊢
  rw [List.findIdx?_append]
  cases first : buffer.findIdx? delimiter with
  | none => simp [first] at cut
  | some i =>
    have inside := (List.findIdx?_eq_some_iff_getElem.mp first).1
    have same := List.getElem?_append_left (l₂ := suffix) inside
    cases byte : buffer[i]? with
    | none => simp [first, delimiterWidth, byte] at cut
    | some value =>
      cases value with
      | other => simp [first, delimiterWidth, byte] at cut
      | lf =>
        simp [first, delimiterWidth, byte] at cut
        obtain ⟨rfl, rfl⟩ := cut
        exact ⟨by omega, by simp [delimiterWidth, same, byte]⟩
      | cr =>
        by_cases last : i + 1 = buffer.length
        · simp [first, delimiterWidth, byte, last] at cut
        · have nextInside : i + 1 < buffer.length := by omega
          have sameNext := List.getElem?_append_left (l₂ := suffix) nextInside
          have notAtEnd : i + 1 ≠ buffer.length + suffix.length := by omega
          by_cases nextLf : buffer[i + 1]? = some Byte.lf <;>
            simp [first, delimiterWidth, byte, last, nextLf] at cut <;>
            obtain ⟨rfl, rfl⟩ := cut <;>
            exact ⟨by omega, by simp [delimiterWidth, same, sameNext, byte, nextLf, notAtEnd]⟩

-- A finite scanner run emits a cut (line length, delimiter width) at each cut step.
-- `none` is EOF, whereas `some []` still needs the finish step.
inductive Run : List Byte → Nat → Option (List (List Byte)) → List (Nat × Nat) → List Byte → Prop
  | done (stopped : scanLine true 0 buffer = none) : Run buffer 0 none [] buffer
  | cut (found : scanLine pending.isNone start buffer = some (index, width))
      (rest : Run (buffer.drop (index + width)) 0 pending cuts tail) :
      Run buffer start pending ((index, width) :: cuts) tail
  | push (stopped : scanLine false start buffer = none)
      (rest : Run (buffer ++ piece) (resumeIndex buffer) (some pieces) cuts tail) :
      Run buffer start (some (piece :: pieces)) cuts tail
  | finish (stopped : scanLine false start buffer = none)
      (rest : Run buffer 0 none cuts tail) : Run buffer start (some []) cuts tail

inductive AtEof : List Byte → List (Nat × Nat) → List Byte → Prop
  | done (stopped : scanLine true 0 buffer = none) : AtEof buffer [] buffer
  | cut (found : scanLine true 0 buffer = some (index, width))
      (rest : AtEof (buffer.drop (index + width)) cuts tail) :
      AtEof buffer ((index, width) :: cuts) tail

theorem at_eof_is_deterministic (left : AtEof buffer cuts tail) (right : AtEof buffer cuts' tail') :
    cuts = cuts' ∧ tail = tail' := by
  induction left generalizing cuts' tail' with
  | done stopped =>
    cases right with
    | done => exact ⟨rfl, rfl⟩
    | cut found _ => rw [stopped] at found; contradiction
  | cut found _ ih =>
    cases right with
    | done stopped => rw [stopped] at found; contradiction
    | cut found' rest =>
      rw [found] at found'
      obtain ⟨rfl, rfl⟩ := Option.some.inj found'
      obtain ⟨rfl, rfl⟩ := ih rest
      exact ⟨rfl, rfl⟩

private theorem Run.atEof (run : Run buffer start pending cuts tail)
    (same : scanLine pending.isNone start buffer = scanLine pending.isNone 0 buffer) :
    AtEof (buffer ++ (pending.getD []).flatten) cuts tail := by
  induction run with
  | done stopped => simpa using AtEof.done stopped
  | @cut start buffer index width pending cuts tail found _ ih =>
    have fromZero := same.symm.trans found
    cases pending with
    | none => simpa using AtEof.cut fromZero (by simpa using ih rfl)
    | some pieces =>
      have stable := non_eof_cut_survives_suffix buffer pieces.flatten index width true fromZero
      apply AtEof.cut stable.2
      simpa [List.drop_append, Nat.sub_eq_zero_of_le stable.1] using ih rfl
  | @push start buffer piece pieces cuts tail stopped _ ih =>
    have valid := (successful_scan_stop_iff_drained buffer).mp (same.symm.trans stopped)
    simpa [List.flatten_cons, List.append_assoc] using
      ih (resumed_search_keeps_the_line_cut buffer piece valid)
  | finish _ _ ih => simpa using ih rfl

theorem completed_partition_has_the_same_cuts
    (run : Run [] 0 (some pieces) cuts tail) : AtEof pieces.flatten cuts tail := by
  simpa using run.atEof rfl

private theorem cut_shortens (found : scanLine eof start buffer = some (index, width)) :
    (buffer.drop (index + width)).length < buffer.length := by
  have nonempty : 0 < buffer.length := by
    cases buffer with
    | nil => simp [scanLine, nextDelimiter] at found
    | cons => simp
  unfold scanLine at found
  cases loc : nextDelimiter start buffer with
  | none => simp [loc] at found
  | some i =>
    cases byte : buffer[i]? with
    | none => simp [loc, delimiterWidth, byte] at found
    | some b =>
      cases b with
      | other => simp [loc, delimiterWidth, byte] at found
      | lf =>
        simp [loc, delimiterWidth, byte] at found
        simp only [List.length_drop]
        omega
      | cr =>
        simp only [loc, Option.bind_some, delimiterWidth, byte] at found
        split at found
        · simp at found
        · split at found <;> simp at found <;> simp only [List.length_drop] <;> omega

private theorem Run.complete (buffer : List Byte) (start : Nat) (pending : Option (List (List Byte)))
    (eofStart : pending = none → start = 0) : ∃ cuts tail, Run buffer start pending cuts tail := by
  cases found : scanLine pending.isNone start buffer with
  | some pair =>
    obtain ⟨index, width⟩ := pair
    obtain ⟨cuts, tail, rest⟩ := Run.complete (buffer.drop (index + width)) 0 pending (by simp)
    exact ⟨(index, width) :: cuts, tail, .cut found rest⟩
  | none =>
    cases pending with
    | none =>
      have zero := eofStart rfl
      subst start
      exact ⟨[], buffer, .done found⟩
    | some pieces =>
      cases pieces with
      | nil =>
        obtain ⟨cuts, tail, rest⟩ := Run.complete buffer 0 none (by simp)
        exact ⟨cuts, tail, .finish found rest⟩
      | cons piece pieces =>
        obtain ⟨cuts, tail, rest⟩ :=
          Run.complete (buffer ++ piece) (resumeIndex buffer) (some pieces) (by simp)
        exact ⟨cuts, tail, .push found rest⟩
termination_by ((pending.map fun pieces => pieces.length + 1).getD 0, buffer.length)
decreasing_by
  · apply Prod.Lex.left
    simp_all
  · apply Prod.Lex.left
    simp_all
  · exact Prod.Lex.right _ (cut_shortens found)

theorem every_partition_completes (pieces : List (List Byte)) :
    ∃ cuts tail, Run [] 0 (some pieces) cuts tail ∧ AtEof pieces.flatten cuts tail := by
  obtain ⟨cuts, tail, run⟩ := Run.complete [] 0 (some pieces) (by simp)
  exact ⟨cuts, tail, run, completed_partition_has_the_same_cuts run⟩

-- The empty push must leave the deferred CR available to form CRLF.
example : Run [] 0 (some [[.other, .cr], [], [.lf, .other, .lf]]) [(1, 2), (1, 1)] [] := by
  refine .push rfl (.push rfl (.push rfl (.cut rfl (.cut rfl (.finish rfl (.done rfl))))))

example : Run [] 0 (some [[.other, .cr], []]) [(1, 1)] [] := by
  exact .push rfl (.push rfl (.finish rfl (.cut rfl (.done rfl))))

end SseScan
