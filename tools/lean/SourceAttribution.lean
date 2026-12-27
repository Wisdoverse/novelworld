import Init

namespace NovelWorld.SourceAttribution

inductive Owners where
  | absent
  | unique (owner : Nat)
  | ambiguous
  deriving DecidableEq, Repr

def register (state : Owners) (incoming : Nat) : Owners :=
  match state with
  | .absent => .unique incoming
  | .unique previous => if incoming = previous then state else .ambiguous
  | .ambiguous => .ambiguous

def accumulate (state : Owners) : List Nat → Owners
  | [] => state
  | owner :: rest =>
    match state with
    | .ambiguous => .ambiguous
    | _ => accumulate (register state owner) rest

def compressed (owners : List Nat) : Owners := accumulate .absent owners

def Profile (owners : List Nat) : Owners → Prop
  | .absent => ∀ owner, owner ∉ owners
  | .unique owner => owner ∈ owners ∧ ∀ other ∈ owners, other = owner
  | .ambiguous => ∃ a ∈ owners, ∃ b ∈ owners, a ≠ b

theorem profile_congr {left right : List Nat} (same : ∀ owner, owner ∈ left ↔ owner ∈ right)
    (state : Owners) : Profile left state ↔ Profile right state := by
  cases state <;> simp only [Profile, same]

theorem register_spec {prior : List Nat} {state : Owners} (profile : Profile prior state)
    (incoming : Nat) : Profile (incoming :: prior) (register state incoming) := by
  cases state with
  | absent =>
    refine ⟨List.mem_cons_self, ?_⟩
    intro owner member
    rcases List.mem_cons.mp member with same | old
    · exact same
    · exact False.elim (profile owner old)
  | unique old =>
    by_cases same : incoming = old
    · simp only [register, same, ite_true, Profile]
      refine ⟨List.mem_cons_self, ?_⟩
      intro owner member
      exact (List.mem_cons.mp member).elim id (profile.2 owner)
    · simp only [register, ite_eq_right same, Profile]
      exact ⟨incoming, List.mem_cons_self, old, List.mem_cons_of_mem _ profile.1, same⟩
  | ambiguous =>
    obtain ⟨a, ha, b, hb, conflict⟩ := profile
    exact ⟨a, List.mem_cons_of_mem _ ha, b, List.mem_cons_of_mem _ hb, conflict⟩

theorem accumulate_ambiguous (owners : List Nat) :
    accumulate .ambiguous owners = .ambiguous := by
  cases owners <;> rfl

theorem accumulate_spec {prior : List Nat} {state : Owners} (profile : Profile prior state)
    (owners : List Nat) : Profile (owners.reverse ++ prior) (accumulate state owners) := by
  induction owners generalizing prior state with
  | nil => simpa [accumulate] using profile
  | cons owner rest ih =>
    have step : accumulate state (owner :: rest) = accumulate (register state owner) rest := by
      cases state <;> simp [accumulate, register, accumulate_ambiguous]
    rw [step, List.reverse_cons, List.append_assoc]
    exact ih (register_spec profile owner)

theorem compressed_exact (owners : List Nat) : Profile owners (compressed owners) := by
  have empty : Profile [] .absent := by simp [Profile]
  exact (profile_congr (fun _ => by simp) _).mp (accumulate_spec empty owners)

theorem profile_unique {owners : List Nat} {a b : Owners}
    (left : Profile owners a) (right : Profile owners b) : a = b := by
  cases a <;> cases b
  · rfl
  · exact False.elim (left _ right.1)
  · obtain ⟨a, ha, _, _, _⟩ := right
    exact False.elim (left a ha)
  · exact False.elim (right _ left.1)
  · have eq := right.2 _ left.1
    cases eq
    rfl
  · obtain ⟨a, ha, b, hb, conflict⟩ := right
    exact False.elim (conflict ((left.2 a ha).trans (left.2 b hb).symm))
  · obtain ⟨a, ha, _, _, _⟩ := left
    exact False.elim (right a ha)
  · obtain ⟨a, ha, b, hb, conflict⟩ := left
    exact False.elim (conflict ((right.2 a ha).trans (right.2 b hb).symm))
  · rfl

theorem compressed_same_owners {xs ys : List Nat} (same : ∀ owner, owner ∈ xs ↔ owner ∈ ys) :
    compressed xs = compressed ys :=
  profile_unique (compressed_exact xs) ((profile_congr same _).mpr (compressed_exact ys))

theorem compressed_permutation {xs ys : List Nat} (h : xs.Perm ys) :
    compressed xs = compressed ys :=
  compressed_same_owners fun _ => h.mem_iff

theorem repeated_owner (owner count : Nat) (positive : 0 < count) :
    compressed (List.replicate count owner) = .unique owner := by
  apply profile_unique (compressed_exact _)
  simp [Profile, List.mem_replicate, show count ≠ 0 by omega]

def ownerOf : Owners → Option Nat
  | .unique owner => some owner
  | _ => none

def resolve (canonical : Option Nat) (keyAliases incomingCanonical : List Nat) : Option Nat :=
  match canonical with
  | some owner => some owner
  | none => ownerOf (accumulate (compressed keyAliases) incomingCanonical)

def UniqueOwner (owners : List Nat) (owner : Nat) : Prop :=
  owner ∈ owners ∧ ∀ other ∈ owners, other = owner

theorem owner_exact {owners : List Nat} {state : Owners} (profile : Profile owners state)
    (owner : Nat) : ownerOf state = some owner ↔ UniqueOwner owners owner := by
  cases state with
  | absent =>
    constructor
    · simp [ownerOf]
    · intro selected
      exact False.elim (profile owner selected.1)
  | unique existing =>
    constructor
    · intro found
      have eq : existing = owner := Option.some.inj found
      subst existing
      exact profile
    · intro found
      have eq := found.2 existing profile.1
      simp [ownerOf, eq]
  | ambiguous =>
    constructor
    · simp [ownerOf]
    · intro found
      obtain ⟨a, ha, b, hb, conflict⟩ := profile
      exact False.elim (conflict ((found.2 a ha).trans (found.2 b hb).symm))

theorem resolution_exact (canonical : Option Nat) (keyAliases incomingCanonical : List Nat)
    (owner : Nat) : resolve canonical keyAliases incomingCanonical = some owner ↔
      canonical = some owner ∨ (canonical = none ∧ UniqueOwner (keyAliases ++ incomingCanonical) owner) := by
  cases canonical with
  | some found => simp [resolve]
  | none =>
    have profile := accumulate_spec (compressed_exact keyAliases) incomingCanonical
    have same : ∀ owner, owner ∈ incomingCanonical.reverse ++ keyAliases ↔
        owner ∈ keyAliases ++ incomingCanonical := fun _ => by simp [or_comm]
    have exact := (profile_congr same _).mp profile
    simpa [resolve] using owner_exact exact owner

example : resolve (some 0) [1, 2] [2, 1] = some 0 := by decide
example : resolve none [1, 1] [1] = some 1 := by decide
example : resolve none [1, 2, 1] [1] = none := by decide
example : resolve none [1] [2] = none := by decide
example : compressed [] = .absent := by decide

end NovelWorld.SourceAttribution
