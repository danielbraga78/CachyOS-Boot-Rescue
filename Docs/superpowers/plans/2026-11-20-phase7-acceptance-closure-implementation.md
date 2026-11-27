# Phase 7 Acceptance Closure Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Close the remaining Phase 7 acceptance gaps with an external failure-injection suite, type-enforced preflight/validation, verified backups, scoped rollback, a durable recovery marker independent of journal appends, canonical safety documentation, and truthful phase status.

**Architecture:** Keep the generic transaction engine in `cachyos-boot-rescue/src/backup.rs` for this safety-focused change. Replace loose preflight fields with a discriminated requirement enum, bind mutable steps to authorized roots and post-step validation, persist stable path fingerprints, and make rollback operate only on the applied scope. Persist `recovery-state.json` as the write-ahead phase for mutable work and reconcile it exhaustively with the audit journal; add black-box coverage in `cachyos-boot-rescue/tests/backup_tests.rs`; do not connect real repairers.

**Tech Stack:** Rust 2024 edition, Rust 1.99.0 MSRV, `serde`/`serde_json`, `tempfile`, `libc` (already present transitively; added as a direct dependency only for `statvfs`/write-access checks), Ratatui/Crossterm, Cargo.

**Spec:** `Docs/superpowers/specs/2026-11-20-phase7-acceptance-closure-design.md`

## Global Constraints

- Implement only Phase 7; do not begin Phase 8, GRUB, Limine, initramfs, NVRAM, or real repair flows.
- Every storage test must use `tempfile::tempdir()` or fixtures; never touch `/boot`, `/etc`, ESPs, NVRAM, or real disks.
- Commands use binary and arguments separately; do not introduce shell interpolation in production code.
- Every mutable operation requires explicit human confirmation bound to the current plan fingerprint.
- Preserve all unrelated local changes in the worktree; do not reset, delete, or overwrite them.
- Do not create commits, releases, tags, packages, or publications unless the user explicitly asks.
- A person must review the final `cachyos-boot-rescue/src/backup.rs` diff before the Phase 7 status is changed to “Concluída”.
- Final verification must run from `cachyos-boot-rescue/`: `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test --all-targets`, and `cargo build --locked`.
- Keep one canonical source per topic: product docs remain under `Docs/`; update the existing Phase 7 docs rather than creating parallel copies.

## Review Focus

1. **Backup altered between creation and application** — the transaction must refuse to run the step and must not execute any command.
2. **Destination changed by another writer after application** — rollback must preserve that external content, report the path as unreverted, and end in `Failed`, never `RolledBack`.
3. **Failure in a later step** — rollback must restore earlier applied steps without touching paths belonging only to unapplied steps.
4. **Process interruption in each recoverable state** — recovery must never repeat a possibly partial repair command; it must require confirmation or explicit rollback as appropriate.
5. **Path or parent-symlink escape from the selected installation** — preflight must reject the plan before creating a backup or running a command.
6. **Journal append fails during rollback** — the durable recovery phase must not remain `Applying`; recovery must expose a terminal or rollback-only state without authorizing reapplication.
7. **Marker and journal disagree** — the only permitted outcomes are the documented reconciliation rules; conflicting terminal states must fail closed.

---

### Task 1: Typed preflight, authorized roots, and required step validation

**Files:**
- Create: `cachyos-boot-rescue/tests/backup_tests.rs`
- Modify: `cachyos-boot-rescue/src/backup.rs`
- Modify: `cachyos-boot-rescue/tests/app_reducer_tests.rs`
- Modify: `cachyos-boot-rescue/src/ui/screens/transaction_review.rs`

**Interfaces:**
- Consumes: existing `RepairPlan`, `RepairStep`, `Precondition`, `Transaction::with_backup_root`, `Transaction::run_preflight`.
- Produces:
  - `pub enum PreflightRequirement { PathExists { path: PathBuf }, PathAbsent { path: PathBuf }, CommandExists { command: String }, MountPoint { path: PathBuf }, WritablePath { path: PathBuf }, FreeSpace { path: PathBuf, minimum_bytes: u64 } }`
  - `pub struct Precondition { pub description: String, pub requirements: Vec<PreflightRequirement> }`
  - `pub struct StepValidation { pub description: String, pub requirements: Vec<PreflightRequirement> }`
  - `RepairStep.validation: Option<StepValidation>`
  - `RepairPlan.authorized_roots: Vec<PathBuf>`
  - `pub fn create_repair_plan(title: String, description: String, steps: Vec<RepairStep>, authorized_roots: Vec<PathBuf>) -> RepairPlan`
  - `pub fn validate_repair_plan(plan: &RepairPlan) -> Result<()>`

- [ ] **Step 1: Add the external test helpers and the first RED tests**

Create `tests/backup_tests.rs` with these private helpers:

```rust
fn temp_step(
    id: &str,
    affected_paths: Vec<PathBuf>,
    commands: Vec<Vec<String>>,
    validation: Option<StepValidation>,
) -> RepairStep;

fn temp_plan(root: &Path, steps: Vec<RepairStep>) -> RepairPlan;

fn authorized_transaction(
    root: &Path,
    backup_root: &Path,
    steps: Vec<RepairStep>,
) -> Transaction;
```

The helpers must use only paths below the supplied temporary root and create no directories outside it.

Add these black-box tests:

- `test_preflight_rejects_path_outside_authorized_root`: an affected path under a sibling temp directory is rejected; the backup root is not created.
- `test_preflight_rejects_parent_symlink_escape`: create a symlink inside the authorized root that points to a sibling directory; an affected path below that symlink is rejected.
- `test_preflight_rejects_mutable_step_without_validation`: a step with a non-empty `commands` list and `validation: None` is rejected.
- `test_preflight_rejects_mutable_step_without_authorized_root`: a step with a non-empty `commands` list is rejected when the plan has no authorized root.
- `test_preflight_rejects_contradictory_path_requirements`: one `Precondition` containing both `PathExists` and `PathAbsent` for the same path is rejected.
- `test_preflight_rejects_overlapping_affected_paths`: ancestor and descendant affected paths are rejected as a rollback conflict.

- [ ] **Step 2: Run the external test target and verify RED**

Run:

```bash
cd cachyos-boot-rescue
cargo test --test backup_tests
```

Expected: compilation fails because `PreflightRequirement`, `StepValidation`, `RepairPlan.authorized_roots`, and the new `create_repair_plan` signature do not exist yet.

- [ ] **Step 3: Introduce the typed public contracts**

In `src/backup.rs`:

