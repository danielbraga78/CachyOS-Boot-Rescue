use crate::diagnostic::types::{BootEnvironment, BootloaderType, Finding};
use crate::discovery::types::LinuxInstallationCandidate;
use crate::error::Error;
use crate::operations::backup::{
    Precondition, PreflightRequirement, RepairPlan, RepairStep, RiskLevel, RollbackInstruction,
    StepValidation, Transaction,
};
use crate::repair::{
    BootloaderRepair, CommandResult, RepairResult, detected_logical_path, logical_target_path,
    require_target_root,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Reconstrói imagens declaradas pelos presets mkinitcpio da instalação-alvo.
pub struct InitramfsRepair;

impl BootloaderRepair for InitramfsRepair {
    fn bootloader_type(&self) -> BootloaderType {
        BootloaderType::Unknown
    }

    fn detect_support(&self, env: &BootEnvironment, chroot_root: &Option<PathBuf>) -> bool {
        !env.kernels.is_empty() && require_target_root(chroot_root).is_ok()
    }

    fn build_repair_plan(
        &self,
        env: &BootEnvironment,
        _candidate: &LinuxInstallationCandidate,
        _findings: &[Finding],
        chroot_root: &Option<PathBuf>,
    ) -> Result<RepairPlan, Error> {
        let root = require_target_root(chroot_root)?;
        if env.kernels.is_empty() {
            return Err(Error::invalid_state(
                "Não há kernels detectados para reconstruir initramfs",
                None,
            ));
        }

        let kernel_paths = env
            .kernels
            .iter()
            .map(|kernel| detected_logical_path(&root, &kernel.path))
            .collect::<Result<Vec<_>, _>>()?;
        let preset_images = parse_preset_images(&root)?;
        if preset_images.is_empty() {
            return Err(Error::invalid_state(
                "Os presets mkinitcpio não declararam imagens de initramfs",
                None,
            ));
        }

        let config_path = root.join("etc/mkinitcpio.conf");
        let config = fs::read_to_string(&config_path).map_err(|error| {
            Error::invalid_state(
                format!("Não foi possível ler mkinitcpio.conf: {error}"),
                Some(config_path.display().to_string()),
            )
        })?;
        if has_signing_hook(&config) {
            return Err(Error::operation_blocked(
                "Hooks de assinatura/initramfs signing estão fora do escopo desta fase",
            ));
        }

        let mkinitcpio_tool = root.join("usr/bin/mkinitcpio");
        if !mkinitcpio_tool.is_file() {
            return Err(Error::invalid_state(
                "mkinitcpio não está instalado na raiz preparada",
                Some(mkinitcpio_tool.display().to_string()),
            ));
        }

        let mut images = BTreeSet::new();
        for logical_image in preset_images {
            let image = logical_target_path(&root, &logical_image)?;
            let parent = image
                .parent()
                .ok_or_else(|| Error::validation("Imagem de initramfs sem diretório pai", None))?;
            if !parent.is_dir() {
                return Err(Error::invalid_state(
                    "O diretório de saída definido pelo preset não existe",
                    Some(parent.display().to_string()),
                ));
            }
            images.insert(image.clone());
            images.insert(image.with_extension(format!(
                "{}.old",
                image.extension().and_then(|value| value.to_str()).unwrap_or("img")
            )));
        }
        let output_images = images
            .iter()
            .filter(|path| !path.extension().is_some_and(|extension| extension == "old"))
            .cloned()
            .collect::<Vec<_>>();
        if output_images.is_empty() {
            return Err(Error::invalid_state(
                "Não foi possível determinar saídas de initramfs verificáveis",
                None,
            ));
        }

        let mut requirements = vec![
            PreflightRequirement::MountPoint { path: root.clone() },
            PreflightRequirement::PathExists {
                path: config_path.clone(),
            },
            PreflightRequirement::PathExists {
                path: mkinitcpio_tool,
            },
            PreflightRequirement::CommandExists {
                command: "chroot".to_string(),
            },
        ];
        for kernel in &env.kernels {
            if kernel.version.is_empty()
                || kernel.version.contains('/')
                || kernel.version.contains("..")
            {
                return Err(Error::validation(
                    "Versão de kernel inválida para o preflight",
                    Some(kernel.version.clone()),
                ));
            }
            let modules = root.join("usr/lib/modules").join(&kernel.version);
            requirements.push(PreflightRequirement::PathExists { path: modules });
        }
        for image in &output_images {
            let parent = image.parent().expect("imagem já validada");
            requirements.push(PreflightRequirement::PathExists {
                path: parent.to_path_buf(),
            });
            requirements.push(PreflightRequirement::WritablePath {
                path: parent.to_path_buf(),
            });
            requirements.push(PreflightRequirement::FreeSpace {
                path: parent.to_path_buf(),
                minimum_bytes: 10 * 1024 * 1024,
            });
        }

        let affected_paths = images.into_iter().collect::<Vec<_>>();
        let step = RepairStep {
            id: "mkinitcpio-preset-build".to_string(),
            description: format!(
                "Executar mkinitcpio -P para {} kernel(s) usando os presets detectados",
                env.kernels.len()
            ),
            affected_paths: affected_paths.clone(),
            commands: vec![vec![
                "chroot".into(),
                root.to_string_lossy().into_owned(),
                "/usr/bin/mkinitcpio".into(),
                "-P".into(),
            ]],
            precondition: Some(Precondition {
                description: "Chroot preparado, configuração, kernels, módulos e espaço validados"
                    .to_string(),
                requirements,
            }),
            risk_level: RiskLevel::High,
            rollback: Some(RollbackInstruction {
                description:
                    "Restaurar imagens originais e remover saídas criadas via backup transacional"
                        .to_string(),
                restore_paths: affected_paths,
                commands: Vec::new(),
            }),
            validation: Some(StepValidation {
                description: "Verificar cada imagem declarada pelos presets mkinitcpio".to_string(),
                requirements: output_images
                    .into_iter()
                    .chain(kernel_paths.into_iter().map(|logical| {
                        logical_target_path(&root, &logical)
                            .expect("caminho de kernel foi validado")
                    }))
                    .map(|path| PreflightRequirement::PathExists { path })
                    .collect(),
            }),
        };

        Ok(RepairPlan {
            plan_id: format!("initramfs-repair-{}", uuid::Uuid::new_v4()),
            title: "Reconstrução de initramfs".to_string(),
            description: format!(
                "Executa mkinitcpio -P para {} kernel(s), preservando os arquivos de saída do preset no backup.",
                env.kernels.len()
            ),
            steps: vec![step],
            global_preconditions: Vec::new(),
            authorized_roots: vec![root],
        })
    }

    fn apply(&self, transaction: &mut Transaction) -> Result<RepairResult, Error> {
        let plan = transaction.repair_plan().clone();
        let mut command_results = Vec::new();
        let mut all_modified_paths = Vec::new();
        let mut all_created_paths = Vec::new();

        for step in &plan.steps {
            let step_results = transaction.apply_step(&step.id)?;
            command_results.extend(step_results.into_iter().map(|r| CommandResult {
                command: r.command,
                exit_code: r.exit_code,
                stdout: r.stdout,
                stderr: r.stderr,
                failed: r.failed,
                error_message: r.error_message,
            }));
            all_modified_paths.extend(step.affected_paths.clone());
            if let Some(manifest) = transaction.backup_manifest() {
                for path in &step.affected_paths {
                    if let Some(record) = manifest.files.get(path) {
                        if !record.existed_before {
                            all_created_paths.push(path.clone());
                        }
                    }
                }
            }
        }

        let success = command_results.iter().all(|r| !r.failed);
        Ok(RepairResult {
            success,
            message: format!("{} etapas aplicadas pela transação", plan.steps.len()),
            modified_paths: all_modified_paths,
            created_paths: all_created_paths,
            command_results,
        })
    }
}

fn parse_preset_images(root: &Path) -> Result<Vec<PathBuf>, Error> {
    let preset_dir = root.join("etc/mkinitcpio.d");
    let entries = fs::read_dir(&preset_dir).map_err(|error| {
        Error::invalid_state(
            format!("Não foi possível ler os presets mkinitcpio: {error}"),
            Some(preset_dir.display().to_string()),
        )
    })?;
    let mut images = BTreeSet::new();
    let mut preset_count = 0;
    for entry in entries {
        let entry =
            entry.map_err(|error| Error::internal(format!("Falha ao ler preset: {error}")))?;
        let path = entry.path();
        if path.extension().and_then(|extension| extension.to_str()) != Some("preset") {
            continue;
        }
        preset_count += 1;
        let contents = fs::read_to_string(&path).map_err(|error| {
            Error::invalid_state(
                format!("Preset não é texto UTF-8 legível: {error}"),
                Some(path.display().to_string()),
            )
        })?;
        for (line_number, line) in contents.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, raw_value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            let value = parse_literal_value(raw_value.trim()).ok_or_else(|| {
                Error::validation(
                    "Preset contém atribuição dinâmica não suportada",
                    Some(format!("{}:{}", path.display(), line_number + 1)),
                )
            })?;
            if key.ends_with("_uki") && !value.is_empty() {
                return Err(Error::operation_blocked(
                    "Geração/assinatura de UKI está fora do escopo desta fase",
                ));
            }
            if !key.ends_with("_image") || value.is_empty() {
                continue;
            }
            let logical = PathBuf::from(value);
            if !logical.is_absolute()
                || logical.components().any(|component| {
                    matches!(
                        component,
                        std::path::Component::ParentDir | std::path::Component::CurDir
                    )
                })
            {
                return Err(Error::validation(
                    "Preset contém caminho de imagem absoluto inválido",
                    Some(format!("{}:{}", path.display(), line_number + 1)),
                ));
            }
            images.insert(logical);
        }
    }
    if preset_count == 0 {
        return Err(Error::invalid_state(
            "Nenhum preset mkinitcpio foi encontrado",
            Some(preset_dir.display().to_string()),
        ));
    }
    Ok(images.into_iter().collect())
}

