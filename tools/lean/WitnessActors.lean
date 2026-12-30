import Init

namespace WitnessActors

abbrev Id := Nat

def decode : List (Option Id) → Option (List Id)
  | [] => some []
  | none :: _ => none
  | some id :: rest => (decode rest).map (id :: ·)

def scan (viewer : Id) (fuel : Nat) (witnessed : Bool) (kept : List Id) :
    List (Option Id) → Option (Bool × List Id)
  | [] => some (witnessed, kept)
  | none :: _ => none
  | some id :: rest =>
    if id = viewer then scan viewer fuel true kept rest
    else match fuel with
      | 0 => scan viewer 0 witnessed kept rest
      | fuel + 1 => scan viewer fuel witnessed (kept ++ [id]) rest

theorem scan_matches_decode (viewer : Id) (input : List (Option Id))
    (fuel : Nat) (witnessed : Bool) (kept : List Id) :
    scan viewer fuel witnessed kept input =
      (decode input).map (fun actors =>
        (witnessed || actors.contains viewer,
         kept ++ (actors.filter (fun id => id != viewer)).take fuel)) := by
  induction input generalizing fuel witnessed kept with
  | nil => simp [scan, decode]
  | cons item rest ih =>
    cases item with
    | none => rfl
    | some id =>
      by_cases matchViewer : id = viewer
      · subst id
        cases decoded : decode rest <;>
          simp [scan, decode, ih, decoded]
      · cases fuel <;> cases decoded : decode rest <;>
          simp [scan, matchViewer, Ne.symm matchViewer, decode, ih, decoded, List.append_assoc]

def requireViewer (viewer : Id) (result : Bool × List Id) : Option (List Id) :=
  if result.1 then some (viewer :: result.2) else none

def singlePass (viewer : Id) (input : List (Option Id)) : Option (List Id) :=
  (scan viewer 3 false [] input).bind (requireViewer viewer)

def stock (viewer : Id) (input : List (Option Id)) : Option (List Id) :=
  (decode input).bind fun actors =>
    if actors.contains viewer then
      some (viewer :: (actors.filter (fun id => id != viewer)).take 3)
    else none

theorem single_pass_matches_stock (viewer : Id) (input : List (Option Id)) :
    singlePass viewer input = stock viewer input := by
  rw [singlePass, scan_matches_decode]
  cases decoded : decode input <;> simp [stock, requireViewer, decoded]

theorem retained_bound (viewer : Id) (input : List (Option Id)) (output : List Id)
    (accepted : singlePass viewer input = some output) : output.length ≤ 4 := by
  rw [single_pass_matches_stock] at accepted
  cases decoded : decode input with
  | none => simp [stock, decoded] at accepted
  | some actors =>
    simp [stock, decoded] at accepted
    obtain ⟨_, rfl⟩ := accepted
    simp only [List.length_cons, List.length_take]
    omega

example : singlePass 9 [some 9, some 1, some 2, some 3, none] = none := by decide
example : singlePass 9 [some 1, some 1, some 2, some 3, some 9] = some [9, 1, 1, 2] := by decide

end WitnessActors
