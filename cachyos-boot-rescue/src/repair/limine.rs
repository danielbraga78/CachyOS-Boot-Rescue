use crate::diagnostic::types::{
    BootEnvironment, BootLayout, BootloaderType, EfiBootEntry, Finding, FirmwareMode,
};
use crate::discovery::types::LinuxInstallationCandidate;
use crate::error::Error;
use crate::operations::backup::{
    Precondition, PreflightRequirement, RepairPlan, RepairStep, RiskLevel, RollbackInstruction,
    StepValidation, Transaction,
};
use crate::repair::{
    BootloaderRepair, CommandResult, RepairResult, logical_target_path, require_target_root,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Reinstala Limine somente no caminho apontado por uma entrada EFI existente.
pub struct LimineRepair;

impl BootloaderRepair for LimineRepair {
    fn bootloader_type(&self) -> BootloaderType {
        BootloaderType::Limine
    }

    fn detect_support(&self, env: &BootEnvironment, chroot_root: &Option<PathBuf>) -> bool {
        env.firmware_mode == FirmwareMode::Uefi
            && env.primary_bootloader == Some(BootloaderType::Limine)
            && env
                .primary_esp
                .as_ref()
                .is_some_and(|esp| esp.mountpoint.is_some())
            && require_target_root(chroot_root).is_ok()
    }

    fn build_repair_plan(
        &self,
        env: &BootEnvironment,
        candidate: &LinuxInstallationCandidate,
        _findings: &[Finding],
        chroot_root: &Option<PathBuf>,
    ) -> Result<RepairPlan, Error> {
        let paths = self.build_paths(env, candidate, chroot_root)?;
        let mut affected_paths = BTreeSet::new();
        affected_paths.insert(paths.efi_binary.clone());
        let mut parent = paths.efi_binary.parent();
        while let Some(directory) = parent {
            if directory == paths.esp_root.join("EFI") {
                affected_paths.insert(directory.to_path_buf());
                break;
            }
            if !directory.starts_with(paths.esp_root.join("EFI")) {
                return Err(Error::validation(
                    "O caminho EFI do Limine escapa do diretório permitido",
                    Some(directory.display().to_string()),
                ));
            }
            affected_paths.insert(directory.to_path_buf());
            parent = directory.parent();
        }

        if affected_paths.iter().any(|path| {
            path.starts_with(paths.esp_root.join("EFI/Microsoft")) || path == &paths.shared_fallback
        }) {
            return Err(Error::validation(
                "O plano Limine não pode alterar EFI/Microsoft nem EFI/BOOT/BOOTX64.EFI",
                None,
            ));
        }

        let step = RepairStep {
            id: "limine-efi-copy".to_string(),
            description: format!(
                "Copiar Limine para o caminho EFI já registrado: {}",
                paths.loader_logical.display()
            ),
            affected_paths: affected_paths.iter().cloned().collect(),
            commands: vec![vec![
                "chroot".into(),
                paths.root.to_string_lossy().into_owned(),
                "/usr/bin/install".into(),
                "-D".into(),
                "-m".into(),
                "0644".into(),
                "/usr/share/limine/BOOTX64.EFI".into(),
                paths.loader_logical.to_string_lossy().into_owned(),
            ]],
            precondition: Some(Precondition {
                description: "ESP montada; Limine, configuração e ferramenta install disponíveis"
                    .to_string(),
                requirements: vec![
                    PreflightRequirement::MountPoint {
                        path: paths.esp_root.clone(),
                    },
                    PreflightRequirement::MountPoint {
                        path: paths.root.clone(),
                    },
                    PreflightRequirement::PathExists {
                        path: paths.source_binary,
                    },
                    PreflightRequirement::PathExists {
                        path: paths.install_tool,
                    },
                    PreflightRequirement::PathExists {
                        path: paths.config_path.clone(),
                    },
                    PreflightRequirement::WritablePath {
                        path: paths.esp_root.clone(),
                    },
                    PreflightRequirement::CommandExists {
                        command: "chroot".to_string(),
                    },
                ],
            }),
            risk_level: RiskLevel::High,
            rollback: Some(RollbackInstruction {
                description:
                    "Restaurar o caminho EFI e diretórios do Limine pelo backup transacional"
                        .to_string(),
                restore_paths: affected_paths.iter().cloned().collect(),
                commands: Vec::new(),
            }),
            validation: Some(StepValidation {
                description: "Validar binário EFI e configuração Limine detectados".to_string(),
                requirements: vec![
                    PreflightRequirement::PathExists {
                        path: paths.efi_binary,
                    },
                    PreflightRequirement::PathExists {
                        path: paths.config_path,
                    },
                ],
            }),
        };

        Ok(RepairPlan {
            plan_id: format!("limine-repair-{}", uuid::Uuid::new_v4()),
            title: "Reparo Limine UEFI".to_string(),
            description: format!(
                "Reinstala Limine no caminho existente {}. Não altera NVRAM, configuração, Microsoft ou o fallback compartilhado.",
                paths.loader_logical.display()
            ),
            steps: vec![step],
            global_preconditions: vec![Precondition {
                description:
                    "Reparar somente Limine já detectado; sem migração ou alteração de layout"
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

struct LiminePaths {
    root: PathBuf,
    esp_root: PathBuf,
    source_binary: PathBuf,
    install_tool: PathBuf,
    config_path: PathBuf,
    efi_binary: PathBuf,
    loader_logical: PathBuf,
    shared_fallback: PathBuf,
}

impl LimineRepair {
    fn build_paths(
        &self,
        env: &BootEnvironment,
        candidate: &LinuxInstallationCandidate,
        chroot_root: &Option<PathBuf>,
    ) -> Result<LiminePaths, Error> {
        if env.firmware_mode != FirmwareMode::Uefi
            || env.primary_bootloader != Some(BootloaderType::Limine)
            || env.boot_layout == BootLayout::Unknown
        {
            return Err(Error::invalid_state(
                "Limine só pode ser reparado em uma instalação UEFI Limine com layout conhecido",
                None,
            ));
        }
        let root = require_target_root(chroot_root)?;
        let esp = env
            .primary_esp
            .as_ref()
            .ok_or_else(|| Error::invalid_state("A ESP não foi identificada", None))?;
        let esp_mount = esp
            .mountpoint
            .as_deref()
            .ok_or_else(|| Error::invalid_state("A ESP não tem um mountpoint detectado", None))?;
        let esp_root = logical_target_path(&root, esp_mount)?;
        if !esp_root.is_dir() {
            return Err(Error::invalid_state(
                "O mountpoint detectado da ESP não existe dentro do chroot",
                Some(esp_root.display().to_string()),
            ));
        }

        let config_paths = std::iter::once(esp_mount.to_path_buf())
            .chain(
                candidate
                    .boot_partitions
                    .iter()
                    .filter_map(|partition| partition.mountpoint.clone()),
            )
            .map(|mount| logical_target_path(&root, &mount).map(|path| path.join("limine.conf")))
            .collect::<Result<Vec<_>, _>>()?;
        let mut config_paths = config_paths
            .into_iter()
            .filter(|path| path.is_file())
            .collect::<BTreeSet<_>>();
        if config_paths.len() != 1 {
            return Err(Error::invalid_state(
                "A configuração limine.conf deve existir em exatamente um mountpoint detectado",
                Some(format!("configurações encontradas: {}", config_paths.len())),
            ));
        }
        let config_path = config_paths.pop_first().expect("um caminho foi validado");
        validate_limine_config(&config_path)?;

        let matching_entries = env
            .efi_boot_entries
            .iter()
            .filter(|entry| {
                entry.label.to_ascii_lowercase().contains("limine")
                    || entry.loader_path.to_ascii_lowercase().contains("limine")
            })
            .collect::<Vec<_>>();
        let [entry] = matching_entries.as_slice() else {
            return Err(Error::invalid_state(
                "É necessária exatamente uma entrada EFI existente identificada como Limine",
                Some(format!("entradas encontradas: {}", matching_entries.len())),
            ));
        };
        let loader_relative = parse_loader_path(entry)?;
        let loader_logical = Path::new("/").join(&loader_relative);
        let efi_binary = esp_root.join(loader_relative);
        let shared_fallback = esp_root.join("EFI/BOOT/BOOTX64.EFI");
        if efi_binary == shared_fallback || efi_binary.starts_with(esp_root.join("EFI/Microsoft")) {
            return Err(Error::invalid_state(
                "A entrada Limine aponta para um caminho EFI compartilhado ou Microsoft",
                Some(efi_binary.display().to_string()),
            ));
        }

        let source_binary = root.join("usr/share/limine/BOOTX64.EFI");
        let install_tool = root.join("usr/bin/install");
        if !source_binary.is_file() || !install_tool.is_file() {
            return Err(Error::invalid_state(
                "O alvo não contém o binário EFI do pacote Limine e a ferramenta install",
                Some(root.display().to_string()),
            ));
        }

        Ok(LiminePaths {
            root,
            esp_root,
            source_binary,
            install_tool,
            config_path,
            efi_binary,
            loader_logical,
            shared_fallback,
        })
    }
}

fn parse_loader_path(entry: &EfiBootEntry) -> Result<PathBuf, Error> {
    let normalized = entry.loader_path.replace('\\', "/");
    let relative = normalized.trim_start_matches('/');
    let path = PathBuf::from(relative);
    if !path.starts_with("EFI")
        || path.components().any(|component| {
            !matches!(component, Component::Normal(_))
                || matches!(component, Component::Normal(part) if part.to_string_lossy().eq_ignore_ascii_case("Microsoft"))
        })
        || relative.eq_ignore_ascii_case("EFI/BOOT/BOOTX64.EFI")
        || relative.to_ascii_lowercase().contains("efi/boot/bootx64.efi")
    {
        return Err(Error::validation(
            "Caminho do carregador Limine não é um destino EFI específico e seguro",
            Some(entry.loader_path.clone()),
        ));
    }
    Ok(path)
}

fn validate_limine_config(path: &Path) -> Result<(), Error> {
    let contents = fs::read_to_string(path).map_err(|error| {
        Error::invalid_state(
            format!("Não foi possível ler limine.conf: {error}"),
            Some(path.display().to_string()),
        )
    })?;
    if contents.trim().is_empty() || contents.contains('\0') {
        return Err(Error::validation(
            "limine.conf está vazio ou contém bytes inválidos",
            Some(path.display().to_string()),
        ));
    }
    for (line_number, line) in contents.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            return Err(Error::validation(
                "Sintaxe de limine.conf inválida (esperado campo com ':')",
                Some(format!("{}:{}", path.display(), line_number + 1)),
            ));
        };
        if key.is_empty() && value.trim().is_empty() {
            return Err(Error::validation(
                "Entrada de limine.conf sem título",
                Some(format!("{}:{}", path.display(), line_number + 1)),
            ));
        }
        if matches!(key.trim(), "path" | "module_path") && value.trim().is_empty() {
            return Err(Error::validation(
                "Entrada de caminho Limine vazia",
                Some(format!("{}:{}", path.display(), line_number + 1)),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostic::types::{EfiBootEntry, EspInfo, SecureBootState};
    use crate::discovery::types::{
        BlockDevice, DeviceType, FilesystemInfo, FilesystemType, LinuxInstallationCandidate,
    };

    fn fixture() -> (
        tempfile::TempDir,
        BootEnvironment,
        LinuxInstallationCandidate,
    ) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("target");
        let esp = root.join("efi");
        std::fs::create_dir_all(esp.join("EFI/Limine")).unwrap();
        std::fs::create_dir_all(root.join("usr/share/limine")).unwrap();
        std::fs::create_dir_all(root.join("usr/bin")).unwrap();
        std::fs::write(
            esp.join("limine.conf"),
            ":CachyOS\nprotocol: linux\npath: /vmlinuz\n",
        )
        .unwrap();
        std::fs::write(root.join("usr/share/limine/BOOTX64.EFI"), b"efi").unwrap();
        std::fs::write(root.join("usr/bin/install"), b"tool").unwrap();
        let env = BootEnvironment {
            firmware_mode: FirmwareMode::Uefi,
            primary_bootloader: Some(BootloaderType::Limine),
            additional_bootloaders: Vec::new(),
            primary_esp: Some(EspInfo {
                device_path: PathBuf::from("/dev/mock-esp"),
                uuid: Some("esp".into()),
                partuuid: None,
                label: None,
                mountpoint: Some(PathBuf::from("/efi")),
                size: 32 * 1024 * 1024,
                free_space: Some(16 * 1024 * 1024),
                confidence: 100,
            }),
            other_esps: Vec::new(),
            boot_layout: BootLayout::EfiAtEfiBootSeparate,
            kernels: Vec::new(),
            initramfs: Vec::new(),
            efi_boot_entries: vec![EfiBootEntry {
                boot_num: 1,
                label: "Limine".into(),
                loader_path: r"\EFI\Limine\limine.efi".into(),
                device_path: "mock".into(),
                arguments: None,
                is_active: true,
            }],
            efi_boot_order: Some(vec![1]),
            secure_boot: SecureBootState::Unknown,
            distribution: None,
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
    fn limine_plan_targets_existing_loader_not_shared_fallback() {
        let (temp, env, candidate) = fixture();
        let root = temp.path().join("target");
        let plan = LimineRepair
            .build_repair_plan(&env, &candidate, &[], &Some(root.clone()))
            .unwrap();
        let command = &plan.steps[0].commands[0];
        assert_eq!(command.last().unwrap(), "/EFI/Limine/limine.efi");
        assert!(
            plan.steps[0]
                .affected_paths
                .iter()
                .all(|path| !path.ends_with("EFI/BOOT/BOOTX64.EFI"))
        );
        assert!(command.iter().all(|arg| arg != "limine-install"));
        assert_eq!(plan.authorized_roots, vec![root]);
    }

    #[test]
    fn limine_plan_rejects_shared_fallback_and_invalid_config() {
        let (temp, mut env, candidate) = fixture();
        let root = temp.path().join("target");
        env.efi_boot_entries[0].loader_path = r"\EFI\BOOT\BOOTX64.EFI".into();
        assert!(
            LimineRepair
                .build_repair_plan(&env, &candidate, &[], &Some(root.clone()))
                .is_err()
        );
        env.efi_boot_entries[0].loader_path = r"\EFI\Limine\limine.efi".into();
        std::fs::write(root.join("efi/limine.conf"), "invalid line").unwrap();
        assert!(
            LimineRepair
                .build_repair_plan(&env, &candidate, &[], &Some(root))
                .is_err()
        );
    }

    #[test]
    fn limine_plan_preserves_microsoft_and_fallback_efi() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("target");
        std::fs::create_dir_all(root.join("efi/EFI/Limine")).unwrap();
        std::fs::create_dir_all(root.join("efi/EFI/Microsoft/Boot")).unwrap();
        std::fs::create_dir_all(root.join("efi/EFI/BOOT")).unwrap();
        std::fs::create_dir_all(root.join("usr/share/limine")).unwrap();
        std::fs::create_dir_all(root.join("usr/bin")).unwrap();
        std::fs::write(
            root.join("efi/limine.conf"),
            ":CachyOS
protocol: linux
path: /vmlinuz
",
        )
        .unwrap();
        std::fs::write(root.join("usr/share/limine/BOOTX64.EFI"), b"efi").unwrap();
        std::fs::write(root.join("usr/bin/install"), b"tool").unwrap();
        std::fs::write(
            root.join("efi/EFI/Microsoft/Boot/bootmgfw.efi"),
            b"microsoft",
        )
        .unwrap();
        std::fs::write(root.join("efi/EFI/BOOT/BOOTX64.EFI"), b"fallback").unwrap();

        let env = BootEnvironment {
            firmware_mode: FirmwareMode::Uefi,
            primary_bootloader: Some(BootloaderType::Limine),
            additional_bootloaders: Vec::new(),
            primary_esp: Some(EspInfo {
                device_path: PathBuf::from("/dev/mock-esp"),
                uuid: Some("esp".into()),
                partuuid: None,
                label: None,
                mountpoint: Some(PathBuf::from("/efi")),
                size: 32 * 1024 * 1024,
                free_space: Some(16 * 1024 * 1024),
                confidence: 100,
            }),
            other_esps: Vec::new(),
            boot_layout: BootLayout::EfiAtEfiBootSeparate,
            kernels: Vec::new(),
            initramfs: Vec::new(),
            efi_boot_entries: vec![EfiBootEntry {
                boot_num: 1,
                label: "Limine".into(),
                loader_path: r"\EFI\Limine\limine.efi".into(),
                device_path: "mock".into(),
                arguments: None,
                is_active: true,
            }],
            efi_boot_order: Some(vec![1]),
            secure_boot: SecureBootState::Unknown,
            distribution: None,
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

        let plan = LimineRepair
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
    #[allow(unused_variables)]
    fn limine_plan_rejects_missing_chroot() {
        let (temp, env, candidate) = fixture();
        let result = LimineRepair.build_repair_plan(
            &env,
            &candidate,
            &[],
            &Some(PathBuf::from("/nonexistent")),
        );
        assert!(result.is_err());
    }

    #[test]
    fn limine_plan_rejects_invalid_loader_path() {
        let (temp, mut env, candidate) = fixture();
        let root = temp.path().join("target");
        // Loader path not under EFI/
        env.efi_boot_entries[0].loader_path = r"oot\limine.efi".into();
        let result = LimineRepair.build_repair_plan(&env, &candidate, &[], &Some(root.clone()));
        assert!(result.is_err());
    }
}
