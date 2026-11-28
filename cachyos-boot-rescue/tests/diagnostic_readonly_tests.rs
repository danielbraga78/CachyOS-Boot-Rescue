//! Teste de diagnóstico somente leitura (Fase 9)
//!
//! Verifica que a execução do diagnóstico não altera nenhum arquivo
//! (conteúdo/hash e mtime preservados) em diretórios temporários,
//! incluindo layouts de /boot, /efi e ESP.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use cachyos_boot_rescue::diagnostic::run_diagnostic;
use cachyos_boot_rescue::diagnostic::types::DiagnosticConfig;
use cachyos_boot_rescue::discovery::types::{
    BlockDevice, DeviceType, DiscoveryReport, FilesystemInfo, FilesystemType,
    LinuxInstallationCandidate, PartitionType, UefiState,
};
use chrono::Utc;

fn snapshot(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)> {
    let mut out = BTreeMap::new();
    if dir.is_dir() {
        collect_snapshot(dir, dir, &mut out);
    }
    out
}

#[allow(clippy::collapsible_if)]
fn collect_snapshot(
    root: &Path,
    current: &Path,
    out: &mut BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)>,
) {
    if let Ok(entries) = fs::read_dir(current) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_snapshot(root, &path, out);
            } else if let (Ok(content), Ok(meta)) = (fs::read(&path), path.metadata()) {
                if let Ok(mtime) = meta.modified() {
                    let relative = path.strip_prefix(root).unwrap_or(&path);
                    out.insert(relative.to_path_buf(), (content, mtime));
                }
            }
        }
    }
}

fn make_candidate(root: &Path) -> LinuxInstallationCandidate {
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
            label: Some("ROOT".into()),
            partition_type: Some(PartitionType::LinuxFilesystem),
            filesystem: Some(FilesystemType::Ext4),
            mountpoint: Some(PathBuf::from("/")),
            mountpoints: vec![PathBuf::from("/")],
            mount_options: vec!["rw".into()],
            parent: None,
            sysfs_path: None,
            children: Vec::new(),
        },
        root_filesystem: FilesystemInfo {
            fstype: FilesystemType::Ext4,
            uuid: Some("root".into()),
            label: Some("ROOT".into()),
            partuuid: None,
            version: None,
            subsystems_uuid: None,
            subsystems_type: None,
        },
        boot_partitions: Vec::new(),
        additional_partitions: Vec::new(),
        distribution: Some("TestOS".into()),
        version: None,
        distribution_id: Some("testos".into()),
        kernel_paths: vec![root.join("boot/vmlinuz-linux")],
        initramfs_paths: Vec::new(),
        has_fstab: false,
        fstab_content: None,
        has_os_release: false,
        is_btrfs_subvolume: false,
        btrfs_subvolume: None,
        confidence: 100,
        reasons: vec!["test".into()],
    }
}

fn make_discovery(root: &Path) -> DiscoveryReport {
    DiscoveryReport {
        timestamp: Utc::now(),
        session_id: "diagnostic-readonly-test".into(),
        uefi_state: UefiState::Unknown,
        devices: Vec::new(),
        esp_candidates: Vec::new(),
        linux_candidates: vec![make_candidate(root)],
        diagnostics: Vec::new(),
        lsblk_version: None,
        blkid_version: None,
    }
}

#[test]
fn test_diagnostic_readonly_preserves_hash_and_mtime() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();

    // Estrutura de boot/ESP sintética
    fs::create_dir_all(root.join("boot/grub")).unwrap();
    fs::create_dir_all(root.join("efi/EFI/GRUB")).unwrap();
    fs::write(root.join("boot/grub/grub.cfg"), "set root=(hd0,gpt1)\n").unwrap();
    fs::write(root.join("efi/EFI/GRUB/grubx64.efi"), b"grub-binary").unwrap();
    fs::write(root.join("boot/vmlinuz-linux"), b"kernel-image").unwrap();
    fs::write(
        root.join("efi/limine.conf"),
        ":Test\nprotocol: linux\npath: /vmlinuz\n",
    )
    .unwrap();

    let before = snapshot(root);

    let discovery = make_discovery(root);
    let config = DiagnosticConfig {
        check_grub: true,
        check_limine: true,
        check_systemd_boot: true,
        check_efi_entries: false, // sem UEFI real no host de teste
        check_secure_boot: false,
        check_kernels: true,
        check_fstab_mount: true,
        check_timeout_secs: 10,
        use_chroot: false,
        chroot_root: None,
    };

    let result = run_diagnostic(&discovery, 0, None, config);
    assert!(
        result.is_ok(),
        "diagnóstico deve executar sem escrever: {:?}",
        result.err()
    );

    let after = snapshot(root);

    // Mesmos arquivos
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>()
    );

    // Conteúdo (hash) e mtime preservados para cada arquivo
    for (relative, (content_before, mtime_before)) in &before {
        let (content_after, mtime_after) = after
            .get(relative)
            .unwrap_or_else(|| panic!("arquivo sumiu após diagnóstico: {}", relative.display()));
        assert_eq!(
            content_before,
            content_after,
            "conteúdo alterado: {}",
            relative.display()
        );
        assert_eq!(
            mtime_before,
            mtime_after,
            "mtime alterado: {}",
            relative.display()
        );
    }
}
