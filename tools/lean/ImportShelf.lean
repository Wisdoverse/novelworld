import Init

namespace ImportShelf

def partition (confirmed uncertain : Nat) (files : List File) :
    List File × List File × List File :=
  (files.take confirmed, (files.drop confirmed).take uncertain,
    (files.drop confirmed).drop uncertain)

theorem partition_preserves_order (confirmed uncertain : Nat) (files : List File) :
    let (accepted, unknown, remainder) := partition confirmed uncertain files
    accepted ++ unknown ++ remainder = files := by
  simp only [partition]
  rw [List.append_assoc, List.take_append_drop, List.take_append_drop]

theorem partition_recovers_exact_regions (accepted unknown remainder : List File) :
    partition accepted.length unknown.length (accepted ++ unknown ++ remainder) =
      (accepted, unknown, remainder) := by
  simp [partition, List.append_assoc]

theorem uncertain_request_excludes_only_its_files :
    partition 2 2 ["a", "b", "c", "d", "e"] = (["a", "b"], ["c", "d"], ["e"]) := by
  decide

inductive RetryOutcome where
  | accepted
  | refused
  deriving DecidableEq

inductive RetrySignal where
  | start
  | finish (outcome : RetryOutcome)

structure RetryEvent where
  book : Nat
  signal : RetrySignal

structure RetryCard where
  pending : Bool
  notices : List RetryOutcome

def retryCardStep (card : RetryCard) : RetrySignal → RetryCard
  | .start => if card.pending then card else { card with pending := true }
  | .finish outcome =>
    if card.pending then ⟨false, card.notices ++ [outcome]⟩ else card

def keyedRetry (cards : Nat → RetryCard) (event : RetryEvent) (book : Nat) : RetryCard :=
  if book = event.book then retryCardStep (cards book) event.signal else cards book

theorem retry_history_projects (events : List RetryEvent) (cards : Nat → RetryCard) (book : Nat) :
    (events.foldl keyedRetry cards) book =
      (events.filterMap fun event => if book = event.book then some event.signal else none).foldl
        retryCardStep (cards book) := by
  induction events generalizing cards with
  | nil => rfl
  | cons event events ih =>
    simp only [List.foldl_cons, List.filterMap_cons]
    rw [ih]
    by_cases same : book = event.book <;> simp [same, keyedRetry]

theorem pending_retry_keeps_current_attempt (card : RetryCard) (busy : card.pending = true) :
    retryCardStep card .start = card := by
  simp [retryCardStep, busy]

theorem retry_finish_notifies_once (card : RetryCard) (outcome : RetryOutcome)
    (busy : card.pending = true) :
    let completed := retryCardStep card (.finish outcome)
    completed.pending = false ∧
      completed.notices = card.notices ++ [outcome] ∧
      retryCardStep completed (.finish outcome) = completed := by
  simp [retryCardStep, busy]

-- The shared observer retains only the latest submitted book.
def sharedRetry (state : Option Nat × List (Nat × RetryOutcome))
    (event : RetryEvent) : Option Nat × List (Nat × RetryOutcome) :=
  match event.signal with
  | .start => (some event.book, state.2)
  | .finish outcome =>
    if state.1 = some event.book then (none, state.2 ++ [(event.book, outcome)]) else state

theorem shared_retry_loses_first_book :
    let starts : List RetryEvent := [⟨1, .start⟩, ⟨2, .start⟩]
    let events := starts ++ [⟨1, .finish .refused⟩, ⟨2, .finish .accepted⟩]
    let empty : Nat → RetryCard := fun _ => ⟨false, []⟩
    ((starts.foldl keyedRetry empty) 1).pending = true ∧
    (starts.foldl sharedRetry (none, [])).1 = some 2 ∧
    ((events.foldl keyedRetry empty) 1).notices = [.refused] ∧
    ((events.foldl keyedRetry empty) 2).notices = [.accepted] ∧
    (events.foldl sharedRetry (none, [])).2 = [(2, .accepted)] := by decide

structure ShelfRemoval where
  mount : Nat
  reader : Nat
  book : Nat
  activeMount : Option Nat
  currentReader : Option Nat
  outcome : RetryOutcome

def ShelfRemoval.notice (settled : ShelfRemoval) : Option (Nat × RetryOutcome) :=
  if settled.activeMount = some settled.mount ∧ settled.currentReader = some settled.reader then
    some (settled.book, settled.outcome)
  else none

theorem shelf_removal_suppresses_stale (settled : ShelfRemoval)
    (stale : settled.activeMount ≠ some settled.mount ∨ settled.currentReader ≠ some settled.reader) :
    settled.notice = none := by
  rcases stale with gone | switched
  · simp [ShelfRemoval.notice, gone]
  · simp [ShelfRemoval.notice, switched]

theorem shelf_removals_notify_in_order (settled : List ShelfRemoval)
    (current : ∀ item ∈ settled,
      item.activeMount = some item.mount ∧ item.currentReader = some item.reader) :
    settled.filterMap ShelfRemoval.notice = settled.map fun item => (item.book, item.outcome) := by
  induction settled with
  | nil => rfl
  | cons item rest ih =>
    have head := current item (by simp)
    have tail := ih (fun other mem => current other (List.mem_cons_of_mem item mem))
    rw [List.filterMap_cons, List.map_cons]
    have notice : item.notice = some (item.book, item.outcome) := by simp [ShelfRemoval.notice, head]
    simp [notice, tail]

theorem shelf_removal_handoff_before_remount :
    (⟨1, 1, 1, some 1, some 2, .accepted⟩ : ShelfRemoval).notice = none := by decide

theorem shelf_removal_after_unmount :
    (⟨1, 1, 2, none, some 1, .refused⟩ : ShelfRemoval).notice = none := by decide

end ImportShelf
