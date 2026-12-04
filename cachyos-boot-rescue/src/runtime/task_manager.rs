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
    discovery::{self, types::DiscoveryReport},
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
    pending_repair: Option<PendingRepair>,
}

impl TaskManager {
    /// Cria um novo gerenciador com um ponto de montagem exclusivo por sessão.
    pub fn new(command_rx: CommandReceiver, event_tx: EventSender) -> Self {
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
            AppCommand::RunRepair {
                candidate_idx,
                config,
            } => self.spawn_repair_diagnostic(candidate_idx, config),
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
        let candidate = report
            .linux_candidates
            .iter_mut()
            .find(|candidate| candidate.root_device.path.as_path() == root_device.as_path())
            .ok_or_else(|| {
                Error::validation(
                    "A raiz montada não corresponde a uma instalação descoberta",
                    Some(root_device.display().to_string()),
                )
            })?;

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
                    let partition = candidate
                        .boot_partitions
                        .iter_mut()
                        .find(|partition| partition.device.path == entry.device_path)
                        .ok_or_else(|| {
                            Error::validation(
                                "A ESP montada não está associada à instalação selecionada",
                                Some(entry.device_path.display().to_string()),
                            )
                        })?;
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
        if !self.can_run(OpKind::Repair) {
            let _ = self.event_tx.try_send(AppEvent::DiagnosticWithFindings {
                result: Err(Error::operation_blocked(
                    "reparo exige chroot preparado e nenhuma outra operação mutável ativa",
                )),
                candidate_idx,
                findings: Vec::new(),
            });
            return;
        }
        let report = match self.target_discovery_report() {
            Ok(report) => report,
            Err(error) => {
                let _ = self.event_tx.try_send(AppEvent::DiagnosticWithFindings {
                    result: Err(error),
                    candidate_idx,
                    findings: Vec::new(),
                });
                return;
            }
        };
        if report.linux_candidates.get(candidate_idx).is_none() {
            let _ = self.event_tx.try_send(AppEvent::DiagnosticWithFindings {
                result: Err(Error::validation("Instalação selecionada não existe", None)),
                candidate_idx,
                findings: Vec::new(),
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
        let mount_plan_snapshot = plan.clone();
        let op_id = OpId::new();
        let (chroot_tx, chroot_rx) = command_channel(crate::runtime::COMMAND_CHANNEL_BUFFER);
        self.chroot_prepared.store(false, Ordering::Release);
        self.chroot_command_busy.store(false, Ordering::Release);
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
                let handle = tokio::spawn(run_chroot_task_with_state(
                    chroot_event_tx,
                    chroot_rx,
                    root_mount,
                    Some(chroot_prepared),
                    Some(chroot_command_busy),
                ));
                if let Ok(mut task) = chroot_task.lock() {
                    *task = Some(handle);
                }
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
                .send(AppEvent::ChrootCleanedUp(Err(Error::internal(
                    error.to_string(),
                ))))
                .await;
        }
        if let Ok(mut sender) = self.chroot_command_tx.lock() {
            *sender = None;
        }
        if let Ok(mut active_plan) = self.active_mount_plan.lock() {
            *active_plan = None;
        }
        self.chroot_prepared.store(false, Ordering::Release);
        self.chroot_command_busy.store(false, Ordering::Release);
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
        runtime::{COMMAND_CHANNEL_BUFFER, EVENT_CHANNEL_BUFFER, command_channel, event_channel},
        storage::{MountEntryStatus, MountPlanEntry},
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
}
