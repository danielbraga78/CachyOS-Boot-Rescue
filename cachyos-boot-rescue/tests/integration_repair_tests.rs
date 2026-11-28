//! Testes de integração para fluxos de reparo (Fase 9)
//!
//! Cobre: construção de planos de reparo -> transação
//! Todos usam fixtures e mocks, sem hardware real.
//! O caso de sucesso é obrigatório: nenhum teste permite que `Err` passe.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

use cachyos_boot_rescue::diagnostic::types::{BootLayout, EspInfo, KernelInfo};
use cachyos_boot_rescue::operations::backup::{PreflightRequirement, TransactionState};
use cachyos_boot_rescue::repair::{BootloaderRepair, GrubRepair, InitramfsRepair, LimineRepair};
use common::*;

/// Monta um chroot GRUB sintético com a ESP em `esp_logical` e /boot em
/// `boot_logical`. Cria kernel, grub-install, grub-mkconfig e módulos EFI.
fn grub_chroot(esp_logical: &str, boot_logical: &str) -> (TempDir, PathBuf, PathBuf) {
    let temp_dir = TempDir::new().unwrap();
    let root = temp_dir.path().join("target");
    let esp_root = root.join(esp_logical.trim_start_matches('/'));
    let boot_dir = root.join(boot_logical.trim_start_matches('/'));

    fs::create_dir_all(boot_dir.join("grub")).unwrap();
    fs::create_dir_all(esp_root.join("EFI/GRUB")).unwrap();
    fs::create_dir_all(root.join("usr/bin")).unwrap();
    fs::create_dir_all(root.join("usr/lib/grub/x86_64-efi")).unwrap();
    fs::write(boot_dir.join("grub/grub.cfg"), "").unwrap();
    fs::write(boot_dir.join("vmlinuz-linux"), b"kernel").unwrap();
    fs::write(root.join("usr/bin/grub-install"), b"tool").unwrap();
    fs::write(root.join("usr/bin/grub-mkconfig"), b"tool").unwrap();
    fs::write(root.join("usr/lib/grub/x86_64-efi/core.efi"), b"module").unwrap();

    let kernel_host_path = boot_dir.join("vmlinuz-linux");
    (temp_dir, root, kernel_host_path)
}

/// Monta um chroot Limine sintético com a ESP em `esp_logical`.
fn limine_chroot(esp_logical: &str) -> (TempDir, PathBuf, PathBuf) {
    let temp_dir = TempDir::new().unwrap();
    let root = temp_dir.path().join("target");
    let esp_root = root.join(esp_logical.trim_start_matches('/'));

    fs::create_dir_all(esp_root.join("EFI/Limine")).unwrap();
    fs::create_dir_all(root.join("usr/share/limine")).unwrap();
    fs::create_dir_all(root.join("usr/bin")).unwrap();
    fs::write(
        esp_root.join("limine.conf"),
        ":Test\nprotocol: linux\npath: /vmlinuz\n",
    )
    .unwrap();
    fs::write(root.join("usr/share/limine/BOOTX64.EFI"), b"efi").unwrap();
    fs::write(root.join("usr/bin/install"), b"tool").unwrap();

    let kernel_host_path = esp_root.join("vmlinuz");
    (temp_dir, root, kernel_host_path)
}

fn expect_grub_plan_ok(
    env: &cachyos_boot_rescue::diagnostic::types::BootEnvironment,
    candidate: &cachyos_boot_rescue::discovery::types::LinuxInstallationCandidate,
    root: &Path,
) -> cachyos_boot_rescue::operations::backup::RepairPlan {
    let result = GrubRepair.build_repair_plan(env, candidate, &[], &Some(root.to_path_buf()));
    let plan = result.expect("O plano GRUB deve ser construído com sucesso");
    assert_eq!(plan.steps.len(), 2); // grub-install + grub-mkconfig
    assert_preserves_microsoft_and_fallback(&plan);
    assert_uses_logical_paths(&plan);
    plan
}

