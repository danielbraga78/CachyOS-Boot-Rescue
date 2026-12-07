//! Gerenciador de operações assíncronas e exclusão mútua de operações de escrita.

use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use crate::{
    app::{AppCommand, AppEvent, OpId, OpKind},
    diagnostic::{
        runner::{full_diagnostic_config, run_diagnostic_op},
        types::DiagnosticConfig,
    },
    discovery::{
        self,
        types::{BlockDevice, DiscoveryReport},
    },
    error::Error,
    logging,
    operations::backup::{RepairPlan, Transaction},
    operations::{chroot::run_chroot_task_with_state, execute_mount},
    repair::{RepairKind, RepairResult, ValidationResult},
    runtime::{CommandReceiver, CommandSender, EventSender, command_channel},
    storage::{self, MountPlan, MountType},
};

struct OperationHandle {
    kind: OpKind,
    task: tokio::task::JoinHandle<()>,
}

struct PendingRepair {
    kind: RepairKind,
    plan: RepairPlan,
    chroot_root: PathBuf,
    transaction: Transaction,
    fingerprint: u64,
}

/// Fronteira de execução da task de chroot: cria a task que prepara o
/// ambiente, atende comandos e faz a limpeza, devolvendo o handle.
///
/// Produção usa `spawn_real_chroot_task`; testes injetam um simulador
/// (Fase 5) que percorre preparação/limpeza/sucesso/falha sem executar
/// `findmnt`, `mount` ou chroot reais.
type ChrootTaskRunner = Arc<
    dyn Fn(
            EventSender,
            CommandReceiver,
            PathBuf,
            Option<Arc<AtomicBool>>,
            Option<Arc<AtomicBool>>,
            u64,
        ) -> tokio::task::JoinHandle<()>
        + Send
        + Sync,
>;

/// Implementação de produção da fronteira: executa a task real de chroot.
fn spawn_real_chroot_task(
    event_tx: EventSender,
    cmd_rx: CommandReceiver,
    root_mount: PathBuf,
    readiness: Option<Arc<AtomicBool>>,
    command_busy: Option<Arc<AtomicBool>>,
    generation: u64,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(run_chroot_task_with_state(
        event_tx,
        cmd_rx,
        root_mount,
        readiness,
        command_busy,
        generation,
    ))
}

/// Identidade de dispositivo entre a entrada executada do plano e o candidato
/// da descoberta: UUID quando ambos os lados o informam, senão PARTUUID, e
/// apenas como último recurso o caminho textual.
///
/// Caminhos podem ser aliases válidos do mesmo dispositivo
/// (`/dev/disk/by-uuid/...` vs `/dev/sda2`); a identidade estável é o
/// identificador do filesystem, não o nome do nó em `/dev`.
fn device_identity_matches(entry: &storage::MountPlanEntry, device: &BlockDevice) -> bool {
    let source = entry.source_device.as_ref();
    if let (Some(executed), Some(selected)) = (
        source.and_then(|d| d.uuid.as_deref()),
        device.uuid.as_deref(),
    ) {
        return executed == selected;
    }
    if let (Some(executed), Some(selected)) = (
        source.and_then(|d| d.partuuid.as_deref()),
        device.partuuid.as_deref(),
    ) {
        return executed == selected;
    }
    entry.device_path == device.path
}

/// Sonda de montagem real (Fase 6, Important 5): confirma que um caminho é
/// efetivamente um ponto de montagem antes de reabrir o chroot ou preparar
/// reparos. Produção usa `findmnt` (via `ChrootManager::is_mounted`); testes
/// injetam respostas simuladas.
type MountProbe = Arc<dyn Fn(&Path) -> bool + Send + Sync>;

/// Implementação de produção da sonda de montagem real.
fn real_mount_probe(path: &Path) -> bool {
    crate::chroot::ChrootManager::is_mounted(path)
}

/// Gerencia comandos da UI e mantém o `ChrootManager` em uma única task.
pub struct TaskManager {
    command_rx: CommandReceiver,
    event_tx: EventSender,
    active_operations: HashMap<OpId, OperationHandle>,
    finished_tx: tokio::sync::mpsc::UnboundedSender<OpId>,
    finished_rx: tokio::sync::mpsc::UnboundedReceiver<OpId>,
    discovery_report: Arc<Mutex<Option<DiscoveryReport>>>,
    active_mount_plan: Arc<Mutex<Option<MountPlan>>>,
    root_mount: PathBuf,
    chroot_command_tx: Arc<Mutex<Option<CommandSender>>>,
    chroot_task: Arc<Mutex<Option<tokio::task::JoinHandle<()>>>>,
    chroot_prepared: Arc<AtomicBool>,
    chroot_command_busy: Arc<AtomicBool>,
    /// Contador de geração dos ciclos de vida de chroot: cada task criada
    /// recebe uma geração crescente, carimbada nos eventos que emite.
    chroot_generation: u64,
    /// Geração da task de chroot atualmente registrada em `chroot_task`.
    chroot_task_generation: u64,
    /// Fronteira de execução da task de chroot (injetável para testes).
    chroot_runner: ChrootTaskRunner,
    /// Sonda de montagem real (injetável para testes).
    mount_probe: MountProbe,
    pending_repair: Option<PendingRepair>,
}

impl TaskManager {
    /// Cria um novo gerenciador com um ponto de montagem exclusivo por sessão.
    pub fn new(command_rx: CommandReceiver, event_tx: EventSender) -> Self {
        Self::with_boundaries(
            command_rx,
            event_tx,
            Arc::new(spawn_real_chroot_task),
            Arc::new(real_mount_probe),
        )
    }

    /// Cria o gerenciador com fronteiras específicas (produção: task real e
    /// sonda `findmnt`; testes: simulador de ciclo de vida e sonda simulada).
    fn with_boundaries(
        command_rx: CommandReceiver,
        event_tx: EventSender,
        chroot_runner: ChrootTaskRunner,
        mount_probe: MountProbe,
    ) -> Self {
        let session_id = uuid::Uuid::new_v4();
        let (finished_tx, finished_rx) = tokio::sync::mpsc::unbounded_channel();

        Self {
            command_rx,
            event_tx,
            active_operations: HashMap::new(),
            finished_tx,
            finished_rx,
            discovery_report: Arc::new(Mutex::new(None)),
            active_mount_plan: Arc::new(Mutex::new(None)),
            root_mount: PathBuf::from("/mnt/cachyos-boot-rescue").join(session_id.to_string()),
            chroot_command_tx: Arc::new(Mutex::new(None)),
            chroot_task: Arc::new(Mutex::new(None)),
            chroot_prepared: Arc::new(AtomicBool::new(false)),
            chroot_command_busy: Arc::new(AtomicBool::new(false)),
            chroot_generation: 0,
            chroot_task_generation: 0,
            chroot_runner,
            mount_probe,
            pending_repair: None,
        }
    }

    /// Executa o loop do TaskManager e limpa as tasks ao encerrar.
    pub async fn run(mut self) {
        loop {
            tokio::select! {
                command = self.command_rx.recv() => {
                    match command {
                        Some(AppCommand::Quit) | None => break,
                        Some(command) => self.handle_command(command).await,
                    }
                }
                Some(op_id) = self.finished_rx.recv() => {
                    self.active_operations.remove(&op_id);
                }
            }
        }
        self.shutdown_all().await;
    }

    /// Processa um comando recebido.
    pub async fn handle_command(&mut self, command: AppCommand) {
        match command {
            AppCommand::RunDiscovery => self.spawn_discovery(),
            AppCommand::BuildMountPlan {
                candidate_idx,
                selections,
            } => self.spawn_build_mount_plan(candidate_idx, selections),
            AppCommand::ExecuteMount { plan } => self.spawn_mount(plan),
            AppCommand::ExecuteChrootCommand { command } => self.send_chroot_command(command).await,
            AppCommand::RunDiagnostic {
                candidate_idx,
                config,
            } => self.spawn_diagnostic(candidate_idx, config),
            AppCommand::CancelOperation { op_id } => self.cancel_operation(op_id),
            AppCommand::ExportReport { output_path } => self.spawn_export_report(output_path),
            AppCommand::ExportSessionLog => self.spawn_export_session_log(),
            AppCommand::LeaveChroot => self.leave_chroot().await,
            AppCommand::ShowTransactionReview { .. }
            | AppCommand::ConfirmTransaction
            | AppCommand::CancelTransaction
            | AppCommand::SelectInstall { .. }
            | AppCommand::StartMountSetup { .. }
            | AppCommand::CancelMountSetup
            | AppCommand::BackToDiscovery
            | AppCommand::BackToWelcome
            | AppCommand::TerminalResize
            | AppCommand::Tick
            | AppCommand::OpenConfirmOverlay { .. } => {}
            AppCommand::Quit => self.shutdown_all().await,
            AppCommand::ReenterChroot {
                presented_plan_fingerprint,
            } => self.reenter_chroot(presented_plan_fingerprint).await,
            AppCommand::RunRepair {
                candidate_idx,
                config,
            } => self.spawn_repair_diagnostic(candidate_idx, config),
            AppCommand::StartAutoRepair {
                candidate_idx,
                choices,
            } => self.spawn_auto_repair(candidate_idx, choices).await,
            AppCommand::BuildRepairPlan {
                candidate_idx,
                kind,
            } => self.prepare_repair(candidate_idx, kind).await,
            AppCommand::ConfirmRepairTransaction { fingerprint } => {
                self.confirm_repair(fingerprint)
            }
            AppCommand::CancelRepairTransaction { fingerprint } => self.cancel_repair(fingerprint),
            AppCommand::BackToDiagnostic => {}
        }
    }

    fn can_run(&self, kind: OpKind) -> bool {
        let mount_running = self
            .active_operations
            .values()
            .any(|operation| operation.kind == OpKind::Mount);
        let chroot_running = self
            .active_operations
            .values()
            .any(|operation| operation.kind == OpKind::ChrootCommand);
        let repair_running = self
            .active_operations
            .values()
            .any(|operation| operation.kind == OpKind::Repair);
        let diagnostic_running = self
            .active_operations
            .values()
            .any(|operation| operation.kind == OpKind::Diagnostic);
        let chroot_busy = self.chroot_command_busy.load(Ordering::Acquire);
        match kind {
            OpKind::Discovery => true,
            OpKind::Diagnostic => {
                !mount_running && !chroot_running && !repair_running && !chroot_busy
            }
            OpKind::Mount => {
                !mount_running
                    && !chroot_running
                    && !repair_running
                    && !diagnostic_running
                    && !chroot_busy
                    && self
                        .chroot_command_tx
                        .lock()
                        .map(|sender| sender.is_none())
                        .unwrap_or(false)
            }
            OpKind::ChrootCommand => {
                !mount_running
                    && !repair_running
                    && !diagnostic_running
                    && !chroot_busy
                    && self.chroot_prepared.load(Ordering::Acquire)
            }
            OpKind::Repair => {
                !mount_running
                    && !chroot_running
                    && !repair_running
                    && !diagnostic_running
                    && !chroot_busy
                    && self.chroot_prepared.load(Ordering::Acquire)
            }
        }
    }

    fn spawn_tracked<F>(&mut self, op_id: OpId, kind: OpKind, operation: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        let finished_tx = self.finished_tx.clone();
        let task = tokio::spawn(async move {
            operation.await;
            let _ = finished_tx.send(op_id);
        });
        self.active_operations
            .insert(op_id, OperationHandle { kind, task });
    }

    fn spawn_discovery(&mut self) {
        let event_tx = self.event_tx.clone();
        let report_slot = Arc::clone(&self.discovery_report);
        let op_id = OpId::new();

        self.spawn_tracked(op_id, OpKind::Discovery, async move {
            let result = tokio::task::spawn_blocking(|| discovery::run_discovery(None)).await;
            let result = match result {
                Ok(result) => result,
                Err(error) => Err(Error::internal(error.to_string())),
            };
            if let Ok(report) = &result {
                // Lock, update, and release before any await
                if let Ok(mut slot) = report_slot.lock() {
                    *slot = Some(report.clone());
                } else {
                    let _ = event_tx
                        .send(AppEvent::DiscoveryCompleted(Err(Error::internal(
                            "Falha ao atualizar o resultado da descoberta",
                        ))))
                        .await;
                    return;
                }
            }
            let _ = event_tx.send(AppEvent::DiscoveryCompleted(result)).await;
        });
    }

    fn target_discovery_report(&self) -> std::result::Result<DiscoveryReport, Error> {
        let mut report = self
            .discovery_report
            .lock()
            .map_err(|_| Error::internal("Falha ao acessar o resultado da descoberta"))?
            .clone()
            .ok_or_else(|| {
                Error::invalid_state("Execute a descoberta antes de solicitar um reparo", None)
            })?;
        let mount_plan = self
            .active_mount_plan
            .lock()
            .map_err(|_| Error::internal("Falha ao acessar o plano de montagem"))?
            .clone()
            .ok_or_else(|| {
                Error::invalid_state("O plano de montagem executado não está disponível", None)
            })?;
        let root_device = mount_plan
            .entries
            .iter()
            .find(|entry| entry.mount_type == MountType::Root && entry.should_mount())
            .map(|entry| &entry.device_path)
            .ok_or_else(|| {
                Error::validation("O plano executado não contém a raiz montada", None)
            })?;
        let candidate_idx = report
            .linux_candidates
            .iter()
            .position(|candidate| candidate.root_device.path.as_path() == root_device.as_path())
            .ok_or_else(|| {
                Error::validation(
                    "A raiz montada não corresponde a uma instalação descoberta",
                    Some(root_device.display().to_string()),
                )
            })?;

        let candidate = &mut report.linux_candidates[candidate_idx];
        for partition in &mut candidate.boot_partitions {
            partition.mountpoint = None;
            partition.device.mountpoint = None;
            partition.device.mountpoints.clear();
            partition.is_boot_efi_mount = false;
            partition.is_boot_mount = false;
        }
        for partition in &mut candidate.additional_partitions {
            partition.mountpoint = None;
            partition.mountpoints.clear();
        }

        for entry in mount_plan
            .entries
            .iter()
            .filter(|entry| entry.should_mount())
        {
            match entry.mount_type {
                MountType::Esp => {
                    // Tenta encontrar a ESP nas boot_partitions do candidato
                    // por identidade (UUID/PARTUUID com fallback ao caminho),
                    // mesmo critério de `device_identity_matches` da raiz:
                    // caminhos podem ser aliases válidos do mesmo dispositivo.
                    let partition_opt = candidate
                        .boot_partitions
                        .iter_mut()
                        .find(|partition| device_identity_matches(entry, &partition.device));

                    let partition = if let Some(p) = partition_opt {
                        p
                    } else {
                        // Se não encontrou nas boot_partitions, tenta adotar da descoberta (esp_candidates)
                        // Isso permite que candidatos apenas via metadados (sem boot_partitions) adotem
                        // a ESP montada explicitamente no plano, desde que a descoberta a conheça.
                        let esp_from_discovery = report
                            .esp_candidates
                            .iter()
                            .find(|esp| device_identity_matches(entry, &esp.device))
                            .cloned();

                        match esp_from_discovery {
                            Some(esp) => {
                                candidate.boot_partitions.push(esp);
                                candidate.boot_partitions.last_mut().unwrap()
                            }
                            None => {
                                return Err(Error::validation(
                                    "A ESP montada não está associada à instalação selecionada",
                                    Some(entry.device_path.display().to_string()),
                                ));
                            }
                        }
                    };

                    partition.mountpoint = Some(entry.mount_point.clone());
                    partition.device.mountpoint = Some(entry.mount_point.clone());
                    partition.device.mountpoints = vec![entry.mount_point.clone()];
                    partition.is_boot_efi_mount = entry.mount_point == Path::new("/efi")
                        || entry.mount_point == Path::new("/boot/efi");
                    partition.is_boot_mount = entry.mount_point == Path::new("/boot");
                }
                MountType::Boot => {
                    let partition = candidate
                        .additional_partitions
                        .iter_mut()
                        .find(|partition| partition.path == entry.device_path)
                        .ok_or_else(|| {
                            Error::validation(
                                "A partição /boot montada não está associada à instalação selecionada",
                                Some(entry.device_path.display().to_string()),
                            )
                        })?;
                    partition.mountpoint = Some(entry.mount_point.clone());
                    partition.mountpoints = vec![entry.mount_point.clone()];
                }
                _ => {}
            }
        }

        Ok(report)
    }

