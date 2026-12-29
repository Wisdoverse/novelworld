import Init

namespace NovelWorld.CatalogAliases

-- One normalized key's entry. Owners identify positions in the candidate list.
inductive Alias where
  | absent | unique (owner : Nat) | ambiguous
  deriving DecidableEq

def addAlias (entry : Alias) (owner : Nat) : Alias :=
  match entry with
  | .absent => .unique owner
  | .unique previous => if previous = owner then entry else .ambiguous
  | .ambiguous => .ambiguous

def resolve (canonical : Option Nat) (alias : Alias) : Option Nat :=
  canonical.orElse fun _ => match alias with
    | .unique owner => some owner
    | _ => none

theorem canonical_wins_across_insertions (owner : Nat) (entry : Alias) (claims : List Nat) :
    resolve (some owner) (claims.foldl addAlias entry) = some owner := rfl

theorem one_owner_stays_unique (owner : Nat) (copies : Nat) :
    (List.replicate copies owner).foldl addAlias (.unique owner) = .unique owner := by
  induction copies with
  | zero => rfl
  | succ copies ih => simpa [List.replicate_succ, addAlias] using ih

theorem conflict_survives_insertions {first second : Nat} (different : first ≠ second)
    (later : List Nat) :
    later.foldl addAlias (addAlias (.unique first) second) = .ambiguous := by
  have persist (claims : List Nat) : claims.foldl addAlias .ambiguous = .ambiguous := by
    induction claims with
    | nil => rfl
    | cons owner rest ih => exact ih
  simpa [addAlias, different] using persist later

theorem retained_alias_agreement (first owner : Nat) (rest : List Nat) :
    resolve none ((first :: rest).foldl addAlias .absent) = some owner ↔
      first = owner ∧ ∀ claim ∈ rest, claim = owner := by
  induction rest generalizing first with
  | nil => simp [resolve, addAlias]
  | cons next rest ih =>
    by_cases same : first = next
    · subst next
      simpa [List.foldl_cons, addAlias, and_assoc] using ih first
    · have ambiguous := conflict_survives_insertions same rest
      constructor
      · intro h
        change resolve none (rest.foldl addAlias (addAlias (.unique first) next)) = some owner at h
        simp [ambiguous, resolve] at h
      · intro ⟨firstOwner, all⟩
        exact False.elim (same (firstOwner.trans (all next (by simp)).symm))

-- A second owner is discarded by the cut, so resolving before it loses the endpoint.
example : resolve none ([1, 2].foldl addAlias .absent) = none ∧
    resolve none ([1].foldl addAlias .absent) = some 1 := by decide

-- Keys are the output of the source's Unicode whitespace and lowercase normalization.
def promptKeys (seen : List Nat) : List Nat → List Nat
  | [] => []
  | key :: keys =>
    if key ∈ seen then promptKeys seen keys
    else key :: promptKeys (key :: seen) keys

theorem seen_key_omitted (key : Nat) (seen incoming : List Nat) (h : key ∈ seen) :
    key ∉ promptKeys seen incoming := by
  induction incoming generalizing seen with
  | nil => simp [promptKeys]
  | cons next rest ih =>
    by_cases repeated : next ∈ seen
    · simpa [promptKeys, repeated] using ih seen h
    · have different : key ≠ next := by
        intro same
        exact repeated (same ▸ h)
      simp [promptKeys, repeated, different, ih (next :: seen) (List.mem_cons_of_mem next h)]

theorem one_position_per_key (seen incoming : List Nat) : (promptKeys seen incoming).Nodup := by
  induction incoming generalizing seen with
  | nil => simp [promptKeys]
  | cons key rest ih =>
    by_cases repeated : key ∈ seen
    · simpa [promptKeys, repeated] using ih seen
    · simp [promptKeys, repeated, List.nodup_cons,
        seen_key_omitted key (key :: seen) rest (by simp), ih (key :: seen)]

def fillMissing (existing incoming : Option Nat) : Option Nat := existing.orElse (fun _ => incoming)

theorem first_profile_field_survives (value : Nat) (later : List (Option Nat)) :
    later.foldl fillMissing (some value) = some value := by
  induction later with
  | nil => rfl
  | cons field rest ih => exact ih

example : resolve none ([1, 1, 2, 1].foldl addAlias .absent) = none ∧
    resolve (some 3) ([1, 1, 2, 1].foldl addAlias .absent) = some 3 := by decide

example : promptKeys [1] [1, 2, 2, 1, 3, 2] = [2, 3] := by decide

end NovelWorld.CatalogAliases
