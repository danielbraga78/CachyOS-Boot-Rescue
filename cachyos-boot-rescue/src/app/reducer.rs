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
                // O aviso de reparo indisponível é estado da tela de
                // diagnóstico: retornar a ela não pode ressuscitar um motivo
                // antigo de bloqueio.
                model.shared.repair_block_reason = None;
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
            // Neste momento shared.mount_plan é exatamente o plano que o
            // usuário confirmou e o runtime montou: registra sua identidade
            // como o alvo efetivamente montado.
            model.shared.executed_plan_fingerprint = model
                .shared
                .mount_plan
                .as_ref()
                .map(crate::storage::MountPlan::fingerprint);
            // Montagem bem-sucedida é ponto de recuperação: falha anterior
            // deixa de valer.
            model.shared.last_error = None;
            model.state = AppState::ChrootActive;
            model.operation = OperationState::Idle;
        }
        AppEvent::MountCompleted(Err(e)) => {
            // Montagem falhou: nenhum alvo foi executado (o runtime limpa o
            // plano ativo ao iniciar a montagem).
            model.shared.executed_plan_fingerprint = None;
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
        AppEvent::ChrootCycleStarted { generation } => {
            // O runtime confirmou o início de um novo ciclo de chroot: a UI
            // adota a geração e passa a correlacionar os eventos seguintes.
            // Recuperação bem-sucedida: falhas anteriores de reentrada e o
            // motivo de bloqueio de reparo deixam de valer.
            model.shared.chroot_generation = generation;
            model.shared.chroot_reentry_pending = false;
            model.shared.last_error = None;
            model.shared.repair_block_reason = None;
            model.state = AppState::ChrootActive;
            model.operation = OperationState::Idle;
        }
        AppEvent::ChrootPrepared { generation, result } => {
            if generation != model.shared.chroot_generation {
                // Resultado de um ciclo antigo: obsoleto, ignorado.
                model.operation = OperationState::Idle;
            } else {
                match result {
                    Ok(()) => {
                        model.operation = OperationState::Idle;
                        // Mantém ChrootActive
                    }
                    Err(e) => {
                        model.state = AppState::Error {
                            message: e.to_string(),
                        };
                        model.operation = OperationState::Idle;
                    }
                }
            }
        }
        AppEvent::ChrootCleanedUp { generation, result } => {
            let is_current = generation == model.shared.chroot_generation;
            // Enquanto uma reentrada está pendente, a limpeza do ciclo atual
            // é o encerramento do ciclo antigo: obsoleta, não transiciona.
            let stale_outgoing = model.shared.chroot_reentry_pending && is_current;
            if stale_outgoing || !is_current {
                // Evento obsoleto: ignorado sem transição de UI. A falha de
                // limpeza do ciclo antigo (pseudo-fs não desmontado) não pode
                // ser descartada — preservada para apresentação.
                if let Err(e) = result {
                    model.shared.last_error = Some(e);
                }
                model.operation = OperationState::Idle;
            } else {
                // Limpeza do ciclo atual concluída, volta para MountReview.
                model.shared.chroot_reentry_pending = false;
                // Falha de limpeza (pseudo-fs não desmontado) não pode ser
                // descartada: preservada para apresentação na tela.
                if let Err(e) = result {
                    model.shared.last_error = Some(e);
                }
                model.state = AppState::MountReview;
                model.operation = OperationState::Idle;
            }
        }
        AppEvent::ChrootReentryRejected { reason } => {
            // A reentrada solicitada foi recusada antes de criar task: cancela
            // a expectativa de novo ciclo, volta ao ponto da solicitação e
            // preserva o motivo para apresentação inline na tela.
            model.shared.chroot_reentry_pending = false;
            model.shared.last_error = Some(crate::error::Error::invalid_state(reason, None));
            model.state = AppState::MountReview;
            model.operation = OperationState::Idle;
        }
        AppEvent::RepairBlocked { reason } => {
            // O reparo não começou: o diagnóstico em curso é preservado e o
            // motivo fica visível na própria tela de diagnóstico, com o
            // caminho de volta à montagem/reentrada.
            model.shared.repair_block_reason = Some(reason);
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
