import Init

namespace HistoryVisibility

structure Scope where
  character : Nat
  reader : Nat
  novel : Nat
  deriving DecidableEq

inductive IdentityType where
  | self | character
  deriving DecidableEq

structure ReaderIdentity where
  kind : IdentityType
  character : Option Nat
  deriving DecidableEq

def sameReader (requested : Option Nat) (stored : ReaderIdentity) : Bool :=
  match requested with
  | none => decide (stored.kind = .self ∧ stored.character = none)
  | some id => decide (stored.kind = .character ∧ stored.character = some id)

structure Turn where
  id : Nat
  completed : Bool
  identity : ReaderIdentity
  chapter : Int
  persona : Option Int
  plainInputMatches : Bool

structure Message where
  scope : Scope
  turn : Option Nat
  chapter : Option Int

-- The plain-input predicate abstracts the SQL EXISTS subquery. The model
-- does not compute or reason about the digest.
def chatSQL (scope : Scope) (reader : Option Nat) (progress : Int)
    (includeChapterChat : Bool) (message : Message) (turn : Turn) : Bool :=
  match message.chapter, turn.persona with
  | some chapter, some persona =>
    decide (message.scope = scope ∧ message.turn = some turn.id) && turn.completed &&
      decide (1 ≤ persona ∧ persona ≤ progress ∧ persona ≤ turn.chapter ∧
        turn.chapter ≤ progress ∧ chapter = turn.chapter ∧ chapter ≤ progress) &&
      sameReader reader turn.identity && (includeChapterChat || turn.plainInputMatches)
  | _, _ => false

theorem chat_requires_committed_scoped_evidence
    {scope : Scope} {reader : Option Nat} {progress : Int} {guarded : Bool}
    {message : Message} {turn : Turn} :
    chatSQL scope reader progress guarded message turn = true ↔
      message.scope = scope ∧ message.turn = some turn.id ∧ turn.completed = true ∧
      sameReader reader turn.identity = true ∧
      (guarded = true ∨ turn.plainInputMatches = true) ∧
      ∃ source, turn.persona = some source ∧ message.chapter = some turn.chapter ∧
        1 ≤ source ∧ source ≤ turn.chapter ∧ turn.chapter ≤ progress := by
  cases hc : message.chapter <;> cases hp : turn.persona <;>
    simp [chatSQL, hc, hp]
  rename_i chapter persona
  constructor
  · rintro ⟨⟨⟨base, bounds⟩, identity⟩, access⟩
    obtain ⟨⟨scopeEq, joined⟩, completed⟩ := base
    obtain ⟨pos, _, inTurn, turnBound, chapterEq, _⟩ := bounds
    exact ⟨scopeEq, joined, completed, identity, access, chapterEq, pos, inTurn, turnBound⟩
  · rintro ⟨scopeEq, joined, completed, identity, access, chapterEq, pos, inTurn, turnBound⟩
    have bounds : 1 ≤ persona ∧ persona ≤ progress ∧ persona ≤ turn.chapter ∧
        turn.chapter ≤ progress ∧ chapter = turn.chapter ∧ chapter ≤ progress :=
      ⟨pos, by omega, inTurn, turnBound, chapterEq, by omega⟩
    exact ⟨⟨⟨⟨⟨scopeEq, joined⟩, completed⟩, bounds⟩, identity⟩, access⟩

def boundedHistorySQL (scope : Scope) (reader : Option Nat) (progress : Int)
    (includeChapterChat : Bool) (message : Message) (turn : Turn) : Bool :=
  match message.chapter, turn.persona with
  | some chapter, some persona =>
    decide (message.scope = scope ∧ message.turn = some turn.id) && turn.completed &&
      decide (1 ≤ persona ∧ persona ≤ turn.chapter ∧
        chapter = turn.chapter ∧ chapter ≤ progress) &&
      sameReader reader turn.identity && (includeChapterChat || turn.plainInputMatches)
  | _, _ => false

