#! ///! Mecanismo de backup, transações e rollback para operações de reparação.
//!
//! Fornece um framework genérico para planejar mudanças, criar backup,
//! executar transações validadas e restaurar em caso de falha.
//! Todas as operações usam diretórios temporários; nenhuma mutação ocorre
//! sem confirmação humana explícita.

use crate::error::{Error, Result};
use crate::logging::sanitize_output;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::ffi::CString;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use tracing::{debug, error, info, instrument, warn};

const DEFAULT_COMMAND_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_COMMAND_OUTPUT_BYTES: usize = 1024 * 1024;
const MAX_COMMAND_DRAIN_BYTES_PER_POLL: usize = 64 * 1024;
const OUTPUT_READ_CHUNK_BYTES: usize = 8192;
const HASH_READ_CHUNK_BYTES: usize = 8192;

#[cfg(test)]
type TestHookCallback = dyn Fn(&str) -> bool + 'static;

#[cfg(test)]
type TestHookSlot = Option<Box<TestHookCallback>>;

#[cfg(test)]
thread_local! {
    static TEST_HOOK: std::cell::RefCell<TestHookSlot> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
struct TestHookGuard;

#[cfg(test)]
impl Drop for TestHookGuard {
    fn drop(&mut self) {
        TEST_HOOK.with(|hook| {
            hook.borrow_mut().take();
        });
    }
}

#[cfg(test)]
fn install_test_hook<F>(hook: F) -> TestHookGuard
where
    F: Fn(&str) -> bool + 'static,
{
    TEST_HOOK.with(|current| {
        current.borrow_mut().replace(Box::new(hook));
    });
    TestHookGuard
}

#[cfg(test)]
fn run_test_hook(point: &str) {
    let handled = TEST_HOOK.with(|current| {
        let current = current.borrow();
        current.as_ref().is_some_and(|hook| hook(point))
    });
    if handled {
        TEST_HOOK.with(|current| {
            current.borrow_mut().take();
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileIdentity {
    device: u64,
    inode: u64,
}

impl FileIdentity {
    fn from_metadata(metadata: &fs::Metadata) -> Self {
        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
        }
    }
}

/// Diretório aberto por descritor, navigado somente por `openat` com
/// `O_NOFOLLOW`.
///
/// Manter o descritor como referência impede que a troca posterior do nome do
/// diretório redirecione uma operação para outro local do filesystem.
#[derive(Debug)]
struct DirectoryHandle {
    file: fs::File,
}

impl DirectoryHandle {
    fn open_absolute(path: &Path, create: bool) -> Result<Self> {
        let absolute = absolute_path_without_parent(path)?;
        let mut current = Self::open_root()?;
        for component in absolute.components() {
            let std::path::Component::Normal(name) = component else {
                continue;
            };
            if create {
                current.create_child_dir(name)?;
            }
            current = current.open_child_dir(name)?;
        }
        Ok(current)
    }

    fn open_root() -> Result<Self> {
        let path = CString::new("/")
            .map_err(|_| Error::internal("Caminho raiz contém byte NUL".to_string()))?;
        let descriptor = unsafe {
            libc::open(
                path.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
            )
        };
        if descriptor < 0 {
            return Err(Error::io(
                "Falha ao abrir diretório raiz",
                PathBuf::from("/"),
                std::io::Error::last_os_error(),
            ));
        }
        Ok(Self {
            file: unsafe { fs::File::from_raw_fd(descriptor) },
        })
    }

    fn open_child_dir(&self, name: &std::ffi::OsStr) -> Result<Self> {
        let file = self.open_child(
            name,
            libc::O_RDONLY | libc::O_DIRECTORY,
            0,
            "Falha ao abrir diretório sem seguir symlink",
        )?;
        Ok(Self { file })
    }

    fn open_child_file(
        &self,
        name: &std::ffi::OsStr,
        flags: libc::c_int,
        mode: libc::mode_t,
    ) -> Result<fs::File> {
        self.open_child(
            name,
            flags,
            mode,
            "Falha ao abrir arquivo sem seguir symlink",
        )
    }

    fn open_child(
        &self,
        name: &std::ffi::OsStr,
        flags: libc::c_int,
        mode: libc::mode_t,
        context: &str,
    ) -> Result<fs::File> {
        let name_c = CString::new(name.as_bytes()).map_err(|_| {
            Error::invalid_state(
                "Nome de arquivo contém byte NUL".to_string(),
                Some(name.to_string_lossy().into_owned()),
            )
        })?;
        let descriptor = unsafe {
            libc::openat(
                self.file.as_raw_fd(),
                name_c.as_ptr(),
                flags | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                mode,
            )
        };
        if descriptor < 0 {
            let error = std::io::Error::last_os_error();
            if matches!(
                error.raw_os_error(),
                Some(libc::ELOOP) | Some(libc::ENOTDIR)
            ) && self
                .metadata_child(name)
                .is_ok_and(|metadata| metadata.file_type().is_symlink())
            {
                return Err(Error::invalid_state(
                    format!(
                        "Operação recusada porque o componente final é um symlink: {}",
                        name.to_string_lossy()
                    ),
                    Some(name.to_string_lossy().into_owned()),
                ));
            }
            return Err(Error::io(context, PathBuf::from(name), error));
        }
        Ok(unsafe { fs::File::from_raw_fd(descriptor) })
    }

    fn create_child_dir(&self, name: &std::ffi::OsStr) -> Result<()> {
        let name_c = CString::new(name.as_bytes()).map_err(|_| {
            Error::invalid_state(
                "Nome de diretório contém byte NUL".to_string(),
                Some(name.to_string_lossy().into_owned()),
            )
        })?;
        let result =
            unsafe { libc::mkdirat(self.file.as_raw_fd(), name_c.as_ptr(), libc::S_IRWXU) };
        if result < 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() != std::io::ErrorKind::AlreadyExists {
                return Err(Error::io(
                    "Falha ao criar diretório privado",
                    PathBuf::from(name),
                    error,
                ));
            }
        }
        Ok(())
    }

    fn metadata_child(&self, name: &std::ffi::OsStr) -> Result<fs::Metadata> {
        let file = self.open_child(
            name,
            libc::O_PATH,
            0,
            "Falha ao inspecionar entrada sem seguir symlink",
        )?;
        file.metadata().map_err(|error| {
            Error::io(
                "Falha ao inspecionar entrada abierta",
                PathBuf::from(name),
                error,
            )
        })
    }

    fn read_link_child(&self, name: &std::ffi::OsStr) -> Result<PathBuf> {
        let name_c = CString::new(name.as_bytes()).map_err(|_| {
            Error::invalid_state(
                "Nome de symlink contém byte NUL".to_string(),
                Some(name.to_string_lossy().into_owned()),
            )
        })?;
        let mut buffer = vec![0_u8; 256];
        loop {
            let length = unsafe {
                libc::readlinkat(
                    self.file.as_raw_fd(),
                    name_c.as_ptr(),
                    buffer.as_mut_ptr().cast(),
                    buffer.len(),
                )
            };
            if length < 0 {
                return Err(Error::io(
                    "Falha ao ler destino do symlink",
                    PathBuf::from(name),
                    std::io::Error::last_os_error(),
                ));
            }
            let length = length as usize;
            if length < buffer.len() {
                buffer.truncate(length);
                return Ok(PathBuf::from(std::ffi::OsString::from_vec(buffer)));
            }
            buffer.resize(buffer.len().saturating_mul(2), 0);
        }
    }

    fn rename_child(&self, from: &std::ffi::OsStr, to: &std::ffi::OsStr) -> Result<()> {
        let from_c = CString::new(from.as_bytes()).map_err(|_| {
            Error::invalid_state(
                "Nome de origem contém byte NUL".to_string(),
                Some(from.to_string_lossy().into_owned()),
            )
        })?;
        let to_c = CString::new(to.as_bytes()).map_err(|_| {
            Error::invalid_state(
                "Nome de destino contém byte NUL".to_string(),
                Some(to.to_string_lossy().into_owned()),
            )
        })?;
        let result = unsafe {
            libc::renameat(
                self.file.as_raw_fd(),
                from_c.as_ptr(),
                self.file.as_raw_fd(),
                to_c.as_ptr(),
            )
        };
        if result < 0 {
            return Err(Error::io(
                "Falha ao publicar arquivo por descritor",
                PathBuf::from(to),
                std::io::Error::last_os_error(),
            ));
        }
        Ok(())
    }

    fn remove_child(&self, name: &std::ffi::OsStr) -> Result<()> {
        let metadata = self.metadata_child(name)?;
        let name_c = CString::new(name.as_bytes()).map_err(|_| {
            Error::invalid_state(
                "Nome de entrada contém byte NUL".to_string(),
                Some(name.to_string_lossy().into_owned()),
            )
        })?;
        let flags = if metadata.is_dir() && !metadata.file_type().is_symlink() {
            libc::AT_REMOVEDIR
        } else {
            0
        };
        let result = unsafe { libc::unlinkat(self.file.as_raw_fd(), name_c.as_ptr(), flags) };
        if result < 0 {
            return Err(Error::io(
                "Falha ao remover entrada por descritor",
                PathBuf::from(name),
                std::io::Error::last_os_error(),
            ));
        }
        Ok(())
    }

    fn symlink_child(&self, target: &Path, name: &std::ffi::OsStr) -> Result<()> {
        let target_c = CString::new(target.as_os_str().as_bytes()).map_err(|_| {
            Error::invalid_state(
                "Destino de symlink contém byte NUL".to_string(),
                Some(target.display().to_string()),
            )
        })?;
        let name_c = CString::new(name.as_bytes()).map_err(|_| {
            Error::invalid_state(
                "Nome de symlink contém byte NUL".to_string(),
                Some(name.to_string_lossy().into_owned()),
            )
        })?;
        let result =
            unsafe { libc::symlinkat(target_c.as_ptr(), self.file.as_raw_fd(), name_c.as_ptr()) };
        if result < 0 {
            return Err(Error::io(
                "Falha ao criar symlink por descritor",
                PathBuf::from(name),
                std::io::Error::last_os_error(),
            ));
        }
        Ok(())
    }

    fn identity(&self) -> Result<FileIdentity> {
        let metadata = self.file.metadata().map_err(|error| {
            Error::io(
                "Falha ao inspecionar diretório aberto",
                PathBuf::from("/proc/self/fd"),
                error,
            )
        })?;
        Ok(FileIdentity::from_metadata(&metadata))
    }
}

#[derive(Debug, Clone)]
pub struct AuthorizedRoot {
    path: PathBuf,
    identity: FileIdentity,
}

impl AuthorizedRoot {
    fn open(&self) -> Result<DirectoryHandle> {
        let directory = DirectoryHandle::open_absolute(&self.path, false)?;
        if directory.identity()? != self.identity {
            return Err(Error::invalid_state(
                format!(
                    "A identidade da raiz autorizada foi substituída: {}",
                    self.path.display()
                ),
                Some(self.path.display().to_string()),
            ));
        }
        Ok(directory)
    }
}

fn prepare_authorized_roots(roots: &[PathBuf]) -> Result<Vec<AuthorizedRoot>> {
    canonical_authorized_roots(roots)?
        .into_iter()
        .map(|path| {
            let directory = DirectoryHandle::open_absolute(&path, false)?;
            Ok(AuthorizedRoot {
                identity: directory.identity()?,
                path,
            })
        })
        .collect()
}

struct PathUnderRoot {
    root: AuthorizedRoot,
    relative: PathBuf,
}

impl PathUnderRoot {
    fn new(path: &Path, roots: &[AuthorizedRoot]) -> Result<Self> {
        ensure_absolute_without_parent(path, "caminho afetado")?;
        let root = roots
            .iter()
            .filter(|root| path.starts_with(&root.path))
            .max_by_key(|root| root.path.components().count())
            .ok_or_else(|| {
                Error::invalid_state(
                    format!(
                        "O caminho {} está fora das raízes autorizadas",
                        path.display()
                    ),
                    Some("Selecionar uma instalação autorizada".to_string()),
                )
            })?;
        let relative = path.strip_prefix(&root.path).map_err(|_| {
            Error::invalid_state(
                format!(
                    "O caminho {} está fora das raízes autorizadas",
                    path.display()
                ),
                Some("Selecionar uma instalação autorizada".to_string()),
            )
        })?;
        if relative.as_os_str().is_empty()
            || relative
                .components()
                .any(|component| !matches!(component, std::path::Component::Normal(_)))
        {
            return Err(Error::invalid_state(
                format!(
                    "O caminho {} não identifica uma entrada abaixo da raiz autorizada",
                    path.display()
                ),
                Some("Selecionar um arquivo ou diretório abaixo da raiz".to_string()),
            ));
        }
        Ok(Self {
            root: root.clone(),
            relative: relative.to_path_buf(),
        })
    }

    fn target(&self, create: bool) -> Result<Option<AuthorizedTarget>> {
        let parent = self.relative.parent().unwrap_or_else(|| Path::new(""));
        let mut directory = self.root.open()?;
        for component in parent.components() {
            let std::path::Component::Normal(name) = component else {
                continue;
            };
            if create {
                directory.create_child_dir(name)?;
            }
            match directory.open_child_dir(name) {
                Ok(child) => directory = child,
                Err(error) if !create && error_is_not_found(&error) => return Ok(None),
                Err(error) => return Err(error),
            }
        }
        let name = self.relative.file_name().ok_or_else(|| {
            Error::invalid_state(
                "Caminho autorizado sem nome final".to_string(),
                Some(self.relative.display().to_string()),
            )
        })?;
        Ok(Some(AuthorizedTarget {
            parent: directory,
            name: name.to_os_string(),
            relative: self.relative.clone(),
        }))
    }
}

struct AuthorizedTarget {
    parent: DirectoryHandle,
    name: std::ffi::OsString,
    relative: PathBuf,
}

impl AuthorizedTarget {
    fn metadata(&self) -> Result<Option<fs::Metadata>> {
        match self.parent.metadata_child(&self.name) {
            Ok(metadata) => Ok(Some(metadata)),
            Err(error) if error_is_not_found(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn open_regular(&self) -> Result<fs::File> {
        let file = self.parent.open_child_file(&self.name, libc::O_RDONLY, 0)?;
        let metadata = file.metadata().map_err(|error| {
            Error::io(
                "Falha ao inspecionar arquivo autorizado aberto",
                self.relative.clone(),
                error,
            )
        })?;
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            return Err(Error::invalid_state(
                format!(
                    "O caminho autorizado não é um arquivo regular: {}",
                    self.relative.display()
                ),
                Some(self.relative.display().to_string()),
            ));
        }
        Ok(file)
    }

    fn open_regular_matching(&self, expected: FileIdentity) -> Result<fs::File> {
        let file = self.open_regular()?;
        let metadata = file.metadata().map_err(|error| {
            Error::io(
                "Falha ao inspecionar arquivo autorizado aberto",
                self.relative.clone(),
                error,
            )
        })?;
        if FileIdentity::from_metadata(&metadata) != expected {
            return Err(self.identity_changed_error());
        }
        Ok(file)
    }

    fn ensure_identity(&self, expected: FileIdentity) -> Result<()> {
        let metadata = self.metadata()?.ok_or_else(|| {
            Error::invalid_state(
                format!(
                    "O caminho autorizado desapareceu durante a operação: {}",
                    self.relative.display()
                ),
                Some(self.relative.display().to_string()),
            )
        })?;
        if FileIdentity::from_metadata(&metadata) != expected {
            return Err(self.identity_changed_error());
        }
        Ok(())
    }

    fn identity_changed_error(&self) -> Error {
        Error::invalid_state(
            format!(
                "A identidade do caminho autorizado foi substituída: {}",
                self.relative.display()
            ),
            Some(self.relative.display().to_string()),
        )
    }

    fn read_link(&self) -> Result<PathBuf> {
        self.parent.read_link_child(&self.name)
    }
}

fn open_parent_under(
    root: &DirectoryHandle,
    relative: &Path,
    create: bool,
) -> Result<(DirectoryHandle, std::ffi::OsString)> {
    let parent = relative.parent().unwrap_or_else(|| Path::new(""));
    let mut directory = root.open_child_dir(std::ffi::OsStr::new("files"))?;
    for component in parent.components().skip(1) {
        let std::path::Component::Normal(name) = component else {
            continue;
        };
        if create {
            directory.create_child_dir(name)?;
        }
        directory = directory.open_child_dir(name)?;
    }
    let name = relative.file_name().ok_or_else(|| {
        Error::invalid_state(
            "Caminho de backup sem nome final".to_string(),
            Some(relative.display().to_string()),
        )
    })?;
    Ok((directory, name.to_os_string()))
}

/// Persistent exclusive lock for transaction roots.
///
/// Guarantees that only one process/handle can operate on a transaction at a time.
/// The lock file is created atomically with O_CREAT | O_EXCL so that concurrent
/// attempts fail immediately. The lock metadata (session_id, pid, timestamp) is
/// written to the file so that after a crash the new process can detect and handle
/// a stale lock. The lock is released on operation completion, failure, or explicit
/// force-unlock.
#[derive(Debug)]
struct TransactionLock {
    lock_path: PathBuf,
    session_id: String,
    acquired: bool,
}

impl TransactionLock {
    fn try_acquire(lock_path: &Path, session_id: &str) -> Result<Self> {
        // Create lock file atomically; O_EXCL ensures only one process succeeds.
        let lock_path_c = CString::new(lock_path.as_os_str().as_encoded_bytes())
            .map_err(|_| Error::internal("Caminho do lock contém byte NUL".to_string()))?;
        let fd = unsafe {
            libc::openat(
                libc::AT_FDCWD,
                lock_path_c.as_ptr(),
                libc::O_CREAT | libc::O_EXCL | libc::O_RDWR | libc::O_CLOEXEC,
                0o600,
            )
        };
        if fd < 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::EEXIST) {
                // Try to validate existing lock - if it's stale, we can take it over
                if let Ok(existing) = fs::read_to_string(lock_path) {
                    let mut lines = existing.lines();
                    let lock_session_id = lines.next().unwrap_or("");
                    let lock_pid_str = lines.next().unwrap_or("");
                    let _lock_timestamp_str = lines.next().unwrap_or("");

                    if lock_session_id != session_id {
                        // Different session - check if process is still alive
                        if let Ok(pid) = lock_pid_str.parse::<u32>() {
                            // Check if process exists by sending signal 0
                            let exists = unsafe { libc::kill(pid as libc::pid_t, 0) == 0 };
                            if !exists {
                                // Stale lock - remove and retry
                                let _ = fs::remove_file(lock_path);
                                return Self::try_acquire(lock_path, session_id);
                            }
                        }
                    }
                }
                return Err(Error::invalid_state(
                    format!(
                        "Já existe uma operação de recuperação em andamento para a sessão {}",
                        session_id
                    ),
                    Some(lock_path.display().to_string()),
                ));
            }
            return Err(Error::io(
                "Falha ao tentar criar lock de transação",
                lock_path.to_path_buf(),
                error,
            ));
        }
        let mut guard = unsafe { fs::File::from_raw_fd(fd) };
        // Write lock metadata: session_id || pid || timestamp
        let metadata_content = format!(
            "{}\n{}\n{}\n",
            session_id,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
        );
        guard
            .write_all(metadata_content.as_bytes())
            .map_err(|error| {
                Error::io(
                    "Falha ao escrever metadata no lock de transação",
                    lock_path.to_path_buf(),
                    error,
                )
            })?;
        guard.sync_all().map_err(|error| {
            Error::io(
                "Falha ao sincronizar lock de transação",
                lock_path.to_path_buf(),
                error,
            )
        })?;
        Ok(TransactionLock {
            lock_path: lock_path.to_path_buf(),
            session_id: session_id.to_string(),
            acquired: true,
        })
    }

    fn validate(&self) -> Result<()> {
        // Lock file must exist and be readable
        if !self.lock_path.exists() {
            return Err(Error::invalid_state(
                "Lock de transação expirado ou removido".to_string(),
                Some(self.lock_path.display().to_string()),
            ));
        }
        // Read metadata and verify session_id
        let content = fs::read_to_string(&self.lock_path).map_err(|error| {
            Error::io(
                "Falha ao ler metadata do lock de transação",
                self.lock_path.clone(),
                error,
            )
        })?;
        let mut lines = content.lines();
        let lock_session_id = lines.next().ok_or_else(|| {
            Error::invalid_state(
                "Metadata do lock de transação corrompida".to_string(),
                Some(self.lock_path.display().to_string()),
            )
        })?;
        if lock_session_id != self.session_id {
            return Err(Error::invalid_state(
                format!(
                    "Lock de transação pertence a outra sessão: esperado {}, recebido {}",
                    self.session_id, lock_session_id
                ),
                Some(self.lock_path.display().to_string()),
            ));
        }
        Ok(())
    }

    fn release(&self) -> Result<()> {
        // Remove lock file; ignore error if already gone (best-effort)
        let _ = fs::remove_file(&self.lock_path);
        Ok(())
    }
}

impl Drop for TransactionLock {
    fn drop(&mut self) {
        if self.acquired {
            let _ = self.release();
        }
    }
}

fn error_is_not_found(error: &Error) -> bool {
    matches!(
        error,
        Error::Io { source, .. } if source.kind() == std::io::ErrorKind::NotFound
    )
}

fn absolute_path_without_parent(path: &Path) -> Result<PathBuf> {
    let base = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| Error::io("Falha ao obter diretório atual", path.into(), error))?
            .join(path)
    };
    let mut normalized = PathBuf::new();
    for component in base.components() {
        match component {
            std::path::Component::RootDir => normalized.push(Path::new("/")),
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            std::path::Component::Normal(name) => normalized.push(name),
            std::path::Component::Prefix(_) => {
                return Err(Error::invalid_state(
                    "Prefixo de caminho não suportado".to_string(),
                    Some(path.display().to_string()),
                ));
            }
        }
    }
    Ok(normalized)
}

/// Versão do formato persistido de backup e journal.
pub const BACKUP_FORMAT_VERSION: u32 = 2;

/// Versão do formato persistido do estado de recuperação.
pub const RECOVERY_STATE_VERSION: u32 = 1;

/// Estados possíveis de uma transação.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum TransactionState {
    Planned,
    PreflightPassed,
    BackedUp,
    AwaitingConfirmation,
    Applying,
    Validating,
    Committed,
    RollingBack,
    RolledBack,
    Failed,
}

/// Diálogo de confirmação para operações mutáveis.
#[derive(Debug, Clone)]
pub struct ConfirmationDialog {
    pub confirmed: Option<bool>,
    pub message: String,
    pub plan: RepairPlan,
    pub fingerprint: u64,
}

/// Rollback result.
#[derive(Debug, Clone)]
pub struct RollbackResult {
    pub success: bool,
    pub restored_paths: Vec<PathBuf>,
    pub failed_paths: Vec<(PathBuf, String)>,
    pub failures: Vec<String>,
    pub warnings: Vec<String>,
    pub original_error: Option<String>,
}

/// Evento registrado no journal de transação.
#[derive(Debug, Clone)]
pub struct TransactionEvent {
    pub event_type: TransactionEventType,
    pub timestamp: std::time::SystemTime,
    pub message: String,
}