1. Replace the three loose precondition lists with the exact enum and struct signatures from the Interfaces block.
2. Derive `Debug`, `Clone`, `PartialEq`, `Eq`, `Hash`, `Serialize`, and `Deserialize` for the new requirement and validation types.
3. Add `validation: Option<StepValidation>` to `RepairStep`.
4. Add `authorized_roots: Vec<PathBuf>` to `RepairPlan`.
5. Change `create_repair_plan` to the exact four-argument signature and preserve the existing UUID generation for `plan_id`.
6. Export the new public types from `crate::operations::backup` and `cachyos_boot_rescue::{...}`.

Do not change state transitions or mutation behavior in this task.

- [ ] **Step 4: Implement plan validation at the preflight boundary**

Add `validate_repair_plan(plan: &RepairPlan) -> Result<()>` with these exact checks:

- step IDs are non-empty and unique;
- a plan containing any step with non-empty `commands` has at least one authorized root;
- affected paths are absolute, contain no `ParentDir` component, and lie under at least one authorized root;
- rollback `restore_paths` are absolute and contained in the same step’s `affected_paths`;
- no affected path is equal to, an ancestor of, or a descendant of another affected path in the plan;
- a step with non-empty `commands` has `validation: Some(_)`;
- a `Precondition` does not require the same path to exist and not exist.

Call `validate_repair_plan` at the start of `run_preflight`, before `ensure_private_transaction_dir` and before writing `plan.json`.

For path containment, canonicalize the authorized root and the nearest existing parent of the candidate path, then append the remaining lexical components. Do not follow the final component. Reject a parent symlink that resolves outside the root.

- [ ] **Step 5: Adapt existing construction sites and tests**

Update every `RepairStep` literal with `validation`, and every `create_repair_plan` call with explicit roots.

For existing inline tests under `src/backup.rs`, use the temporary directory as the authorized root. Tests with no affected paths may use an empty root list. Tests with commands must provide a validation that succeeds after the command, for example:

```rust
StepValidation {
    description: "arquivo criado".to_string(),
    requirements: vec![PreflightRequirement::PathExists {
        path: target.clone(),
    }],
}
```

Update `tests/app_reducer_tests.rs` so its review-only plan has no mutable step and therefore needs no authorized root.

- [ ] **Step 6: Show validation details in the TUI**

In `transaction_review.rs`, render `step.validation.description` and each validation requirement. This is display-only and must not execute checks.

- [ ] **Step 7: Run focused tests and verify GREEN**

Run:

```bash
cd cachyos-boot-rescue
cargo test --test backup_tests
cargo test --lib operations::backup
cargo test --test app_reducer_tests
```

Expected: all commands pass; the four new external tests pass.

- [ ] **Step 8: Inspect the task checkpoint**

Run:

```bash
git diff --check
git diff -- cachyos-boot-rescue/src/backup.rs cachyos-boot-rescue/tests/backup_tests.rs cachyos-boot-rescue/tests/app_reducer_tests.rs cachyos-boot-rescue/src/ui/screens/transaction_review.rs
```

Expected: no whitespace errors; only Task 1 behavior and required call-site adaptations are present. Do not commit.

---

### Task 2: Filesystem preflight requirements

**Files:**
- Modify: `cachyos-boot-rescue/Cargo.toml`
- Modify: `cachyos-boot-rescue/Cargo.lock`
- Modify: `cachyos-boot-rescue/src/backup.rs`
- Modify: `cachyos-boot-rescue/tests/backup_tests.rs`

**Interfaces:**
- Consumes: `PreflightRequirement` from Task 1.
- Produces:
  - `pub fn evaluate_requirement(requirement: &PreflightRequirement) -> Result<()>`
  - `fn is_mount_point(path: &Path) -> Result<bool>`
  - `fn available_space(path: &Path) -> Result<u64>`
  - `fn is_writable(path: &Path) -> Result<bool>`

- [ ] **Step 1: Add RED tests for mountpoint, writable path, and free space**

Add to `tests/backup_tests.rs`:

- `test_preflight_accepts_root_mountpoint`: `MountPoint { path: "/" }` succeeds.
- `test_preflight_rejects_non_mountpoint`: a regular temp directory is not accepted as a mountpoint.
- `test_preflight_accepts_writable_directory`: the temp directory is accepted by `WritablePath`.
- `test_preflight_accepts_writable_new_child`: a non-existent child of the writable temp directory is accepted.
- `test_preflight_accepts_writable_nested_new_child`: a path below non-existent intermediate parents is accepted because the nearest existing ancestor is writable.
- `test_preflight_checks_free_space`: `minimum_bytes: 1` succeeds and `minimum_bytes: u64::MAX` fails on the temp filesystem.

- [ ] **Step 2: Run the external target and verify RED**

Run:

```bash
cd cachyos-boot-rescue
cargo test --test backup_tests
```

Expected: the new filesystem-preflight tests fail because the checks are not implemented.

- [ ] **Step 3: Add `libc` as a direct dependency**

Add `libc = "0.2"` to `[dependencies]`. Run `cargo check` once to update `Cargo.lock` consistently; do not add any other package.

- [ ] **Step 4: Implement exact filesystem checks**

Implement:

1. `PathExists`: use `symlink_metadata`, so a broken symlink still exists.
2. `PathAbsent`: use `symlink_metadata` and require `NotFound`.
3. `CommandExists`: reuse the current PATH lookup and executable-mode check.
4. `MountPoint`: parse `/proc/self/mountinfo`; compare the exact decoded mount-point field. Decode mountinfo escapes `\\040`, `\\011`, `\\012`, and `\\134`.
5. `WritablePath`: find the nearest existing ancestor; use `faccessat` with effective-ID semantics and reject a read-only filesystem via `statvfs`.
6. `FreeSpace`: call `statvfs` on the existing path and compute `f_bavail * f_frsize` with checked/saturating arithmetic.

Every error must include the checked path or command and the failed requirement description.

- [ ] **Step 5: Wire requirements into preflight and application**

Replace `check_precondition` internals with a loop over `requirements`, calling `evaluate_requirement`. Keep global preconditions in `run_preflight` and re-run a step precondition immediately before that step’s commands.

- [ ] **Step 6: Run focused tests and verify GREEN**

Run:

```bash
cd cachyos-boot-rescue
cargo test --test backup_tests
cargo test --lib operations::backup
cargo clippy --all-targets --all-features -- -D warnings
```

Expected: all commands pass.

- [ ] **Step 7: Inspect the task checkpoint**

Run `git diff --check` and inspect `Cargo.toml`, `Cargo.lock`, `src/backup.rs`, and `tests/backup_tests.rs`. Confirm no unrelated dependency changed. Do not commit.

---

### Task 3: Mandatory post-step validation and accurate journal transitions

**Files:**
- Modify: `cachyos-boot-rescue/src/backup.rs`
- Modify: `cachyos-boot-rescue/tests/backup_tests.rs`

