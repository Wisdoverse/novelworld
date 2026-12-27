#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "$0")"
toolchain=$(cat lean-toolchain)
version=${toolchain#leanprover/lean4:v}
case "$(lean --version)" in
  "Lean (version $version,"*) ;;
  *) printf 'Use %s to check the protocol proofs.\n' "$toolchain" >&2; exit 1 ;;
esac
for proof in *.lean; do
  printf 'Checking %s\n' "$proof"
  lean -j1 -DwarningAsError=true "$proof"
done
