import Init

namespace ProgressReplay

def incomplete (status : Option String) : Bool :=
  ["pending", "parsing", "error"].contains (status.getD "legacy")

def readable (total number : Int) : Bool :=
  decide (1 ≤ number ∧ number ≤ total)

def rejects (status : Option String) (total : Int) (chapters : List Int) : Bool :=
  !incomplete status && !(chapters.any (readable total))

theorem rejects_iff (status : Option String) (total : Int) (chapters : List Int) :
    rejects status total chapters = true ↔
      status.getD "legacy" ∉ ["pending", "parsing", "error"] ∧
      ∀ number ∈ chapters, ¬ (1 ≤ number ∧ number ≤ total) := by
  simp [rejects, incomplete, readable]

theorem zero_total_rejects_unsupported (status : Option String) (chapters : List Int)
    (unsupported : status.getD "legacy" ∉ ["pending", "parsing", "error"]) :
    rejects status 0 chapters = true :=
  (rejects_iff status 0 chapters).mpr ⟨unsupported, fun _ _ limits => by omega⟩

example : rejects none 0 [1, 7] = true := by decide
example : rejects (some "error") 0 [1, 7] = false := by decide
example : rejects (some "ready") 7 [1, 7] = false := by decide
example : rejects (some "pending ") 0 [] = true := by decide

end ProgressReplay