**Interfaces:**
- Consumes: `StepValidation`, `PreflightRequirement`, `evaluate_requirement` from Tasks 1–2.
- Produces:
  - `pub fn evaluate_validation(validation: &StepValidation) -> Result<()>`
  - `TransactionEventType::ConfirmationRequested`
  - `TransactionEventType::RollbackStarted`
  - `TransactionEventType::StepValidationFailed`
  - `fn try_transition(&mut self, new_state: TransactionState, event_type: TransactionEventType, message: impl Into<String>) -> Result<()>`

- [ ] **Step 1: Add RED tests for validation failure and journal semantics**

Add to `tests/backup_tests.rs`:

- `test_failed_post_validation_rolls_back_and_reports`: a command changes a temporary file, validation requires the original content marker that is absent, and the result is an error with the original file restored and transaction state `RolledBack`.
- `test_successful_post_validation_reaches_validating`: the command creates the required temporary file, validation passes, and state becomes `Validating`.
- `test_spawn_failure_restores_and_rolls_back`: a missing executable follows a successful temporary-file mutation; the mutation is restored and state is `RolledBack`.
- `test_command_timeout_restores_and_rolls_back`: a short transaction timeout kills a sleeping command after a temporary-file mutation; the mutation is restored and state is `RolledBack`.
- `test_journal_distinguishes_rollback_started_and_rolled_back`: read `journal.jsonl` after a failed step and assert that `RollbackStarted` precedes `TransactionRolledBack`.
- `test_confirmation_request_is_not_recorded_as_given`: immediately after `request_confirmation`, assert the journal contains `ConfirmationRequested` and no `ConfirmationGiven` event.

- [ ] **Step 2: Run the external target and verify RED**

Run `cargo test --test backup_tests`.

Expected: validation is not executed and journal event semantics do not yet match the assertions.

- [ ] **Step 3: Execute validation after commands and before `Validating`**

In `apply_step`:

1. Run all step commands.
2. Call `evaluate_validation` when `step.validation` is `Some`.
3. On failure, journal `StepValidationFailed`, trigger the existing automatic rollback path, and return an error containing the validation description.
4. On success, transition to `Validating` with `StepApplied`.

A mutable step without validation cannot reach this point because Task 1 rejects it in preflight.

- [ ] **Step 4: Make transition events explicit**

Change `try_transition` to the exact signature in the Interfaces block and pass the event type/message at every call site.

Use these mappings:

- `Planned -> PreflightPassed`: `PreflightChecked`
- `PreflightPassed -> BackedUp`: `BackupCreated`
- `BackedUp -> AwaitingConfirmation`: `ConfirmationRequested`
- `AwaitingConfirmation|Validating -> Applying`: `StepStarted`
- `Applying -> Validating`: `StepApplied`
- `Applying|Validating|AwaitingConfirmation -> RollingBack`: `RollbackStarted`
- `RollingBack -> RolledBack`: `TransactionRolledBack`
- `RollingBack|any -> Failed`: `TransactionFailed`
- `Validating -> Committed`: `TransactionCommitted`

`record_confirmation` remains the only producer of `ConfirmationGiven`.

- [ ] **Step 5: Remove duplicate or premature journal events**

Remove the duplicate `BackupCreated`, `StepStarted`, `StepApplied`, and premature “rollback concluído” records. The transition journal event is the source of truth for state and result.

Before recording the current step as applied, make the durable `applied_step_ids` include that step. If journaling fails, restore the previous in-memory list and state.

- [ ] **Step 6: Run focused tests and verify GREEN**

Run:

```bash
cd cachyos-boot-rescue
cargo test --test backup_tests
cargo test --lib operations::backup
cargo test --test app_reducer_tests
```

Expected: all pass.

- [ ] **Step 7: Inspect the task checkpoint**

Run `git diff --check` and inspect journal ordering and the `applied_step_ids` update. Do not commit.

---

### Task 4: Stable hashes and backup integrity before application

**Files:**
- Modify: `cachyos-boot-rescue/src/backup.rs`
- Modify: `cachyos-boot-rescue/tests/backup_tests.rs`

**Interfaces:**
- Consumes: existing backup manifest and `apply_step`.
- Produces:
  - `pub const BACKUP_FORMAT_VERSION: u32 = 2`
  - `pub fn stable_hash_bytes(bytes: &[u8]) -> String` returning `fnv1a64:<16 lowercase hex digits>`
  - `fn stable_hash_reader<R: Read>(reader: R) -> Result<String>`
  - `fn stable_file_hash(path: &Path) -> Result<String>`
  - `fn verify_backup_file(backup_root: &Path, path: &Path, record: &BackupFileRecord) -> Result<()>`
  - `BackupFileRecord.hash: Option<String>` instead of `Option<Vec<u64>>`

- [ ] **Step 1: Add RED tests for backup integrity**

Add to `tests/backup_tests.rs`:

- `test_apply_step_refuses_tampered_backup`: create the backup, overwrite the copied backup file with different bytes, attempt the step, and assert the command did not run and the target remains unchanged.
- `test_apply_step_refuses_symlink_backup`: replace the copied backup file with a symlink to another regular file, attempt the step, and assert the command did not run.
- `test_apply_step_refused_without_backup_or_confirmation`: call `apply_step` before preflight/backup and after backup but before confirmation; assert no command runs and the target remains absent.
- `test_backup_copy_is_verified_before_backed_up_state`: after `create_backup`, assert the copied file hash matches the manifest hash and the state is `BackedUp`.

- [ ] **Step 2: Run the external target and verify RED**

Run `cargo test --test backup_tests`.

Expected: tampered/symlink backup tests fail because `apply_step` currently checks only manifest membership.

- [ ] **Step 3: Implement deterministic streaming hashes**

Implement FNV-1a 64 over file bytes in 8 KiB chunks and format it as `fnv1a64:<hex>`. Use the same helper for the source and copied backup. Update `BackupFileRecord.hash` and all comparisons to `String`; remove `DefaultHasher` and whole-file `read_to_end` hashing.

Document in the type comment that this checksum detects accidental corruption; the private backup root is the trust boundary.

- [ ] **Step 4: Make backup creation atomic and verified**

For each regular file:

1. Copy into a uniquely named temporary regular file under the transaction backup root with mode `0600`.
2. Sync the temporary file.
3. Calculate its stable hash.
4. Compare it with the source hash; mismatch is an error.
5. Rename the temporary file to the final relative backup path.
6. Sync the containing directory.

Do not transition to `BackedUp` or persist a successful manifest if any copy/hash fails.

- [ ] **Step 5: Gate application on backup integrity**

Before running the first command of a step, call `verify_backup_file` for every affected path covered by that step. Verification must require:

- the resolved backup path remains under `backup_root`;
- `symlink_metadata` says regular file, not symlink;
- the stable hash equals `record.hash`.

Any failure returns `Error::invalid_state` and must not execute any command.

- [ ] **Step 6: Run focused tests and verify GREEN**

Run:

```bash
cd cachyos-boot-rescue
cargo test --test backup_tests
cargo test --lib operations::backup
```

Expected: all pass.

- [ ] **Step 7: Inspect the task checkpoint**

Run `git diff --check` and verify no file-content hash uses `DefaultHasher` or `read_to_end`. Do not commit.

---

### Task 5: Persisted path state and last-observed fingerprints

**Files:**
- Modify: `cachyos-boot-rescue/src/backup.rs`
- Modify: `cachyos-boot-rescue/tests/backup_tests.rs`

**Interfaces:**
- Consumes: stable hash helper and versioned manifest from Task 4.
- Produces:
  - `pub enum PathState { Missing, File { hash: String, size: u64, mode: u32, owner: Option<FileOwner> }, Directory { mode: u32, owner: Option<FileOwner> }, Symlink { target: PathBuf } }`
  - `BackupFileRecord.last_observed_state: Option<PathState>`
  - `fn observe_path_state(path: &Path) -> Result<PathState>`
  - `fn capture_observed_states(&mut self, step: &RepairStep) -> Result<()>`
  - `PersistedManifest.format_version: u32`
  - `JournalRecord.format_version: u32`

- [ ] **Step 1: Add RED tests for durable observed state**

Add to `tests/backup_tests.rs`:

- `test_successful_step_persists_last_observed_state`: after a successful step, reload `manifest.json` and assert the affected record has `last_observed_state: Some(PathState::File { ... })` matching the current file.
- `test_failed_command_persists_partial_state_before_rollback`: use a command that changes the target and exits non-zero; the final manifest must show the last observed state before restoration.
- `test_manifest_excludes_file_content`: back up a file containing a unique marker and assert the persisted manifest bytes do not contain that marker.
- `test_manifest_format_version_is_two`: persisted manifest JSON contains `format_version: 2`.

- [ ] **Step 2: Run the external target and verify RED**

Run `cargo test --test backup_tests`.

Expected: compilation fails because `PathState` and `last_observed_state` do not exist.

- [ ] **Step 3: Add the path-state model**

Implement `PathState` with the exact variants from the Interfaces block. Use `symlink_metadata` so the final symlink is not followed. Include file mode and owner in file/directory states; omit mtime because transaction activity may legitimately update it.

`observe_path_state` returns `Missing` when `symlink_metadata` reports `NotFound`.

- [ ] **Step 4: Persist observations atomically**

Add `last_observed_state: Option<PathState>` to `BackupFileRecord`, `format_version: u32` to the persisted manifest, and `format_version: u32` to `JournalRecord`. Set both format versions to `BACKUP_FORMAT_VERSION`, and write the version on every new journal event.

After all commands in a step succeed, call `capture_observed_states(step)` and persist the updated manifest before the transition to `Validating`.

On normal command failure, call `capture_observed_states(step)` before automatic rollback, then persist it. If capture itself fails, preserve the original command error as the primary error and add the capture failure to rollback failures.

- [ ] **Step 5: Validate recovered manifest versions**

`Transaction::recover` must reject a manifest or journal record whose `format_version` is not `BACKUP_FORMAT_VERSION`. It must also reject a last-observed state whose path kind disagrees with the original record in a way that cannot be restored.

- [ ] **Step 6: Run focused tests and verify GREEN**

Run:

```bash
cd cachyos-boot-rescue
cargo test --test backup_tests
cargo test --lib operations::backup
```

Expected: all pass.

- [ ] **Step 7: Inspect the task checkpoint**

Run `git diff --check` and verify manifest writes remain atomic and synchronized. Do not commit.

---

### Task 6: Scoped rollback and destination-divergence protection

**Files:**
- Modify: `cachyos-boot-rescue/src/backup.rs`
- Modify: `cachyos-boot-rescue/tests/backup_tests.rs`

**Interfaces:**
- Consumes: `PathState`, `last_observed_state`, applied-step journal data from Tasks 3–5.
- Produces:
  - `fn rollback_scope(&self) -> BTreeSet<PathBuf>`
  - `fn destination_matches_observed_state(path: &Path, record: &BackupFileRecord) -> Result<bool>`
  - `RollbackResult.failed_paths` must include divergence paths and reasons.

- [ ] **Step 1: Add RED tests for scope and external divergence**

Add to `tests/backup_tests.rs`:

- `test_rollback_does_not_touch_unapplied_step_paths`: plan has two steps; apply only the first step; externally change a file owned only by the second step; request rollback before applying the second step; the second-step file must remain unchanged and outside `restored_paths`.
- `test_rollback_preserves_external_change_after_applied_step`: after a successful step, change the target outside the transaction; request rollback; assert the external content remains, `failed_paths` names the target, and state is `Failed`.
- `test_rollback_restores_normal_applied_step`: normal successful step followed by explicit rollback restores the original content and ends in `RolledBack`.

- [ ] **Step 2: Run the external target and verify RED**

Run `cargo test --test backup_tests`.

Expected: scope/divergence tests fail because rollback currently restores every manifest record and does not compare destination state.

- [ ] **Step 3: Compute the applied rollback scope**

Implement `rollback_scope` as the union of `affected_paths` from `self.applied_steps`, in plan order, returned as a `BTreeSet<PathBuf>` for deterministic behavior.

`restore_from_backup` must iterate only manifest records whose original path belongs to that scope. Paths belonging only to unapplied steps are never restored or removed.

- [ ] **Step 4: Compare destination state before restore**

For each path in scope:

1. Observe the current `PathState`.
2. If `last_observed_state` exists, require exact equality; mismatch is a fatal failed path and the current content is preserved.
3. If no observed state exists (interrupted command), require the current state to equal the original state. Otherwise report a conservative divergence and preserve the current content.
4. Only after a match, verify the backup hash, atomically restore, and verify the restored hash.

For a path marked `existed_before: false`, removal is allowed only when the current state matches the last observed `Missing`/`File` state or no observed state exists and the path is still `Missing`.

- [ ] **Step 5: Preserve failure semantics**

A divergent destination, failed backup hash, failed restore, or failed rollback command contributes to `failed_paths`/`failures`. `perform_rollback` sets `success` only when both collections are empty. `rollback_after_failure` transitions to `RolledBack` only on success and to `Failed` otherwise.

- [ ] **Step 6: Run focused tests and verify GREEN**

Run:

```bash
cd cachyos-boot-rescue
cargo test --test backup_tests
cargo test --lib operations::backup
```

Expected: all pass.

- [ ] **Step 7: Inspect the task checkpoint**

Run `git diff --check` and confirm `restore_from_backup` cannot reach a path outside `rollback_scope`. Do not commit.

---

### Task 7: External recovery and journal-corruption matrix

**Files:**
- Modify: `cachyos-boot-rescue/tests/backup_tests.rs`
- Modify: `cachyos-boot-rescue/src/backup.rs` only if a black-box test exposes a real defect.