    /// Valida que a instalação selecionada na UI corresponde à raiz do plano
    /// efetivamente montado. Impede reparar o alvo antigo quando o usuário
    /// revisou/selecionou outra instalação (plano de refinamento, Fase 2).
    fn validate_candidate_matches_executed(
        &self,
        report: &DiscoveryReport,
        candidate_idx: usize,
    ) -> std::result::Result<(), Error> {
        let executed_root = self
            .active_mount_plan
            .lock()
            .map_err(|_| Error::internal("Falha ao acessar o plano de montagem"))?
            .as_ref()
            .and_then(|plan| {
                plan.entries
                    .iter()
                    .find(|entry| entry.mount_type == MountType::Root && entry.should_mount())
                    .cloned()
            })
            .ok_or_else(|| {
                Error::validation("O plano executado não contém a raiz montada", None)
            })?;
        let selected = report
            .linux_candidates
            .get(candidate_idx)
            .ok_or_else(|| Error::validation("Instalação selecionada não existe", None))?;
        if !device_identity_matches(&executed_root, &selected.root_device) {
            return Err(Error::validation(
                "A instalação selecionada difere do alvo montado. Monte o plano da instalação desejada antes de reparar.",
                Some(executed_root.device_path.display().to_string()),
            ));
        }
        Ok(())
    }

    fn spawn_build_mount_plan(
        &mut self,
        candidate_idx: usize,
        selections: crate::storage::MountPlanSelections,
    ) {
        let report = match self.discovery_report.lock() {
            Ok(report) => report.clone(),
            Err(_) => {
                let _ = self
                    .event_tx
                    .try_send(AppEvent::MountPlanCompleted(Err(Error::internal(
                        "Falha ao acessar o resultado da descoberta",
                    ))));
                return;
            }
        };
        let Some(report) = report else {
            let _ =
                self.event_tx
                    .try_send(AppEvent::MountPlanCompleted(Err(Error::invalid_state(
                        "Execute a descoberta antes de criar o plano",
                        None,
                    ))));
            return;
        };
        let Some(candidate) = report.linux_candidates.get(candidate_idx).cloned() else {
            let _ = self
                .event_tx
                .try_send(AppEvent::MountPlanCompleted(Err(Error::validation(
                    "Instalação selecionada não existe",
                    None,
                ))));
            return;
        };

        let event_tx = self.event_tx.clone();
        let root_mount = self.root_mount.clone();
        let op_id = OpId::new();
        self.spawn_tracked(op_id, OpKind::Discovery, async move {
            let result = tokio::task::spawn_blocking(move || {
                storage::build_mount_plan_with_selections(
                    &candidate,
                    &report.devices,
                    candidate.fstab_content.as_deref(),
                    &root_mount,
                    &selections,
                )
            })
            .await
            .map_err(|error| Error::internal(error.to_string()));
            let _ = event_tx.send(AppEvent::MountPlanCompleted(result)).await;
        });
    }

    fn spawn_diagnostic(&mut self, candidate_idx: usize, config: DiagnosticConfig) {
        if !self.can_run(OpKind::Diagnostic) {
            let _ = self.event_tx.try_send(AppEvent::DiagnosticCompleted(Err(
                Error::operation_blocked(
                    "diagnóstico bloqueado por uma operação mutável em andamento",
                ),
            )));
            return;
        }
        let report =
            match self.discovery_report.lock() {
                Ok(report) => report.clone(),
                Err(_) => {
                    let _ = self.event_tx.try_send(AppEvent::DiagnosticCompleted(Err(
                        Error::internal("Falha ao acessar o resultado da descoberta"),
                    )));
                    return;
                }
            };
        let Some(report) = report else {
            let _ =
                self.event_tx
                    .try_send(AppEvent::DiagnosticCompleted(Err(Error::invalid_state(
                        "Execute a descoberta antes do diagnóstico",
                        None,
                    ))));
            return;
        };
        if report.linux_candidates.get(candidate_idx).is_none() {
            let _ = self
                .event_tx
                .try_send(AppEvent::DiagnosticCompleted(Err(Error::validation(
                    "Instalação selecionada não existe",
                    None,
                ))));
            return;
        }

        // Obtém a sessão de montagem atual se houver
        let mount_session = self.get_mount_session().cloned();

        let event_tx = self.event_tx.clone();
        let op_id = OpId::new();
        self.spawn_tracked(op_id, OpKind::Diagnostic, async move {
            run_diagnostic_op(event_tx, report, candidate_idx, mount_session, config).await;
        });
    }

    fn spawn_repair_diagnostic(&mut self, candidate_idx: usize, mut config: DiagnosticConfig) {
        // Recusas sincronas não iniciam operação: o motivo é apresentado na
        // tela de diagnóstico (RepairBlocked), preservando o diagnóstico em
        // curso e oferecendo o caminho de volta à montagem/reentrada (Fase 4).
        if !self.can_run(OpKind::Repair) {
            let reason = if !self.chroot_prepared.load(Ordering::Acquire) {
                "O reparo exige um chroot preparado sobre o alvo montado. Pressione Esc para \
                 voltar à revisão do plano de montagem; lá, use 'c' para entrar no chroot \
                 (ou 'y' para montar o plano)."
                    .to_string()
            } else {
                "O reparo está bloqueado por outra operação em andamento; aguarde e tente \
                 novamente."
                    .to_string()
            };
            let _ = self.event_tx.try_send(AppEvent::RepairBlocked { reason });
            return;
        }
        let report = match self.target_discovery_report() {
            Ok(report) => report,
            Err(error) => {
                let _ = self.event_tx.try_send(AppEvent::RepairBlocked {
                    reason: error.to_string(),
                });
                return;
            }
        };
        if report.linux_candidates.get(candidate_idx).is_none() {
            let _ = self.event_tx.try_send(AppEvent::RepairBlocked {
                reason: "Instalação selecionada não existe".to_string(),
            });
            return;
        }
        if let Err(error) = self.validate_candidate_matches_executed(&report, candidate_idx) {
            let _ = self.event_tx.try_send(AppEvent::RepairBlocked {
                reason: error.to_string(),
            });
            return;
        }
        // Sonda de montagem real (Fase 6): o diagnóstico de reparo executa
        // com chroot sobre o alvo; sem a raiz montada, os achados seriam
        // coletados de um diretório vazio.
        if !(self.mount_probe)(&self.root_mount) {
            let _ = self.event_tx.try_send(AppEvent::RepairBlocked {
                reason: "A raiz do alvo não está mais montada. Monte o plano novamente antes de reparar."
                    .to_string(),
            });
            return;
        }
        let root = self.root_mount.clone();
        config.use_chroot = true;
        config.chroot_root = Some(root.clone());
        let event_tx = self.event_tx.clone();
        let op_id = OpId::new();
        self.spawn_tracked(op_id, OpKind::Repair, async move {
            let result = tokio::task::spawn_blocking(move || {
                crate::diagnostic::run_diagnostic(&report, candidate_idx, None, config)
            })
            .await
            .map_err(|error| Error::internal(error.to_string()))
            .and_then(|result| result);
            let (result, findings) = match result {
                Ok(run) => {
                    let findings = run.report.findings.clone();
                    (Ok(run), findings)
                }
                Err(error) => (Err(error), Vec::new()),
            };
            let _ = event_tx
                .send(AppEvent::DiagnosticWithFindings {
                    result,
                    candidate_idx,
                    findings,
                })
                .await;
        });
    }

    /// Inicia o fluxo automático de reparo: monta o alvo, prepara chroot,
    /// executa diagnóstico e reparos compatíveis, valida e limpa.
    async fn spawn_auto_repair(
        &mut self,
        candidate_idx: usize,
        choices: crate::repair::RepairChoices,
    ) {
        // Validações iniciais
        let discovery_report = match self.target_discovery_report() {
            Ok(report) => report,
            Err(error) => {
                let _ = self.event_tx.try_send(AppEvent::RepairBlocked {
                    reason: error.to_string(),
                });
                return;
            }
        };
        if discovery_report
            .linux_candidates
            .get(candidate_idx)
            .is_none()
        {
            let _ = self.event_tx.try_send(AppEvent::RepairBlocked {
                reason: "Instalação selecionada não existe".to_string(),
            });
            return;
        }
        if let Err(error) =
            self.validate_candidate_matches_executed(&discovery_report, candidate_idx)
        {
            let _ = self.event_tx.try_send(AppEvent::RepairBlocked {
                reason: error.to_string(),
            });
            return;
        }

        // Constrói o RepairTarget a partir das escolhas confirmadas
        let candidate = &discovery_report.linux_candidates[candidate_idx];

        // Converte BootloaderType para RepairKind para obter adapter/label
        let repair_kind = match choices.bootloader {
            crate::diagnostic::types::BootloaderType::Grub => RepairKind::Grub,
            crate::diagnostic::types::BootloaderType::Limine => RepairKind::Limine,
            crate::diagnostic::types::BootloaderType::SystemdBoot => RepairKind::Initramfs, // systemd-boot usa initramfs repair
            _ => RepairKind::Grub, // fallback
        };

        // Verifica se a raiz está montada (primeiro: validação de pré-requisito básico)
        if !(self.mount_probe)(&self.root_mount) {
            let _ = self.event_tx.try_send(AppEvent::RepairBlocked {
                reason: "A raiz do alvo não está mais montada. Monte o plano novamente antes de reparar."
                    .to_string(),
            });
            return;
        }

        // Verifica se o bootloader selecionado é suportado
        let adapter = repair_kind.adapter();
        let firmware_mode = match discovery_report.uefi_state {
            crate::discovery::types::UefiState::Uefi => {
                crate::diagnostic::types::FirmwareMode::Uefi
            }
            crate::discovery::types::UefiState::BiosLegacy => {
                crate::diagnostic::types::FirmwareMode::BiosLegacy
            }
            crate::discovery::types::UefiState::Unknown => {
                crate::diagnostic::types::FirmwareMode::Unknown
            }
        };
        if !adapter.detect_support(
            &crate::diagnostic::types::BootEnvironment {
                firmware_mode,
                primary_bootloader: Some(choices.bootloader),
                additional_bootloaders: vec![],
                primary_esp: None,
                other_esps: vec![],
                boot_layout: discovery_report.linux_candidates[candidate_idx]
                    .boot_partitions
                    .first()
                    .map(|_| crate::diagnostic::types::BootLayout::SeparateBootEfi)
                    .unwrap_or(crate::diagnostic::types::BootLayout::Unknown),
                kernels: vec![],
                initramfs: vec![],
                efi_boot_entries: vec![],
                efi_boot_order: None,
                secure_boot: crate::diagnostic::types::SecureBootState::Unknown,
                distribution: candidate.distribution.clone(),
                distribution_version: candidate.version.clone(),
            },
            &Some(self.root_mount.clone()),
        ) {
            let _ = self.event_tx.try_send(AppEvent::RepairBlocked {
                reason: format!(
                    "{} não é compatível com o firmware/layout detectado",
                    repair_kind.label()
                ),
            });
            return;
        }

        // Constrói o plano de montagem a partir das escolhas para montagem/validação
        let mount_plan = match self
            .build_mount_plan_from_choices(&discovery_report, candidate_idx, &choices)
            .await
        {
            Ok(plan) => plan,
            Err(error) => {
                let _ = self.event_tx.try_send(AppEvent::RepairBlocked {
                    reason: error.to_string(),
                });
                return;
            }
        };

        // Inicia a operação de reparo automático completa
        let event_tx = self.event_tx.clone();
        let root_mount = self.root_mount.clone();
        let discovery_report = discovery_report.clone();
        let choices = choices.clone();
        let op_id = OpId::new();

        self.spawn_tracked(op_id, OpKind::Repair, async move {
            let result = Self::execute_auto_repair_flow(
                event_tx.clone(),
                root_mount,
                discovery_report,
                candidate_idx,
                choices,
                repair_kind,
                mount_plan,
            )
            .await;

            match result {
                Ok(repair_result) => {
                    let _ = event_tx
                        .send(AppEvent::RepairCompleted(Ok(repair_result)))
                        .await;
                }
                Err(error) => {
                    let _ = event_tx.send(AppEvent::RepairCompleted(Err(error))).await;
                }
            }
        });
    }

