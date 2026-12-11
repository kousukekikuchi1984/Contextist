module

public import Veil

veil module ContextistActivation

type work
type actor
type command

-- Revisions 0, 1, 2 abstract the imported anchor and two later commits.
-- false is the pinned V1 digest at generation 1; true is V2 at generation 2.
function head : work → Fin 3
relation generationV2 : work → Bool
function binding : work → Fin 3 → Option Bool
relation mandatoryConstraint : work → Fin 3 → Bool

-- The governance input is trusted here. The proposal targets the fixed V2 digest.
individual publishedV2 : Bool
relation approval : work → actor → Bool
function preparedBase : work → actor → Option (Fin 3)
relation hadApprovalAtActivation : work → Bool

function receipt : work → command → Option (Fin 3)
function consumedBase : work → command → Option (Fin 3)
function principal : work → command → actor
-- Two abstract payload fingerprints distinguish exact replays from key reuse.
relation payload : work → command → Bool
relation activationReceipt : work → command → Bool

#gen_state

after_init {
  head W := 0
  generationV2 W := false
  binding W R := if R = 0 then some false else none
  mandatoryConstraint W R := decide (R = 0)
  publishedV2 := false
  approval W A := false
  preparedBase W A := none
  hadApprovalAtActivation W := false
  receipt W C := none
  consumedBase W C := none
  payload W C := false
  activationReceipt W C := false
}

action publish {
  require ¬ publishedV2
  publishedV2 := true
}

action grant (w : work) (a : actor) {
  require publishedV2
  approval w a := true
}

action revoke (w : work) (a : actor) {
  approval w a := false
}

action stage (w : work) (a : actor) (expected : Fin 3) {
  require publishedV2 ∧ approval w a ∧ ¬ generationV2 w ∧ head w = expected
  preparedBase w a := some expected
}

action commit (w : work) (a : actor) (c : command) (fingerprint : Bool)
    (expected : Fin 3) (expectedV2 : Bool) {
  require receipt w c = none
  require head w = expected ∧ generationV2 w = expectedV2 ∧ expected < 2
  let next := expected + 1
  require binding w next = none
  binding w next := some expectedV2
  mandatoryConstraint w next := mandatoryConstraint w expected
  principal w c := a
  payload w c := fingerprint
  consumedBase w c := some expected
  receipt w c := some next
  head w := next
}

action activate (w : work) (a : actor) (c : command) (expected : Fin 3) {
  require publishedV2 ∧ approval w a ∧ ¬ generationV2 w
  require preparedBase w a = some expected ∧ head w = expected ∧ expected < 2
  require receipt w c = none
  let next := expected + 1
  require binding w next = none
  binding w next := some true
  mandatoryConstraint w next := mandatoryConstraint w expected
  hadApprovalAtActivation w := approval w a
  principal w c := a
  activationReceipt w c := true
  consumedBase w c := some expected
  receipt w c := some next
  generationV2 w := true
  head w := next
}

-- The matching receipt is the replay result. No durable field is changed.
action replay (w : work) (a : actor) (c : command) (fingerprint isActivation : Bool)
    (expected : Fin 3) (expectedV2 : Bool) {
  require receipt w c ≠ none
  require principal w c = a ∧ payload w c = fingerprint ∧ activationReceipt w c = isActivation
  require consumedBase w c = some expected ∧ binding w expected = some expectedV2
}

safety [head_has_matching_release] binding W (head W) = some (generationV2 W)
safety [anchor_remains_readable] binding W 0 = some false
safety [receipt_points_to_saved_revision] receipt W C = some R → binding W R ≠ none
safety [one_commit_per_base] consumedBase W C = some R ∧ consumedBase W D = some R → C = D
safety [activation_required_live_approval] generationV2 W → publishedV2 ∧ hadApprovalAtActivation W
safety [migration_preserves_mandatory_constraint] binding W R ≠ none → mandatoryConstraint W R

#gen_spec

#model_check interpreted { work := Fin 2, actor := Fin 2, command := Fin 2 } {} (maxDepth := 6) (sequential := true)

end ContextistActivation
