use cachyos_boot_rescue::app::{
    AppCommand, AppEvent, AppModel, AppState, MountStage, OpId, OpKind, OperationState,
    apply_transaction_review_command,
};
use cachyos_boot_rescue::discovery::types::DiscoveryReport;
use cachyos_boot_rescue::discovery::types::UefiState;
use cachyos_boot_rescue::error::Error;
use cachyos_boot_rescue::operations::backup::create_repair_plan;
use cachyos_boot_rescue::storage::{MountPlan, MountSession};
use chrono::Utc;
use std::path::PathBuf;

fn dummy_discovery_report() -> DiscoveryReport {
    DiscoveryReport {
        timestamp: Utc::now(),
        session_id: "test-session".to_string(),
        uefi_state: UefiState::Uefi,
        devices: vec![],
        esp_candidates: vec![],
        linux_candidates: vec![],
        diagnostics: vec![],
        lsblk_version: None,
        blkid_version: None,
    }
}

fn dummy_mount_plan() -> MountPlan {
    MountPlan::new()
}

#[test]
fn test_welcome_to_discovery_on_start() {
    let model = AppModel::default();
    let (model, cmds) = cachyos_boot_rescue::app::reduce(model, AppEvent::Tick);
    assert!(matches!(model.state, AppState::Welcome));
    assert!(cmds.is_empty());
}

#[test]
fn test_discovery_completed_ok_transitions_to_install_select() {
    let model = AppModel {
        state: AppState::Discovery,
        ..Default::default()
    };
    let report = dummy_discovery_report();
    let (model, cmds) =
        cachyos_boot_rescue::app::reduce(model, AppEvent::DiscoveryCompleted(Ok(report)));
    assert!(matches!(model.state, AppState::InstallSelect));
    assert!(model.shared.discovery_report.is_some());
    assert!(cmds.is_empty());
}

#[test]
fn test_discovery_completed_err_transitions_to_error() {
    let model = AppModel {
        state: AppState::Discovery,
        ..Default::default()
    };
    let (model, cmds) = cachyos_boot_rescue::app::reduce(
        model,
        AppEvent::DiscoveryCompleted(Err(Error::command("lsblk", "failed", None, None))),
    );
    assert!(matches!(model.state, AppState::Error { .. }));
    assert!(cmds.is_empty());
}

#[test]
fn test_install_select_to_mount_review_on_build_plan() {
    let model = AppModel {
        state: AppState::InstallSelect,
        selected_install: Some(0),
        shared: cachyos_boot_rescue::app::state::SharedData {
            discovery_report: Some(dummy_discovery_report()),
            ..Default::default()
        },
        ..Default::default()
    };
    let (model, cmds) = cachyos_boot_rescue::app::reduce(
        model,
        AppEvent::MountPlanCompleted(Ok(dummy_mount_plan())),
    );
    assert!(matches!(model.state, AppState::MountReview));
    assert!(model.shared.mount_plan.is_some());
    assert!(cmds.is_empty());
}

#[test]
fn test_mount_review_to_mount_progress_on_execute_mount() {
    let model = AppModel {
        state: AppState::MountReview,
        shared: cachyos_boot_rescue::app::state::SharedData {
            mount_plan: Some(dummy_mount_plan()),
            ..Default::default()
        },
        ..Default::default()
    };
    let (model, _cmds) = cachyos_boot_rescue::app::reduce(
        model,
        AppEvent::MountProgress {
            stage: MountStage::Preparing,
            percent: 0,
            message: "Starting".into(),
        },
    );
    assert!(matches!(model.state, AppState::MountProgress { .. }));
}

#[test]
fn test_mount_completed_ok_transitions_to_chroot_active() {
    let model = AppModel {
        state: AppState::MountProgress {
            stage: MountStage::Finalizing,
        },
        ..Default::default()
    };
    let session = MountSession::new(PathBuf::from("/mnt/root"));
    let (model, cmds) =
        cachyos_boot_rescue::app::reduce(model, AppEvent::MountCompleted(Ok(session)));
    assert!(matches!(model.state, AppState::ChrootActive));
    assert!(model.shared.mount_session.is_some());
    assert!(cmds.is_empty());
}

#[test]
fn test_mount_progress_keeps_operation_running_and_cancellable() {
    let op_id = OpId::new();
    let model = AppModel {
        state: AppState::MountReview,
        operation: OperationState::Running {
            op_id,
            kind: OpKind::Mount,
            cancel_requested: false,
        },
        ..Default::default()
    };

    let (model, _) = cachyos_boot_rescue::app::reduce(
        model,
        AppEvent::MountProgress {
            stage: MountStage::MountingRoot,
            percent: 25,
            message: "Montando raiz".into(),
        },
    );

    assert!(matches!(
        model.operation,
        OperationState::Running {
            kind: OpKind::Mount,
            cancel_requested: false,
            ..
        }
    ));
    assert!(matches!(model.state, AppState::MountProgress { .. }));
}

