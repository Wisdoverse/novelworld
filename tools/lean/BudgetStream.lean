import Init

namespace BudgetStream

inductive Finish where
  | ongoing | stop | noChoices | rejected
  deriving DecidableEq

inductive Usage where
  | absent | valid (tokens : Nat) | invalid
  deriving DecidableEq

inductive Frame where
  | ignored | invalid | done
  | message (finish : Finish) (usage : Usage)

inductive Terminal where
  | finished | incomplete | parseFailure | duplicateUsage | evidenceFailure
  deriving DecidableEq

def isFinalUsage (finish : Finish) : Bool :=
  finish == .stop || finish == .noChoices

-- Usage is decoded before suppression. A rejected frame publishes none of its events.
def decode (cumulative : Bool) : List Frame → List Nat × Terminal
  | [] => ([], .incomplete)
  | .ignored :: rest => decode cumulative rest
  | .invalid :: _ => ([], .parseFailure)
  | .done :: _ => ([], .finished)
  | .message .rejected _ :: _ => ([], .parseFailure)
  | .message _ .invalid :: _ => ([], .parseFailure)
  | .message _ .absent :: rest => decode cumulative rest
  | .message finish (.valid tokens) :: rest =>
    let next := decode cumulative rest
    if !cumulative || isFinalUsage finish then (tokens :: next.1, next.2)
    else next

def observe (budgeted : Bool) (settlementAcknowledged : Bool) (raw : List Nat × Terminal) : Terminal :=
  match raw.1 with
  | _ :: _ :: _ => .duplicateUsage
  | first =>
    if raw.2 ≠ .finished then raw.2
    else if budgeted && (first.isEmpty || !settlementAcknowledged) then .evidenceFailure
    else .finished

theorem ongoing_is_not_cumulative_usage (tokens : Nat) (rest : List Frame) :
    decode true (.message .ongoing (.valid tokens) :: rest) = decode true rest := rfl

theorem ordinary_keeps_ongoing_usage (tokens : Nat) (rest : List Frame) :
    decode false (.message .ongoing (.valid tokens) :: rest) =
      (tokens :: (decode false rest).1, (decode false rest).2) := rfl

theorem malformed_ongoing_usage_is_not_suppressed (rest : List Frame) :
    decode true (.message .ongoing .invalid :: rest) = ([], .parseFailure) := rfl

theorem final_usage_frame_is_not_completion (mode : Bool) (tokens : Nat) :
    decode mode [.message .stop (.valid tokens)] = ([tokens], .incomplete) := by
  cases mode <;> rfl

def nonreportingFrame : Frame → Prop
  | .ignored | .message .ongoing (.valid _) | .message .ongoing .absent
  | .message .stop .absent | .message .noChoices .absent => True
  | _ => False

theorem cumulative_prefix (prefixFrames rest : List Frame)
    (valid : ∀ frame ∈ prefixFrames, nonreportingFrame frame) :
    decode true (prefixFrames ++ rest) = decode true rest := by
  induction prefixFrames with
  | nil => rfl
  | cons frame tail ih =>
    have head := valid frame (by simp)
    have suffix := ih (fun f mem => valid f (by simp [mem]))
    cases frame with
    | ignored => exact suffix
    | invalid | done => contradiction
    | message finish usage =>
      cases finish <;> cases usage <;>
        simp_all [nonreportingFrame, decode, isFinalUsage]

theorem cumulative_exact_terminal_report (prefixFrames tail : List Frame) (finish : Finish)
    (terminal : Nat) (validPrefix : ∀ frame ∈ prefixFrames, nonreportingFrame frame)
    (finalUsage : isFinalUsage finish = true) :
    decode true (prefixFrames ++ (.message finish (.valid terminal) :: .done :: tail)) =
      ([terminal], .finished) := by
  rw [cumulative_prefix _ _ validPrefix]
  cases finish <;> simp_all [decode, isFinalUsage]

theorem budgeted_finished_requires_one_usage_and_ack
    (ack : Bool) (usage : List Nat) (terminal : Terminal)
    (finished : observe true ack (usage, terminal) = .finished) :
    ∃ tokens, usage = [tokens] ∧ terminal = .finished ∧ ack = true := by
  cases usage with
  | nil => cases terminal <;> simp [observe] at finished
  | cons tokens rest =>
    cases rest with
    | nil =>
      cases ack <;> cases terminal <;> simp [observe] at finished
      exact ⟨tokens, rfl, rfl, rfl⟩
    | cons more rest => simp [observe] at finished

def duplicateTerminalFrames : List Frame :=
  [.message .stop (.valid 10), .message .noChoices (.valid 11), .done]

example : decode true duplicateTerminalFrames = ([10, 11], .finished) := by decide
example : observe true true (decode true duplicateTerminalFrames) = .duplicateUsage := by decide
example : observe true true (decode true [.message .stop (.valid 12)]) = .incomplete := by decide
example : observe true true (decode true [.done]) = .evidenceFailure := by decide
example : observe true false (decode true [.message .stop (.valid 12), .done]) =
    .evidenceFailure := by decide
example : observe true true (decode true [.message .stop (.valid 12), .done]) = .finished := by decide
example : observe false false (decode false [.done]) = .finished := by decide

def cumulativeTranscript : List Frame :=
  [.message .ongoing (.valid 84), .message .ongoing (.valid 85),
   .message .ongoing (.valid 86), .message .stop (.valid 233), .done]

example : decode true cumulativeTranscript = ([233], .finished) := by decide
example : decode false cumulativeTranscript = ([84, 85, 86, 233], .finished) := by decide

def markerSuffix [DecidableEq α] (previous current : List α) : Option (List α) :=
  if current.take previous.length = previous then some (current.drop previous.length) else none

theorem markerSuffix_exact [DecidableEq α] (previous current suffix : List α) :
    markerSuffix previous current = some suffix ↔ current = previous ++ suffix := by
  constructor
  · intro accepted
    unfold markerSuffix at accepted
    split at accepted
    · rename_i hprefix
      calc
        current = current.take previous.length ++ current.drop previous.length :=
          (List.take_append_drop previous.length current).symm
        _ = previous ++ suffix := by rw [hprefix, Option.some.inj accepted]
    · contradiction
  · rintro rfl
    simp [markerSuffix]

theorem markerRewriteRejected [DecidableEq α] (previous current : List α)
    (changed : current.take previous.length ≠ previous) :
    markerSuffix previous current = none := by simp [markerSuffix, changed]

example : markerSuffix [1] [2, 1] = none := by decide

end BudgetStream