/// Tipo de evento no journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransactionEventType {
    PlanCreated,
    PreflightChecked,
    BackupCreated,
    ConfirmationRequested,
    ConfirmationGiven,
    StepStarted,
    StepApplied,
    StepValidationFailed,
    RollbackStarted,
    RecoveryResumed,
    TransactionCommitted,
    TransactionRolledBack,
    TransactionFailed,
}

/// Uma etapa individual em um plano de reparo.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RepairStep {
    pub id: String,
    pub description: String,
    pub affected_paths: Vec<PathBuf>,
    pub commands: Vec<Vec<String>>,
    pub precondition: Option<Precondition>,
    pub risk_level: RiskLevel,
    pub rollback: Option<RollbackInstruction>,
    pub validation: Option<StepValidation>,
}

/// Nível de risco associado a uma etapa.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RiskLevel {
    Low,
    Medium,
    High,
}

/// Requisito verificável usado no preflight e na validação posterior.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PreflightRequirement {
    PathExists { path: PathBuf },
    PathAbsent { path: PathBuf },
    CommandExists { command: String },
    MountPoint { path: PathBuf },
    WritablePath { path: PathBuf },
    FreeSpace { path: PathBuf, minimum_bytes: u64 },
}

/// Pré-condição que deve ser satisfeita antes de executar uma etapa.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Precondition {
    pub description: String,
    pub requirements: Vec<PreflightRequirement>,
}

/// Verificações que confirmam o resultado esperado de uma etapa.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StepValidation {
    pub description: String,
    pub requirements: Vec<PreflightRequirement>,
}

/// Instruções para reverter uma etapa específica.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RollbackInstruction {
    pub description: String,
    pub restore_paths: Vec<PathBuf>,
    pub commands: Vec<Vec<String>>,
}

/// Resultado da execução de um comando dentro de uma etapa.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepCommandResult {
    pub command: Vec<String>,
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub failed: bool,
    pub error_message: Option<String>,
}

/// Dono original do arquivo, quando disponível no sistema de arquivos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileOwner {
    pub uid: u32,
    pub gid: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackupEntryKind {
    File,
    Directory,
    Symlink,
}

/// Estado observável de um caminho afetado pela transação.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PathState {
    Missing,
    File {
        hash: String,
        size: u64,
        mode: u32,
        owner: Option<FileOwner>,
    },
    Directory {
        mode: u32,
        owner: Option<FileOwner>,
    },
    Symlink {
        target: PathBuf,
    },
}

/// Registro de arquivo de backup com metadados e caminho de restauração.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupFileRecord {
    /// Checksum estável do arquivo original, se for um arquivo.
    ///
    /// O checksum detecta corrupção acidental; a raiz privada do backup é a
    /// fronteira de confiança contra adulteração deliberada.
    pub hash: Option<String>,
    /// Tamanho do arquivo em bytes.
    pub size: u64,
    /// Permissões do arquivo no formato octal (ex: "644").
    pub perms: String,
    /// Proprietário original do arquivo.
    pub owner: Option<FileOwner>,
    #[serde(with = "optional_system_time")]
    pub mtime: Option<std::time::SystemTime>,
    #[serde(with = "optional_system_time")]
    pub atime: Option<std::time::SystemTime>,
    pub kind: BackupEntryKind,
    pub link_target: Option<PathBuf>,
    /// Caminho **relativo** ao diretório de backup onde o arquivo foi armazenado.
    /// Nunca é absoluto, portanto `backup_dir.join(backup_relative_path)` sempre
    /// permanece dentro de `backup_dir`.
    pub backup_relative_path: PathBuf,
    /// `true` se o caminho já existia antes da transação (há backup do conteúdo).
    /// `false` se o caminho não existia antes: o arquivo foi criado durante o
    /// reparo e deve ser **removido** durante o rollback.
    pub existed_before: bool,
    /// Último estado do caminho observado pela transação.
    #[serde(default)]
    pub last_observed_state: Option<PathState>,
}

mod optional_system_time {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::time::SystemTime;

    pub fn serialize<S>(time: &Option<SystemTime>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let timestamp = time.map(|value| chrono::DateTime::<chrono::Utc>::from(value).to_rfc3339());
        timestamp.serialize(serializer)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Option<SystemTime>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let timestamp = Option::<String>::deserialize(deserializer)?;
        timestamp
            .map(|value| {
                chrono::DateTime::parse_from_rfc3339(&value)
                    .map(|value| value.to_utc().into())
                    .map_err(serde::de::Error::custom)
            })
            .transpose()
    }
}

/// Manifest de backup com metadados para restauração.
#[derive(Debug, Clone)]
pub struct BackupManifest {
    pub session_id: String,
    pub timestamp: std::time::SystemTime,
    pub backup_dir: PathBuf,
    pub files: HashMap<PathBuf, BackupFileRecord>,
    pub notes: String,
}