fn parse_literal_value(value: &str) -> Option<String> {
    if value.is_empty() {
        return Some(String::new());
    }
    let (quote, value) = match value.as_bytes().first().copied()? {
        b'\'' => ('\'', value.strip_prefix('\'')?.strip_suffix('\'')?),
        b'"' => ('"', value.strip_prefix('"')?.strip_suffix('"')?),
        _ => return None,
    };
    if value.contains(quote)
        || value.contains('$')
        || value.contains('`')
        || value.contains('\\')
        || value.contains(';')
        || value.contains('&')
        || value.contains('|')
        || value.contains('(')
        || value.contains(')')
    {
        return None;
    }
    Some(value.to_string())
}

fn has_signing_hook(config: &str) -> bool {
    config.lines().any(|line| {
        let line = line.split('#').next().unwrap_or("").to_ascii_lowercase();
        line.contains("sbctl") || line.contains("sign") || line.contains("uki")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostic::types::{FirmwareMode, KernelInfo, SecureBootState};
    use crate::discovery::types::{
        BlockDevice, DeviceType, FilesystemInfo, FilesystemType, LinuxInstallationCandidate,
    };
    use std::fs;

    fn candidate() -> LinuxInstallationCandidate {
        LinuxInstallationCandidate {
            root_device: BlockDevice {
                path: PathBuf::from("/dev/mock-root"),
                name: "mock-root".into(),
                device_id: None,
                device_type: DeviceType::Partition,
                size: None,
                sector_size: None,
                logical_sector_size: None,
                model: None,
                serial: None,
                vendor: None,
                rotation_rate: None,
                removable: None,
                read_only: None,
                partition_table: None,
                uuid: Some("root".into()),
                partuuid: None,
                label: None,
                partition_type: None,
                filesystem: Some(FilesystemType::Ext4),
                mountpoint: None,
                mountpoints: Vec::new(),
                mount_options: Vec::new(),
                parent: None,
                sysfs_path: None,
                children: Vec::new(),
            },
            root_filesystem: FilesystemInfo {
                fstype: FilesystemType::Ext4,
                uuid: Some("root".into()),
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
            confidence: 100,
            reasons: Vec::new(),
        }
    }

    fn fixture() -> (tempfile::TempDir, BootEnvironment) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("target");
        fs::create_dir_all(root.join("boot/custom")).unwrap();
        fs::create_dir_all(root.join("etc/mkinitcpio.d")).unwrap();
        fs::create_dir_all(root.join("usr/bin")).unwrap();
        fs::create_dir_all(root.join("usr/lib/modules/6.1-test")).unwrap();
        fs::write(root.join("boot/custom/vmlinuz"), b"kernel").unwrap();
        fs::write(root.join("etc/mkinitcpio.conf"), "HOOKS=(base udev)\n").unwrap();
        fs::write(
            root.join("etc/mkinitcpio.d/linux.preset"),
            "ALL_kver='/boot/custom/vmlinuz'\ndefault_image='/boot/custom/custom-initramfs.img'\n",
        )
        .unwrap();
        fs::write(root.join("usr/bin/mkinitcpio"), b"tool").unwrap();
        let env = BootEnvironment {
            firmware_mode: FirmwareMode::Uefi,
            primary_bootloader: None,
            additional_bootloaders: Vec::new(),
            primary_esp: None,
            other_esps: Vec::new(),
            boot_layout: crate::diagnostic::types::BootLayout::Unknown,
            kernels: vec![KernelInfo {
                path: root.join("boot/custom/vmlinuz"),
                version: "6.1-test".into(),
                is_default: true,
                size: 1024,
            }],
            initramfs: Vec::new(),
            efi_boot_entries: Vec::new(),
            efi_boot_order: None,
            secure_boot: SecureBootState::Unknown,
            distribution: None,
            distribution_version: None,
        };
        (temp, env)
    }

    #[test]
    fn plan_uses_preset_outputs_and_chroot_command_arguments() {
        let (temp, env) = fixture();
        let root = temp.path().join("target");
        let candidate = candidate();
        let plan = InitramfsRepair
            .build_repair_plan(&env, &candidate, &[], &Some(root.clone()))
            .unwrap();
        let step = &plan.steps[0];
        assert_eq!(
            step.affected_paths,
            vec![
                root.join("boot/custom/custom-initramfs.img"),
                root.join("boot/custom/custom-initramfs.img.old")
            ]
        );
        assert_eq!(step.commands[0][0], "chroot");
        assert_eq!(step.commands[0][1], root.to_string_lossy());
        assert_eq!(step.commands[0][2], "/usr/bin/mkinitcpio");
        assert_eq!(step.commands[0][3], "-P");
        assert!(!step.commands[0].iter().any(|arg| arg.contains("sign")));
    }

    #[test]
    fn plan_rejects_host_root_signing_and_dynamic_presets() {
        let (temp, env) = fixture();
        let candidate = candidate();
        assert!(
            InitramfsRepair
                .build_repair_plan(&env, &candidate, &[], &Some(PathBuf::from("/")))
                .is_err()
        );
        let root = temp.path().join("target");
        fs::write(root.join("etc/mkinitcpio.conf"), "HOOKS=(base sbctl)\n").unwrap();
        assert!(
            InitramfsRepair
                .build_repair_plan(&env, &candidate, &[], &Some(root.clone()))
                .is_err()
        );
        fs::write(root.join("etc/mkinitcpio.conf"), "HOOKS=(base udev)\n").unwrap();
        fs::write(
            root.join("etc/mkinitcpio.d/linux.preset"),
            "default_image=\"$HOME/output.img\"\n",
        )
        .unwrap();
        assert!(
            InitramfsRepair
                .build_repair_plan(&env, &candidate, &[], &Some(root))
                .is_err()
        );
    }

    #[test]
    #[allow(unused_variables)]
    fn plan_rejects_missing_chroot() {
        let (temp, env) = fixture();
        let candidate = candidate();
        let result = InitramfsRepair.build_repair_plan(
            &env,
            &candidate,
            &[],
            &Some(PathBuf::from("/nonexistent")),
        );
        assert!(result.is_err());
    }

    #[test]
    fn plan_includes_kernel_modules_requirement() {
        let (temp, env) = fixture();
        let candidate = candidate();
        let root = temp.path().join("target");
        let plan = InitramfsRepair
            .build_repair_plan(&env, &candidate, &[], &Some(root.clone()))
            .unwrap();
        // Verify that the plan includes a requirement for kernel modules
        let has_modules_req = plan.steps.iter().any(|step| {
            step.precondition.as_ref().is_some_and(|precond| {
                precond.requirements.iter().any(|req| {
                    matches!(req, PreflightRequirement::PathExists { path } if path.ends_with("usr/lib/modules/6.1-test"))
                })
            })
        });
        assert!(has_modules_req);
    }

    #[test]
    fn plan_rejects_uki_in_preset() {
        let (temp, env) = fixture();
        let candidate = candidate();
        let root = temp.path().join("target");
        fs::write(
            root.join("etc/mkinitcpio.d/linux.preset"),
            "default_uki=\"/boot/efi/EFI/Linux/test.efi\"
",
        )
        .unwrap();
        let result = InitramfsRepair.build_repair_plan(&env, &candidate, &[], &Some(root));
        assert!(result.is_err());
    }
}
