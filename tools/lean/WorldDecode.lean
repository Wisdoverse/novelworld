import Init

namespace WorldDecode

abbrev Decoded := Except String (Option Nat)

def extend (current next : Option Nat) : Option Nat :=
  match current, next with
  | none, chapter | chapter, none => chapter
  | some a, some b => some (max a b)

-- The choice maximum has already been computed by the shared code.
def boundary (choices : Option Nat) (player world : Decoded) : Decoded := do
  let playerChapter ← player
  let worldChapter ← world
  pure (extend (extend choices playerChapter) worldChapter)

def permits (result : Decoded) (progress : Option Nat) : Except String Bool :=
  result.map fun chapter =>
    match chapter with
    | none => true
    | some source => progress.any fun saved => decide (source ≤ saved)

theorem agreed_decoders_preserve_visibility
    (choices : Option Nat) (stockPlayer borrowPlayer stockWorld borrowWorld : Decoded)
    (player : stockPlayer = borrowPlayer) (world : stockWorld = borrowWorld) :
    boundary choices stockPlayer stockWorld = boundary choices borrowPlayer borrowWorld ∧
      ∀ saved, permits (boundary choices stockPlayer stockWorld) saved =
        permits (boundary choices borrowPlayer borrowWorld) saved := by
  rw [player, world]
  simp

theorem older_and_newer_progress (source old new : Nat) (older : old < source) (newer : source ≤ new) :
    (permits (.ok (some source)) (some old),
     permits (.ok (some source)) (some new)) = (.ok false, .ok true) := by
  simp [permits, Except.map, Nat.not_le_of_lt older, newer]

example : boundary (some 2) (.error "player") (.error "world") = .error "player" := by rfl
example : permits (boundary (some 2) (.ok (some 3)) (.error "world")) none =
    .error "world" := by rfl
example : permits (boundary none (.ok none) (.ok none)) none = .ok true := by rfl
example : permits (boundary (some 2) (.ok (some 3)) (.ok (some 5))) (some 4) =
    .ok false := by rfl

structure Alloc where
  requests : Nat
  bytes : Nat

def add (a b : Alloc) : Alloc :=
  ⟨a.requests + b.requests, a.bytes + b.bytes⟩

-- Categories are disjoint. Cloned storage retained by the output belongs in owned.
structure Work where
  shared : Alloc
  owned : Alloc
  stockExtra : Alloc
  cloneOnly : Alloc
  borrowExtra : Alloc

def stock (w : Work) : Alloc :=
  add (add w.shared w.owned) (add w.stockExtra w.cloneOnly)

def borrowed (w : Work) : Alloc :=
  add (add w.shared w.owned) w.borrowExtra

theorem allocation_conditions (w : Work) :
    ((borrowed w).requests ≤ (stock w).requests ↔
      w.borrowExtra.requests ≤ w.stockExtra.requests + w.cloneOnly.requests) ∧
    ((borrowed w).bytes < (stock w).bytes ↔
      w.borrowExtra.bytes < w.stockExtra.bytes + w.cloneOnly.bytes) := by
  simp [stock, borrowed, add]

theorem twenty_percent_condition (w : Work) :
    5 * (borrowed w).bytes ≤ 4 * (stock w).bytes ↔
      w.shared.bytes + w.owned.bytes + 5 * w.borrowExtra.bytes ≤
        4 * (w.stockExtra.bytes + w.cloneOnly.bytes) := by
  simp only [stock, borrowed, add]
  omega

def exampleWork (extra : Alloc) : Work :=
  ⟨⟨2, 40⟩, ⟨3, 20⟩, ⟨1, 10⟩, ⟨5, 30⟩, extra⟩

example : 5 * (borrowed (exampleWork ⟨2, 15⟩)).bytes ≤
    4 * (stock (exampleWork ⟨2, 15⟩)).bytes := by decide
example : (stock (exampleWork ⟨6, 45⟩)).bytes <
    (borrowed (exampleWork ⟨6, 45⟩)).bytes := by decide

end WorldDecode
