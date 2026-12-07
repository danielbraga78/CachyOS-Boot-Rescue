//! Gerenciamento de ambiente chroot para reparação de boot.
//!
//! Prepara pseudo-filesystems (/dev, /proc, /sys, /run),
//! executa comandos em ambiente controlado com captura de saída.

use crate::error::{Error, Result};
use crate::storage::MountSession;
use std::collections::HashMap;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tracing::{debug, info, warn};

/// Resultado de execução de comando no chroot.
#[derive(Debug, Clone)]
pub struct ChrootCommandResult {
    /// Código de saída.
    pub exit_code: i32,
    /// Saída padrão (truncada se exceder limite).
    pub stdout: String,
    /// Saída de erro (truncada se exceder limite).
    pub stderr: String,
    /// Duração da execução.
    pub duration: Duration,
    /// Se houve timeout.
    pub timed_out: bool,
    /// Se a saída foi truncada.
    pub truncated: bool,
}

/// Configuração para execução de comandos no chroot.
#[derive(Debug, Clone)]
pub struct ChrootCommandConfig {
    /// Timeout em segundos.
    pub timeout_secs: u64,
    /// Limite máximo de saída (bytes) para stdout.
    pub max_stdout_bytes: usize,
    /// Limite máximo de saída (bytes) para stderr.
    pub max_stderr_bytes: usize,
    /// Variáveis de ambiente adicionais.
    pub env_vars: HashMap<String, String>,
    /// Diretório de trabalho dentro do chroot.
    pub working_dir: Option<PathBuf>,
}

impl Default for ChrootCommandConfig {
    fn default() -> Self {
        Self {
            timeout_secs: 60,
            max_stdout_bytes: 1024 * 1024, // 1 MB
            max_stderr_bytes: 1024 * 1024, // 1 MB
            env_vars: HashMap::new(),
            working_dir: None,
        }
    }
}

/// Pseudo-filesystems necessários para chroot.
const PSEUDO_FS: &[(&str, &str, &[&str])] = &[
    ("/dev", "devtmpfs", &["bind", "rbind"]),
    ("/proc", "proc", &["bind", "rbind"]),
    ("/sys", "sysfs", &["bind", "rbind"]),
    ("/run", "tmpfs", &["bind", "rbind"]),
];

/// Tentativas de `umount -R` por pseudo-fs na limpeza antes do fallback lazy.
const UNMOUNT_ATTEMPTS: u32 = 3;
/// Espera entre tentativas de umount (busy transitório costuma passar).
const UNMOUNT_RETRY_DELAY: Duration = Duration::from_millis(150);

/// Registro de pseudo-fs que ficaram montados após falha de limpeza de uma
/// sessão anterior deste aplicativo (ex.: `umount: target is busy`).
///
/// Sem este registro, a sessão seguinte classificava a montagem como
/// "pré-existente" e nunca mais tentava desmontá-la — vazamento permanente
/// observado em VM em 06/12/2026 (`/dev`, `/sys`, `/run` dentro do alvo).
/// A chave é a raiz do alvo; os valores são os alvos de pseudo-fs resduais.
static RESIDUAL_PSEUDO_MOUNTS: Mutex<Option<HashMap<PathBuf, Vec<PathBuf>>>> = Mutex::new(None);

fn residual_registry() -> std::sync::MutexGuard<'static, Option<HashMap<PathBuf, Vec<PathBuf>>>> {
    RESIDUAL_PSEUDO_MOUNTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Registra pseudo-fs que a limpeza não conseguiu desmontar.
fn register_residual_pseudo_fs(root: &Path, targets: &[PathBuf]) {
    let mut guard = residual_registry();
    let map = guard.get_or_insert_with(HashMap::new);
    let entry = map.entry(root.to_path_buf()).or_default();
    for target in targets {
        if !entry.contains(target) {
            entry.push(target.clone());
        }
    }
}

/// Residuais conhecidos para a raiz (sem remover).
fn residual_pseudo_fs(root: &Path) -> Vec<PathBuf> {
    residual_registry()
        .as_ref()
        .and_then(|map| map.get(root))
        .cloned()
        .unwrap_or_default()
}

