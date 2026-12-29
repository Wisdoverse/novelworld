import Init

namespace CanonReferences

def singleton (hits : List α) : Option α :=
  match hits with
  | [] => none
  | id :: later => if later.isEmpty then some id else none

def resolve (exact : Option α) (hits : List α) : Option α :=
  match exact with
  | some id => some id
  | none => singleton (hits.take 2)

theorem first_two_suffice (exact : Option α) (hits : List α) :
    resolve exact hits = exact.or (singleton hits) := by
  cases exact with
  | some id => rfl
  | none =>
    rcases hits with _ | ⟨first, _ | ⟨second, rest⟩⟩ <;> rfl

theorem exact_has_priority (id : α) (hits : List α) :
    resolve (some id) hits = some id := rfl

theorem same_id_twice_is_ambiguous (id : α) (later : List α) :
    resolve none (id :: id :: later) = none := rfl

end CanonReferences
