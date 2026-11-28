//! cachyos-boot-rescue library crate.

#![allow(clippy::large_enum_variant)]
#![allow(clippy::collapsible_if)]
#![allow(clippy::cmp_owned)]
#![allow(clippy::field_reassign_with_default)]
#![allow(clippy::needless_borrow)]
#![allow(clippy::unnecessary_sort_by)]
#![allow(clippy::new_without_default)]
#![allow(clippy::manual_map)]

pub mod app;
pub mod chroot;
pub mod cli;
pub mod config;
pub mod diagnostic;
pub mod discovery;
pub mod error;
pub mod logging;
pub mod operations;
pub mod repair;
pub mod runtime;
pub mod storage;
pub mod ui;

pub use crate::error::{Error, Result};
pub use crate::operations::backup::{
    BACKUP_FORMAT_VERSION, BackupEntryKind, BackupInfo, BackupManifest, BackupRetentionPolicy,
    FileOwner, JournalRecord, PathState, Precondition, PreflightRequirement, RecoveredTransaction,
    RepairPlan, RepairStep, RiskLevel, RollbackInstruction, RollbackResult, StepValidation,
    Transaction, TransactionEvent, TransactionEventType, TransactionState, create_repair_plan,
    evaluate_requirement, evaluate_validation, stable_hash_bytes, validate_repair_plan,
};
