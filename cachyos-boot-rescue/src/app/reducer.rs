//! Reducer puro para transições de estado.

use crate::app::events::ChrootCommandOutcome;
use crate::app::state::{AppState, ExportStatus, OperationState};
use crate::app::{AppCommand, AppEvent, AppModel, OpId, OpKind};

/// Aplica comandos puramente locais da revisão de transação.
pub fn apply_transaction_review_command(model: &mut AppModel, command: &AppCommand) -> bool {
    match command {
        AppCommand::ShowTransactionReview { plan } => {
            model.shared.repair_plan = Some(plan.clone());
            model.shared.confirmed_repair_plan = None;
            model.state = AppState::TransactionReview {
                return_to: Box::new(model.state.clone()),
            };
        }
        AppCommand::ConfirmTransaction => {
            let AppState::TransactionReview { return_to } = &model.state else {
                return false;
            };
            let Some(plan) = model.shared.repair_plan.take() else {
                return false;
            };
            model.shared.confirmed_repair_plan = Some(plan);
            model.state = (**return_to).clone();
        }
        AppCommand::ConfirmRepairTransaction { fingerprint } => {
            let AppState::TransactionReview { return_to } = &model.state else {
                return false;
            };
            if model.shared.repair_confirmation_fingerprint != Some(*fingerprint) {
                return false;
            }
            let Some(plan) = model.shared.repair_plan.take() else {
                return false;
            };
            model.shared.confirmed_repair_plan = Some(plan);
            model.state = (**return_to).clone();
        }
        AppCommand::CancelTransaction => {
            let AppState::TransactionReview { return_to } = &model.state else {
                return false;
            };
            model.shared.repair_plan = None;
            model.shared.confirmed_repair_plan = None;
            model.state = (**return_to).clone();
        }
        AppCommand::CancelRepairTransaction { fingerprint } => {
            let AppState::TransactionReview { return_to } = &model.state else {
                return false;
            };
            if model.shared.repair_confirmation_fingerprint != Some(*fingerprint) {
                return false;
            }
            model.shared.repair_plan = None;
            model.shared.confirmed_repair_plan = None;
            model.shared.repair_confirmation_fingerprint = None;
            model.state = (**return_to).clone();
        }
        AppCommand::BackToDiagnostic => {
            if matches!(
                model.state,
                AppState::RepairSelect { .. } | AppState::RepairValidation { .. }
            ) {
                model.state = AppState::Diagnostic;
                model.shared.repair_plan = None;
                model.shared.confirmed_repair_plan = None;
                model.shared.repair_confirmation_fingerprint = None;
            } else {
                return false;
            }
        }
        _ => return false,
    }
    true
}