#[derive(Debug, Clone)]
pub struct BackupInfo {
    pub path: PathBuf,
    pub created_at: std::time::SystemTime,
    pub in_progress: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct BackupRetentionPolicy {
    pub max_age_days: u32,
    pub max_backups: usize,
}

impl BackupRetentionPolicy {
    /// Calcula candidatos concluídos para expurgo; não remove arquivos.
    pub fn candidates_to_remove(
        &self,
        backups: &[BackupInfo],
        now: std::time::SystemTime,
    ) -> Vec<PathBuf> {
        let mut completed = backups
            .iter()
            .filter(|backup| !backup.in_progress)
            .collect::<Vec<_>>();
        completed.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| left.path.cmp(&right.path))
        });

        let max_age = Duration::from_secs(u64::from(self.max_age_days) * 24 * 60 * 60);
        completed
            .into_iter()
            .enumerate()
            .filter_map(|(index, backup)| {
                let expired = now
                    .duration_since(backup.created_at)
                    .is_ok_and(|age| age > max_age);
                (expired || index >= self.max_backups).then(|| backup.path.clone())
            })
            .collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalRecord {
    #[serde(default)]
    pub format_version: u32,
    pub sequence: u64,
    pub session_id: String,
    pub event_type: TransactionEventType,
    pub state: TransactionState,
    pub timestamp: String,
    pub message: String,
    pub applied_step_ids: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RecoveryPhase {
    Applying,
    RollingBack,
    RolledBack,
    Failed,
    Committed,
}

impl RecoveryPhase {
    fn transaction_state(self) -> TransactionState {
        match self {
            Self::Applying => TransactionState::Applying,
            Self::RollingBack => TransactionState::RollingBack,
            Self::RolledBack => TransactionState::RolledBack,
            Self::Failed => TransactionState::Failed,
            Self::Committed => TransactionState::Committed,
        }
    }

    fn is_terminal(self) -> bool {
        matches!(self, Self::RolledBack | Self::Failed | Self::Committed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct PersistedRecoveryState {
    format_version: u32,
    session_id: String,
    phase: RecoveryPhase,
    applied_step_ids: Vec<String>,
    updated_at: String,
}

#[derive(Debug, Clone)]
pub struct RecoveredTransaction {
    pub session_id: String,
    pub repair_plan: RepairPlan,
    pub state: TransactionState,
    pub events: Vec<JournalRecord>,
    pub applied_step_ids: Vec<String>,
    pub backup_manifest: Option<BackupManifest>,
    valid_journal_bytes: u64,
    backup_root_identity: FileIdentity,
}

#[derive(Serialize, Deserialize)]
struct PersistedManifest {
    #[serde(default)]
    format_version: u32,
    session_id: String,
    timestamp_seconds: u64,
    timestamp_nanos: u32,
    backup_dir: PathBuf,
    files: HashMap<PathBuf, BackupFileRecord>,
    notes: String,
}

fn write_atomic_json_at(
    root: &DirectoryHandle,
    file_name: &std::ffi::OsStr,
    value: &impl Serialize,
) -> Result<()> {
    let bytes = serde_json::to_vec(value)
        .map_err(|error| Error::internal(format!("Falha ao serializar transação: {error}")))?;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temporary = std::ffi::OsString::from(format!(
        ".{}.{}.{}.tmp",
        file_name.to_string_lossy(),
        std::process::id(),
        nonce
    ));
    let result = (|| {
        let mut file = root.open_child_file(
            &temporary,
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
            0o600,
        )?;
        file.write_all(&bytes)
            .and_then(|()| file.sync_all())
            .map_err(|error| {
                Error::io(
                    "Falha ao persistir arquivo temporário",
                    PathBuf::from(&temporary),
                    error,
                )
            })?;
        root.rename_child(&temporary, file_name)?;
        root.file.sync_all().map_err(|error| {
            Error::io(
                "Falha ao sincronizar diretório da transação",
                PathBuf::from(file_name),
                error,
            )
        })
    })();
    if result.is_err() {
        let _ = root.remove_child(&temporary);
    }
    result
}

fn persist_transaction_files(
    plan: &RepairPlan,
    manifest: &BackupManifest,
    transaction_root: &DirectoryHandle,
) -> Result<()> {
    write_atomic_json_at(transaction_root, std::ffi::OsStr::new("plan.json"), plan)?;
    let timestamp = manifest
        .timestamp
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|error| Error::internal(format!("Timestamp de backup inválido: {error}")))?;
    let persisted = PersistedManifest {
        format_version: BACKUP_FORMAT_VERSION,
        session_id: manifest.session_id.clone(),
        timestamp_seconds: timestamp.as_secs(),
        timestamp_nanos: timestamp.subsec_nanos(),
        backup_dir: manifest.backup_dir.clone(),
        files: manifest.files.clone(),
        notes: manifest.notes.clone(),
    };
    write_atomic_json_at(
        transaction_root,
        std::ffi::OsStr::new("manifest.json"),
        &persisted,
    )
}

fn read_regular_file_at(root: &DirectoryHandle, file_name: &std::ffi::OsStr) -> Result<Vec<u8>> {
    let mut file = root.open_child_file(file_name, libc::O_RDONLY, 0)?;
    let metadata = file.metadata().map_err(|error| {
        Error::io(
            "Falha ao inspecionar arquivo de transação",
            PathBuf::from(file_name),
            error,
        )
    })?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(Error::invalid_state(
            "Arquivo de transação não é um arquivo regular".to_string(),
            Some(file_name.to_string_lossy().into_owned()),
        ));
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|error| {
        Error::io(
            "Falha ao ler arquivo de transação",
            PathBuf::from(file_name),
            error,
        )
    })?;
    Ok(bytes)
}

/// Calcula o checksum estável FNV-1a de um bloco de bytes.
pub fn stable_hash_bytes(bytes: &[u8]) -> String {
    const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

    let mut hash = FNV_OFFSET_BASIS;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    format!("fnv1a64:{hash:016x}")
}

/// Calcula o checksum estável FNV-1a por streaming.
fn stable_hash_reader<R: Read>(mut reader: R) -> Result<String> {
    const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

    let mut hash = FNV_OFFSET_BASIS;
    let mut buffer = [0_u8; HASH_READ_CHUNK_BYTES];
    loop {
        let bytes_read = reader.read(&mut buffer).map_err(|error| {
            Error::internal_with_source("Falha ao ler dados para calcular o hash", error)
        })?;
        if bytes_read == 0 {
            break;
        }
        for byte in &buffer[..bytes_read] {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(FNV_PRIME);
        }
    }
    Ok(format!("fnv1a64:{hash:016x}"))
}

fn observe_authorized_target_state(target: &AuthorizedTarget) -> Result<PathState> {
    let Some(entry_metadata) = target.metadata()? else {
        return Ok(PathState::Missing);
    };
    let expected_identity = FileIdentity::from_metadata(&entry_metadata);
    if entry_metadata.file_type().is_symlink() {
        let link_target = target.read_link()?;
        target.ensure_identity(expected_identity)?;
        return Ok(PathState::Symlink {
            target: link_target,
        });
    }
    if entry_metadata.is_file() {
        let mut file = target.open_regular_matching(expected_identity)?;
        let metadata = file.metadata().map_err(|error| {
            Error::io(
                "Falha ao inspecionar arquivo autorizado observado",
                target.relative.clone(),
                error,
            )
        })?;
        let hash = stable_hash_reader(&mut file).map_err(|error| {
            Error::internal(format!(
                "Falha ao calcular o hash de {}: {}",
                target.relative.display(),
                error
            ))
        })?;
        target.ensure_identity(expected_identity)?;
        return Ok(PathState::File {
            hash,
            size: metadata.len(),
            mode: metadata.mode() & 0o7777,
            owner: Some(FileOwner {
                uid: metadata.uid(),
                gid: metadata.gid(),
            }),
        });
    }
    if entry_metadata.is_dir() {
        target.ensure_identity(expected_identity)?;
        return Ok(PathState::Directory {
            mode: entry_metadata.mode() & 0o7777,
            owner: Some(FileOwner {
                uid: entry_metadata.uid(),
                gid: entry_metadata.gid(),
            }),
        });
    }
    Err(Error::invalid_state(
        format!(
            "Tipo de caminho não suportado para observação: {}",
            target.relative.display()
        ),
        Some(target.relative.display().to_string()),
    ))
}

fn recorded_permission_mode(record: &BackupFileRecord) -> Result<u32> {
    u32::from_str_radix(&record.perms, 8)
        .map(|mode| mode & 0o7777)
        .map_err(|error| {
            Error::invalid_state(
                format!("Permissão original inválida no manifest: {}", error),
                Some(record.backup_relative_path.display().to_string()),
            )
        })
}

fn original_path_state(record: &BackupFileRecord) -> Result<PathState> {
    if !record.existed_before {
        return Ok(PathState::Missing);
    }

    let mode = recorded_permission_mode(record)?;
    match record.kind {
        BackupEntryKind::File => {
            let hash = record.hash.clone().ok_or_else(|| {
                Error::invalid_state(
                    "Hash original ausente no manifest".to_string(),
                    Some(record.backup_relative_path.display().to_string()),
                )
            })?;
            Ok(PathState::File {
                hash,
                size: record.size,
                mode,
                owner: record.owner,
            })
        }
        BackupEntryKind::Directory => Ok(PathState::Directory {
            mode,
            owner: record.owner,
        }),
        BackupEntryKind::Symlink => {
            let target = record.link_target.clone().ok_or_else(|| {
                Error::invalid_state(
                    "Destino original do symlink ausente no manifest".to_string(),
                    Some(record.backup_relative_path.display().to_string()),
                )
            })?;
            Ok(PathState::Symlink { target })
        }
    }
}

fn destination_matches_observed_state(
    target: &AuthorizedTarget,
    record: &BackupFileRecord,
) -> Result<bool> {
    let current = observe_authorized_target_state(target)?;

    if !record.existed_before {
        return Ok(match &record.last_observed_state {
            Some(PathState::Missing) => matches!(current, PathState::Missing),
            // O caminho foi criado durante a etapa (qualquer tipo). A
            // observação pós-comando confirma que ele existe; a restauração
            // deve prosseguir para removê-lo.
            Some(observed) => current == observed.clone(),
            None => matches!(current, PathState::Missing),
        });
    }

    if let Some(observed) = &record.last_observed_state {
        return Ok(current == observed.clone());
    }

    Ok(current == original_path_state(record)?)
}

fn destination_matches_original_state(
    target: &AuthorizedTarget,
    record: &BackupFileRecord,
) -> Result<bool> {
    Ok(observe_authorized_target_state(target)? == original_path_state(record)?)
}

fn validate_recovered_record(record: &BackupFileRecord) -> Result<()> {
    if record.existed_before {
        match record.kind {
            BackupEntryKind::File if record.hash.is_none() => {
                return Err(Error::invalid_state(
                    "Manifest de arquivo existente não contém hash restaurável".to_string(),
                    Some(record.backup_relative_path.display().to_string()),
                ));
            }
            BackupEntryKind::Symlink if record.link_target.is_none() => {
                return Err(Error::invalid_state(
                    "Manifest de symlink existente não contém destino restaurável".to_string(),
                    Some(record.backup_relative_path.display().to_string()),
                ));
            }
            _ => {}
        }
    }

    if let Some(observed) = &record.last_observed_state {
        let compatible = if !record.existed_before {
            true
        } else {
            matches!(
                (record.kind, observed),
                (BackupEntryKind::File, PathState::File { .. })
                    | (BackupEntryKind::File, PathState::Missing)
                    | (BackupEntryKind::Directory, PathState::Directory { .. })
                    | (BackupEntryKind::Directory, PathState::Missing)
                    | (BackupEntryKind::Symlink, PathState::Symlink { .. })
                    | (BackupEntryKind::Symlink, PathState::Missing)
            )
        };
        if !compatible {
            return Err(Error::invalid_state(
                "Estado observado do manifest não é restaurável para o tipo original".to_string(),
                Some(record.backup_relative_path.display().to_string()),
            ));
        }
    }

    Ok(())
}

fn copy_file_verified(
    mut source_file: fs::File,
    destination_parent: &DirectoryHandle,
    destination_name: &std::ffi::OsStr,
    expected_hash: &str,
) -> Result<()> {
    let temporary = std::ffi::OsString::from(format!(".cbr-copy-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut temporary_file = destination_parent.open_child_file(
            &temporary,
            libc::O_RDWR | libc::O_CREAT | libc::O_EXCL,
            0o600,
        )?;
        source_file.seek(SeekFrom::Start(0)).map_err(|error| {
            Error::io(
                "Falha ao reposicionar arquivo de origem",
                PathBuf::from(destination_name),
                error,
            )
        })?;
        std::io::copy(&mut source_file, &mut temporary_file).map_err(|error| {
            Error::io(
                "Falha ao copiar arquivo para backup",
                PathBuf::from(&temporary),
                error,
            )
        })?;
        #[cfg(test)]
        run_test_hook("after_backup_copy");
        temporary_file.sync_all().map_err(|error| {
            Error::io(
                "Falha ao sincronizar arquivo temporário de backup",
                PathBuf::from(&temporary),
                error,
            )
        })?;

        source_file.seek(SeekFrom::Start(0)).map_err(|error| {
            Error::io(
                "Falha ao reposicionar arquivo de origem",
                PathBuf::from(destination_name),
                error,
            )
        })?;
        temporary_file.seek(SeekFrom::Start(0)).map_err(|error| {
            Error::io(
                "Falha ao reposicionar cópia temporária",
                PathBuf::from(&temporary),
                error,
            )
        })?;
        let source_hash = stable_hash_reader(&mut source_file).map_err(|error| {
            Error::internal(format!(
                "Falha ao calcular o hash da origem {}: {}",
                destination_name.to_string_lossy(),
                error
            ))
        })?;
        let copied_hash = stable_hash_reader(&mut temporary_file).map_err(|error| {
            Error::internal(format!(
                "Falha ao calcular o hash da cópia {}: {}",
                temporary.to_string_lossy(),
                error
            ))
        })?;
        if source_hash != expected_hash || copied_hash != expected_hash {
            return Err(Error::invalid_state(
                format!(
                    "Falha de integridade ao copiar backup: hash esperado {}, origem {}, cópia {}",
                    expected_hash, source_hash, copied_hash
                ),
                Some(destination_name.to_string_lossy().into_owned()),
            ));
        }

        destination_parent.rename_child(&temporary, destination_name)?;
        destination_parent.file.sync_all().map_err(|error| {
            Error::io(
                "Falha ao sincronizar diretório do backup",
                PathBuf::from(destination_name),
                error,
            )
        })
    })();
    if result.is_err() {
        let _ = destination_parent.remove_child(&temporary);
    }
    result
}

fn verify_backup_file(
    backup_root: &DirectoryHandle,
    path: &Path,
    record: &BackupFileRecord,
) -> Result<()> {
    if !record.existed_before || record.kind != BackupEntryKind::File {
        return Ok(());
    }

    let relative_path = &record.backup_relative_path;
    if relative_path.is_absolute()
        || relative_path
            .components()
            .any(|component| !matches!(component, std::path::Component::Normal(_)))
        || relative_path.components().next()
            != Some(std::path::Component::Normal(std::ffi::OsStr::new("files")))
    {
        return Err(Error::invalid_state(
            "Caminho do backup não está confinado na raiz da transação".to_string(),
            Some(path.display().to_string()),
        ));
    }

    let (parent, name) = open_parent_under(backup_root, relative_path, false)?;
    let metadata = parent.metadata_child(&name).map_err(|error| {
        Error::invalid_state(
            format!(
                "Falha de integridade do backup: não foi possível inspecionar {}: {}",
                relative_path.display(),
                error
            ),
            Some(path.display().to_string()),
        )
    })?;
    if metadata.file_type().is_symlink() {
        return Err(Error::invalid_state(
            format!(
                "Falha deintegridade do backup: {} é um symlink",
                relative_path.display()
            ),
            Some(path.display().to_string()),
        ));
    }
    if !metadata.is_file() {
        return Err(Error::invalid_state(
            format!(
                "Falha de integridade do backup: {} não é um arquivo regular",
                relative_path.display()
            ),
            Some(path.display().to_string()),
        ));
    }

    let expected_hash = record.hash.as_ref().ok_or_else(|| {
        Error::invalid_state(
            "Falha de integridade do backup: hash ausente no manifest".to_string(),
            Some(path.display().to_string()),
        )
    })?;
    let mut backup_file = parent.open_child_file(&name, libc::O_RDONLY, 0)?;
    let actual_hash = stable_hash_reader(&mut backup_file).map_err(|error| {
        Error::invalid_state(
            format!(
                "Falha de integridade do backup: não foi possível calcular o hash de {}: {}",
                relative_path.display(),
                error
            ),
            Some(path.display().to_string()),
        )
    })?;
    if actual_hash != *expected_hash {
        return Err(Error::invalid_state(
            format!(
                "Falha de integridade do backup: hash divergente em {}",
                relative_path.display()
            ),
            Some(path.display().to_string()),
        ));
    }

    Ok(())
}

fn read_json_file_at<T: for<'de> Deserialize<'de>>(
    root: &DirectoryHandle,
    file_name: &std::ffi::OsStr,
) -> Result<T> {
    let bytes = read_regular_file_at(root, file_name)?;
    serde_json::from_slice(&bytes).map_err(|error| {
        Error::internal(format!(
            "Arquivo de transação inválido em {}: {error}",
            file_name.to_string_lossy()
        ))
    })
}

fn read_optional_json_file_at<T: for<'de> Deserialize<'de>>(
    root: &DirectoryHandle,
    file_name: &std::ffi::OsStr,
) -> Result<Option<T>> {
    match root.metadata_child(file_name) {
        Ok(_) => read_json_file_at(root, file_name).map(Some),
        Err(error) if error_is_not_found(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

fn write_recovery_state_at(root: &DirectoryHandle, state: &PersistedRecoveryState) -> Result<()> {
    if state.format_version != RECOVERY_STATE_VERSION {
        return Err(Error::invalid_state(
            format!(
                "Versão de estado de recuperação inválida: esperado {}, recebido {}",
                RECOVERY_STATE_VERSION, state.format_version
            ),
            Some("recovery-state.json".to_string()),
        ));
    }
    write_atomic_json_at(root, std::ffi::OsStr::new("recovery-state.json"), state)
}

fn read_recovery_state_at(
    root: &DirectoryHandle,
    expected_session_id: &str,
) -> Result<Option<PersistedRecoveryState>> {
    let Some(state) = read_optional_json_file_at::<PersistedRecoveryState>(
        root,
        std::ffi::OsStr::new("recovery-state.json"),
    )?
    else {
        return Ok(None);
    };
    if state.format_version != RECOVERY_STATE_VERSION {
        return Err(Error::invalid_state(
            format!(
                "Versão de estado de recuperação inválida: esperado {}, recebido {}",
                RECOVERY_STATE_VERSION, state.format_version
            ),
            Some("recovery-state.json".to_string()),
        ));
    }
    if state.session_id != expected_session_id {
        return Err(Error::invalid_state(
            "O estado de recuperação pertence a outra sessão".to_string(),
            Some("recovery-state.json".to_string()),
        ));
    }
    chrono::DateTime::parse_from_rfc3339(&state.updated_at).map_err(|error| {
        Error::invalid_state(
            format!("Timestamp de estado de recuperação inválido: {error}"),
            Some("recovery-state.json".to_string()),
        )
    })?;
    Ok(Some(state))
}

fn validate_applied_step_prefix(
    applied_step_ids: &[String],
    planned_steps: &[RepairStep],
    source: &str,
) -> Result<()> {
    if applied_step_ids.len() > planned_steps.len()
        || applied_step_ids
            .iter()
            .zip(planned_steps)
            .any(|(applied, planned)| applied != &planned.id)
    {
        return Err(Error::invalid_state(
            format!("{source} contém etapas aplicadas que não correspondem ao prefixo do plano"),
            Some(source.to_string()),
        ));
    }
    Ok(())
}

fn transaction_state_is_terminal(state: &TransactionState) -> bool {
    matches!(
        state,
        TransactionState::Committed | TransactionState::RolledBack | TransactionState::Failed
    )
}

fn reconcile_recovery_state(
    journal_state: &TransactionState,
    journal_applied_step_ids: &[String],
    marker: Option<&PersistedRecoveryState>,
    expected_session_id: &str,
    planned_steps: &[RepairStep],
) -> Result<(TransactionState, Vec<String>)> {
    validate_applied_step_prefix(journal_applied_step_ids, planned_steps, "Journal")?;

    let Some(marker) = marker else {
        return Ok((journal_state.clone(), journal_applied_step_ids.to_vec()));
    };

    if marker.session_id != expected_session_id {
        return Err(Error::invalid_state(
            "O estado de recuperação pertence a outra sessão".to_string(),
            Some("recovery-state.json".to_string()),
        ));
    }
    validate_applied_step_prefix(
        &marker.applied_step_ids,
        planned_steps,
        "Estado de recuperação",
    )?;
    if marker.applied_step_ids.len() < journal_applied_step_ids.len() {
        return Err(Error::invalid_state(
            "O escopo do estado de recuperação é menor que o escopo do journal".to_string(),
            Some("recovery-state.json".to_string()),
        ));
    }

    let marker_state = marker.phase.transaction_state();
    let journal_is_terminal = transaction_state_is_terminal(journal_state);
    let marker_is_terminal = marker.phase.is_terminal();

    if marker_is_terminal && journal_is_terminal && marker_state != *journal_state {
        return Err(Error::invalid_state(
            format!(
                "conflito entre estado terminal do journal ({journal_state:?}) e do estado de recuperação ({marker_state:?})"
            ),
            Some("recovery-state.json".to_string()),
        ));
    }

    let state = if marker_is_terminal {
        marker_state
    } else if journal_is_terminal {
        journal_state.clone()
    } else {
        marker_state
    };

    Ok((state, marker.applied_step_ids.clone()))
}

fn open_private_transaction_dir(path: &Path, create: bool) -> Result<DirectoryHandle> {
    let directory = DirectoryHandle::open_absolute(path, create)?;
    let metadata = directory.file.metadata().map_err(|error| {
        Error::io(
            "Falha ao inspecionar diretório da transação",
            path.to_path_buf(),
            error,
        )
    })?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(Error::invalid_state(
            "A raiz da transação deve ser um diretório real, não um symlink".to_string(),
            Some(path.display().to_string()),
        ));
    }
    if metadata.mode() & 0o077 != 0 {
        return Err(Error::invalid_state(
            "O diretório da transação deve ser privado (permissões 0700)".to_string(),
            Some(path.display().to_string()),
        ));
    }
    if metadata.uid() != unsafe { libc::geteuid() } {
        return Err(Error::invalid_state(
            "O diretório da transação deve pertencer ao usuário atual".to_string(),
            Some(path.display().to_string()),
        ));
    }
    Ok(directory)
}

/// Plano de reparo com múltiplas etapas.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct RepairPlan {
    pub plan_id: String,
    pub title: String,
    pub description: String,
    pub steps: Vec<RepairStep>,
    pub global_preconditions: Vec<Precondition>,
    pub authorized_roots: Vec<PathBuf>,
}

/// Estrutura principal que gerencia o ciclo de vida da transação.
#[derive(Debug)]
pub struct Transaction {
    session_id: String,
    state: TransactionState,
    repair_plan: RepairPlan,
    backup_manifest: Option<BackupManifest>,
    applied_steps: Vec<String>,
    journal: Vec<TransactionEvent>,
    /// Confirmação humana para execução de comandos mutáveis.
    /// `None` = ainda não respondida, `Some(true)` = concedida, `Some(false)` = recusada.
    confirmation: Option<bool>,
    /// Diretório raiz onde os backups desta transação são gravados.
    backup_root: PathBuf,
    command_timeout: Duration,
    approved_plan_fingerprint: Option<u64>,
    journal_sequence: u64,
    recovered_needs_rollback: bool,
    /// Resultado do rollback automático mais recente, preservado para que a
    /// causa primária e as falhas de restauração não sejam descartadas.
    last_rollback_result: Option<RollbackResult>,
    /// Identidade do diretório privado materializado durante o preflight.
    ///
    /// Uma troca da raiz por outro diretório, mesmo com uma cópia válida dos
    /// artefatos, invalida a transação em vez de redirecionar operações.
    backup_root_identity: Option<FileIdentity>,
    /// Raízes autorizadas materializadas durante o preflight, com a identidade
    /// do diretório preservada para detectar substituições posteriores.
    authorized_roots: Vec<AuthorizedRoot>,
    /// Lock exclusivo persistente para impedir recuperações concorrentes.
    ///
    /// O lock é um arquivo `.lock` na raiz privada da transação, criado
    /// atomicamente com O_CREAT | O_EXCL. Ele contém o session_id, PID e
    /// timestamp. O lock é validado ao adquirir e ao retomar; locks stale
    /// (de processos falecidos) são detectados e tratados.
    lock: Option<TransactionLock>,
}

impl Transaction {
    /// Cria uma nova transação com o plano de reparo especificado.
    ///
    /// O backup é gravado em `<temp_dir>/cachyos-boot-rescue-backup-<session_id>`.
    pub fn new(plan: RepairPlan, session_id: Option<String>) -> Self {
        let id = session_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let backup_root = std::env::temp_dir().join(format!("cachyos-boot-rescue-backup-{}", id));
        Self::build(plan, id, backup_root)
    }

    /// Cria uma nova transação usando um diretório raiz de backup explícito.
    ///
    /// Permite confine os backups a um diretório controlado (por exemplo o
    /// diretório temporário de um teste), sem artefatos fora dele.
    pub fn with_backup_root(
        plan: RepairPlan,
        session_id: Option<String>,
        backup_root: PathBuf,
    ) -> Self {
        let id = session_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        Self::build(plan, id, backup_root)
    }

    /// Configura o limite de tempo aplicado a cada comando da transação.
    pub fn with_command_timeout(mut self, timeout: Duration) -> Self {
        self.command_timeout = timeout;
        self
    }

    /// Reconstrói o estado persistido sem executar comandos ou alterar arquivos.
    pub fn recover(backup_root: impl AsRef<Path>) -> Result<RecoveredTransaction> {
        let backup_root = backup_root.as_ref();
        let root = open_private_transaction_dir(backup_root, false)?;
        let backup_root_identity = root.identity()?;
        let journal_path = backup_root.join("journal.jsonl");
        let journal_bytes = read_regular_file_at(&root, std::ffi::OsStr::new("journal.jsonl"))?;
        let plan: RepairPlan = read_json_file_at(&root, std::ffi::OsStr::new("plan.json"))?;
        let journal_lines = journal_bytes
            .split_inclusive(|byte| *byte == b'\n')
            .collect::<Vec<_>>();
        let mut events = Vec::new();
        let mut expected_sequence = 0;
        let mut valid_journal_bytes = 0u64;
        let mut session_id: Option<String> = None;
        for (index, raw_line) in journal_lines.iter().enumerate() {
            let complete_line = raw_line.ends_with(b"\n");
            if !complete_line {
                break;
            }
            let line = raw_line.strip_suffix(b"\n").unwrap_or(raw_line);
            if line.is_empty() {
                return Err(Error::invalid_state(
                    format!("Linha vazia no journal na linha {}", index + 1),
                    Some(journal_path.display().to_string()),
                ));
            }
            let record = match serde_json::from_slice::<JournalRecord>(line) {
                Ok(record) => record,
                Err(error) => {
                    return Err(Error::internal(format!(
                        "Journal inválido na linha {}: {error}",
                        index + 1
                    )));
                }
            };
            if record.format_version != BACKUP_FORMAT_VERSION {
                return Err(Error::invalid_state(
                    format!(
                        "Versão de journal inválida: esperado {}, recebido {}",
                        BACKUP_FORMAT_VERSION, record.format_version
                    ),
                    Some(journal_path.display().to_string()),
                ));
            }
            if record.sequence != expected_sequence {
                return Err(Error::invalid_state(
                    format!(
                        "Sequência inválida no journal: esperado {expected_sequence}, recebido {}",
                        record.sequence
                    ),
                    Some(journal_path.display().to_string()),
                ));
            }
            if session_id
                .as_deref()
                .is_some_and(|known| known != record.session_id)
            {
                return Err(Error::invalid_state(
                    "O journal contém mais de uma sessão".to_string(),
                    Some(journal_path.display().to_string()),
                ));
            }
            session_id = Some(record.session_id.clone());
            expected_sequence = expected_sequence.saturating_add(1);
            valid_journal_bytes = valid_journal_bytes.saturating_add(raw_line.len() as u64);
            events.push(record);
        }
        let latest = events.last().ok_or_else(|| {
            Error::invalid_state(
                "Journal não contém nenhum evento completo".to_string(),
                Some(journal_path.display().to_string()),
            )
        })?;
        let recovered_session_id = latest.session_id.clone();
        let journal_state = latest.state.clone();
        let journal_applied_step_ids = latest.applied_step_ids.clone();
        if journal_applied_step_ids.len() > plan.steps.len()
            || journal_applied_step_ids
                .iter()
                .zip(&plan.steps)
                .any(|(applied, planned)| applied != &planned.id)
        {
            return Err(Error::invalid_state(
                "Journal contém etapas aplicadas que não correspondem ao prefixo do plano"
                    .to_string(),
                Some(journal_path.display().to_string()),
            ));
        }
        let marker = read_recovery_state_at(&root, &recovered_session_id)?;
        let (recovered_state, applied_step_ids) = reconcile_recovery_state(
            &journal_state,
            &journal_applied_step_ids,
            marker.as_ref(),
            &recovered_session_id,
            &plan.steps,
        )?;
        let persisted_manifest = read_optional_json_file_at::<PersistedManifest>(
            &root,
            std::ffi::OsStr::new("manifest.json"),
        )?;
        let backup_manifest = if let Some(manifest) = persisted_manifest {
            if manifest.format_version != BACKUP_FORMAT_VERSION {
                return Err(Error::invalid_state(
                    format!(
                        "Versão de manifest inválida: esperado {}, recebido {}",
                        BACKUP_FORMAT_VERSION, manifest.format_version
                    ),
                    Some(backup_root.display().to_string()),
                ));
            }
            for record in manifest.files.values() {
                validate_recovered_record(record)?;
            }
            let timestamp = std::time::UNIX_EPOCH
                + Duration::from_secs(manifest.timestamp_seconds)
                + Duration::from_nanos(u64::from(manifest.timestamp_nanos));
            Some(BackupManifest {
                session_id: manifest.session_id,
                timestamp,
                backup_dir: manifest.backup_dir,
                files: manifest.files,
                notes: manifest.notes,
            })
        } else {
            None
        };
        if backup_manifest.as_ref().is_some_and(|manifest| {
            manifest.session_id != recovered_session_id
                || manifest.backup_dir != backup_root
                || manifest.files.values().any(|record| {
                    record.backup_relative_path.is_absolute()
                        || record
                            .backup_relative_path
                            .components()
                            .any(|component| !matches!(component, std::path::Component::Normal(_)))
                        || record.backup_relative_path.components().next()
                            != Some(std::path::Component::Normal(std::ffi::OsStr::new("files")))
                })
        }) {
            return Err(Error::invalid_state(
                "Manifest não corresponde à raiz ou sessão da transação".to_string(),
                Some(backup_root.display().to_string()),
            ));
        }
        Ok(RecoveredTransaction {
            session_id: recovered_session_id,
            repair_plan: plan,
            state: recovered_state,
            events,
            applied_step_ids,
            backup_manifest,
            valid_journal_bytes,
            backup_root_identity,
        })
    }

    /// Reabre uma transação interrompida. Operações em andamento só podem
    /// seguir para rollback; comandos de reparo nunca são repetidos às cegas.
    pub fn resume(backup_root: impl AsRef<Path>) -> Result<Self> {
        let backup_root = backup_root.as_ref().to_path_buf();
        let recovered = Self::recover(&backup_root)?;
        #[cfg(test)]
        run_test_hook("after_recover");
        let root = open_private_transaction_dir(&backup_root, false)?;
        if root.identity()? != recovered.backup_root_identity {
            return Err(Error::invalid_state(
                "A identidade da raiz da transação mudou durante a recuperação".to_string(),
                Some(backup_root.display().to_string()),
            ));
        }
        if recovered.backup_manifest.is_none() {
            return Err(Error::invalid_state(
                "Não é possível retomar sem o manifest de backup".to_string(),
                Some(backup_root.display().to_string()),
            ));
        }
        let (state, needs_rollback) = match recovered.state {
            TransactionState::BackedUp | TransactionState::AwaitingConfirmation => {
                (TransactionState::BackedUp, false)
            }
            state @ (TransactionState::Applying
            | TransactionState::Validating
            | TransactionState::RollingBack) => (state, true),
            state => {
                return Err(Error::invalid_state(
                    format!("Não é possível retomar a transação no estado {state:?}"),
                    Some(
                        "BackedUp, AwaitingConfirmation, Applying, Validating ou RollingBack"
                            .to_string(),
                    ),
                ));
            }
        };
        let journal_sequence = recovered
            .events
            .last()
            .map_or(0, |event| event.sequence.saturating_add(1));
        let authorized_roots = prepare_authorized_roots(&recovered.repair_plan.authorized_roots)?;
        let journal =
            root.open_child_file(std::ffi::OsStr::new("journal.jsonl"), libc::O_WRONLY, 0)?;
        journal
            .set_len(recovered.valid_journal_bytes)
            .and_then(|()| journal.sync_all())
            .map_err(|error| {
                Error::io(
                    "Falha ao truncar registro incompleto do journal",
                    backup_root.join("journal.jsonl"),
                    error,
                )
            })?;
        let mut transaction = Self {
            session_id: recovered.session_id,
            state,
            repair_plan: recovered.repair_plan,
            backup_manifest: recovered.backup_manifest,
            applied_steps: recovered.applied_step_ids,
            journal: Vec::new(),
            confirmation: None,
            backup_root,
            command_timeout: DEFAULT_COMMAND_TIMEOUT,
            approved_plan_fingerprint: None,
            journal_sequence,
            recovered_needs_rollback: needs_rollback,
            last_rollback_result: None,
            backup_root_identity: Some(recovered.backup_root_identity),
            authorized_roots,
            lock: None,
        };
        transaction.journal_event(TransactionEvent {
            event_type: TransactionEventType::RecoveryResumed,
            timestamp: std::time::SystemTime::now(),
            message: if needs_rollback {
                "Transação recuperada em etapa possivelmente parcial; somente rollback permitido"
                    .to_string()
            } else {
                "Transação recuperada; nova confirmação será exigida".to_string()
            },
        })?;

        // Adquire o lock exclusivo na retomada.
        transaction.acquire_lock()?;

        Ok(transaction)
    }

    fn build(plan: RepairPlan, session_id: String, backup_root: PathBuf) -> Self {
        Self {
            session_id: session_id.clone(),
            state: TransactionState::Planned,
            repair_plan: plan,
            backup_manifest: None,
            applied_steps: Vec::new(),
            journal: Vec::new(),
            confirmation: None,
            backup_root,
            command_timeout: DEFAULT_COMMAND_TIMEOUT,
            approved_plan_fingerprint: None,
            journal_sequence: 0,
            recovered_needs_rollback: false,
            last_rollback_result: None,
            backup_root_identity: None,
            authorized_roots: Vec::new(),
            lock: None,
        }
    }

    fn open_backup_root(&self, create: bool) -> Result<DirectoryHandle> {
        let root = open_private_transaction_dir(&self.backup_root, create)?;
        if let Some(expected) = self.backup_root_identity {
            let actual = root.identity()?;
            if actual != expected {
                return Err(Error::invalid_state(
                    "A identidade da raiz da transação foi substituída".to_string(),
                    Some(self.backup_root.display().to_string()),
                ));
            }
        }
        Ok(root)
    }

    fn acquire_lock(&mut self) -> Result<()> {
        let lock_path = self.backup_root.join(".lock");
        let lock = TransactionLock::try_acquire(&lock_path, &self.session_id)?;
        self.lock = Some(lock);
        Ok(())
    }

    /// Persiste a fase durável da recuperação antes de qualquer mutação.
    fn persist_recovery_phase(&mut self, phase: RecoveryPhase) -> Result<()> {
        let root = self.open_backup_root(true)?;
        let state = PersistedRecoveryState {
            format_version: RECOVERY_STATE_VERSION,
            session_id: self.session_id.clone(),
            phase,
            applied_step_ids: self.applied_steps.clone(),
            updated_at: chrono::DateTime::<chrono::Utc>::from(std::time::SystemTime::now())
                .to_rfc3339(),
        };
        write_recovery_state_at(&root, &state)
    }

    /// Registra um evento no journal.
    fn journal_event(&mut self, event: TransactionEvent) -> Result<()> {
        #[cfg(test)]
        run_test_hook("before_journal_append");
        let root = self.open_backup_root(true)?;

        let record = JournalRecord {
            format_version: BACKUP_FORMAT_VERSION,
            sequence: self.journal_sequence,
            session_id: self.session_id.clone(),
            event_type: event.event_type.clone(),
            state: self.state.clone(),
            timestamp: chrono::DateTime::<chrono::Utc>::from(event.timestamp).to_rfc3339(),
            message: event.message.clone(),
            applied_step_ids: self.applied_steps.clone(),
        };
        let mut line = serde_json::to_vec(&record)
            .map_err(|error| Error::internal(format!("Falha ao serializar journal: {error}")))?;
        line.push(b'\n');
        let mut journal = root.open_child_file(
            std::ffi::OsStr::new("journal.jsonl"),
            libc::O_WRONLY | libc::O_APPEND | libc::O_CREAT,
            0o600,
        )?;
        let metadata = journal.metadata().map_err(|error| {
            Error::io(
                "Falha ao inspecionar journal aberto",
                self.backup_root.join("journal.jsonl"),
                error,
            )
        })?;
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            return Err(Error::invalid_state(
                "O journal deve ser um arquivo regular".to_string(),
                Some(self.backup_root.join("journal.jsonl").display().to_string()),
            ));
        }
        if metadata.mode() & 0o077 != 0 {
            return Err(Error::invalid_state(
                "O journal deve manter permissões privadas (0600)".to_string(),
                Some(self.backup_root.join("journal.jsonl").display().to_string()),
            ));
        }
        journal
            .write_all(&line)
            .and_then(|()| journal.sync_data())
            .map_err(|error| {
                Error::io(
                    "Falha ao persistir journal",
                    self.backup_root.join("journal.jsonl"),
                    error,
                )
            })?;
        root.file.sync_all().map_err(|error| {
            Error::io(
                "Falha ao sincronizar diretório do journal",
                self.backup_root.clone(),
                error,
            )
        })?;

        self.journal_sequence = self.journal_sequence.saturating_add(1);
        self.journal.push(event);
        Ok(())
    }

    /// Retorna o estado atual.
    pub fn state(&self) -> &TransactionState {
        &self.state
    }

    /// Retorna o plano de reparo.
    pub fn repair_plan(&self) -> &RepairPlan {
        &self.repair_plan
    }

    /// Retorna o manifest de backup, se existir.
    pub fn backup_manifest(&self) -> &Option<BackupManifest> {
        &self.backup_manifest
    }

    /// Retorna o resultado do rollback automático mais recente.
    ///
    /// O resultado permanece disponível mesmo quando `apply_step` retorna o
    /// erro primário que causou o rollback.
    pub fn last_rollback_result(&self) -> Option<&RollbackResult> {
        self.last_rollback_result.as_ref()
    }

    /// Gera um session_id único se não existir.
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// Tenta avançar o estado da transição.
    ///
    /// A transição só é aceita se for válida segundo `is_valid_transition`.
    /// Chamadas diretas a `self.state` não são permitidas fora deste método.
    fn try_transition(
        &mut self,
        new_state: TransactionState,
        event_type: TransactionEventType,
        message: impl Into<String>,
    ) -> Result<()> {
        if !is_valid_transition(&self.state, &new_state) {
            return Err(Error::invalid_state(
                format!(
                    "Transição de estado inválida: {:?} -> {:?}",
                    self.state, new_state
                ),
                Some(format!("{:?}", new_state)),
            ));
        }

        let previous_state = self.state.clone();
        self.state = new_state;

        if let Err(error) = self.journal_event(TransactionEvent {
            event_type,
            timestamp: std::time::SystemTime::now(),
            message: message.into(),
        }) {
            self.state = previous_state;
            return Err(error);
        }

        Ok(())
    }

    /// Executa as verificações pré-voo (preflight).
    #[instrument(skip(self))]
    pub fn run_preflight(&mut self) -> Result<()> {
        info!("Executando verificações pré-voo da transação");

        validate_repair_plan(&self.repair_plan)?;
        self.authorized_roots = prepare_authorized_roots(&self.repair_plan.authorized_roots)?;
        let plan = self.repair_plan();
        for cond in &plan.global_preconditions {
            self.check_precondition(cond)?;
        }
        for step in &plan.steps {
            self.check_step_precondition(step)?;
        }

        let root = self.open_backup_root(true)?;
        self.backup_root_identity = Some(root.identity()?);
        write_atomic_json_at(&root, std::ffi::OsStr::new("plan.json"), &self.repair_plan)?;

        // Adquire o lock exclusivo após a raiz privada ser validada.
        // Se a aquisição falhar, a transação não pode prosseguir.
        self.acquire_lock()?;

        self.try_transition(
            TransactionState::PreflightPassed,
            TransactionEventType::PreflightChecked,
            "Verificações pré-voo concluídas",
        )?;
        Ok(())
    }

    /// Verifica uma pré-condição individual.
    fn check_precondition(&self, cond: &Precondition) -> Result<()> {
        for requirement in &cond.requirements {
            evaluate_requirement(requirement).map_err(|error| {
                Error::invalid_state(
                    format!(
                        "Pré-condição não atendida ({}): {}",
                        cond.description, error
                    ),
                    Some(requirement_context(requirement)),
                )
            })?;
        }
        Ok(())
    }

    /// Verifica a pré-condição de uma etapa específica.
    fn check_step_precondition(&self, step: &RepairStep) -> Result<()> {
        if let Some(ref precondition) = step.precondition {
            self.check_precondition(precondition)?;
        }
        Ok(())
    }

    /// Cria um backup dos arquivos que serão afetados pela transação.
    #[instrument(skip(self))]
    pub fn create_backup(&mut self) -> Result<()> {
        info!("Criando backup para transação {}", self.session_id);

        if self.state != TransactionState::PreflightPassed {
            return Err(Error::invalid_state(
                format!(
                    "Backup só pode ser criado no estado PreflightPassed; atual {:?}",
                    self.state
                ),
                Some("PreflightPassed".to_string()),
            ));
        }
        let root = self.open_backup_root(true)?;

        let plan = self.repair_plan().clone();

        // Cria um diretório de backup dentro da raiz configurada para a transação
        let backup_dir = self.backup_root.clone();
        root.create_child_dir(std::ffi::OsStr::new("files"))?;
        let files_directory = root.open_child_dir(std::ffi::OsStr::new("files"))?;
        let files_identity = files_directory.identity()?;

        let mut all_affected: Vec<PathBuf> = Vec::new();
        for step in &plan.steps {
            for path in &step.affected_paths {
                if !all_affected.contains(path) {
                    all_affected.push(path.clone());
                }
            }
        }

        let mut files: HashMap<PathBuf, BackupFileRecord> = HashMap::new();

        for path in &all_affected {
            let authorized_path = PathUnderRoot::new(path, &self.authorized_roots)?;

            // Caminho relativo dentro do diretório de backup.
            // Sempre relativo (sem barra inicial) para que
            // backup_dir.join(relative_path) fique sempre dentro de backup_dir,
            // nunca apontando para o arquivo vivo fora do backup.
            let relative_path = Path::new("files").join(confined_relative_path(path)?);

            let target = authorized_path.target(false)?;
            let metadata = match &target {
                Some(target) => target.metadata()?,
                None => None,
            };

            if let Some(entry_metadata) = metadata {
                #[cfg(test)]
                run_test_hook("after_backup_metadata");
                let expected_identity = FileIdentity::from_metadata(&entry_metadata);
                let file_type = entry_metadata.file_type();
                let kind = if file_type.is_symlink() {
                    BackupEntryKind::Symlink
                } else if file_type.is_dir() {
                    BackupEntryKind::Directory
                } else if file_type.is_file() {
                    BackupEntryKind::File
                } else {
                    return Err(Error::invalid_state(
                        format!(
                            "Tipo de caminho não suportado para backup: {}",
                            path.display()
                        ),
                        Some("Usar arquivo, diretório ou symlink".to_string()),
                    ));
                };
                let target_ref = target.as_ref().ok_or_else(|| {
                    Error::invalid_state(
                        "Caminho autorizado desapareceu durante o backup".to_string(),
                        Some(path.display().to_string()),
                    )
                })?;
                let mut source_file = None;
                let (size, perms, owner, mtime, atime, link_target, hash) = match kind {
                    BackupEntryKind::File => {
                        let mut file = target_ref.open_regular_matching(expected_identity)?;
                        let metadata = file.metadata().map_err(|error| {
                            Error::io(
                                "Falha ao inspecionar arquivo autorizado aberto",
                                path.clone(),
                                error,
                            )
                        })?;
                        let hash = stable_hash_reader(&mut file).map_err(|error| {
                            Error::internal(format!(
                                "Falha ao calcular o hash de {}: {}",
                                path.display(),
                                error
                            ))
                        })?;
                        target_ref.ensure_identity(expected_identity)?;
                        source_file = Some(file);
                        (
                            metadata.len(),
                            format!("{:o}", metadata.permissions().mode()),
                            Some(FileOwner {
                                uid: metadata.uid(),
                                gid: metadata.gid(),
                            }),
                            metadata.modified().ok(),
                            metadata.accessed().ok(),
                            None,
                            Some(hash),
                        )
                    }
                    BackupEntryKind::Symlink => {
                        let link_target = target_ref.read_link()?;
                        target_ref.ensure_identity(expected_identity)?;
                        (
                            entry_metadata.len(),
                            format!("{:o}", entry_metadata.permissions().mode()),
                            Some(FileOwner {
                                uid: entry_metadata.uid(),
                                gid: entry_metadata.gid(),
                            }),
                            entry_metadata.modified().ok(),
                            entry_metadata.accessed().ok(),
                            Some(link_target),
                            None,
                        )
                    }
                    BackupEntryKind::Directory => {
                        target_ref.ensure_identity(expected_identity)?;
                        (
                            entry_metadata.len(),
                            format!("{:o}", entry_metadata.permissions().mode()),
                            Some(FileOwner {
                                uid: entry_metadata.uid(),
                                gid: entry_metadata.gid(),
                            }),
                            entry_metadata.modified().ok(),
                            entry_metadata.accessed().ok(),
                            None,
                            None,
                        )
                    }
                };

                let backup_file_path = backup_dir.join(&relative_path);
                if kind == BackupEntryKind::File {
                    let expected_hash = hash.as_deref().ok_or_else(|| {
                        Error::invalid_state(
                            "Hash de backup ausente após calcular o arquivo".to_string(),
                            Some(path.display().to_string()),
                        )
                    })?;
                    let (destination_parent, destination_name) =
                        open_parent_under(&root, &relative_path, true)?;
                    copy_file_verified(
                        source_file.ok_or_else(|| {
                            Error::invalid_state(
                                "Arquivo autorizado desapareceu durante o backup".to_string(),
                                Some(path.display().to_string()),
                            )
                        })?,
                        &destination_parent,
                        &destination_name,
                        expected_hash,
                    )?;
                }

                let record = BackupFileRecord {
                    hash,
                    size,
                    perms,
                    owner,
                    mtime,
                    atime,
                    kind,
                    link_target,
                    backup_relative_path: relative_path.clone(),
                    existed_before: true,
                    last_observed_state: None,
                };

                files.insert(path.clone(), record);
                debug!(path = %path.display(), "Backup de arquivo incluído em {:}", backup_file_path.display());
            } else {
                // Caminho não existia antes do reparo: não há conteúdo a copiar.
                // O rollback deve remover o arquivo caso ele seja criado durante a aplicação.
                let record = BackupFileRecord {
                    hash: None,
                    size: 0,
                    perms: "0000".to_string(),
                    owner: None,
                    mtime: None,
                    atime: None,
                    kind: BackupEntryKind::File,
                    link_target: None,
                    backup_relative_path: relative_path.clone(),
                    existed_before: false,
                    last_observed_state: None,
                };
                files.insert(path.clone(), record);
                debug!(path = %path.display(), "Caminho não existe antes do reparo, registrado para remoção no rollback");
            }
        }

        let current_files_directory =
            root.open_child_dir(std::ffi::OsStr::new("files"))
                .map_err(|error| {
                    Error::invalid_state(
                        format!(
                            "A identidade do diretório interno de backup foi substituída: {error}"
                        ),
                        Some(self.backup_root.display().to_string()),
                    )
                })?;
        if current_files_directory.identity()? != files_identity {
            return Err(Error::invalid_state(
                "A identidade do diretório interno de backup foi substituída".to_string(),
                Some(self.backup_root.display().to_string()),
            ));
        }

        let backup = BackupManifest {
            session_id: self.session_id.clone(),
            timestamp: std::time::SystemTime::now(),
            backup_dir,
            files,
            notes: format!("Backup automático antes da transação {}", self.session_id),
        };

        persist_transaction_files(&self.repair_plan, &backup, &root)?;
        self.backup_manifest = Some(backup.clone());

        // Transição de estado: PreflightPassed -> BackedUp
        self.try_transition(
            TransactionState::BackedUp,
            TransactionEventType::BackupCreated,
            format!("Backup criado com {} arquivos", all_affected.len()),
        )?;

        info!("Backup criado: {} arquivos", all_affected.len());
        Ok(())
    }

    /// Captura e persiste atomicamente o estado atual dos caminhos afetados.
    fn capture_observed_states(&mut self, step: &RepairStep) -> Result<()> {
        let mut observations = Vec::with_capacity(step.affected_paths.len());
        for path in &step.affected_paths {
            let authorized_path = PathUnderRoot::new(path, &self.authorized_roots)?;
            let state = match authorized_path.target(false)? {
                Some(target) => observe_authorized_target_state(&target)?,
                None => PathState::Missing,
            };
            observations.push((path.clone(), state));
        }

        let mut updated_manifest = self.backup_manifest.clone().ok_or_else(|| {
            Error::invalid_state(
                "Não é possível observar o estado sem backup".to_string(),
                Some(step.id.clone()),
            )
        })?;
        for (path, state) in observations {
            let record = updated_manifest.files.get_mut(&path).ok_or_else(|| {
                Error::invalid_state(
                    format!(
                        "Caminho da etapa não está coberto pelo backup: {}",
                        path.display()
                    ),
                    Some(path.display().to_string()),
                )
            })?;
            record.last_observed_state = Some(state);
        }

        let root = self.open_backup_root(false)?;
        persist_transaction_files(&self.repair_plan, &updated_manifest, &root)?;
        self.backup_manifest = Some(updated_manifest);
        Ok(())
    }

    /// Aplica uma etapa específica do plano.
    ///
    /// Exige que a transação esteja em `AwaitingConfirmation` (preflight, backup
    /// e solicitação de confirmação já realizados) e que a confirmação humana
    /// explícita tenha sido concedida. Sem esses dois requisitos, nenhum comando
    /// mutável é executado.
    ///
    /// Retorna os resultados de cada comando executado na etapa.
    #[instrument(skip(self))]
    pub fn apply_step(&mut self, step_id: &str) -> Result<Vec<StepCommandResult>> {
        if self.recovered_needs_rollback {
            return Err(Error::invalid_state(
                "Uma etapa pode ter sido aplicada parcialmente antes da interrupção; execute rollback antes de continuar"
                    .to_string(),
                Some("request_rollback".to_string()),
            ));
        }
        if !matches!(
            self.state,
            TransactionState::AwaitingConfirmation | TransactionState::Validating
        ) {
            return Err(Error::invalid_state(
                format!(
                    "Etapa {} não pode ser aplicada no estado {:?}; esperado AwaitingConfirmation ou Validating",
                    step_id, self.state
                ),
                Some("AwaitingConfirmation ou Validating".to_string()),
            ));
        }

        let fingerprint = plan_fingerprint(&self.repair_plan);
        if self.confirmation != Some(true) || self.approved_plan_fingerprint != Some(fingerprint) {
            return Err(Error::invalid_state(
                format!(
                    "Etapa {} exige confirmação explícita do plano atual",
                    step_id
                ),
                Some("confirmação vinculada ao fingerprint do plano".to_string()),
            ));
        }

        let step_index = self.applied_steps.len();
        let Some(step) = self.repair_plan.steps.get(step_index).cloned() else {
            return Err(Error::invalid_state(
                "Todas as etapas do plano já foram aplicadas".to_string(),
                Some(step_id.to_string()),
            ));
        };
        if step.id != step_id {
            return Err(Error::invalid_state(
                format!(
                    "Etapa fora de ordem: esperado {}, recebido {}",
                    step.id, step_id
                ),
                Some(step.id),
            ));
        }

        let Some(manifest) = self.backup_manifest.as_ref() else {
            return Err(Error::invalid_state(
                "A etapa não pode ser aplicada sem backup".to_string(),
                Some("BackupManifest".to_string()),
            ));
        };
        let backup_root = self.open_backup_root(false)?;
        for path in &step.affected_paths {
            let record = manifest.files.get(path).ok_or_else(|| {
                Error::invalid_state(
                    format!(
                        "Caminho da etapa não está coberto pelo backup: {}",
                        path.display()
                    ),
                    Some(path.display().to_string()),
                )
            })?;
            verify_backup_file(&backup_root, path, record)?;
        }
        self.check_step_precondition(&step)?;

        for cmd_args in &step.commands {
            if cmd_args.is_empty() {
                return Err(Error::invalid_state(
                    format!("Etapa {} contém um comando sem executável", step.id),
                    Some("Comandos devem ter ao menos o executável".to_string()),
                ));
            }
        }

        // A confirmação autoriza o plano imutável inteiro; etapas adicionais
        // seguem em ordem sem pedir ao usuário que confirme novamente.
        // A lista persistida inclui a etapa antes do evento durável para que
        // uma interrupção nunca omita uma etapa parcialmente aplicada.
        self.applied_steps.push(step.id.clone());
        if let Err(error) = self.persist_recovery_phase(RecoveryPhase::Applying) {
            self.applied_steps.pop();
            return Err(error);
        }
        if let Err(error) = self.try_transition(
            TransactionState::Applying,
            TransactionEventType::StepStarted,
            format!("Iniciando etapa {}", step.id),
        ) {
            let rollback_result =
                self.rollback_after_failure_with_failures(&error.to_string(), Vec::new());
            return Err(error.with_additional_context(&rollback_failure_context(&rollback_result)));
        }

        info!("Aplicando etapa {}: {}", step.id, step.description);

        let mut command_results = Vec::new();

        for cmd_args in &step.commands {
            let binary = &cmd_args[0];
            let args = &cmd_args[1..];

            debug!(binary, argument_count = args.len(), "Executando comando");

            let output = match run_command(binary, args, self.command_timeout) {
                Ok(output) => output,
                Err(command_error) => {
                    let capture_failure = match self.capture_observed_states(&step) {
                        Ok(()) => None,
                        Err(error) => Some(error.to_string()),
                    };
                    let rollback_result = self.rollback_after_failure_with_failures(
                        &command_error.to_string(),
                        capture_failure.into_iter().collect(),
                    );
                    command_results.push(StepCommandResult {
                        command: cmd_args.clone(),
                        exit_code: -1,
                        stdout: String::new(),
                        stderr: command_error.to_string(),
                        failed: true,
                        error_message: Some(command_error.to_string()),
                    });
                    return Err(command_error
                        .with_additional_context(&rollback_failure_context(&rollback_result)));
                }
            };

            let stdout = String::from_utf8_lossy(&output.stdout).to_string();
            let stderr = sanitize_output(&String::from_utf8_lossy(&output.stderr));
            let exit_code = output.status.code().unwrap_or(-1);
            let success = output.status.success();

            command_results.push(StepCommandResult {
                command: cmd_args.clone(),
                exit_code,
                stdout,
                stderr: stderr.to_string(),
                failed: !success,
                error_message: if success {
                    None
                } else {
                    Some(stderr.to_string())
                },
            });

            if !success {
                let error_msg = format!("Comando falhou: {} - {}", binary, stderr);
                let capture_failure = match self.capture_observed_states(&step) {
                    Ok(()) => None,
                    Err(error) => Some(error.to_string()),
                };
                let rollback_result = self.rollback_after_failure_with_failures(
                    &error_msg,
                    capture_failure.into_iter().collect(),
                );
                let command_error =
                    Error::command(binary, error_msg, Some(exit_code), Some(stderr.to_string()));

                return Err(command_error
                    .with_additional_context(&rollback_failure_context(&rollback_result)));
            }

            debug!(binary, "Comando executado com sucesso");
        }

        if let Err(capture_error) = self.capture_observed_states(&step) {
            let failure_message = format!(
                "Falha ao capturar o estado observado da etapa {}: {}",
                step.id, capture_error
            );
            let rollback_result = self.rollback_after_failure(&failure_message);
            return Err(
                capture_error.with_additional_context(&rollback_failure_context(&rollback_result))
            );
        }

        if let Some(validation) = &step.validation {
            if let Err(validation_error) = evaluate_validation(validation) {
                let failure_message = format!(
                    "Validação da etapa {} falhou: {}",
                    step.id, validation_error
                );
                let journal_result = self.journal_event(TransactionEvent {
                    event_type: TransactionEventType::StepValidationFailed,
                    timestamp: std::time::SystemTime::now(),
                    message: failure_message.clone(),
                });
                let mut journal_failures = Vec::new();
                if let Err(journal_error) = journal_result {
                    journal_failures.push(format!(
                        "Falha ao registrar o evento de validação: {journal_error}"
                    ));
                }
                let rollback_result =
                    self.rollback_after_failure_with_failures(&failure_message, journal_failures);
                let secondary_failures = rollback_failure_context(&rollback_result);
                return Err(validation_error.with_additional_context(&secondary_failures));
            }
        }

        if let Err(applied_error) = self.try_transition(
            TransactionState::Validating,
            TransactionEventType::StepApplied,
            format!("Etapa {} aplicada com sucesso", step.id),
        ) {
            let rollback_result =
                self.rollback_after_failure_with_failures(&applied_error.to_string(), Vec::new());
            return Err(
                applied_error.with_additional_context(&rollback_failure_context(&rollback_result))
            );
        }

        info!("Etapa {} aplicada com sucesso", step.id);
        Ok(command_results)
    }

    fn rollback_after_failure(&mut self, original_error: &str) -> RollbackResult {
        self.rollback_after_failure_with_failures(original_error, Vec::new())
    }

    fn rollback_after_failure_with_failures(
        &mut self,
        original_error: &str,
        additional_failures: Vec<String>,
    ) -> RollbackResult {
        let mut transition_failures = Vec::new();

        // O marker é write-ahead de todas as mutações de rollback. Mesmo se a
        // sua escrita falhar, a restauração é tentada para preservar dados.
        if let Err(error) = self.persist_recovery_phase(RecoveryPhase::RollingBack) {
            transition_failures.push(format!(
                "Falha ao persistir o estado de recuperação antes do rollback: {error}"
            ));
        }
        if self.state != TransactionState::RollingBack {
            if let Err(error) = self.try_transition(
                TransactionState::RollingBack,
                TransactionEventType::RollbackStarted,
                format!("Iniciando rollback: {}", original_error),
            ) {
                transition_failures.push(format!("Falha ao registrar início do rollback: {error}"));
            }
        }

        // A restauração é tentada mesmo se o journal não puder registrar a
        // transição. Preservar dados é mais importante que manter o journal.
        let mut result = match self.perform_rollback(original_error) {
            Ok(result) => result,
            Err(error) => RollbackResult {
                success: false,
                restored_paths: Vec::new(),
                failed_paths: Vec::new(),
                failures: vec![error.to_string()],
                warnings: Vec::new(),
                original_error: Some(original_error.to_string()),
            },
        };
        result.failures.extend(transition_failures);
        result.failures.extend(additional_failures);
        result.success = result.failed_paths.is_empty() && result.failures.is_empty();

        if result.success {
            match self.try_transition(
                TransactionState::RolledBack,
                TransactionEventType::TransactionRolledBack,
                "Rollback concluído após falha na transação",
            ) {
                Ok(()) => {
                    if let Err(error) = self.persist_recovery_phase(RecoveryPhase::RolledBack) {
                        result.failures.push(format!(
                            "Falha ao persistir o estado terminal de rollback: {error}"
                        ));
                        result.success = false;
                    } else {
                        warn!("Rollback concluído após falha na transação");
                    }
                }
                Err(error) => {
                    result
                        .failures
                        .push(format!("Falha ao registrar conclusão do rollback: {error}"));
                    result.success = false;
                    self.state = TransactionState::Failed;
                    if let Err(marker_error) = self.persist_recovery_phase(RecoveryPhase::Failed) {
                        result.failures.push(format!(
                            "Falha ao persistir o estado terminal de falha: {marker_error}"
                        ));
                    }
                }
            }
        } else {
            match self.try_transition(
                TransactionState::Failed,
                TransactionEventType::TransactionFailed,
                "Rollback incompleto",
            ) {
                Ok(()) => {
                    if let Err(marker_error) = self.persist_recovery_phase(RecoveryPhase::Failed) {
                        result.failures.push(format!(
                            "Falha ao persistir o estado terminal de falha: {marker_error}"
                        ));
                    }
                }
                Err(error) => {
                    result
                        .failures
                        .push(format!("Falha ao registrar rollback incompleto: {error}"));
                    result.success = false;
                    self.state = TransactionState::Failed;
                    if let Err(marker_error) = self.persist_recovery_phase(RecoveryPhase::Failed) {
                        result.failures.push(format!(
                            "Falha ao persistir o estado terminal de falha: {marker_error}"
                        ));
                    }
                }
            }
            error!(
                "Rollback incompleto: {} caminho(s), {} outra(s) falha(s)",
                result.failed_paths.len(),
                result.failures.len()
            );
        }

        self.last_rollback_result = Some(result.clone());
        result
    }

    /// Realiza rollback das etapas já aplicadas.
    fn rollback_applied_steps(&mut self) -> Result<Vec<(String, String)>> {
        let mut failures: Vec<(String, String)> = Vec::new();

        for step_id in self.applied_steps.iter().rev() {
            if let Some(step) = self.repair_plan.steps.iter().find(|s| s.id == *step_id) {
                if let Some(ref rollback) = step.rollback {
                    info!("Executando rollback para etapa {}", step.id);

                    for cmd_args in &rollback.commands {
                        if cmd_args.is_empty() {
                            let error_msg = format!(
                                "Rollback da etapa {} contém comando sem executável",
                                step.id
                            );
                            error!("{}", error_msg);
                            failures.push((step.id.clone(), error_msg));
                            continue;
                        }

                        let binary = &cmd_args[0];
                        let args = &cmd_args[1..];

                        let output = match run_command(binary, args, self.command_timeout) {
                            Ok(output) => output,
                            Err(command_error) => {
                                failures.push((step.id.clone(), command_error.to_string()));
                                error!(step_id = %step.id, "{}", command_error);
                                continue;
                            }
                        };

                        if !output.status.success() {
                            let stderr = sanitize_output(&String::from_utf8_lossy(&output.stderr));
                            let error_msg =
                                format!("Rollback command falhou: {} - {}", binary, stderr);
                            error!("{}", error_msg);
                            failures.push((step.id.clone(), error_msg));
                        } else {
                            debug!("Rollback command executado: {}", binary);
                        }
                    }
                } else {
                    warn!(step_id = %step.id, "Nenhuma instrução de rollback definida para esta etapa");
                }
            }
        }

        Ok(failures)
    }

    /// Solicita confirmação humana para a execução de comandos mutáveis.
    ///
    /// Move a transação de `BackedUp` para `AwaitingConfirmation`. O diálogo
    /// retornado deve ser exibido ao usuário e a resposta registrada com
    /// `record_confirmation`; sem `confirmed: Some(true)`, `apply_step` recusa
    /// executar qualquer comando.
    pub fn request_confirmation(&mut self, message: &str) -> Result<ConfirmationDialog> {
        if self.state != TransactionState::BackedUp {
            return Err(Error::invalid_state(
                format!(
                    "Confirmação só pode ser solicitada no estado BackedUp; atual {:?}",
                    self.state
                ),
                Some("BackedUp".to_string()),
            ));
        }

        self.confirmation = None;
        self.approved_plan_fingerprint = None;
        self.try_transition(
            TransactionState::AwaitingConfirmation,
            TransactionEventType::ConfirmationRequested,
            format!("Confirmação solicitada: {}", message),
        )?;

        let fingerprint = plan_fingerprint(&self.repair_plan);
        Ok(ConfirmationDialog {
            confirmed: None,
            message: message.to_string(),
            plan: self.repair_plan.clone(),
            fingerprint,
        })
    }

    /// Registra a resposta do usuário ao diálogo de confirmação.
    ///
    /// `confirmed = true` autoriza a execução de comandos mutáveis;
    /// `confirmed = false` mantém a transação parada, permitindo rollback.
    pub fn record_confirmation(&mut self, fingerprint: u64, confirmed: bool) -> Result<()> {
        if self.state != TransactionState::AwaitingConfirmation {
            return Err(Error::invalid_state(
                format!(
                    "Confirmação só pode ser registrada no estado AwaitingConfirmation; atual {:?}",
                    self.state
                ),
                Some("AwaitingConfirmation".to_string()),
            ));
        }
        if fingerprint != plan_fingerprint(&self.repair_plan) {
            return Err(Error::invalid_state(
                "O plano foi alterado depois da revisão; confirme novamente".to_string(),
                Some("fingerprint do plano divergente".to_string()),
            ));
        }

        self.confirmation = Some(confirmed);
        self.approved_plan_fingerprint = confirmed.then_some(fingerprint);
        if let Err(error) = self.journal_event(TransactionEvent {
            event_type: TransactionEventType::ConfirmationGiven,
            timestamp: std::time::SystemTime::now(),
            message: format!("Confirmação humana: {confirmed}"),
        }) {
            self.confirmation = None;
            self.approved_plan_fingerprint = None;
            return Err(error);
        }
        if confirmed {
            info!(
                "Confirmação humana concedida para a transação {}",
                self.session_id
            );
        } else {
            warn!(
                "Confirmação humana recusada para a transação {}",
                self.session_id
            );
        }
        Ok(())
    }

    /// Completa a transação com sucesso.
    pub fn commit(&mut self) -> Result<()> {
        if self.recovered_needs_rollback {
            return Err(Error::invalid_state(
                "Uma transação recuperada com etapa possivelmente parcial não pode ser concluída"
                    .to_string(),
                Some("request_rollback".to_string()),
            ));
        }
        match self.state {
            TransactionState::Validating => {
                if self.applied_steps.len() != self.repair_plan.steps.len() {
                    return Err(Error::invalid_state(
                        format!(
                            "Não é possível concluir: {} de {} etapas foram aplicadas",
                            self.applied_steps.len(),
                            self.repair_plan.steps.len()
                        ),
                        Some("aplicar todas as etapas do plano".to_string()),
                    ));
                }
                if let Err(error) = self.try_transition(
                    TransactionState::Committed,
                    TransactionEventType::TransactionCommitted,
                    "Transação concluída com sucesso",
                ) {
                    let mut context = Vec::new();
                    if let Err(marker_error) = self.persist_recovery_phase(RecoveryPhase::Failed) {
                        context.push(format!(
                            "Falha ao persistir o estado terminal de falha: {marker_error}"
                        ));
                    }
                    self.state = TransactionState::Failed;
                    return Err(error.with_additional_context(&context));
                }
                self.persist_recovery_phase(RecoveryPhase::Committed)?;
                info!("Transação {} cometida com sucesso", self.session_id);
                Ok(())
            }
            _ => Err(Error::invalid_state(
                format!(
                    "Não é possível cometer transação no estado {:?}",
                    self.state
                ),
                Some("Validating".to_string()),
            )),
        }
    }

    /// Inicia o processo de rollback.
    pub fn request_rollback(&mut self, original_error: &str) -> Result<RollbackResult> {
        // Validar lock: somente a transação que detém o lock pode solicitar rollback.
        // Isso impede que duas instâncias recuperem ou façam rollback da mesma
        // transação simultaneamente.
        if let Some(ref lock) = self.lock {
            lock.validate()?;
        }
        match self.state {
            TransactionState::Applying
            | TransactionState::Validating
            | TransactionState::AwaitingConfirmation
            | TransactionState::RollingBack => Ok(self.rollback_after_failure(original_error)),
            _ => Err(Error::invalid_state(
                format!("Rollback não possível no estado {:?}", self.state),
                Some("Applying, Validating, AwaitingConfirmation ou RollingBack".to_string()),
            )),
        }
    }

    /// Calcula o conjunto determinístico de caminhos coverta pelo rollback.
    fn rollback_scope(&self) -> BTreeSet<PathBuf> {
        let mut scope = BTreeSet::new();
        for step_id in &self.applied_steps {
            if let Some(step) = self
                .repair_plan
                .steps
                .iter()
                .find(|step| step.id == *step_id)
            {
                scope.extend(step.affected_paths.iter().cloned());
            }
        }
        scope
    }

    /// Executa rollback completo: comandos de rollback das etapas aplicadas
    /// (em ordem reversa) e restauração do conteúdo a partir do manifest.
    ///
    /// Inclui a etapa que estiver em execução, pois `apply_step` registra a
    /// etapa antes de rodar seus comandos: uma etapa parcialmente aplicada
    /// precisa ter seus arquivos restaurados.
    fn perform_rollback(&mut self, original_error: &str) -> Result<RollbackResult> {
        let step_failures = self.rollback_applied_steps()?;

        let mut result = self.restore_from_backup(original_error)?;

        for (step_id, msg) in step_failures {
            error!("Rollback da etapa {} falhou: {}", step_id, msg);
            result.failures.push(format!("Etapa {}: {}", step_id, msg));
        }
        result.success = result.failed_paths.is_empty() && result.failures.is_empty();

        Ok(result)
    }

    /// Restaura o conteúdo dos arquivos afetados a partir do manifest de backup.
    fn restore_from_backup(&mut self, original_error: &str) -> Result<RollbackResult> {
        info!(
            "Iniciando rollback para transação {}: {}",
            self.session_id, original_error
        );

        let mut restored = Vec::new();
        let mut failed: Vec<(PathBuf, String)> = Vec::new();
        let mut warnings = Vec::new();

        let scope = self.rollback_scope();
        let backup_root = self.open_backup_root(false)?;
        if let Some(backup) = &self.backup_manifest {
            // Processa caminhos mais profundos primeiro (filhos antes de pais).
            // Isso evita diretórios pais órfãos: remove/restaura filhos antes
            // de substituir o pai, de forma que nenhum diretório vazio fique
            // para trás após a remoção de um caminho filho.
            let mut scope_ordered: Vec<PathBuf> = scope.into_iter().collect();
            scope_ordered.sort_by(|a, b| {
                b.components()
                    .count()
                    .cmp(&a.components().count())
                    .then_with(|| a.cmp(b))
            });
            for path in &scope_ordered {
                let Some(record) = backup.files.get(path) else {
                    failed.push((
                        path.clone(),
                        "Caminho aplicado não está coberto pelo manifest de backup".to_string(),
                    ));
                    continue;
                };

                let authorized_path = match PathUnderRoot::new(path, &self.authorized_roots) {
                    Ok(path) => path,
                    Err(error) => {
                        let message = error.to_string();
                        error!(path = %path.display(), "Falha ao restaurar: {}", message);
                        failed.push((path.clone(), message));
                        continue;
                    }
                };

                let target = match authorized_path.target(false)? {
                    Some(target) => target,
                    None => authorized_path.target(true)?.ok_or_else(|| {
                        Error::invalid_state(
                            "Não foi possível abrir o diretório pai autorizado".to_string(),
                            Some(path.display().to_string()),
                        )
                    })?,
                };

                match destination_matches_observed_state(&target, record) {
                    Ok(true) => {}
                    Ok(false) => {
                        match destination_matches_original_state(&target, record) {
                            Ok(true) => {
                                // A restauração pode ter sido concluída antes
                                // da interrupção. Aceitar somente a igualdade
                                // exata com o estado original evita sobrescrever
                                // um destino externo.
                                restored.push(path.clone());
                                continue;
                            }
                            Ok(false) => {
                                let message =
                                    "O destino divergiu do último estado observado; conteúdo preservado"
                                        .to_string();
                                error!(path = %path.display(), "{}", message);
                                failed.push((path.clone(), message));
                                continue;
                            }
                            Err(error) => {
                                let message = format!(
                                    "Não foi possível comparar o destino com o estado original: {}",
                                    error
                                );
                                error!(path = %path.display(), "{}", message);
                                failed.push((path.clone(), message));
                                continue;
                            }
                        }
                    }
                    Err(error) => {
                        let message = format!(
                            "Não foi possível comparar o destino com o estado observado: {}",
                            error
                        );
                        error!(path = %path.display(), "{}", message);
                        failed.push((path.clone(), message));
                        continue;
                    }
                }

                if let Err(error) = verify_backup_file(&backup_root, path, record) {
                    let message = error.to_string();
                    error!(path = %path.display(), "Falha ao restaurar: {}", message);
                    failed.push((path.clone(), message));
                    continue;
                }

                let result = Self::restore_one(&target, record, &backup_root);
                match result {
                    Ok(path_warnings) => {
                        restored.push(path.clone());
                        warnings.extend(path_warnings);
                    }
                    Err(error) => {
                        let message = error.to_string();
                        error!(path = %path.display(), "Falha ao restaurar: {}", message);
                        failed.push((path.clone(), message));
                    }
                }
            }
        } else if !self.applied_steps.is_empty() {
            failed.push((
                PathBuf::from("backup_manifest"),
                "Manifest de backup ausente durante rollback".to_string(),
            ));
        }

        // Os comandos de rollback das etapas são executados por
        // `rollback_applied_steps`, chamado em `perform_rollback`.
        // A conclusão do rollback é registrada pela transição para
        // `RolledBack`, após confirmar que não houve falhas.

        let success = failed.is_empty();

        Ok(RollbackResult {
            success,
            restored_paths: restored,
            failed_paths: failed,
            failures: Vec::new(),
            warnings,
            original_error: Some(original_error.to_string()),
        })
    }

    fn restore_one(
        target: &AuthorizedTarget,
        record: &BackupFileRecord,
        backup_root: &DirectoryHandle,
    ) -> Result<Vec<String>> {
        let mut warnings = Vec::new();
        if !record.existed_before {
            if target.metadata()?.is_some() {
                target.parent.remove_child(&target.name)?;
            }
            return Ok(warnings);
        }

        match record.kind {
            BackupEntryKind::File => {
                let (backup_parent, backup_name) =
                    open_parent_under(backup_root, &record.backup_relative_path, false)?;
                let mut source = backup_parent.open_child_file(&backup_name, libc::O_RDONLY, 0)?;
                let source_metadata = source.metadata().map_err(|error| {
                    Error::io(
                        "Falha ao inspecionar backup aberto para restauração",
                        target.relative.clone(),
                        error,
                    )
                })?;
                if !source_metadata.is_file() || source_metadata.file_type().is_symlink() {
                    return Err(Error::invalid_state(
                        "O backup não é um arquivo regular".to_string(),
                        Some(record.backup_relative_path.display().to_string()),
                    ));
                }

                let temporary =
                    std::ffi::OsString::from(format!(".cbr-restore-{}.tmp", uuid::Uuid::new_v4()));
                let restore_result = (|| {
                    let mut destination = target.parent.open_child_file(
                        &temporary,
                        libc::O_RDWR | libc::O_CREAT | libc::O_EXCL,
                        0o600,
                    )?;
                    std::io::copy(&mut source, &mut destination).map_err(|error| {
                        Error::io(
                            "Falha ao copiar conteúdo do backup",
                            target.relative.clone(),
                            error,
                        )
                    })?;
                    destination.sync_all().map_err(|error| {
                        Error::io(
                            "Falha ao sincronizar arquivo restaurado",
                            target.relative.clone(),
                            error,
                        )
                    })?;
                    destination.seek(SeekFrom::Start(0)).map_err(|error| {
                        Error::io(
                            "Falha ao reposicionar arquivo restaurado",
                            target.relative.clone(),
                            error,
                        )
                    })?;
                    let backup_hash = stable_hash_reader(&mut destination).map_err(|error| {
                        Error::internal(format!(
                            "Falha ao calcular o hash do backup restaurado: {error}"
                        ))
                    })?;
                    if record.hash.as_deref() != Some(backup_hash.as_str()) {
                        return Err(Error::invalid_state(
                            format!(
                                "Hash do backup divergente: {}",
                                record.backup_relative_path.display()
                            ),
                            Some(target.relative.display().to_string()),
                        ));
                    }

                    restore_metadata_on_file(
                        &destination,
                        record,
                        &target.relative,
                        &mut warnings,
                    )?;
                    destination.sync_all().map_err(|error| {
                        Error::io(
                            "Falha ao sincronizar arquivo restaurado",
                            target.relative.clone(),
                            error,
                        )
                    })?;

                    // Re-validate destination against last observed state immediately
                    // before publishing to close the race window where an external
                    // writer could modify the destination after the earlier check.
                    // NOTE: There remains a theoretical TOCTOU window between this
                    // check and the rename_child call below. On Linux, a truly atomic
                    // check-and-replace would require renameat2 with RENAME_EXCHANGE
                    // or similar, which is not used here for portability. This check
                    // catches the vast majority of concurrent modifications but a
                    // determined attacker or extremely unlucky timing could still
                    // slip a modification through. The lock on the transaction root
                    // prevents concurrent rollback operations from the same session.
                    if let Some(observed) = &record.last_observed_state {
                        let current = observe_authorized_target_state(target)?;
                        if current != *observed {
                            return Err(Error::invalid_state(
                                format!(
                                    "O destino foi alterado concurrentemente durante a restauração: {}",
                                    target.relative.display()
                                ),
                                Some(target.relative.display().to_string()),
                            ));
                        }
                    }

                    #[cfg(test)]
                    run_test_hook("before_restore_publish");

                    if let Some(metadata) = target.metadata()? {
                        if metadata.is_dir() && !metadata.file_type().is_symlink() {
                            target.parent.remove_child(&target.name)?;
                        }
                    }
                    target.parent.rename_child(&temporary, &target.name)?;
                    #[cfg(test)]
                    run_test_hook("after_restore_publish");
                    target.parent.file.sync_all().map_err(|error| {
                        Error::io(
                            "Falha ao sincronizar diretório de restauração",
                            target.relative.clone(),
                            error,
                        )
                    })?;
                    Ok(())
                })();
                if restore_result.is_err() {
                    let _ = target.parent.remove_child(&temporary);
                }
                restore_result?;
            }
            BackupEntryKind::Directory => {
                match target.metadata()? {
                    Some(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {}
                    Some(metadata) if metadata.file_type().is_symlink() || metadata.is_file() => {
                        target.parent.remove_child(&target.name)?;
                        target.parent.create_child_dir(&target.name)?;
                    }
                    Some(_) => {
                        return Err(Error::invalid_state(
                            format!(
                                "Tipo de caminho incompatível durante restauração: {}",
                                target.relative.display()
                            ),
                            Some("diretório esperado".to_string()),
                        ));
                    }
                    None => target.parent.create_child_dir(&target.name)?,
                }
                let directory = target.parent.open_child_dir(&target.name)?;
                restore_metadata_on_file(&directory.file, record, &target.relative, &mut warnings)?;
            }
            BackupEntryKind::Symlink => {
                let link_target = record.link_target.as_ref().ok_or_else(|| {
                    Error::invalid_state(
                        "Destino do symlink ausente no manifest".to_string(),
                        Some(target.relative.display().to_string()),
                    )
                })?;
                if target.metadata()?.is_some() {
                    target.parent.remove_child(&target.name)?;
                }
                target.parent.symlink_child(link_target, &target.name)?;
            }
        }

        Ok(warnings)
    }
}

fn restore_metadata_on_file(
    file: &fs::File,
    record: &BackupFileRecord,
    path: &Path,
    warnings: &mut Vec<String>,
) -> Result<()> {
    if let Some(owner) = record.owner {
        let result = unsafe { libc::fchown(file.as_raw_fd(), owner.uid, owner.gid) };
        if result < 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() == std::io::ErrorKind::PermissionDenied {
                warnings.push(format!(
                    "Proprietário de {} não foi restaurado sem privilégios",
                    path.display()
                ));
            } else {
                return Err(Error::io(
                    "Falha ao restaurar proprietário",
                    path.to_path_buf(),
                    error,
                ));
            }
        }
    }

    let mode = recorded_permission_mode(record)?;
    file.set_permissions(fs::Permissions::from_mode(mode))
        .map_err(|error| Error::io("Falha ao restaurar permissões", path.to_path_buf(), error))?;

    let mut times = fs::FileTimes::new();
    if let Some(atime) = record.atime {
        times = times.set_accessed(atime);
    }
    if let Some(mtime) = record.mtime {
        times = times.set_modified(mtime);
    }
    file.set_times(times)
        .map_err(|error| Error::io("Falha ao restaurar timestamps", path.to_path_buf(), error))?;
    Ok(())
}

fn rollback_failure_context(result: &RollbackResult) -> Vec<String> {
    if result.success {
        return Vec::new();
    }

    let mut context = result.failures.clone();
    context.extend(
        result
            .failed_paths
            .iter()
            .map(|(path, reason)| format!("Rollback não restaurou {}: {}", path.display(), reason)),
    );
    context.extend(
        result
            .warnings
            .iter()
            .map(|warning| format!("Aviso do rollback: {warning}")),
    );
    context
}

fn plan_fingerprint(plan: &RepairPlan) -> u64 {
    use std::hash::{Hash, Hasher};

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    plan.hash(&mut hasher);
    hasher.finish()
}

/// Avalia um requisito individual de preflight ou validação.
pub fn evaluate_requirement(requirement: &PreflightRequirement) -> Result<()> {
    match requirement {
        PreflightRequirement::PathExists { path } => match fs::symlink_metadata(path) {
            Ok(_) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Err(Error::invalid_state(
                    format!("O caminho {} não existe", path.display()),
                    Some(path.display().to_string()),
                ))
            }
            Err(error) => Err(Error::io(
                "Falha ao inspecionar caminho existente",
                path.clone(),
                error,
            )),
        },
        PreflightRequirement::PathAbsent { path } => match fs::symlink_metadata(path) {
            Ok(_) => Err(Error::invalid_state(
                format!("O caminho {} não deve existir", path.display()),
                Some(path.display().to_string()),
            )),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(Error::io(
                "Falha ao inspecionar caminho ausente",
                path.clone(),
                error,
            )),
        },
        PreflightRequirement::CommandExists { command } => {
            if command_exists(command) {
                Ok(())
            } else {
                Err(Error::invalid_state(
                    format!("O comando {} não foi encontrado", command),
                    Some(command.clone()),
                ))
            }
        }
        PreflightRequirement::MountPoint { path } => {
            if is_mount_point(path)? {
                Ok(())
            } else {
                Err(Error::invalid_state(
                    format!("O caminho {} não é um mountpoint", path.display()),
                    Some(path.display().to_string()),
                ))
            }
        }
        PreflightRequirement::WritablePath { path } => {
            if is_writable(path)? {
                Ok(())
            } else {
                Err(Error::invalid_state(
                    format!("O caminho {} não é gravável", path.display()),
                    Some(path.display().to_string()),
                ))
            }
        }
        PreflightRequirement::FreeSpace {
            path,
            minimum_bytes,
        } => {
            let available = available_space(path)?;
            if available >= *minimum_bytes {
                Ok(())
            } else {
                Err(Error::invalid_state(
                    format!(
                        "Espaço insuficiente em {}: {} bytes disponíveis, {} bytes exigidos",
                        path.display(),
                        available,
                        minimum_bytes
                    ),
                    Some(path.display().to_string()),
                ))
            }
        }
    }
}