#[test]
fn test_grub_plan_efi_separate_builds_valid_plan() {
    sanitize_env();
    let (_temp, root, kernel_host_path) = grub_chroot("efi", "boot");
    let env =
        boot_env_grub_efi_separate(kernel_host_path.to_string_lossy().as_ref(), "/efi", "/boot");
    let candidate = candidate_btrfs("/dev/nvme0n1p2");

    let plan = expect_grub_plan_ok(&env, &candidate, &root);

    let install_step = &plan.steps[0];
    assert!(install_step.precondition.is_some());
    let precond = install_step.precondition.as_ref().unwrap();
    assert!(
        precond
            .requirements
            .iter()
            .any(|r| matches!(r, PreflightRequirement::MountPoint { .. }))
    );
    assert!(precond.requirements.iter().any(
        |r| matches!(r, PreflightRequirement::CommandExists { command } if command == "chroot")
    ));
    assert!(install_step.validation.is_some());
    let val = install_step.validation.as_ref().unwrap();
    assert!(val.requirements.iter().any(
        |r| matches!(r, PreflightRequirement::PathExists { path } if path.ends_with("grubx64.efi"))
    ));

    // O plano usa o --efi-directory declarado (não auto-seleciona outras ESPs)
    let install_cmd = &plan.steps[0].commands[0];
    assert!(install_cmd.iter().any(|a| a == "--efi-directory"));
    assert!(install_cmd.iter().any(|a| a == "/efi"));
}

#[test]
fn test_grub_plan_efi_boot_efi_builds_valid_plan() {
    sanitize_env();
    // ESP em /boot/efi, /boot separado
    let (_temp, root, kernel_host_path) = grub_chroot("boot/efi", "boot");
    let env = boot_env_grub_efi_separate(
        kernel_host_path.to_string_lossy().as_ref(),
        "/boot/efi",
        "/boot",
    );
    let candidate = candidate_btrfs("/dev/nvme0n1p2");

    let plan = expect_grub_plan_ok(&env, &candidate, &root);

    let install_cmd = &plan.steps[0].commands[0];
    assert!(install_cmd.iter().any(|a| a == "--efi-directory"));
    assert!(install_cmd.iter().any(|a| a == "/boot/efi"));
}

#[test]
fn test_grub_plan_efi_boot_builds_valid_plan() {
    sanitize_env();
    // ESP em /boot (layout unificado)
    let (_temp, root, kernel_host_path) = grub_chroot("boot", "boot");
    let env = boot_env_grub_efi_separate(
        kernel_host_path.to_string_lossy().as_ref(),
        "/boot",
        "/boot",
    );
    let candidate = candidate_btrfs("/dev/nvme0n1p2");

    let plan = expect_grub_plan_ok(&env, &candidate, &root);

    let install_cmd = &plan.steps[0].commands[0];
    assert!(install_cmd.iter().any(|a| a == "--efi-directory"));
    assert!(install_cmd.iter().any(|a| a == "/boot"));
}

#[test]
fn test_limine_plan_efi_builds_valid_plan() {
    sanitize_env();
    // Limine com ESP em /efi
    let (_temp, root, kernel_host_path) = limine_chroot("efi");
    let env = boot_env_limine_efi(kernel_host_path.to_string_lossy().as_ref(), "/efi");
    let candidate = candidate_btrfs("/dev/nvme0n1p2");

    let result = LimineRepair.build_repair_plan(&env, &candidate, &[], &Some(root.to_path_buf()));
    let plan = result.expect("O plano Limine deve ser construído com sucesso");
    assert_eq!(plan.steps.len(), 1); // limine-efi-copy
    assert_preserves_microsoft_and_fallback(&plan);
    assert_uses_logical_paths(&plan);

    let step = &plan.steps[0];
    assert_eq!(step.id, "limine-efi-copy");
    assert!(step.commands[0].iter().any(|a| a == "/usr/bin/install"));
    assert!(step.commands[0].iter().any(|a| a.contains("BOOTX64.EFI")));
}

#[test]
fn test_limine_plan_efi_boot_builds_valid_plan() {
    sanitize_env();
    // Limine com ESP em /boot
    let (_temp, root, kernel_host_path) = limine_chroot("boot");
    let env = boot_env_limine_efi(kernel_host_path.to_string_lossy().as_ref(), "/boot");
    let candidate = candidate_btrfs("/dev/nvme0n1p2");

    let result = LimineRepair.build_repair_plan(&env, &candidate, &[], &Some(root.to_path_buf()));
    let plan = result.expect("O plano Limine deve ser construído com sucesso");
    assert_eq!(plan.steps.len(), 1);
    assert_preserves_microsoft_and_fallback(&plan);
    assert_uses_logical_paths(&plan);

    let step = &plan.steps[0];
    assert_eq!(step.id, "limine-efi-copy");
    assert!(step.commands[0].iter().any(|a| a == "/usr/bin/install"));
}