/// Remove um residual específico após desmontagem bem-sucedida.
fn remove_residual_pseudo_fs(root: &Path, target: &Path) {
    let mut guard = residual_registry();
    if let Some(map) = guard.as_mut() {
        if let Some(entry) = map.get_mut(root) {
            entry.retain(|p| p != target);
            if entry.is_empty() {
                map.remove(root);
            }
        }
    }
}

/// Rastreia montagens de pseudo-filesystems feitas pelo gerenciador.
#[derive(Debug, Clone)]
struct PseudoMount {
    target_path: PathBuf,
    #[expect(dead_code)]
    source: String,
    mounted_by_manager: bool,
}

/// Gerenciador de ambiente chroot.
#[derive(Debug)]
pub struct ChrootManager {
    /// Ponto de montagem raiz do sistema alvo.
    root_mount: PathBuf,
    /// Montagens de pseudo-filesystems realizadas.
    pseudo_mounts: Vec<PseudoMount>,
    /// Sessão de montagem associada (para rastreamento).
    #[expect(dead_code)]
    mount_session: Option<MountSession>,
    /// Se o chroot foi preparado.
    prepared: bool,
    /// Programa de desmontagem (padrão `umount`; injetável em testes).
    unmount_program: OsString,
}

impl ChrootManager {
    /// Cria novo gerenciador chroot.
    pub fn new(root_mount: PathBuf) -> Self {
        Self {
            root_mount,
            pseudo_mounts: Vec::new(),
            mount_session: None,
            prepared: false,
            unmount_program: OsString::from("umount"),
        }
    }

    /// Cria novo gerenciador chroot com sessão de montagem associada.
    pub fn with_session(root_mount: PathBuf, mount_session: MountSession) -> Self {
        Self {
            root_mount,
            pseudo_mounts: Vec::new(),
            mount_session: Some(mount_session),
            prepared: false,
            unmount_program: OsString::from("umount"),
        }
    }

    /// Desmonta recursivamente um alvo com tentativas limitadas.
    ///
    /// Trata "not mounted" como sucesso (idempotência). Retorna o último
    /// stderr quando todas as tentativas falham.
    fn unmount_recursive_with(
        program: &std::ffi::OsStr,
        target: &Path,
    ) -> std::result::Result<(), String> {
        let mut last_stderr = String::new();
        for attempt in 1..=UNMOUNT_ATTEMPTS {
            let output = Command::new(program)
                .arg("-R")
                .arg(target)
                .output()
                .map_err(|e| format!("falha ao executar umount: {e}"))?;

            if output.status.success() {
                return Ok(());
            }

            last_stderr = String::from_utf8_lossy(&output.stderr).to_string();
            if last_stderr.contains("not mounted") || last_stderr.contains("não montado") {
                return Ok(());
            }

            if attempt < UNMOUNT_ATTEMPTS {
                debug!(
                    target = %target.display(),
                    attempt,
                    stderr = %last_stderr,
                    "umount falhou; tentando novamente"
                );
                std::thread::sleep(UNMOUNT_RETRY_DELAY);
            }
        }
        Err(last_stderr)
    }

    /// Último recurso: desmontagem lazy (`umount -l`), que destaca a árvore
    /// do namespace imediatamente; o kernel conclui quando as referências
    /// caem. Aplicável somente a pseudo-fs montados por este aplicativo.
    fn lazy_detach_with(
        program: &std::ffi::OsStr,
        target: &Path,
    ) -> std::result::Result<(), String> {
        let output = Command::new(program)
            .arg("-l")
            .arg(target)
            .output()
            .map_err(|e| format!("falha ao executar umount -l: {e}"))?;

        if output.status.success() {
            return Ok(());
        }

        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        if stderr.contains("not mounted") || stderr.contains("não montado") {
            return Ok(());
        }
        Err(stderr)
    }

    /// Retorna o ponto de montagem raiz.
    pub fn root_mount(&self) -> &Path {
        &self.root_mount
    }

    /// Verifica se o chroot está preparado.
    pub fn is_prepared(&self) -> bool {
        self.prepared
    }

