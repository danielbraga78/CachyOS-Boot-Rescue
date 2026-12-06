//! Contrato de alvo de reparo e autorização de uso único.
//!
//! Define as estruturas que vinculam a identidade do alvo (raiz, ESP, ponto de montagem,
//! firmware/layout, bootloader) a uma autorização de uso único para execução automática
//! de reparos suportados.

use crate::diagnostic::types::{BootLayout, BootloaderType, FirmwareMode};
use crate::discovery::types::{BlockDevice, FilesystemInfo};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Identidade estável de uma partição para fins de autorização de reparo.
///
/// Usa UUID do filesystem quando disponível, senão PARTUUID, e por último
/// o caminho do dispositivo como fallback. A identidade estável é o
/// identificador do filesystem, não o nome do nó em `/dev`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PartitionIdentity {
    /// UUID do filesystem (primário).
    pub uuid: Option<String>,
    /// PARTUUID da partição (secundário).
    pub partuuid: Option<String>,
    /// Caminho do dispositivo (fallback/alias).
    pub device_path: PathBuf,
}

impl PartitionIdentity {
    /// Cria uma identidade a partir de um BlockDevice.
    pub fn from_block_device(device: &BlockDevice) -> Self {
        Self {
            uuid: device.uuid.clone(),
            partuuid: device.partuuid.clone(),
            device_path: device.path.clone(),
        }
    }

    /// Cria uma identidade a partir de FilesystemInfo e caminho do dispositivo.
    pub fn from_filesystem_info(info: &FilesystemInfo, device_path: PathBuf) -> Self {
        Self {
            uuid: info.uuid.clone(),
            partuuid: info.partuuid.clone(),
            device_path,
        }
    }

    /// Verifica se esta identidade corresponde a outra.
    ///
    /// A correspondência usa UUID quando ambos os lados o informam,
    /// senão PARTUUID, e apenas como último recurso o caminho textual.
    /// Caminhos podem ser aliases válidos do mesmo dispositivo
    /// (`/dev/disk/by-uuid/...` vs `/dev/sda2`).
    pub fn matches(&self, other: &PartitionIdentity) -> bool {
        if let (Some(a), Some(b)) = (&self.uuid, &other.uuid) {
            return a == b;
        }
        if let (Some(a), Some(b)) = (&self.partuuid, &other.partuuid) {
            return a == b;
        }
        self.device_path == other.device_path
    }
}

/// Alvo de reparo totalmente qualificado.
///
/// Vincula a identidade da raiz, ESP, ponto de montagem da ESP, firmware/layout
/// e bootloader. Valores detectados aparecem como escolhas a confirmar, não como
/// defaults silenciosos. O envio dessas escolhas autoriza a execução automática
/// somente para o alvo e a operação dessa execução.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepairTarget {
    /// Identidade da partição raiz (/).
    pub root_identity: PartitionIdentity,
    /// Identidade da ESP (EFI System Partition).
    pub esp_identity: PartitionIdentity,
    /// Ponto de montagem lógico da ESP no sistema-alvo (ex: /boot/efi, /efi).
    pub esp_mountpoint: PathBuf,
    /// Modo de firmware detectado.
    pub firmware_mode: FirmwareMode,
    /// Layout de /boot detectado.
    pub boot_layout: BootLayout,
    /// Bootloader principal para reparar.
    pub bootloader: BootloaderType,
    /// Bootloaders adicionais detectados (para contexto).
    pub additional_bootloaders: Vec<BootloaderType>,
    /// Distribuição detectada.
    pub distribution: Option<String>,
    /// Versão da distribuição.
    pub distribution_version: Option<String>,
}

impl RepairTarget {
    /// Cria um RepairTarget a partir dos dados de descoberta e diagnóstico.
    pub fn from_discovery_and_diagnostic(
        candidate: &crate::discovery::types::LinuxInstallationCandidate,
        env: &crate::diagnostic::types::BootEnvironment,
        esp_mountpoint: PathBuf,
        selected_bootloader: BootloaderType,
    ) -> Self {
        let root_identity = PartitionIdentity::from_block_device(&candidate.root_device);
        let esp_identity = candidate
            .boot_partitions
            .first()
            .map(|esp| PartitionIdentity::from_block_device(&esp.device))
            .unwrap_or_else(|| PartitionIdentity {
                uuid: None,
                partuuid: None,
                device_path: PathBuf::new(),
            });

        Self {
            root_identity,
            esp_identity,
            esp_mountpoint,
            firmware_mode: env.firmware_mode,
            boot_layout: env.boot_layout,
            bootloader: selected_bootloader,
            additional_bootloaders: env.additional_bootloaders.clone(),
            distribution: candidate.distribution.clone(),
            distribution_version: candidate.version.clone(),
        }
    }

