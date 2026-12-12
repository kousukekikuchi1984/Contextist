namespace Contextist.AgentOperations

structure Work where
  head : Nat
  generation : Nat
  mandatory : List Nat
  checkpoint : Option Nat

/-- A fresh initialization. Exact receipt replay is a separate, state-preserving operation. -/
def initializeWork (allowed : Bool) (saved : Option Work) : Option Work :=
  match allowed, saved with
  | true, none => some ⟨1, 1, [], none⟩
  | _, _ => none

theorem initialize_existing (allowed : Bool) (work : Work) :
    initializeWork allowed (some work) = none := by
  cases allowed <;> rfl

theorem initialize_denied (saved : Option Work) : initializeWork false saved = none := by
  cases saved <;> rfl

/-- An authorized checkpoint may advance one revision while preserving mandatory facts. -/
def saveCheckpoint (allowed : Bool) (current : Work)
    (expected generation nextStep : Nat) : Option Work :=
  if allowed = true ∧ expected = current.head ∧ generation = current.generation then
    some { current with head := current.head + 1, checkpoint := some nextStep }
  else
    none

theorem checkpoint_denied (current : Work) (expected generation nextStep : Nat) :
    saveCheckpoint false current expected generation nextStep = none := by
  simp [saveCheckpoint]

theorem checkpoint_stale (current : Work) (expected generation nextStep : Nat)
    (stale : expected ≠ current.head ∨ generation ≠ current.generation) :
    saveCheckpoint true current expected generation nextStep = none := by
  cases stale with
  | inl revision => simp [saveCheckpoint, revision]
  | inr generation => simp [saveCheckpoint, generation]

theorem checkpoint_preserves_mandatory (allowed : Bool) (current next : Work)
    (expected generation nextStep : Nat)
    (saved : saveCheckpoint allowed current expected generation nextStep = some next) :
    next.mandatory = current.mandatory ∧ next.generation = current.generation := by
  unfold saveCheckpoint at saved
  split at saved
  · injection saved with equal
    subst next
    exact ⟨rfl, rfl⟩
  · contradiction

/-- Credential verification supplies the principal at each HTTP request.
    This model takes the verifier result as an input. -/
structure Credential where
  principal : Nat
  valid : Bool

inductive Operation
  | initialize | plan | update | approveDecision | activate | administer
  deriving DecidableEq

abbrev Grants := Nat → Nat → Operation → Bool

def operational : Operation → Bool
  | .initialize | .plan | .update => true
  | .approveDecision | .activate | .administer => false

def admit (credential : Credential) (grants : Grants) (work : Nat)
    (operation : Operation) : Option Nat :=
  if credential.valid && operational operation && grants credential.principal work operation then
    some credential.principal
  else none

theorem admit_binds_actor_and_scope (credential : Credential) (grants : Grants)
    (work actor : Nat) (operation : Operation)
    (accepted : admit credential grants work operation = some actor) :
    actor = credential.principal ∧ credential.valid = true ∧
      operational operation = true ∧ grants actor work operation = true := by
  unfold admit at accepted
  split at accepted
  · rename_i checks
    injection accepted with binding
    subst actor
    simp_all
  · contradiction

theorem rejected_after_revocation (credential : Credential) (grants : Grants)
    (work : Nat) (operation : Operation) :
    admit { credential with valid := false } grants work operation = none := by
  simp [admit]

/-- Rotation replaces the proof of access while retaining the same principal. -/
def rotateCredential (credential : Credential) : Credential × Credential :=
  ({ credential with valid := false }, { credential with valid := true })

theorem rotation_preserves_live_principal (credential : Credential) (grants : Grants)
    (work : Nat) (operation : Operation) (live : credential.valid = true) :
    admit (rotateCredential credential).1 grants work operation = none ∧
    admit (rotateCredential credential).2 grants work operation =
      admit credential grants work operation := by
  simp [rotateCredential, admit, live]

theorem ordinary_agent_cannot_approve_or_administer
    (credential : Credential) (grants : Grants) (work : Nat) :
    admit credential grants work .approveDecision = none ∧
    admit credential grants work .activate = none ∧
    admit credential grants work .administer = none := by
  simp [admit, operational]

def transportCheckpoint (credential : Credential) (grants : Grants) (work : Nat)
    (current : Work) (expected generation nextStep : Nat) : Option (Nat × Work) := do
  let actor ← admit credential grants work .update
  let next ← saveCheckpoint true current expected generation nextStep
  pure (actor, next)

theorem transport_checkpoint_stale (credential : Credential) (grants : Grants)
    (work : Nat) (current : Work) (expected generation nextStep : Nat)
    (stale : expected ≠ current.head ∨ generation ≠ current.generation) :
    transportCheckpoint credential grants work current expected generation nextStep = none := by
  unfold transportCheckpoint
  rw [checkpoint_stale current expected generation nextStep stale]
  cases admit credential grants work .update <;> rfl

end Contextist.AgentOperations
