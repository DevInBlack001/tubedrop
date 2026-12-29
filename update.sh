#!/usr/bin/env bash
# Update tubedrop from its git checkout and reinstall. Options are passed on
# to install.sh (for example --prefix DIR).
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PREFIX="${PREFIX:-$HOME/.local}"
args=("$@")
for ((i = 0; i < ${#args[@]}; i++)); do
  [ "${args[$i]}" = "--prefix" ] && [ $((i + 1)) -lt ${#args[@]} ] && PREFIX="${args[$((i + 1))]}"
done

if [ ! -d "$here/.git" ]; then
  echo "This copy is not a git checkout, so it cannot update itself." >&2
  echo "Clone https://github.com/DevInBlack001/tubedrop again and run ./install.sh." >&2
  exit 1
fi
if ! git -C "$here" diff --quiet || ! git -C "$here" diff --cached --quiet; then
  echo "You have local changes; commit or stash them first." >&2
  exit 1
fi

before="$(git -C "$here" rev-parse HEAD)"
git -C "$here" pull --ff-only
after="$(git -C "$here" rev-parse HEAD)"
if [ "$before" = "$after" ] && [ -x "$PREFIX/bin/tubedrop" ]; then
  echo "Already up to date."
fi

# Stop the old daemon so the new binary is the one that runs; the queue is saved and resumes.
if [ -x "$PREFIX/bin/tubedrop" ]; then "$PREFIX/bin/tubedrop" stop >/dev/null 2>&1 || true; fi

"$here/install.sh" "${args[@]}"
