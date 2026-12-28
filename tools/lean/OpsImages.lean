import Init

namespace OpsImages

inductive Kind where
  | tag | sha256Digest | otherDigest
  deriving DecidableEq

structure Reference where
  repository : Nat
  name : Nat
  kind : Kind
  deriving DecidableEq

structure Image where
  id : Nat
  tags : List Reference
  digests : List Reference

abbrev Owned := List (Reference × Option Nat)

def expectedId (owned : Owned) (ref : Reference) : Option Nat :=
  (owned.find? fun entry => entry.1 == ref).bind Prod.snd

def exactReference (owned : Owned) (image : Image) (ref : Reference) : Bool :=
  if ref.kind = .tag then
    image.tags.contains ref && !image.digests.any (fun digest =>
      digest.repository == ref.repository && expectedId owned digest != some image.id)
  else
    image.digests.contains ref && !image.tags.any (fun tag => tag.repository == ref.repository)

def alternateReference (image : Image) (ref : Reference) : Bool :=
  image.tags.any (· != ref) ||
  image.digests.any (fun digest => digest != ref && digest.repository != ref.repository)

def mayRemove (owned : Owned) (sources : List Nat) (ref : Reference) (observed : Option Image) : Bool :=
  match observed with
  | none => false
  | some image =>
    expectedId owned ref == some image.id && exactReference owned image ref &&
    (!sources.contains image.id || alternateReference image ref)

theorem removal_requires_recorded_identity_and_exact_reference
    (owned : Owned) (sources : List Nat) (ref : Reference) (image : Image)
    (eligible : mayRemove owned sources ref (some image) = true) :
    expectedId owned ref = some image.id ∧
    (ref.kind = .tag → ref ∈ image.tags) ∧ (ref.kind ≠ .tag → ref ∈ image.digests) := by
  obtain ⟨paired, _⟩ := Bool.and_eq_true_iff.mp eligible
  obtain ⟨identity, refOK⟩ := Bool.and_eq_true_iff.mp paired
  refine ⟨by simpa using identity, ?_, ?_⟩
  · intro tag
    exact List.contains_iff_mem.mp (Bool.and_eq_true_iff.mp (by
      simpa only [exactReference, tag, ite_true] using refOK)).1
  · intro digest
    exact List.contains_iff_mem.mp (Bool.and_eq_true_iff.mp (by
      simpa only [exactReference, digest, ite_false] using refOK)).1

theorem a_source_image_requires_another_reference
    (owned : Owned) (sources : List Nat) (ref : Reference) (image : Image)
    (source : image.id ∈ sources) (eligible : mayRemove owned sources ref (some image) = true) :
    (∃ tag ∈ image.tags, tag ≠ ref) ∨
    (∃ digest ∈ image.digests, digest ≠ ref ∧ digest.repository ≠ ref.repository) := by
  have keep := (Bool.and_eq_true_iff.mp eligible).2
  simpa [alternateReference, source] using keep

theorem tag_in_the_repository_blocks_digest_removal
    (owned : Owned) (sources : List Nat) (ref tag : Reference) (image : Image)
    (digest : ref.kind ≠ .tag) (present : tag ∈ image.tags)
    (same : tag.repository = ref.repository) :
    mayRemove owned sources ref (some image) = false := by
  have stillTagged : image.tags.any (fun t => t.repository == ref.repository) = true :=
    List.any_eq_true.mpr ⟨tag, present, by simp [same]⟩
  simp [mayRemove, exactReference, digest, stillTagged]

def residual (owned : Owned) (ref : Reference) : Bool :=
  owned.any (fun entry => entry.1 == ref) ||
    (ref.kind == .sha256Digest && owned.any (fun entry =>
      entry.1.kind == .tag && entry.1.repository == ref.repository))

theorem unrecorded_digest_survives_tag_loss_in_inventory
    (owned : Owned) (tag digest : Reference) (expected : Option Nat)
    (tracked : (tag, expected) ∈ owned) (tagged : tag.kind = .tag)
    (hashed : digest.kind = .sha256Digest) (same : tag.repository = digest.repository) :
    residual owned digest = true := by
  have found : owned.any (fun entry =>
      entry.1.kind == .tag && entry.1.repository == digest.repository) = true :=
    List.any_eq_true.mpr ⟨(tag, expected), tracked, by simp [tagged, same]⟩
  simp [residual, hashed, found]

inductive Verdict where
  | clean | residual | unproven
  deriving DecidableEq

inductive RemovalResult where
  | acknowledged | failed | unknown
  deriving DecidableEq

def verify (owned : Owned) (_ : List RemovalResult) (inventory : Option (List Reference)) : Verdict :=
  if owned.isEmpty then .clean else
  match inventory with
  | none => .unproven
  | some refs => if refs.any (residual owned) then .residual else .clean

theorem uncertain_commands_do_not_change_inventory_verdict (owned : Owned)
    (first second : List RemovalResult) (inventory : Option (List Reference)) :
    verify owned first inventory = verify owned second inventory := rfl

theorem a_residual_reference_prevents_clean_verdict (owned : Owned) (commands : List RemovalResult)
    (inventory : List Reference) (ref : Reference) (tracked : owned.isEmpty = false)
    (present : ref ∈ inventory) (remaining : residual owned ref = true) :
    verify owned commands (some inventory) = .residual := by
  simp [verify, tracked, List.any_eq_true.mpr ⟨ref, present, remaining⟩]

theorem unavailable_inventory_cannot_confirm_cleanup (owned : Owned)
    (commands : List RemovalResult) (tracked : owned.isEmpty = false) :
    verify owned commands none = .unproven := by
  simp [verify, tracked]

def verifiedImageCleanup (owned : Owned) (commands : List RemovalResult)
    (inventory : Option (List Reference)) (sources : List (Reference × Nat))
    (currentId : Reference → Option Nat) : Bool :=
  verify owned commands inventory == .clean &&
  sources.all (fun source => currentId source.1 == some source.2)

theorem clean_image_stage_rechecks_original_source_id
    (owned : Owned) (commands : List RemovalResult) (inventory : Option (List Reference))
    (sources : List (Reference × Nat)) (currentId : Reference → Option Nat)
    (verified : verifiedImageCleanup owned commands inventory sources currentId = true)
    (source : Reference × Nat) (saved : source ∈ sources) :
    verify owned commands inventory = .clean ∧ currentId source.1 = some source.2 := by
  obtain ⟨clean, checked⟩ := Bool.and_eq_true_iff.mp verified
  exact ⟨by simpa using clean, by simpa using List.all_eq_true.mp checked source saved⟩

def fixtureTag : Reference := ⟨7, 8, .tag⟩
def publishedDigest : Reference := ⟨7, 9, .sha256Digest⟩
def sourceTag : Reference := ⟨11, 12, .tag⟩
def recorded : Owned := [(fixtureTag, some 1)]

example : mayRemove recorded [1] fixtureTag (some ⟨1, [fixtureTag], []⟩) = false := by decide
example : mayRemove recorded [1] fixtureTag (some ⟨1, [fixtureTag, sourceTag], []⟩) = true :=
  by decide
example : mayRemove recorded [] fixtureTag (some ⟨2, [fixtureTag], []⟩) = false := by decide
example : mayRemove recorded [] fixtureTag (some ⟨1, [fixtureTag], [publishedDigest]⟩) = false :=
  by decide
example : verify recorded [.unknown] (some [publishedDigest]) = .residual := by decide
example : verify recorded [.unknown] (some [sourceTag]) = .clean := by decide
example : verify recorded [.acknowledged] none = .unproven := by decide

end OpsImages