#[test]
fn test_initramfs_plan_builds_valid_plan() {
    sanitize_env();
    let chroot = TestChroot::initramfs_minimal();

    let kernel_host_path = chroot
        .root
        .join("boot/vmlinuz-linux")
        .to_string_lossy()
        .to_string();
    let env = boot_env_initramfs(&kernel_host_path);
    let candidate = candidate_btrfs("/dev/nvme0n1p2");

    // Caso de sucesso obrigatório
    let result = InitramfsRepair.build_repair_plan(
        &env,
        &candidate,
        &[],
        &Some(chroot.root_path().to_path_buf()),
    );
    let plan = result.expect("O plano initramfs deve ser construído com sucesso");
    assert_eq!(plan.steps.len(), 1); // mkinitcpio-preset-build
    let step = &plan.steps[0];
    assert_eq!(step.id, "mkinitcpio-preset-build");
    assert_eq!(step.commands[0][2], "/usr/bin/mkinitcpio");
    assert_eq!(step.commands[0][3], "-P");

    // Verificar affected_paths inclui .old
    let has_old = step
        .affected_paths
        .iter()
        .any(|p| p.to_string_lossy().ends_with(".old"));
    assert!(has_old, "Plano deve incluir backup .old");
}

#[test]
fn test_grub_plan_rejects_host_root() {
    let (_temp, _root, kernel_host_path) = grub_chroot("efi", "boot");
    let env =
        boot_env_grub_efi_separate(kernel_host_path.to_string_lossy().as_ref(), "/efi", "/boot");
    let candidate = candidate_btrfs("/dev/nvme0n1p2");

    let result = GrubRepair.build_repair_plan(&env, &candidate, &[], &Some(PathBuf::from("/")));
    assert!(result.is_err());
    let err = result.unwrap_err().to_string();
    assert!(err.contains("raiz do host") || err.contains("host root"));
}

#[test]
fn test_grub_plan_rejects_unknown_layout() {
    let (_temp, _root, kernel_host_path) = grub_chroot("efi", "boot");
    let mut env =
        boot_env_grub_efi_separate(kernel_host_path.to_string_lossy().as_ref(), "/efi", "/boot");
    env.boot_layout = BootLayout::Unknown;
    let candidate = candidate_btrfs("/dev/nvme0n1p2");

    let result = GrubRepair.build_repair_plan(&env, &candidate, &[], &Some(_root.to_path_buf()));
    assert!(result.is_err());
}

#[test]
fn test_grub_plan_rejects_ambiguous_boot_dirs() {
    let (_temp, root, kernel_host_path) = grub_chroot("efi", "boot");
    let other_kernel = root.join("boot/other/vmlinuz");
    fs::create_dir_all(root.join("boot/other")).unwrap();
    fs::write(&other_kernel, b"kernel2").unwrap();

    let mut env =
        boot_env_grub_efi_separate(kernel_host_path.to_string_lossy().as_ref(), "/efi", "/boot");
    env.kernels.push(KernelInfo {
        path: other_kernel,
        version: "6.12.1-arch1-1-other".into(),
        is_default: false,
        size: 1024,
    });
    let candidate = candidate_btrfs("/dev/nvme0n1p2");

    let result = GrubRepair.build_repair_plan(&env, &candidate, &[], &Some(root.to_path_buf()));
    assert!(result.is_err());
    let err = result.unwrap_err().to_string();
    assert!(
        err.contains("ambíguo") || err.contains("ambiguous"),
        "erro inesperado: {err}"
    );
}

#[test]
fn test_limine_plan_rejects_shared_fallback() {
    let (_temp, root, kernel_host_path) = limine_chroot("efi");
    let mut env = boot_env_limine_efi(kernel_host_path.to_string_lossy().as_ref(), "/efi");
    env.efi_boot_entries[0].loader_path = r"\EFI\BOOT\BOOTX64.EFI".into();
    let candidate = candidate_btrfs("/dev/nvme0n1p2");

    let result = LimineRepair.build_repair_plan(&env, &candidate, &[], &Some(root.to_path_buf()));
    assert!(result.is_err());
    let err = result.unwrap_err().to_string();
    assert!(!err.is_empty());
}

