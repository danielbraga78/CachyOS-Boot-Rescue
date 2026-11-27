//! Reducer puro para transições de estado.

use crate::app::state::{AppState, OperationState};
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
        AppCommand::CancelTransaction => {
            let AppState::TransactionReview { return_to } = &model.state else {
                return false;
            };
            model.shared.repair_plan = None;
            model.shared.confirmed_repair_plan = None;
            model.state = (**return_to).clone();
        }
        _ => return false,
    }
    true
}

/// Reducer puro: recebe modelo e evento, retorna novo modelo e comandos a despachar.
pub fn reduce(model: AppModel, event: AppEvent) -> (AppModel, Vec<AppCommand>) {
    let mut model = model;
    let commands = Vec::new();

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
        AppEvent::ChrootCommandCompleted(_) => {
            model.operation = OperationState::Idle;
            // Mantém ChrootActive, apenas loga resultado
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
        AppEvent::ReportExported(_) => {
            model.operation = OperationState::Idle;
            // Apenas loga sucesso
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
    }

    (model, commands)
}