    /// Executa o fluxo completo de reparo automático.
    async fn execute_auto_repair_flow(
        event_tx: EventSender,
        root_mount: PathBuf,
        discovery_report: DiscoveryReport,
        candidate_idx: usize,
        _choices: crate::repair::RepairChoices,
        repair_kind: RepairKind,
        mount_plan: MountPlan,
    ) -> Result<RepairResult, Error> {
        use crate::diagnostic::runner::full_diagnostic_config;
        use crate::operations::backup::Transaction;
        use crate::operations::execute_mount;
        use crate::repair::RepairResult;
        use crate::runtime::command_channel;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        // 1. Monta o alvo usando o plano de montagem
        let mount_result = execute_mount(event_tx.clone(), mount_plan, root_mount.clone()).await;
        if let Err(e) = mount_result {
            return Err(Error::internal(format!("Falha na montagem: {e}")));
        }

        // 2. Prepara chroot interno (task simulada para o fluxo automático)
        let (chroot_tx, chroot_rx) = command_channel(crate::runtime::COMMAND_CHANNEL_BUFFER);
        let chroot_prepared = Arc::new(AtomicBool::new(false));
        let chroot_command_busy = Arc::new(AtomicBool::new(false));

        // Inicia task de chroot
        let chroot_event_tx = event_tx.clone();
        let chroot_root = root_mount.clone();
        let chroot_handle = tokio::spawn(crate::operations::chroot::run_chroot_task_with_state(
            chroot_event_tx,
            chroot_rx,
            chroot_root.clone(),
            Some(chroot_prepared.clone()),
            Some(chroot_command_busy.clone()),
            u64::MAX, // geração sentinela para task avulsa
        ));

        // Aguarda preparação do chroot
        let mut prepared = false;
        for _ in 0..50 {
            // timeout ~5s
            tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;
            if chroot_prepared.load(Ordering::Acquire) {
                prepared = true;
                break;
            }
        }
        if !prepared {
            chroot_handle.abort();
            let _ = chroot_handle.await;
            return Err(Error::internal("Timeout na preparação do chroot"));
        }

        // 3. Executa diagnóstico no alvo montado com chroot
        let diagnostic_config = full_diagnostic_config(Some(root_mount.clone()));
        let discovery_for_diag = discovery_report.clone();
        let diagnostic_run = tokio::task::spawn_blocking(move || {
            crate::diagnostic::run_diagnostic(
                &discovery_for_diag,
                candidate_idx,
                None,
                diagnostic_config,
            )
        })
        .await
        .map_err(|e| Error::internal(e.to_string()))?
        .map_err(|e| Error::internal(e.to_string()))?;

        // 4. Seleciona reparadores baseados nos achados e escolha do usuário
        let findings = &diagnostic_run.report.findings;
        let candidate = &discovery_report.linux_candidates[candidate_idx];
        let env = &diagnostic_run.report.environment;

        // Constrói plano de reparo usando o adapter
        let adapter = repair_kind.adapter();
        let repair_plan =
            adapter.build_repair_plan(env, candidate, findings, &Some(root_mount.clone()))?;

        // Valida pré-condições
        adapter.validate_preconditions(&repair_plan, &root_mount)?;

        // 5. Cria transação, preflight, backup
        let session_id = format!("auto-repair-{}", uuid::Uuid::new_v4());
        let mut transaction = Transaction::new(repair_plan.clone(), Some(session_id));
        transaction.run_preflight()?;
        transaction.create_backup()?;

        // Solicita confirmação (no fluxo automático, a confirmação já foi dada no wizard)
        // Registra a confirmação implicitamente baseada nas escolhas do usuário
        let fingerprint = uuid::Uuid::new_v4().as_u64_pair().0;
        transaction.record_confirmation(fingerprint, true)?;

        // 6. Executa o reparo
        let repair_result = adapter.apply(&mut transaction)?;

        // 7. Validação pós-reparo
        let mut validation = adapter.validate_result(&repair_plan, &root_mount)?;

        if validation.passed {
            if let Err(error) = transaction.commit() {
                let rollback_context = match transaction.request_rollback(&error.to_string()) {
                    Ok(rollback) => vec![format!(
                        "Rollback transacional: sucesso={}, caminhos restaurados={}, caminhos com falha={}",
                        rollback.success,
                        rollback.restored_paths.len(),
                        rollback.failed_paths.len()
                    )],
                    Err(rollback_error) => {
                        vec![format!("Falha ao solicitar rollback: {rollback_error}")]
                    }
                };
                return Err(error.with_additional_context(&rollback_context));
            }
            validation.rollback_recommended = false;
            validation.rollback_reason = None;
        } else {
            let reason = validation
                .rollback_reason
                .clone()
                .unwrap_or_else(|| "Validação pós-reparo falhou".to_string());
            let rollback = transaction.request_rollback(&reason)?;
            validation.rollback_recommended = true;
            validation.rollback_reason = Some(format!(
                "{reason}; rollback {}",
                if rollback.success {
                    "concluído"
                } else {
                    "incompleto"
                }
            ));
        }

        // 8. Encerra chroot
        let _ = chroot_tx.send(AppCommand::Quit).await;
        let _ = chroot_handle.await;

        Ok(RepairResult {
            success: validation.passed,
            message: format!(
                "{}; validação {}",
                repair_result.message,
                if validation.passed {
                    "aprovada"
                } else {
                    "falhou"
                }
            ),
            modified_paths: repair_result.modified_paths,
            created_paths: repair_result.created_paths,
            command_results: repair_result.command_results,
        })
    }

    /// Constrói um plano de montagem a partir das escolhas do usuário.
    async fn build_mount_plan_from_choices(
        &self,
        discovery_report: &DiscoveryReport,
        candidate_idx: usize,
        choices: &crate::repair::RepairChoices,
    ) -> Result<MountPlan, Error> {
        use crate::storage::{
            EspMountSelection, MountPlanSelections, build_mount_plan_with_selections,
        };

        let candidate = &discovery_report.linux_candidates[candidate_idx];
        let devices = &discovery_report.devices;

        // Encontra o dispositivo ESP correspondente à escolha
        let esp_device = devices
            .iter()
            .find(|d| d.path == choices.esp_device)
            .ok_or_else(|| {
                Error::validation(
                    "Dispositivo ESP não encontrado",
                    Some(choices.esp_device.display().to_string()),
                )
            })?;

        // Constrói seleções para o plano de montagem
        // O dispositivo raiz vem do candidate; só precisamos configurar ESP e mountpoint
        let mut selections = MountPlanSelections::default();
        selections.esp = Some(EspMountSelection {
            device_path: esp_device.path.clone(),
            mount_point: choices.esp_mountpoint.clone(),
        });

        // Constrói o plano
        let candidate = candidate.clone();
        let devices = devices.clone();
        let fstab_content = candidate.fstab_content.clone();
        let root_mount = self.root_mount.clone();

        let plan = tokio::task::spawn_blocking(move || {
            build_mount_plan_with_selections(
                &candidate,
                &devices,
                fstab_content.as_deref(),
                &root_mount,
                &selections,
            )
        })
        .await
        .map_err(|e| Error::internal(e.to_string()))?;

        Ok(plan)
    }

    async fn prepare_repair(&mut self, candidate_idx: usize, kind: RepairKind) {
        if self.pending_repair.is_some() {
            self.send_repair_plan_error(Error::operation_blocked(
                "Já existe um plano de reparo aguardando confirmação",
            ))
            .await;
            return;
        }
        if !self.can_run(OpKind::Repair) {
            self.send_repair_plan_error(Error::operation_blocked(
                "Reparo exige um chroot preparado e nenhuma operação concorrente",
            ))
            .await;
            return;
        }
        let report = match self.target_discovery_report() {
            Ok(report) => report,
            Err(error) => {
                self.send_repair_plan_error(error).await;
                return;
            }
        };
        if report.linux_candidates.get(candidate_idx).is_none() {
            self.send_repair_plan_error(Error::validation(
                "Instalação selecionada não existe",
                None,
            ))
            .await;
            return;
        }
        if let Err(error) = self.validate_candidate_matches_executed(&report, candidate_idx) {
            self.send_repair_plan_error(error).await;
            return;
        }
        let root = match fs::canonicalize(&self.root_mount) {
            Ok(root) if root != PathBuf::from("/") && root.is_dir() => root,
            _ => {
                self.send_repair_plan_error(Error::invalid_state(
                    "A raiz do alvo não está montada e preparada como chroot",
                    Some(self.root_mount.display().to_string()),
                ))
                .await;
                return;
            }
        };
        // Sonda de montagem real (Fase 6): canonicalize + is_dir não provam
        // que o caminho é um ponto de montagem; um diretório vazio do host
        // passaria. O reparo exige o alvo efetivamente montado.
        if !(self.mount_probe)(&root) {
            self.send_repair_plan_error(Error::invalid_state(
                "A raiz do alvo não está mais montada. Monte o plano novamente antes de reparar.",
                Some(root.display().to_string()),
            ))
            .await;
            return;
        }
        if !self.chroot_prepared.load(Ordering::Acquire) {
            self.send_repair_plan_error(Error::invalid_state(
                "A preparação do chroot ainda não foi concluída",
                Some(root.display().to_string()),
            ))
            .await;
            return;
        }

        let event_tx = self.event_tx.clone();
        let result = tokio::task::spawn_blocking(move || {
            let diagnostic_config = full_diagnostic_config(Some(root.clone()));
            let run =
                crate::diagnostic::run_diagnostic(&report, candidate_idx, None, diagnostic_config)?;
            let candidate = report
                .linux_candidates
                .get(candidate_idx)
                .ok_or_else(|| Error::validation("Instalação selecionada não existe", None))?;
            let environment = &run.report.environment;
            let adapter = kind.adapter();
            if !adapter.detect_support(environment, &Some(root.clone())) {
                return Err(Error::operation_blocked(format!(
                    "{} não é compatível com o firmware/layout detectado",
                    kind.label()
                )));
            }
            let plan = adapter.build_repair_plan(
                environment,
                candidate,
                &run.report.findings,
                &Some(root.clone()),
            )?;
            adapter.validate_preconditions(&plan, &root)?;

            let session_id = format!("repair-{}", uuid::Uuid::new_v4());
            let mut transaction = Transaction::new(plan.clone(), Some(session_id));
            transaction.run_preflight()?;
            transaction.create_backup()?;
            let dialog = transaction.request_confirmation(
                "Confirme esta operação de reparo após revisar o plano e o backup",
            )?;
            Ok((
                PendingRepair {
                    kind,
                    plan,
                    chroot_root: root,
                    transaction,
                    fingerprint: dialog.fingerprint,
                },
                dialog.fingerprint,
            ))
        })
        .await
        .map_err(|error| Error::internal(error.to_string()))
        .and_then(|result| result);

        match result {
            Ok((pending, fingerprint)) => {
                let plan = pending.plan.clone();
                self.pending_repair = Some(pending);
                let _ = event_tx
                    .send(AppEvent::RepairPlanPrepared(Ok((plan, fingerprint))))
                    .await;
            }
            Err(error) => {
                let _ = event_tx
                    .send(AppEvent::RepairPlanPrepared(Err(error)))
                    .await;
            }
        }
    }

    async fn send_repair_plan_error(&self, error: Error) {
        let _ = self
            .event_tx
            .send(AppEvent::RepairPlanPrepared(Err(error)))
            .await;
    }

    fn confirm_repair(&mut self, fingerprint: u64) {
        let Some(pending) = self.pending_repair.as_ref() else {
            self.send_repair_completion_error(Error::invalid_state(
                "Não existe reparo aguardando confirmação",
                None,
            ));
            return;
        };
        if pending.fingerprint != fingerprint {
            self.send_repair_completion_error(Error::invalid_state(
                "A confirmação não corresponde ao plano atualmente revisado",
                None,
            ));
            return;
        }
        if !self.chroot_prepared.load(Ordering::Acquire)
            || self.chroot_command_busy.load(Ordering::Acquire)
        {
            self.send_repair_completion_error(Error::operation_blocked(
                "O chroot deixou de estar pronto antes da confirmação",
            ));
            return;
        }
        let mut pending = self.pending_repair.take().expect("pending foi verificado");
        if let Err(error) = pending.transaction.record_confirmation(fingerprint, true) {
            self.send_repair_completion_error(error);
            return;
        }
        let event_tx = self.event_tx.clone();
        let op_id = OpId::new();
        self.spawn_tracked(op_id, OpKind::Repair, async move {
            let result = tokio::task::spawn_blocking(move || execute_repair(pending))
                .await
                .map_err(|error| Error::internal(error.to_string()))
                .and_then(|result| result);
            match result {
                Ok((repair_result, validation)) => {
                    let _ = event_tx
                        .send(AppEvent::RepairCompleted(Ok(repair_result)))
                        .await;
                    let _ = event_tx
                        .send(AppEvent::RepairValidationCompleted(Ok(validation)))
                        .await;
                }
                Err(error) => {
                    let _ = event_tx.send(AppEvent::RepairCompleted(Err(error))).await;
                }
            }
        });
    }

    fn cancel_repair(&mut self, fingerprint: u64) {
        let Some(pending) = self.pending_repair.as_ref() else {
            self.send_repair_completion_error(Error::invalid_state(
                "Não existe plano de reparo pendente para cancelar",
                None,
            ));
            return;
        };
        if pending.fingerprint != fingerprint {
            self.send_repair_completion_error(Error::invalid_state(
                "O cancelamento não corresponde ao plano atualmente revisado",
                None,
            ));
            return;
        }
        let mut pending = self.pending_repair.take().expect("pending foi verificado");
        let result = pending
            .transaction
            .record_confirmation(fingerprint, false)
            .and_then(|()| {
                pending
                    .transaction
                    .request_rollback("Plano cancelado antes da execução")
                    .map(|_| ())
            });
        if let Err(error) = result {
            self.send_repair_completion_error(error);
            return;
        }
        let _ = self.event_tx.try_send(AppEvent::RepairTransactionCancelled);
    }

    fn send_repair_completion_error(&self, error: Error) {
        let _ = self
            .event_tx
            .try_send(AppEvent::RepairCompleted(Err(error)));
    }

    /// Obtém a sessão de montagem ativa se houver (simplificado - retorna None por enquanto)
    fn get_mount_session(&self) -> Option<&crate::storage::MountSession> {
        // Em uma implementação completa, isso viria do estado compartilhado
        // Por enquanto retorna None - diagnóstico funciona sem chroot
        None
    }

    fn spawn_mount(&mut self, plan: MountPlan) {
        if !self.can_run(OpKind::Mount) {
            let _ =
                self.event_tx
                    .try_send(AppEvent::MountCompleted(Err(Error::operation_blocked(
                        "outra operação mutável está em andamento",
                    ))));
            return;
        }
        if plan.has_blocking_errors() {
            let _ = self
                .event_tx
                .try_send(AppEvent::MountCompleted(Err(Error::validation(
                    "O plano contém erros bloqueantes",
                    None,
                ))));
            return;
        }

        let event_tx = self.event_tx.clone();
        let root_mount = self.root_mount.clone();
        let chroot_task = Arc::clone(&self.chroot_task);
        let chroot_event_tx = self.event_tx.clone();
        let chroot_prepared = Arc::clone(&self.chroot_prepared);
        let chroot_command_busy = Arc::clone(&self.chroot_command_busy);
        let chroot_command_tx = Arc::clone(&self.chroot_command_tx);
        let active_mount_plan = Arc::clone(&self.active_mount_plan);
        let chroot_runner = Arc::clone(&self.chroot_runner);
        let mount_plan_snapshot = plan.clone();
        let op_id = OpId::new();
        let (chroot_tx, chroot_rx) = command_channel(crate::runtime::COMMAND_CHANNEL_BUFFER);
        self.chroot_prepared.store(false, Ordering::Release);
        self.chroot_command_busy.store(false, Ordering::Release);
        // Geração do ciclo de chroot que esta montagem criará, se sucedida.
        self.chroot_generation += 1;
        let chroot_generation = self.chroot_generation;
        self.chroot_task_generation = chroot_generation;
        if let Ok(mut active_plan) = self.active_mount_plan.lock() {
            *active_plan = None;
        }
        if let Ok(mut sender) = self.chroot_command_tx.lock() {
            *sender = Some(chroot_tx);
        }

        self.spawn_tracked(op_id, OpKind::Mount, async move {
            // Execute mount and get result
            let mount_result = execute_mount(event_tx, plan, root_mount.clone()).await;

            // Only spawn chroot task if mount succeeded
            if mount_result.is_ok() {
                if let Ok(mut active_plan) = active_mount_plan.lock() {
                    *active_plan = Some(mount_plan_snapshot);
                }
                // Anuncia o novo ciclo para o reducer adotar a geração antes
                // dos eventos da task (ChrootPrepared/ChrootCleanedUp).
                let _ = chroot_event_tx
                    .send(AppEvent::ChrootCycleStarted {
                        generation: chroot_generation,
                    })
                    .await;
                let handle = (chroot_runner)(
                    chroot_event_tx,
                    chroot_rx,
                    root_mount,
                    Some(chroot_prepared),
                    Some(chroot_command_busy),
                    chroot_generation,
                );
                Self::replace_chroot_task(&chroot_task, handle).await;
            } else {
                if let Ok(mut active_plan) = active_mount_plan.lock() {
                    *active_plan = None;
                }
                if let Ok(mut sender) = chroot_command_tx.lock() {
                    *sender = None;
                }
            }
            // If mount failed, the error event was already sent by execute_mount,
            // and we don't spawn the chroot task.
        });
    }

