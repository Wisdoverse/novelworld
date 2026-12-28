import Init

namespace CanonBatch

abbrev Row (α : Type) := α × Nat

structure Limits where
  rows : Nat
  bytes : Nat
  arrays : Nat

def Limits.header (limits : Limits) : Nat := limits.arrays * (5 * 4)

def Limits.payload (limits : Limits) : Nat := limits.bytes - limits.header

def chapterLimits : Limits := ⟨128, 1_048_576, 10⟩
def chunkLimits : Limits := ⟨512, 1_048_576, 4⟩

def chapterCost (content : Nat) (title summary description : Option Nat) : Nat :=
  10 * 4 + 16 + 16 + 4 + 1 + 4 + 8 + content + title.getD 0 + summary.getD 0 + description.getD 0

def chunkCost (content : Nat) : Nat := 4 * 4 + 16 + 16 + 4 + content

def rowBytes (rows : List (Row α)) : Nat := (rows.map Prod.snd).sum

private theorem row_bytes_append (first rest : List (Row α)) :
    rowBytes (first ++ rest) = rowBytes first + rowBytes rest := by
  simp [rowBytes, List.sum_append]

def flushBefore (limits : Limits) (pending : List (Row α)) (row : Row α) : Bool :=
  !pending.isEmpty && decide (pending.length = limits.rows ∨
    rowBytes pending + row.2 > limits.payload)

def batchFrom (limits : Limits) (pending : List (Row α)) :
    List (Row α) → List (List (Row α))
  | [] => if pending.isEmpty then [] else [pending]
  | row :: rest =>
    if flushBefore limits pending row then pending :: batchFrom limits [row] rest
    else batchFrom limits (pending ++ [row]) rest

def batches (limits : Limits) (rows : List (Row α)) : List (List (Row α)) :=
  batchFrom limits [] rows

theorem batches_preserve_rows (limits : Limits) (pending rows : List (Row α)) :
    (batchFrom limits pending rows).flatten = pending ++ rows := by
  induction rows generalizing pending with
  | nil => cases pending <;> simp [batchFrom]
  | cons row rows ih =>
    by_cases h : flushBefore limits pending row
    · simp [batchFrom, h, ih]
    · simp [batchFrom, h, ih, List.append_assoc]

def BatchBounded (limits : Limits) (rows : List (Row α)) : Prop :=
  rows ≠ [] ∧ rows.length ≤ limits.rows ∧
    (rowBytes rows ≤ limits.payload ∨ rows.length = 1)

private theorem singleton_bounded (limits : Limits) (positive : 0 < limits.rows)
    (row : Row α) : BatchBounded limits [row] := by
  simp [BatchBounded, show 1 ≤ limits.rows by omega]

private theorem append_fits_when_not_flushed (limits : Limits) (positive : 0 < limits.rows)
    (pending : List (Row α)) (row : Row α)
    (valid : pending = [] ∨ BatchBounded limits pending)
    (noFlush : flushBefore limits pending row = false) : BatchBounded limits (pending ++ [row]) := by
  obtain rfl | valid := valid
  · exact singleton_bounded limits positive row
  · have lengthLimit := valid.2.1
    have notEmpty : pending.isEmpty = false := by simpa using valid.1
    simp [flushBefore, notEmpty] at noFlush
    obtain ⟨space, bytesFit⟩ := noFlush
    have lengthFits : pending.length + 1 ≤ limits.rows := by omega
    have totalFits : rowBytes (pending ++ [row]) ≤ limits.payload := by
      simpa [row_bytes_append, rowBytes] using bytesFit
    simp [BatchBounded, lengthFits, totalFits]

theorem batch_bounds (limits : Limits) (positive : 0 < limits.rows)
    (pending rows : List (Row α)) (valid : pending = [] ∨ BatchBounded limits pending) :
    ∀ result ∈ batchFrom limits pending rows, BatchBounded limits result := by
  induction rows generalizing pending with
  | nil =>
    intro result member
    obtain rfl | valid := valid
    · simp [batchFrom] at member
    · have h : pending.isEmpty = false := by simpa using valid.1
      simp [batchFrom, h] at member
      simpa [member] using valid
  | cons row rows ih =>
    intro result member
    cases h : flushBefore limits pending row with
    | false =>
      simp only [batchFrom, h, Bool.false_eq_true, ite_false] at member
      exact ih (pending ++ [row]) (.inr (append_fits_when_not_flushed _ positive _ _ valid h)) result member
    | true =>
      simp [batchFrom, h] at member
      obtain rfl | later := member
      · obtain rfl | valid := valid
        · simp [flushBefore] at h
        · exact valid
      · exact ih [row] (.inr (singleton_bounded _ positive row)) result later

theorem budget_includes_headers_or_one_oversized_row (limits : Limits)
    (positive : 0 < limits.rows) (headersFit : limits.header ≤ limits.bytes)
    (rows : List (Row α)) {result : List (Row α)} (member : result ∈ batches limits rows) :
    result ≠ [] ∧ result.length ≤ limits.rows ∧
      (limits.header + rowBytes result ≤ limits.bytes ∨
        (result.length = 1 ∧ limits.bytes < limits.header + rowBytes result)) := by
  have found := batch_bounds limits positive [] rows (.inl rfl) result member
  refine ⟨found.1, found.2.1, ?_⟩
  by_cases fits : limits.header + rowBytes result ≤ limits.bytes
  · exact .inl fits
  · have bytesOver : limits.payload < rowBytes result := by
      simp only [Limits.payload]
      omega
    exact .inr ⟨found.2.2.resolve_left (by omega), by omega⟩

example : chapterLimits.header = 200 ∧ chapterLimits.payload = 1_048_376 ∧
    chunkLimits.header = 80 ∧ chunkLimits.payload = 1_048_496 ∧
    chapterCost 0 none none none = 89 ∧ chunkCost 0 = 52 := by decide

example : batches ⟨2, 28, 1⟩ [(1, 4), (2, 4), (3, 10), (4, 2), (5, 2), (6, 2)] =
    [[(1, 4), (2, 4)], [(3, 10)], [(4, 2), (5, 2)], [(6, 2)]] := by decide

example : batches ⟨2, 28, 1⟩ [(1, 4), (2, 5)] = [[(1, 4)], [(2, 5)]] ∧
    batches ⟨2, 28, 0⟩ [(1, 4), (2, 5)] = [[(1, 4), (2, 5)]] := by decide

end CanonBatch