**Interfaces:**
- Consumes: public `JournalRecord`, `TransactionEventType`, `TransactionState`, `Transaction::recover`, `Transaction::resume`.
- Produces: black-box coverage of every recoverable and terminal state; no new production API unless required by a failing invariant.

- [ ] **Step 1: Add the recovery matrix tests**

Add to `tests/backup_tests.rs`:

- `test_recover_backed_up_requires_new_confirmation`
- `test_recover_awaiting_confirmation_requires_new_confirmation`
- `test_recover_applying_blocks_reapply_and_allows_rollback`
- `test_recover_validating_blocks_reapply_and_allows_rollback`
- `test_recover_rolling_back_allows_finish_rollback`
- `test_conservative_resume_refuses_unknown_changed_destination`: simulate an interruption in `Applying` without a persisted observed state, change the target, resume, request rollback, and assert the changed target is preserved and reported as unreverted.
- `test_resume_rejects_planned_preflight_and_terminal_states`
- `test_recover_tolerates_only_truncated_final_journal_line`
- `test_recover_rejects_invalid_json_in_middle_of_journal`
- `test_recover_rejects_non_monotonic_sequence`
- `test_recover_rejects_manifest_from_different_session`
- `test_recover_rejects_manifest_path_outside_backup_root`

Use a helper that reads the last valid sequence, appends a public `JournalRecord` for the desired state, and invokes `recover`/`resume`. All files remain under a temporary root.

- [ ] **Step 2: Run the external target and verify RED or characterization GREEN**

Run `cargo test --test backup_tests`.

Expected: some matrix tests may already pass as characterization tests. Any failure identifies a real recovery defect and must be fixed with a focused production change and rerun.

- [ ] **Step 3: Fix only defects exposed by the matrix**

For each failure:

1. Add the smallest production fix in `src/backup.rs`.
2. Rerun the single failing test.
3. Rerun the full external target.

Do not broaden the API or add recovery modes not specified by the spec.

- [ ] **Step 4: Run focused tests and verify GREEN**

Run:

```bash
cd cachyos-boot-rescue
cargo test --test backup_tests
cargo test --lib operations::backup
```

Expected: all pass.

- [ ] **Step 5: Inspect the task checkpoint**

Run `git diff --check` and confirm the recovery matrix has no ignored or skipped tests. Do not commit.

---

### Task 8: Canonical safety docs, error semantics, and JSON schemas

**Files:**
- Create: `Docs/safety/BACKUP_POLICY.md`
- Create: `Docs/safety/ROLLBACK.md`
- Create: `Docs/safety/DESTRUCTIVE_OPERATIONS.md`
- Create: `Docs/architecture/ERROR_HANDLING.md`
- Create: `Docs/schemas/backup/repair-plan.schema.json`
- Create: `Docs/schemas/backup/backup-manifest.schema.json`
- Create: `Docs/schemas/backup/journal-record.schema.json`
- Modify: `Docs/modules/backup.md`
- Modify: `Docs/ai/DOCUMENTATION_MAP.md`
- Modify: `Docs/README.md`
- Modify: `Docs/ai/CURRENT_STATUS.md`
- Modify: `PHASE7_PLAN.md`
- Modify: `Docs/superpowers/specs/2026-11-11-phase7-backup-transaction-hardening-design.md`

**Interfaces:**
- Consumes: the final public types and persisted JSON shapes from Tasks 1–7.
- Produces: one canonical documentation set matching the implementation and no premature “Phase 7 concluded” claim.

- [ ] **Step 1: Write `BACKUP_POLICY.md`**

Document:

- backup scope and private `0700` transaction root;
- stable checksum format and its accidental-corruption scope;
- retention policy calculates candidates only and never deletes automatically;
- backups in progress are never selected for cleanup;
- manual destructive cleanup is outside Phase 7;
- local-only storage and no remote backup.

- [ ] **Step 2: Write `ROLLBACK.md`**

Document the exact state flow, applied-step scope, normal failure rollback, crash recovery, conservative unknown destination state, external divergence behavior, `RolledBack` versus `Failed`, warnings, and the operator action required after `Failed`.

- [ ] **Step 3: Write `DESTRUCTIVE_OPERATIONS.md`**

Document explicit per-plan confirmation, fingerprint binding, preflight/backup/validation order, authorized roots, visible commands, no generic “yes to everything”, and the limitation that arbitrary command arguments cannot be statically confined.

- [ ] **Step 4: Write `ERROR_HANDLING.md`**

Document the project error categories and the Phase 7 semantics for:

- preflight failure: remains `Planned`;
- backup integrity failure: does not enter `BackedUp`;
- command/validation failure: automatic rollback attempt;
- rollback divergence/failure: `Failed` with explicit paths;
- warning versus fatal result;
- original error preservation.

- [ ] **Step 5: Create the three JSON schemas**

Use JSON Schema Draft 2020-12. Each schema must set `$schema`, `$id`, `title`, `description`, `type`, `properties`, `required`, and `additionalProperties: false` unless a documented extension field requires otherwise.

Required top-level shapes:

- `repair-plan.schema.json`: `plan_id`, `title`, `description`, `steps`, `global_preconditions`, `authorized_roots`.
- `backup-manifest.schema.json`: `format_version`, `session_id`, `timestamp_seconds`, `timestamp_nanos`, `backup_dir`, `files`, `notes`; each file record contains `hash`, `size`, `perms`, `owner`, `mtime`, `atime`, `kind`, `link_target`, `backup_relative_path`, `existed_before`, and `last_observed_state`.
- `journal-record.schema.json`: `format_version`, `sequence`, `session_id`, `event_type`, `state`, `timestamp`, `message`, `applied_step_ids`.

The schemas must match the actual serde field names and enum values. Do not document fields that are not persisted.

- [ ] **Step 6: Update the module and indexes**

Update `Docs/modules/backup.md` to describe the final API, state semantics, scope, fingerprints, validation, and external test file. Add the safety/error/schema documents to `DOCUMENTATION_MAP.md` and `Docs/README.md` without creating duplicate topics.

- [ ] **Step 7: Reconcile the older Phase 7 plan and design**

In `PHASE7_PLAN.md`, link the closure plan/spec and correct any acceptance checkbox that was previously marked complete without evidence.

At the top of the 2026-11-11 hardening design, add a short status note that the acceptance-closure design supersedes unresolved acceptance items and that the module remains physically in `src/backup.rs` for this safety-focused diff; do not rewrite the historical rationale.

- [ ] **Step 8: Update the phase status conservatively**

In `Docs/ai/CURRENT_STATUS.md`, record the implemented behavior and any remaining limitation. Keep Phase 7 as **Em andamento** until a person reviews the final `src/backup.rs` diff. Do not put a speculative test count in the status; Task 9 will insert the exact count after the full test run. Do not claim hardware validation.

