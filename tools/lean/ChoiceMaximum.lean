import Init

namespace ChoiceMaximum

abbrev Chapter := Option Nat
abbrev Rows (ε : Type) := List (Except ε Nat)

def optionalMax : Chapter → Chapter → Chapter
  | none, b => b
  | a, none => a
  | some a, some b => some (max a b)

-- Rows already carry the result of the common JSON and range checks.
def collect : Rows ε → Except ε (List Nat)
  | [] => .ok []
  | .error e :: _ => .error e
  | .ok chapter :: rest => (collect rest).map (chapter :: ·)

def scan (acc : Chapter) : Rows ε → Except ε Chapter
  | [] => .ok acc
  | .error e :: _ => .error e
  | .ok chapter :: rest => scan (optionalMax acc (some chapter)) rest

private def withAcc (acc : Chapter) (chapters : List Nat) : List Nat :=
  acc.elim chapters (· :: chapters)

private theorem max_after_step (acc : Chapter) (chapter : Nat) (chapters : List Nat) :
    (withAcc (optionalMax acc (some chapter)) chapters).max? =
      (withAcc acc (chapter :: chapters)).max? := by
  cases acc <;> rfl

theorem scan_eq_collect_max (rows : Rows ε) (acc : Chapter) :
    scan acc rows = (collect rows).map (fun chapters => (withAcc acc chapters).max?) := by
  induction rows generalizing acc with
  | nil => cases acc <;> rfl
  | cons row rest ih =>
    cases row with
    | error e => rfl
    | ok chapter =>
      rw [scan, ih]
      simp only [collect]
      cases collect rest with
      | error e => rfl
      | ok chapters => exact congrArg Except.ok (max_after_step acc chapter chapters)

theorem first_error (before : List Nat) (suffix : Rows ε) (e : ε) (acc : Chapter) :
    scan acc (before.map Except.ok ++ .error e :: suffix) = .error e := by
  induction before generalizing acc with
  | nil => rfl
  | cons chapter rest ih => exact ih (optionalMax acc (some chapter))

private theorem collect_ok (chapters : List Nat) :
    collect (chapters.map (@Except.ok ε Nat)) = .ok chapters := by
  induction chapters with
  | nil => rfl
  | cons chapter rest ih => simp [collect, ih, Except.map]

private theorem error_at_index (chapters : List Nat) (i : Nat) (h : i < chapters.length)
    (e : ε) (acc : Chapter) :
    scan acc ((chapters.map Except.ok).set i (.error e)) = .error e := by
  induction chapters generalizing i acc with
  | nil => simp at h
  | cons chapter rest ih =>
    cases i with
    | zero => rfl
    | succ i => exact ih i (Nat.lt_of_succ_lt_succ h) (optionalMax acc (some chapter))

-- Every valid row has an indistinguishable complement for a scan that skips it.
theorem every_index_has_a_fault_witness (chapters : List Nat) (i : Nat)
    (h : i < chapters.length) (e : ε) :
    scan none (chapters.map (@Except.ok ε Nat)) = .ok chapters.max? ∧
      scan none ((chapters.map Except.ok).set i (.error e)) = .error e := by
  constructor
  · rw [scan_eq_collect_max, collect_ok]
    rfl
  · exact error_at_index chapters i h e none

def stockBoundary (choices : Rows ε) (player session : Except ε Chapter) : Except ε Chapter := do
  let choice ← (collect choices).map List.max?
  let player ← player
  let session ← session
  pure (optionalMax (optionalMax choice player) session)

def foldedBoundary (choices : Rows ε) (player session : Except ε Chapter) : Except ε Chapter := do
  let choice ← scan none choices
  let player ← player
  let session ← session
  pure (optionalMax (optionalMax choice player) session)

-- This is the comparison with an already observed, valid self-reader chapter.
def permits (boundary : Except ε Chapter) (saved : Nat) : Except ε Bool :=
  boundary.map fun source => source.all fun required => decide (required ≤ saved)

theorem boundary_preserves_visibility (choices : Rows ε) (player session : Except ε Chapter) :
    foldedBoundary choices player session = stockBoundary choices player session ∧
      ∀ saved, permits (foldedBoundary choices player session) saved =
        permits (stockBoundary choices player session) saved := by
  have same : foldedBoundary choices player session = stockBoundary choices player session := by
    simp [foldedBoundary, stockBoundary, scan_eq_collect_max, withAcc]
  exact ⟨same, fun _ => congrArg (permits · _) same⟩

theorem max_does_not_skip_errors : scan none ([.ok 2147483647, .error "bad tail"] : Rows String) = .error "bad tail" := by rfl
theorem latest_is_max_not_last : scan none ([.ok 7, .ok 4, .ok 4] : Rows String) = .ok (some 7) := by rfl
example : foldedBoundary [.error "choices"] (.error "player") (.error "session") =
    .error "choices" := by rfl
theorem player_error_precedes_session : foldedBoundary [] (.error "player") (.error "session") = .error "player" := by rfl
example : foldedBoundary [Except.ok 5] (.ok (some 4)) (.ok (some 3)) =
    (.ok (some 5) : Except String Chapter) := by rfl
example : foldedBoundary [Except.ok 3] (.ok (some 5)) (.ok (some 4)) =
    (.ok (some 5) : Except String Chapter) := by rfl
theorem admitted_source_controls_visibility : let boundary := foldedBoundary [Except.ok 3] (.ok (some 4)) (.ok (some 5))
    (permits boundary 4, permits boundary 5) =
      ((.ok false, .ok true) : Except String Bool × Except String Bool) := by rfl

end ChoiceMaximum