/// Reducer puro: recebe modelo e evento, retorna novo modelo e comandos a despachar.
pub fn reduce(model: AppModel, event: AppEvent) -> (AppModel, Vec<AppCommand>) {
    let mut model = model;
    let mut commands = Vec::new();

    match event {
        AppEvent::DiscoveryCompleted(Ok(report)) => {
            model.shared.discovery_report = Some(report);
            model.state = AppState::InstallSelect;
            model.operation = OperationState::Idle;
        }
        AppEvent::DiscoveryCompleted(Err(e)) => {
            model.state = AppState::Error {
                message: e.to_string(),
            };
            model.operation = OperationState::Idle;
        }
        AppEvent::MountPlanCompleted(Ok(plan)) => {
            model.shared.mount_plan = Some(plan);
            model.state = AppState::MountReview;
            model.operation = OperationState::Idle;
        }
        AppEvent::MountPlanCompleted(Err(e)) => {
            model.state = AppState::Error {
                message: e.to_string(),
            };
            model.operation = OperationState::Idle;
        }
        AppEvent::MountProgress {
            stage,
            percent: _,
            message: _,
        } => {
            model.state = AppState::MountProgress { stage };
            if !matches!(model.operation, OperationState::Running { .. }) {
                model.operation = OperationState::Running {
                    op_id: OpId::new(),
                    kind: OpKind::Mount,
                    cancel_requested: false,
                };
            }
        }
        AppEvent::MountCompleted(Ok(session)) => {
            model.shared.mount_session = Some(session);
            model.state = AppState::ChrootActive;
            model.operation = OperationState::Idle;
        }
        AppEvent::MountCompleted(Err(e)) => {
            model.state = AppState::Error {
                message: e.to_string(),
            };
            model.operation = OperationState::Idle;
        }
        AppEvent::ChrootCommandCompleted(result) => {
            match result {
                Ok(outcome) => {
                    // Persiste resultado e histórico: sobrevivem à recriação da tela.
                    model.shared.chroot_history.push(outcome.clone());
                    model.shared.chroot_last_result = Some(outcome);
                }
                Err(e) => {
                    // Não descarta falhas silenciosamente: registra o erro no histórico.
                    let outcome = ChrootCommandOutcome {
                        command: String::new(),
                        exit_code: -1,
                        stdout: String::new(),
                        stderr: e.to_string(),
                        timed_out: false,
                        truncated: false,
                    };
                    model.shared.chroot_history.push(outcome.clone());
                    model.shared.chroot_last_result = Some(outcome);
                }
            }
            model.operation = OperationState::Idle;
            // Mantém ChrootActive
        }
        AppEvent::ChrootPrepared(Ok(_)) => {
            model.operation = OperationState::Idle;
            // Mantém ChrootActive
        }
        AppEvent::ChrootPrepared(Err(e)) => {
            model.state = AppState::Error {
                message: e.to_string(),
            };
            model.operation = OperationState::Idle;
        }
        AppEvent::ChrootCleanedUp(_) => {
            // Limpeza feita, volta para MountReview
            model.state = AppState::MountReview;
            model.operation = OperationState::Idle;
        }
        AppEvent::ReportExported(result) => {
            model.shared.export_status = Some(match result {
                Ok(path) => ExportStatus::Success(path),
                Err(error) => ExportStatus::Failure(error.to_string()),
            });
            model.operation = OperationState::Idle;
        }
        AppEvent::DiagnosticCompleted(Ok(run)) => {
            model.shared.diagnostic_report = Some(run);
            model.state = AppState::Diagnostic;
            model.operation = OperationState::Idle;
        }
        AppEvent::DiagnosticCompleted(Err(e)) => {
            model.state = AppState::Error {
                message: e.to_string(),
            };
            model.operation = OperationState::Idle;
        }
        AppEvent::TerminalResize => {
            // UI trata, no-op no model
        }
        AppEvent::Tick => {
            // No-op
        }
        AppEvent::DiagnosticWithFindings {
            result: Ok(run),
            candidate_idx,
            findings,
        } => {
            model.shared.diagnostic_report = Some(run);
            model.state = AppState::RepairSelect {
                candidate_idx,
                findings,
            };
            model.operation = OperationState::Idle;
        }
        AppEvent::DiagnosticWithFindings { result: Err(e), .. } => {
            model.state = AppState::Error {
                message: e.to_string(),
            };
            model.operation = OperationState::Idle;
        }
        AppEvent::RepairPlanPrepared(Ok((plan, fingerprint))) => {
            model.state = AppState::RepairProgress {
                current_step: 0,
                total_steps: plan.steps.len(),
                plan: plan.clone(),
            };
            model.shared.repair_plan = Some(plan.clone());
            model.shared.confirmed_repair_plan = None;
            model.shared.repair_confirmation_fingerprint = Some(fingerprint);
            commands.push(AppCommand::ShowTransactionReview { plan });
            model.operation = OperationState::Idle;
        }
        AppEvent::RepairPlanPrepared(Err(error)) => {
            model.state = AppState::Error {
                message: error.to_string(),
            };
            model.operation = OperationState::Idle;
        }
        AppEvent::RepairTransactionCancelled => {
            model.shared.repair_plan = None;
            model.shared.confirmed_repair_plan = None;
            model.shared.repair_confirmation_fingerprint = None;
            model.state = AppState::Diagnostic;
            model.operation = OperationState::Idle;
        }
        AppEvent::RepairCompleted(Ok(result)) => {
            model.state = AppState::RepairValidation {
                result,
                validation: None,
            };
            model.shared.repair_plan = None;
            model.shared.confirmed_repair_plan = None;
            model.shared.repair_confirmation_fingerprint = None;
            model.operation = OperationState::Idle;
        }
        AppEvent::RepairCompleted(Err(e)) => {
            model.state = AppState::Error {
                message: e.to_string(),
            };
            model.operation = OperationState::Idle;
        }
        AppEvent::RepairValidationCompleted(Ok(validation)) => {
            if let AppState::RepairValidation {
                validation: current,
                ..
            } = &mut model.state
            {
                *current = Some(validation);
            }
            model.operation = OperationState::Idle;
        }
        AppEvent::RepairValidationCompleted(Err(e)) => {
            model.state = AppState::Error {
                message: e.to_string(),
            };
            model.operation = OperationState::Idle;
        }
    }

    (model, commands)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn report_export_result_is_preserved_for_user_feedback() {
        let model = AppModel::default();
        let path = PathBuf::from("/tmp/session-log.tar.gz");

        let (model, _) = reduce(model, AppEvent::ReportExported(Ok(path.clone())));

        assert_eq!(
            model.shared.export_status,
            Some(ExportStatus::Success(path))
        );
    }

    #[test]
    fn report_export_failure_is_preserved_for_user_feedback() {
        let model = AppModel::default();

        let (model, _) = reduce(
            model,
            AppEvent::ReportExported(Err(crate::error::Error::internal("falha de teste"))),
        );

        assert_eq!(
            model.shared.export_status,
            Some(ExportStatus::Failure(
                "Erro interno: falha de teste".to_string()
            ))
        );
    }
}