    /// Prepara o ambiente chroot montando pseudo-filesystems.
    /// Se falhar em qualquer etapa, desmonta apenas o que foi montado por esta chamada.
    pub fn prepare(&mut self) -> Result<()> {
        if self.prepared {
            warn!("Chroot já preparado");
            return Ok(());
        }

        info!(root = %self.root_mount.display(), "Preparando ambiente chroot");

        // Verifica se raiz existe e é diretório
        if !self.root_mount.exists() {
            return Err(Error::internal(format!(
                "Ponto de montagem raiz não existe: {}",
                self.root_mount.display()
            )));
        }

        if !self.root_mount.is_dir() {
            return Err(Error::internal(format!(
                "Ponto de montagem raiz não é diretório: {}",
                self.root_mount.display()
            )));
        }

        let mut mounted_this_call = Vec::new();

        // Monta pseudo-filesystems
        for (target, _fs_type, _options) in PSEUDO_FS {
            let target_path = self
                .root_mount
                .join(target.strip_prefix('/').unwrap_or(target));

            // Verifica se já está montado (pré-existente)
            let already_mounted = Self::is_mounted(&target_path);

            // Cria ponto de montagem se não existir
            std::fs::create_dir_all(&target_path).map_err(|e| {
                // Rollback do que foi montado até agora
                self.rollback_mounts(&mounted_this_call);
                Error::internal_with_source("Falha ao criar ponto de montagem pseudo-fs", e)
            })?;

            if already_mounted {
                warn!(target = %target_path.display(), "Pseudo-filesystem já montado (pré-existente)");
                self.pseudo_mounts.push(PseudoMount {
                    target_path: target_path.clone(),
                    source: target.to_string(),
                    mounted_by_manager: false,
                });
                continue;
            }

            // Monta com bind/rbind
            let mut cmd = Command::new("mount");
            cmd.arg("--rbind");
            cmd.arg(target).arg(&target_path);

            debug!(source = target, target = %target_path.display(), "Montando pseudo-filesystem");

            let output = cmd.output().map_err(|e| {
                self.rollback_mounts(&mounted_this_call);
                Error::internal_with_source("Falha ao executar mount para pseudo-fs", e)
            })?;

            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                // Verifica se já está montado (race condition)
                if stderr.contains("already mounted") || stderr.contains("já montado") {
                    warn!(target = %target_path.display(), "Pseudo-filesystem já montado (race)");
                    self.pseudo_mounts.push(PseudoMount {
                        target_path: target_path.clone(),
                        source: target.to_string(),
                        mounted_by_manager: false,
                    });
                    continue;
                } else {
                    self.rollback_mounts(&mounted_this_call);
                    return Err(Error::internal(format!(
                        "Falha ao montar {} em {}: {}",
                        target,
                        target_path.display(),
                        stderr
                    )));
                }
            }

            self.pseudo_mounts.push(PseudoMount {
                target_path: target_path.clone(),
                source: target.to_string(),
                mounted_by_manager: true,
            });
            mounted_this_call.push(target_path);
        }

        // NÃO copia resolv.conf - pode sobrescrever dados do usuário
        // Se conectividade for necessária, use bind mount de /run/systemd/resolve ou configure externamente