theorem bounded_history_matches_original
    (scope : Scope) (reader : Option Nat) (progress : Int) (includeChapterChat : Bool)
    (message : Message) (turn : Turn) :
    boundedHistorySQL scope reader progress includeChapterChat message turn =
      chatSQL scope reader progress includeChapterChat message turn := by
  apply Bool.eq_iff_iff.mpr
  rw [chat_requires_committed_scoped_evidence]
  cases hc : message.chapter <;> cases hp : turn.persona <;>
    simp [boundedHistorySQL, hc, hp]
  constructor
  · rintro ⟨⟨⟨⟨⟨scopeEq, joined⟩, completed⟩, pos, inTurn, chapterEq, reached⟩,
      identity⟩, access⟩
    exact ⟨scopeEq, joined, completed, identity, access, chapterEq, pos, inTurn, by omega⟩
  · rintro ⟨scopeEq, joined, completed, identity, access, chapterEq, pos, inTurn, reached⟩
    exact ⟨⟨⟨⟨⟨scopeEq, joined⟩, completed⟩, pos, inTurn, chapterEq, by omega⟩,
      identity⟩, access⟩

theorem character_history_requires_exact_character (id : Nat) (stored : ReaderIdentity) :
    sameReader (some id) stored = true ↔ stored = ⟨.character, some id⟩ := by
  cases stored
  simp [sameReader]

theorem self_history_requires_null_reader_character (stored : ReaderIdentity) :
    sameReader none stored = true ↔ stored = ⟨.self, none⟩ := by
  cases stored
  simp [sameReader]

-- find_recent and count use the same joined guard without the legacy-client restriction.
def boundedPersona (chapter persona : Option Int) (progress : Int) : Bool :=
  match chapter, persona with
  | some chapter, some persona => decide (1 ≤ chapter ∧ chapter ≤ progress ∧
      1 ≤ persona ∧ persona ≤ chapter)
  | _, _ => false

theorem prompt_recheck_of_joined_row {scope : Scope} {reader : Option Nat}
    {progress : Int} {guarded : Bool} {message : Message} {turn : Turn}
    (accepted : chatSQL scope reader progress guarded message turn = true) :
    boundedPersona message.chapter turn.persona progress = true := by
  obtain ⟨_, _, _, _, _, source, hpersona, hchapter, hpos, hsource, hprogress⟩ :=
    chat_requires_committed_scoped_evidence.mp accepted
  simp [boundedPersona, show 1 ≤ turn.chapter by omega, *]

structure Reading where
  reader : Nat
  novel : Nat
  chapter : Int
  displayIdentity : Option String
  identity : ReaderIdentity
  deviationMode : String
  deriving DecidableEq

def expectedViewMatches (expected : Option (Int × Option Nat)) (before : Reading) : Bool :=
  match expected with
  | none => true
  | some (chapter, reader) => decide (chapter = before.chapter ∧ reader = before.identity.character)

def returnHistory (before : Reading) (after : Option Reading) (rows : List α) : Option (List α) :=
  if after = some before then some rows else none

def readHistory (expected : Option (Int × Option Nat)) (before : Reading)
    (after : Option Reading) (rows : List α) : Option (List α) :=
  if expectedViewMatches expected before then returnHistory before after rows else none

theorem guarded_read_requires_same_view_and_recheck {chapter : Int} {reader : Option Nat}
    {before : Reading} {after : Option Reading} {rows : List α} :
    readHistory (some (chapter, reader)) before after rows = some rows ↔
      chapter = before.chapter ∧ reader = before.identity.character ∧ after = some before := by
  simp [readHistory, expectedViewMatches, returnHistory, and_assoc]

theorem changed_snapshot_withholds_history {before : Reading} {after : Option Reading}
    {rows : List α} (changed : after ≠ some before) : returnHistory before after rows = none := by
  simp [returnHistory, changed]

theorem recheck_after_rewind {before after : Reading} (rows : List α)
    (rewound : after.chapter < before.chapter) : returnHistory before (some after) rows = none := by
  apply changed_snapshot_withholds_history
  intro same
  have sameChapter := congrArg Reading.chapter (Option.some.inj same)
  omega