/// Avalia a validação posterior declarada por uma etapa.
pub fn evaluate_validation(validation: &StepValidation) -> Result<()> {
    for requirement in &validation.requirements {
        evaluate_requirement(requirement).map_err(|error| {
            Error::invalid_state(
                format!(
                    "Validação não atendida ({}): {}",
                    validation.description, error
                ),
                Some(requirement_context(requirement)),
            )
        })?;
    }
    Ok(())
}

fn requirement_context(requirement: &PreflightRequirement) -> String {
    match requirement {
        PreflightRequirement::PathExists { path }
        | PreflightRequirement::PathAbsent { path }
        | PreflightRequirement::MountPoint { path }
        | PreflightRequirement::WritablePath { path } => path.display().to_string(),
        PreflightRequirement::CommandExists { command } => command.clone(),
        PreflightRequirement::FreeSpace { path, .. } => path.display().to_string(),
    }
}

fn is_mount_point(path: &Path) -> Result<bool> {
    let canonical = match fs::canonicalize(path) {
        Ok(path) => path,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => {
            return Err(Error::io(
                "Falha ao resolver ponto de montagem",
                path.to_path_buf(),
                error,
            ));
        }
    };
    let mountinfo = fs::read_to_string("/proc/self/mountinfo").map_err(|error| {
        Error::io(
            "Falha ao ler /proc/self/mountinfo",
            PathBuf::from("/proc/self/mountinfo"),
            error,
        )
    })?;

    for line in mountinfo.lines() {
        let Some(mount_point) = line.split_whitespace().nth(4) else {
            continue;
        };
        if Path::new(&decode_mountinfo_field(mount_point)) == canonical {
            return Ok(true);
        }
    }
    Ok(false)
}

