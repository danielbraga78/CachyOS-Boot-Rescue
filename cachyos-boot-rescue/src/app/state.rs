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
    /// Tela de configuração do reparo automático (wizard).
    RepairSetup { candidate_idx: usize },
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
    /// Identidade (fingerprint) do plano EFETIVAMENTE montado pelo runtime.
    ///
    /// Distingue o alvo real do plano apenas construído/exibido
    /// (`mount_plan`): definido quando uma montagem conclui com sucesso,
    /// limpo quando a montagem falha. A tecla de reentrada no chroot só é
    /// oferecida quando o plano exibido corresponde a este valor.
    pub executed_plan_fingerprint: Option<u64>,
    /// Geração do ciclo de vida de chroot atualmente adotado pela UI.
    ///
    /// O runtime identifica cada task de chroot com uma geração crescente;
    /// eventos (`ChrootPrepared`, `ChrootCleanedUp`) carregam a geração do
    /// ciclo que os produziu. Eventos de gerações anteriores são obsoletos.
    pub chroot_generation: u64,
    /// Reentrada no chroot solicitada e ainda não confirmada pelo runtime.
    ///
    /// Marcada ao aplicar `ReenterChroot` e limpa quando o novo ciclo é
    /// anunciado (`ChrootCycleStarted`), a reentrada é recusada
    /// (`ChrootReentryRejected`) ou o ciclo atual é limpo. Enquanto ativa,
    /// eventos de limpeza do ciclo antigo são obsoletos e ignorados.
    pub chroot_reentry_pending: bool,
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
    /// Motivo pelo qual o reparo está indisponível no momento do pedido.
    ///
    /// Definido quando `RunRepair` é recusado pelo runtime (ex.: chroot não
    /// preparado) e apresentado inline na tela de diagnóstico, preservando o
    /// diagnóstico e o contexto do usuário. Limpo em nova tentativa de reparo
    /// e quando um novo ciclo de chroot é confirmado.
    pub repair_block_reason: Option<String>,
}

impl SharedData {
    /// A reentrada no chroot está disponível: há plano efetivamente montado,
    /// o plano exibido corresponde a ele e nenhuma reentrada está em andamento.
    ///
    /// Fonte única do predicado — usada pela tecla `c` na revisão de montagem
    /// e pelo rodapé contextual, garantindo que o que é oferecido é o que o
    /// runtime aceita.
    pub fn chroot_reentry_available(&self) -> bool {
        if self.chroot_reentry_pending {
            return false;
        }
        match (&self.mount_plan, self.executed_plan_fingerprint) {
            (Some(plan), Some(executed)) => plan.fingerprint() == executed,
            _ => false,
        }
    }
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