#[test]
fn test_transaction_review_confirms_and_cancels_without_execution() {
    let plan = create_repair_plan(
        "Plano de teste".to_string(),
        "Sem comandos reais".to_string(),
        vec![],
        vec![],
    );
    let mut model = AppModel::default();
    assert!(apply_transaction_review_command(
        &mut model,
        &AppCommand::ShowTransactionReview { plan: plan.clone() }
    ));
    assert!(matches!(model.state, AppState::TransactionReview { .. }));
    assert_eq!(model.shared.repair_plan.as_ref(), Some(&plan));

    assert!(apply_transaction_review_command(
        &mut model,
        &AppCommand::ConfirmTransaction
    ));
    assert_eq!(model.state, AppState::Welcome);
    assert_eq!(model.shared.confirmed_repair_plan.as_ref(), Some(&plan));

    assert!(apply_transaction_review_command(
        &mut model,
        &AppCommand::ShowTransactionReview { plan: plan.clone() }
    ));
    assert!(apply_transaction_review_command(
        &mut model,
        &AppCommand::CancelTransaction
    ));
    assert_eq!(model.state, AppState::Welcome);
    assert!(model.shared.repair_plan.is_none());
    assert!(model.shared.confirmed_repair_plan.is_none());
}

// Fase 2 do plano CHROOT_RECOVERY_FLOW_REFINEMENT: o modelo compartilhado
// mantém a identidade (fingerprint) do plano EFETIVAMENTE montado, distinta
// do plano apenas construído/exibido (shared.mount_plan).

#[test]
fn test_mount_completed_ok_records_executed_plan_fingerprint() {
    let mut model = AppModel {
        state: AppState::MountProgress {
            stage: MountStage::Finalizing,
        },
        ..Default::default()
    };
    let plan = dummy_mount_plan();
    let expected_fingerprint = plan.fingerprint();
    model.shared.mount_plan = Some(plan);

    let session = MountSession::new(PathBuf::from("/mnt/root"));
    let (model, _) = cachyos_boot_rescue::app::reduce(model, AppEvent::MountCompleted(Ok(session)));

    assert_eq!(
        model.shared.executed_plan_fingerprint,
        Some(expected_fingerprint)
    );
}

#[test]
fn test_mount_completed_err_clears_executed_plan_fingerprint() {
    let mut model = AppModel::default();
    model.shared.executed_plan_fingerprint = Some(12345);

    let (model, _) = cachyos_boot_rescue::app::reduce(
        model,
        AppEvent::MountCompleted(Err(Error::internal("falha de montagem"))),
    );

    assert_eq!(model.shared.executed_plan_fingerprint, None);
}

#[test]
fn test_rebuilt_plan_keeps_executed_fingerprint_until_remounted() {
    // Cenário do achado 1: alvo A montado; usuário reconstrói o plano (B).
    // O fingerprint executado (A) deve permanecer até a nova montagem — é
    // ele que permite à UI detectar a divergência.
    let mut model = AppModel::default();
    let plan_a = dummy_mount_plan();
    model.shared.mount_plan = Some(plan_a.clone());
    model.shared.executed_plan_fingerprint = Some(plan_a.fingerprint());

    let plan_b = {
        let mut plan = MountPlan::new();
        plan.entries
            .push(cachyos_boot_rescue::storage::MountPlanEntry {
                mount_type: cachyos_boot_rescue::storage::MountType::Root,
                device_path: PathBuf::from("/dev/sdb2"),
                mount_point: PathBuf::from("/"),
                fs_type: cachyos_boot_rescue::discovery::types::FilesystemType::Ext4,
                options: "defaults".to_string(),
                is_btrfs_subvolume: false,
                subvolume: None,
                subvolume_ref: None,
                status: cachyos_boot_rescue::storage::MountEntryStatus::Planned,
                source_device: None,
                fstab_entry: None,
                dependencies: Vec::new(),
                error: None,
            });
        plan
    };
    assert_ne!(plan_a.fingerprint(), plan_b.fingerprint());
    let (model, _) =
        cachyos_boot_rescue::app::reduce(model, AppEvent::MountPlanCompleted(Ok(plan_b)));

    assert!(model.shared.mount_plan.is_some());
    assert_eq!(
        model.shared.executed_plan_fingerprint,
        Some(plan_a.fingerprint())
    );
}

