//! Módulo comum de suporte a testes de integração (Fase 9+)

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

use cachyos_boot_rescue::diagnostic::types::{
    BootEnvironment, BootLayout, BootloaderType, EfiBootEntry, EspInfo, FirmwareMode, KernelInfo,
    SecureBootState,
};
use cachyos_boot_rescue::discovery::types::{
    BlockDevice, DeviceType, FilesystemInfo, FilesystemType, LinuxInstallationCandidate,
    PartitionType,
};
use cachyos_boot_rescue::operations::backup::{
    PreflightRequirement, RepairPlan, RepairStep, RiskLevel, StepValidation, Transaction,
    create_repair_plan,
};
use cachyos_boot_rescue::repair::{BootloaderRepair, GrubRepair, InitramfsRepair, LimineRepair};

/// Cria um diretório temporário com estrutura básica de chroot para testes
pub struct TestChroot {
    #[allow(dead_code)]
    pub temp_dir: TempDir,
    pub root: PathBuf,
}

impl TestChroot {
    /// Cria chroot mínimo com estrutura para GRUB
    #[allow(dead_code)]
    pub fn grub_minimal() -> Self {
        let temp_dir = TempDir::new().unwrap();
        let root = temp_dir.path().join("target");
        fs::create_dir_all(root.join("boot/grub")).unwrap();
        fs::create_dir_all(root.join("efi/EFI/GRUB")).unwrap();
        fs::create_dir_all(root.join("usr/bin")).unwrap();
        fs::create_dir_all(root.join("usr/lib/grub/x86_64-efi")).unwrap();
        fs::write(root.join("boot/grub/grub.cfg"), "").unwrap();
        fs::write(
            root.join("usr/bin/grub-install"),
            "#!/bin/sh\necho 'grub-install mock'\nexit 0\n",
        )
        .unwrap();
        fs::write(
            root.join("usr/bin/grub-mkconfig"),
            "#!/bin/sh\necho 'grub-mkconfig mock'\nexit 0\n",
        )
        .unwrap();
        fs::write(root.join("usr/lib/grub/x86_64-efi/core.efi"), "module").unwrap();
        // Tornar executáveis
        fs::set_permissions(
            root.join("usr/bin/grub-install"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        fs::set_permissions(
            root.join("usr/bin/grub-mkconfig"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        Self { temp_dir, root }
    }

    /// Cria chroot mínimo para Limine
    #[allow(dead_code)]
    pub fn limine_minimal() -> Self {
        let temp_dir = TempDir::new().unwrap();
        let root = temp_dir.path().join("target");
        fs::create_dir_all(root.join("efi/EFI/Limine")).unwrap();
        fs::create_dir_all(root.join("usr/share/limine")).unwrap();
        fs::create_dir_all(root.join("usr/bin")).unwrap();
        fs::write(
            root.join("efi/limine.conf"),
            ":Test\nprotocol: linux\npath: /vmlinuz\n",
        )
        .unwrap();
        fs::write(root.join("usr/share/limine/BOOTX64.EFI"), "efi").unwrap();
        fs::write(
            root.join("usr/bin/install"),
            "#!/bin/sh\necho 'install mock'\nexit 0\n",
        )
        .unwrap();
        fs::set_permissions(
            root.join("usr/bin/install"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        Self { temp_dir, root }
    }

    /// Cria chroot mínimo para initramfs (mkinitcpio)
    #[allow(dead_code)]
    pub fn initramfs_minimal() -> Self {
        let temp_dir = TempDir::new().unwrap();
        let root = temp_dir.path().join("target");
        fs::create_dir_all(root.join("boot")).unwrap();
        fs::create_dir_all(root.join("etc/mkinitcpio.d")).unwrap();
        fs::create_dir_all(root.join("usr/bin")).unwrap();
        fs::create_dir_all(root.join("usr/lib/modules/6.12.1-test")).unwrap();
        fs::write(root.join("etc/mkinitcpio.conf"), "HOOKS=(base udev)\n").unwrap();
        fs::write(
            root.join("etc/mkinitcpio.d/linux.preset"),
            "ALL_kver='/boot/vmlinuz-linux'\ndefault_image='/boot/initramfs-linux.img'\n",
        )
        .unwrap();
        fs::write(root.join("boot/vmlinuz-linux"), "kernel").unwrap();
        fs::write(
            root.join("usr/bin/mkinitcpio"),
            "#!/bin/sh\necho 'mkinitcpio mock'\nexit 0\n",
        )
        .unwrap();
        fs::set_permissions(
            root.join("usr/bin/mkinitcpio"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        Self { temp_dir, root }
    }

    #[allow(dead_code)]
    /// Adiciona kernel ao chroot
    pub fn add_kernel(&self, name: &str, _version: &str) -> PathBuf {
        let path = self.root.join("boot").join(name);
        fs::write(&path, "kernel").unwrap();
        path
    }

    #[allow(dead_code)]
    /// Adiciona arquivo ao chroot
    pub fn add_file(&self, relative: &Path, content: &[u8]) -> PathBuf {
        let path = self.root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, content).unwrap();
        path
    }

    /// Retorna PathBuf para a raiz do chroot
    pub fn root_path(&self) -> &Path {
        &self.root
    }
}

/// Cria BootEnvironment padrão para testes GRUB
/// kernel_host_path deve ser o caminho real do kernel no host (ex: "/tmp/.../target/boot/vmlinuz-linux")
/// esp_logical_mount e boot_logical_mount são caminhos lógicos (ex: "/efi", "/boot")
pub fn boot_env_grub_efi_separate(
    kernel_host_path: &str,
    esp_logical_mount: &str,
    boot_logical_mount: &str,
) -> BootEnvironment {
    BootEnvironment {
        firmware_mode: FirmwareMode::Uefi,
        primary_bootloader: Some(BootloaderType::Grub),
        additional_bootloaders: Vec::new(),
        primary_esp: Some(EspInfo {
            device_path: PathBuf::from("/dev/mock-esp"),
            uuid: Some("mock-esp".into()),
            partuuid: None,
            label: Some("EFI".into()),
            mountpoint: Some(PathBuf::from(esp_logical_mount)),
            size: 512 * 1024 * 1024,
            free_space: Some(256 * 1024 * 1024),
            confidence: 100,
        }),
        other_esps: Vec::new(),
        boot_layout: if esp_logical_mount == boot_logical_mount {
            BootLayout::UnifiedBootOnEsp
        } else if esp_logical_mount == "/efi" {
            BootLayout::SeparateBootEfi
        } else {
            BootLayout::EfiAtEfiBootSeparate
        },
        kernels: vec![KernelInfo {
            path: PathBuf::from(kernel_host_path),
            version: "6.12.1-arch1-1".into(),
            is_default: true,
            size: 1024 * 1024,
        }],
        initramfs: Vec::new(),
        efi_boot_entries: vec![EfiBootEntry {
            boot_num: 1,
            label: "GRUB".into(),
            loader_path: r"\EFI\GRUB\grubx64.efi".into(),
            device_path: "mock".into(),
            arguments: None,
            is_active: true,
        }],
        efi_boot_order: Some(vec![1]),
        secure_boot: SecureBootState::Unknown,
        distribution: Some("CachyOS".into()),
        distribution_version: Some("20261101".into()),
    }
}

pub fn boot_env_limine_efi(kernel_host_path: &str, esp_logical_mount: &str) -> BootEnvironment {
    BootEnvironment {
        firmware_mode: FirmwareMode::Uefi,
        primary_bootloader: Some(BootloaderType::Limine),
        additional_bootloaders: Vec::new(),
        primary_esp: Some(EspInfo {
            device_path: PathBuf::from("/dev/mock-esp"),
            uuid: Some("mock-esp".into()),
            partuuid: None,
            label: Some("EFI".into()),
            mountpoint: Some(PathBuf::from(esp_logical_mount)),
            size: 512 * 1024 * 1024,
            free_space: Some(256 * 1024 * 1024),
            confidence: 100,
        }),
        other_esps: Vec::new(),
        boot_layout: BootLayout::EfiAtEfiBootSeparate,
        kernels: vec![KernelInfo {
            path: PathBuf::from(kernel_host_path),
            version: "6.12.1-arch1-1".into(),
            is_default: true,
            size: 1024 * 1024,
        }],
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
        distribution: Some("CachyOS".into()),
        distribution_version: None,
    }
}

pub fn boot_env_initramfs(kernel_host_path: &str) -> BootEnvironment {
    BootEnvironment {
        firmware_mode: FirmwareMode::Uefi,
        primary_bootloader: None,
        additional_bootloaders: Vec::new(),
        primary_esp: None,
        other_esps: Vec::new(),
        boot_layout: BootLayout::Unknown,
        kernels: vec![KernelInfo {
            path: PathBuf::from(kernel_host_path),
            version: "6.12.1-arch1-1".into(),
            is_default: true,
            size: 1024 * 1024,
        }],
        initramfs: Vec::new(),
        efi_boot_entries: Vec::new(),
        efi_boot_order: None,
        secure_boot: SecureBootState::Unknown,
        distribution: None,
        distribution_version: None,
    }
}

/// Cria LinuxInstallationCandidate padrão (Btrfs)
pub fn candidate_btrfs(root_device_path: &str) -> LinuxInstallationCandidate {
    LinuxInstallationCandidate {
        root_device: BlockDevice {
            path: PathBuf::from(root_device_path),
            name: "mock-root".into(),
            device_id: None,
            device_type: DeviceType::Partition,
            size: Some(100 * 1024 * 1024 * 1024),
            sector_size: None,
            logical_sector_size: None,
            model: None,
            serial: None,
            vendor: None,
            rotation_rate: None,
            removable: Some(false),
            read_only: Some(false),
            partition_table: None,
            uuid: Some("root-uuid".into()),
            partuuid: None,
            label: Some("ROOT".into()),
            partition_type: Some(PartitionType::LinuxFilesystem),
            filesystem: Some(FilesystemType::Btrfs),
            mountpoint: Some(PathBuf::from("/")),
            mountpoints: vec![PathBuf::from("/")],
            mount_options: vec!["rw".into(), "subvol=@".into()],
            parent: None,
            sysfs_path: None,
            children: Vec::new(),
        },
        root_filesystem: FilesystemInfo {
            fstype: FilesystemType::Btrfs,
            uuid: Some("root-uuid".into()),
            label: Some("ROOT".into()),
            partuuid: None,
            version: None,
            subsystems_uuid: None,
            subsystems_type: None,
        },
        boot_partitions: Vec::new(),
        additional_partitions: Vec::new(),
        distribution: Some("CachyOS".into()),
        version: None,
        distribution_id: Some("cachyos".into()),
        kernel_paths: vec![PathBuf::from("/boot/vmlinuz-linux")],
        initramfs_paths: vec![PathBuf::from("/boot/initramfs-linux.img")],
        has_fstab: true,
        fstab_content: Some(
            "UUID=root-uuid / btrfs rw,subvol=@ 0 0\nUUID=esp-uuid /efi vfat defaults 0 2\n".into(),
        ),
        has_os_release: true,
        is_btrfs_subvolume: true,
        btrfs_subvolume: Some("@".into()),
        confidence: 100,
        reasons: vec!["os-release".into(), "fstab".into()],
    }
}

#[allow(dead_code)]
pub fn candidate_ext4(root_device_path: &str) -> LinuxInstallationCandidate {
    let mut c = candidate_btrfs(root_device_path);
    c.root_device.filesystem = Some(FilesystemType::Ext4);
    c.root_filesystem.fstype = FilesystemType::Ext4;
    c.is_btrfs_subvolume = false;
    c.btrfs_subvolume = None;
    c.root_device.mount_options = vec!["rw".into(), "relatime".into()];
    c.fstab_content = Some(
        "UUID=root-uuid / ext4 rw,relatime 0 1\nUUID=esp-uuid /boot/efi vfat defaults 0 2\n".into(),
    );
    c
}

#[allow(dead_code)]
/// Cria RepairPlan para teste de transação
pub fn test_repair_plan(root: &Path, steps: Vec<RepairStep>) -> RepairPlan {
    create_repair_plan(
        "Plano de teste".into(),
        "Plano restrito ao diretório temporário".into(),
        steps,
        vec![root.to_path_buf()],
    )
}

#[allow(dead_code)]
/// Cria Transaction autorizada para testes
pub fn authorized_transaction(
    root: &Path,
    backup_root: &Path,
    steps: Vec<RepairStep>,
) -> Transaction {
    let plan = test_repair_plan(root, steps);
    Transaction::with_backup_root(plan, Some("test-session".into()), backup_root.to_path_buf())
}

#[allow(dead_code)]
/// Prepara transação: preflight + backup + confirmação
pub fn prepare_transaction(transaction: &mut Transaction) {
    transaction.run_preflight().unwrap();
    transaction.create_backup().unwrap();
    let dialog = transaction
        .request_confirmation("Confirmar execução")
        .unwrap();
    transaction
        .record_confirmation(dialog.fingerprint, true)
        .unwrap();
}

#[allow(dead_code)]
/// Verifica que nenhum mount do tempdir permanece ativo
pub fn assert_no_mounts_under(path: &Path) {
    let output = std::process::Command::new("mount")
        .output()
        .expect("falha ao executar mount");
    let mounts = String::from_utf8_lossy(&output.stdout);
    for line in mounts.lines() {
        if line.contains(&path.to_string_lossy().to_string()) {
            panic!("Mount órfão detectado: {}", line);
        }
    }
}

#[allow(dead_code)]
/// Cria RepairPlan para teste de transação
pub fn temp_plan(root: &Path, steps: Vec<RepairStep>) -> RepairPlan {
    create_repair_plan(
        "Plano temporário".into(),
        "Plano restrito ao diretório temporário".into(),
        steps,
        vec![root.to_path_buf()],
    )
}

/// Cria step de teste simples
pub fn test_step(
    id: &str,
    affected_paths: Vec<PathBuf>,
    commands: Vec<Vec<String>>,
    validation: Option<StepValidation>,
) -> RepairStep {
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

#[allow(dead_code)]
/// Step que sempre falha (exit code 1)
pub fn failing_step(id: &str, affected_paths: Vec<PathBuf>) -> RepairStep {
    test_step(id, affected_paths, vec![vec!["/bin/false".into()]], None)
}

#[allow(dead_code)]
/// Step com timeout (sleep longo)
pub fn timeout_step(id: &str, affected_paths: Vec<PathBuf>, seconds: u64) -> RepairStep {
    test_step(
        id,
        affected_paths,
        vec![vec!["sleep".into(), seconds.to_string()]],
        None,
    )
}

#[allow(dead_code)]
/// Step que sempre passa (true)
pub fn passing_step(id: &str, affected_paths: Vec<PathBuf>) -> RepairStep {
    test_step(id, affected_paths, vec![vec!["/bin/true".into()]], None)
}

/// Validação que verifica existência de arquivos
pub fn validation_exists(paths: Vec<PathBuf>) -> StepValidation {
    StepValidation {
        description: "Verificar arquivos criados".into(),
        requirements: paths
            .into_iter()
            .map(|p| PreflightRequirement::PathExists { path: p })
            .collect(),
    }
}

#[allow(dead_code)]
/// Executa reparador GRUB e retorna plano (sem aplicar)
pub fn build_grub_plan(
    env: &BootEnvironment,
    candidate: &LinuxInstallationCandidate,
    chroot_root: &Path,
) -> Result<RepairPlan, cachyos_boot_rescue::Error> {
    GrubRepair.build_repair_plan(env, candidate, &[], &Some(chroot_root.to_path_buf()))
}

#[allow(dead_code)]
pub fn build_limine_plan(
    env: &BootEnvironment,
    candidate: &LinuxInstallationCandidate,
    chroot_root: &Path,
) -> Result<RepairPlan, cachyos_boot_rescue::Error> {
    LimineRepair.build_repair_plan(env, candidate, &[], &Some(chroot_root.to_path_buf()))
}

#[allow(dead_code)]
pub fn build_initramfs_plan(
    env: &BootEnvironment,
    candidate: &LinuxInstallationCandidate,
    chroot_root: &Path,
) -> Result<RepairPlan, cachyos_boot_rescue::Error> {
    InitramfsRepair.build_repair_plan(env, candidate, &[], &Some(chroot_root.to_path_buf()))
}

#[allow(dead_code)]
/// Verifica se plano preserva Microsoft e fallback
pub fn assert_preserves_microsoft_and_fallback(plan: &RepairPlan) {
    for step in &plan.steps {
        for path in &step.affected_paths {
            let path_str = path.to_string_lossy();
            assert!(
                !path_str.contains("EFI/Microsoft"),
                "Plano afeta EFI/Microsoft: {}",
                path_str
            );
            assert!(
                !path_str.ends_with("EFI/BOOT/BOOTX64.EFI"),
                "Plano afeta fallback compartilhado: {}",
                path_str
            );
        }
    }
}

/// Verifica se plano usa caminhos lógicos corretos (não device paths)
#[allow(dead_code)]
pub fn assert_uses_logical_paths(plan: &RepairPlan) {
    for step in &plan.steps {
        for cmd in &step.commands {
            for arg in cmd {
                // Não deve conter /dev/ paths nos argumentos
                assert!(
                    !arg.starts_with("/dev/"),
                    "Comando usa device path: {}",
                    arg
                );
            }
        }
    }
}

/// Limpa variáveis de ambiente que podem afetar testes
#[allow(dead_code)]
pub fn sanitize_env() {
    // Remover variáveis que podem mudar comportamento
    // SAFETY: Testes rodam em single-thread, sem concorrência com outras threads
    unsafe {
        std::env::remove_var("LANG");
        std::env::remove_var("LC_ALL");
        std::env::remove_var("LANGUAGE");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_chroot_grub_minimal_creates_structure() {
        let chroot = TestChroot::grub_minimal();
        assert!(chroot.root.join("boot/grub").exists());
        assert!(chroot.root.join("efi/EFI/GRUB").exists());
        assert!(chroot.root.join("usr/bin/grub-install").exists());
        assert!(chroot.root.join("usr/bin/grub-mkconfig").exists());
    }

    #[test]
    fn test_chroot_limine_minimal_creates_structure() {
        let chroot = TestChroot::limine_minimal();
        assert!(chroot.root.join("efi/EFI/Limine").exists());
        assert!(chroot.root.join("efi/limine.conf").exists());
        assert!(chroot.root.join("usr/share/limine/BOOTX64.EFI").exists());
    }

    #[test]
    fn test_chroot_initramfs_minimal_creates_structure() {
        let chroot = TestChroot::initramfs_minimal();
        assert!(chroot.root.join("etc/mkinitcpio.conf").exists());
        assert!(chroot.root.join("etc/mkinitcpio.d/linux.preset").exists());
        assert!(chroot.root.join("usr/bin/mkinitcpio").exists());
    }

    #[test]
    fn test_boot_env_grub_creates_valid_env() {
        let env = boot_env_grub_efi_separate("/boot/vmlinuz-linux", "/efi", "/boot");
        assert_eq!(env.firmware_mode, FirmwareMode::Uefi);
        assert_eq!(env.primary_bootloader, Some(BootloaderType::Grub));
        assert!(env.primary_esp.is_some());
        assert!(!env.kernels.is_empty());
    }
}
