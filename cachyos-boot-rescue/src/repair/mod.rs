//! Reparadores integrados ao motor transacional.

mod grub;
mod initramfs;
mod limine;
mod target;

use serde::{Deserialize, Serialize};

pub use grub::GrubRepair;
pub use initramfs::InitramfsRepair;
pub use limine::LimineRepair;
pub use target::{PartitionIdentity, RepairAuthorization, RepairChoices, RepairTarget};

use crate::diagnostic::types::{BootEnvironment, BootloaderType, Finding};
use crate::discovery::types::LinuxInstallationCandidate;
use crate::error::Error;
use crate::operations::backup::{RepairPlan, Transaction, evaluate_requirement};
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Operação de reparo suportada pelo fluxo transacional.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepairKind {
    Grub,
    Limine,
    Initramfs,
}

impl RepairKind {
    pub fn adapter(self) -> &'static dyn BootloaderRepair {
        match self {
            Self::Grub => &GrubRepair,
            Self::Limine => &LimineRepair,
            Self::Initramfs => &InitramfsRepair,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Grub => "GRUB",
            Self::Limine => "Limine",
            Self::Initramfs => "initramfs",
        }
    }
}

/// Trait comum dos reparadores. `apply` não aceita um caminho de chroot nem
/// executa comandos por conta própria: toda etapa passa por `Transaction`.
pub trait BootloaderRepair: Sync {
    fn bootloader_type(&self) -> BootloaderType;

    fn detect_support(&self, env: &BootEnvironment, chroot_root: &Option<PathBuf>) -> bool;

    fn build_repair_plan(
        &self,
        env: &BootEnvironment,
        candidate: &LinuxInstallationCandidate,
        findings: &[Finding],
        chroot_root: &Option<PathBuf>,
    ) -> Result<RepairPlan, Error>;

    fn validate_preconditions(&self, plan: &RepairPlan, chroot_root: &Path) -> Result<(), Error> {
        validate_plan_scope(plan, chroot_root)
    }

    /// Aplica o plano de reparo executando cada etapa através da transação.
    ///
    /// Cada implementação deve iterar sobre `plan.steps` e chamar
    /// `transaction.apply_step(&step.id)` para cada etapa, coletando os
    /// resultados reais dos comandos. Se qualquer etapa falhar, a transação
    /// já terá iniciado o rollback interno.
    fn apply(&self, transaction: &mut Transaction) -> Result<RepairResult, Error>;

    fn validate_result(
        &self,
        plan: &RepairPlan,
        chroot_root: &Path,
    ) -> Result<ValidationResult, Error> {
        validate_plan_result(plan, chroot_root)
    }
}

/// Caminho absoluto, existente e não-raiz do sistema hospedeiro para o alvo
/// montado. Reparos nunca são construídos para o `/` do processo atual.
pub(crate) fn require_target_root(root: &Option<PathBuf>) -> Result<PathBuf, Error> {
    let root = root
        .as_ref()
        .ok_or_else(|| Error::invalid_state("Reparo exige um chroot preparado", None))?;
    if !root.is_absolute() || root == Path::new("/") {
        return Err(Error::invalid_state(
            "A raiz do chroot deve ser absoluta e não pode ser a raiz do host",
            Some(root.display().to_string()),
        ));
    }
    let canonical = fs::canonicalize(root).map_err(|error| {
        Error::invalid_state(
            format!("Não foi possível validar a raiz do chroot: {error}"),
            Some(root.display().to_string()),
        )
    })?;
    if canonical == Path::new("/") || !canonical.is_dir() {
        return Err(Error::invalid_state(
            "A raiz do chroot não é um diretório-alvo válido",
            Some(canonical.display().to_string()),
        ));
    }
    Ok(canonical)
}

pub(crate) fn logical_target_path(root: &Path, logical: &Path) -> Result<PathBuf, Error> {
    if !logical.is_absolute()
        || logical
            .components()
            .any(|component| matches!(component, Component::ParentDir | Component::CurDir))
    {
        return Err(Error::validation(
            "Caminho lógico do sistema-alvo inválido",
            Some(logical.display().to_string()),
        ));
    }
    let relative = logical
        .strip_prefix("/")
        .map_err(|_| Error::validation("Caminho lógico deve ser absoluto", None))?;
    Ok(root.join(relative))
}