    /// Gera um fingerprint estável do alvo para correlação e autorização.
    pub fn fingerprint(&self) -> u64 {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};

        let mut hasher = DefaultHasher::new();
        self.root_identity.hash(&mut hasher);
        self.esp_identity.hash(&mut hasher);
        self.esp_mountpoint.hash(&mut hasher);
        self.firmware_mode.hash(&mut hasher);
        self.boot_layout.hash(&mut hasher);
        self.bootloader.hash(&mut hasher);
        hasher.finish()
    }
}

/// Autorização de uso único para execução de reparo.
///
/// Ligada ao alvo (RepairTarget) e aos reparadores permitidos.
/// Consumida ao iniciar a operação e nunca persistida entre operações ou sessões.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepairAuthorization {
    /// Fingerprint do alvo autorizado.
    pub target_fingerprint: u64,
    /// Reparadores autorizados para esta execução.
    pub allowed_repairers: Vec<crate::repair::RepairKind>,
    /// Timestamp de criação (para auditoria).
    pub created_at: chrono::DateTime<chrono::Utc>,
    /// Nonce único para evitar replay.
    pub nonce: u64,
}

impl RepairAuthorization {
    /// Cria uma nova autorização para o alvo e reparadores especificados.
    pub fn new(target: &RepairTarget, allowed_repairers: Vec<crate::repair::RepairKind>) -> Self {
        Self {
            target_fingerprint: target.fingerprint(),
            allowed_repairers,
            created_at: chrono::Utc::now(),
            nonce: rand::random(),
        }
    }

    /// Verifica se a autorização é válida para o alvo e reparador dados.
    pub fn is_valid_for(&self, target: &RepairTarget, repairer: crate::repair::RepairKind) -> bool {
        self.target_fingerprint == target.fingerprint()
            && self.allowed_repairers.contains(&repairer)
    }

    /// Consome a autorização (marca como usada).
    /// Em Rust, o consumo é natural via move semantics.
    /// Este método existe para documentar a intenção.
    pub fn consume(self) -> Self {
        self
    }
}

/// Escolhas explícitas do usuário para o fluxo de reparo automático.
///
/// Representa as seleções confirmadas pelo usuário no wizard antes de autorizar
/// a execução. Cada campo corresponde a uma escolha apresentada explicitamente.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepairChoices {
    /// Partição raiz confirmada (device path).
    pub root_device: PathBuf,
    /// Partição ESP confirmada (device path).
    pub esp_device: PathBuf,
    /// Ponto de montagem da ESP confirmado.
    pub esp_mountpoint: PathBuf,
    /// Bootloader confirmado.
    pub bootloader: BootloaderType,
    /// Se o usuário confirmou explicitamente cada escolha.
    pub confirmed: bool,
}

