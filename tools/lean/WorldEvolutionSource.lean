import Init

namespace WorldEvolutionSource

structure Definition where
  id : Nat
  payload : Nat
  ownSources : List Nat := []
  deriving DecidableEq

structure Candidate where
  value : Definition
  citations : List Nat

def validCitations (upper : Nat) (candidate : Candidate) : Bool :=
  !candidate.citations.isEmpty && candidate.citations.length ≤ 256 &&
  candidate.citations.all (fun chapter => 1 ≤ chapter && chapter ≤ upper) &&
  decide (candidate.citations.Pairwise (· < ·)) &&
  candidate.value.ownSources.all (candidate.citations.contains ·)

def selectNew (admitted : List Nat) (upper : Nat) : List Nat → List Candidate → Option (List Definition)
  | _, [] => some []
  | seen, candidate :: rest =>
    let id := candidate.value.id
    if id ∈ seen then none
    else if id ∈ admitted then selectNew admitted upper (id :: seen) rest
    else if validCitations upper candidate then
      (selectNew admitted upper (id :: seen) rest).map (candidate.value :: ·)
    else none

def freshDefinitions (admitted : List Nat) (incoming : List Candidate) : List Definition :=
  (incoming.filter fun candidate => !(admitted.contains candidate.value.id)).map (·.value)

def checkedAppend (existing : List Definition) (upper : Nat) (incoming : List Candidate) :
    Option (List Definition) :=
  if incoming.length > 256 then none
  else (selectNew (existing.map Definition.id) upper [] incoming).map (existing ++ ·)

theorem selection_keeps_order (admitted seen : List Nat) (upper : Nat) (incoming : List Candidate)
    (out : List Definition) (accepted : selectNew admitted upper seen incoming = some out) :
    out = freshDefinitions admitted incoming := by
  induction incoming generalizing seen out with
  | nil => simpa [selectNew, freshDefinitions] using accepted.symm
  | cons candidate rest ih =>
    by_cases duplicate : candidate.value.id ∈ seen
    · simp [selectNew, duplicate] at accepted
    by_cases old : candidate.value.id ∈ admitted
    · simp [selectNew, duplicate, old] at accepted
      simpa [freshDefinitions, old] using ih _ out accepted
    by_cases citations : validCitations upper candidate
    · cases h : selectNew admitted upper (candidate.value.id :: seen) rest with
      | none => simp [selectNew, duplicate, old, citations, h] at accepted
      | some kept =>
        simp [selectNew, duplicate, old, citations, h] at accepted
        subst out
        simpa [freshDefinitions, old] using congrArg (candidate.value :: ·) (ih _ kept h)
    · simp [selectNew, duplicate, old, citations] at accepted

theorem append_has_old_prefix_and_new_order (existing out : List Definition) (upper : Nat)
    (incoming : List Candidate) (accepted : checkedAppend existing upper incoming = some out) :
    incoming.length ≤ 256 ∧ out = existing ++ freshDefinitions (existing.map Definition.id) incoming := by
  by_cases size : incoming.length > 256
  · simp [checkedAppend, size] at accepted
  cases h : selectNew (existing.map Definition.id) upper [] incoming with
  | none => simp [checkedAppend, size, h] at accepted
  | some kept =>
    simp [checkedAppend, size, h] at accepted
    exact ⟨by omega, accepted.symm.trans (congrArg (existing ++ ·) (selection_keeps_order _ _ _ _ _ h))⟩

theorem duplicate_candidate_rejected (admitted seen : List Nat) (upper : Nat) (candidate : Candidate)
    (rest : List Candidate) (seenBefore : candidate.value.id ∈ seen) :
    selectNew admitted upper seen (candidate :: rest) = none := by
  simp [selectNew, seenBefore]