#[test]
fn test_limine_plan_rejects_invalid_config() {
    let (_temp, root, kernel_host_path) = limine_chroot("efi");
    fs::write(root.join("efi/limine.conf"), b"invalid line no colon").unwrap();
    let env = boot_env_limine_efi(kernel_host_path.to_string_lossy().as_ref(), "/efi");
    let candidate = candidate_btrfs("/dev/nvme0n1p2");

    let result = LimineRepair.build_repair_plan(&env, &candidate, &[], &Some(root.to_path_buf()));
    assert!(result.is_err());
    let err = result.unwrap_err().to_string();
    assert!(
        err.contains("sintaxe") || err.contains("inválida"),
        "erro inesperado: {err}"
    );
}

#[test]
fn test_initramfs_plan_rejects_signing_hooks() {
    let chroot = TestChroot::initramfs_minimal();
    chroot.add_file(Path::new("etc/mkinitcpio.conf"), b"HOOKS=(base sbctl)\n");
    let kernel_host_path = chroot
        .root
        .join("boot/vmlinuz-linux")
        .to_string_lossy()
        .to_string();
    let env = boot_env_initramfs(&kernel_host_path);
    let candidate = candidate_btrfs("/dev/nvme0n1p2");

    let result = InitramfsRepair.build_repair_plan(
        &env,
        &candidate,
        &[],
        &Some(chroot.root_path().to_path_buf()),
    );
    assert!(result.is_err());
    let err = result.unwrap_err().to_string();
    assert!(!err.is_empty());
}

#[test]
fn test_initramfs_plan_rejects_dynamic_preset() {
    let chroot = TestChroot::initramfs_minimal();
    chroot.add_file(
        Path::new("etc/mkinitcpio.d/linux.preset"),
        b"default_image=\"$HOME/output.img\"\n",
    );
    let kernel_host_path = chroot
        .root
        .join("boot/vmlinuz-linux")
        .to_string_lossy()
        .to_string();
    let env = boot_env_initramfs(&kernel_host_path);
    let candidate = candidate_btrfs("/dev/nvme0n1p2");

    let result = InitramfsRepair.build_repair_plan(
        &env,
        &candidate,
        &[],
        &Some(chroot.root_path().to_path_buf()),
    );
    assert!(result.is_err());
    let err = result.unwrap_err().to_string();
    assert!(!err.is_empty());
}

#[test]
fn test_initramfs_plan_rejects_uki() {
    let chroot = TestChroot::initramfs_minimal();
    chroot.add_file(
        Path::new("etc/mkinitcpio.d/linux.preset"),
        b"default_uki=\"/boot/efi/EFI/Linux/test.efi\"\n",
    );
    let kernel_host_path = chroot
        .root
        .join("boot/vmlinuz-linux")
        .to_string_lossy()
        .to_string();
    let env = boot_env_initramfs(&kernel_host_path);
    let candidate = candidate_btrfs("/dev/nvme0n1p2");

    let result = InitramfsRepair.build_repair_plan(
        &env,
        &candidate,
        &[],
        &Some(chroot.root_path().to_path_buf()),
    );
    assert!(result.is_err());
    let err = result.unwrap_err().to_string();
    assert!(!err.is_empty());
}

#[test]
fn test_transaction_requires_confirmation_and_backup() {
    // Usar plano simples sem overlapping paths para testar transação
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("root");
    fs::create_dir_all(&root).unwrap();
    let backup_root = temp.path().join("backup");

    let target = root.join("file.txt");
    fs::write(&target, "conteudo").unwrap();
    let step = test_step(
        "simple-step",
        vec![target.clone()],
        vec![vec!["/bin/true".to_string()]],
        Some(validation_exists(vec![target.clone()])),
    );
    let mut tx = authorized_transaction(&root, &backup_root, vec![step]);

    // Sem preflight -> create_backup falha
    assert!(tx.create_backup().is_err());
    assert_eq!(*tx.state(), TransactionState::Planned);

    tx.run_preflight().unwrap();
    // Sem backup -> confirmação falha
    assert!(tx.request_confirmation("test").is_err());

    tx.create_backup().unwrap();
    // Após create_backup, estado deve ser BackedUp
    assert_eq!(*tx.state(), TransactionState::BackedUp);

    let dialog = tx.request_confirmation("test").unwrap();
    tx.record_confirmation(dialog.fingerprint, true).unwrap();
    // Após confirmação, estado deve ser AwaitingConfirmation
    assert_eq!(*tx.state(), TransactionState::AwaitingConfirmation);

    let step_id = tx.repair_plan().steps[0].id.clone();
    let result = tx.apply_step(&step_id);
    assert!(
        result.is_ok(),
        "apply_step deve passar com arquivo válido: {:?}",
        result.err()
    );
    // O arquivo continua existindo (não modificado por /bin/true)
    assert!(target.exists());
}

