#!/usr/bin/env bash
set -euo pipefail

RM=${RM:-rm}
FRM=${FRM:-}
RUNS=${RUNS:-5}
WARMUP=${WARMUP:-1}
DIRS=${DIRS:-200}
FILES=${FILES:-25}
WORK=${WORK:-${TMPDIR:-/tmp}/frmbench}

if [[ -z "${FRM}" ]] && command -v frm >/dev/null 2>&1; then
  FRM=$(command -v frm)
fi

for tool in hyperfine "$RM"; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "error: '$tool' not found" >&2
    exit 1
  fi
done

rm -rf "$WORK"
mkdir -p "$WORK/tree"
for ((d = 0; d < DIRS; d++)); do
  mkdir -p "$WORK/tree/d$d"
  for ((f = 0; f < FILES; f++)); do
    : >"$WORK/tree/d$d/f$f"
  done
done

prepare="rm -rf $WORK/tree.tmp; cp -a $WORK/tree $WORK/tree.tmp"
total=$((DIRS * FILES))

if [[ -n "$FRM" ]]; then
  hyperfine --warmup "$WARMUP" --runs "$RUNS" --shell bash --prepare "$prepare" \
    -n "$RM -rf" "$RM -rf $WORK/tree.tmp" \
    -n "frm -rf" "$FRM -rf $WORK/tree.tmp"
else
  hyperfine --warmup "$WARMUP" --runs "$RUNS" --shell bash --prepare "$prepare" \
    -n "$RM -rf" "$RM -rf $WORK/tree.tmp"
fi

rm -rf "$WORK"
