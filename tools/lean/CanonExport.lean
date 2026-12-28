import Init

namespace CanonExport

-- Each flattened fact is a flag for numeric confidence at or above one.
-- Malformed sections contribute a false flag and empty arrays contribute none.
def labelCanon (version : Nat) (hiddenLow : Bool) (facts : List Bool) : Bool :=
  (version == 1) && !hiddenLow && !facts.isEmpty && facts.all id

theorem label_canon_iff (version : Nat) (hiddenLow : Bool) (facts : List Bool) :
    labelCanon version hiddenLow facts = true ↔
      version = 1 ∧ hiddenLow = false ∧ facts ≠ [] ∧ ∀ fact ∈ facts, fact = true := by
  cases facts <;> simp [labelCanon, List.all_eq_true, and_assoc]

example : labelCanon 1 false [true, false] = false := by decide
example : labelCanon 1 false [] = false := by decide
example : labelCanon 1 true [true] = false := by decide
example : labelCanon 1 false [true] = true := by decide

end CanonExport