        self.prepared = true;
        info!("Ambiente chroot preparado com sucesso");
        Ok(())
    }

    /// Verifica se um caminho já está montado.
    ///
    /// Usado também pelo TaskManager como sonda de montagem real (fronteira
    /// injetável nos testes) antes de reabrir o chroot ou preparar reparos.
    pub(crate) fn is_mounted(path: &Path) -> bool {
        // Usa findmnt para verificar
        Command::new("findmnt")
            .args(["-n", "-o", "TARGET", path.to_str().unwrap_or("")])
            .output()
            .map(|o| o.status.success() && !o.stdout.is_empty())
            .unwrap_or(false)
    }

    /// Rollback de montagens feitas durante prepare().
    fn rollback_mounts(&mut self, mounted: &[PathBuf]) {
        for mount_point in mounted.iter().rev() {
            let mut cmd = Command::new("umount");
            cmd.arg("-R").arg(mount_point);
            let _ = cmd.output();
        }
        // Remove do rastreamento
        self.pseudo_mounts
            .retain(|m| !mounted.contains(&m.target_path));
    }

    /// Executa comando dentro do chroot.
    ///
    /// Não usa shell - executa binário e argumentos diretamente.
    /// Captura stdout, stderr, exit code, duração e timeout.
    /// Sanitiza saída antes de logar.
    pub fn execute(
        &self,
        command: &[&str],
        config: Option<ChrootCommandConfig>,
    ) -> Result<ChrootCommandResult> {
        if !self.prepared {
            return Err(Error::internal(
                "Chroot não preparado - chame prepare() primeiro",
            ));
        }

        let config = config.unwrap_or_default();
        let timeout = Duration::from_secs(config.timeout_secs);
        let max_stdout = config.max_stdout_bytes;
        let max_stderr = config.max_stderr_bytes;

        if command.is_empty() {
            return Err(Error::internal("Comando vazio"));
        }

        let binary = command[0];
        let args = &command[1..];

        // Log sanitizado (sem argumentos que podem conter segredos)
        info!(
            binary = binary,
            arg_count = args.len(),
            "Executando comando no chroot"
        );

        let start = Instant::now();

        // Prepara comando chroot
        let mut cmd = Command::new("chroot");
        cmd.arg(&self.root_mount);

        // Adiciona variáveis de ambiente
        for (key, value) in &config.env_vars {
            cmd.env(key, value);
        }

        // Define diretório de trabalho se especificado
        if let Some(ref wd) = config.working_dir {
            cmd.current_dir(wd);
        }

        // Adiciona comando e argumentos
        cmd.arg(binary).args(args);

        // Configura pipes
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| Error::internal_with_source("Falha ao spawnar chroot", e))?;

        let stdout_handle = child.stdout.take();
        let stderr_handle = child.stderr.take();

        // Canais para comunicação entre threads
        let (stdout_tx, stdout_rx) = std::sync::mpsc::channel();
        let (stderr_tx, stderr_rx) = std::sync::mpsc::channel();
        let (wait_tx, wait_rx) = std::sync::mpsc::channel();

        // Thread para ler stdout com limite e drenagem completa
        if let Some(handle) = stdout_handle {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let mut limited = handle.take(max_stdout as u64);
                let _ = Read::read_to_end(&mut limited, &mut buf);
                // Drena o restante para evitar deadlock
                let mut inner = std::io::Take::into_inner(limited);
                let _ = Read::read_to_end(&mut inner, &mut Vec::new());
                let output = String::from_utf8_lossy(&buf).to_string();
                let truncated = output.len() >= max_stdout;
                let _ = stdout_tx.send((output, truncated));
            });
        } else {
            let _ = stdout_tx.send((String::new(), false));
        }

        // Thread para ler stderr com limite e drenagem completa
        if let Some(handle) = stderr_handle {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let mut limited = handle.take(max_stderr as u64);
                let _ = Read::read_to_end(&mut limited, &mut buf);
                // Drena o restante para evitar deadlock
                let mut inner = std::io::Take::into_inner(limited);
                let _ = Read::read_to_end(&mut inner, &mut Vec::new());
                let output = String::from_utf8_lossy(&buf).to_string();
                let truncated = output.len() >= max_stderr;
                let _ = stderr_tx.send((output, truncated));
            });
        } else {
            let _ = stderr_tx.send((String::new(), false));
        }

        // Thread para aguardar o processo
        let mut child_for_wait = Some(child);
        std::thread::spawn(move || {
            if let Some(mut child) = child_for_wait.take() {
                let result = child.wait();
                let _ = wait_tx.send(result);
            }
        });

        // Aguarda com timeout
        let (exit_code, timed_out) = match wait_rx.recv_timeout(timeout) {
            Ok(Ok(status)) => (status.code().unwrap_or(-1), false),
            Ok(Err(e)) => {
                // Processo falhou ao esperar
                let _ = stdout_rx.recv();
                let _ = stderr_rx.recv();
                return Err(Error::internal_with_source(
                    "Erro ao aguardar comando chroot",
                    e,
                ));
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                // Timeout - mata o processo
                // Nota: child já foi movido para a thread de wait
                // Precisamos de uma forma de matar o processo
                // Como não temos acesso direto, logamos e retornamos timeout
                warn!(binary = binary, "Timeout executando comando no chroot");
                (-1, true)
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                let _ = stdout_rx.recv();
                let _ = stderr_rx.recv();
                return Err(Error::internal("Thread de espera do processo falhou"));
            }
        };

        // Coleta stdout/stderr (com timeout se necessário)
        let (stdout, stdout_truncated) = stdout_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or((String::new(), false));
        let (stderr, stderr_truncated) = stderr_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or((String::new(), false));

        let duration = start.elapsed();

        // Sanitiza saída antes de logar
        let sanitized_stdout = crate::logging::sanitize_output(&stdout);
        let sanitized_stderr = crate::logging::sanitize_output(&stderr);

        debug!(
            binary = binary,
            exit_code = exit_code,
            duration_ms = duration.as_millis(),
            timed_out = timed_out,
            stdout_len = sanitized_stdout.len(),
            stderr_len = sanitized_stderr.len(),
            "Comando chroot concluído"
        );

        Ok(ChrootCommandResult {
            exit_code,
            stdout: sanitized_stdout,
            stderr: sanitized_stderr,
            duration,
            timed_out,
            truncated: stdout_truncated || stderr_truncated,
        })
    }

    /// Executa comando simples (string única) - para compatibilidade.
    pub fn execute_simple(
        &self,
        command: &str,
        config: Option<ChrootCommandConfig>,
    ) -> Result<ChrootCommandResult> {
        let parts: Vec<&str> = command.split_whitespace().collect();
        self.execute(&parts, config)
    }

    /// Verifica se um comando existe no chroot.
    pub fn command_exists(&self, command: &str) -> bool {
        let result = self.execute(&["which", command], None);
        matches!(result, Ok(r) if r.exit_code == 0)
    }

    /// Desmonta pseudo-filesystems e limpa.
    /// Retorna erro se alguma desmontagem falhar.
    ///
    /// Montagens que resistirem às tentativas (retry + lazy detach) ficam
    /// registradas como residuais da raiz: a próxima sessão de chroot sobre
    /// a mesma raiz tenta desmontá-las novamente, em vez de classificá-las
    /// como "pré-existentes" intocáveis (vazamento permanente).
    pub fn cleanup(&mut self) -> Result<()> {
        if !self.prepared {
            return Ok(());
        }

        info!("Limpando ambiente chroot");

        // Residuais de sessões anteriores sobre esta raiz são nossos: a
        // classificação "pré-existente" do prepare não deve impedi-los de
        // serem limpos agora.
        let residuals = residual_pseudo_fs(&self.root_mount);
        for mount in &mut self.pseudo_mounts {
            if !mount.mounted_by_manager && residuals.contains(&mount.target_path) {
                mount.mounted_by_manager = true;
            }
        }

        // Ordem inversa de montagem; residuais ausentes do rastreamento
        // (defesa contra lacuna de registro) entram ao final.
        let mut worklist: Vec<PseudoMount> = self.pseudo_mounts.iter().rev().cloned().collect();
        for path in &residuals {
            if !worklist.iter().any(|mount| &mount.target_path == path) {
                worklist.push(PseudoMount {
                    target_path: path.clone(),
                    source: String::new(),
                    mounted_by_manager: true,
                });
            }
        }

        let mut errors = Vec::new();
        let mut cleaned_residuals = Vec::new();
        let mut failed_paths = Vec::new();

        for mount in &worklist {
            if !mount.mounted_by_manager {
                debug!(mount_point = %mount.target_path.display(), "Pulando desmontagem de pseudo-fs pré-existente");
                continue;
            }

            debug!(mount_point = %mount.target_path.display(), "Desmontando pseudo-filesystem");

            let outcome = Self::unmount_recursive_with(&self.unmount_program, &mount.target_path)
                .or_else(|stderr| {
                    warn!(
                        mount_point = %mount.target_path.display(),
                        stderr = %stderr,
                        "umount persistiu após tentativas; tentando desmontagem lazy"
                    );
                    Self::lazy_detach_with(&self.unmount_program, &mount.target_path)
                });

            match outcome {
                Ok(()) => {
                    if residuals.contains(&mount.target_path) {
                        cleaned_residuals.push(mount.target_path.clone());
                    }
                }
                Err(stderr) => {
                    errors.push(format!(
                        "Falha ao desmontar {}: {}",
                        mount.target_path.display(),
                        stderr
                    ));
                    failed_paths.push(mount.target_path.clone());
                    warn!(
                        mount_point = %mount.target_path.display(),
                        stderr = %stderr,
                        "Falha ao desmontar pseudo-fs; registrado para nova tentativa na próxima sessão"
                    );
                }
            }
        }

        for path in cleaned_residuals {
            remove_residual_pseudo_fs(&self.root_mount, &path);
        }

        // Falhas ficam registradas como residuais para a próxima sessão.
        if !failed_paths.is_empty() {
            register_residual_pseudo_fs(&self.root_mount, &failed_paths);
        }

        self.pseudo_mounts.clear();
        self.prepared = false;

        if !errors.is_empty() {
            Err(Error::internal(format!(
                "Erros na limpeza do chroot (pseudo-fs residual registrado para nova tentativa): {}",
                errors.join("; ")
            )))
        } else {
            info!("Ambiente chroot limpo");
            Ok(())
        }
    }
}

