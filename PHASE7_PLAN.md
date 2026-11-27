# Phase 7 — Backup, Transactions and Rollback

**Status:** implementação genérica presente; encerramento por aceitação ainda em
andamento. A Fase 7 não será declarada concluída até a revisão humana do diff de
`cachyos-boot-rescue/src/backup.rs`.

**Design canônico do encerramento:**
[`Docs/superpowers/specs/2026-11-20-phase7-acceptance-closure-design.md`](Docs/superpowers/specs/2026-11-20-phase7-acceptance-closure-design.md)

**Plano de implementação:**
[`Docs/superpowers/plans/2026-11-20-phase7-acceptance-closure-implementation.md`](Docs/superpowers/plans/2026-11-20-phase7-acceptance-closure-implementation.md)

## Overview

Implement a generic transaction mechanism for future repair operations. This
phase provides the safety layer that ensures no mutable operations occur without
explicit confirmation, backup, and rollback capability.

The engine remains physically in `cachyos-boot-rescue/src/backup.rs` for this
safety-focused diff and is exported as `cachyos_boot_rescue::operations::backup`.
No GRUB, Limine, initramfs, NVRAM, or other real repairer is connected in Phase
7.

## Key types

### `TransactionState`

The transaction states are:

- `Planned` — plan created, preflight not yet completed
- `PreflightPassed` — plan and preconditions verified
- `BackedUp` — verified backup created
- `AwaitingConfirmation` — confirmation dialog open
- `Applying` — commands of the next step are running
- `Validating` — applied step passed its post-step validation
- `Committed` — transaction completed successfully
- `RollingBack` — rollback in progress
- `RolledBack` — applied scope was completely reverted
- `Failed` — rollback or another required operation was incomplete

### `RepairPlan` and `RepairStep`

A plan contains an ID, title, description, ordered steps, global preconditions,
and explicit authorized roots. A step contains:

- `id` and human-readable `description`;
- `affected_paths`: paths that the transaction may create, alter, or remove;
- `commands`: executable and arguments kept separate, without shell parsing;
- optional typed `precondition`;
- `risk_level`;
- optional typed `rollback` instruction;
- optional `validation`, mandatory for a step with mutable commands.

### `PreflightRequirement`

The typed requirements are `PathExists`, `PathAbsent`, `CommandExists`,
`MountPoint`, `WritablePath`, and `FreeSpace`. Global and step-specific
preconditions are checked during preflight; the step precondition is checked
again immediately before its commands.

### `BackupManifest` and `BackupFileRecord`

The persisted manifest contains the session ID, timestamp, private backup root,
and one record per affected path. A record contains:

- stable FNV-1a 64 content checksum, when the entry is a regular file;
- size, permissions, owner, and timestamps when available;
- entry kind and literal symlink target;
- a relative path to the copied backup;
- whether the path existed before the transaction;
- the last observed destination state.

The manifest does not contain file content.

### `Transaction` and `RollbackResult`

`Transaction` owns the state machine, plan, backup manifest, durable journal,
confirmation fingerprint, applied-step scope, and command timeout.
`RollbackResult` reports restored paths, failed paths and reasons, other
failures, non-fatal warnings, and the original error.

## State flow

```text
Planned --> PreflightPassed --> BackedUp --> AwaitingConfirmation
        |                    |
        v                    v
 AwaitingConfirmation --> Applying --> Validating --> Committed
        |                    |            |
        +--------------------+------------+
                             v
                      RollingBack --> RolledBack
                             |
                             +------> Failed
```

A failed command or validation attempts an automatic rollback. A rollback is
complete only when every applied path and rollback command succeeds; otherwise
the final state is `Failed` with explicit paths and reasons.

## Implementation status

### Step 1: Transaction module — implemented

- The module remains in `src/backup.rs` to preserve the existing file layout.
- The public API is exported as `operations::backup` and from the crate root.
- Backup records checksum, size, permissions, owner, timestamps, entry type,
  symlink target, original existence, and last observed state.
- Backup copies are atomic and verified before `BackedUp` is entered.
- Restoration is atomic and verifies both the backup and restored hashes.

### Step 2: Public exports — implemented

- Public transaction, plan, requirement, state, manifest, journal, and hash
  types are exported.

### Step 3: Journaling and recovery — implemented

- Plans and manifests use atomic JSON writes; events use append-only JSONL with
  monotonic sequence and per-event synchronization.
- Recovery tolerates only a truncated final journal line.
- Resume requires a new confirmation; interrupted steps are rollback-only.
- Journal and manifest formats are versioned.

### Step 4: TUI review screen — implemented

- The screen displays the plan, affected paths, commands, risk, preconditions,
  and post-step validation.
- It is display-only and does not execute real repair commands.

### Step 5: Acceptance closure — implemented; final verification pending

- The external failure-injection suite is in
  `cachyos-boot-rescue/tests/backup_tests.rs`.
- Typed preflight, authorized roots, mandatory post-step validation, verified
  backups, scoped rollback, and destination-divergence protection are covered.
- Canonical safety/error documents and JSON schemas are present under `Docs/`.

## Acceptance criteria

The original roadmap criteria have implementation and test evidence:

- [x] Transaction types are defined and compilable.
- [x] Backup creates a manifest with checksum, size, permissions, ownership, and
  timestamps.
- [x] No mutable operation runs without explicit confirmation bound to the plan.
- [x] Simulated failures restore state or report exactly what could not be
  reverted.
- [x] Storage tests use temporary directories only, never real `/boot`, `/etc`,
  ESP, NVRAM, or disks.
- [x] Journal records state transitions and results.

The acceptance-closure checkpoint additionally requires:

- [x] External failure-injection coverage exists for recoverable states,
  backup integrity, rollback scope, and divergence.
- [x] A missing, altered, or symlinked backup prevents command execution.
- [x] Rollback does not touch paths owned only by unapplied steps.
- [x] External destination changes are preserved and reported.
- [x] Mutable steps require and execute post-step validation.
- [x] Paths and rollback restore paths are confined to authorized roots.
- [x] Typed preflight covers mountpoint, writability, free space, and conflicts.
- [x] Canonical safety/error documentation and Draft 2020-12 schemas exist.
- [ ] Final formatting, Clippy, all-target tests, locked build, graph refresh,
  and safety review have been recorded for the final diff.
- [ ] A person has reviewed the final `cachyos-boot-rescue/src/backup.rs` diff.

Until the last item is complete, Phase 7 remains **Em andamento** and Phase 8
must not begin.
