import Init

namespace NovelWorld.CatalogCheckpoint

structure Chunk where
  novel : Nat
  modelVersion : Nat
  promptVersion : String
  chapter : Nat
  index : Nat
  source : String
  deriving DecidableEq

structure Candidate where
  excerpt : String
  shapeValid : Bool
  characterReferences : List Nat
  deriving DecidableEq

def containsExcerpt (excerpt : List Char) : List Char → Bool
  | [] => excerpt.isEmpty
  | head :: tail => excerpt.isPrefixOf (head :: tail) || containsExcerpt excerpt tail

def characterValidation (characters references : List Nat) : Option (List Nat) :=
  if characters.Nodup then
    some ((references.filter characters.contains).eraseDups)
  else none

def validate (source : String) (characters : List Nat) (candidate : Candidate) : Bool :=
  candidate.shapeValid && !candidate.excerpt.isEmpty &&
    containsExcerpt candidate.excerpt.toList source.toList &&
    (characterValidation characters candidate.characterReferences).isSome

structure Checkpoint where
  chunk : Chunk
  candidate : Candidate

inductive Response where
  | received (candidate : Candidate)
  | transportError
  deriving DecidableEq

inductive Result where
  | reuse (candidate : Candidate)
  | save (candidate : Candidate)
  | validationFailed
  | transportFailed
  | noResponse
  deriving DecidableEq

def generate (accept : Candidate → Bool) : Nat → List Response → Result × List Response
  | 0, responses => (.validationFailed, responses)
  | _ + 1, [] => (.noResponse, [])
  | _ + 1, .transportError :: rest => (.transportFailed, rest)
  | fuel + 1, .received candidate :: rest =>
    if accept candidate then (.save candidate, rest) else generate accept fuel rest

def eligible (chunk : Chunk) (characters : List Nat) (stored : Checkpoint) : Bool :=
  decide (stored.chunk = chunk) && validate chunk.source characters stored.candidate

def extract (chunk : Chunk) (characters : List Nat) (stored : Option Checkpoint)
    (responses : List Response) : Result × List Response :=
  match stored with
  | some checkpoint =>
    if eligible chunk characters checkpoint then (.reuse checkpoint.candidate, responses)
    else generate (validate chunk.source characters) 3 responses
  | none => generate (validate chunk.source characters) 3 responses

theorem reuse_without_generation (chunk : Chunk) (characters : List Nat) (stored : Checkpoint)
    (responses : List Response) (h : eligible chunk characters stored = true) :
    extract chunk characters (some stored) responses = (.reuse stored.candidate, responses) := by
  simp [extract, h]

theorem same_current_candidate_validation (chunk : Chunk) (characters : List Nat)
    (candidate : Candidate) :
    eligible chunk characters ⟨chunk, candidate⟩ = validate chunk.source characters candidate := by
  simp [eligible]

theorem rejection_spends_one (accept : Candidate → Bool) (remaining : Nat)
    (candidate : Candidate) (rest : List Response) (h : accept candidate = false) :
    generate accept (remaining + 1) (.received candidate :: rest) =
      generate accept remaining rest := by
  simp [generate, h]

theorem transport_stops (accept : Candidate → Bool) (remaining : Nat) (rest : List Response) :
    generate accept (remaining + 1) (.transportError :: rest) = (.transportFailed, rest) := rfl

theorem three_rejections_leave_suffix (accept : Candidate → Bool) {a b c : Candidate}
    (rest : List Response) (ha : accept a = false) (hb : accept b = false)
    (hc : accept c = false) :
    generate accept 3 (.received a :: .received b :: .received c :: rest) =
      (.validationFailed, rest) := by
  simp [generate, ha, hb, hc]

theorem save_requires_accepted_response (accept : Candidate → Bool) (remaining : Nat)
    (responses : List Response) (candidate : Candidate)
    (h : (generate accept remaining responses).1 = .save candidate) :
    .received candidate ∈ responses ∧ accept candidate = true := by
  induction remaining generalizing responses with
  | zero => simp [generate] at h
  | succ remaining ih =>
    cases responses with
    | nil => simp [generate] at h
    | cons response rest =>
      cases response with
      | transportError => simp [generate] at h
      | received received =>
        by_cases valid : accept received = true
        · simp [generate, valid] at h
          subst candidate
          simp [valid]
        · simp [generate, valid] at h
          obtain ⟨present, accepted⟩ := ih rest h
          exact ⟨List.mem_cons_of_mem _ present, accepted⟩

theorem invalid_checkpoint_replacement (chunk : Chunk) (characters : List Nat)
    (stored : Checkpoint) (responses : List Response) (candidate : Candidate)
    (invalid : eligible chunk characters stored = false)
    (saved : (extract chunk characters (some stored) responses).1 = .save candidate) :
    .received candidate ∈ responses ∧ validate chunk.source characters candidate = true := by
  exact save_requires_accepted_response _ 3 responses candidate (by simpa [extract, invalid] using saved)

private def current : Chunk := ⟨1, 1, "v3", 1, 0, "Alice crossed the harbor"⟩
private def good : Candidate := ⟨"Alice crossed", true, [1]⟩
private def bad : Candidate := ⟨"Alice flew", true, [1]⟩

example : characterValidation [1] [1, 2, 1] = some [1] ∧
    characterValidation [1, 1] [1] = none := by decide

example : extract current [1] (some ⟨current, good⟩) [.transportError] =
    (.reuse good, [.transportError]) := by decide

example : extract current [1] (some ⟨current, bad⟩)
    [.received bad, .received bad, .received bad, .received good] =
      (.validationFailed, [.received good]) := by decide

example : extract current [1] (some ⟨{current with promptVersion := "v2"}, good⟩)
    [.received bad, .received good] = (.save good, []) := by decide

end NovelWorld.CatalogCheckpoint
