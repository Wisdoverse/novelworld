import Init

namespace SessionTransfers

structure Event where
  id : Nat
  payload : Nat
  deriving DecidableEq

def zippedEquals : List Event → List Event → Bool
  | x :: xs, y :: ys => decide (x = y) && zippedEquals xs ys
  | _, _ => true

theorem lengths_and_pairs_force_equal (current source : List Event)
    (len : current.length = source.length) (pairs : zippedEquals current source = true) :
    current = source := by
  induction current generalizing source with
  | nil => cases source <;> simp_all
  | cons x xs ih =>
    cases source with
    | nil => simp at len
    | cons y ys =>
      simp [zippedEquals] at pairs
      obtain ⟨head, tail⟩ := pairs
      subst y
      have sameTail := ih ys (by simpa using len) tail
      rw [sameTail]

theorem session_event_ids_unique (current source : List Event)
    (validSource : (source.map Event.id).Nodup)
    (len : current.length = source.length) (pairs : zippedEquals current source = true) :
    (current.map Event.id).Nodup := by
  rw [lengths_and_pairs_force_equal current source len pairs]
  exact validSource

inductive Error where
  | eventMismatch | duplicateEvents | duplicateDeaths | deathMismatch | later
  deriving DecidableEq

def deathError (cast source current : List Nat) : Option Error :=
  if ¬ current.Nodup then some .duplicateDeaths
  else if current.all cast.contains && source.all current.contains then none
  else some .deathMismatch

theorem equal_deaths_pass (cast source current : List Nat)
    (uniqueSource : source.Nodup) (inCast : source.all cast.contains = true)
    (equal : current = source) : deathError cast source current = none := by
  subst current
  have self : source.all source.contains = true := by
    rw [List.all_eq_true]
    intro id present
    exact List.contains_iff_mem.mpr present
  simp [deathError, uniqueSource, inCast, self]

def eventsMatch (current source : List Event) (clockOk : Bool) : Bool :=
  decide (current.length = source.length) && zippedEquals current source && clockOk

def stock (source events : List Event) (clockOk : Bool) (cast required deaths : List Nat)
    (later : Option Error) : Option Error :=
  if eventsMatch events source clockOk then
    if ¬ (events.map Event.id).Nodup then some .duplicateEvents
    else (deathError cast required deaths).or later
  else some .eventMismatch

def candidate (source events : List Event) (clockOk : Bool) (cast required deaths : List Nat)
    (later : Option Error) : Option Error :=
  if eventsMatch events source clockOk then
    if deaths = required then later else (deathError cast required deaths).or later
  else some .eventMismatch

theorem unchanged_first_error (source events : List Event) (clockOk : Bool)
    (cast required deaths : List Nat) (later : Option Error)
    (validEvents : (source.map Event.id).Nodup) (validDeaths : required.Nodup)
    (inCast : required.all cast.contains = true) :
    candidate source events clockOk cast required deaths later =
      stock source events clockOk cast required deaths later := by
  by_cases matchOk : eventsMatch events source clockOk = true
  · have evidence := matchOk
    simp [eventsMatch] at evidence
    have currentUnique := session_event_ids_unique events source validEvents
      evidence.1.1 evidence.1.2
    by_cases same : deaths = required
    · subst deaths
      simp [candidate, stock, matchOk, currentUnique,
        equal_deaths_pass cast required required validDeaths inCast rfl]
    · simp [candidate, stock, matchOk, currentUnique, same]
  · simp [candidate, stock, matchOk]

def ordered : List Event := [⟨1, 10⟩, ⟨2, 20⟩]

example : zippedEquals [⟨1, 10⟩] ordered = true ∧
    candidate ordered [⟨1, 10⟩] true [1, 2] [1] [1] none = some .eventMismatch := by decide
example : ([1, 3] : List Nat).length = [1, 2].length ∧
    candidate ordered ordered true [1, 2] [1, 2] [1, 3] none = some .deathMismatch := by decide
example : candidate ordered ordered true [1, 2] [1] [] none = some .deathMismatch := by decide
example : candidate ordered ordered true [1, 2] [1, 2] [2, 1] none = none := by decide
example : candidate ordered ordered false [1, 2] [1, 2] [3, 3] (some .later) =
    some .eventMismatch := by decide
example : candidate ordered ordered true [1, 2] [1, 2] [3, 3] (some .later) =
    some .duplicateDeaths := by decide

end SessionTransfers
