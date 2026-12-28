import Init

namespace PublicRetainedSource

def cap : Nat := 32 * 1024 * 1024

def buffered (length : Nat) : Nat := min length (cap + 1)

theorem one_extra_byte_bounds_every_read (length : Nat) :
    buffered length ≤ cap + 1 ∧
    (length ≤ cap → buffered length = length) ∧
    (cap < length → buffered length = cap + 1) := by
  unfold buffered
  omega

theorem buffered_prefix_preserves_all_fitting_bytes (bytes : List UInt8)
    (fits : bytes.length ≤ cap) : bytes.take (cap + 1) = bytes := by
  apply List.take_of_length_le
  omega

theorem buffered_prefix_has_observed_length (bytes : List UInt8) :
    (bytes.take (cap + 1)).length = buffered bytes.length := by
  simp [buffered, Nat.min_comm]

inductive Body where
  | available (length : Nat)
  | readFailed
  deriving DecidableEq

inductive ObjectResponse where
  | serviceError (status : Nat) (code : Option String)
  | transportFailure
  | object (body : Body)
  deriving DecidableEq

inductive StorageRead where
  | absent | unavailable | present (bytes : Nat)
  deriving DecidableEq

def read (response : ObjectResponse) : StorageRead :=
  match response with
  | .serviceError _ code =>
    if code = some "NoSuchKey" then .absent else .unavailable
  | .transportFailure | .object .readFailed => .unavailable
  | .object (.available length) =>
    let bytes := buffered length
    if bytes > cap then .unavailable else .present bytes

theorem read_accepts_exactly_complete_bodies_within_cap (length : Nat) :
    read (.object (.available length)) =
      (if length ≤ cap then .present length else .unavailable) := by
  obtain ⟨_, fits, excess⟩ := one_extra_byte_bounds_every_read length
  by_cases bounded : length ≤ cap
  · simp [read, fits bounded, Nat.not_lt_of_ge bounded, bounded]
  · have tooLarge := excess (by omega)
    simp [read, tooLarge, bounded]

theorem only_missing_key_is_absent (response : ObjectResponse) :
    read response = .absent ↔ ∃ status, response = .serviceError status (some "NoSuchKey") := by
  cases response with
  | serviceError status code =>
    by_cases exactCode : code = some "NoSuchKey" <;> simp [read, exactCode]
  | transportFailure => simp [read]
  | object body =>
    cases body with
    | readFailed => simp [read]
    | available length => simp [read]; split <;> simp

inductive Parse where
  | accepted | invalidSource | processingBudget | taskUnavailable
  deriving DecidableEq

inductive Replay where
  | resumed | missing | storageUnavailable | invalid | processingBudget | unknown
  deriving DecidableEq

def replay (hasKey hasStorage : Bool) (response : ObjectResponse) (parsed : Parse) : Replay :=
  if !hasKey || !hasStorage then .missing else
  match read response with
  | .absent => .missing
  | .unavailable => .storageUnavailable
  | .present _ =>
    match parsed with
    | .accepted => .resumed
    | .invalidSource => .invalid
    | .processingBudget => .processingBudget
    | .taskUnavailable => .unknown

inductive Guidance where
  | importMissing | retryStorage | importInvalid | importShorter | retryUnknown
  deriving DecidableEq

def guidance (result : Replay) : Option Guidance :=
  match result with
  | .resumed => none
  | .missing => some .importMissing
  | .storageUnavailable => some .retryStorage
  | .invalid => some .importInvalid
  | .processingBudget => some .importShorter
  | .unknown => some .retryUnknown

theorem unavailable_storage_preserves_retry_guidance (response : ObjectResponse) (parsed : Parse)
    (unavailable : read response = .unavailable) :
    guidance (replay true true response parsed) = some .retryStorage := by
  simp [replay, unavailable, guidance]

theorem parse_task_failure_retains_unknown_guidance (length : Nat) (bounded : length ≤ cap) :
    guidance (replay true true (.object (.available length)) .taskUnavailable) =
      some .retryUnknown := by
  simp [replay, read_accepts_exactly_complete_bodies_within_cap, bounded, guidance]

example : read (.serviceError 404 (some "NoSuchKey")) = .absent := by decide
example : read (.serviceError 404 (some "NoSuchBucket")) = .unavailable := by decide
example : read (.serviceError 404 none) = .unavailable := by decide
example : read (.object .readFailed) = .unavailable := by decide
example : read (.object (.available 0)) = .present 0 := by decide
example : read (.object (.available cap)) = .present cap := by decide
example : read (.object (.available (cap + 1))) = .unavailable := by decide
example : guidance (replay false true (.object (.available 1)) .accepted) = some .importMissing :=
  by decide

end PublicRetainedSource
