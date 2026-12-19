# Changelog

All notable changes to `frm` are documented here.

## [0.1.3] - 2026-12-19

### Added

- `cargo binstall` metadata for prebuilt GNU and musl x86_64 Linux archives.
- Unified `SHA256SUMS` release manifest; the release job verifies every
  per-archive checksum before uploading.

## [0.1.2] - 2026-12-19

### Added

- Shared byte-size and time/date parsing through `ftool-common` 0.1.0.
- CI coverage reporting (`cargo-llvm-cov`), `cargo-machete`, and `cargo-deny`
  checks.

### Changed

- Tightened dependency requirements to current stable releases.

## [0.1.1] - 2026-12-16

### Changed

- Updated dependencies and repository metadata for the `f-toolbox`
  organization.

## [0.1.0] - 2026-12-16

### Added

- Initial release of `frm`, a fast safe multi-threaded file remover for Linux.
- Parallel file unlinking (`-j/--threads`), bottom-up directory removal, and
  strict symlink safety.
- Protection against removing `/`, `$HOME`, the current directory, their
  ancestors, and mount points unless `--no-preserve-root` is given.
- `-f`, `-i`, `-r/-R`, `-d`, `-v`, `--json`, `--dry-run`,
  `--one-file-system`, shell completions, and a man page.
- Selective cleanup filters: `--older-than`, `--newer-than`, `--size`,
  `--empty`, and repeatable/comma-separated `-t/--type`.
- Differential tests against GNU `rm`, integration tests for safety and
  filters, and a stress script for removals under descriptor/memory limits.
