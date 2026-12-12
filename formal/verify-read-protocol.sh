#!/bin/sh
set -eu

if [ "$#" -ne 1 ]; then
  echo "Usage: sh formal/verify-read-protocol.sh <built Veil checkout>" >&2
  exit 2
fi

model_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
cd -- "$1"
if [ "$(git rev-parse HEAD)" != b1128cc5e0df337443b268e3c78dd2aaabf2706e ]; then
  echo "Expected the pinned Veil checkout" >&2
  exit 1
fi
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT

lake env lean --root="$model_dir" -DwarningAsError=true "$model_dir/ReadProtocol.lean"

check_model() {
  if ! lake env lean --root="$model_dir" "$model_dir/$1" > "$scratch/model.log" 2>&1; then
    cat "$scratch/model.log" >&2
    exit 1
  fi
  printf '%s\n' "$1"
  grep -F 'No violation (explored ' "$scratch/model.log"
}

check_mutation() {
  model="$1"
  original="$2"
  replacement="$3"
  invariant="$4"
  [ "$(grep -Fxc "$original" "$model_dir/$model")" = 1 ]
  awk -v original="$original" -v replacement="$replacement" '
    $0 == original { if (replacement != "") print replacement; next }
    { print }
  ' "$model_dir/$model" > "$scratch/$model"
  if lake env lean --root="$scratch" "$scratch/$model" > "$scratch/mutant.log" 2>&1; then
    cat "$scratch/mutant.log" >&2
    echo "Expected the mutation to violate $invariant" >&2
    exit 1
  fi
  if ! grep -F 'Violation: safety_failure' "$scratch/mutant.log" | grep -F "$invariant"; then
    cat "$scratch/mutant.log" >&2
    exit 1
  fi
}

check_model ReadProtocolVeil.lean
check_mutation ReadProtocolVeil.lean '  require credential' '' read_required_credential
check_mutation ReadProtocolVeil.lean '  require permitted w' '' read_required_current_permission
check_mutation ReadProtocolVeil.lean '  let selected := if explicit then requested else head w' '  let selected := head w' explicit_revision_is_exact

check_model PrivateMcpVeil.lean
check_mutation PrivateMcpVeil.lean '  require active c' '' write_required_live_credential
check_mutation PrivateMcpVeil.lean '  require granted w actor' '' write_required_work_grant
check_mutation PrivateMcpVeil.lean '  author w next := some actor' '  author w next := some claimed' write_uses_credential_owner
check_mutation PrivateMcpVeil.lean '  require head w = expected' '' write_required_current_head
check_mutation PrivateMcpVeil.lean '  active 0 := false' '' rotation_disables_original
