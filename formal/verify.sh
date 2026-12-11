#!/bin/sh
set -eu

if [ "$#" -ne 1 ]; then
  echo "Usage: sh formal/verify.sh <built Veil checkout>" >&2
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

if ! lake env lean --root="$model_dir" "$model_dir/Activation.lean" > "$scratch/model.log" 2>&1; then
  cat "$scratch/model.log" >&2
  exit 1
fi
grep -F 'No violation (explored ' "$scratch/model.log"

check_guard() {
  guard="$1"
  invariant="$2"
  [ "$(grep -Fxc "$guard" "$model_dir/Activation.lean")" = 1 ]
  awk -v guard="$guard" '$0 != guard' "$model_dir/Activation.lean" > "$scratch/Activation.lean"
  if lake env lean --root="$scratch" "$scratch/Activation.lean" > "$scratch/mutant.log" 2>&1; then
    cat "$scratch/mutant.log" >&2
    echo "Expected removing the guard to violate $invariant" >&2
    exit 1
  fi
  cat "$scratch/mutant.log"
  grep -F 'Violation: safety_failure' "$scratch/mutant.log" | grep -F "$invariant"
}

check_guard '  require approval w a' activation_required_live_approval
check_guard '  require preparedEpoch w a = approvalEpoch w a' activation_used_current_preparation