- [ ] **Step 9: Validate JSON and documentation references**

Run:

```bash
python3 -m json.tool Docs/schemas/backup/repair-plan.schema.json >/dev/null
python3 -m json.tool Docs/schemas/backup/backup-manifest.schema.json >/dev/null
python3 -m json.tool Docs/schemas/backup/journal-record.schema.json >/dev/null
```

Then use `grep`/the repository search tool to confirm every referenced path exists and no new document duplicates an existing canonical topic.

Expected: all JSON parses and all links resolve.

- [ ] **Step 10: Inspect the task checkpoint**

Run `git diff --check` and inspect all documentation changes against the final code types. Do not commit.

---

### Task 9: Full verification, graph refresh, and safety review gate

**Files:**
- Modify only files required to fix a verification failure.
- Update generated graph outputs only if `graphify update .` changes tracked project outputs according to repository policy.

**Interfaces:**
- Consumes: all prior tasks.
- Produces: evidence that the Phase 7 closure is internally consistent and ready for human diff review.

- [ ] **Step 1: Run formatting verification**

From `cachyos-boot-rescue/`:

```bash
cargo fmt --check
```

Expected: no output and exit status 0. If it fails, run `cargo fmt`, inspect only the intended Rust diff, and rerun the check.

- [ ] **Step 2: Run Clippy with warnings denied**

```bash
cargo clippy --all-targets --all-features -- -D warnings
```

Expected: exit status 0 with no warnings.

- [ ] **Step 3: Run all target tests**

```bash
cargo test --all-targets
```

Expected: every unit, integration, example, and binary target passes; record the exact total test count and update `Docs/ai/CURRENT_STATUS.md` plus the test-count statement in `Docs/modules/backup.md` with that verified value. Keep Phase 7 **Em andamento** pending human diff review.

- [ ] **Step 4: Run the locked build**

```bash
cargo build --locked
```

Expected: exit status 0 and no `Cargo.lock` drift.

- [ ] **Step 5: Run repository integrity checks**

```bash
cd ..
git diff --check
git status --short
```

Expected: no whitespace errors; the status lists only the pre-existing local work plus this plan’s intended files. Do not reset unrelated changes.

- [ ] **Step 6: Refresh the knowledge graph**

From the repository root:

```bash
graphify update .
```

Expected: the graph updates successfully and reports the changed code/docs. If graphify reports an integrity warning, surface it and do not hide it.

- [ ] **Step 7: Request the mandatory safety review**

Provide the final diff to the `safety-reviewer` subagent, explicitly covering `src/backup.rs`, authorized-root confinement, backup integrity, destination divergence, rollback scope, journal recovery, and test isolation. The reviewer must not edit files.

Expected: no unresolved blocker/high-severity finding. If the configured reviewer model is unavailable, report that infrastructure limitation and keep Phase 7 **Em andamento** pending the required human review.

- [ ] **Step 8: Present the diff for human review**

Report:

- files changed and behavior added;
- exact test count and all four verification results;
- graph update result;
- safety-review result or infrastructure limitation;
- remaining limitations and untested hardware scenarios;
- that Phase 7 remains **Em andamento** until the user reviews `src/backup.rs`.

Do not commit, merge, publish, or mark the phase concluded in this step.

---

### Task 10: Versioned recovery marker and exhaustive reconciliation

**Files:**
- Modify: `cachyos-boot-rescue/src/backup.rs`

**Interfaces:**
- Consumes: `DirectoryHandle`, `write_atomic_json_at`, `read_optional_json_file_at`, `TransactionState`, `RepairStep`, and the approved design in `Docs/superpowers/specs/2026-11-20-phase7-acceptance-closure-design.md` §8.7.1.
- Produces:
  - `pub const RECOVERY_STATE_VERSION: u32 = 1`
  - `enum RecoveryPhase { Applying, RollingBack, RolledBack, Failed, Committed }` with `snake_case` serde names
  - `struct PersistedRecoveryState { format_version: u32, session_id: String, phase: RecoveryPhase, applied_step_ids: Vec<String>, updated_at: String }`
  - `fn write_recovery_state_at(root: &DirectoryHandle, state: &PersistedRecoveryState) -> Result<()>`
  - `fn read_recovery_state_at(root: &DirectoryHandle, expected_session_id: &str) -> Result<Option<PersistedRecoveryState>>`
  - `fn reconcile_recovery_state(journal_state: &TransactionState, journal_applied_step_ids: &[String], marker: Option<&PersistedRecoveryState>, expected_session_id: &str, planned_steps: &[RepairStep]) -> Result<(TransactionState, Vec<String>)>`

- [ ] **Step 1: Add RED unit tests for persistence and reconciliation**

Add unit tests in `src/backup.rs` with these exact behaviors:

- `test_recovery_state_round_trip_preserves_private_mode`: write a marker through the rooted helper, read it back, compare every field, and assert mode bits are `0600`.
- `test_recovery_state_read_refuses_symlink`: replace the marker name with a symlink to an external fixture and assert the read fails without modifying the target.
- `test_reconcile_recovery_state_without_marker_uses_journal`: an absent marker preserves the legacy journal state and scope.
- `test_reconcile_recovery_state_uses_write_ahead_applied_steps`: marker `Applying` includes one more valid step than the journal and the reconciled scope includes that step.
- `test_reconcile_recovery_state_uses_terminal_journal_after_marker_lag`: marker `Applying` plus terminal journal yields the journal terminal state.
- `test_reconcile_recovery_state_uses_terminal_marker_after_journal_failure`: marker `Failed` plus non-terminal journal yields `Failed`.
- `test_reconcile_recovery_state_rejects_conflicting_terminal_states`: marker `RolledBack` plus journal `Failed` is an error.
- `test_reconcile_recovery_state_rejects_shorter_marker_scope`: marker scope shorter than the journal scope is an error.

- [ ] **Step 2: Run the focused tests and verify RED**

Run:

```bash
cd cachyos-boot-rescue
cargo test --lib recovery_state -- --nocapture
cargo test --lib reconcile_recovery_state -- --nocapture
```

Expected: compilation fails because the marker types and helpers do not exist.

- [ ] **Step 3: Implement the versioned marker model**

In `src/backup.rs`, define the exact interfaces above. Use `RECOVERY_STATE_VERSION = 1`, derive `Serialize`/`Deserialize`, use `#[serde(rename_all = "snake_case")]` for `RecoveryPhase`, persist `updated_at` as an RFC 3339 UTC timestamp, and keep the persisted type private. The marker filename is exactly `recovery-state.json`.

- [ ] **Step 4: Implement rooted atomic persistence**