inductive Layer where
  | short | mid | long | permanent
  deriving DecidableEq

def derived (layer : Layer) : Bool := decide (layer = .mid ∨ layer = .long)

structure Memory where
  scope : Scope
  layer : Layer
  chapter : Option Int
  persona : Option Int
  hasEmbedding : Bool
  oldJourneyClass : Bool

def sqlBound (memory : Memory) (progress : Int) : Bool :=
  memory.chapter.any (fun chapter => decide (chapter ≤ progress)) &&
    (!derived memory.layer ||
      memory.persona.any (fun persona => decide (1 ≤ persona ∧ persona ≤ progress)))

def layerSQL (scope : Scope) (layer : Layer) (progress : Int) (memory : Memory) : Bool :=
  decide (memory.scope = scope ∧ memory.layer = layer) && sqlBound memory progress

def semanticSQL (scope : Scope) (progress : Int) (memory : Memory) : Bool :=
  decide (memory.scope = scope ∧ (memory.layer = .long ∨ memory.layer = .permanent)) &&
    sqlBound memory progress && memory.hasEmbedding &&
    !(decide (memory.layer = .permanent) && memory.oldJourneyClass)

def derivedPrompt (reader : Option Nat) (progress : Int) (memory : Memory) : Bool :=
  reader.isNone && derived memory.layer && boundedPersona memory.chapter memory.persona progress

theorem derived_prompt_requires_self_and_source {reader : Option Nat} {progress : Int}
    {memory : Memory} : derivedPrompt reader progress memory = true ↔
      reader = none ∧ (memory.layer = .mid ∨ memory.layer = .long) ∧
      ∃ chapter persona, memory.chapter = some chapter ∧ memory.persona = some persona ∧
        1 ≤ persona ∧ persona ≤ chapter ∧ chapter ≤ progress := by
  cases hchapter : memory.chapter <;> cases hpersona : memory.persona <;>
    simp [derivedPrompt, boundedPersona, derived, hchapter, hpersona]
  constructor
  · rintro ⟨⟨self, classification⟩, _, reached, pos, within⟩
    exact ⟨self, classification, pos, within, reached⟩
  · rintro ⟨self, classification, pos, within, reached⟩
    exact ⟨⟨self, classification⟩, by omega, reached, pos, within⟩

theorem character_omits_derived_memory (id : Nat) (progress : Int) (candidates : List Memory) :
    candidates.filter (derivedPrompt (some id) progress) = [] := by
  induction candidates with
  | nil => rfl
  | cons _ _ ih => simp [derivedPrompt, ih]

structure BranchEvent where
  reader : Nat
  novel : Nat
  chapter : Int
  actors : List Nat
  nonemptySummary : Bool
  deriving DecidableEq

def branchEligible (scope : Scope) (progress : Int) (event : BranchEvent) : Bool :=
  decide (event.reader = scope.reader ∧ event.novel = scope.novel ∧
    1 ≤ event.chapter ∧ event.chapter ≤ progress ∧ scope.character ∈ event.actors) &&
    event.nonemptySummary

theorem selected_branch_event_was_witnessed (scope : Scope) (progress : Int)
    (events : List BranchEvent) (event : BranchEvent) :
    event ∈ events.filter (branchEligible scope progress) ↔
      event ∈ events ∧ event.reader = scope.reader ∧ event.novel = scope.novel ∧
        1 ≤ event.chapter ∧ event.chapter ≤ progress ∧ scope.character ∈ event.actors ∧
        event.nonemptySummary = true := by
  simp [branchEligible, and_assoc]

structure WireEvent where
  chapter : Int
  actors : List Nat
  boundedSummary : Bool
  deriving DecidableEq

def orderedChapters : List WireEvent → Bool
  | [] => true
  | [_] => true
  | first :: second :: rest => decide (first.chapter ≤ second.chapter) &&
      orderedChapters (second :: rest)