theorem accepted_candidates_are_distinct (admitted seen : List Nat) (upper : Nat)
    (incoming : List Candidate) (out : List Definition)
    (accepted : selectNew admitted upper seen incoming = some out) :
    (incoming.map (·.value.id)).Nodup ∧ ∀ id ∈ incoming.map (·.value.id), id ∉ seen := by
  induction incoming generalizing seen out with
  | nil => simp
  | cons candidate rest ih =>
    let id := candidate.value.id
    have unseen : id ∉ seen := fun duplicate => by
      rw [duplicate_candidate_rejected admitted seen upper candidate rest duplicate] at accepted
      contradiction
    have follows : ∃ next, selectNew admitted upper (id :: seen) rest = some next := by
      by_cases old : id ∈ admitted
      · exact ⟨out, by simpa [selectNew, id, unseen, old] using accepted⟩
      · cases h : selectNew admitted upper (id :: seen) rest with
        | some next => exact ⟨next, rfl⟩
        | none =>
          by_cases valid : validCitations upper candidate <;>
            simp [selectNew, id, unseen, old, valid, h] at accepted
    obtain ⟨next, followed⟩ := follows
    obtain ⟨distinct, fresh⟩ := ih _ next followed
    constructor
    · exact List.nodup_cons.mpr ⟨fun duplicate => fresh id duplicate (by simp), distinct⟩
    · intro other member
      simp only [List.map_cons, List.mem_cons] at member
      rcases member with head | tail
      · simpa [head] using unseen
      · exact fun known => fresh other tail (by simp [known])

theorem citations_only_for_new_id (admitted seen : List Nat) (upper : Nat) (candidate : Candidate)
    (rest : List Candidate) (first : candidate.value.id ∉ seen) :
    (candidate.value.id ∈ admitted →
        selectNew admitted upper seen (candidate :: rest) =
          selectNew admitted upper (candidate.value.id :: seen) rest) ∧
    (candidate.value.id ∉ admitted → validCitations upper candidate = false →
        selectNew admitted upper seen (candidate :: rest) = none) := by
  constructor
  · intro old
    simp [selectNew, first, old]
  · intro new invalid
    simp [selectNew, first, new, invalid]

inductive Status where
  | scheduled | delayed | occurred | witnessed | assisted | prevented | redirected | obstructed
  deriving DecidableEq

structure Event where
  value : Definition
  sequence : Nat
  status : Status
  advancedAt : Option Nat
  deriving DecidableEq

def visited (event : Event) : Bool := event.advancedAt.isSome || event.status != .scheduled

theorem legacy_outcome_counts_as_visited (event : Event)
    (legacy : event.advancedAt = none) (outcome : event.status ≠ .scheduled) :
    visited event = true := by
  simp [visited, legacy, outcome]

def lastVisited : List Event → Nat
  | [] => 0
  | event :: rest =>
    if visited event then max event.sequence (lastVisited rest) else lastVisited rest

theorem visited_below_frontier (events : List Event) (event : Event)
    (present : event ∈ events) (advanced : visited event = true) :
    event.sequence ≤ lastVisited events := by
  induction events with
  | nil => simp at present
  | cons first rest ih =>
    simp only [List.mem_cons] at present
    rcases present with rfl | later
    · simp [lastVisited, advanced]
      omega
    · have h := ih later
      by_cases marked : visited first <;> simp [lastVisited, marked] <;> omega

def newEventsAdmissible (old incoming : List Event) : Bool :=
  incoming.all fun event => lastVisited old < event.sequence

def orderedEvents (events : List Event) : List Event :=
  events.mergeSort fun a b => decide (a.sequence ≤ b.sequence)

theorem added_after_visited (old incoming : List Event) (past added : Event)
    (known : past ∈ old) (advanced : visited past = true) (new : added ∈ incoming)
    (accepted : newEventsAdmissible old incoming = true) :
    past.sequence < added.sequence := by
  have lower := visited_below_frontier old past known advanced
  have upper := (List.all_eq_true.mp accepted) added new
  simp only [decide_eq_true_eq] at upper
  omega

theorem visited_order_survives_sort (old incoming : List Event)
    (ordered : old.Pairwise (fun a b => decide (a.sequence ≤ b.sequence))) :
    List.Sublist old (orderedEvents (old ++ incoming)) := by
  apply List.sublist_mergeSort
  · intro a b c ab bc
    simp only [decide_eq_true_eq] at *
    omega
  · intro a b
    simp
    omega
  · exact ordered
  · exact List.sublist_append_left _ _

