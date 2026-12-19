# frm

Fast, safe multi-threaded file remover for Linux.

`frm` removes files and directory trees with a parallel unlink worker pool,
bottom-up directory removal, strict symlink safety, and built-in protection for
dangerous paths. It also supports selective cleanup by age, size, type, and
emptiness, plus streaming JSON events for scripts.

## Installation

From crates.io:

```bash
cargo install frm-rs
# or install the prebuilt x86_64 Linux binary (requires cargo-binstall)
cargo binstall frm-rs
```

From source:

```bash
cargo install --path .
```

## Usage

```
frm [OPTION]... FILE...
```

```
-f, --force                 ignore missing operands and never prompt
-i, --interactive           prompt before every removal
-r, -R, --recursive         remove directories and their contents recursively
-d, --dir                   remove empty directories
-v, --verbose               explain what is being removed
    --json                  emit machine-readable JSON events
    --dry-run               show what would be removed without changing anything
-j, --threads=N             worker threads (default: available CPUs, max 8)
    --one-file-system       skip directories on other filesystems
    --no-preserve-root      allow removing /, $HOME, or the current directory
    --older-than AGE|DATE   only remove entries modified before AGE or DATE
    --newer-than AGE|DATE   only remove entries modified after AGE or DATE
    --size SIZE             remove matching regular files (+10M, -500K, 1G)
    --empty                 match empty files and empty directories
-t, --type TYPE             match type f, d, or l (repeat or comma-separate)
    --generate-completions=SHELL
                            print shell completions (bash, zsh, fish)
-h, --help                  display help
-V, --version               output version
```

Examples:

```bash
frm build/*.o
frm -rv old-project/
frm -f missing.log leftover.tmp
frm --older-than 30d --type f cache/*.tmp
frm -r --size +100M --dry-run downloads/
frm --json --empty .cache/
```

## Safety model

`frm` refuses dangerous operands unless `--no-preserve-root` is given:

- the filesystem root `/`;
- `$HOME` and any ancestor of `$HOME`;
- the current working directory and any ancestor of it;
- a mount point (a directory whose device differs from its parent).

Symlinks are never followed: removing a symlink operand, or a symlink found
inside a tree, unlinks the link itself and leaves its target untouched.

During recursive removal, directories on another filesystem are not crossed by
default. Use `--one-file-system` to skip them or `--no-preserve-root` to
explicitly allow crossing them. File unlinks run in parallel across
`-j/--threads` workers; directories are removed bottom-up after their contents.

## Selective cleanup filters

If any of `--older-than`, `--newer-than`, `--size`, `--empty`, or `--type` is
active, `frm` switches to selective mode:

- Non-directory entries are removed only when they match all active filters.
- Directories are kept unless they match the active filters **and** become empty
  after matching children are removed.
- `--size` matches regular files only.
- Without `-r`, directories still require `-d` and must be empty.
- `--older-than` / `--newer-than` accept ages such as `30d`, `12h`, `45m`,
  `2w`, `1y`, plain seconds, or local dates such as `2026-01-01` or
  `2026-01-01T15:30`.

```bash
# Delete regular files older than 30 days, keep directories
frm -r --older-than 30d -t f /var/tmp/data

# Delete empty files and directories only
frm -r --empty /tmp/scratch
```

## JSON events and dry runs

`--json` writes one JSON object per line to stdout and never mixes in human
text. Events are emitted per top-level operand:

```json
{"event":"removed","path":"build/out"}
{"event":"summary","removed":1,"skipped":0,"declined":0,"failed":0,"dry_run":false}
```

Event types are `removed` / `would_remove`, `skipped` / `would_skip`, `error`,
and `summary`. Skip reasons are `not found`, `filtered`, `declined`, and
`mount point`. `--dry-run` validates operands and reports the planned action
without modifying the filesystem or recursing into directories.

As with GNU `rm`, a declined `-i` prompt is not an error and exits 0; the
`declined` counter is still reported in the summary.

## Benchmarks

Measured with `bench/bench-rm.sh` (`hyperfine`, warm cache, 5 runs, release
build) against GNU coreutils `rm` 9.12 on a tree of 200 directories × 25 empty
files (5000 files):

| Command | Mean wall time | Result |
|:---|---:|:---|
| `rm -rf tree` | 9.0 ms | baseline |
| `frm -rf tree` | 8.5 ms | 1.06x faster |

Absolute numbers depend on the filesystem and page cache; reproduce them with:

```bash
cargo build --release
FRM=$PWD/target/release/frm ./bench/bench-rm.sh
```

## Compatibility

Implemented: `-f`, `-i`, `-r/-R`, `-d`, `-v`, `--json`, `--dry-run`,
`-j/--threads`, `--one-file-system`, `--no-preserve-root`, `--older-than`,
`--newer-than`, `--size`, `--empty`, `-t/--type`, shell completions, and
GNU-compatible handling of missing operands (`-f`), directories (`-r`/`-d`),
and interactive mode.

Differences from GNU `rm` by design:

- Refuses `/`, `$HOME`, the current directory, their ancestors, and mount
  points by default instead of only refusing `/` and `.`/`..`.
- Never follows symlinks; mount-point crossings inside a tree require
  `--no-preserve-root` or are skipped with `--one-file-system`.
- Adds selective age/size/type/empty cleanup and streaming JSON events.

Not implemented yet: `-I/--interactive=once`, an explicit `--preserve-root`
flag (preserving is the default), and `-0`/`--print0` input lists.

## License

MIT