    async fn send_chroot_command(&mut self, command: Vec<String>) {
        if !self.can_run(OpKind::ChrootCommand) {
            let _ = self
                .event_tx
                .send(AppEvent::ChrootCommandCompleted(Err(
                    Error::operation_blocked("uma montagem ainda está em andamento"),
                )))
                .await;
            return;
        }

        let sender = self
            .chroot_command_tx
            .lock()
            .ok()
            .and_then(|sender| sender.clone());
        match sender {
            Some(sender) => {
                self.chroot_command_busy.store(true, Ordering::Release);
                if let Err(error) = sender
                    .send(AppCommand::ExecuteChrootCommand { command })
                    .await
                {
                    self.chroot_command_busy.store(false, Ordering::Release);
                    if let Ok(mut current) = self.chroot_command_tx.lock() {
                        *current = None;
                    }
                    let _ = self
                        .event_tx
                        .send(AppEvent::ChrootCommandCompleted(Err(Error::internal(
                            error.to_string(),
                        ))))
                        .await;
                }
            }
            None => {
                let _ = self
                    .event_tx
                    .send(AppEvent::ChrootCommandCompleted(Err(Error::invalid_state(
                        "O chroot não está preparado",
                        None,
                    ))))
                    .await;
            }
        }
    }

    fn cancel_operation(&mut self, op_id: OpId) {
        let Some(operation) = self.active_operations.remove(&op_id) else {
            return;
        };
        if operation.kind == OpKind::Repair {
            tracing::warn!(op_id = %op_id.0, "Reparo ativo não pode ser cancelado por abort; a transação precisa concluir ou efetuar rollback");
            self.active_operations.insert(op_id, operation);
            return;
        }
        match operation.kind {
            OpKind::Discovery => {
                operation.task.abort();
                let _ = self
                    .event_tx
                    .try_send(AppEvent::DiscoveryCompleted(Err(Error::internal(
                        "Descoberta cancelada",
                    ))));
            }
            OpKind::Mount => {
                operation.task.abort();
                let _ = self
                    .event_tx
                    .try_send(AppEvent::MountCompleted(Err(Error::internal(
                        "Montagem cancelada",
                    ))));
            }
            OpKind::ChrootCommand => {
                operation.task.abort();
                let _ =
                    self.event_tx
                        .try_send(AppEvent::ChrootCommandCompleted(Err(Error::internal(
                            "Comando chroot cancelado",
                        ))));
            }
            OpKind::Diagnostic => {
                operation.task.abort();
                let _ =
                    self.event_tx
                        .try_send(AppEvent::DiagnosticCompleted(Err(Error::internal(
                            "Diagnóstico cancelado",
                        ))));
            }
            OpKind::Repair => unreachable!("reparos são tratados antes do match"),
        }
    }

    fn spawn_export_report(&mut self, output_path: PathBuf) {
        let event_tx = self.event_tx.clone();
        tokio::spawn(async move {
            let result =
                tokio::task::spawn_blocking(move || logging::export_session_report(&output_path))
                    .await
                    .map_err(|error| Error::internal(error.to_string()))
                    .and_then(|result| result);
            let _ = event_tx.send(AppEvent::ReportExported(result)).await;
        });
    }

    fn spawn_export_session_log(&mut self) {
        let event_tx = self.event_tx.clone();
        tokio::spawn(async move {
            let result = tokio::task::spawn_blocking(|| {
                let current_dir = std::env::current_dir().map_err(|error| {
                    Error::internal_with_source("Falha ao obter o diretório de trabalho", error)
                })?;
                let filename = format!(
                    "cachyos-boot-rescue-session-log-{}.tar.gz",
                    chrono::Utc::now().format("%Y%m%d-%H%M%S")
                );
                logging::export_session_report(&current_dir.join(filename))
            })
            .await
            .map_err(|error| Error::internal(error.to_string()))
            .and_then(|result| result);
            let _ = event_tx.send(AppEvent::ReportExported(result)).await;
        });
    }

    /// Substitui a task de chroot registrada, abortando e aguardando a
    /// anterior.
    ///
    /// Invariante de ciclo único: a limpeza de uma task antiga não pode
    /// correr em paralelo com um novo ciclo sobre o mesmo `root_mount` —
    /// ela desmontaria os pseudo-fs do ciclo novo.
    async fn replace_chroot_task(
        slot: &Arc<Mutex<Option<tokio::task::JoinHandle<()>>>>,
        handle: tokio::task::JoinHandle<()>,
    ) {
        // O guard do lock é descartado antes do await: MutexGuard não é Send
        // e não pode atravessar pontos de suspensão.
        let previous = slot.lock().ok().and_then(|mut task| task.take());
        if let Some(previous) = previous {
            previous.abort();
            let _ = previous.await;
        }
        if let Ok(mut task) = slot.lock() {
            *task = Some(handle);
        }
    }

    async fn leave_chroot(&mut self) {
        self.discard_pending_repair();
        let sender = self
            .chroot_command_tx
            .lock()
            .ok()
            .and_then(|sender| sender.clone());
        if let Some(sender) = sender {
            let _ = sender.send(AppCommand::Quit).await;
        }
        let task = self
            .chroot_task
            .lock()
            .ok()
            .and_then(|mut task| task.take());
        if let Some(task) = task
            && let Err(error) = task.await
        {
            let _ = self
                .event_tx
                .send(AppEvent::ChrootCleanedUp {
                    generation: self.chroot_task_generation,
                    result: Err(Error::internal(error.to_string())),
                })
                .await;
        }
        if let Ok(mut sender) = self.chroot_command_tx.lock() {
            *sender = None;
        }
        // Nota: `active_mount_plan` é INTENCIONALMENTE mantido. O plano de
        // montagem executado continua válido após sair do chroot, permitindo
        // reentrar no chroot (via ReenterChroot) sem precisar remontar nem
        // reselecionar o alvo. Apenas `chroot_prepared` é desligado, pois o
        // shell do chroot foi encerrado.
        self.chroot_prepared.store(false, Ordering::Release);
        self.chroot_command_busy.store(false, Ordering::Release);
    }

    /// Reentra no chroot usando o plano de montagem já executado, sem remontar.
    ///
    /// Valida que a identidade do plano apresentado pela UI corresponde ao
    /// plano efetivamente montado (`active_mount_plan`, fonte confiável: só
    /// existe após uma montagem bem-sucedida) e que não existe um ciclo de
    /// chroot vivo. Recusas são sinalizadas por `ChrootReentryRejected` —
    /// nenhuma task nova é criada sobre um ciclo em andamento (Fase 3).
    async fn reenter_chroot(&mut self, presented_plan_fingerprint: u64) {
        let executed_fingerprint = self.active_mount_plan.lock().ok().and_then(|plan| {
            plan.as_ref()
                .filter(|p| !p.entries.is_empty())
                .map(MountPlan::fingerprint)
        });
        let Some(executed_fingerprint) = executed_fingerprint else {
            let _ = self
                .event_tx
                .send(AppEvent::ChrootReentryRejected {
                    reason: "Não há plano de montagem executado para reentrar no chroot"
                        .to_string(),
                })
                .await;
            return;
        };
        if executed_fingerprint != presented_plan_fingerprint {
            let _ = self
                .event_tx
                .send(AppEvent::ChrootReentryRejected {
                    reason: "O plano exibido não corresponde ao alvo montado. Monte e revise o plano desejado antes de entrar no chroot."
                        .to_string(),
                })
                .await;
            return;
        }
        // Sonda de montagem real (Fase 6): a identidade do plano confirma o
        // QUE foi montado; a sonda confirma que AINDA ESTÁ montado. Uma
        // desmontagem externa deixaria o diretório de sessão vazio — reabrir
        // chroot sobre ele criaria pseudo-fs fora do alvo.
        if !(self.mount_probe)(&self.root_mount) {
            let _ = self
                .event_tx
                .send(AppEvent::ChrootReentryRejected {
                    reason: "A raiz do alvo não está mais montada. Monte o plano novamente antes de entrar no chroot."
                        .to_string(),
                })
                .await;
            return;
        }
        // Guarda de ciclo vivo (Fase 3): um ciclo anterior só está vivo
        // enquanto o receiver do canal de comando existir. Quando a task
        // termina por conta própria (ex.: falha de preparação), o receiver é
        // descartado e o canal fica fechado — não é ciclo vivo, e a reentrada
        // deve prosseguir em vez de recusar com "Já existe um chroot ativo".
        let cycle_live = self
            .chroot_command_tx
            .lock()
            .map(|sender| sender.as_ref().is_some_and(|s| !s.is_closed()))
            .unwrap_or(false);
        if cycle_live {
            let _ = self
                .event_tx
                .send(AppEvent::ChrootReentryRejected {
                    reason: "Já existe um chroot ativo; saia dele antes de reentrar".to_string(),
                })
                .await;
            return;
        }

        let (chroot_tx, chroot_rx) = command_channel(crate::runtime::COMMAND_CHANNEL_BUFFER);
        self.chroot_prepared.store(false, Ordering::Release);
        self.chroot_command_busy.store(false, Ordering::Release);
        self.chroot_generation += 1;
        let chroot_generation = self.chroot_generation;
        self.chroot_task_generation = chroot_generation;
        if let Ok(mut sender) = self.chroot_command_tx.lock() {
            *sender = Some(chroot_tx);
        }

        let root_mount = self.root_mount.clone();
        let event_tx = self.event_tx.clone();
        let chroot_task = Arc::clone(&self.chroot_task);
        let chroot_prepared = Arc::clone(&self.chroot_prepared);
        let chroot_command_busy = Arc::clone(&self.chroot_command_busy);

        // Anuncia o novo ciclo para o reducer adotar a geração antes dos
        // eventos da task (ChrootPrepared/ChrootCleanedUp).
        let _ = event_tx
            .send(AppEvent::ChrootCycleStarted {
                generation: chroot_generation,
            })
            .await;
        let handle = (self.chroot_runner)(
            event_tx,
            chroot_rx,
            root_mount,
            Some(chroot_prepared),
            Some(chroot_command_busy),
            chroot_generation,
        );
        Self::replace_chroot_task(&chroot_task, handle).await;
    }

    async fn shutdown_all(&mut self) {
        self.discard_pending_repair();
        let active = self.active_operations.drain().collect::<Vec<_>>();
        for (_, operation) in active {
            if operation.kind == OpKind::Discovery {
                operation.task.abort();
            }
            if let Err(error) = operation.task.await
                && !error.is_cancelled()
            {
                tracing::error!(error = %error, "Falha ao finalizar operação");
            }
        }
        self.leave_chroot().await;
    }

    fn discard_pending_repair(&mut self) {
        let Some(mut pending) = self.pending_repair.take() else {
            return;
        };
        let fingerprint = pending.fingerprint;
        let cancellation = pending
            .transaction
            .record_confirmation(fingerprint, false)
            .and_then(|()| {
                pending
                    .transaction
                    .request_rollback("Chroot encerrado antes da execução do reparo")
                    .map(|_| ())
            });
        if let Err(error) = cancellation {
            tracing::error!(error = %error, "Falha ao liberar a transação de reparo pendente");
        }
    }
}

