use crate::diagnostic::types::{
    BootEnvironment, BootLayout, BootloaderType, Finding, FirmwareMode,
};
use crate::discovery::types::LinuxInstallationCandidate;
use crate::error::Error;
use crate::operations::backup::{
    Precondition, PreflightRequirement, RepairPlan, RepairStep, RiskLevel, RollbackInstruction,
    StepValidation, Transaction,
};
use crate::repair::{
    BootloaderRepair, CommandResult, RepairResult, collect_tree_paths, detected_logical_path,
    logical_target_path, require_target_root,
};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// Reinstala GRUB em um caminho EFI próprio e regenera a configuração.
pub struct GrubRepair;

impl BootloaderRepair for GrubRepair {
    fn bootloader_type(&self) -> BootloaderType {
        BootloaderType::Grub
    }

    fn detect_support(&self, env: &BootEnvironment, chroot_root: &Option<PathBuf>) -> bool {
        env.firmware_mode == FirmwareMode::Uefi
            && env.primary_bootloader == Some(BootloaderType::Grub)
            && self.build_paths(env, chroot_root).is_ok()
    }

    fn build_repair_plan(
        &self,
        env: &BootEnvironment,
        _candidate: &LinuxInstallationCandidate,
        _findings: &[Finding],
        chroot_root: &Option<PathBuf>,
    ) -> Result<RepairPlan, Error> {
        let paths = self.build_paths(env, chroot_root)?;
        let mut affected = BTreeSet::new();
        affected.extend(collect_tree_paths(&paths.boot_grub_dir, 4096)?);
        affected.extend(collect_tree_paths(&paths.efi_grub_dir, 4096)?);
        affected.extend(paths.module_outputs);
        affected.insert(paths.config_path.clone());
        affected.insert(paths.efi_binary.clone());

        if affected.iter().any(|path| {
            path.starts_with(paths.esp_root.join("EFI/Microsoft"))
                || path == &paths.esp_root.join("EFI/BOOT/BOOTX64.EFI")
        }) {
            return Err(Error::validation(
                "O plano GRUB não pode afetar EFI/Microsoft nem o caminho fallback compartilhado",
                None,
            ));
        }

        let common_preconditions = vec![
            PreflightRequirement::MountPoint {
                path: paths.esp_root.clone(),
            },
            PreflightRequirement::MountPoint {
                path: paths.root.clone(),
            },
            PreflightRequirement::PathExists {
                path: paths.boot_dir.clone(),
            },
            PreflightRequirement::PathExists {
                path: paths.grub_tools.0.clone(),
            },
            PreflightRequirement::PathExists {
                path: paths.grub_tools.1.clone(),
            },
            PreflightRequirement::PathExists {
                path: paths.module_source.clone(),
            },
            PreflightRequirement::WritablePath {
                path: paths.boot_dir.clone(),
            },
            PreflightRequirement::WritablePath {
                path: paths.esp_root.clone(),
            },
            PreflightRequirement::CommandExists {
                command: "chroot".to_string(),
            },
        ];
        let rollback = RollbackInstruction {
            description:
                "Restaurar os arquivos declarados pelo plano a partir do backup transacional"
                    .to_string(),
            restore_paths: affected.iter().cloned().collect(),
            commands: Vec::new(),
        };
        let install = RepairStep {
            id: "grub-install-uefi".to_string(),
            description: "Instalar GRUB no diretório EFI próprio, sem alterar NVRAM ou EFI/BOOT"
                .to_string(),
            affected_paths: affected.iter().cloned().collect(),
            commands: vec![vec![
                "chroot".into(),
                paths.root.to_string_lossy().into_owned(),
                "/usr/bin/grub-install".into(),
                "--target=x86_64-efi".into(),
                "--efi-directory".into(),
                paths.esp_logical.to_string_lossy().into_owned(),
                "--boot-directory".into(),
                paths.boot_logical.to_string_lossy().into_owned(),
                "--bootloader-id=GRUB".into(),
                "--no-nvram".into(),
            ]],
            precondition: Some(Precondition {
                description: "Raiz e ESP montadas; ferramentas GRUB do alvo disponíveis"
                    .to_string(),
                requirements: common_preconditions.clone(),
            }),
            risk_level: RiskLevel::High,
            rollback: Some(rollback.clone()),
            validation: Some(StepValidation {
                description: "Verificar a saída do grub-install".to_string(),
                requirements: vec![PreflightRequirement::PathExists {
                    path: paths.efi_binary.clone(),
                }],
            }),
        };
        let config = RepairStep {
            id: "grub-mkconfig".to_string(),
            description: "Gerar grub.cfg no diretório de boot detectado".to_string(),
            affected_paths: vec![paths.config_path.clone()],
            commands: vec![vec![
                "chroot".into(),
                paths.root.to_string_lossy().into_owned(),
                "/usr/bin/grub-mkconfig".into(),
                "-o".into(),
                paths.config_logical.to_string_lossy().into_owned(),
            ]],
            precondition: Some(Precondition {
                description: "Diretório GRUB do layout detectado disponível".to_string(),
                requirements: common_preconditions,
            }),
            risk_level: RiskLevel::Medium,
            rollback: Some(RollbackInstruction {
                description: "Restaurar grub.cfg pelo backup transacional".to_string(),
                restore_paths: vec![paths.config_path.clone()],
                commands: Vec::new(),
            }),
            validation: Some(StepValidation {
                description: "Verificar grub.cfg e referências aos kernels detectados".to_string(),
                requirements: std::iter::once(PreflightRequirement::PathExists {
                    path: paths.config_path,
                })
                .chain(
                    paths
                        .kernel_paths
                        .into_iter()
                        .map(|path| PreflightRequirement::PathExists { path }),
                )
                .collect(),
            }),
        };

        Ok(RepairPlan {
            plan_id: format!("grub-repair-{}", uuid::Uuid::new_v4()),
            title: "Reparo GRUB UEFI".to_string(),
            description: format!(
                "Instala GRUB em {} e gera a configuração em {} sem alterar NVRAM.",
                paths.esp_logical.display(),
                paths.config_logical.display()
            ),
            steps: vec![install, config],
            global_preconditions: vec![Precondition {
                description: "Reparar somente o GRUB já detectado; sem migração de bootloader"
                    .to_string(),
                requirements: Vec::new(),
            }],
            authorized_roots: vec![paths.root],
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

struct GrubPaths {
    root: PathBuf,
    esp_root: PathBuf,
    esp_logical: PathBuf,
    boot_dir: PathBuf,
    boot_logical: PathBuf,
    boot_grub_dir: PathBuf,
    efi_grub_dir: PathBuf,
    efi_binary: PathBuf,
    config_path: PathBuf,
    config_logical: PathBuf,
    grub_tools: (PathBuf, PathBuf),
    module_source: PathBuf,
    module_outputs: Vec<PathBuf>,
    kernel_paths: Vec<PathBuf>,
}

impl GrubRepair {
    fn build_paths(
        &self,
        env: &BootEnvironment,
        chroot_root: &Option<PathBuf>,
    ) -> Result<GrubPaths, Error> {
        if env.firmware_mode != FirmwareMode::Uefi
            || env.primary_bootloader != Some(BootloaderType::Grub)
        {
            return Err(Error::invalid_state(
                "GRUB UEFI só pode reparar uma instalação GRUB detectada em firmware UEFI",
                None,
            ));
        }
        let root = require_target_root(chroot_root)?;
        let esp = env
            .primary_esp
            .as_ref()
            .ok_or_else(|| Error::invalid_state("A ESP não foi identificada", None))?;
        let esp_logical = esp
            .mountpoint
            .as_deref()
            .ok_or_else(|| Error::invalid_state("A ESP não tem um mountpoint detectado", None))?;
        let esp_root = logical_target_path(&root, esp_logical)?;
        let esp_logical = esp_logical.to_path_buf();

        let boot_paths = env
            .kernels
            .iter()
            .map(|kernel| detected_logical_path(&root, &kernel.path))
            .collect::<Result<Vec<_>, _>>()?;
        let Some(first_kernel) = boot_paths.first() else {
            return Err(Error::invalid_state(
                "Não há kernels detectados para identificar o diretório de boot",
                None,
            ));
        };
        let boot_logical = first_kernel.parent().ok_or_else(|| {
            Error::invalid_state("O caminho do kernel não tem diretório pai", None)
        })?;
        if boot_paths
            .iter()
            .any(|path| path.parent() != Some(boot_logical))
        {
            return Err(Error::invalid_state(
                "Os kernels detectados estão em diretórios de boot ambíguos",
                None,
            ));
        }
        match env.boot_layout {
            BootLayout::UnifiedBootOnEsp if boot_logical != esp_logical => {
                return Err(Error::invalid_state(
                    "O layout unificado detectado não corresponde ao mountpoint da ESP",
                    None,
                ));
            }
            BootLayout::SeparateBootEfi | BootLayout::EfiAtEfiBootSeparate
                if boot_logical == esp_logical =>
            {
                return Err(Error::invalid_state(
                    "O layout separado detectado não corresponde aos mountpoints observados",
                    None,
                ));
            }
            BootLayout::UnifiedBootOnEsp
            | BootLayout::SeparateBootEfi
            | BootLayout::EfiAtEfiBootSeparate => {}
            _ => {
                return Err(Error::invalid_state(
                    "O layout UEFI do sistema-alvo é desconhecido ou incompatível",
                    None,
                ));
            }
        }

        let boot_dir = logical_target_path(&root, boot_logical)?;
        if !boot_dir.is_dir() || !esp_root.is_dir() {
            return Err(Error::invalid_state(
                "Os diretórios de boot e ESP precisam existir no chroot preparado",
                None,
            ));
        }
        let boot_grub_dir = boot_dir.join("grub");
        let efi_grub_dir = esp_root.join("EFI/GRUB");
        let efi_binary = efi_grub_dir.join("grubx64.efi");
        let config_path = boot_grub_dir.join("grub.cfg");
        let config_logical = boot_logical.join("grub/grub.cfg");
        let grub_tools = (
            root.join("usr/bin/grub-install"),
            root.join("usr/bin/grub-mkconfig"),
        );
        let module_source = root.join("usr/lib/grub/x86_64-efi");
        if !grub_tools.0.is_file() || !grub_tools.1.is_file() || !module_source.is_dir() {
            return Err(Error::invalid_state(
                "O alvo não contém grub-install, grub-mkconfig e módulos EFI compatíveis",
                Some(root.display().to_string()),
            ));
        }

        let mut module_outputs = Vec::new();
        for source in collect_tree_paths(&module_source, 4096)? {
            let relative = source.strip_prefix(&module_source).map_err(|error| {
                Error::internal(format!("Falha ao mapear módulos GRUB: {error}"))
            })?;
            if !relative.as_os_str().is_empty() {
                module_outputs.push(boot_grub_dir.join("x86_64-efi").join(relative));
            }
        }
        module_outputs.push(boot_grub_dir.join("x86_64-efi"));
        let kernel_paths = boot_paths
            .iter()
            .map(|path| logical_target_path(&root, path))
            .collect::<Result<Vec<_>, _>>()?;

        Ok(GrubPaths {
            root,
            esp_root,
            esp_logical,
            boot_dir,
            boot_logical: boot_logical.to_path_buf(),
            boot_grub_dir,
            efi_grub_dir,
            efi_binary,
            config_path,
            config_logical,
            grub_tools,
            module_source,
            module_outputs,
            kernel_paths,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostic::types::{EspInfo, KernelInfo, SecureBootState};
    use crate::discovery::types::{
        BlockDevice, DeviceType, FilesystemInfo, FilesystemType, LinuxInstallationCandidate,
    };
    use std::fs;

    fn fixture() -> (
        tempfile::TempDir,
        BootEnvironment,
        LinuxInstallationCandidate,
    ) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("target");
        fs::create_dir_all(root.join("boot/custom")).unwrap();
        fs::create_dir_all(root.join("efi")).unwrap();
        fs::create_dir_all(root.join("usr/bin")).unwrap();
        fs::create_dir_all(root.join("usr/lib/grub/x86_64-efi")).unwrap();
        fs::write(root.join("boot/custom/vmlinuz"), b"kernel").unwrap();
        fs::write(root.join("usr/bin/grub-install"), b"tool").unwrap();
        fs::write(root.join("usr/bin/grub-mkconfig"), b"tool").unwrap();
        fs::write(root.join("usr/lib/grub/x86_64-efi/core.efi"), b"module").unwrap();
        let env = BootEnvironment {
            firmware_mode: FirmwareMode::Uefi,
            primary_bootloader: Some(BootloaderType::Grub),
            additional_bootloaders: Vec::new(),
            primary_esp: Some(EspInfo {
                device_path: PathBuf::from("/dev/mock-esp"),
                uuid: Some("mock-esp".into()),
                partuuid: None,
                label: None,
                mountpoint: Some(PathBuf::from("/efi")),
                size: 32 * 1024 * 1024,
                free_space: Some(16 * 1024 * 1024),
                confidence: 100,
            }),
            other_esps: Vec::new(),
            boot_layout: BootLayout::SeparateBootEfi,
            kernels: vec![KernelInfo {
                path: root.join("boot/custom/vmlinuz"),
                version: "test-kernel".into(),
                is_default: true,
                size: 1024,
            }],
            initramfs: Vec::new(),
            efi_boot_entries: Vec::new(),
            efi_boot_order: None,
            secure_boot: SecureBootState::Unknown,
            distribution: Some("TestOS".into()),
            distribution_version: None,
        };
        let candidate = LinuxInstallationCandidate {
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
        };
        (temp, env, candidate)
    }

    #[test]
    fn grub_plan_uses_detected_mountpoint_and_no_shared_or_nvram_paths() {
        let (temp, env, candidate) = fixture();
        let root = temp.path().join("target");
        let plan = GrubRepair
            .build_repair_plan(&env, &candidate, &[], &Some(root.clone()))
            .unwrap();
        let install = &plan.steps[0].commands[0];
        assert!(
            install
                .windows(2)
                .any(|args| args == ["--efi-directory", "/efi"])
        );
        assert!(install.iter().any(|arg| arg == "--no-nvram"));
        assert!(!install.iter().any(|arg| arg.contains("/dev/mock-esp")));
        assert!(
            plan.steps
                .iter()
                .flat_map(|step| &step.affected_paths)
                .all(|path| !path.to_string_lossy().contains("EFI/Microsoft")
                    && !path.ends_with("EFI/BOOT/BOOTX64.EFI"))
        );
        assert_eq!(plan.authorized_roots, vec![root]);
    }

    #[test]
    #[allow(unused_variables)]
    fn grub_plan_refuses_host_root_and_unknown_layout() {
        let (temp, mut env, candidate) = fixture();
        assert!(
            GrubRepair
                .build_repair_plan(&env, &candidate, &[], &Some(PathBuf::from("/")))
                .is_err()
        );
        env.boot_layout = BootLayout::Unknown;
        assert!(
            GrubRepair
                .build_repair_plan(
                    &env,
                    &candidate,
                    &[],
                    &Some(PathBuf::from("/nonexistent-target"))
                )
                .is_err()
        );
    }

    #[test]
    fn grub_plan_preserves_microsoft_and_fallback_efi() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("target");
        std::fs::create_dir_all(root.join("boot/custom")).unwrap();
        std::fs::create_dir_all(root.join("efi/EFI/Microsoft/Boot")).unwrap();
        std::fs::create_dir_all(root.join("efi/EFI/BOOT")).unwrap();
        std::fs::create_dir_all(root.join("usr/bin")).unwrap();
        std::fs::create_dir_all(root.join("usr/lib/grub/x86_64-efi")).unwrap();
        std::fs::write(root.join("boot/custom/vmlinuz"), b"kernel").unwrap();
        std::fs::write(root.join("usr/bin/grub-install"), b"tool").unwrap();
        std::fs::write(root.join("usr/bin/grub-mkconfig"), b"tool").unwrap();
        std::fs::write(root.join("usr/lib/grub/x86_64-efi/core.efi"), b"module").unwrap();
        std::fs::write(
            root.join("efi/EFI/Microsoft/Boot/bootmgfw.efi"),
            b"microsoft",
        )
        .unwrap();
        std::fs::write(root.join("efi/EFI/BOOT/BOOTX64.EFI"), b"fallback").unwrap();

        let env = BootEnvironment {
            firmware_mode: FirmwareMode::Uefi,
            primary_bootloader: Some(BootloaderType::Grub),
            additional_bootloaders: Vec::new(),
            primary_esp: Some(EspInfo {
                device_path: PathBuf::from("/dev/mock-esp"),
                uuid: Some("mock-esp".into()),
                partuuid: None,
                label: None,
                mountpoint: Some(PathBuf::from("/efi")),
                size: 32 * 1024 * 1024,
                free_space: Some(16 * 1024 * 1024),
                confidence: 100,
            }),
            other_esps: Vec::new(),
            boot_layout: BootLayout::SeparateBootEfi,
            kernels: vec![KernelInfo {
                path: root.join("boot/custom/vmlinuz"),
                version: "test-kernel".into(),
                is_default: true,
                size: 1024,
            }],
            initramfs: Vec::new(),
            efi_boot_entries: Vec::new(),
            efi_boot_order: None,
            secure_boot: SecureBootState::Unknown,
            distribution: Some("TestOS".into()),
            distribution_version: None,
        };
        let candidate = LinuxInstallationCandidate {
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
        };

        let plan = GrubRepair
            .build_repair_plan(&env, &candidate, &[], &Some(root.clone()))
            .unwrap();

        // Verify that affected_paths doesn't include Microsoft or fallback paths
        for step in &plan.steps {
            for path in &step.affected_paths {
                assert!(!path.to_string_lossy().contains("EFI/Microsoft"));
                assert!(!path.ends_with("EFI/BOOT/BOOTX64.EFI"));
            }
        }
    }

    #[test]
    fn grub_plan_rejects_ambiguous_boot_directories() {
        let (temp, mut env, candidate) = fixture();
        let root = temp.path().join("target");
        // Add a second kernel in a different directory
        std::fs::create_dir_all(root.join("boot/other")).unwrap();
        std::fs::write(root.join("boot/other/vmlinuz"), b"kernel2").unwrap();
        env.kernels.push(KernelInfo {
            path: root.join("boot/other/vmlinuz"),
            version: "test-kernel-2".into(),
            is_default: false,
            size: 1024,
        });

        let result = GrubRepair.build_repair_plan(&env, &candidate, &[], &Some(root.clone()));
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("ambíguos"));
    }

    #[test]
    #[allow(unused_variables)]
    fn grub_plan_rejects_missing_chroot() {
        let (temp, env, candidate) = fixture();
        let result = GrubRepair.build_repair_plan(
            &env,
            &candidate,
            &[],
            &Some(PathBuf::from("/nonexistent")),
        );
        assert!(result.is_err());
    }
}