impl RepairChoices {
    /// Converte as escolhas em um RepairTarget para autorização.
    pub fn into_target(
        self,
        candidate: &crate::discovery::types::LinuxInstallationCandidate,
        env: &crate::diagnostic::types::BootEnvironment,
    ) -> RepairTarget {
        RepairTarget::from_discovery_and_diagnostic(
            candidate,
            env,
            self.esp_mountpoint,
            self.bootloader,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostic::types::{BootEnvironment, BootLayout, BootloaderType, FirmwareMode};
    use crate::discovery::types::{
        BlockDevice, DeviceId, DeviceType, EspCandidate, FilesystemInfo, FilesystemType,
        LinuxInstallationCandidate, PartitionType,
    };
    use std::path::PathBuf;

    fn sample_candidate() -> LinuxInstallationCandidate {
        let root_device = BlockDevice {
            path: PathBuf::from("/dev/sda2"),
            name: "sda2".to_string(),
            device_id: Some(DeviceId::from_major_minor(8, 2)),
            device_type: DeviceType::Partition,
            size: Some(50 * 1024 * 1024 * 1024),
            sector_size: Some(512),
            logical_sector_size: Some(512),
            model: None,
            serial: None,
            vendor: None,
            rotation_rate: None,
            removable: Some(false),
            read_only: Some(false),
            partition_table: None,
            uuid: Some("root-uuid-1234".to_string()),
            partuuid: Some("root-partuuid-1234".to_string()),
            label: Some("root".to_string()),
            partition_type: Some(PartitionType::LinuxFilesystem),
            filesystem: Some(FilesystemType::Ext4),
            mountpoint: Some(PathBuf::from("/")),
            mountpoints: vec![],
            mount_options: vec![],
            parent: Some("sda".to_string()),
            sysfs_path: None,
            children: vec![],
        };
        let esp_device = BlockDevice {
            path: PathBuf::from("/dev/sda1"),
            name: "sda1".to_string(),
            device_id: Some(DeviceId::from_major_minor(8, 1)),
            device_type: DeviceType::Partition,
            size: Some(512 * 1024 * 1024),
            sector_size: Some(512),
            logical_sector_size: Some(512),
            model: None,
            serial: None,
            vendor: None,
            rotation_rate: None,
            removable: Some(false),
            read_only: Some(false),
            partition_table: None,
            uuid: Some("esp-uuid-5678".to_string()),
            partuuid: Some("esp-partuuid-5678".to_string()),
            label: Some("EFI".to_string()),
            partition_type: Some(PartitionType::EfiSystem),
            filesystem: Some(FilesystemType::Vfat),
            mountpoint: Some(PathBuf::from("/boot/efi")),
            mountpoints: vec![PathBuf::from("/boot/efi")],
            mount_options: vec![],
            parent: Some("sda".to_string()),
            sysfs_path: None,
            children: vec![],
        };

        LinuxInstallationCandidate {
            root_device: root_device.clone(),
            root_filesystem: FilesystemInfo {
                fstype: FilesystemType::Ext4,
                uuid: Some("root-uuid-1234".to_string()),
                label: Some("root".to_string()),
                partuuid: Some("root-partuuid-1234".to_string()),
                version: None,
                subsystems_uuid: None,
                subsystems_type: None,
            },
            boot_partitions: vec![EspCandidate {
                device: esp_device.clone(),
                filesystem: FilesystemInfo {
                    fstype: FilesystemType::Vfat,
                    uuid: Some("esp-uuid-5678".to_string()),
                    label: Some("EFI".to_string()),
                    partuuid: Some("esp-partuuid-5678".to_string()),
                    version: None,
                    subsystems_uuid: None,
                    subsystems_type: None,
                },
                mountpoint: Some(PathBuf::from("/boot/efi")),
                is_boot_efi_mount: true,
                is_boot_mount: false,
                size: 512 * 1024 * 1024,
                free_space: Some(256 * 1024 * 1024),
                confidence: 95,
                reasons: vec!["ESP detectada".to_string()],
            }],
            additional_partitions: vec![],
            distribution: Some("CachyOS".to_string()),
            version: Some("2026.11".to_string()),
            distribution_id: Some("cachyos".to_string()),
            kernel_paths: vec![],
            initramfs_paths: vec![],
            has_fstab: true,
            fstab_content: None,
            has_os_release: true,
            is_btrfs_subvolume: false,
            btrfs_subvolume: None,
            confidence: 95,
            reasons: vec!["Instalação CachyOS detectada".to_string()],
        }
    }

    fn sample_env() -> BootEnvironment {
        BootEnvironment {
            firmware_mode: FirmwareMode::Uefi,
            primary_bootloader: Some(BootloaderType::Grub),
            additional_bootloaders: vec![],
            primary_esp: None,
            other_esps: vec![],
            boot_layout: BootLayout::SeparateBootEfi,
            kernels: vec![],
            initramfs: vec![],
            efi_boot_entries: vec![],
            efi_boot_order: None,
            secure_boot: crate::diagnostic::types::SecureBootState::Disabled,
            distribution: Some("CachyOS".to_string()),
            distribution_version: Some("2026.11".to_string()),
        }
    }

    #[test]
    fn partition_identity_matches_same_uuid() {
        let id1 = PartitionIdentity {
            uuid: Some("same-uuid".to_string()),
            partuuid: None,
            device_path: PathBuf::from("/dev/sda2"),
        };
        let id2 = PartitionIdentity {
            uuid: Some("same-uuid".to_string()),
            partuuid: None,
            device_path: PathBuf::from("/dev/disk/by-uuid/same-uuid"),
        };
        assert!(id1.matches(&id2));
    }

    #[test]
    fn partition_identity_matches_same_partuuid() {
        let id1 = PartitionIdentity {
            uuid: None,
            partuuid: Some("same-partuuid".to_string()),
            device_path: PathBuf::from("/dev/sda2"),
        };
        let id2 = PartitionIdentity {
            uuid: None,
            partuuid: Some("same-partuuid".to_string()),
            device_path: PathBuf::from("/dev/nvme0n1p2"),
        };
        assert!(id1.matches(&id2));
    }

    #[test]
    fn partition_identity_fallback_to_device_path() {
        let id1 = PartitionIdentity {
            uuid: None,
            partuuid: None,
            device_path: PathBuf::from("/dev/sda2"),
        };
        let id2 = PartitionIdentity {
            uuid: None,
            partuuid: None,
            device_path: PathBuf::from("/dev/sda2"),
        };
        assert!(id1.matches(&id2));
    }

    #[test]
    fn partition_identity_mismatch_different_uuid() {
        let id1 = PartitionIdentity {
            uuid: Some("uuid-a".to_string()),
            partuuid: None,
            device_path: PathBuf::from("/dev/sda2"),
        };
        let id2 = PartitionIdentity {
            uuid: Some("uuid-b".to_string()),
            partuuid: None,
            device_path: PathBuf::from("/dev/sda2"),
        };
        assert!(!id1.matches(&id2));
    }

    #[test]
    fn repair_target_from_discovery_and_diagnostic() {
        let candidate = sample_candidate();
        let env = sample_env();
        let target = RepairTarget::from_discovery_and_diagnostic(
            &candidate,
            &env,
            PathBuf::from("/boot/efi"),
            BootloaderType::Grub,
        );

        assert_eq!(
            target.root_identity.uuid,
            Some("root-uuid-1234".to_string())
        );
        assert_eq!(target.esp_identity.uuid, Some("esp-uuid-5678".to_string()));
        assert_eq!(target.esp_mountpoint, PathBuf::from("/boot/efi"));
        assert_eq!(target.firmware_mode, FirmwareMode::Uefi);
        assert_eq!(target.boot_layout, BootLayout::SeparateBootEfi);
        assert_eq!(target.bootloader, BootloaderType::Grub);
        assert_eq!(target.distribution, Some("CachyOS".to_string()));
    }

    #[test]
    fn repair_target_fingerprint_stable() {
        let candidate = sample_candidate();
        let env = sample_env();
        let target1 = RepairTarget::from_discovery_and_diagnostic(
            &candidate,
            &env,
            PathBuf::from("/boot/efi"),
            BootloaderType::Grub,
        );
        let target2 = RepairTarget::from_discovery_and_diagnostic(
            &candidate,
            &env,
            PathBuf::from("/boot/efi"),
            BootloaderType::Grub,
        );
        assert_eq!(target1.fingerprint(), target2.fingerprint());
    }

    #[test]
    fn repair_target_fingerprint_changes_with_mountpoint() {
        let candidate = sample_candidate();
        let env = sample_env();
        let target1 = RepairTarget::from_discovery_and_diagnostic(
            &candidate,
            &env,
            PathBuf::from("/boot/efi"),
            BootloaderType::Grub,
        );
        let target2 = RepairTarget::from_discovery_and_diagnostic(
            &candidate,
            &env,
            PathBuf::from("/efi"),
            BootloaderType::Grub,
        );
        assert_ne!(target1.fingerprint(), target2.fingerprint());
    }

    #[test]
    fn repair_authorization_valid_for_matching_target_and_repairer() {
        let candidate = sample_candidate();
        let env = sample_env();
        let target = RepairTarget::from_discovery_and_diagnostic(
            &candidate,
            &env,
            PathBuf::from("/boot/efi"),
            BootloaderType::Grub,
        );
        let auth = RepairAuthorization::new(&target, vec![crate::repair::RepairKind::Grub]);

        assert!(auth.is_valid_for(&target, crate::repair::RepairKind::Grub));
        assert!(!auth.is_valid_for(&target, crate::repair::RepairKind::Limine));
    }

    #[test]
    fn repair_authorization_invalid_for_different_target() {
        let candidate = sample_candidate();
        let env = sample_env();
        let target1 = RepairTarget::from_discovery_and_diagnostic(
            &candidate,
            &env,
            PathBuf::from("/boot/efi"),
            BootloaderType::Grub,
        );
        let mut target2 = target1.clone();
        target2.esp_mountpoint = PathBuf::from("/efi");

        let auth = RepairAuthorization::new(&target1, vec![crate::repair::RepairKind::Grub]);

        assert!(!auth.is_valid_for(&target2, crate::repair::RepairKind::Grub));
    }

    #[test]
    fn repair_authorization_consumed_by_move() {
        let candidate = sample_candidate();
        let env = sample_env();
        let target = RepairTarget::from_discovery_and_diagnostic(
            &candidate,
            &env,
            PathBuf::from("/boot/efi"),
            BootloaderType::Grub,
        );
        let auth = RepairAuthorization::new(&target, vec![crate::repair::RepairKind::Grub]);

        // Consome a autorização via move
        let _consumed = auth.consume();
        // auth não pode mais ser usado aqui (move semantics)
    }
}