structure Snapshot where
  turn : Nat
  source : Nat
  version : Nat
  checkpoint : Nat
  definitions : List Definition
  events : List Event
  deriving DecidableEq

structure Command where
  turn : Nat
  previousSource : Nat
  target : Nat

structure Delta where
  version : Nat
  checkpoint : Nat
  previousSource : Nat
  target : Nat
  definitions : List Candidate
  events : List (Candidate × Nat)

def extend (old : Snapshot) (cmd : Command) (delta : Delta) : Option Snapshot := do
  if cmd.turn ≠ old.turn || cmd.previousSource ≠ old.source || cmd.previousSource < 1 ||
      cmd.target ≠ cmd.previousSource + 1 || delta.version ≠ old.version || delta.checkpoint ≠ old.checkpoint ||
      delta.previousSource ≠ cmd.previousSource || delta.target ≠ cmd.target then none
  else
    let definitions ← checkedAppend old.definitions cmd.target delta.definitions
    if delta.events.length > 256 then none else
    let known := old.events.map (·.value.id)
    let fresh ← selectNew known cmd.target [] (delta.events.map Prod.fst)
    let additions := (delta.events.filter fun candidate =>
      fresh.any fun defn => defn.id == candidate.1.value.id).map
      (fun (candidate, seq) => (⟨candidate.value, seq, .scheduled, none⟩ : Event))
    if newEventsAdmissible old.events additions then
      let events := orderedEvents (old.events ++ additions)
      if definitions.length ≤ 256 && events.length ≤ 256 &&
          events.Pairwise (fun a b => a.sequence < b.sequence) && events.all (fun event => 0 < event.sequence) then
        some { old with source := cmd.target, definitions := definitions, events := events }
      else none
    else none

def apply (old : Snapshot) (cmd : Command) (delta : Delta) : Snapshot × Bool :=
  match extend old cmd delta with
  | none => (old, false)
  | some updated => (updated, true)

theorem rejected_delta_is_atomic (old : Snapshot) (cmd : Command) (delta : Delta)
    (result : (apply old cmd delta).2 = false) : (apply old cmd delta).1 = old := by
  cases h : extend old cmd delta <;> simp_all [apply]

def legacy : Event := ⟨⟨9, 0, [1]⟩, 7, .occurred, none⟩
def knownPlace : Definition := ⟨2, 7, []⟩
def before : Snapshot := ⟨4, 1, 2, 1, [knownPlace], [legacy]⟩
def command : Command := ⟨4, 1, 2⟩
def newPlace : Candidate := ⟨⟨3, 5, []⟩, [2]⟩
def delta : Delta := ⟨2, 1, 1, 2, [newPlace], []⟩
def earlierEvent : Candidate × Nat := (⟨⟨10, 0, [2]⟩, [2]⟩, 6)

example : (apply before command delta).1.definitions = [knownPlace, newPlace.value] := by decide +kernel
example : (apply before command { delta with events := [earlierEvent] }) = (before, false) := by decide
example : (apply before command { delta with events := [(earlierEvent.1, 8)] }).2 = true := by
  simp [apply, extend, before, command, delta, newPlace, earlierEvent, legacy, knownPlace,
    checkedAppend, selectNew, validCitations, newEventsAdmissible, lastVisited,
    visited, orderedEvents]
example : checkedAppend [knownPlace] 2 [⟨⟨2, 8, []⟩, [3]⟩, newPlace] =
    some [knownPlace, newPlace.value] := by decide
example : checkedAppend [knownPlace] 2 [⟨⟨2, 8, []⟩, [3]⟩, ⟨knownPlace, [1]⟩] = none := by decide
theorem oversized_delta_rejected (existing : List Definition) (upper : Nat) (incoming : List Candidate)
    (oversized : 256 < incoming.length) : checkedAppend existing upper incoming = none := by
  simp [checkedAppend, oversized]

end WorldEvolutionSource
