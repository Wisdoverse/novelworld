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

theorem reported_confidence_required (version : Nat) (hiddenLow : Bool)
    (facts : List (Option Bool))
    (accepted : labelCanon version hiddenLow (facts.map (·.getD false)) = true)
    (fact : Option Bool) (member : fact ∈ facts) : fact = some true := by
  have passes := ((label_canon_iff _ _ _).mp accepted).2.2.2
    (fact.getD false) (List.mem_map_of_mem member)
  cases fact with
  | none => simp at passes
  | some value => simpa using passes

example :
    labelCanon 1 false ([some true, none].map (·.getD false)) = false ∧
    labelCanon 1 false ([some true, none].filterMap id) = true := by decide

example : labelCanon 1 false [true, false] = false := by decide
example : labelCanon 1 false [] = false := by decide
example : labelCanon 1 true [true] = false := by decide
example : labelCanon 1 false [true] = true := by decide

end CanonExport