def eventWithin (character : Nat) (source : Int) (event : WireEvent) : Bool :=
  decide (1 ≤ event.chapter ∧ event.chapter ≤ source ∧ event.actors = [character]) &&
    event.boundedSummary

def branchValid (character : Nat) (source : Int) (events : List WireEvent) : Bool :=
  decide (1 ≤ source ∧ events.length ≤ 4 ∧
    (events.getLast?.map WireEvent.chapter) = some source) &&
    orderedChapters events && events.all (eventWithin character source)

def branchPrompt (reader : IdentityType) (character : Nat) (source progress : Int) (events : List WireEvent) :
    Option (List WireEvent) :=
  if decide (reader = .self) && branchValid character source events && decide (source ≤ progress)
  then some events else none

theorem emitted_branch_events_stay_in_scope {reader : IdentityType} {character : Nat} {source progress : Int}
    {events visible : List WireEvent} (emitted : branchPrompt reader character source progress events = some visible)
    {event : WireEvent} (member : event ∈ visible) :
    reader = .self ∧ event ∈ events ∧ event.actors = [character] ∧ 1 ≤ event.chapter ∧
      event.chapter ≤ source ∧ event.chapter ≤ progress ∧ event.boundedSummary = true := by
  simp [branchPrompt, branchValid] at emitted
  obtain ⟨⟨⟨self, _, valid⟩, reached⟩, rfl⟩ := emitted
  have within := valid event member
  simp [eventWithin] at within
  exact ⟨self, member, within.1.2.2, within.1.1, within.1.2.1, by omega, within.2⟩

theorem branch_omitted_after_rewind (reader : IdentityType) (character : Nat) (source progress : Int)
    (events : List WireEvent) (rewound : progress < source) :
    branchPrompt reader character source progress events = none := by
  have future : ¬ source ≤ progress := by omega
  simp [branchPrompt, future]

private def scope : Scope := ⟨4, 5, 6⟩
private def message : Message := ⟨scope, some 1, some 4⟩
private def turn : Turn := ⟨1, true, ⟨.character, some 7⟩, 4, some 3, false⟩

example : chatSQL scope (some 7) 4 true message turn = true ∧
    chatSQL scope (some 7) 4 false message turn = false ∧
    chatSQL scope none 4 true message turn = false ∧
    chatSQL scope (some 9) 4 true message turn = false ∧
    chatSQL scope (some 7) 3 true message turn = false ∧
    chatSQL scope (some 7) 4 true { message with chapter := some 3 } turn = false ∧
    chatSQL scope (some 7) 4 true message { turn with persona := none } = false := by decide

example : chatSQL scope none 4 false message
    { turn with identity := ⟨.self, none⟩, plainInputMatches := true } = true := by decide

example : boundedHistorySQL scope (some 7) 5 true message
    { turn with persona := some 5 } = false := by decide

private def untrusted : Memory := ⟨scope, .long, some 2, some 3, true, false⟩
example : layerSQL scope .long 4 untrusted = true ∧ semanticSQL scope 4 untrusted = true ∧
    derivedPrompt none 4 untrusted = false ∧
    derivedPrompt none 4 { untrusted with persona := some 2 } = true ∧
    derivedPrompt (some 7) 4 { untrusted with persona := some 2 } = false := by decide

example : returnHistory ⟨5, 6, 4, none, ⟨.self, none⟩, "strict"⟩
    (some ⟨5, 6, 3, none, ⟨.self, none⟩, "strict"⟩) [message] = none := by decide

example : branchPrompt .self 4 3 3 [⟨2, [4], true⟩, ⟨3, [4], true⟩] =
    some [⟨2, [4], true⟩, ⟨3, [4], true⟩] ∧
    branchPrompt .self 4 3 2 [⟨2, [4], true⟩, ⟨3, [4], true⟩] = none ∧
    branchPrompt .self 4 3 3 [⟨3, [4, 8], true⟩] = none ∧
    branchPrompt .character 4 3 3 [⟨3, [4], true⟩] = none := by decide

end HistoryVisibility
