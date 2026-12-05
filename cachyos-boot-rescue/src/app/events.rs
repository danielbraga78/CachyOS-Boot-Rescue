//! Eventos da aplicação (resultados/notificações).

use crate::app::model::MountStage;
use crate::diagnostic::types::{DiagnosticRun, Finding};
use crate::discovery::types::DiscoveryReport;
use crate::error::Error;
use crate::operations::backup::RepairPlan;
use crate::repair::{RepairResult, ValidationResult};
use crate::storage::MountPlan;
use crate::storage::MountSession;
use std::path::PathBuf;

/// Alias para o tipo de erro da aplicação.
pub type AppError = Error;

/// Resultado persistido de um comando executado no chroot.
///
/// Armazenado em `SharedData` para sobreviver à recriação da tela, que ocorre
/// a cada evento recebido pelo loop principal da aplicação.
#[derive(Debug, Clone)]
pub struct ChrootCommandOutcome {
    /// Comando executado (exibido ao usuário).
    pub command: String,
    /// Código de saída do comando.
    pub exit_code: i32,
    /// Saída padrão (sanitizada pelo executor).
    pub stdout: String,
    /// Saída de erro (sanitizada pelo executor).
    pub stderr: String,
    /// Se houve timeout na execução.
    pub timed_out: bool,
    /// Se a saída foi truncada.
    pub truncated: bool,
}

/// Eventos que o TaskManager emite de volta para o Reducer.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum AppEvent {
    /// Discovery concluído.
    DiscoveryCompleted(Result<DiscoveryReport, AppError>),
    /// Plano de montagem construído.
    MountPlanCompleted(Result<MountPlan, AppError>),
    /// Progresso de montagem.
    MountProgress {
        stage: MountStage,
        percent: u8,
        message: String,
    },
    /// Montagem concluída.
    MountCompleted(Result<MountSession, AppError>),
    /// Comando chroot concluído.
    ChrootCommandCompleted(Result<ChrootCommandOutcome, AppError>),
    /// Um novo ciclo de vida de chroot começou (task criada pelo runtime).
    /// A geração identifica o ciclo: eventos com geração anterior são
    /// obsoletos e devem ser ignorados pelo reducer.
    ChrootCycleStarted { generation: u64 },
    /// Chroot preparado, com a geração do ciclo que o produziu.
    ChrootPrepared {
        generation: u64,
        result: Result<(), AppError>,
    },
    /// Chroot limpo (task encerrada), com a geração do ciclo.
    ChrootCleanedUp {
        generation: u64,
        result: Result<(), AppError>,
    },
    /// Pedido de reentrada no chroot recusado pelo runtime antes de criar
    /// task (sem plano, plano divergente ou ciclo ainda vivo).
    ChrootReentryRejected { reason: String },
    /// Pedido de reparo recusado pelo runtime antes de iniciar qualquer
    /// operação (chroot não preparado, conflito de operações, alvo inválido).
    /// O diagnóstico em curso é preservado; o motivo é apresentado na própria
    /// tela de diagnóstico.
    RepairBlocked { reason: String },
    /// Relatório exportado.
    ReportExported(Result<PathBuf, AppError>),
    /// Diagnóstico concluído.
    DiagnosticCompleted(Result<DiagnosticRun, AppError>),
    /// Terminal redimensionado.
    TerminalResize,
    /// Tick periódico.
    Tick,
    /// Diagnóstico concluído com achados e instalação selecionada para reparo.
    DiagnosticWithFindings {
        result: Result<DiagnosticRun, AppError>,
        candidate_idx: usize,
        findings: Vec<Finding>,
    },
    /// Plano com backup e confirmação preparados pela transação.
    RepairPlanPrepared(Result<(RepairPlan, u64), AppError>),
    /// Revisão cancelada; nenhuma operação mutável foi autorizada.
    RepairTransactionCancelled,
    /// Repario concluído com resultado.
    RepairCompleted(Result<RepairResult, AppError>),
    /// Validação de reparo concluída.
    RepairValidationCompleted(Result<ValidationResult, AppError>),
}