fn decode_mountinfo_field(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded = String::with_capacity(value.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' && index + 3 < bytes.len() {
            let digits = &value[index + 1..index + 4];
            if let Ok(code) = u8::from_str_radix(digits, 8) {
                decoded.push(code as char);
                index += 4;
                continue;
            }
        }
        decoded.push(bytes[index] as char);
        index += 1;
    }
    decoded
}

fn is_writable(path: &Path) -> Result<bool> {
    let ancestor = nearest_existing_ancestor(path)?;
    let stats = statvfs_for_path(&ancestor)?;
    if stats.f_flag & libc::ST_RDONLY != 0 {
        return Ok(false);
    }

    let c_path = CString::new(ancestor.as_os_str().as_bytes()).map_err(|_| {
        Error::invalid_state(
            "O caminho contém um byte NUL inválido".to_string(),
            Some(ancestor.display().to_string()),
        )
    })?;
    let result = unsafe {
        libc::faccessat(
            libc::AT_FDCWD,
            c_path.as_ptr(),
            libc::W_OK,
            libc::AT_EACCESS,
        )
    };
    if result == 0 {
        Ok(true)
    } else {
        let error = std::io::Error::last_os_error();
        if error.kind() == std::io::ErrorKind::PermissionDenied {
            Ok(false)
        } else {
            Err(Error::io(
                "Falha ao verificar permissão de escrita",
                ancestor,
                error,
            ))
        }
    }
}