// Fase 3: correlação entre resultados de chroot e o ciclo de vida (geração)
// que os produziu — eventos de ciclos antigos são ignorados; falhas do ciclo
// atual são aplicadas.

#[test]
fn test_chroot_cycle_started_adopts_generation_and_clears_pending() {
    let mut model = AppModel {
        state: AppState::ChrootActive,
        ..Default::default()
    };
    model.shared.chroot_generation = 1;
    model.shared.chroot_reentry_pending = true;

    let (model, _) =
        cachyos_boot_rescue::app::reduce(model, AppEvent::ChrootCycleStarted { generation: 2 });

    assert_eq!(model.shared.chroot_generation, 2);
    assert!(!model.shared.chroot_reentry_pending);
    assert!(matches!(model.state, AppState::ChrootActive));
}

#[test]
fn test_stale_chroot_cleaned_up_is_ignored_during_pending_reentry() {
    // Cenário do achado 2: uma reentrada foi solicitada (pending) e o
    // ChrootCleanedUp atrasado do ciclo antigo chega — não deve devolver a
    // UI a MountReview (o novo ciclo está começando).
    let mut model = AppModel {
        state: AppState::ChrootActive,
        ..Default::default()
    };
    model.shared.chroot_generation = 1;
    model.shared.chroot_reentry_pending = true;

    let (model, _) = cachyos_boot_rescue::app::reduce(
        model,
        AppEvent::ChrootCleanedUp {
            generation: 1,
            result: Ok(()),
        },
    );

    assert!(matches!(model.state, AppState::ChrootActive));
}

#[test]
fn test_stale_chroot_cleaned_up_failure_is_preserved_without_transition() {
    // Fase 6 (Important 3): a falha de limpeza do ciclo antigo não pode ser
    // descartada — pseudo-fs não desmontado é um vazamento silencioso. O
    // motivo é preservado sem transicionar a UI (o novo ciclo está chegando).
    let mut model = AppModel {
        state: AppState::ChrootActive,
        ..Default::default()
    };
    model.shared.chroot_generation = 1;
    model.shared.chroot_reentry_pending = true;

    let (model, _) = cachyos_boot_rescue::app::reduce(
        model,
        AppEvent::ChrootCleanedUp {
            generation: 1,
            result: Err(Error::internal(
                "falha ao desmontar pseudo-fs do ciclo antigo",
            )),
        },
    );

    assert!(
        matches!(model.state, AppState::ChrootActive),
        "evento obsoleto não deve transicionar a UI"
    );
    assert!(
        model.shared.last_error.is_some(),
        "falha de limpeza do ciclo antigo deve ser preservada"
    );
}

#[test]
fn test_chroot_cleaned_up_of_current_cycle_returns_to_mount_review() {
    let mut model = AppModel {
        state: AppState::ChrootActive,
        ..Default::default()
    };
    model.shared.chroot_generation = 3;
    model.shared.chroot_reentry_pending = false;

    let (model, _) = cachyos_boot_rescue::app::reduce(
        model,
        AppEvent::ChrootCleanedUp {
            generation: 3,
            result: Ok(()),
        },
    );

    assert!(matches!(model.state, AppState::MountReview));
    assert!(!model.shared.chroot_reentry_pending);
}

#[test]
fn test_stale_chroot_prepared_is_ignored() {
    let mut model = AppModel {
        state: AppState::ChrootActive,
        ..Default::default()
    };
    model.shared.chroot_generation = 2;

    let (model, _) = cachyos_boot_rescue::app::reduce(
        model,
        AppEvent::ChrootPrepared {
            generation: 1,
            result: Err(Error::internal("evento antigo")),
        },
    );

    assert!(matches!(model.state, AppState::ChrootActive));
}

#[test]
fn test_chroot_prepared_failure_of_current_cycle_is_applied() {
    // Falha do ciclo ATUAL não pode ser ignorada.
    let mut model = AppModel {
        state: AppState::ChrootActive,
        ..Default::default()
    };
    model.shared.chroot_generation = 2;

    let (model, _) = cachyos_boot_rescue::app::reduce(
        model,
        AppEvent::ChrootPrepared {
            generation: 2,
            result: Err(Error::internal("falhou")),
        },
    );

    assert!(matches!(model.state, AppState::Error { .. }));
}

#[test]
fn test_chroot_prepared_ok_of_current_cycle_stays_chroot_active() {
    let mut model = AppModel {
        state: AppState::ChrootActive,
        ..Default::default()
    };
    model.shared.chroot_generation = 2;
    model.shared.chroot_reentry_pending = false;

    let (model, _) = cachyos_boot_rescue::app::reduce(
        model,
        AppEvent::ChrootPrepared {
            generation: 2,
            result: Ok(()),
        },
    );

    assert!(matches!(model.state, AppState::ChrootActive));
    assert!(matches!(model.operation, OperationState::Idle));
}