/// Converte somente caminhos já observados sob a raiz montada em caminhos
/// lógicos utilizáveis por ferramentas dentro do chroot.
pub(crate) fn detected_logical_path(root: &Path, path: &Path) -> Result<PathBuf, Error> {
    let relative = path.strip_prefix(root).map_err(|_| {
        Error::invalid_state(
            "O caminho detectado não pertence à raiz preparada",
            Some(path.display().to_string()),
        )
    })?;
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(Error::validation(
            "O caminho detectado não pode ser usado no chroot",
            Some(path.display().to_string()),
        ));
    }
    Ok(Path::new("/").join(relative))
}

pub(crate) fn validate_plan_scope(plan: &RepairPlan, root: &Path) -> Result<(), Error> {
    let root = fs::canonicalize(root).map_err(|error| {
        Error::invalid_state(
            format!("Raiz do chroot inválida: {error}"),
            Some(root.display().to_string()),
        )
    })?;
    if !plan
        .authorized_roots
        .iter()
        .any(|allowed| fs::canonicalize(allowed).is_ok_and(|allowed| allowed == root))
    {
        return Err(Error::invalid_state(
            "O plano não autoriza a raiz do chroot validada",
            Some(root.display().to_string()),
        ));
    }
    for step in &plan.steps {
        for path in &step.affected_paths {
            if !path.starts_with(&root) {
                return Err(Error::validation(
                    "O plano contém um caminho fora da raiz autorizada",
                    Some(path.display().to_string()),
                ));
            }
            let relative = path.strip_prefix(&root).map_err(|_| {
                Error::validation(
                    "O caminho afetado não pertence à raiz autorizada",
                    Some(path.display().to_string()),
                )
            })?;
            if relative
                .components()
                .any(|component| !matches!(component, Component::Normal(_)))
            {
                return Err(Error::validation(
                    "O caminho afetado contém componentes fora do escopo autorizado",
                    Some(path.display().to_string()),
                ));
            }

            let mut current = root.clone();
            for component in relative.components() {
                current.push(component.as_os_str());
                match fs::symlink_metadata(&current) {
                    Ok(metadata) if metadata.file_type().is_symlink() => {
                        return Err(Error::validation(
                            "O caminho afetado atravessa um link simbólico",
                            Some(current.display().to_string()),
                        ));
                    }
                    Ok(_) => {
                        let canonical = fs::canonicalize(&current).map_err(|error| {
                            Error::invalid_state(
                                format!("Não foi possível validar caminho do plano: {error}"),
                                Some(current.display().to_string()),
                            )
                        })?;
                        if !canonical.starts_with(&root) {
                            return Err(Error::validation(
                                "O caminho afetado escapa da raiz autorizada",
                                Some(current.display().to_string()),
                            ));
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => {
                        return Err(Error::invalid_state(
                            format!("Não foi possível inspecionar caminho do plano: {error}"),
                            Some(current.display().to_string()),
                        ));
                    }
                }
            }
        }
        for command in &step.commands {
            if command.len() < 3 || command[0] != "chroot" || Path::new(&command[1]) != root {
                return Err(Error::validation(
                    "Comandos de reparo devem executar no chroot validado",
                    Some(step.id.clone()),
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_scope_rejects_parent_traversal() {
        let root = std::env::current_dir().unwrap();
        let plan = RepairPlan {
            plan_id: "scope-test".to_string(),
            title: "Test".to_string(),
            description: "Test".to_string(),
            steps: vec![crate::operations::backup::RepairStep {
                id: "escape".to_string(),
                description: "Path traversal".to_string(),
                affected_paths: vec![root.join("../outside")],
                commands: Vec::new(),
                precondition: None,
                risk_level: crate::operations::backup::RiskLevel::Low,
                rollback: None,
                validation: None,
            }],
            global_preconditions: Vec::new(),
            authorized_roots: vec![root.clone()],
        };

        assert!(validate_plan_scope(&plan, &root).is_err());
    }
}

pub(crate) fn validate_plan_result(
    plan: &RepairPlan,
    root: &Path,
) -> Result<ValidationResult, Error> {
    validate_plan_scope(plan, root)?;
    let mut failed_paths = Vec::new();
    for step in &plan.steps {
        let Some(validation) = &step.validation else {
            continue;
        };
        for requirement in &validation.requirements {
            if let Err(error) = evaluate_requirement(requirement) {
                let path = match requirement {
                    crate::operations::backup::PreflightRequirement::PathExists { path }
                    | crate::operations::backup::PreflightRequirement::PathAbsent { path }
                    | crate::operations::backup::PreflightRequirement::MountPoint { path }
                    | crate::operations::backup::PreflightRequirement::WritablePath { path }
                    | crate::operations::backup::PreflightRequirement::FreeSpace { path, .. } => {
                        path.clone()
                    }
                    crate::operations::backup::PreflightRequirement::CommandExists { command } => {
                        PathBuf::from(command)
                    }
                };
                failed_paths.push((path, format!("{}: {error}", validation.description)));
            }
        }
    }
    Ok(ValidationResult {
        passed: failed_paths.is_empty(),
        findings: Vec::new(),
        rollback_recommended: !failed_paths.is_empty(),
        rollback_reason: (!failed_paths.is_empty())
            .then(|| "A validação pós-reparo encontrou caminhos inválidos".to_string()),
        failed_paths,
        warnings: Vec::new(),
    })
}

/// Lista o conteúdo de um diretório sem seguir symlinks. As árvores mutáveis
/// devem ser inteiramente representadas no plano porque o backup é por arquivo.
pub(crate) fn collect_tree_paths(directory: &Path, limit: usize) -> Result<Vec<PathBuf>, Error> {
    if !directory.exists() {
        return Ok(vec![directory.to_path_buf()]);
    }
    let mut paths = Vec::new();
    let mut pending = vec![directory.to_path_buf()];
    while let Some(current) = pending.pop() {
        paths.push(current.clone());
        if paths.len() > limit {
            return Err(Error::validation(
                "A árvore de arquivos excede o limite seguro do plano",
                Some(directory.display().to_string()),
            ));
        }
        let metadata = fs::symlink_metadata(&current)
            .map_err(|error| Error::internal(format!("Falha ao inspecionar caminho: {error}")))?;
        if !metadata.file_type().is_dir() || metadata.file_type().is_symlink() {
            continue;
        }
        for entry in fs::read_dir(&current)
            .map_err(|error| Error::internal(format!("Falha ao listar diretório: {error}")))?
        {
            let entry =
                entry.map_err(|error| Error::internal(format!("Falha ao ler entrada: {error}")))?;
            pending.push(entry.path());
        }
    }
    Ok(paths)
}

/// Resultado da aplicação transacional de um reparador.
#[derive(Debug, Clone, PartialEq)]
pub struct RepairResult {
    pub success: bool,
    pub message: String,
    pub modified_paths: Vec<PathBuf>,
    pub created_paths: Vec<PathBuf>,
    pub command_results: Vec<CommandResult>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommandResult {
    pub command: Vec<String>,
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub failed: bool,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ValidationResult {
    pub passed: bool,
    pub findings: Vec<Finding>,
    pub rollback_recommended: bool,
    pub rollback_reason: Option<String>,
    pub failed_paths: Vec<(PathBuf, String)>,
    pub warnings: Vec<String>,
}

#[derive(Debug)]
pub enum RepairError {
    ToolNotFound {
        tool: String,
        hint: String,
    },
    PreconditionNotMet {
        requirement: String,
        suggestion: String,
    },
    ApplyFailed {
        step: String,
        reason: String,
        suggestion: String,
    },
    ValidationFailed {
        detail: String,
        suggestion: String,
    },
    RollbackFailed {
        original_error: String,
        rollback_error: String,
    },
    NotSupported {
        operation: String,
        suggestion: String,
    },
}

impl std::fmt::Display for RepairError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ToolNotFound { tool, hint } => {
                write!(f, "Ferramenta '{tool}' não encontrada. {hint}")
            }
            Self::PreconditionNotMet {
                requirement,
                suggestion,
            } => {
                write!(
                    f,
                    "Pré-condição não satisfeita: {requirement}. {suggestion}"
                )
            }
            Self::ApplyFailed {
                step,
                reason,
                suggestion,
            } => {
                write!(f, "Falha ao aplicar etapa '{step}': {reason}. {suggestion}")
            }
            Self::ValidationFailed { detail, suggestion } => {
                write!(f, "Falha na validação: {detail}. {suggestion}")
            }
            Self::RollbackFailed {
                original_error,
                rollback_error,
            } => {
                write!(
                    f,
                    "Falha no rollback. Erro original: {original_error}. Erro no rollback: {rollback_error}"
                )
            }
            Self::NotSupported {
                operation,
                suggestion,
            } => {
                write!(f, "Operação '{operation}' não suportada. {suggestion}")
            }
        }
    }
}

impl std::error::Error for RepairError {}
