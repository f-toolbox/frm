#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BASE="$(mktemp -d "${TMPDIR:-/tmp}/f-toolbox-fs-matrix.XXXXXX")"
SRC="$BASE/src"
IMG_EXT4="$BASE/ext4.img"
IMG_BTRFS="$BASE/btrfs.img"
MOUNTS=()
REQUIRE="${FS_MATRIX_REQUIRE:-0}"

log() { printf '\n== %s ==\n' "$*" >&2; }

cleanup() {
  for ((i = ${#MOUNTS[@]} - 1; i >= 0; i--)); do
    mp="${MOUNTS[$i]}"
    if mountpoint -q "$mp" 2>/dev/null; then
      sudo umount "$mp" 2>/dev/null || sudo umount -l "$mp" 2>/dev/null || true
    fi
  done
  rm -rf "$BASE"
}
trap cleanup EXIT

need_sudo() {
  if ! sudo -n true 2>/dev/null; then
    if [[ "$REQUIRE" == "1" ]]; then
      echo "error: passwordless sudo is required for the filesystem matrix" >&2
      exit 1
    fi
    echo "skipping filesystem matrix: passwordless sudo is unavailable" >&2
    exit 0
  fi
}

prepare_images() {
  truncate -s 512M "$IMG_EXT4"
  mkfs.ext4 -q -F "$IMG_EXT4"
  truncate -s 512M "$IMG_BTRFS"
  mkfs.btrfs -q -f "$IMG_BTRFS" >/dev/null
}

mount_fs() {
  local fs=$1 dir=$2
  mkdir -p "$dir"
  case "$fs" in
    tmpfs) sudo mount -t tmpfs -o size=512m tmpfs "$dir" ;;
    ext4) sudo mount -o loop "$IMG_EXT4" "$dir" ;;
    btrfs) sudo mount -o loop "$IMG_BTRFS" "$dir" ;;
    *) echo "unknown fs: $fs" >&2; exit 1 ;;
  esac
  MOUNTS+=("$dir")
  sudo chown "$(id -u):$(id -g)" "$dir"
}

umount_fs() {
  local dir=$1
  if mountpoint -q "$dir" 2>/dev/null; then
    sudo umount "$dir"
  fi
}

run_fs_tests() {
  TMPDIR="$SRC" cargo test --locked --offline --quiet
}

FRM_BIN="$ROOT/target/debug/frm"

need_sudo
log "building test binaries"
cargo build --locked --quiet
cargo test --no-run --locked --quiet
prepare_images

for fs in tmpfs ext4 btrfs; do
  log "matrix: tests with TMPDIR on $fs"
  mount_fs "$fs" "$SRC"
  run_fs_tests
  umount_fs "$SRC"
done

log "matrix: root user removal + protected HOME (ext4)"
mount_fs ext4 "$SRC"
ROOT_TREE="$SRC/root-tree"
sudo mkdir -p "$ROOT_TREE/sub"
printf 'root payload\n' | sudo tee "$ROOT_TREE/file" >/dev/null
printf 'nested\n' | sudo tee "$ROOT_TREE/sub/nested" >/dev/null
sudo "$FRM_BIN" -r "$ROOT_TREE" >/dev/null
test ! -e "$ROOT_TREE"
echo "root removal ok" >&2

ROOT_HOME="$SRC/root-home"
sudo mkdir -p "$ROOT_HOME"
printf 'keep\n' | sudo tee "$ROOT_HOME/keep" >/dev/null
if sudo env HOME="$ROOT_HOME" "$FRM_BIN" -r "$ROOT_HOME" >/dev/null 2>&1; then
  echo "error: frm removed protected HOME as root" >&2
  exit 1
fi
test -f "$ROOT_HOME/keep"
echo "protected HOME ok as root" >&2

log "matrix: mount point safety (ext4 tree containing tmpfs mount)"
TREE2="$SRC/tree2"
sudo mkdir -p "$TREE2/mnt"
mount_fs tmpfs "$TREE2/mnt"
printf 'inside mount\n' | sudo tee "$TREE2/mnt/inside" >/dev/null
printf 'keep\n' | sudo tee "$TREE2/keep" >/dev/null
if sudo "$FRM_BIN" -r "$TREE2" >/dev/null 2>&1; then
  echo "error: frm crossed a mount point without --one-file-system" >&2
  exit 1
fi
test -f "$TREE2/mnt/inside"
echo "default mount-point refusal ok" >&2
sudo rm -f "$TREE2/keep"
printf 'keep\n' | sudo tee "$TREE2/keep" >/dev/null
sudo "$FRM_BIN" -r --one-file-system "$TREE2" >/dev/null
test ! -e "$TREE2/keep"
test -f "$TREE2/mnt/inside"
echo "one-file-system skip ok" >&2
umount_fs "$TREE2/mnt"
umount_fs "$SRC"

echo "filesystem matrix passed: ext4/tmpfs/btrfs, normal user + root" >&2
