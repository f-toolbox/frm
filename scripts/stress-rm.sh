#!/usr/bin/env bash
set -euo pipefail

FRM=${FRM:-}
FILES=${FILES:-2000}
CYCLES=${CYCLES:-3}
WORK=${WORK:-${TMPDIR:-/tmp}/frm-stress}

if [[ -z "$FRM" ]] && command -v frm >/dev/null 2>&1; then
  FRM=$(command -v frm)
fi
if [[ -z "$FRM" ]]; then
  echo "error: set FRM to the frm binary" >&2
  exit 1
fi
if ((FILES < 1 || CYCLES < 1)); then
  echo "error: FILES and CYCLES must be positive" >&2
  exit 1
fi

ulimit -n 256
if ! ulimit -v 262144 2>/dev/null; then
  echo "warning: could not lower the virtual memory limit" >&2
fi

for ((cycle = 1; cycle <= CYCLES; cycle++)); do
  rm -rf "$WORK"
  mkdir -p "$WORK/tree"
  for ((i = 0; i < FILES; i++)); do
    dir=$((i / 64))
    mkdir -p "$WORK/tree/d$dir"
    printf 'file-%s\n' "$i" >"$WORK/tree/d$dir/f$i"
  done
  ln "$WORK/tree/d0/f0" "$WORK/tree/d0/hard"
  ln -s d0/f0 "$WORK/tree/link"
  echo "cycle $cycle/$CYCLES: removing $FILES files ..." >&2
  "$FRM" -r "$WORK/tree"
  if [[ -e "$WORK/tree" ]]; then
    echo "error: tree still exists after removal" >&2
    exit 1
  fi
  echo "cycle $cycle/$CYCLES ok" >&2
done
rm -rf "$WORK"
echo "stress test passed: $CYCLES cycles, $FILES files" >&2
