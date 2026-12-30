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

theorem first_accepted_iff (accept : Candidate → Bool) (remaining : Nat)
    (responses : List Response) (candidate : Candidate) (suffix : List Response) :
    generate accept remaining responses = (.save candidate, suffix) ↔
      ∃ rejected : List Candidate,
        responses = rejected.map Response.received ++ (.received candidate :: suffix) ∧
        rejected.length < remaining ∧ (∀ r ∈ rejected, accept r = false) ∧
        accept candidate = true := by
  constructor
  · intro saved
    induction remaining generalizing responses with
    | zero => simp [generate] at saved
    | succ remaining ih =>
      cases responses with
      | nil => simp [generate] at saved
      | cons response rest =>
        cases response with
        | transportError => simp [generate] at saved
        | received first =>
          by_cases valid : accept first = true
          · simp [generate, valid] at saved
            obtain ⟨rfl, rfl⟩ := saved
            exact ⟨[], by simp, by simp, by simp, valid⟩
          · have bad : accept first = false := Bool.eq_false_iff.mpr valid
            have next : generate accept remaining rest = (.save candidate, suffix) := by
              simpa [generate, bad] using saved
            obtain ⟨rejected, rfl, allowed, allRejected, accepted⟩ := ih rest next
            refine ⟨first :: rejected, rfl, Nat.succ_lt_succ allowed, ?_, accepted⟩
            intro r member
            rcases List.mem_cons.mp member with rfl | tail
            · exact bad
            · exact allRejected r tail
  · rintro ⟨rejected, rfl, allowed, allRejected, accepted⟩
    induction rejected generalizing remaining with
    | nil =>
      cases remaining with
      | zero => simp at allowed
      | succ remaining => simp [generate, accepted]
    | cons first rejected ih =>
      cases remaining with
      | zero => simp at allowed
      | succ remaining =>
        have bad := allRejected first (by simp)
        simp only [List.map_cons, List.cons_append, rejection_spends_one _ _ _ _ bad]
        exact ih remaining (by simpa using allowed) (fun r hr => allRejected r (by simp [hr]))

theorem save_requires_accepted_response (accept : Candidate → Bool) (remaining : Nat)
    (responses : List Response) (candidate : Candidate)
    (h : (generate accept remaining responses).1 = .save candidate) :
    .received candidate ∈ responses ∧ accept candidate = true := by
  have saved : generate accept remaining responses =
      (.save candidate, (generate accept remaining responses).2) := Prod.ext h rfl
  obtain ⟨_, history, _, _, accepted⟩ :=
    (first_accepted_iff accept remaining responses candidate _).mp saved
  exact ⟨by rw [history]; simp, accepted⟩

theorem invalid_checkpoint_starts_generation (chunk : Chunk) (characters : List Nat)
    (stored : Checkpoint) (responses : List Response)
    (invalid : eligible chunk characters stored = false) :
    extract chunk characters (some stored) responses =
      generate (validate chunk.source characters) 3 responses := by
  simp [extract, invalid]

theorem invalid_checkpoint_replacement (chunk : Chunk) (characters : List Nat)
    (stored : Checkpoint) (responses : List Response) (candidate : Candidate)
    (invalid : eligible chunk characters stored = false)
    (saved : (extract chunk characters (some stored) responses).1 = .save candidate) :
    .received candidate ∈ responses ∧ validate chunk.source characters candidate = true := by
  exact save_requires_accepted_response _ 3 responses candidate
    (by simpa only [invalid_checkpoint_starts_generation chunk characters stored responses invalid]
      using saved)

private def current : Chunk := ⟨1, 1, "v3", 1, 0, "Alice crossed the harbor"⟩
private def good : Candidate := ⟨"Alice crossed", true, [1]⟩
private def bad : Candidate := ⟨"Alice flew", true, [1]⟩
private def later : Candidate := ⟨"the harbor", true, [1]⟩

example : characterValidation [1] [1, 2, 1] = some [1] ∧
    characterValidation [1, 1] [1] = none := by decide

example : extract current [1] (some ⟨current, good⟩) [.transportError] =
    (.reuse good, [.transportError]) := by decide

example : extract current [1] (some ⟨current, bad⟩)
    [.received bad, .received bad, .received bad, .received good] =
      (.validationFailed, [.received good]) := by decide

example : extract current [1] (some ⟨{current with promptVersion := "v2"}, good⟩)
    [.received bad, .received good, .received later] = (.save good, [.received later]) := by decide

end NovelWorld.CatalogCheckpoint
