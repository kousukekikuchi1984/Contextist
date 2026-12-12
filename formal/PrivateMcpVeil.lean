module

public import Veil

set_option veil.violationIsError true

-- Two credentials belong to A (original and replacement) and one belongs to B.
public def credentialOwner (credential : Fin 3) : Fin 2 :=
  if credential = 2 then 1 else 0

veil module ContextistPrivateMcp

type work

relation active : Fin 3 → Bool
relation granted : work → Fin 2 → Bool
individual rotated : Bool
function head : work → Fin 3
function author : work → Fin 3 → Option (Fin 2)
function admittedWith : work → Fin 3 → Option (Fin 3)
relation hadLiveCredential : work → Fin 3 → Bool
relation hadWorkGrant : work → Fin 3 → Bool
relation matchedHead : work → Fin 3 → Bool

#gen_state

after_init {
  active TOKENIDX := decide (TOKENIDX ≠ 1)
  granted WORKIDX ACTORIDX := false
  rotated := false
  head WORKIDX := 0
  author WORKIDX REVIDX := none
  admittedWith WORKIDX REVIDX := none
  hadLiveCredential WORKIDX REVIDX := false
  hadWorkGrant WORKIDX REVIDX := false
  matchedHead WORKIDX REVIDX := false
}

action grant_write (w : work) (a : Fin 2) {
  granted w a := true
}

action remove_grant (w : work) (a : Fin 2) {
  granted w a := false
}

action revoke_credential (c : Fin 3) {
  active c := false
}

action rotate_a {
  require active 0 ∧ ¬ rotated
  active 0 := false
  active 1 := true
  rotated := true
}

-- The write models admission and the atomic commit as one step.
-- The claimed identity ranges over untrusted input and has no effect.
action commit_checkpoint (w : work) (c : Fin 3) (claimed : Fin 2) (expected : Fin 3) {
  let actor := credentialOwner c
  require active c
  require granted w actor
  require head w = expected
  require head w < 2
  let next := head w + 1
  author w next := some actor
  admittedWith w next := some c
  hadLiveCredential w next := active c
  hadWorkGrant w next := granted w actor
  matchedHead w next := decide (head w = expected)
  head w := next
}

safety [write_required_live_credential] ∀ (w : work) (r : Fin 3) (c : Fin 3),
  admittedWith w r = some c → hadLiveCredential w r
safety [write_required_work_grant] ∀ (w : work) (r : Fin 3) (c : Fin 3),
  admittedWith w r = some c → hadWorkGrant w r
safety [write_uses_credential_owner] ∀ (w : work) (r : Fin 3) (c : Fin 3),
  admittedWith w r = some c → author w r = some (credentialOwner c)
safety [write_required_current_head] ∀ (w : work) (r : Fin 3) (c : Fin 3),
  admittedWith w r = some c → matchedHead w r
safety [rotation_disables_original] rotated → ¬ active 0

#gen_spec

#model_check interpreted { work := Fin 2 } {} (maxDepth := 4) (sequential := true)

end ContextistPrivateMcp