fn execute_repair(mut pending: PendingRepair) -> Result<(RepairResult, ValidationResult), Error> {
    let adapter = pending.kind.adapter();
    let mut result = adapter.apply(&mut pending.transaction)?;
    let mut validation = match adapter.validate_result(&pending.plan, &pending.chroot_root) {
        Ok(validation) => validation,
        Err(error) => {
            let rollback_context = match pending.transaction.request_rollback(&error.to_string()) {
                Ok(rollback) => vec![format!(
                    "Rollback transacional: sucesso={}, caminhos restaurados={}, caminhos com falha={}",
                    rollback.success,
                    rollback.restored_paths.len(),
                    rollback.failed_paths.len()
                )],
                Err(rollback_error) => {
                    vec![format!("Falha ao solicitar rollback: {rollback_error}")]
                }
            };
            return Err(error.with_additional_context(&rollback_context));
        }
    };

    if validation.passed {
        if let Err(error) = pending.transaction.commit() {
            let rollback_context = match pending.transaction.request_rollback(&error.to_string()) {
                Ok(rollback) => vec![format!(
                    "Rollback após falha ao concluir: sucesso={}, caminhos restaurados={}, caminhos com falha={}",
                    rollback.success,
                    rollback.restored_paths.len(),
                    rollback.failed_paths.len()
                )],
                Err(rollback_error) => {
                    vec![format!("Falha ao solicitar rollback: {rollback_error}")]
                }
            };
            return Err(error.with_additional_context(&rollback_context));
        }
        result.message = format!(
            "{}; validação aprovada e transação concluída",
            result.message
        );
    } else {
        let reason = validation
            .rollback_reason
            .clone()
            .unwrap_or_else(|| "Validação pós-reparo falhou".to_string());
        let rollback = pending.transaction.request_rollback(&reason)?;
        result.success = false;
        result.message = format!(
            "Validação falhou; rollback transacional {} ({} caminhos restaurados, {} falhas)",
            if rollback.success {
                "concluído"
            } else {
                "incompleto"
            },
            rollback.restored_paths.len(),
            rollback.failed_paths.len() + rollback.failures.len()
        );
        validation.rollback_recommended = true;
        validation.rollback_reason = Some(format!(
            "{reason}; rollback {}",
            if rollback.success {
                "concluído"
            } else {
                "incompleto"
            }
        ));
        validation.warnings.extend(rollback.warnings);
        validation.warnings.extend(rollback.failures);
        validation.warnings.extend(
            rollback
                .failed_paths
                .into_iter()
                .map(|(path, error)| format!("{}: {error}", path.display())),
        );
    }
    Ok((result, validation))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        discovery::types::{
            BlockDevice, DeviceType, DiscoveryDiagnostic, EspCandidate, FilesystemInfo,
            FilesystemType, LinuxInstallationCandidate, UefiState,
        },
        runtime::{
            COMMAND_CHANNEL_BUFFER, EVENT_CHANNEL_BUFFER, EventReceiver, command_channel,
            event_channel,
        },
        storage::{MountEntryStatus, MountPlan, MountPlanEntry},
    };
    use chrono::Utc;

    fn block_device(path: &str, filesystem: FilesystemType) -> BlockDevice {
        BlockDevice {
            path: PathBuf::from(path),
            name: path.rsplit('/').next().unwrap_or(path).to_string(),
            device_id: None,
            device_type: DeviceType::Partition,
            size: Some(1024 * 1024),
            sector_size: Some(512),
            logical_sector_size: Some(512),
            model: None,
            serial: None,
            vendor: None,
            rotation_rate: None,
            removable: Some(false),
            read_only: Some(false),
            partition_table: None,
            uuid: None,
            partuuid: None,
            label: None,
            partition_type: None,
            filesystem: Some(filesystem),
            mountpoint: None,
            mountpoints: Vec::new(),
            mount_options: Vec::new(),
            parent: None,
            sysfs_path: None,
            children: Vec::new(),
        }
    }

    #[test]
    fn repair_diagnostic_uses_mountpoints_from_executed_plan() {
        let root_device = block_device("/dev/sda2", FilesystemType::Ext4);
        let mut esp_device = block_device("/dev/sda1", FilesystemType::Vfat);
        esp_device.mountpoint = Some(PathBuf::from("/boot/efi"));
        esp_device.mountpoints = vec![PathBuf::from("/boot/efi")];
        let candidate = LinuxInstallationCandidate {
            root_device: root_device.clone(),
            root_filesystem: FilesystemInfo {
                fstype: FilesystemType::Ext4,
                uuid: None,
                label: None,
                partuuid: None,
                version: None,
                subsystems_uuid: None,
                subsystems_type: None,
            },
            boot_partitions: vec![EspCandidate {
                device: esp_device,
                filesystem: FilesystemInfo {
                    fstype: FilesystemType::Vfat,
                    uuid: None,
                    label: None,
                    partuuid: None,
                    version: None,
                    subsystems_uuid: None,
                    subsystems_type: None,
                },
                mountpoint: Some(PathBuf::from("/boot/efi")),
                is_boot_efi_mount: true,
                is_boot_mount: false,
                size: 1024 * 1024,
                free_space: None,
                confidence: 100,
                reasons: Vec::new(),
            }],
            additional_partitions: Vec::new(),
            distribution: Some("CachyOS".to_string()),
            version: None,
            distribution_id: Some("cachyos".to_string()),
            kernel_paths: Vec::new(),
            initramfs_paths: Vec::new(),
            has_fstab: true,
            fstab_content: None,
            has_os_release: true,
            is_btrfs_subvolume: false,
            btrfs_subvolume: None,
            confidence: 100,
            reasons: Vec::new(),
        };
        let report = DiscoveryReport {
            timestamp: Utc::now(),
            session_id: "repair-mount-plan-test".to_string(),
            uefi_state: UefiState::Uefi,
            devices: Vec::new(),
            esp_candidates: Vec::new(),
            linux_candidates: vec![candidate],
            diagnostics: Vec::<DiscoveryDiagnostic>::new(),
            lsblk_version: None,
            blkid_version: None,
        };
        let mut mount_plan = MountPlan::new();
        mount_plan.entries = vec![
            MountPlanEntry {
                mount_type: MountType::Root,
                device_path: PathBuf::from("/dev/sda2"),
                mount_point: PathBuf::from("/"),
                fs_type: FilesystemType::Ext4,
                options: "defaults".to_string(),
                is_btrfs_subvolume: false,
                subvolume: None,
                subvolume_ref: None,
                status: MountEntryStatus::Planned,
                source_device: None,
                fstab_entry: None,
                dependencies: Vec::new(),
                error: None,
            },
            MountPlanEntry {
                mount_type: MountType::Esp,
                device_path: PathBuf::from("/dev/sda1"),
                mount_point: PathBuf::from("/efi"),
                fs_type: FilesystemType::Vfat,
                options: "umask=0077".to_string(),
                is_btrfs_subvolume: false,
                subvolume: None,
                subvolume_ref: None,
                status: MountEntryStatus::Planned,
                source_device: None,
                fstab_entry: None,
                dependencies: vec![PathBuf::from("/")],
                error: None,
            },
        ];
        let (_, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, _) = event_channel(EVENT_CHANNEL_BUFFER);
        let manager = TaskManager::new(command_rx, event_tx);
        *manager.discovery_report.lock().unwrap() = Some(report);
        *manager.active_mount_plan.lock().unwrap() = Some(mount_plan);

        let report = manager.target_discovery_report().unwrap();
        let esp = &report.linux_candidates[0].boot_partitions[0];
        assert_eq!(esp.mountpoint.as_deref(), Some(Path::new("/efi")));
        assert_eq!(esp.device.mountpoint.as_deref(), Some(Path::new("/efi")));
        assert!(esp.is_boot_efi_mount);
        assert!(!esp.is_boot_mount);
    }

    /// Reprodução da VM (06/12/2026): candidato descoberto apenas via
    /// metadados tem `boot_partitions` vazio, mas o plano executado montou a
    /// ESP escolhida explicitamente pelo usuário. O relatório de alvo deve
    /// adotar a ESP executada por identidade em vez de bloquear o reparo.
    #[test]
    fn target_report_adopts_executed_plan_esp_for_metadata_candidate() {
        let root_device = block_device("/dev/sda2", FilesystemType::Ext4);
        let esp_device = block_device("/dev/sda1", FilesystemType::Vfat);
        let candidate = LinuxInstallationCandidate {
            root_device: root_device.clone(),
            root_filesystem: FilesystemInfo {
                fstype: FilesystemType::Ext4,
                uuid: None,
                label: None,
                partuuid: None,
                version: None,
                subsystems_uuid: None,
                subsystems_type: None,
            },
            boot_partitions: Vec::new(),
            additional_partitions: Vec::new(),
            distribution: None,
            version: None,
            distribution_id: None,
            kernel_paths: Vec::new(),
            initramfs_paths: Vec::new(),
            has_fstab: false,
            fstab_content: None,
            has_os_release: false,
            is_btrfs_subvolume: false,
            btrfs_subvolume: None,
            confidence: 15,
            reasons: vec!["Partição Linux detectada via metadados".to_string()],
        };
        let esp_candidate = EspCandidate {
            device: esp_device.clone(),
            filesystem: FilesystemInfo {
                fstype: FilesystemType::Vfat,
                uuid: None,
                label: None,
                partuuid: None,
                version: None,
                subsystems_uuid: None,
                subsystems_type: None,
            },
            mountpoint: None,
            is_boot_efi_mount: false,
            is_boot_mount: false,
            size: 1024 * 1024,
            free_space: None,
            confidence: 75,
            reasons: Vec::new(),
        };
        let report = DiscoveryReport {
            timestamp: Utc::now(),
            session_id: "metadata-esp-adoption-test".to_string(),
            uefi_state: UefiState::Uefi,
            devices: vec![root_device, esp_device],
            esp_candidates: vec![esp_candidate],
            linux_candidates: vec![candidate],
            diagnostics: Vec::<DiscoveryDiagnostic>::new(),
            lsblk_version: None,
            blkid_version: None,
        };
        let mut mount_plan = MountPlan::new();
        mount_plan.entries = vec![
            MountPlanEntry {
                mount_type: MountType::Root,
                device_path: PathBuf::from("/dev/sda2"),
                mount_point: PathBuf::from("/"),
                fs_type: FilesystemType::Ext4,
                options: "defaults".to_string(),
                is_btrfs_subvolume: false,
                subvolume: None,
                subvolume_ref: None,
                status: MountEntryStatus::Planned,
                source_device: None,
                fstab_entry: None,
                dependencies: Vec::new(),
                error: None,
            },
            MountPlanEntry {
                mount_type: MountType::Esp,
                device_path: PathBuf::from("/dev/sda1"),
                mount_point: PathBuf::from("/boot/efi"),
                fs_type: FilesystemType::Vfat,
                options: "umask=0077".to_string(),
                is_btrfs_subvolume: false,
                subvolume: None,
                subvolume_ref: None,
                status: MountEntryStatus::Planned,
                source_device: None,
                fstab_entry: None,
                dependencies: vec![PathBuf::from("/")],
                error: None,
            },
        ];
        let (_, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, _) = event_channel(EVENT_CHANNEL_BUFFER);
        let manager = TaskManager::new(command_rx, event_tx);
        *manager.discovery_report.lock().unwrap() = Some(report);
        *manager.active_mount_plan.lock().unwrap() = Some(mount_plan);

        let report = match manager.target_discovery_report() {
            Ok(report) => report,
            Err(error) => panic!("a ESP executada deveria ser adotada: {error}"),
        };
        assert_eq!(report.linux_candidates[0].boot_partitions.len(), 1);
        let esp = &report.linux_candidates[0].boot_partitions[0];
        assert_eq!(esp.device.path, PathBuf::from("/dev/sda1"));
        assert_eq!(esp.mountpoint.as_deref(), Some(Path::new("/boot/efi")));
        assert_eq!(
            esp.device.mountpoint.as_deref(),
            Some(Path::new("/boot/efi"))
        );
        assert!(esp.is_boot_efi_mount);
        assert!(!esp.is_boot_mount);
    }

    /// Guarda: ESP executada que a descoberta não conhece (não está em
    /// `boot_partitions` nem em `esp_candidates`) continua bloqueando o
    /// reparo — a adoção por identidade não pode silenciar alvo desconhecido.
    #[test]
    fn target_report_still_blocks_esp_unknown_to_discovery() {
        let root_device = block_device("/dev/sda2", FilesystemType::Ext4);
        let candidate = LinuxInstallationCandidate {
            root_device: root_device.clone(),
            root_filesystem: FilesystemInfo {
                fstype: FilesystemType::Ext4,
                uuid: None,
                label: None,
                partuuid: None,
                version: None,
                subsystems_uuid: None,
                subsystems_type: None,
            },
            boot_partitions: Vec::new(),
            additional_partitions: Vec::new(),
            distribution: None,
            version: None,
            distribution_id: None,
            kernel_paths: Vec::new(),
            initramfs_paths: Vec::new(),
            has_fstab: false,
            fstab_content: None,
            has_os_release: false,
            is_btrfs_subvolume: false,
            btrfs_subvolume: None,
            confidence: 15,
            reasons: Vec::new(),
        };
        let report = DiscoveryReport {
            timestamp: Utc::now(),
            session_id: "unknown-esp-guard-test".to_string(),
            uefi_state: UefiState::Uefi,
            devices: vec![root_device],
            esp_candidates: Vec::new(),
            linux_candidates: vec![candidate],
            diagnostics: Vec::<DiscoveryDiagnostic>::new(),
            lsblk_version: None,
            blkid_version: None,
        };
        let mut mount_plan = MountPlan::new();
        mount_plan.entries = vec![
            MountPlanEntry {
                mount_type: MountType::Root,
                device_path: PathBuf::from("/dev/sda2"),
                mount_point: PathBuf::from("/"),
                fs_type: FilesystemType::Ext4,
                options: "defaults".to_string(),
                is_btrfs_subvolume: false,
                subvolume: None,
                subvolume_ref: None,
                status: MountEntryStatus::Planned,
                source_device: None,
                fstab_entry: None,
                dependencies: Vec::new(),
                error: None,
            },
            MountPlanEntry {
                mount_type: MountType::Esp,
                device_path: PathBuf::from("/dev/sda1"),
                mount_point: PathBuf::from("/boot/efi"),
                fs_type: FilesystemType::Vfat,
                options: "umask=0077".to_string(),
                is_btrfs_subvolume: false,
                subvolume: None,
                subvolume_ref: None,
                status: MountEntryStatus::Planned,
                source_device: None,
                fstab_entry: None,
                dependencies: vec![PathBuf::from("/")],
                error: None,
            },
        ];
        let (_, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, _) = event_channel(EVENT_CHANNEL_BUFFER);
        let manager = TaskManager::new(command_rx, event_tx);
        *manager.discovery_report.lock().unwrap() = Some(report);
        *manager.active_mount_plan.lock().unwrap() = Some(mount_plan);

        let error = manager
            .target_discovery_report()
            .expect_err("ESP desconhecida pela descoberta deve bloquear o relatório de alvo");
        assert!(
            error
                .to_string()
                .contains("A ESP montada não está associada à instalação selecionada")
        );
    }

    /// Alias válido (`/dev/disk/by-uuid/...` vs nó em `/dev`): a adoção deve
    /// casar por identidade (UUID), não por caminho textual — mesmo critério
    /// de `device_identity_matches` usado para a raiz.
    #[test]
    fn target_report_adopts_esp_by_uuid_when_plan_uses_alias_path() {
        let root_device = block_device("/dev/sda2", FilesystemType::Ext4);
        let mut esp_device = block_device("/dev/nvme0n1p1", FilesystemType::Vfat);
        esp_device.uuid = Some("fat-uuid-01".to_string());
        let mut source_device = block_device("/dev/disk/by-uuid/fat-uuid-01", FilesystemType::Vfat);
        source_device.uuid = Some("fat-uuid-01".to_string());
        let candidate = LinuxInstallationCandidate {
            root_device: root_device.clone(),
            root_filesystem: FilesystemInfo {
                fstype: FilesystemType::Ext4,
                uuid: None,
                label: None,
                partuuid: None,
                version: None,
                subsystems_uuid: None,
                subsystems_type: None,
            },
            boot_partitions: Vec::new(),
            additional_partitions: Vec::new(),
            distribution: None,
            version: None,
            distribution_id: None,
            kernel_paths: Vec::new(),
            initramfs_paths: Vec::new(),
            has_fstab: false,
            fstab_content: None,
            has_os_release: false,
            is_btrfs_subvolume: false,
            btrfs_subvolume: None,
            confidence: 15,
            reasons: Vec::new(),
        };
        let esp_candidate = EspCandidate {
            device: esp_device.clone(),
            filesystem: FilesystemInfo {
                fstype: FilesystemType::Vfat,
                uuid: Some("fat-uuid-01".to_string()),
                label: None,
                partuuid: None,
                version: None,
                subsystems_uuid: None,
                subsystems_type: None,
            },
            mountpoint: None,
            is_boot_efi_mount: false,
            is_boot_mount: false,
            size: 1024 * 1024,
            free_space: None,
            confidence: 75,
            reasons: Vec::new(),
        };
        let report = DiscoveryReport {
            timestamp: Utc::now(),
            session_id: "alias-esp-adoption-test".to_string(),
            uefi_state: UefiState::Uefi,
            devices: vec![root_device, esp_device],
            esp_candidates: vec![esp_candidate],
            linux_candidates: vec![candidate],
            diagnostics: Vec::<DiscoveryDiagnostic>::new(),
            lsblk_version: None,
            blkid_version: None,
        };
        let mut mount_plan = MountPlan::new();
        mount_plan.entries = vec![
            MountPlanEntry {
                mount_type: MountType::Root,
                device_path: PathBuf::from("/dev/sda2"),
                mount_point: PathBuf::from("/"),
                fs_type: FilesystemType::Ext4,
                options: "defaults".to_string(),
                is_btrfs_subvolume: false,
                subvolume: None,
                subvolume_ref: None,
                status: MountEntryStatus::Planned,
                source_device: None,
                fstab_entry: None,
                dependencies: Vec::new(),
                error: None,
            },
            MountPlanEntry {
                mount_type: MountType::Esp,
                device_path: PathBuf::from("/dev/disk/by-uuid/fat-uuid-01"),
                mount_point: PathBuf::from("/boot/efi"),
                fs_type: FilesystemType::Vfat,
                options: "umask=0077".to_string(),
                is_btrfs_subvolume: false,
                subvolume: None,
                subvolume_ref: None,
                status: MountEntryStatus::Planned,
                source_device: Some(source_device),
                fstab_entry: None,
                dependencies: vec![PathBuf::from("/")],
                error: None,
            },
        ];
        let (_, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, _) = event_channel(EVENT_CHANNEL_BUFFER);
        let manager = TaskManager::new(command_rx, event_tx);
        *manager.discovery_report.lock().unwrap() = Some(report);
        *manager.active_mount_plan.lock().unwrap() = Some(mount_plan);

        let report = match manager.target_discovery_report() {
            Ok(report) => report,
            Err(error) => panic!("a ESP deveria ser adotada por UUID: {error}"),
        };
        assert_eq!(report.linux_candidates[0].boot_partitions.len(), 1);
        let esp = &report.linux_candidates[0].boot_partitions[0];
        assert_eq!(esp.device.uuid.as_deref(), Some("fat-uuid-01"));
        assert_eq!(esp.mountpoint.as_deref(), Some(Path::new("/boot/efi")));
    }

    /// ESP já presente em `boot_partitions` sob caminho distinto do plano
    /// (alias): deve casar por UUID sem duplicar adoção.
    #[test]
    fn target_report_matches_existing_esp_by_uuid_not_path() {
        let root_device = block_device("/dev/sda2", FilesystemType::Ext4);
        let mut esp_device = block_device("/dev/nvme0n1p1", FilesystemType::Vfat);
        esp_device.uuid = Some("fat-uuid-01".to_string());
        let mut source_device = block_device("/dev/disk/by-uuid/fat-uuid-01", FilesystemType::Vfat);
        source_device.uuid = Some("fat-uuid-01".to_string());
        let candidate = LinuxInstallationCandidate {
            root_device: root_device.clone(),
            root_filesystem: FilesystemInfo {
                fstype: FilesystemType::Ext4,
                uuid: None,
                label: None,
                partuuid: None,
                version: None,
                subsystems_uuid: None,
                subsystems_type: None,
            },
            boot_partitions: vec![EspCandidate {
                device: esp_device.clone(),
                filesystem: FilesystemInfo {
                    fstype: FilesystemType::Vfat,
                    uuid: Some("fat-uuid-01".to_string()),
                    label: None,
                    partuuid: None,
                    version: None,
                    subsystems_uuid: None,
                    subsystems_type: None,
                },
                mountpoint: None,
                is_boot_efi_mount: false,
                is_boot_mount: false,
                size: 1024 * 1024,
                free_space: None,
                confidence: 75,
                reasons: Vec::new(),
            }],
            additional_partitions: Vec::new(),
            distribution: None,
            version: None,
            distribution_id: None,
            kernel_paths: Vec::new(),
            initramfs_paths: Vec::new(),
            has_fstab: false,
            fstab_content: None,
            has_os_release: false,
            is_btrfs_subvolume: false,
            btrfs_subvolume: None,
            confidence: 15,
            reasons: Vec::new(),
        };
        let report = DiscoveryReport {
            timestamp: Utc::now(),
            session_id: "alias-esp-existing-test".to_string(),
            uefi_state: UefiState::Uefi,
            devices: vec![root_device, esp_device],
            esp_candidates: Vec::new(),
            linux_candidates: vec![candidate],
            diagnostics: Vec::<DiscoveryDiagnostic>::new(),
            lsblk_version: None,
            blkid_version: None,
        };
        let mut mount_plan = MountPlan::new();
        mount_plan.entries = vec![
            MountPlanEntry {
                mount_type: MountType::Root,
                device_path: PathBuf::from("/dev/sda2"),
                mount_point: PathBuf::from("/"),
                fs_type: FilesystemType::Ext4,
                options: "defaults".to_string(),
                is_btrfs_subvolume: false,
                subvolume: None,
                subvolume_ref: None,
                status: MountEntryStatus::Planned,
                source_device: None,
                fstab_entry: None,
                dependencies: Vec::new(),
                error: None,
            },
            MountPlanEntry {
                mount_type: MountType::Esp,
                device_path: PathBuf::from("/dev/disk/by-uuid/fat-uuid-01"),
                mount_point: PathBuf::from("/boot/efi"),
                fs_type: FilesystemType::Vfat,
                options: "umask=0077".to_string(),
                is_btrfs_subvolume: false,
                subvolume: None,
                subvolume_ref: None,
                status: MountEntryStatus::Planned,
                source_device: Some(source_device),
                fstab_entry: None,
                dependencies: vec![PathBuf::from("/")],
                error: None,
            },
        ];
        let (_, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, _) = event_channel(EVENT_CHANNEL_BUFFER);
        let manager = TaskManager::new(command_rx, event_tx);
        *manager.discovery_report.lock().unwrap() = Some(report);
        *manager.active_mount_plan.lock().unwrap() = Some(mount_plan);

        let report = match manager.target_discovery_report() {
            Ok(report) => report,
            Err(error) => panic!("a ESP conhecida deveria casar por UUID: {error}"),
        };
        assert_eq!(report.linux_candidates[0].boot_partitions.len(), 1);
        let esp = &report.linux_candidates[0].boot_partitions[0];
        assert_eq!(esp.device.path, PathBuf::from("/dev/nvme0n1p1"));
        assert_eq!(esp.mountpoint.as_deref(), Some(Path::new("/boot/efi")));
    }

    fn mount_plan_with_root() -> MountPlan {
        let mut plan = MountPlan::new();
        plan.entries = vec![MountPlanEntry {
            mount_type: MountType::Root,
            device_path: PathBuf::from("/dev/sda2"),
            mount_point: PathBuf::from("/"),
            fs_type: FilesystemType::Ext4,
            options: "defaults".to_string(),
            is_btrfs_subvolume: false,
            subvolume: None,
            subvolume_ref: None,
            status: MountEntryStatus::Planned,
            source_device: None,
            fstab_entry: None,
            dependencies: Vec::new(),
            error: None,
        }];
        plan
    }

    fn test_manager() -> TaskManager {
        let (_, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, _) = event_channel(EVENT_CHANNEL_BUFFER);
        TaskManager::new(command_rx, event_tx)
    }

    /// Manager com ciclo de chroot simulado e sonda de montagem sempre
    /// positiva (padrão para testes que não exercitam a sonda).
    fn manager_with_fake_chroot(
        prepare_ok: bool,
        command_rx: CommandReceiver,
        event_tx: EventSender,
    ) -> TaskManager {
        TaskManager::with_boundaries(
            command_rx,
            event_tx,
            fake_chroot_runner(prepare_ok),
            Arc::new(|_path| true),
        )
    }

    /// Simulador do ciclo de vida de chroot (Fase 5): prepara com sucesso ou
    /// falha, emite `ChrootPrepared` com a geração recebida, atende comandos
    /// até `Quit` e encerra com `ChrootCleanedUp` — sem executar `findmnt`,
    /// `mount` ou chroot reais.
    fn fake_chroot_runner(prepare_ok: bool) -> ChrootTaskRunner {
        Arc::new(
            move |event_tx: EventSender,
                  mut cmd_rx: CommandReceiver,
                  _root_mount: PathBuf,
                  readiness: Option<Arc<AtomicBool>>,
                  _command_busy: Option<Arc<AtomicBool>>,
                  generation: u64| {
                tokio::spawn(async move {
                    let prepare_result = if prepare_ok {
                        if let Some(readiness) = &readiness {
                            readiness.store(true, Ordering::Release);
                        }
                        Ok(())
                    } else {
                        if let Some(readiness) = &readiness {
                            readiness.store(false, Ordering::Release);
                        }
                        Err(Error::internal("preparação simulada falhou"))
                    };
                    let _ = event_tx
                        .send(AppEvent::ChrootPrepared {
                            generation,
                            result: prepare_result,
                        })
                        .await;
                    while let Some(cmd) = cmd_rx.recv().await {
                        if matches!(cmd, AppCommand::Quit) {
                            break;
                        }
                    }
                    if let Some(readiness) = &readiness {
                        readiness.store(false, Ordering::Release);
                    }
                    let _ = event_tx
                        .send(AppEvent::ChrootCleanedUp {
                            generation,
                            result: Ok(()),
                        })
                        .await;
                })
            },
        )
    }

    /// Aguarda (com prazo) o primeiro evento que satisfaz o predicado.
    async fn wait_for_event(
        event_rx: &mut EventReceiver,
        predicate: impl Fn(&AppEvent) -> bool,
    ) -> Option<AppEvent> {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return None;
            }
            match tokio::time::timeout(remaining, event_rx.recv()).await {
                Ok(Some(event)) if predicate(&event) => return Some(event),
                Ok(Some(_)) => continue,
                Ok(None) => return None,
                Err(_) => return None,
            }
        }
    }

    #[test]
    fn leave_chroot_preserves_active_mount_plan() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut manager = test_manager();
        *manager.active_mount_plan.lock().unwrap() = Some(mount_plan_with_root());
        manager.chroot_prepared.store(true, Ordering::Release);

        rt.block_on(manager.leave_chroot());

        // O plano de montagem deve ser PRESERVADO após sair do chroot.
        let plan = manager.active_mount_plan.lock().unwrap();
        assert!(plan.is_some());
        assert!(!plan.as_ref().unwrap().entries.is_empty());
        // chroot_prepared deve ser false após saída.
        assert!(!manager.chroot_prepared.load(Ordering::Acquire));
    }

    #[test]
    fn reenter_chroot_spawns_task_when_plan_exists() {
        // Fase 5: a task de chroot é simulada pela fronteira injetável — o
        // teste não executa findmnt/mount/chroot nem depende de caminho
        // inexistente como proteção incidental.
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (_, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, mut event_rx) = event_channel(EVENT_CHANNEL_BUFFER);
        let mut manager = manager_with_fake_chroot(true, command_rx, event_tx);
        let plan = mount_plan_with_root();
        let fingerprint = plan.fingerprint();
        *manager.active_mount_plan.lock().unwrap() = Some(plan);

        rt.block_on(manager.reenter_chroot(fingerprint));

        // Uma task de chroot deve ter sido criada.
        assert!(manager.chroot_task.lock().unwrap().is_some());
        // O simulador confirma a preparação com sucesso e liga a prontidão.
        let prepared = rt.block_on(async {
            wait_for_event(&mut event_rx, |event| {
                matches!(event, AppEvent::ChrootPrepared { .. })
            })
            .await
            .expect("task simulada deve anunciar preparação")
        });
        assert!(matches!(
            prepared,
            AppEvent::ChrootPrepared { result: Ok(()), .. }
        ));
        assert!(manager.chroot_prepared.load(Ordering::Acquire));
    }

    #[test]
    fn reenter_chroot_fails_without_plan() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (_, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, mut event_rx) = event_channel(EVENT_CHANNEL_BUFFER);
        let mut manager = TaskManager::new(command_rx, event_tx);
        // Sem plano de montagem.

        rt.block_on(manager.reenter_chroot(mount_plan_with_root().fingerprint()));

        // Nenhuma task deve ser criada.
        let task = manager.chroot_task.lock().unwrap();
        assert!(task.is_none());
        assert!(!manager.chroot_prepared.load(Ordering::Acquire));
        // A recusa é sinalizada por evento dedicado (Fase 3).
        let saw_rejection = std::iter::from_fn(|| event_rx.try_recv().ok())
            .any(|event| matches!(event, AppEvent::ChrootReentryRejected { .. }));
        assert!(
            saw_rejection,
            "reentrada sem plano deve ser recusada por evento"
        );
    }

    #[test]
    fn can_run_repair_blocked_without_chroot_prepared() {
        let manager = test_manager();
        // chroot_prepared começa false por padrão.
        assert!(!manager.can_run(OpKind::Repair));
    }

    #[test]
    fn can_run_repair_allowed_with_chroot_prepared() {
        let manager = test_manager();
        manager.chroot_prepared.store(true, Ordering::Release);
        assert!(manager.can_run(OpKind::Repair));
    }

    // Fase 5: o teste `spawn_repair_diagnostic_blocked_when_chroot_not_prepared`
    // foi removido — apenas reafirmava `can_run`, sem exercitar o comportamento
    // de spawn; o cenário real é cobrado por
    // `spawn_repair_diagnostic_blocked_without_chroot_emits_repair_blocked_with_path`.
    #[test]
    fn repair_diagnostic_uses_mountpoints_from_executed_plan_with_chroot_prepared() {
        // Verifica que target_discovery_report funciona quando o plano existe
        // e chroot_prepared está true, permitindo o caminho de reparo.
        let root_device = block_device("/dev/sda2", FilesystemType::Ext4);
        let mut esp_device = block_device("/dev/sda1", FilesystemType::Vfat);
        esp_device.mountpoint = Some(PathBuf::from("/boot/efi"));
        esp_device.mountpoints = vec![PathBuf::from("/boot/efi")];
        let candidate = LinuxInstallationCandidate {
            root_device: root_device.clone(),
            root_filesystem: FilesystemInfo {
                fstype: FilesystemType::Ext4,
                uuid: None,
                label: None,
                partuuid: None,
                version: None,
                subsystems_uuid: None,
                subsystems_type: None,
            },
            boot_partitions: vec![EspCandidate {
                device: esp_device,
                filesystem: FilesystemInfo {
                    fstype: FilesystemType::Vfat,
                    uuid: None,
                    label: None,
                    partuuid: None,
                    version: None,
                    subsystems_uuid: None,
                    subsystems_type: None,
                },
                mountpoint: Some(PathBuf::from("/boot/efi")),
                is_boot_efi_mount: true,
                is_boot_mount: false,
                size: 1024 * 1024,
                free_space: None,
                confidence: 100,
                reasons: Vec::new(),
            }],
            additional_partitions: Vec::new(),
            distribution: Some("CachyOS".to_string()),
            version: None,
            distribution_id: Some("cachyos".to_string()),
            kernel_paths: Vec::new(),
            initramfs_paths: Vec::new(),
            has_fstab: true,
            fstab_content: None,
            has_os_release: true,
            is_btrfs_subvolume: false,
            btrfs_subvolume: None,
            confidence: 100,
            reasons: Vec::new(),
        };
        let report = DiscoveryReport {
            timestamp: Utc::now(),
            session_id: "repair-mount-plan-test-2".to_string(),
            uefi_state: UefiState::Uefi,
            devices: Vec::new(),
            esp_candidates: Vec::new(),
            linux_candidates: vec![candidate],
            diagnostics: Vec::<DiscoveryDiagnostic>::new(),
            lsblk_version: None,
            blkid_version: None,
        };
        let (_, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, _) = event_channel(EVENT_CHANNEL_BUFFER);
        let manager = TaskManager::new(command_rx, event_tx);
        *manager.discovery_report.lock().unwrap() = Some(report);
        *manager.active_mount_plan.lock().unwrap() = Some(mount_plan_with_root());
        manager.chroot_prepared.store(true, Ordering::Release);

        let report = manager.target_discovery_report().unwrap();
        // target_discovery_report limpa mountpoints e só os repopula a partir
        // de entradas do plano. Como nosso plano só tem Root, o ESP fica sem
        // mountpoint depois da limpeza — isso é esperado.
        assert!(
            report.linux_candidates[0].boot_partitions[0]
                .mountpoint
                .is_none()
        );
        // chroot_prepared continua true: não foi alterado por target_discovery_report.
        assert!(manager.chroot_prepared.load(Ordering::Acquire));
    }

    // Fase 5: os testes que criam ciclos de chroot usam a fronteira injetável
    // (ChrootTaskRunner) com um simulador de ciclo de vida — preparação,
    // prontidão, limpeza, sucesso e falha — sem executar findmnt, mount ou
    // chroot reais.

    #[test]
    fn reenter_chroot_rejects_when_presented_plan_differs_from_executed() {
        // Fase 2 (achado 1): alvo A executado; a UI reconstruiu o plano (B) e
        // solicita reentrada com a identidade de B. O runtime deve recusar,
        // não criar task e sinalizar erro com instrução de voltar a montar.
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (_, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, mut event_rx) = event_channel(EVENT_CHANNEL_BUFFER);
        let mut manager = TaskManager::new(command_rx, event_tx);
        // Plano executado (alvo A) preservado após leave_chroot.
        *manager.active_mount_plan.lock().unwrap() = Some(mount_plan_with_root());
        let presented_plan_b_fingerprint = {
            let mut plan = mount_plan_with_root();
            plan.entries[0].device_path = std::path::PathBuf::from("/dev/sdb2");
            plan.fingerprint()
        };
        assert_ne!(
            presented_plan_b_fingerprint,
            manager
                .active_mount_plan
                .lock()
                .unwrap()
                .as_ref()
                .map(crate::storage::MountPlan::fingerprint)
                .unwrap()
        );

        rt.block_on(manager.reenter_chroot(presented_plan_b_fingerprint));

        // Nenhuma task do alvo A deve ser aberta.
        assert!(manager.chroot_task.lock().unwrap().is_none());
        assert!(!manager.chroot_prepared.load(Ordering::Acquire));
        // A rejeição é sinalizada por evento dedicado (não por ChrootCleanedUp,
        // que pertence ao ciclo de vida de uma task real) com a instrução de
        // voltar a montar/revisar.
        let rejection_message = std::iter::from_fn(|| event_rx.try_recv().ok())
            .find_map(|event| match event {
                AppEvent::ChrootReentryRejected { reason } => Some(reason),
                _ => None,
            })
            .expect("reentrada divergente deve ser recusada por evento");
        assert!(
            rejection_message.contains("não corresponde ao alvo montado"),
            "mensagem deve instruir sobre o alvo divergente: {rejection_message}"
        );
    }

    #[test]
    fn reenter_chroot_rejects_when_target_no_longer_mounted() {
        // Fase 6 (Important 5): a identidade do plano confirma o QUE foi
        // montado; a sonda confirma que AINDA ESTÁ. Desmontagem externa →
        // reentrada recusada sem criar task sobre diretório vazio.
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (_, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, mut event_rx) = event_channel(EVENT_CHANNEL_BUFFER);
        let mut manager = TaskManager::with_boundaries(
            command_rx,
            event_tx,
            fake_chroot_runner(true),
            Arc::new(|_path| false), // alvo desmontado externamente
        );
        let plan = mount_plan_with_root();
        let fingerprint = plan.fingerprint();
        *manager.active_mount_plan.lock().unwrap() = Some(plan);

        rt.block_on(manager.reenter_chroot(fingerprint));

        assert!(manager.chroot_task.lock().unwrap().is_none());
        assert!(!manager.chroot_prepared.load(Ordering::Acquire));
        let rejection = std::iter::from_fn(|| event_rx.try_recv().ok())
            .find_map(|event| match event {
                AppEvent::ChrootReentryRejected { reason } => Some(reason),
                _ => None,
            })
            .expect("reentrada sobre alvo desmontado deve ser recusada");
        assert!(
            rejection.contains("não está mais montada"),
            "mensagem deve indicar que o alvo foi desmontado: {rejection}"
        );
    }

    #[test]
    fn spawn_repair_diagnostic_blocked_when_target_no_longer_mounted() {
        // Fase 6 (Important 5): o diagnóstico de reparo executa com chroot
        // sobre o alvo; sem a raiz montada, os achados seriam de um diretório
        // vazio. A sonda bloqueia antes de qualquer execução.
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (_, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, mut event_rx) = event_channel(EVENT_CHANNEL_BUFFER);
        let mut manager = TaskManager::with_boundaries(
            command_rx,
            event_tx,
            fake_chroot_runner(true),
            Arc::new(|_path| false), // alvo desmontado externamente
        );
        *manager.discovery_report.lock().unwrap() = Some(report_with_candidates(&["/dev/sda2"]));
        *manager.active_mount_plan.lock().unwrap() = Some(mount_plan_with_root());
        manager.chroot_prepared.store(true, Ordering::Release);

        rt.block_on(async { manager.spawn_repair_diagnostic(0, full_diagnostic_config(None)) });

        let reason = std::iter::from_fn(|| event_rx.try_recv().ok())
            .find_map(|event| match event {
                AppEvent::RepairBlocked { reason } => Some(reason),
                _ => None,
            })
            .expect("reparo sobre alvo desmontado deve ser bloqueado");
        assert!(
            reason.contains("não está mais montada"),
            "mensagem deve indicar que o alvo foi desmontado: {reason}"
        );
        assert!(manager.active_operations.is_empty());
    }

    #[test]
    fn prepare_repair_blocked_when_target_no_longer_mounted() {
        // Fase 6 (Important 5): canonicalize + is_dir não provam montagem;
        // a sonda recusa o plano de reparo antes de qualquer execução.
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (_, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, mut event_rx) = event_channel(EVENT_CHANNEL_BUFFER);
        let mut manager = TaskManager::with_boundaries(
            command_rx,
            event_tx,
            fake_chroot_runner(true),
            Arc::new(|_path| false), // alvo desmontado externamente
        );
        *manager.discovery_report.lock().unwrap() = Some(report_with_candidates(&["/dev/sda2"]));
        *manager.active_mount_plan.lock().unwrap() = Some(mount_plan_with_root());
        manager.chroot_prepared.store(true, Ordering::Release);

        rt.block_on(manager.prepare_repair(0, RepairKind::Grub));

        let saw_error = std::iter::from_fn(|| event_rx.try_recv().ok()).any(|event| {
            matches!(
                event,
                AppEvent::RepairPlanPrepared(Err(_)) | AppEvent::RepairCompleted(Err(_))
            )
        });
        assert!(
            saw_error,
            "preparo de reparo sobre alvo desmontado deve falhar com erro"
        );
        assert!(manager.pending_repair.is_none());
    }

    #[test]
    fn reenter_chroot_rejects_when_chroot_channel_is_live() {
        // Fase 3 (achado 2): com um ciclo de chroot vivo (canal ocupado), uma
        // nova reentrada não pode criar task concorrente; deve ser recusada
        // por evento dedicado, preservando o ciclo em andamento.
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (_, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, mut event_rx) = event_channel(EVENT_CHANNEL_BUFFER);
        // Sonda sempre-montada: o cenário exercita a guarda de ciclo vivo,
        // não a sonda de montagem (coberta por teste próprio).
        let mut manager = manager_with_fake_chroot(true, command_rx, event_tx);
        let plan = mount_plan_with_root();
        let fingerprint = plan.fingerprint();
        *manager.active_mount_plan.lock().unwrap() = Some(plan);
        // Canal de um chroot ainda vivo: permanece ocupado durante a reentrada.
        let (live_tx, _live_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        *manager.chroot_command_tx.lock().unwrap() = Some(live_tx);

        rt.block_on(manager.reenter_chroot(fingerprint));

        // Nenhuma task concorrente foi criada.
        assert!(manager.chroot_task.lock().unwrap().is_none());
        let rejection = std::iter::from_fn(|| event_rx.try_recv().ok())
            .find_map(|event| match event {
                AppEvent::ChrootReentryRejected { reason } => Some(reason),
                _ => None,
            })
            .expect("reentrada com ciclo vivo deve ser recusada por evento");
        assert!(
            rejection.contains("chroot ativo"),
            "mensagem deve indicar que já existe um chroot ativo: {rejection}"
        );
    }

    #[test]
    fn replace_chroot_task_aborts_and_awaits_previous_handle() {
        // Invariante de ciclo único: ao registrar uma task de chroot nova, a
        // anterior não pode sobreviver — a limpeza da antiga não pode desmontar
        // os pseudo-fs do novo ciclo. A troca aborta e aguarda a anterior, sem
        // depender do término natural dela.
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let slot: Arc<Mutex<Option<tokio::task::JoinHandle<()>>>> = Arc::new(Mutex::new(None));
            let previous = tokio::spawn(async {
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                }
            });
            *slot.lock().unwrap() = Some(previous);

            let replacement = tokio::spawn(async {});
            let started = std::time::Instant::now();
            TaskManager::replace_chroot_task(&slot, replacement).await;
            let elapsed = started.elapsed();

            assert!(
                elapsed < std::time::Duration::from_secs(5),
                "troca não pode aguardar o término natural da task anterior; levou {elapsed:?}"
            );
            assert!(
                slot.lock().unwrap().is_some(),
                "slot deve conter a task de substituição"
            );
        });
    }

    #[test]
    fn reenter_chroot_treats_closed_channel_as_dead_cycle() {
        // Quando a task de chroot termina por conta própria (ex.: falha de
        // preparação), o receiver do canal de comando é descartado e o canal
        // fica fechado com o sender ainda registrado. Um canal fechado não é
        // um ciclo vivo: a reentrada deve prosseguir em vez de recusar com
        // "Já existe um chroot ativo" de forma enganosa.
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (_, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, mut event_rx) = event_channel(EVENT_CHANNEL_BUFFER);
        let mut manager = manager_with_fake_chroot(true, command_rx, event_tx);
        let plan = mount_plan_with_root();
        let fingerprint = plan.fingerprint();
        *manager.active_mount_plan.lock().unwrap() = Some(plan);
        let (dead_tx, dead_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        drop(dead_rx);
        assert!(
            dead_tx.is_closed(),
            "receiver descartado deve fechar o canal"
        );
        *manager.chroot_command_tx.lock().unwrap() = Some(dead_tx);

        rt.block_on(manager.reenter_chroot(fingerprint));

        assert!(
            manager.chroot_task.lock().unwrap().is_some(),
            "canal fechado não é ciclo vivo: a reentrada deve criar task"
        );
        let started = std::iter::from_fn(|| event_rx.try_recv().ok())
            .any(|event| matches!(event, AppEvent::ChrootCycleStarted { .. }));
        assert!(
            started,
            "reentrada sobre ciclo morto deve anunciar novo ciclo"
        );
    }

    #[test]
    fn repair_candidate_validation_accepts_same_uuid_with_alias_path() {
        // Caminhos de dispositivo podem ser aliases (ex.: /dev/disk/by-uuid/...
        // apontando para /dev/sda2). Quando ambos os lados têm UUID, a
        // identidade é o UUID, não o caminho textual.
        let manager = test_manager();
        let mut plan = mount_plan_with_root();
        let mut source = block_device("/dev/sda2", FilesystemType::Ext4);
        source.uuid = Some("uuid-alvo-a".to_string());
        plan.entries[0].source_device = Some(source);
        *manager.active_mount_plan.lock().unwrap() = Some(plan);

        let mut report = report_with_candidates(&["/dev/disk/by-uuid/alias-a"]);
        report.linux_candidates[0].root_device.uuid = Some("uuid-alvo-a".to_string());

        assert!(
            manager
                .validate_candidate_matches_executed(&report, 0)
                .is_ok(),
            "mesmo UUID com caminho alias deve ser aceito"
        );
    }

    #[test]
    fn repair_candidate_validation_blocks_when_uuid_differs_despite_same_path() {
        // O inverso também vale: caminho igual com UUID divergente não é o
        // mesmo alvo (dispositivo trocado no host entre descobertas).
        let manager = test_manager();
        let mut plan = mount_plan_with_root();
        let mut source = block_device("/dev/sda2", FilesystemType::Ext4);
        source.uuid = Some("uuid-alvo-a".to_string());
        plan.entries[0].source_device = Some(source);
        *manager.active_mount_plan.lock().unwrap() = Some(plan);

        let mut report = report_with_candidates(&["/dev/sda2"]);
        report.linux_candidates[0].root_device.uuid = Some("uuid-alvo-b".to_string());

        let error = manager
            .validate_candidate_matches_executed(&report, 0)
            .expect_err("UUID divergente deve bloquear mesmo com caminho igual");
        assert!(
            error.to_string().contains("difere do alvo montado"),
            "mensagem deve instruir a montar o plano da instalação desejada: {error}"
        );
    }

    #[test]
    fn reenter_chroot_emits_cycle_started_with_generation() {
        // Fase 3: cada task de chroot pertence a um ciclo identificado por
        // geração; o runtime anuncia o início do ciclo para o reducer adotar
        // a geração e correlacionar os eventos seguintes. Fase 5: com o
        // simulador, a sequência é determinística (sem sondagem por prazo).
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (_, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, mut event_rx) = event_channel(EVENT_CHANNEL_BUFFER);
        let mut manager = manager_with_fake_chroot(true, command_rx, event_tx);
        let plan = mount_plan_with_root();
        let fingerprint = plan.fingerprint();
        *manager.active_mount_plan.lock().unwrap() = Some(plan);

        rt.block_on(manager.reenter_chroot(fingerprint));

        let (started, prepared_generation) = rt.block_on(async {
            let started = match wait_for_event(&mut event_rx, |event| {
                matches!(event, AppEvent::ChrootCycleStarted { .. })
            })
            .await
            .expect("reentrada deve anunciar o início do ciclo")
            {
                AppEvent::ChrootCycleStarted { generation } => generation,
                other => panic!("evento inesperado: {other:?}"),
            };
            let prepared = match wait_for_event(&mut event_rx, |event| {
                matches!(event, AppEvent::ChrootPrepared { .. })
            })
            .await
            .expect("task simulada deve anunciar preparação")
            {
                AppEvent::ChrootPrepared { generation, .. } => generation,
                other => panic!("evento inesperado: {other:?}"),
            };
            (started, prepared)
        });
        assert_eq!(
            prepared_generation, started,
            "ChrootPrepared deve carregar a geração do ciclo anunciado"
        );
    }

    #[test]
    fn simulated_chroot_lifecycle_prepares_and_cleans_up_on_leave() {
        // Fase 5: ciclo completo simulado — reentrada prepara (prontidão
        // true), leave encerra (Quit → limpeza simulada → prontidão false e
        // evento de limpeza com a geração do ciclo).
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (_, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, mut event_rx) = event_channel(EVENT_CHANNEL_BUFFER);
        let mut manager = manager_with_fake_chroot(true, command_rx, event_tx);
        let plan = mount_plan_with_root();
        let fingerprint = plan.fingerprint();
        *manager.active_mount_plan.lock().unwrap() = Some(plan);

        rt.block_on(manager.reenter_chroot(fingerprint));
        let generation = rt.block_on(async {
            match wait_for_event(&mut event_rx, |event| {
                matches!(event, AppEvent::ChrootPrepared { .. })
            })
            .await
            .expect("preparação simulada")
            {
                AppEvent::ChrootPrepared { generation, .. } => generation,
                other => panic!("evento inesperado: {other:?}"),
            }
        });
        assert!(manager.chroot_prepared.load(Ordering::Acquire));

        rt.block_on(manager.leave_chroot());

        assert!(!manager.chroot_prepared.load(Ordering::Acquire));
        assert!(manager.chroot_task.lock().unwrap().is_none());
        let cleaned = rt.block_on(async {
            wait_for_event(&mut event_rx, |event| {
                matches!(event, AppEvent::ChrootCleanedUp { .. })
            })
            .await
            .expect("limpeza simulada deve ser sinalizada")
        });
        assert!(matches!(
            cleaned,
            AppEvent::ChrootCleanedUp { generation: g, result: Ok(()) } if g == generation
        ));
    }

    fn candidate_with_root(device: &str) -> LinuxInstallationCandidate {
        LinuxInstallationCandidate {
            root_device: block_device(device, FilesystemType::Ext4),
            root_filesystem: FilesystemInfo {
                fstype: FilesystemType::Ext4,
                uuid: None,
                label: None,
                partuuid: None,
                version: None,
                subsystems_uuid: None,
                subsystems_type: None,
            },
            boot_partitions: Vec::new(),
            additional_partitions: Vec::new(),
            distribution: None,
            version: None,
            distribution_id: None,
            kernel_paths: Vec::new(),
            initramfs_paths: Vec::new(),
            has_fstab: false,
            fstab_content: None,
            has_os_release: true,
            is_btrfs_subvolume: false,
            btrfs_subvolume: None,
            confidence: 100,
            reasons: Vec::new(),
        }
    }

    fn report_with_candidates(candidate_roots: &[&str]) -> DiscoveryReport {
        DiscoveryReport {
            timestamp: Utc::now(),
            session_id: "repair-validation-test".to_string(),
            uefi_state: UefiState::Uefi,
            devices: Vec::new(),
            esp_candidates: Vec::new(),
            linux_candidates: candidate_roots
                .iter()
                .map(|root| candidate_with_root(root))
                .collect(),
            diagnostics: Vec::<DiscoveryDiagnostic>::new(),
            lsblk_version: None,
            blkid_version: None,
        }
    }

    #[test]
    fn repair_candidate_validation_accepts_executed_root() {
        // Fase 2: o reparo é permitido quando a instalação selecionada
        // corresponde à raiz efetivamente montada.
        let manager = test_manager();
        *manager.active_mount_plan.lock().unwrap() = Some(mount_plan_with_root());
        let report = report_with_candidates(&["/dev/sda2", "/dev/sdb2"]);

        assert!(
            manager
                .validate_candidate_matches_executed(&report, 0)
                .is_ok()
        );
    }

    #[test]
    fn repair_candidate_validation_blocks_when_root_differs() {
        // Fase 2 (achado 1): alvo A montado; a UI selecionou a instalação B.
        // O reparo não pode operar em A enquanto B foi o que o usuário revisou.
        let manager = test_manager();
        *manager.active_mount_plan.lock().unwrap() = Some(mount_plan_with_root());
        let report = report_with_candidates(&["/dev/sda2", "/dev/sdb2"]);

        let error = manager
            .validate_candidate_matches_executed(&report, 1)
            .expect_err("candidato divergente deve ser bloqueado");
        assert!(
            error.to_string().contains("difere do alvo montado"),
            "mensagem deve instruir a montar o plano da instalação desejada: {error}"
        );
    }

    #[test]
    fn spawn_repair_diagnostic_blocked_when_candidate_differs_from_executed_root() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (_, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, mut event_rx) = event_channel(EVENT_CHANNEL_BUFFER);
        let mut manager = TaskManager::new(command_rx, event_tx);
        *manager.discovery_report.lock().unwrap() =
            Some(report_with_candidates(&["/dev/sda2", "/dev/sdb2"]));
        *manager.active_mount_plan.lock().unwrap() = Some(mount_plan_with_root());
        manager.chroot_prepared.store(true, Ordering::Release);

        rt.block_on(async { manager.spawn_repair_diagnostic(1, full_diagnostic_config(None)) });

        // Fase 4: a recusa usa o evento dedicado que preserva o diagnóstico.
        let saw_block = std::iter::from_fn(|| event_rx.try_recv().ok())
            .any(|event| matches!(event, AppEvent::RepairBlocked { .. }));
        assert!(saw_block, "reparo divergente deve ser bloqueado com erro");
        // Nenhuma operação de reparo foi iniciada.
        assert!(manager.active_operations.is_empty());
    }

    #[test]
    fn spawn_repair_diagnostic_blocked_without_chroot_emits_repair_blocked_with_path() {
        // Cenário do relato original: 'r' no diagnóstico sem chroot preparado.
        // Fase 4: o motivo explica o requisito e o caminho de volta à
        // montagem/reentrada, e o diagnóstico não é descartado.
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (_, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, mut event_rx) = event_channel(EVENT_CHANNEL_BUFFER);
        let mut manager = TaskManager::new(command_rx, event_tx);
        *manager.discovery_report.lock().unwrap() = Some(report_with_candidates(&["/dev/sda2"]));
        *manager.active_mount_plan.lock().unwrap() = Some(mount_plan_with_root());
        // chroot_prepared permanece false (padrão).

        rt.block_on(async { manager.spawn_repair_diagnostic(0, full_diagnostic_config(None)) });

        let reason = std::iter::from_fn(|| event_rx.try_recv().ok())
            .find_map(|event| match event {
                AppEvent::RepairBlocked { reason } => Some(reason),
                _ => None,
            })
            .expect("reparo sem chroot deve ser bloqueado com motivo");
        assert!(
            reason.contains("chroot preparado") && reason.contains("'c'"),
            "mensagem deve explicar o requisito e apontar a tecla de reentrada: {reason}"
        );
        assert!(manager.active_operations.is_empty());
    }

    #[test]
    fn spawn_auto_repair_blocked_without_mounted_target() {
        // O fluxo automático de reparo deve bloquear se o alvo não estiver montado.
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (_, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, mut event_rx) = event_channel(EVENT_CHANNEL_BUFFER);
        let mut manager = TaskManager::with_boundaries(
            command_rx,
            event_tx,
            fake_chroot_runner(true),
            Arc::new(|_path| false), // alvo desmontado
        );
        // Cria discovery report com ESP para passar na verificação de compatibilidade do bootloader
        let mut report = report_with_candidates(&["/dev/sda2"]);
        report.esp_candidates = vec![crate::discovery::types::EspCandidate {
            device: block_device("/dev/sda1", FilesystemType::Vfat),
            filesystem: FilesystemInfo {
                fstype: FilesystemType::Vfat,
                uuid: Some("esp-uuid".to_string()),
                label: Some("EFI".to_string()),
                partuuid: None,
                version: None,
                subsystems_uuid: None,
                subsystems_type: None,
            },
            mountpoint: Some(PathBuf::from("/boot/efi")),
            is_boot_efi_mount: true,
            is_boot_mount: false,
            size: 512 * 1024 * 1024,
            free_space: None,
            confidence: 95,
            reasons: vec![],
        }];
        *manager.discovery_report.lock().unwrap() = Some(report);
        *manager.active_mount_plan.lock().unwrap() = Some(mount_plan_with_root());
        manager.chroot_prepared.store(true, Ordering::Release);

        let choices = crate::repair::RepairChoices {
            root_device: PathBuf::from("/dev/sda2"),
            esp_device: PathBuf::from("/dev/sda1"),
            esp_mountpoint: PathBuf::from("/boot/efi"),
            bootloader: crate::diagnostic::types::BootloaderType::Grub,
            confirmed: true,
        };

        rt.block_on(async { manager.spawn_auto_repair(0, choices).await });

        // O evento RepairBlocked é enviado sincronicamente antes de spawn_auto_repair retornar.
        // Usa try_recv diretamente pois o evento já deve estar no canal.
        let reason = std::iter::from_fn(|| event_rx.try_recv().ok())
            .find_map(|event| match event {
                AppEvent::RepairBlocked { reason } => Some(reason),
                _ => None,
            })
            .expect(
                "reparo sem alvo montado deve ser bloqueado; evento RepairBlocked não recebido",
            );
        assert!(
            reason.contains("não está mais montada"),
            "mensagem deve indicar que o alvo não está montado: {reason}"
        );
        assert!(manager.active_operations.is_empty());
    }

    #[test]
    fn spawn_auto_repair_blocked_when_bootloader_unsupported() {
        // O fluxo automático deve bloquear se o bootloader escolhido não for suportado.
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (_, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, mut event_rx) = event_channel(EVENT_CHANNEL_BUFFER);
        let mut manager = TaskManager::with_boundaries(
            command_rx,
            event_tx,
            fake_chroot_runner(true),
            Arc::new(|_path| true), // alvo montado
        );
        // Cria discovery report com sistema BIOS (não UEFI) mas bootloader GRUB UEFI
        let mut report = report_with_candidates(&["/dev/sda2"]);
        report.uefi_state = crate::discovery::types::UefiState::BiosLegacy;
        *manager.discovery_report.lock().unwrap() = Some(report);
        *manager.active_mount_plan.lock().unwrap() = Some(mount_plan_with_root());
        manager.chroot_prepared.store(true, Ordering::Release);

        let choices = crate::repair::RepairChoices {
            root_device: PathBuf::from("/dev/sda2"),
            esp_device: PathBuf::from("/dev/sda1"),
            esp_mountpoint: PathBuf::from("/boot/efi"),
            bootloader: crate::diagnostic::types::BootloaderType::Grub,
            confirmed: true,
        };

        rt.block_on(async { manager.spawn_auto_repair(0, choices).await });

        let reason = std::iter::from_fn(|| event_rx.try_recv().ok())
            .find_map(|event| match event {
                AppEvent::RepairBlocked { reason } => Some(reason),
                _ => None,
            })
            .expect("reparo com bootloader não suportado deve ser bloqueado");
        assert!(
            reason.contains("não é compatível"),
            "mensagem deve indicar bootloader não compatível: {reason}"
        );
        assert!(manager.active_operations.is_empty());
    }

    #[test]
    fn build_mount_plan_from_choices_creates_valid_plan() {
        // O plano de montagem construído a partir das escolhas deve ser válido.
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (_, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, _) = event_channel(EVENT_CHANNEL_BUFFER);
        let manager = TaskManager::with_boundaries(
            command_rx,
            event_tx,
            fake_chroot_runner(true),
            Arc::new(|_path| true),
        );

        // Configura discovery report com dispositivos
        let root_device = block_device("/dev/sda2", FilesystemType::Ext4);
        let esp_device = block_device("/dev/sda1", FilesystemType::Vfat);
        let candidate = LinuxInstallationCandidate {
            root_device: root_device.clone(),
            root_filesystem: FilesystemInfo {
                fstype: FilesystemType::Ext4,
                uuid: Some("root-uuid".to_string()),
                label: None,
                partuuid: None,
                version: None,
                subsystems_uuid: None,
                subsystems_type: None,
            },
            boot_partitions: vec![EspCandidate {
                device: esp_device.clone(),
                filesystem: FilesystemInfo {
                    fstype: FilesystemType::Vfat,
                    uuid: Some("esp-uuid".to_string()),
                    label: None,
                    partuuid: None,
                    version: None,
                    subsystems_uuid: None,
                    subsystems_type: None,
                },
                mountpoint: Some(PathBuf::from("/boot/efi")),
                is_boot_efi_mount: true,
                is_boot_mount: false,
                size: 512 * 1024 * 1024,
                free_space: None,
                confidence: 95,
                reasons: vec![],
            }],
            additional_partitions: vec![],
            distribution: Some("CachyOS".to_string()),
            version: None,
            distribution_id: Some("cachyos".to_string()),
            kernel_paths: vec![],
            initramfs_paths: vec![],
            has_fstab: true,
            fstab_content: None,
            has_os_release: true,
            is_btrfs_subvolume: false,
            btrfs_subvolume: None,
            confidence: 95,
            reasons: vec![],
        };
        let report = DiscoveryReport {
            timestamp: Utc::now(),
            session_id: "test".to_string(),
            uefi_state: UefiState::Uefi,
            devices: vec![root_device.clone(), esp_device.clone()],
            esp_candidates: vec![],
            linux_candidates: vec![candidate],
            diagnostics: vec![],
            lsblk_version: None,
            blkid_version: None,
        };
        *manager.discovery_report.lock().unwrap() = Some(report.clone());
        *manager.active_mount_plan.lock().unwrap() = Some(mount_plan_with_root());

        let choices = crate::repair::RepairChoices {
            root_device: PathBuf::from("/dev/sda2"),
            esp_device: PathBuf::from("/dev/sda1"),
            esp_mountpoint: PathBuf::from("/boot/efi"),
            bootloader: crate::diagnostic::types::BootloaderType::Grub,
            confirmed: true,
        };

        let plan = rt.block_on(async {
            manager
                .build_mount_plan_from_choices(&report, 0, &choices)
                .await
        });

        assert!(plan.is_ok());
        let plan = plan.unwrap();
        // Verifica que o plano tem entradas para root e ESP
        assert!(plan.entries.iter().any(|e| e.mount_type == MountType::Root));
        assert!(plan.entries.iter().any(|e| e.mount_type == MountType::Esp));
    }
}
