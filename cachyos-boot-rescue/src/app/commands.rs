//! Comandos da aplicação (solicitações de execução).

use crate::app::model::OpId;
use crate::diagnostic::types::DiagnosticConfig;
use crate::operations::backup::RepairPlan;
use crate::repair::{RepairChoices, RepairKind};
use crate::storage::MountPlanSelections;
use std::path::PathBuf;

/// Comandos que podem ser despachados para o TaskManager.
#[derive(Debug, Clone)]
pub enum AppCommand {
    /// Inicia descoberta de hardware/instalações.
    RunDiscovery,
    /// Move a seleção na lista de instalações para o índice informado.
    /// Não inicia operação; apenas atualiza o estado de navegação no modelo.
    SelectInstall { idx: usize },
    /// Abre configuração explícita das partições da instalação selecionada.
    StartMountSetup { candidate_idx: usize },
    /// Cancela a configuração da montagem e volta à seleção de instalação.
    CancelMountSetup,
    /// Constrói plano de montagem com as escolhas confirmadas na tela de configuração.
    BuildMountPlan {
        candidate_idx: usize,
        selections: MountPlanSelections,
    },
    /// Executa montagem com o plano fornecido.
    ExecuteMount { plan: crate::storage::MountPlan },
    /// Executa comando no chroot.
    ExecuteChrootCommand { command: Vec<String> },
    /// Executa diagnóstico de bootloader para o candidato selecionado.
    RunDiagnostic {
        candidate_idx: usize,
        config: DiagnosticConfig,
    },
    /// Cancela operação em andamento.
    CancelOperation { op_id: OpId },
    /// Exporta relatório sanitizado.
    ExportReport { output_path: PathBuf },
    /// Exporta o log interno sanitizado para o diretório de trabalho atual.
    ExportSessionLog,
    /// Sai da aplicação.
    Quit,
    /// Volta da seleção de instalação para a tela de descoberta.
    BackToDiscovery,
    /// Volta para a tela de boas-vindas (cancela operações em andamento quando apropriado).
    BackToWelcome,
    /// Abre revisão humana de um plano de reparo; não executa comandos.
    ShowTransactionReview { plan: RepairPlan },
    /// Confirma o plano atualmente exibido.
    ConfirmTransaction,
    /// Confirma a revisão do plano de reparo identificado pelo fingerprint.
    ConfirmRepairTransaction { fingerprint: u64 },
    /// Cancela a revisão sem autorizar operações.
    CancelTransaction,
    /// Cancela somente a transação de reparo exibida.
    CancelRepairTransaction { fingerprint: u64 },
    /// Inicia o fluxo automático de reparo com escolhas confirmadas.
    StartAutoRepair {
        candidate_idx: usize,
        choices: RepairChoices,
    },
    /// Encerra o chroot atual sem encerrar a aplicação.
    LeaveChroot,
    /// Evento de redimensionamento do terminal.
    TerminalResize,
    /// Tick periódico para timeouts/animations.
    Tick,
    /// Inicia diagnóstico específico para seleção de reparo.
    RunRepair {
        candidate_idx: usize,
        config: DiagnosticConfig,
    },
    /// Constrói e prepara um plano transacional após revisão do diagnóstico.
    BuildRepairPlan {
        candidate_idx: usize,
        kind: RepairKind,
    },
    /// Retorna da seleção/resultado de reparo ao diagnóstico sem mutação.
    BackToDiagnostic,
    /// Reentra no chroot usando o plano de montagem já executado, sem remontar.
    /// Usado depois de `LeaveChroot` para retomar a recuperação sem perder o alvo.
    /// Carrega a identidade (fingerprint) do plano exibido ao usuário; o runtime
    /// valida a correspondência com o plano efetivamente montado antes de reabrir.
    ReenterChroot {
        /// Fingerprint do plano apresentado ao usuário no momento da solicitação.
        presented_plan_fingerprint: u64,
    },
    /// Abre um overlay de confirmação modal. O comando anexado é executado
    /// quando o usuário confirma; pressionar Esc cancela sem executar nada.
    OpenConfirmOverlay {
        title: String,
        message: String,
        confirm_command: Box<AppCommand>,
    },
}