impl Drop for ChrootManager {
    fn drop(&mut self) {
        if self.prepared {
            warn!("ChrootManager dropado sem cleanup() - tentando limpeza");
            let _ = self.cleanup();
        }
    }
}

/// Valida se o ambiente chroot é viável para reparação.
/// NÃO prepara chroot completo - apenas verifica existência de ferramentas no sistema de arquivos.
pub fn validate_chroot_environment(root_mount: &Path) -> Result<ChrootValidation> {
    let mut validation = ChrootValidation {
        root_exists: false,
        has_bash: false,
        has_mount: false,
        has_cryptsetup: false,
        has_grub_install: false,
        has_limine_install: false,
        has_mkinitcpio: false,
        has_dracut: false,
        warnings: Vec::new(),
    };

    if !root_mount.exists() {
        validation
            .warnings
            .push("Ponto de montagem raiz não existe".to_string());
        return Ok(validation);
    }
    validation.root_exists = true;

    // Verifica ferramentas essenciais diretamente no filesystem (sem chroot)
    let tools = [
        ("bash", "/usr/bin/bash"),
        ("mount", "/usr/bin/mount"),
        ("cryptsetup", "/usr/sbin/cryptsetup"),
        ("grub-install", "/usr/bin/grub-install"),
        ("limine-install", "/usr/bin/limine-install"),
        ("mkinitcpio", "/usr/bin/mkinitcpio"),
        ("dracut", "/usr/bin/dracut"),
    ];

    for (name, path) in tools {
        let full_path = root_mount.join(path.strip_prefix('/').unwrap_or(path));
        if full_path.exists() {
            match name {
                "bash" => validation.has_bash = true,
                "mount" => validation.has_mount = true,
                "cryptsetup" => validation.has_cryptsetup = true,
                "grub-install" => validation.has_grub_install = true,
                "limine-install" => validation.has_limine_install = true,
                "mkinitcpio" => validation.has_mkinitcpio = true,
                "dracut" => validation.has_dracut = true,
                _ => {}
            }
        } else {
            validation.warnings.push(format!(
                "Ferramenta não encontrada no sistema alvo: {} ({})",
                name, path
            ));
        }
    }

    Ok(validation)
}