Use `write_atomic_json_at` for the exclusive temporary file, file `fsync`, `renameat`, and directory `fsync`. Read with `read_optional_json_file_at`, which must continue to use `openat(..., O_NOFOLLOW)` and require a regular file. `read_recovery_state_at` receives the expected session id and rejects a marker whose `format_version` is not `RECOVERY_STATE_VERSION` or whose `session_id` differs from that expected id.

- [ ] **Step 5: Implement the exhaustive reconciliation function**

Match exhaustively over the marker phase and journal state:

- absent marker returns the journal state and journal scope;
- non-terminal marker plus non-terminal journal returns the marker phase and marker scope;
- non-terminal marker plus terminal journal returns the terminal journal state;
- terminal marker plus non-terminal or identical terminal journal returns the marker terminal state;
- different terminal states return `Error::invalid_state`.

Validate both applied-step lists as prefixes of `planned_steps`. When a marker exists, reject a marker scope shorter than the journal scope; otherwise use the marker scope so a write-ahead current step is not omitted.

- [ ] **Step 6: Run the focused tests and verify GREEN**

Run:

```bash
cd cachyos-boot-rescue
cargo test --lib recovery_state -- --nocapture
cargo test --lib reconcile_recovery_state -- --nocapture
```

Expected: all focused tests pass. Do not commit.

---

### Task 11: Write-ahead phase integration and recovery behavior

**Files:**
- Modify: `cachyos-boot-rescue/src/backup.rs`
- Modify: `cachyos-boot-rescue/tests/backup_tests.rs`

**Interfaces:**
- Consumes: Task 10 marker types and reconciliation function.
- Produces:
  - `fn persist_recovery_phase(&mut self, phase: RecoveryPhase) -> Result<()>`
  - `Transaction::recover` reads and validates `recovery-state.json` before returning reconciled state and scope.
  - `Transaction::resume` uses the reconciled state and applied-step scope.
  - A `#[cfg(test)]` deterministic journal-write failure injector for the M2 RED/GREEN test.

- [ ] **Step 1: Add RED tests for write-ahead ordering and recovery**

Add unit coverage in `src/backup.rs`:

- `test_apply_step_marker_write_failure_prevents_command`: force `recovery-state.json` persistence to fail, assert `apply_step` returns the marker error, and assert the command sentinel was not created.
- `test_journal_append_failure_during_rollback_persists_failed_marker`: inject one journal append failure during rollback, assert the rollback result preserves the failure, assert `recovery-state.json` phase is `failed`, and assert `Transaction::recover` does not return `Applying`.
- `test_marker_rolling_back_blocks_reapply_and_allows_rollback`: reconcile marker `RollingBack`, assert `resume` exposes `RollingBack`, `apply_step` is refused, and explicit rollback remains available.
- `test_marker_session_mismatch_is_rejected`.
- `test_marker_version_mismatch_is_rejected`.
- `test_marker_symlink_is_rejected_without_touching_target`.

Add black-box coverage in `tests/backup_tests.rs`:

- `test_apply_step_recovery_marker_failure_prevents_command`: create a directory at `recovery-state.json` before `apply_step`; assert the command did not run.
- `test_recover_uses_recovery_marker_when_journal_append_failed`: in the step command sequence, copy a changed fixture over the target, run `/bin/chmod 0400` on `journal.jsonl`, then run `/bin/false` to trigger automatic rollback; after `apply_step` returns, restore the journal to mode `0600`; assert `recover` returns `Failed` rather than `Applying` and `resume` is refused. The test process must run with a non-root effective uid so mode `0400` prevents the journal append; if the crate's CI contract later permits root execution, replace this black-box trigger with a public test-only failure injector rather than weakening the assertion.

- [ ] **Step 2: Run the focused tests and verify RED**

Run:

```bash
cd cachyos-boot-rescue
cargo test --lib recovery_marker -- --nocapture
cargo test --lib journal_append_failure_during_rollback -- --nocapture
cargo test --test backup_tests recovery_marker -- --nocapture
```

Expected: the new tests fail because `apply_step`, rollback, and recovery do not yet use the marker.

- [ ] **Step 3: Make `Applying` a mandatory pre-command write-ahead phase**

In `apply_step`, after all non-mutating gates and before `StepStarted`:

1. append the current step to `applied_steps`;
2. persist marker `Applying` with the current scope;
3. if marker persistence fails, remove the just-added step and return without running a command;
4. only then append `StepStarted` to the journal and execute commands.

A later journal failure must keep the marker and enter the rollback path; it must not erase the write-ahead scope.

- [ ] **Step 4: Make `RollingBack` a mandatory pre-mutation phase**

In `rollback_after_failure_with_failures`, persist marker `RollingBack` before the `RollbackStarted` journal event and before any rollback command or restore. If marker persistence fails, add the failure to `RollbackResult.failures` but continue the data-preserving rollback attempt.

- [ ] **Step 5: Persist terminal phases in the approved order**

For terminal transitions:

1. append the terminal journal event first;
2. after a successful journal append, persist the matching marker phase;
3. if the terminal journal append fails, persist marker `Failed` and aggregate the journal failure;
4. if the marker persistence fails after a successful terminal journal append, aggregate the marker failure without reopening the terminal journal state.

Use `RolledBack` only for a successful rollback, `Failed` for an unresolved rollback or terminal journal failure, and `Committed` after a durable `TransactionCommitted` journal event.

- [ ] **Step 6: Reconcile marker and journal during recovery**

In `Transaction::recover`:

1. read the journal exactly as before and preserve its corruption/version checks;
2. read the optional marker through the rooted helper;
3. validate marker version, session, and applied-step prefix;
4. call `reconcile_recovery_state`;
5. return the reconciled state and conservative applied-step scope.

In `Transaction::resume`, use the reconciled scope and set `recovered_needs_rollback = true` for reconciled `Applying` and `RollingBack`. A marker terminal phase must keep `resume` refusing the transaction.

- [ ] **Step 7: Run focused and module-level tests and verify GREEN**

Run:

```bash
cd cachyos-boot-rescue
cargo test --lib recovery_marker -- --nocapture
cargo test --lib journal_append_failure_during_rollback -- --nocapture
cargo test --test backup_tests recovery_marker -- --nocapture
cargo test --lib operations::backup
cargo test --test backup_tests
```

Expected: all pass. Do not commit.

---

### Task 12: Conservative idempotence when restoration already completed

**Files:**
- Modify: `cachyos-boot-rescue/src/backup.rs`
- Modify: `cachyos-boot-rescue/tests/backup_tests.rs`

**Interfaces:**
- Consumes: `BackupFileRecord`, `PathState`, `observe_authorized_target_state`, and the Task 11 marker recovery behavior.
- Produces:
  - `fn original_path_state(record: &BackupFileRecord) -> Result<PathState>`
  - rollback restoration treats a destination already equal to the original state as restored instead of divergent.

