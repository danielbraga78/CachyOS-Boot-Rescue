//! Estados de navegação da aplicação.

use crate::app::events::ChrootCommandOutcome;
use crate::app::model::{MountStage, OpId, OpKind};
use crate::chroot::ChrootManager;
use crate::diagnostic::types::{DiagnosticRun, Finding};
use crate::discovery::types::DiscoveryReport;
use crate::error::Error;
use crate::operations::backup::RepairPlan;
use crate::repair::RepairResult;
use crate::repair::ValidationResult;
use crate::storage::MountPlan;
use crate::storage::MountSession;
use std::path::PathBuf;

/// Resultado visível da última exportação de relatório/log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportStatus {
    Success(PathBuf),
    Failure(String),
}

/// Estado principal de navegação da aplicação.
#[derive(Debug, Clone, PartialEq)]
pub enum AppState {
    /// Tela inicial de boas-vindas.
    Welcome,
    /// Tela de descoberta (auto-inicia discovery).
    Discovery,
    /// Tela de seleção de instalação Linux.
    InstallSelect,
    /// Confirmação da raiz e configuração explícita de ESP/subvolume.
    MountSetup,
    /// Tela de revisão do plano de montagem.
    MountReview,
    /// Tela de progresso da montagem.
    MountProgress { stage: MountStage },
    /// Tela de chroot ativo.
    ChrootActive,
    /// Tela de diagnóstico de bootloader.
    Diagnostic,
    /// Tela de logs e relatórios.
    LogsReport,
    /// Revisão de um plano de reparo antes de qualquer execução.
    TransactionReview { return_to: Box<AppState> },
    /// Reparação de bootloader em andamento.
    RepairSelect {
        candidate_idx: usize,
        findings: Vec<Finding>,
    },
    /// Reparação de bootloader em execução.
    RepairProgress {
        current_step: usize,
        total_steps: usize,
        plan: RepairPlan,
    },
    /// Resultado da validação do reparo.
    RepairValidation {
        result: RepairResult,
        validation: Option<ValidationResult>,
    },
    /// Tela de erro.
    Error { message: String },
    /// Encerramento ordenado da aplicação.
    Quit,
}

/// Dados compartilhados entre telas.
#[derive(Debug, Default)]
pub struct SharedData {
    /// Relatório de descoberta.
    pub discovery_report: Option<DiscoveryReport>,
    /// Plano de montagem.
    pub mount_plan: Option<MountPlan>,
    /// Sessão de montagem ativa.
    pub mount_session: Option<MountSession>,
    /// Gerenciador de chroot (propriedade única).
    pub chroot_manager: Option<ChrootManager>,
    /// Comandos enviados no chroot, usados para navegação do histórico.
    pub chroot_command_history: Vec<String>,
    /// Histórico de comandos executados no chroot.
    ///
    /// Persiste em `SharedData` para sobreviver à recriação da tela, que ocorre
    /// a cada evento recebido pelo loop principal da aplicação.
    pub chroot_history: Vec<ChrootCommandOutcome>,
    /// Resultado do último comando executado no chroot.
    pub chroot_last_result: Option<ChrootCommandOutcome>,
    /// Relatório de diagnóstico.
    pub diagnostic_report: Option<DiagnosticRun>,
    /// Plano de reparo aguardando revisão.
    pub repair_plan: Option<RepairPlan>,
    /// Cópia exata do plano confirmado pelo usuário.
    pub confirmed_repair_plan: Option<RepairPlan>,
    /// Fingerprint retornado pela transação para esta confirmação específica.
    pub repair_confirmation_fingerprint: Option<u64>,
    /// ID da sessão.
    pub session_id: String,
    /// Último erro ocorrido.
    pub last_error: Option<Error>,
    /// Resultado da última exportação, exibido na tela de logs.
    pub export_status: Option<ExportStatus>,
}

/// Estado de uma operação em andamento.
#[derive(Debug, Clone, PartialEq)]
pub enum OperationState {
    /// Nenhuma operação rodando.
    Idle,
    /// Operação rodando.
    Running {
        /// ID único da operação.
        op_id: OpId,
        /// Tipo da operação.
        kind: OpKind,
        /// Se cancelamento foi solicitado.
        cancel_requested: bool,
    },
    /// Operação bloqueada por outra incompatível.
    Blocked { reason: String },
}