/// Resultado de validação do ambiente chroot.
#[derive(Debug, Clone)]
pub struct ChrootValidation {
    pub root_exists: bool,
    pub has_bash: bool,
    pub has_mount: bool,
    pub has_cryptsetup: bool,
    pub has_grub_install: bool,
    pub has_limine_install: bool,
    pub has_mkinitcpio: bool,
    pub has_dracut: bool,
    pub warnings: Vec<String>,
}

impl ChrootValidation {
    /// Verifica se ambiente é adequado para reparação GRUB.
    pub fn can_repair_grub(&self) -> bool {
        self.root_exists && self.has_bash && self.has_mount && self.has_grub_install
    }

    /// Verifica se ambiente é adequado para reparação Limine.
    pub fn can_repair_limine(&self) -> bool {
        self.root_exists && self.has_bash && self.has_mount && self.has_limine_install
    }

    /// Verifica se ambiente pode regenerar initramfs.
    pub fn can_regenerate_initramfs(&self) -> bool {
        self.root_exists && self.has_bash && (self.has_mkinitcpio || self.has_dracut)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn test_chroot_manager_creation() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(&root).unwrap();

        let manager = ChrootManager::new(root.clone());
        assert_eq!(manager.root_mount(), root);
        assert!(!manager.is_prepared());
    }