#[test]
fn test_chroot_reentry_rejected_clears_pending_and_preserves_error() {
    let mut model = AppModel {
        state: AppState::ChrootActive,
        ..Default::default()
    };
    model.shared.chroot_generation = 1;
    model.shared.chroot_reentry_pending = true;

    let (model, _) = cachyos_boot_rescue::app::reduce(
        model,
        AppEvent::ChrootReentryRejected {
            reason: "Já existe um chroot ativo".to_string(),
        },
    );

    assert!(matches!(model.state, AppState::MountReview));
    assert!(!model.shared.chroot_reentry_pending);
    assert!(
        model.shared.last_error.is_some(),
        "o motivo da rejeição deve ser preservado (apresentação na Fase 4)"
    );
}

// Fase 4: falhas explícitas e caminho de recuperação compreensível.

#[test]
fn test_repair_blocked_preserves_diagnostic_state_and_records_reason() {
    // 'r' sem chroot válido não pode descartar a tela de diagnóstico: o
    // motivo fica registrado e o usuário permanece onde pode agir.
    let model = AppModel {
        state: AppState::Diagnostic,
        ..Default::default()
    };

    let (model, _) = cachyos_boot_rescue::app::reduce(
        model,
        AppEvent::RepairBlocked {
            reason: "O reparo exige um chroot preparado sobre o alvo montado.".to_string(),
        },
    );

    assert!(
        matches!(model.state, AppState::Diagnostic),
        "o diagnóstico deve ser preservado"
    );
    assert_eq!(
        model.shared.repair_block_reason.as_deref(),
        Some("O reparo exige um chroot preparado sobre o alvo montado.")
    );
}

#[test]
fn test_chroot_cycle_started_clears_block_reason_and_last_error() {
    // Recuperação bem-sucedida: com o chroot preparado, o motivo do bloqueio
    // e o último erro deixam de fazer sentido.
    let mut model = AppModel {
        state: AppState::ChrootActive,
        ..Default::default()
    };
    model.shared.repair_block_reason = Some("antigo".to_string());
    model.shared.last_error = Some(Error::internal("antigo"));

    let (model, _) =
        cachyos_boot_rescue::app::reduce(model, AppEvent::ChrootCycleStarted { generation: 2 });

    assert!(model.shared.repair_block_reason.is_none());
    assert!(model.shared.last_error.is_none());
}

#[test]
fn test_chroot_cleaned_up_failure_is_preserved_and_presented() {
    // Falha na limpeza do ciclo atual não pode ser descartada silenciosamente.
    let mut model = AppModel {
        state: AppState::ChrootActive,
        ..Default::default()
    };
    model.shared.chroot_generation = 3;
    model.shared.chroot_reentry_pending = false;

    let (model, _) = cachyos_boot_rescue::app::reduce(
        model,
        AppEvent::ChrootCleanedUp {
            generation: 3,
            result: Err(Error::internal("falha ao desmontar pseudo-fs")),
        },
    );

    assert!(matches!(model.state, AppState::MountReview));
    assert!(
        model.shared.last_error.is_some(),
        "falha de limpeza deve ser preservada para apresentação"
    );
}

#[test]
fn test_mount_completed_ok_clears_last_error() {
    // Montagem bem-sucedida é um ponto de recuperação.
    let mut model = AppModel {
        state: AppState::MountProgress {
            stage: MountStage::Finalizing,
        },
        ..Default::default()
    };
    model.shared.last_error = Some(Error::internal("antigo"));

    let session = MountSession::new(PathBuf::from("/mnt/root"));
    let (model, _) = cachyos_boot_rescue::app::reduce(model, AppEvent::MountCompleted(Ok(session)));

    assert!(model.shared.last_error.is_none());
}

#[test]
fn test_back_to_diagnostic_clears_repair_block_reason() {
    // O aviso de "Reparo indisponível" é estado da tela de diagnóstico: ao
    // retornar de outra tela, um motivo antigo não pode reaparecer sem um
    // bloqueio ativo.
    let mut model = AppModel {
        state: AppState::RepairSelect {
            candidate_idx: 0,
            findings: Vec::new(),
        },
        ..Default::default()
    };
    model.shared.repair_block_reason = Some("motivo antigo".to_string());

    let applied = apply_transaction_review_command(&mut model, &AppCommand::BackToDiagnostic);

    assert!(applied);
    assert!(matches!(model.state, AppState::Diagnostic));
    assert_eq!(
        model.shared.repair_block_reason, None,
        "voltar ao diagnóstico deve limpar o motivo de bloqueio antigo"
    );
}