- [ ] **Step 1: Add the RED black-box test**

Add `test_resume_rollback_accepts_destination_already_restored`:

1. apply a temporary step that changes a target;
2. simulate a crash after restoration by writing the original bytes back while the manifest still contains the changed `last_observed_state`;
3. persist marker `RollingBack` and journal state `RollingBack` for the same session;
4. resume and request rollback;
5. assert the result is successful, the target remains original, and the path is not reported in `failed_paths`.

- [ ] **Step 2: Run the test and verify RED**

Run:

```bash
cd cachyos-boot-rescue
cargo test --test backup_tests test_resume_rollback_accepts_destination_already_restored -- --nocapture
```

Expected: the test fails because the current comparison treats the restored destination as divergent from the changed observed state.

- [ ] **Step 3: Reconstruct the original state from the manifest**

Implement `original_path_state`:

- `existed_before == false` maps to `PathState::Missing`;
- a regular file maps to `PathState::File` using the persisted hash, size, octal permission mode parsed with the existing `0o7777` mask, and owner;
- a directory maps to `PathState::Directory` using the persisted octal permission mode parsed with the existing `0o7777` mask and owner;
- a symlink maps to `PathState::Symlink` using the literal persisted target.

Return an explicit error when a regular-file record has no hash.

- [ ] **Step 4: Accept an already-restored destination conservatively**

In `restore_from_backup`, when the destination does not match `last_observed_state`, observe it through the authorized descriptor and compare it with `original_path_state(record)`. If equal, add the path to `restored_paths` and skip both backup restoration and overwrite. If not equal, preserve the existing divergence failure. Never replace a non-matching destination.

- [ ] **Step 5: Run focused and module-level tests and verify GREEN**

Run:

```bash
cd cachyos-boot-rescue
cargo test --test backup_tests test_resume_rollback_accepts_destination_already_restored -- --nocapture
cargo test --test backup_tests
cargo test --lib operations::backup
```

Expected: all pass. Document that arbitrary rollback commands are not assumed idempotent. Do not commit.

---

### Task 13: Recovery marker schema and canonical documentation

**Files:**
- Create: `Docs/schemas/backup/recovery-state.schema.json`
- Modify: `Docs/modules/backup.md`
- Modify: `Docs/safety/ROLLBACK.md`
- Modify: `Docs/architecture/ERROR_HANDLING.md`
- Modify: `Docs/ai/CURRENT_STATUS.md`
- Modify: `.superpowers/sdd/2026-11-20-phase7-acceptance-closure-implementation/progress.md`

**Interfaces:**
- Consumes: the implemented marker JSON shape and reconciliation behavior from Tasks 10–12.
- Produces: one canonical schema and documentation that match the verified implementation.

- [ ] **Step 1: Create the JSON Schema**

Create Draft 2020-12 `recovery-state.schema.json` with required fields `format_version`, `session_id`, `phase`, `applied_step_ids`, and `updated_at`; `additionalProperties: false`; `phase` restricted to `applying`, `rolling_back`, `rolled_back`, `failed`, and `committed`; and `format_version` constrained to integer `1`.

- [ ] **Step 2: Document recovery semantics**

Update `Docs/modules/backup.md` and `Docs/safety/ROLLBACK.md` with:

- `recovery-state.json` purpose, private mode, atomic write, and own version;
- write ordering before mutable commands and before rollback;
- the exact marker/journal reconciliation matrix;
- terminal conflicts fail closed;
- journal corruption remains an error;
- already-restored destination behavior;
- the limitation that arbitrary rollback commands are not assumed idempotent.

Update `Docs/architecture/ERROR_HANDLING.md` so a terminal journal append failure is described as preserving the primary error, aggregating the journal failure, and persisting marker `Failed` when possible.

- [ ] **Step 3: Reconcile the phase status and ledger**

Keep Phase 7 **Em andamento**. Update `Docs/ai/CURRENT_STATUS.md` and the SDD ledger with behavior that has test evidence; do not insert a test count until the final full-suite run. Record the M2 design approval and the exact focused RED→GREEN evidence.

- [ ] **Step 4: Validate the schema and references**

Run:

```bash
python3 -m json.tool Docs/schemas/backup/recovery-state.schema.json >/dev/null
git diff --check
```

Expected: the schema parses and no whitespace errors exist. Do not commit.

---

### Task 14: Final verification, review patch, and renewed safety gate

**Files:**
- Modify only files required to fix a verification failure.
- Regenerate: `.superpowers/sdd/2026-11-20-phase7-acceptance-closure-implementation/final-review.patch`

**Interfaces:**
- Consumes: all prior tasks.
- Produces: current evidence that the Phase 7 closure is ready for human diff review, without claiming integration.

- [ ] **Step 1: Run all four mandatory Rust gates**

From `cachyos-boot-rescue/`:

```bash
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets
cargo build --locked
```

Expected: every command exits 0. Record the exact all-target test count.

- [ ] **Step 2: Run the MSRV reproduction**

Run:

```bash
cargo +1.99.0 build --locked
cargo +1.99.0 test --all-targets
```

Expected: both pass on Rust 1.99.0 with the same test count.

- [ ] **Step 3: Update verified documentation counts**

Replace stale counts only in `Docs/ai/CURRENT_STATUS.md` and `Docs/modules/backup.md` with the exact counts from Steps 1–2. Keep Phase 7 **Em andamento** pending the required human diff review.

- [ ] **Step 4: Refresh repository integrity and Graphify**

Run from the repository root:

```bash
git diff --check
git status --short
graphify update .
```

Expected: no whitespace errors; only intended local work is present; Graphify updates without integrity warnings. Do not reset unrelated changes.

- [ ] **Step 5: Regenerate the exact human-review patch**

Regenerate `final-review.patch` from the current uncommitted state so it includes the untracked `cachyos-boot-rescue/src/backup.rs` and `cachyos-boot-rescue/tests/backup_tests.rs`. Verify the patch contains the exact marker, reconciliation, rollback-idempotence, and focused-test changes rather than the stale prior snapshot.

- [ ] **Step 6: Request the renewed safety review**

Provide the regenerated patch and current source snapshot to `safety-reviewer`. The review must explicitly cover marker write ordering, marker/journal reconciliation, journal corruption behavior, destination already restored, rollback scope, fd-relative containment, and test isolation. The reviewer must not edit files.

Expected: no unresolved blocker, critical, or high-severity finding. Low/informational residuals must be explicitly listed in the final report rather than silently omitted.

- [ ] **Step 7: Present the exact diff for human review**

Report the exact files, test counts, four gate results, MSRV result, Graphify result, safety-review result, and residual limitations. State that Phase 7 remains **Em andamento** until a person reviews the exact `cachyos-boot-rescue/src/backup.rs` diff.

Do not commit, merge, publish, or begin Phase 8 in this task.