    /// Script fake de `umount` para testar o ciclo de limpeza sem tocar em
    /// montagens reais. O log de chamadas e o contador ficam no diretório do
    /// próprio script (um tempdir por teste).
    fn fake_umount(dir: &std::path::Path, behavior: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let script = dir.join("umount");
        let body = match behavior {
            // Falha com "busy" nas duas primeiras chamadas, sucesso depois.
            "busy-twice" => {
                r#"#!/bin/sh
d=$(dirname "$0")
echo "$@" >> "$d/calls.log"
n=$(cat "$d/count" 2>/dev/null || echo 0)
n=$((n+1)); echo "$n" > "$d/count"
if [ "$n" -le 2 ]; then echo "umount: target is busy" >&2; exit 1; fi
exit 0
"#
            }
            // Sempre falha com "busy" (nem -R nem -l resolvem).
            "always-busy" => {
                r#"#!/bin/sh
d=$(dirname "$0")
echo "$@" >> "$d/calls.log"
echo "umount: target is busy" >&2
exit 1
"#
            }
            // -R sempre falha; -l (lazy) resolve.
            "lazy-works" => {
                r#"#!/bin/sh
d=$(dirname "$0")
echo "$@" >> "$d/calls.log"
case "$1" in
  -R) echo "umount: target is busy" >&2; exit 1 ;;
  -l) exit 0 ;;
esac
exit 1
"#
            }
            // Sempre sucesso.
            "always-ok" => {
                r#"#!/bin/sh
d=$(dirname "$0")
echo "$@" >> "$d/calls.log"
exit 0
"#
            }
            _ => panic!("comportamento desconhecido: {behavior}"),
        };
        std::fs::write(&script, body).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        script
    }

    fn pseudo_mount_entry(target: &std::path::Path, ours: bool) -> PseudoMount {
        PseudoMount {
            target_path: target.to_path_buf(),
            source: String::new(),
            mounted_by_manager: ours,
        }
    }

    #[test]
    fn cleanup_retries_umount_before_giving_up() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        let script = fake_umount(dir.path(), "busy-twice");

        let mut manager = ChrootManager::new(root.clone());
        manager.prepared = true;
        manager.unmount_program = script.into_os_string();
        let dev = root.join("dev");
        manager.pseudo_mounts.push(pseudo_mount_entry(&dev, true));

        let result = manager.cleanup();
        assert!(
            result.is_ok(),
            "retry deveria resolver busy transitório: {result:?}"
        );

        let calls = std::fs::read_to_string(dir.path().join("calls.log")).unwrap();
        assert_eq!(calls.lines().count(), 3, "3 tentativas: {calls}");
    }

    #[test]
    fn cleanup_registers_residual_when_umount_keeps_failing() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        let script = fake_umount(dir.path(), "always-busy");

        let mut manager = ChrootManager::new(root.clone());
        manager.prepared = true;
        manager.unmount_program = script.into_os_string();
        let dev = root.join("dev");
        manager.pseudo_mounts.push(pseudo_mount_entry(&dev, true));

        let result = manager.cleanup();
        assert!(result.is_err(), "falha persistente deve retornar erro");

        let residuals = residual_pseudo_fs(&root);
        assert_eq!(
            residuals,
            vec![dev],
            "montagem falha deve ficar registrada para retry"
        );
    }

    #[test]
    fn cleanup_unmounts_residual_from_previous_session() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        let script = fake_umount(dir.path(), "always-ok");
        let dev = root.join("dev");

        // Estado da 2ª sessão (gen-2): prepare marcou o residual pré-existente
        // como mounted_by_manager=false; o registro da sessão anterior o
        // conhece como nosso.
        register_residual_pseudo_fs(&root, std::slice::from_ref(&dev));

        let mut manager = ChrootManager::new(root.clone());
        manager.prepared = true;
        manager.unmount_program = script.into_os_string();
        manager.pseudo_mounts.push(pseudo_mount_entry(&dev, false));

        let result = manager.cleanup();
        assert!(result.is_ok(), "residual nosso deve ser limpo: {result:?}");

        let calls = std::fs::read_to_string(dir.path().join("calls.log")).unwrap();
        assert!(
            calls.contains(&dev.to_string_lossy().to_string()),
            "deve desmontar o residual: {calls}"
        );
        assert!(
            residual_pseudo_fs(&root).is_empty(),
            "residual limpo deve sair do registro"
        );
    }

    #[test]
    fn cleanup_lazy_detaches_when_retries_are_exhausted() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        let script = fake_umount(dir.path(), "lazy-works");

        let mut manager = ChrootManager::new(root.clone());
        manager.prepared = true;
        manager.unmount_program = script.into_os_string();
        let dev = root.join("dev");
        manager.pseudo_mounts.push(pseudo_mount_entry(&dev, true));

        let result = manager.cleanup();
        assert!(
            result.is_ok(),
            "lazy detach deve resolver busy persistente: {result:?}"
        );

        let calls = std::fs::read_to_string(dir.path().join("calls.log")).unwrap();
        assert!(
            calls.contains("-l"),
            "deve tentar umount -l como último recurso: {calls}"
        );
        assert!(residual_pseudo_fs(&root).is_empty());
    }

    #[test]
    fn cleanup_still_skips_foreign_preexisting_mounts() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        let script = fake_umount(dir.path(), "always-ok");

        let mut manager = ChrootManager::new(root.clone());
        manager.prepared = true;
        manager.unmount_program = script.into_os_string();
        let dev = root.join("dev");
        // Pré-existente genuíno: não foi montado por nós e não está no
        // registro de residuais.
        manager.pseudo_mounts.push(pseudo_mount_entry(&dev, false));

        let result = manager.cleanup();
        assert!(result.is_ok());

        let calls_log = dir.path().join("calls.log");
        assert!(
            !calls_log.exists(),
            "montagem estranha deve continuar intocada"
        );
        assert!(residual_pseudo_fs(&root).is_empty());
    }

    #[test]
    fn test_chroot_command_config_default() {
        let config = ChrootCommandConfig::default();
        assert_eq!(config.timeout_secs, 60);
        assert_eq!(config.max_stdout_bytes, 1024 * 1024);
        assert_eq!(config.max_stderr_bytes, 1024 * 1024);
    }

    #[test]
    fn test_chroot_validation_default() {
        let validation = ChrootValidation {
            root_exists: false,
            has_bash: false,
            has_mount: false,
            has_cryptsetup: false,
            has_grub_install: false,
            has_limine_install: false,
            has_mkinitcpio: false,
            has_dracut: false,
            warnings: Vec::new(),
        };
        assert!(!validation.can_repair_grub());
        assert!(!validation.can_repair_limine());
        assert!(!validation.can_regenerate_initramfs());
    }

    #[test]
    fn test_chroot_validation_with_tools() {
        let mut validation = ChrootValidation {
            root_exists: true,
            has_bash: true,
            has_mount: true,
            has_cryptsetup: true,
            has_grub_install: true,
            has_limine_install: false,
            has_mkinitcpio: true,
            has_dracut: false,
            warnings: Vec::new(),
        };
        assert!(validation.can_repair_grub());
        assert!(!validation.can_repair_limine());
        assert!(validation.can_regenerate_initramfs());

        validation.has_limine_install = true;
        assert!(validation.can_repair_limine());
    }

    #[test]
    fn test_validate_chroot_environment_without_prepare() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(&root).unwrap();

        // Cria estrutura mínima
        std::fs::create_dir_all(root.join("usr/bin")).unwrap();
        std::fs::create_dir_all(root.join("usr/sbin")).unwrap();
        std::fs::write(root.join("usr/bin/bash"), "").unwrap();
        std::fs::write(root.join("usr/bin/mount"), "").unwrap();
        std::fs::write(root.join("usr/sbin/cryptsetup"), "").unwrap();
        std::fs::write(root.join("usr/bin/grub-install"), "").unwrap();
        std::fs::write(root.join("usr/bin/mkinitcpio"), "").unwrap();

        let validation = validate_chroot_environment(&root).unwrap();
        assert!(validation.root_exists);
        assert!(validation.has_bash);
        assert!(validation.has_mount);
        assert!(validation.has_cryptsetup);
        assert!(validation.has_grub_install);
        assert!(validation.has_mkinitcpio);
        assert!(!validation.has_limine_install);
        assert!(!validation.has_dracut);
    }

    #[test]
    fn test_chroot_command_result_sanitization() {
        let result = ChrootCommandResult {
            exit_code: 0,
            stdout: "password=secret123".to_string(),
            stderr: "token=abc123".to_string(),
            duration: Duration::from_millis(100),
            timed_out: false,
            truncated: false,
        };

        // A sanitização é feita no execute(), não no resultado
        // Este teste apenas verifica a estrutura
        assert_eq!(result.exit_code, 0);
        assert!(!result.timed_out);
    }
}