fn nearest_existing_ancestor(path: &Path) -> Result<PathBuf> {
    let mut current = path;
    loop {
        match fs::metadata(current) {
            Ok(_) => {
                return fs::canonicalize(current).map_err(|error| {
                    Error::io(
                        "Falha ao resolver diretório existente",
                        current.to_path_buf(),
                        error,
                    )
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                current = current.parent().ok_or_else(|| {
                    Error::invalid_state(
                        format!(
                            "Nenhum ancestral existente foi encontrado para {}",
                            path.display()
                        ),
                        Some(path.display().to_string()),
                    )
                })?;
            }
            Err(error) => {
                return Err(Error::io(
                    "Falha ao procurar ancestral existente",
                    current.to_path_buf(),
                    error,
                ));
            }
        }
    }
}

fn available_space(path: &Path) -> Result<u64> {
    let stats = statvfs_for_path(path)?;
    let bytes = u128::from(stats.f_bavail) * u128::from(stats.f_frsize);
    Ok(bytes.min(u128::from(u64::MAX)) as u64)
}

fn statvfs_for_path(path: &Path) -> Result<libc::statvfs> {
    let c_path = CString::new(path.as_os_str().as_bytes()).map_err(|_| {
        Error::invalid_state(
            "O caminho contém um byte NUL inválido".to_string(),
            Some(path.display().to_string()),
        )
    })?;
    let mut stats = unsafe { std::mem::zeroed::<libc::statvfs>() };
    let result = unsafe { libc::statvfs(c_path.as_ptr(), &mut stats) };
    if result == 0 {
        Ok(stats)
    } else {
        Err(Error::io(
            "Falha ao consultar espaço do filesystem",
            path.to_path_buf(),
            std::io::Error::last_os_error(),
        ))
    }
}

fn command_exists(command: &str) -> bool {
    let path = Path::new(command);
    if path.components().count() > 1 || path.is_absolute() {
        return is_executable_file(path);
    }

    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
        .any(|directory| is_executable_file(&directory.join(command)))
}

fn is_executable_file(path: &Path) -> bool {
    fs::metadata(path)
        .map(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

fn set_pipe_nonblocking<R: AsRawFd>(reader: &R) -> std::io::Result<()> {
    let fd = reader.as_raw_fd();
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags == -1 {
        return Err(std::io::Error::last_os_error());
    }
    if unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } == -1 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

fn drain_command_output<R: Read>(
    reader: &mut R,
    output: &mut Vec<u8>,
    reached_eof: &mut bool,
    max_bytes: usize,
) -> std::io::Result<()> {
    if *reached_eof {
        return Ok(());
    }

    let mut buffer = [0_u8; OUTPUT_READ_CHUNK_BYTES];
    let mut drained_bytes = 0_usize;
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => {
                *reached_eof = true;
                return Ok(());
            }
            Ok(bytes_read) => {
                let remaining = max_bytes.saturating_sub(output.len());
                if remaining > 0 {
                    output.extend_from_slice(&buffer[..bytes_read.min(remaining)]);
                }
                drained_bytes = drained_bytes.saturating_add(bytes_read);
                if drained_bytes >= MAX_COMMAND_DRAIN_BYTES_PER_POLL {
                    return Ok(());
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
}

fn terminate_command_group(child: &mut std::process::Child) {
    let killed_group = libc::pid_t::try_from(child.id())
        .ok()
        .filter(|process_group| *process_group > 0)
        .is_some_and(|process_group| unsafe { libc::kill(-process_group, libc::SIGKILL) == 0 });
    if !killed_group {
        let _ = child.kill();
    }
}

fn run_command(binary: &str, args: &[String], timeout: Duration) -> Result<Output> {
    let mut command = Command::new(binary);
    command
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let mut child = command.spawn().map_err(|error| {
        Error::command(
            binary.to_string(),
            format!("falha ao iniciar comando {binary}"),
            None,
            Some(error.to_string()),
        )
    })?;

    let Some(mut stdout) = child.stdout.take() else {
        terminate_command_group(&mut child);
        let _ = child.wait();
        return Err(Error::internal(format!(
            "stdout não foi capturado para {binary}"
        )));
    };
    let Some(mut stderr) = child.stderr.take() else {
        terminate_command_group(&mut child);
        let _ = child.wait();
        return Err(Error::internal(format!(
            "stderr não foi capturado para {binary}"
        )));
    };

    if let Err(error) = set_pipe_nonblocking(&stdout).and_then(|_| set_pipe_nonblocking(&stderr)) {
        terminate_command_group(&mut child);
        let _ = child.wait();
        return Err(Error::command(
            binary.to_string(),
            "falha ao configurar captura de saída do comando",
            None,
            Some(error.to_string()),
        ));
    }

    let mut stdout_bytes =
        Vec::with_capacity(MAX_COMMAND_OUTPUT_BYTES.min(OUTPUT_READ_CHUNK_BYTES));
    let mut stderr_bytes =
        Vec::with_capacity(MAX_COMMAND_OUTPUT_BYTES.min(OUTPUT_READ_CHUNK_BYTES));
    let mut stdout_eof = false;
    let mut stderr_eof = false;
    let mut exit_status = None;
    let started = Instant::now();

    loop {
        if let Err(error) = drain_command_output(
            &mut stdout,
            &mut stdout_bytes,
            &mut stdout_eof,
            MAX_COMMAND_OUTPUT_BYTES,
        )
        .and_then(|_| {
            drain_command_output(
                &mut stderr,
                &mut stderr_bytes,
                &mut stderr_eof,
                MAX_COMMAND_OUTPUT_BYTES,
            )
        }) {
            terminate_command_group(&mut child);
            let _ = child.wait();
            return Err(Error::command(
                binary.to_string(),
                "falha ao capturar saída do comando",
                None,
                Some(error.to_string()),
            ));
        }

        match child.try_wait() {
            Ok(Some(status)) => exit_status = Some(status),
            Ok(None) => {}
            Err(error) => {
                terminate_command_group(&mut child);
                let _ = child.wait();
                return Err(Error::command(
                    binary.to_string(),
                    "falha ao aguardar comando",
                    None,
                    Some(error.to_string()),
                ));
            }
        }

        if let Some(status) = exit_status
            && stdout_eof
            && stderr_eof
        {
            return Ok(Output {
                status,
                stdout: stdout_bytes,
                stderr: stderr_bytes,
            });
        }

        if started.elapsed() >= timeout {
            terminate_command_group(&mut child);
            let status = child.wait().ok().or(exit_status);
            return Err(Error::command(
                binary.to_string(),
                format!("comando excedeu o timeout de {timeout:?}"),
                status.and_then(|status| status.code()),
                None,
            ));
        }

        thread::sleep(Duration::from_millis(10));
    }
}

impl Default for Transaction {
    fn default() -> Self {
        let plan = RepairPlan {
            plan_id: uuid::Uuid::new_v4().to_string(),
            title: "Plano de reparo".to_string(),
            description: "Sem descrição".to_string(),
            steps: Vec::new(),
            global_preconditions: Vec::new(),
            authorized_roots: Vec::new(),
        };

        Self::new(plan, None)
    }
}

/// Converte um caminho em um caminho relativo e confinado para armazenamento
/// dentro do diretório de backup.
///
/// Remove a raiz absoluta (`/`) de caminhos absolutos e rejeita componentes
/// `..`, que permitiriam que `backup_dir.join(resultado)` escapasse do
/// diretório de backup e atingisse o arquivo vivo.
fn confined_relative_path(path: &Path) -> Result<PathBuf> {
    let stripped = path.strip_prefix("/").unwrap_or(path);

    if stripped
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(Error::invalid_state(
            format!(
                "Caminho afetado contém componente '..' e não pode ser confinado no diretório de backup: {}",
                path.display()
            ),
            Some("Remover componentes '..' do caminho afetado".to_string()),
        ));
    }
    if stripped.as_os_str().is_empty() || stripped == Path::new(".") {
        return Err(Error::invalid_state(
            format!("O caminho afetado não pode ser a raiz: {}", path.display()),
            Some("Especificar um arquivo ou diretório abaixo da raiz".to_string()),
        ));
    }

    Ok(stripped.to_path_buf())
}

/// Valida a estrutura e o escopo de um plano antes de qualquer operação.
pub fn validate_repair_plan(plan: &RepairPlan) -> Result<()> {
    let mut step_ids = std::collections::HashSet::new();
    for step in &plan.steps {
        if step.id.trim().is_empty() || !step_ids.insert(step.id.as_str()) {
            return Err(Error::invalid_state(
                "O plano contém identificadores de etapa vazios ou duplicados".to_string(),
                Some("Cada etapa precisa de um id único e não vazio".to_string()),
            ));
        }
        if !step.commands.is_empty() && step.validation.is_none() {
            return Err(Error::invalid_state(
                format!(
                    "A etapa mutável {} não declara validação posterior",
                    step.id
                ),
                Some("Toda etapa com comandos precisa de StepValidation".to_string()),
            ));
        }
    }

    if plan.steps.iter().any(|step| !step.commands.is_empty()) && plan.authorized_roots.is_empty() {
        return Err(Error::invalid_state(
            "O plano contém etapas mutáveis sem raiz autorizada".to_string(),
            Some("Defina ao menos uma raiz autorizada".to_string()),
        ));
    }

    let authorized_roots = canonical_authorized_roots(&plan.authorized_roots)?;
    let mut all_affected_paths = Vec::new();

    for step in &plan.steps {
        for path in &step.affected_paths {
            ensure_absolute_without_parent(path, "caminho afetado")?;
            ensure_authorized_path(path, &authorized_roots)?;
            all_affected_paths.push(path.clone());
        }

        if let Some(rollback) = &step.rollback {
            for path in &rollback.restore_paths {
                ensure_absolute_without_parent(path, "caminho de rollback")?;
                if !step.affected_paths.contains(path) {
                    return Err(Error::invalid_state(
                        format!(
                            "O rollback da etapa {} referencia um caminho não coberto pela etapa: {}",
                            step.id,
                            path.display()
                        ),
                        Some("restore_paths deve ser subconjunto de affected_paths".to_string()),
                    ));
                }
            }
        }
    }

    for (index, left) in all_affected_paths.iter().enumerate() {
        for right in all_affected_paths.iter().skip(index + 1) {
            // Caminhos idênticos são sempre rejeitados: rollback de um passo
            // apagaria o alvo do outro.
            if left == right {
                return Err(Error::invalid_state(
                    format!(
                        "O plano contém caminhos afetados duplicados: {}",
                        left.display()
                    ),
                    Some("Cada caminho afetado deve aparecer apenas uma vez".to_string()),
                ));
            }
            // Sobreposição hierárquica (ancestro/descendente) é natural ao se
            // declarar árvores inteiras (ex.: collect_tree_paths) e não torna
            // o rollback ambíguo por si só: cada passo restaura seus próprios
            // caminhos. Rejeitamos apenas duplicatas exatas.
        }
    }

    for precondition in &plan.global_preconditions {
        validate_requirement_set(&precondition.requirements)?;
    }
    for step in &plan.steps {
        if let Some(precondition) = &step.precondition {
            validate_requirement_set(&precondition.requirements)?;
        }
        if let Some(validation) = &step.validation {
            validate_requirement_set(&validation.requirements)?;
        }
    }

    Ok(())
}

fn validate_requirement_set(requirements: &[PreflightRequirement]) -> Result<()> {
    let existing = requirements
        .iter()
        .filter_map(|requirement| match requirement {
            PreflightRequirement::PathExists { path } => Some(path.clone()),
            _ => None,
        })
        .collect::<std::collections::HashSet<_>>();
    let absent = requirements
        .iter()
        .filter_map(|requirement| match requirement {
            PreflightRequirement::PathAbsent { path } => Some(path.clone()),
            _ => None,
        })
        .collect::<std::collections::HashSet<_>>();

    if let Some(path) = existing.intersection(&absent).next() {
        return Err(Error::invalid_state(
            format!(
                "A pré-condição contém requisitos contraditórios para {}",
                path.display()
            ),
            Some("O mesmo caminho não pode ser exigido e proibido".to_string()),
        ));
    }
    Ok(())
}

fn canonical_authorized_roots(roots: &[PathBuf]) -> Result<Vec<PathBuf>> {
    roots
        .iter()
        .map(|root| {
            ensure_absolute_without_parent(root, "raiz autorizada")?;
            let canonical = fs::canonicalize(root).map_err(|error| {
                Error::io("Falha ao resolver raiz autorizada", root.clone(), error)
            })?;
            let metadata = fs::metadata(&canonical).map_err(|error| {
                Error::io(
                    "Falha ao inspecionar raiz autorizada",
                    canonical.clone(),
                    error,
                )
            })?;
            if !metadata.is_dir() {
                return Err(Error::invalid_state(
                    format!("A raiz autorizada não é um diretório: {}", root.display()),
                    Some("Usar um diretório real".to_string()),
                ));
            }
            Ok(canonical)
        })
        .collect()
}

fn ensure_absolute_without_parent(path: &Path, description: &str) -> Result<()> {
    if !path.is_absolute() {
        return Err(Error::invalid_state(
            format!("O {description} precisa ser absoluto: {}", path.display()),
            Some("Usar um caminho absoluto".to_string()),
        ));
    }
    if path
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(Error::invalid_state(
            format!(
                "O {description} não pode conter componentes '..': {}",
                path.display()
            ),
            Some("Remover componentes '..'".to_string()),
        ));
    }
    Ok(())
}

fn ensure_authorized_path(path: &Path, authorized_roots: &[PathBuf]) -> Result<()> {
    let resolved = resolve_without_following_final(path)?;
    if authorized_roots
        .iter()
        .any(|root| resolved.starts_with(root))
    {
        return Ok(());
    }
    Err(Error::invalid_state(
        format!(
            "O caminho {} está fora das raízes autorizadas",
            path.display()
        ),
        Some("Selecionar uma instalação autorizada".to_string()),
    ))
}

fn resolve_without_following_final(path: &Path) -> Result<PathBuf> {
    let mut ancestor = path.parent().ok_or_else(|| {
        Error::invalid_state(
            format!(
                "O caminho {} não tem diretório pai autorizado",
                path.display()
            ),
            Some("Selecionar um caminho abaixo de uma raiz autorizada".to_string()),
        )
    })?;
    let mut suffix = Vec::new();

    loop {
        match fs::canonicalize(ancestor) {
            Ok(mut resolved) => {
                for component in suffix.iter().rev() {
                    resolved.push(component);
                }
                return Ok(resolved);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let name = ancestor.file_name().ok_or_else(|| {
                    Error::invalid_state(
                        format!("Não foi possível resolver o caminho {}", path.display()),
                        Some("O diretório pai deve existir".to_string()),
                    )
                })?;
                suffix.push(name.to_os_string());
                ancestor = ancestor.parent().ok_or_else(|| {
                    Error::invalid_state(
                        format!("Não foi possível resolver o caminho {}", path.display()),
                        Some("O diretório pai deve existir".to_string()),
                    )
                })?;
            }
            Err(error) => {
                return Err(Error::io(
                    "Falha ao resolver caminho autorizado",
                    path.to_path_buf(),
                    error,
                ));
            }
        }
    }
}

/// Cria um novo plano de reparo.
pub fn create_repair_plan(
    title: String,
    description: String,
    steps: Vec<RepairStep>,
    authorized_roots: Vec<PathBuf>,
) -> RepairPlan {
    RepairPlan {
        plan_id: uuid::Uuid::new_v4().to_string(),
        title,
        description,
        steps,
        global_preconditions: Vec::new(),
        authorized_roots,
    }
}

/// Verifica se o estado da transição é válido.
pub fn is_valid_transition(from: &TransactionState, to: &TransactionState) -> bool {
    matches!(
        (from, to),
        (TransactionState::Planned, TransactionState::PreflightPassed)
            | (
                TransactionState::PreflightPassed,
                TransactionState::BackedUp
            )
            | (
                TransactionState::BackedUp,
                TransactionState::AwaitingConfirmation
            )
            | (
                TransactionState::AwaitingConfirmation,
                TransactionState::Applying
            )
            | (TransactionState::Applying, TransactionState::Validating)
            | (TransactionState::Validating, TransactionState::Applying)
            | (TransactionState::Validating, TransactionState::Committed)
            | (TransactionState::Applying, TransactionState::RollingBack)
            | (TransactionState::Validating, TransactionState::RollingBack)
            | (
                TransactionState::AwaitingConfirmation,
                TransactionState::RollingBack
            )
            | (TransactionState::RollingBack, TransactionState::RolledBack)
            | (
                TransactionState::AwaitingConfirmation,
                TransactionState::Failed
            )
            | (TransactionState::Applying, TransactionState::Failed)
            | (TransactionState::Validating, TransactionState::Failed)
            | (TransactionState::RollingBack, TransactionState::Failed)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::OpenOptions;
    use std::path::PathBuf;

    #[test]
    fn test_transaction_creation() {
        let step = RepairStep {
            id: "step1".to_string(),
            description: "Test step".to_string(),
            affected_paths: vec![PathBuf::from("/tmp/test")],
            commands: vec![vec!["echo".to_string(), "hello".to_string()]],
            precondition: None,
            risk_level: RiskLevel::Low,
            rollback: None,
            validation: Some(StepValidation {
                description: "Validar etapa".to_string(),
                requirements: vec![PreflightRequirement::PathExists {
                    path: PathBuf::from("/tmp/test"),
                }],
            }),
        };

        let plan = create_repair_plan(
            "Test".to_string(),
            "Test description".to_string(),
            vec![step],
            vec![PathBuf::from("/tmp")],
        );
        let tx = Transaction::new(plan, Some("test-session".to_string()));

        assert_eq!(tx.state(), &TransactionState::Planned);
        assert_eq!(tx.session_id(), "test-session");
    }

    #[test]
    fn test_transaction_states_transition() {
        use TransactionState::*;
        let step = RepairStep {
            id: "step1".to_string(),
            description: "Test step".to_string(),
            affected_paths: vec![],
            commands: vec![],
            precondition: None,
            risk_level: RiskLevel::Low,
            rollback: None,
            validation: None,
        };
        let tmp = tempfile::tempdir().unwrap();
        let plan = create_repair_plan(
            "Test".to_string(),
            "Desc".to_string(),
            vec![step],
            vec![tmp.path().to_path_buf()],
        );
        let mut tx = Transaction::with_backup_root(
            plan,
            Some("test".to_string()),
            tmp.path().join("backup"),
        );

        tx.run_preflight().unwrap();
        assert_eq!(tx.state(), &PreflightPassed);

        tx.create_backup().unwrap();
        assert_eq!(tx.state(), &BackedUp);
    }

    #[test]
    fn test_backup_manifest_creation() {
        let tmp = tempfile::tempdir().unwrap();
        let test_file = tmp.path().join("test.txt");
        fs::write(&test_file, "conteúdo de teste").unwrap();

        let backup_root = tmp.path().join("backups");
        let step = RepairStep {
            id: "step1".to_string(),
            description: "Test".to_string(),
            affected_paths: vec![test_file.clone()],
            commands: vec![],
            precondition: None,
            risk_level: RiskLevel::Low,
            rollback: None,
            validation: None,
        };
        let plan = create_repair_plan(
            "Test".to_string(),
            "Desc".to_string(),
            vec![step],
            vec![tmp.path().to_path_buf()],
        );
        let mut tx = Transaction::with_backup_root(
            plan,
            Some("backup-test".to_string()),
            backup_root.clone(),
        );

        tx.run_preflight().unwrap();
        tx.create_backup().unwrap();

        let manifest = tx.backup_manifest();
        let files = &manifest.as_ref().unwrap().files;
        assert!(files.contains_key(&test_file));
        assert!(files[&test_file].existed_before);
    }

    #[test]
    fn test_retention_candidates_exclude_in_progress_backups() {
        let now = std::time::UNIX_EPOCH + Duration::from_secs(10_000_000);
        let backups = vec![
            BackupInfo {
                path: PathBuf::from("old"),
                created_at: now - Duration::from_secs(60 * 24 * 60 * 60),
                in_progress: false,
            },
            BackupInfo {
                path: PathBuf::from("recent"),
                created_at: now - Duration::from_secs(2 * 24 * 60 * 60),
                in_progress: false,
            },
            BackupInfo {
                path: PathBuf::from("newest"),
                created_at: now - Duration::from_secs(24 * 60 * 60),
                in_progress: false,
            },
            BackupInfo {
                path: PathBuf::from("active"),
                created_at: now - Duration::from_secs(90 * 24 * 60 * 60),
                in_progress: true,
            },
        ];
        let policy = BackupRetentionPolicy {
            max_age_days: 30,
            max_backups: 1,
        };

        assert_eq!(
            policy.candidates_to_remove(&backups, now),
            vec![PathBuf::from("recent"), PathBuf::from("old")]
        );
    }

    #[test]
    fn test_rollback_restores_file_timestamp() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("timestamp.txt");
        fs::write(&target, "original").unwrap();
        let expected_mtime = std::time::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
        fs::OpenOptions::new()
            .write(true)
            .open(&target)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(expected_mtime))
            .unwrap();
        let step = make_step("step1", vec![target.clone()], vec![]);
        let plan = create_repair_plan(
            "Teste".to_string(),
            "Desc".to_string(),
            vec![step],
            vec![tmp.path().to_path_buf()],
        );
        let mut tx = Transaction::with_backup_root(
            plan,
            Some("timestamp-test".to_string()),
            tmp.path().join("backup"),
        );
        tx.run_preflight().unwrap();
        tx.create_backup().unwrap();
        fs::write(&target, "modified").unwrap();
        authorize_plan(&mut tx);
        tx.apply_step("step1").unwrap();

        let result = tx.request_rollback("teste").unwrap();
        assert!(result.success);
        let restored_mtime = fs::metadata(&target).unwrap().modified().unwrap();
        assert_eq!(restored_mtime, expected_mtime);
    }

    #[test]
    fn test_recover_reads_manifest_and_ignores_truncated_final_record() {
        let tmp = tempfile::tempdir().unwrap();
        let backup_root = tmp.path().join("transaction");
        let step = make_step("step1", vec![], vec![]);
        let plan = create_repair_plan(
            "Teste".to_string(),
            "Desc".to_string(),
            vec![step],
            vec![tmp.path().to_path_buf()],
        );
        {
            let mut tx = Transaction::with_backup_root(
                plan.clone(),
                Some("recover-test".to_string()),
                backup_root.clone(),
            );
            tx.run_preflight().unwrap();
            tx.create_backup().unwrap();
            tx.request_confirmation("Confirmar?").unwrap();
        }

        let journal_path = backup_root.join("journal.jsonl");
        OpenOptions::new()
            .append(true)
            .open(&journal_path)
            .unwrap()
            .write_all(b"{truncated")
            .unwrap();

        let recovered = Transaction::recover(&backup_root).unwrap();
        assert_eq!(recovered.session_id, "recover-test");
        assert_eq!(recovered.repair_plan, plan);
        assert_eq!(recovered.state, TransactionState::AwaitingConfirmation);
        assert!(recovered.backup_manifest.is_some());
        assert_eq!(
            recovered.events.last().unwrap().state,
            TransactionState::AwaitingConfirmation
        );

        let mut resumed = Transaction::resume(&backup_root).unwrap();
        assert_eq!(resumed.state(), &TransactionState::BackedUp);
        resumed
            .request_confirmation("Confirmar novamente?")
            .unwrap();
        let fingerprint = plan_fingerprint(resumed.repair_plan());
        resumed.record_confirmation(fingerprint, true).unwrap();
    }

    #[test]
    fn test_resume_interrupted_step_requires_rollback() {
        let tmp = tempfile::tempdir().unwrap();
        let backup_root = tmp.path().join("transaction");
        let target = tmp.path().join("target");
        fs::write(&target, "original").unwrap();
        let step = make_step(
            "step1",
            vec![target.clone()],
            vec![vec!["false".to_string()]],
        );
        let plan = create_repair_plan(
            "Teste".to_string(),
            "Desc".to_string(),
            vec![step],
            vec![tmp.path().to_path_buf()],
        );
        {
            let mut tx = Transaction::with_backup_root(
                plan.clone(),
                Some("interrupted-test".to_string()),
                backup_root.clone(),
            );
            tx.run_preflight().unwrap();
            tx.create_backup().unwrap();
            tx.request_confirmation("Confirmar?").unwrap();
            let fingerprint = plan_fingerprint(tx.repair_plan());
            tx.record_confirmation(fingerprint, true).unwrap();
            tx.applied_steps.push("step1".to_string());
            tx.try_transition(
                TransactionState::Applying,
                TransactionEventType::StepStarted,
                "iniciada",
            )
            .unwrap();
        }

        let mut resumed = Transaction::resume(&backup_root).unwrap();
        assert!(resumed.apply_step("step1").is_err());
        let rollback = resumed.request_rollback("interrupção").unwrap();
        assert!(rollback.success);
        assert_eq!(fs::read_to_string(&target).unwrap(), "original");
    }

    #[test]
    fn test_resume_interrupted_rollback_can_finish_restoration() {
        let tmp = tempfile::tempdir().unwrap();
        let backup_root = tmp.path().join("transaction");
        let target = tmp.path().join("target");
        fs::write(&target, "original").unwrap();
        let step = make_step("step1", vec![target.clone()], vec![]);
        let plan = create_repair_plan(
            "Teste".to_string(),
            "Desc".to_string(),
            vec![step],
            vec![tmp.path().to_path_buf()],
        );
        {
            let mut tx = Transaction::with_backup_root(
                plan.clone(),
                Some("rollback-recovery-test".to_string()),
                backup_root.clone(),
            );
            tx.run_preflight().unwrap();
            tx.create_backup().unwrap();
            tx.request_confirmation("Confirmar?").unwrap();
            tx.record_confirmation(plan_fingerprint(tx.repair_plan()), true)
                .unwrap();
            tx.applied_steps.push("step1".to_string());
            tx.try_transition(
                TransactionState::Applying,
                TransactionEventType::StepStarted,
                "iniciada",
            )
            .unwrap();
            tx.try_transition(
                TransactionState::RollingBack,
                TransactionEventType::RollbackStarted,
                "rollback iniciado",
            )
            .unwrap();
        }

        let mut resumed = Transaction::resume(&backup_root).unwrap();
        assert_eq!(resumed.state(), &TransactionState::RollingBack);
        let rollback = resumed.request_rollback("retomar rollback").unwrap();
        assert!(rollback.success);
        assert_eq!(resumed.state(), &TransactionState::RolledBack);
        assert_eq!(fs::read_to_string(&target).unwrap(), "original");
    }

    #[test]
    fn test_repair_plan_creation() {
        let step = RepairStep {
            id: "step1".to_string(),
            description: "Test step".to_string(),
            affected_paths: vec![PathBuf::from("/tmp/test")],
            commands: vec![vec!["echo".to_string(), "hello".to_string()]],
            precondition: None,
            risk_level: RiskLevel::Low,
            rollback: None,
            validation: Some(StepValidation {
                description: "Validar etapa".to_string(),
                requirements: vec![PreflightRequirement::PathExists {
                    path: PathBuf::from("/tmp/test"),
                }],
            }),
        };

        let plan = create_repair_plan(
            "Teste".to_string(),
            "Descrição de teste".to_string(),
            vec![step],
            vec![PathBuf::from("/tmp")],
        );

        assert_eq!(plan.title, "Teste");
        assert_eq!(plan.steps.len(), 1);
        assert_eq!(plan.steps[0].id, "step1");
    }

    #[test]
    fn test_is_valid_transition() {
        assert!(is_valid_transition(
            &TransactionState::Planned,
            &TransactionState::PreflightPassed
        ));
        assert!(!is_valid_transition(
            &TransactionState::Committed,
            &TransactionState::RollingBack
        ));
        assert!(!is_valid_transition(
            &TransactionState::Committed,
            &TransactionState::Failed
        ));
        assert!(!is_valid_transition(
            &TransactionState::Planned,
            &TransactionState::Failed
        ));
        assert!(is_valid_transition(
            &TransactionState::Applying,
            &TransactionState::Failed
        ));
    }

    // ---------------------------------------------------------------------
    // Correções de segurança e de rollback (issues 1-5)
    // Todos os testes usam diretórios temporários; nenhum disco real é tocado.
    // ---------------------------------------------------------------------

    /// Cria uma etapa de reparo com os parâmetros informados.
    fn make_step(id: &str, affected_paths: Vec<PathBuf>, commands: Vec<Vec<String>>) -> RepairStep {
        let validation = if commands.is_empty() {
            None
        } else {
            Some(StepValidation {
                description: format!("Validar etapa {}", id),
                requirements: affected_paths
                    .iter()
                    .map(|path| PreflightRequirement::PathExists { path: path.clone() })
                    .collect(),
            })
        };
        RepairStep {
            id: id.to_string(),
            description: format!("Etapa {}", id),
            affected_paths,
            commands,
            precondition: None,
            risk_level: RiskLevel::High,
            rollback: None,
            validation,
        }
    }

    /// Cria uma transação com backup confinado ao diretório temporário.
    fn transaction_in(steps: Vec<RepairStep>, tmp: &Path, session: &str) -> Transaction {
        let plan = create_repair_plan(
            "Teste".to_string(),
            "Descrição".to_string(),
            steps,
            vec![tmp.to_path_buf()],
        );
        Transaction::with_backup_root(plan, Some(session.to_string()), tmp.join("backups"))
    }

    /// Issue 2: o backup deve ficar sempre dentro de `backup_dir`, nunca no
    /// caminho absoluto do arquivo vivo.
    #[test]
    fn test_backup_content_stays_inside_backup_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("etc").join("grub.cfg");
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, "conteúdo original").unwrap();

        let backup_root = tmp.path().join("backups");
        let step = make_step("step1", vec![target.clone()], vec![]);
        let plan = create_repair_plan(
            "Teste".to_string(),
            "Desc".to_string(),
            vec![step],
            vec![tmp.path().to_path_buf()],
        );
        let mut tx = Transaction::with_backup_root(
            plan,
            Some("backup-confine".to_string()),
            backup_root.clone(),
        );

        tx.run_preflight().unwrap();
        tx.create_backup().unwrap();

        let manifest = tx.backup_manifest();
        let manifest = manifest.as_ref().unwrap();
        let record = &manifest.files[&target];

        // O caminho armazenado é relativo.
        assert!(!record.backup_relative_path.is_absolute());
        assert!(record.backup_relative_path.starts_with("files"));

        // O arquivo de backup real fica sob backup_root.
        let backup_file = manifest.backup_dir.join(&record.backup_relative_path);
        assert!(
            backup_file.starts_with(&backup_root),
            "o backup deve ficar dentro de backup_root"
        );
        assert_ne!(backup_file, target, "o backup não pode ser o arquivo vivo");
        assert!(backup_file.exists());
        assert_eq!(
            fs::read_to_string(&backup_file).unwrap(),
            "conteúdo original"
        );

        // O arquivo vivo permanece intacto.
        assert_eq!(fs::read_to_string(&target).unwrap(), "conteúdo original");
    }

    /// Issue 2: componentes `..` são rejeitados poroconfinarem o backup.
    #[test]
    fn test_backup_rejects_paths_escaping_backup_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let escaping = tmp.path().join("..").join("fora.txt");

        let step = make_step("step1", vec![escaping.clone()], vec![]);
        let mut tx = transaction_in(vec![step], tmp.path(), "escape");

        let err = tx.run_preflight().unwrap_err();
        assert!(
            err.to_string().contains(".."),
            "caminho com '..' deveria ser rejeitado: {}",
            err
        );
    }

    /// Issue 3: `apply_step` recusa executar sem backup e sem confirmação
    /// humana explícita, e não produz efeitos colaterais.
    #[test]
    fn test_apply_step_refused_without_backup_or_confirmation() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("nao-deve-existir");

        let step = make_step(
            "step1",
            vec![target.clone()],
            vec![vec![
                "sh".to_string(),
                "-c".to_string(),
                format!("echo x > {}", target.display()),
            ]],
        );
        let mut tx = transaction_in(vec![step.clone()], tmp.path(), "no-confirm");

        // Estado Planned: sem preflight, sem backup e sem confirmação.
        let err = tx.apply_step("step1").unwrap_err();
        assert!(err.to_string().contains("AwaitingConfirmation"));
        assert!(
            !target.exists(),
            "nenhum comando deve rodar antes do backup"
        );
        assert_eq!(tx.state(), &TransactionState::Planned);

        // Preflight e backup feitos, mas a confirmação ainda não foi solicitada.
        tx.run_preflight().unwrap();
        tx.create_backup().unwrap();
        let err = tx.apply_step("step1").unwrap_err();
        assert!(err.to_string().contains("AwaitingConfirmation"));
        assert!(
            !target.exists(),
            "nenhum comando deve rodar sem confirmação"
        );

        // Diálogo aberto, porém sem resposta do usuário: a confirmação
        // explícita continua sendo exigida.
        let dialog = tx.request_confirmation("Confirmar?").unwrap();
        assert_eq!(tx.state(), &TransactionState::AwaitingConfirmation);
        let err = tx.apply_step("step1").unwrap_err();
        assert!(err.to_string().contains("confirmação explícita do plano"));
        assert!(!target.exists());

        // Confirmação explícita concedida: a etapa passa a ser executável.
        tx.record_confirmation(dialog.fingerprint, true).unwrap();
        tx.apply_step("step1").unwrap();
        assert!(target.exists());
        assert_eq!(tx.state(), &TransactionState::Validating);
    }

    /// Issue 3: confirmação recusada mantém a etapa bloqueada.
    #[test]
    fn test_confirmation_flow_requires_valid_state() {
        let tmp = tempfile::tempdir().unwrap();
        let step = make_step("step1", vec![], vec![]);
        let mut tx = transaction_in(vec![step], tmp.path(), "confirm-state");

        // Fora de `BackedUp` a confirmação não pode ser solicitada.
        assert!(tx.request_confirmation("Confirmar?").is_err());
        // Resposta fora de `AwaitingConfirmation` é recusada.
        assert!(tx.record_confirmation(0, true).is_err());

        tx.run_preflight().unwrap();
        tx.create_backup().unwrap();
        let dialog = tx.request_confirmation("Confirmar?").unwrap();
        assert_eq!(tx.state(), &TransactionState::AwaitingConfirmation);

        tx.record_confirmation(dialog.fingerprint, false).unwrap();
    }

    /// Issue 4: uma etapa que falha depois de comandos já executados precisa
    /// ter o conteúdo restaurado.
    #[test]
    fn test_partial_step_failure_restores_backup() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("target.conf");
        fs::write(&target, "original").unwrap();

        let step = make_step(
            "step1",
            vec![target.clone()],
            vec![
                vec![
                    "sh".to_string(),
                    "-c".to_string(),
                    format!("echo modificado > {}", target.display()),
                ],
                vec!["sh".to_string(), "-c".to_string(), "exit 3".to_string()],
            ],
        );
        let mut tx = transaction_in(vec![step.clone()], tmp.path(), "partial");

        tx.run_preflight().unwrap();
        tx.create_backup().unwrap();
        let dialog = tx.request_confirmation("Confirmar?").unwrap();
        tx.record_confirmation(dialog.fingerprint, true).unwrap();

        assert!(tx.apply_step("step1").is_err(), "a etapa deveria falhar");
        assert_eq!(tx.state(), &TransactionState::RolledBack);

        // O primeiro comando já havia modificado o arquivo: o rollback
        // automático precisa restaurar o conteúdo original.
        assert_eq!(
            fs::read_to_string(&target).unwrap(),
            "original",
            "o rollback deveria restaurar o arquivo alterado parcialmente"
        );
    }

    /// Issues 4 e 5: arquivo criado por um comando antes da falha é removido.
    #[test]
    fn test_partial_step_failure_removes_created_file() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("novo.conf");

        let step = make_step(
            "step1",
            vec![target.clone()],
            vec![
                vec![
                    "sh".to_string(),
                    "-c".to_string(),
                    format!("echo criado > {}", target.display()),
                ],
                vec!["sh".to_string(), "-c".to_string(), "exit 3".to_string()],
            ],
        );
        let mut tx = transaction_in(vec![step.clone()], tmp.path(), "partial-new");

        tx.run_preflight().unwrap();
        tx.create_backup().unwrap();
        let dialog = tx.request_confirmation("Confirmar?").unwrap();
        tx.record_confirmation(dialog.fingerprint, true).unwrap();

        assert!(tx.apply_step("step1").is_err());
        assert!(
            !target.exists(),
            "arquivo criado antes da falha deveria ser removido no rollback"
        );
    }

    /// Issue 5: rollback remove caminhos que não existiam antes do reparo.
    #[test]
    fn test_rollback_removes_file_created_during_repair() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("novo.conf");

        let step = make_step("step1", vec![target.clone()], vec![]);
        let mut tx = transaction_in(vec![step], tmp.path(), "created-file");

        tx.run_preflight().unwrap();
        tx.create_backup().unwrap();
        assert!(
            !tx.backup_manifest().as_ref().unwrap().files[&target].existed_before,
            "caminho inexistente não deveria ser marcado como preexistente"
        );

        // Simula a criação do arquivo durante a aplicação do reparo.
        fs::write(&target, "criado pelo reparo").unwrap();

        let dialog = tx.request_confirmation("Confirmar?").unwrap();
        tx.record_confirmation(dialog.fingerprint, true).unwrap();
        tx.apply_step("step1").unwrap();
        let result = tx.request_rollback("falha simulada").unwrap();

        assert!(result.success, "o rollback deveria ter sucesso");
        assert!(
            !target.exists(),
            "arquivo criado durante o reparo deveria ser removido"
        );
        assert_eq!(tx.state(), &TransactionState::RolledBack);
    }

    /// Rollback restaura o conteúdo original de um arquivo preexistente.
    #[test]
    fn test_rollback_restores_original_content() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("alvo.conf");
        fs::write(&target, "original").unwrap();

        let step = make_step("step1", vec![target.clone()], vec![]);
        let mut tx = transaction_in(vec![step], tmp.path(), "restore");

        tx.run_preflight().unwrap();
        tx.create_backup().unwrap();

        // Simula a alteração do arquivo durante o reparo.
        fs::write(&target, "alterado").unwrap();

        let dialog = tx.request_confirmation("Confirmar?").unwrap();
        tx.record_confirmation(dialog.fingerprint, true).unwrap();
        tx.apply_step("step1").unwrap();
        let result = tx.request_rollback("falha simulada").unwrap();

        assert!(result.success);
        assert_eq!(fs::read_to_string(&target).unwrap(), "original");
    }

    /// A transição de estados é validada: commit fora de `Validating` falha.
    #[test]
    fn test_commit_rejected_outside_validating_state() {
        let tmp = tempfile::tempdir().unwrap();
        let step = make_step("step1", vec![], vec![]);
        let mut tx = transaction_in(vec![step], tmp.path(), "commit");

        assert!(tx.commit().is_err());
        assert_eq!(tx.state(), &TransactionState::Planned);
    }

    fn authorize_plan(tx: &mut Transaction) {
        let dialog = tx.request_confirmation("Plano revisado").unwrap();
        tx.record_confirmation(dialog.fingerprint, true).unwrap();
    }

    #[test]
    fn test_apply_step_only_accepts_next_planned_step_and_commit_waits() {
        let tmp = tempfile::tempdir().unwrap();
        let steps = vec![
            make_step("first", vec![], vec![]),
            make_step("second", vec![], vec![]),
        ];
        let mut tx = transaction_in(steps, tmp.path(), "ordered");
        tx.run_preflight().unwrap();
        tx.create_backup().unwrap();
        authorize_plan(&mut tx);

        assert!(tx.apply_step("second").is_err());
        assert_eq!(tx.state(), &TransactionState::AwaitingConfirmation);
        tx.apply_step("first").unwrap();
        assert!(tx.commit().is_err());
        tx.apply_step("second").unwrap();
        tx.commit().unwrap();
        assert_eq!(tx.state(), &TransactionState::Committed);
    }

    #[test]
    fn test_apply_step_rejects_unknown_step_id() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("must-not-exist");
        let step = make_step(
            "planned",
            vec![target.clone()],
            vec![vec!["touch".to_string(), target.display().to_string()]],
        );
        let mut tx = transaction_in(vec![step], tmp.path(), "unknown-step");
        tx.run_preflight().unwrap();
        tx.create_backup().unwrap();
        authorize_plan(&mut tx);

        assert!(tx.apply_step("unplanned").is_err());
        assert!(!target.exists());
        assert_eq!(tx.state(), &TransactionState::AwaitingConfirmation);
    }

    #[test]
    fn test_spawn_failure_rolls_back_partial_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("existing.conf");
        fs::write(&target, "original").unwrap();
        let step = make_step(
            "spawn-fails",
            vec![target.clone()],
            vec![
                vec![
                    "sh".to_string(),
                    "-c".to_string(),
                    format!("printf changed > {}", target.display()),
                ],
                vec!["/missing/cbr-command".to_string()],
            ],
        );
        let mut tx = transaction_in(vec![step], tmp.path(), "spawn-failure");
        tx.run_preflight().unwrap();
        tx.create_backup().unwrap();
        authorize_plan(&mut tx);

        assert!(tx.apply_step("spawn-fails").is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "original");
        assert_eq!(tx.state(), &TransactionState::RolledBack);
    }

    #[test]
    fn test_command_timeout_rolls_back_and_bounds_output() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("timeout.conf");
        fs::write(&target, "original").unwrap();
        let step = make_step(
            "times-out",
            vec![target.clone()],
            vec![
                vec![
                    "sh".to_string(),
                    "-c".to_string(),
                    format!("printf changed > {}", target.display()),
                ],
                vec!["/bin/sleep".to_string(), "2".to_string()],
            ],
        );
        let mut tx = transaction_in(vec![step], tmp.path(), "timeout")
            .with_command_timeout(Duration::from_millis(50));
        tx.run_preflight().unwrap();
        tx.create_backup().unwrap();
        authorize_plan(&mut tx);

        let error = tx.apply_step("times-out").unwrap_err();
        assert!(error.to_string().contains("timeout"));
        assert_eq!(fs::read_to_string(&target).unwrap(), "original");
        assert_eq!(tx.state(), &TransactionState::RolledBack);
    }

    #[test]
    fn test_command_output_drain_is_bounded_per_poll() {
        struct FiniteReader {
            remaining: usize,
            bytes_read: usize,
        }

        impl std::io::Read for FiniteReader {
            fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
                if self.remaining == 0 {
                    return Ok(0);
                }
                let bytes = buffer.len().min(self.remaining);
                buffer[..bytes].fill(b'x');
                self.remaining -= bytes;
                self.bytes_read += bytes;
                Ok(bytes)
            }
        }

        let mut reader = FiniteReader {
            remaining: 1024 * 1024,
            bytes_read: 0,
        };
        let mut output = Vec::new();
        let mut reached_eof = false;

        drain_command_output(
            &mut reader,
            &mut output,
            &mut reached_eof,
            MAX_COMMAND_OUTPUT_BYTES,
        )
        .unwrap();

        assert!(
            reader.bytes_read <= 64 * 1024,
            "uma leitura contínua pode monopolizar o timeout: {} bytes",
            reader.bytes_read
        );
        assert!(!reached_eof);
    }

    #[test]
    fn test_rollback_command_failure_ends_in_failed() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("rollback.conf");
        fs::write(&target, "original").unwrap();
        let mut step = make_step(
            "rollback-fails",
            vec![target.clone()],
            vec![vec!["/missing/cbr-command".to_string()]],
        );
        step.rollback = Some(RollbackInstruction {
            description: "rollback command that cannot start".to_string(),
            restore_paths: vec![target.clone()],
            commands: vec![vec!["/missing/cbr-rollback".to_string()]],
        });
        let mut tx = transaction_in(vec![step], tmp.path(), "rollback-failure");
        tx.run_preflight().unwrap();
        tx.create_backup().unwrap();
        authorize_plan(&mut tx);

        assert!(tx.apply_step("rollback-fails").is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "original");
        assert_eq!(tx.state(), &TransactionState::Failed);
    }

    #[test]
    fn test_backup_records_original_owner() {
        use std::os::unix::fs::MetadataExt;

        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("owner.txt");
        fs::write(&target, "owner").unwrap();
        let original = fs::metadata(&target).unwrap();
        let step = make_step("owner", vec![target.clone()], vec![]);
        let mut tx = transaction_in(vec![step], tmp.path(), "owner");
        tx.run_preflight().unwrap();
        tx.create_backup().unwrap();

        let record = &tx.backup_manifest().as_ref().unwrap().files[&target];
        assert_eq!(
            record.owner,
            Some(FileOwner {
                uid: original.uid(),
                gid: original.gid(),
            })
        );
    }

    #[test]
    fn test_rollback_restores_symlink_without_following_target() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("link");
        let original_target = PathBuf::from("original-destination");
        std::os::unix::fs::symlink(&original_target, &target).unwrap();
        let step = make_step("link", vec![target.clone()], vec![]);
        let mut tx = transaction_in(vec![step], tmp.path(), "symlink");
        tx.run_preflight().unwrap();
        tx.create_backup().unwrap();
        authorize_plan(&mut tx);
        fs::remove_file(&target).unwrap();
        fs::write(&target, "not a link").unwrap();
        tx.apply_step("link").unwrap();

        let result = tx.request_rollback("restore link").unwrap();
        assert!(result.success);
        assert_eq!(fs::read_link(&target).unwrap(), original_target);
    }

    #[test]
    fn test_copy_file_verified_rejects_symlink_source() {
        let tmp = tempfile::tempdir().unwrap();
        let payload = tmp.path().join("payload");
        fs::write(&payload, "conteudo externo").unwrap();
        let source = tmp.path().join("source-link");
        std::os::unix::fs::symlink(&payload, &source).unwrap();
        let roots = prepare_authorized_roots(&[tmp.path().to_path_buf()]).unwrap();
        let authorized_path = PathUnderRoot::new(&source, &roots).unwrap();
        let target = authorized_path.target(false).unwrap().unwrap();

        let error = target.open_regular().unwrap_err();

        assert!(error.to_string().contains("symlink"));
    }

    #[test]
    fn test_restore_rejects_symlink_backup_source() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("target");
        let payload = tmp.path().join("payload");
        let backup_root = tmp.path().join("backup");
        fs::write(&target, "conteudo atual").unwrap();
        fs::write(&payload, "conteudo original").unwrap();
        let roots = prepare_authorized_roots(&[tmp.path().to_path_buf()]).unwrap();
        let authorized_path = PathUnderRoot::new(&target, &roots).unwrap();
        let authorized_target = authorized_path.target(false).unwrap().unwrap();
        let backup_root_handle = DirectoryHandle::open_absolute(&backup_root, true).unwrap();
        backup_root_handle
            .create_child_dir(std::ffi::OsStr::new("files"))
            .unwrap();
        std::os::unix::fs::symlink(&payload, backup_root.join("files").join("backup-link"))
            .unwrap();
        let record = BackupFileRecord {
            hash: Some(stable_hash_bytes(b"conteudo original")),
            size: fs::metadata(&payload).unwrap().len(),
            perms: "600".to_string(),
            owner: None,
            mtime: None,
            atime: None,
            kind: BackupEntryKind::File,
            link_target: None,
            backup_relative_path: PathBuf::from("files/backup-link"),
            existed_before: true,
            last_observed_state: None,
        };

        let error =
            Transaction::restore_one(&authorized_target, &record, &backup_root_handle).unwrap_err();

        assert!(error.to_string().contains("symlink"));
        assert_eq!(fs::read_to_string(&target).unwrap(), "conteudo atual");
    }

    #[test]
    fn test_restore_does_not_apply_metadata_to_replaced_published_name() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("target");
        let published = tmp.path().join("published");
        let backup_root = tmp.path().join("backup");
        fs::write(&target, "changed").unwrap();
        let roots = prepare_authorized_roots(&[tmp.path().to_path_buf()]).unwrap();
        let authorized_path = PathUnderRoot::new(&target, &roots).unwrap();
        let authorized_target = authorized_path.target(false).unwrap().unwrap();
        let backup_root_handle = DirectoryHandle::open_absolute(&backup_root, true).unwrap();
        backup_root_handle
            .create_child_dir(std::ffi::OsStr::new("files"))
            .unwrap();
        fs::write(backup_root.join("files").join("original"), "original").unwrap();
        let record = BackupFileRecord {
            hash: Some(stable_hash_bytes(b"original")),
            size: 8,
            perms: "600".to_string(),
            owner: None,
            mtime: None,
            atime: None,
            kind: BackupEntryKind::File,
            link_target: None,
            backup_relative_path: PathBuf::from("files/original"),
            existed_before: true,
            last_observed_state: None,
        };
        let hook_target = target.clone();
        let _guard = install_test_hook(move |point| {
            if point == "after_restore_publish" {
                fs::rename(&hook_target, &published).unwrap();
                fs::write(&hook_target, "external-sentinel").unwrap();
                fs::set_permissions(&hook_target, fs::Permissions::from_mode(0o640)).unwrap();
                true
            } else {
                false
            }
        });

        let _ = Transaction::restore_one(&authorized_target, &record, &backup_root_handle);

        let sentinel_mode = fs::symlink_metadata(&target).unwrap().permissions().mode() & 0o7777;
        assert_eq!(
            sentinel_mode, 0o640,
            "metadados do arquivo substituído não podem ser alterados"
        );
    }

    #[test]
    fn test_backup_rejects_source_replaced_after_metadata_capture() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("target");
        let original = tmp.path().join("target-original");
        fs::write(&target, "original").unwrap();
        let step = make_step("backup-source-race", vec![target.clone()], vec![]);
        let mut tx = transaction_in(vec![step], tmp.path(), "backup-source-race");
        tx.run_preflight().unwrap();
        let hook_target = target.clone();
        let hook_original = original.clone();
        let _guard = install_test_hook(move |point| {
            if point == "after_backup_metadata" {
                fs::rename(&hook_target, &hook_original).unwrap();
                fs::write(&hook_target, "replacement").unwrap();
                true
            } else {
                false
            }
        });

        let error = tx.create_backup().unwrap_err();

        assert!(
            error.to_string().contains("identidade"),
            "a troca do alvo deve invalidar o backup: {error}"
        );
    }

    #[test]
    fn test_resume_does_not_truncate_symlink_replaced_after_recovery() {
        let tmp = tempfile::tempdir().unwrap();
        let backup_root = tmp.path().join("backups");
        let step = make_step("resume-race", vec![], vec![]);
        let mut tx = transaction_in(vec![step], tmp.path(), "resume-race");
        tx.run_preflight().unwrap();
        tx.create_backup().unwrap();
        let journal = backup_root.join("journal.jsonl");
        let original_journal = backup_root.join("journal-original.jsonl");
        let outside = tmp.path().join("outside-journal");
        fs::write(&outside, "external-sentinel").unwrap();
        let hook_journal = journal.clone();
        let hook_original = original_journal.clone();
        let hook_outside = outside.clone();
        let _guard = install_test_hook(move |point| {
            if point == "after_recover" {
                fs::rename(&hook_journal, &hook_original).unwrap();
                std::os::unix::fs::symlink(&hook_outside, &hook_journal).unwrap();
                true
            } else {
                false
            }
        });

        let error = Transaction::resume(&backup_root).unwrap_err();

        assert!(
            error.to_string().contains("symlink"),
            "a retomada deve recusar o journal substituído: {error}"
        );
        assert_eq!(fs::read_to_string(&outside).unwrap(), "external-sentinel");
    }

    #[test]
    fn test_backup_rejects_internal_files_directory_replaced_during_copy() {
        let tmp = tempfile::tempdir().unwrap();
        let backup_root = tmp.path().join("backups");
        let files = backup_root.join("files");
        let moved_files = backup_root.join("files-original");
        let outside = tmp.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        let target = tmp.path().join("target");
        fs::write(&target, "original").unwrap();
        let step = make_step("files-race", vec![target], vec![]);
        let mut tx = transaction_in(vec![step], tmp.path(), "files-race");
        tx.run_preflight().unwrap();
        let hook_files = files.clone();
        let hook_moved = moved_files.clone();
        let hook_outside = outside.clone();
        let _guard = install_test_hook(move |point| {
            if point == "after_backup_copy" {
                fs::rename(&hook_files, &hook_moved).unwrap();
                std::os::unix::fs::symlink(&hook_outside, &hook_files).unwrap();
                true
            } else {
                false
            }
        });

        let error = tx.create_backup().unwrap_err();

        assert!(
            error.to_string().contains("identidade"),
            "a troca de files/ deve invalidar o backup: {error}"
        );
        assert!(
            fs::read_dir(&outside).unwrap().next().is_none(),
            "nenhum backup pode ser publicado fora da raiz da transação"
        );
    }

    fn recovery_state(
        session_id: &str,
        phase: RecoveryPhase,
        applied_step_ids: Vec<&str>,
    ) -> PersistedRecoveryState {
        PersistedRecoveryState {
            format_version: RECOVERY_STATE_VERSION,
            session_id: session_id.to_string(),
            phase,
            applied_step_ids: applied_step_ids.into_iter().map(str::to_string).collect(),
            updated_at: "2026-11-20T12:00:00Z".to_string(),
        }
    }

    #[test]
    fn test_recovery_state_round_trip_preserves_private_mode() {
        let tmp = tempfile::tempdir().unwrap();
        let backup_root = tmp.path().join("backup");
        let root = DirectoryHandle::open_absolute(&backup_root, true).unwrap();
        let state = recovery_state("session", RecoveryPhase::Applying, vec!["step1"]);

        write_recovery_state_at(&root, &state).unwrap();

        let recovered = read_recovery_state_at(&root, "session").unwrap().unwrap();
        assert_eq!(recovered, state);
        let mode = fs::metadata(backup_root.join("recovery-state.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o7777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn test_recovery_state_read_refuses_symlink() {
        let tmp = tempfile::tempdir().unwrap();
        let backup_root = tmp.path().join("backup");
        let outside = tmp.path().join("outside");
        fs::write(&outside, "external-sentinel").unwrap();
        let root = DirectoryHandle::open_absolute(&backup_root, true).unwrap();
        std::os::unix::fs::symlink(&outside, backup_root.join("recovery-state.json")).unwrap();

        let error = read_recovery_state_at(&root, "session").unwrap_err();

        assert!(error.to_string().contains("symlink"));
        assert_eq!(fs::read_to_string(&outside).unwrap(), "external-sentinel");
    }

    #[test]
    fn test_reconcile_recovery_state_without_marker_uses_journal() {
        let planned_steps = vec![
            make_step("step1", vec![], vec![]),
            make_step("step2", vec![], vec![]),
        ];

        let (state, applied_step_ids) = reconcile_recovery_state(
            &TransactionState::Applying,
            &["step1".to_string()],
            None,
            "session",
            &planned_steps,
        )
        .unwrap();

        assert_eq!(state, TransactionState::Applying);
        assert_eq!(applied_step_ids, vec!["step1".to_string()]);
    }

    #[test]
    fn test_reconcile_recovery_state_uses_write_ahead_applied_steps() {
        let planned_steps = vec![
            make_step("step1", vec![], vec![]),
            make_step("step2", vec![], vec![]),
        ];
        let marker = recovery_state("session", RecoveryPhase::Applying, vec!["step1", "step2"]);

        let (state, applied_step_ids) = reconcile_recovery_state(
            &TransactionState::Applying,
            &["step1".to_string()],
            Some(&marker),
            "session",
            &planned_steps,
        )
        .unwrap();

        assert_eq!(state, TransactionState::Applying);
        assert_eq!(
            applied_step_ids,
            vec!["step1".to_string(), "step2".to_string()]
        );
    }

    #[test]
    fn test_reconcile_recovery_state_uses_terminal_journal_after_marker_lag() {
        let planned_steps = vec![make_step("step1", vec![], vec![])];
        let marker = recovery_state("session", RecoveryPhase::Applying, vec!["step1"]);

        let (state, applied_step_ids) = reconcile_recovery_state(
            &TransactionState::RolledBack,
            &["step1".to_string()],
            Some(&marker),
            "session",
            &planned_steps,
        )
        .unwrap();

        assert_eq!(state, TransactionState::RolledBack);
        assert_eq!(applied_step_ids, vec!["step1".to_string()]);
    }

    #[test]
    fn test_reconcile_recovery_state_uses_terminal_marker_after_journal_failure() {
        let planned_steps = vec![make_step("step1", vec![], vec![])];
        let marker = recovery_state("session", RecoveryPhase::Failed, vec!["step1"]);

        let (state, applied_step_ids) = reconcile_recovery_state(
            &TransactionState::Applying,
            &["step1".to_string()],
            Some(&marker),
            "session",
            &planned_steps,
        )
        .unwrap();

        assert_eq!(state, TransactionState::Failed);
        assert_eq!(applied_step_ids, vec!["step1".to_string()]);
    }

    #[test]
    fn test_reconcile_recovery_state_rejects_conflicting_terminal_states() {
        let planned_steps = vec![make_step("step1", vec![], vec![])];
        let marker = recovery_state("session", RecoveryPhase::RolledBack, vec!["step1"]);

        let error = reconcile_recovery_state(
            &TransactionState::Failed,
            &["step1".to_string()],
            Some(&marker),
            "session",
            &planned_steps,
        )
        .unwrap_err();

        assert!(error.to_string().contains("conflito"));
    }

    #[test]
    fn test_reconcile_recovery_state_rejects_shorter_marker_scope() {
        let planned_steps = vec![make_step("step1", vec![], vec![])];
        let marker = recovery_state("session", RecoveryPhase::Applying, vec![]);

        let error = reconcile_recovery_state(
            &TransactionState::Applying,
            &["step1".to_string()],
            Some(&marker),
            "session",
            &planned_steps,
        )
        .unwrap_err();

        assert!(error.to_string().contains("escopo"));
    }

    #[test]
    fn test_apply_step_marker_write_failure_prevents_command() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("target");
        let command_sentinel = tmp.path().join("command-ran");
        fs::write(&target, "original").unwrap();
        let step = make_step(
            "marker-write-failure",
            vec![target.clone()],
            vec![vec![
                "/bin/cp".to_string(),
                target.display().to_string(),
                command_sentinel.display().to_string(),
            ]],
        );
        let mut tx = transaction_in(vec![step], tmp.path(), "marker-write-failure");
        tx.run_preflight().unwrap();
        tx.create_backup().unwrap();
        let dialog = tx.request_confirmation("confirmar").unwrap();
        tx.record_confirmation(dialog.fingerprint, true).unwrap();
        fs::create_dir(tx.backup_root.join("recovery-state.json")).unwrap();

        let error = tx.apply_step("marker-write-failure").unwrap_err();

        assert!(
            error.to_string().contains("recovery-state.json"),
            "erro do marker: {error}"
        );
        assert!(
            !command_sentinel.exists(),
            "o comando não pode executar sem o marker write-ahead"
        );
    }

    #[test]
    fn test_journal_append_failure_during_rollback_persists_failed_marker() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("target");
        let changed_source = tmp.path().join("changed-source");
        fs::write(&target, "original").unwrap();
        fs::write(&changed_source, "changed").unwrap();
        let backup_root = tmp.path().join("backups");
        let journal_path = backup_root.join("journal.jsonl");
        let step = make_step(
            "rollback-journal-failure",
            vec![target.clone()],
            vec![
                vec![
                    "/bin/cp".to_string(),
                    changed_source.display().to_string(),
                    target.display().to_string(),
                ],
                vec!["/bin/false".to_string()],
            ],
        );
        let mut tx = transaction_in(vec![step], tmp.path(), "rollback-journal-failure");
        tx.run_preflight().unwrap();
        tx.create_backup().unwrap();
        let dialog = tx.request_confirmation("confirmar").unwrap();
        tx.record_confirmation(dialog.fingerprint, true).unwrap();
        let original_journal = fs::read(&journal_path).unwrap();
        let hook_journal = journal_path.clone();
        let append_count = std::sync::atomic::AtomicUsize::new(0);
        let _guard = install_test_hook(move |point| {
            if point != "before_journal_append" {
                return false;
            }
            if append_count.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1 {
                fs::remove_file(&hook_journal).unwrap();
                fs::create_dir(&hook_journal).unwrap();
                true
            } else {
                false
            }
        });

        let error = tx.apply_step("rollback-journal-failure").unwrap_err();

        assert!(error.to_string().contains("false"));
        assert_eq!(fs::read_to_string(&target).unwrap(), "original");
        let marker: serde_json::Value =
            serde_json::from_slice(&fs::read(backup_root.join("recovery-state.json")).unwrap())
                .unwrap();
        assert_eq!(marker["phase"], "failed");

        fs::remove_dir(&journal_path).unwrap();
        fs::write(&journal_path, original_journal).unwrap();
        fs::set_permissions(&journal_path, fs::Permissions::from_mode(0o600)).unwrap();
        let recovered = Transaction::recover(&backup_root).unwrap();
        assert_eq!(recovered.state, TransactionState::Failed);
    }

    #[test]
    fn test_marker_rolling_back_blocks_reapply_and_allows_rollback() {
        let tmp = tempfile::tempdir().unwrap();
        let step = make_step("marker-rolling-back", vec![], vec![]);
        let backup_root = tmp.path().join("backups");
        {
            let mut tx = transaction_in(vec![step.clone()], tmp.path(), "marker-rolling-back");
            tx.run_preflight().unwrap();
            tx.create_backup().unwrap();
            tx.request_confirmation("confirmar").unwrap();
            let root = DirectoryHandle::open_absolute(&backup_root, false).unwrap();
            write_recovery_state_at(
                &root,
                &recovery_state(tx.session_id(), RecoveryPhase::RollingBack, vec![]),
            )
            .unwrap();
        }

        let mut resumed = Transaction::resume(&backup_root).unwrap();

        assert_eq!(resumed.state(), &TransactionState::RollingBack);
        let error = resumed.apply_step("marker-rolling-back").unwrap_err();
        assert!(error.to_string().contains("rollback"));
        assert!(
            resumed
                .request_rollback("concluir rollback")
                .unwrap()
                .success
        );
    }

    #[test]
    fn test_marker_session_mismatch_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let backup_root = tmp.path().join("backup");
        let root = DirectoryHandle::open_absolute(&backup_root, true).unwrap();
        write_recovery_state_at(
            &root,
            &recovery_state("session-original", RecoveryPhase::Applying, vec![]),
        )
        .unwrap();

        let error = read_recovery_state_at(&root, "outra-sessao").unwrap_err();

        assert!(error.to_string().contains("outra sessão"));
    }

    #[test]
    fn test_marker_version_mismatch_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let backup_root = tmp.path().join("backup");
        let root = DirectoryHandle::open_absolute(&backup_root, true).unwrap();
        let mut state = recovery_state("session", RecoveryPhase::Applying, vec![]);
        state.format_version = RECOVERY_STATE_VERSION + 1;

        let error = write_recovery_state_at(&root, &state).unwrap_err();

        assert!(error.to_string().contains("Versão"));
    }

    #[test]
    fn test_marker_symlink_is_rejected_without_touching_target() {
        let tmp = tempfile::tempdir().unwrap();
        let backup_root = tmp.path().join("backup");
        let outside = tmp.path().join("outside");
        fs::write(&outside, "external-sentinel").unwrap();
        let root = DirectoryHandle::open_absolute(&backup_root, true).unwrap();
        std::os::unix::fs::symlink(&outside, backup_root.join("recovery-state.json")).unwrap();

        let error = read_recovery_state_at(&root, "session").unwrap_err();

        assert!(error.to_string().contains("symlink"));
        assert_eq!(fs::read_to_string(&outside).unwrap(), "external-sentinel");
    }

    /// Rollback pai/filho: caminhos criados durante o reparo (diretório pai e
    /// arquivo filho) devem ser restaurados na ordem filha→pai para evitar
    /// diretório pai órfão. Verifica failed_paths e o estado final da árvore.
    #[test]
    fn test_rollback_parent_child_preserves_original_tree() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let parent = root.join("parent");
        let child = parent.join("child.txt");

        // Estado original: nem parent nem child existem.
        // A etapa cria ambos durante a aplicação.
        let step = RepairStep {
            id: "step1".to_string(),
            description: "Cria árvore pai/filho".to_string(),
            affected_paths: vec![parent.clone(), child.clone()],
            commands: vec![
                vec!["mkdir".to_string(), parent.display().to_string()],
                vec![
                    "sh".to_string(),
                    "-c".to_string(),
                    format!("echo criado > {}", child.display()),
                ],
            ],
            precondition: None,
            risk_level: RiskLevel::High,
            rollback: None,
            validation: Some(StepValidation {
                description: "Validar etapa".to_string(),
                requirements: vec![
                    PreflightRequirement::PathExists {
                        path: parent.clone(),
                    },
                    PreflightRequirement::PathExists {
                        path: child.clone(),
                    },
                ],
            }),
        };

        let plan = create_repair_plan(
            "Teste pai/filho".to_string(),
            "Desc".to_string(),
            vec![step],
            vec![root.to_path_buf()],
        );
        let mut tx = Transaction::with_backup_root(
            plan,
            Some("parent-child".to_string()),
            root.join("backups"),
        );
        tx.run_preflight().unwrap();
        tx.create_backup().unwrap();

        // Ambos os caminhos não existiam antes do reparo.
        let manifest = tx.backup_manifest().as_ref().unwrap();
        assert!(!manifest.files[&parent].existed_before);
        assert!(!manifest.files[&child].existed_before);

        // Aplica a etapa (cria parent/ e parent/child.txt).
        let dialog = tx.request_confirmation("Confirmar").unwrap();
        tx.record_confirmation(dialog.fingerprint, true).unwrap();
        tx.apply_step("step1").unwrap();
        assert!(parent.is_dir(), "parent deve existir após aplicar");
        assert!(child.is_file(), "child deve existir após aplicar");

        // Rollback: remove child primeiro, depois o diretório parent agora vazio.
        let result = tx.request_rollback("falha simulada").unwrap();
        assert!(
            result.success,
            "rollback deveria ter sucesso, failed_paths: {:?}",
            result.failed_paths
        );
        assert!(
            result.failed_paths.is_empty(),
            "não deveria haver failed_paths: {:?}",
            result.failed_paths
        );

        // Árvore final corresponde ao estado original: nem parent nem child existem.
        assert!(
            !parent.exists(),
            "diretório pai não deve ficar órfão após rollback"
        );
        assert!(
            !child.exists(),
            "arquivo filho não deve existir após rollback"
        );
        assert_eq!(tx.state(), &TransactionState::RolledBack);
    }

    /// Rollback pai/filho com pai preexistente e filho criado durante o reparo.
    /// O filho deve ser removido sem afetar o diretório pai preexistente.
    #[test]
    fn test_rollback_parent_preexistent_child_created() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let parent = root.join("parent");
        let child = parent.join("child.txt");

        // Estado original: parent/ existe (diretório preexistente), child não.
        fs::create_dir_all(&parent).unwrap();

        let step = RepairStep {
            id: "step1".to_string(),
            description: "Cria filho sob pai preexistente".to_string(),
            affected_paths: vec![parent.clone(), child.clone()],
            commands: vec![vec![
                "sh".to_string(),
                "-c".to_string(),
                format!("echo filho > {}", child.display()),
            ]],
            precondition: None,
            risk_level: RiskLevel::High,
            rollback: None,
            validation: Some(StepValidation {
                description: "Validar etapa".to_string(),
                requirements: vec![
                    PreflightRequirement::PathExists {
                        path: parent.clone(),
                    },
                    PreflightRequirement::PathExists {
                        path: child.clone(),
                    },
                ],
            }),
        };

        let plan = create_repair_plan(
            "Teste pai preexistente/filho criado".to_string(),
            "Desc".to_string(),
            vec![step],
            vec![root.to_path_buf()],
        );
        let mut tx = Transaction::with_backup_root(
            plan,
            Some("parent-preexistent".to_string()),
            root.join("backups"),
        );
        tx.run_preflight().unwrap();
        tx.create_backup().unwrap();

        let manifest = tx.backup_manifest().as_ref().unwrap();
        assert!(manifest.files[&parent].existed_before);
        assert!(!manifest.files[&child].existed_before);

        // Aplica: cria parent/child.txt.
        let dialog = tx.request_confirmation("Confirmar").unwrap();
        tx.record_confirmation(dialog.fingerprint, true).unwrap();
        tx.apply_step("step1").unwrap();
        assert!(child.is_file());

        // Rollback: remove child (não existia antes), parent permanece inalterado.
        let result = tx.request_rollback("falha simulada").unwrap();
        assert!(
            result.success,
            "rollback deveria ter sucesso, failed_paths: {:?}",
            result.failed_paths
        );
        assert!(result.failed_paths.is_empty());

        assert!(!child.exists(), "child deve ser removido no rollback");
        assert!(parent.is_dir(), "parent preexistente deve permanecer");
        assert_eq!(tx.state(), &TransactionState::RolledBack);
    }
}