#[test]
fn test_multiple_esps_not_auto_selected() {
    let (_temp, root, kernel_host_path) = grub_chroot("efi", "boot");
    let mut env =
        boot_env_grub_efi_separate(kernel_host_path.to_string_lossy().as_ref(), "/efi", "/boot");
    env.other_esps = vec![
        EspInfo {
            device_path: PathBuf::from("/dev/sdb1"),
            uuid: Some("esp2".into()),
            partuuid: None,
            label: Some("EFI2".into()),
            mountpoint: Some(PathBuf::from("/mnt/esp2")),
            size: 512 * 1024 * 1024,
            free_space: Some(256 * 1024 * 1024),
            confidence: 90,
        },
        EspInfo {
            device_path: PathBuf::from("/dev/sdc1"),
            uuid: Some("esp3-windows".into()),
            partuuid: None,
            label: Some("SYSTEM".into()),
            mountpoint: Some(PathBuf::from("/mnt/esp3")),
            size: 100 * 1024 * 1024,
            free_space: Some(50 * 1024 * 1024),
            confidence: 95,
        },
    ];
    let candidate = candidate_btrfs("/dev/nvme0n1p2");

    let plan = expect_grub_plan_ok(&env, &candidate, &root);

    // Plano usa primary_esp (/efi), não seleciona automaticamente outras
    let install_cmd = &plan.steps[0].commands[0];
    assert!(install_cmd.iter().any(|a| a == "--efi-directory"));
    assert!(install_cmd.iter().any(|a| a == "/efi"));
    assert!(
        !install_cmd
            .iter()
            .any(|a| a.contains("/mnt/esp2") || a.contains("/mnt/esp3"))
    );
}

#[test]
fn test_dual_boot_windows_preserved() {
    let (_temp, root, kernel_host_path) = grub_chroot("efi", "boot");
    // Adicionar estrutura Windows na ESP
    fs::create_dir_all(root.join("efi/EFI/Microsoft/Boot")).unwrap();
    fs::write(
        root.join("efi/EFI/Microsoft/Boot/bootmgfw.efi"),
        b"microsoft",
    )
    .unwrap();
    fs::create_dir_all(root.join("efi/EFI/BOOT")).unwrap();
    fs::write(root.join("efi/EFI/BOOT/BOOTX64.EFI"), b"fallback").unwrap();

    let mut env =
        boot_env_grub_efi_separate(kernel_host_path.to_string_lossy().as_ref(), "/efi", "/boot");
    env.primary_esp = Some(EspInfo {
        device_path: PathBuf::from("/dev/nvme0n1p1"),
        uuid: Some("esp-linux".into()),
        partuuid: None,
        label: Some("EFI".into()),
        mountpoint: Some(PathBuf::from("/efi")),
        size: 512 * 1024 * 1024,
        free_space: Some(256 * 1024 * 1024),
        confidence: 100,
    });
    env.other_esps = vec![EspInfo {
        device_path: PathBuf::from("/dev/nvme0n1p2"),
        uuid: Some("esp-windows".into()),
        partuuid: None,
        label: Some("SYSTEM".into()),
        mountpoint: Some(PathBuf::from("/mnt/esp-windows")),
        size: 100 * 1024 * 1024,
        free_space: Some(50 * 1024 * 1024),
        confidence: 95,
    }];
    let candidate = candidate_btrfs("/dev/nvme0n1p3");

    // Caso de sucesso obrigatório: plano dual boot criado com sucesso
    let plan = expect_grub_plan_ok(&env, &candidate, &root);

    // Verificar que affected_paths não inclui Microsoft nem fallback
    assert_preserves_microsoft_and_fallback(&plan);

    // Arquivos Windows físicos no chroot permanecem intocados (não modificados pelo plano)
    assert!(root.join("efi/EFI/Microsoft/Boot/bootmgfw.efi").exists());
    assert!(root.join("efi/EFI/BOOT/BOOTX64.EFI").exists());
}
