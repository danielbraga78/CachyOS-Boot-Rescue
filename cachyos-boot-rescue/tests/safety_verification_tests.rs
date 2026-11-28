//! Testes de verificação de garantias de segurança (Fase 9)
//!
//! Valida que:
//! 1. Diagnóstico nunca altera o sistema
//! 2. Reparo nunca inicia sem confirmação + backup
//! 3. Sanitização de relatórios remove segredos
//! 4. Limpeza de mounts, processos, terminal após falha

mod common;

use std::fs;
use std::path::PathBuf;
use tempfile::TempDir;

use cachyos_boot_rescue::config::LogLevel;
use cachyos_boot_rescue::logging::{LogEvent, SessionId, sanitize_output};
use cachyos_boot_rescue::operations::backup::{
    Transaction, TransactionState, create_repair_plan, validate_repair_plan,
};
use chrono::Utc;
use common::*;
use uuid::Uuid;

#[test]
fn test_safety_sanitizer_removes_passwords() {
    let msg = "password=secret123 user=admin passwd=hunter2";
    let sanitized = sanitize_output(msg);
    assert!(!sanitized.contains("secret123"));
    assert!(!sanitized.contains("hunter2"));
    assert!(sanitized.contains("***"));
}

#[test]
fn test_safety_sanitizer_removes_tokens() {
    let msg = "token=ghp_abcdef1234567890 api_key=sk-1234567890abcdef";
    let sanitized = sanitize_output(msg);
    assert!(!sanitized.contains("ghp_abcdef1234567890"));
    assert!(!sanitized.contains("sk-1234567890abcdef"));
    assert!(sanitized.contains("***"));
}

#[test]
fn test_safety_sanitizer_removes_ssh_keys() {
    let msg = "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQC12345 user@host";
    let sanitized = sanitize_output(msg);
    assert!(!sanitized.contains("AAAAB3NzaC1yc2EAAAADAQABAAABAQC12345"));
    assert!(sanitized.contains("***"));
}

#[test]
fn test_safety_sanitizer_removes_luks_keys() {
    let msg = "cryptsetup luksOpen /dev/sda1 cryptroot --key-file /root/keyfile";
    let sanitized = sanitize_output(msg);
    assert!(!sanitized.contains("/root/keyfile"));
    assert!(sanitized.contains("--key-file"));
    assert!(sanitized.contains("***"));
}

#[test]
fn test_safety_sanitizer_removes_mac_addresses() {
    let msg = "eth0: 00:1a:2b:3c:4d:5e";
    let sanitized = sanitize_output(msg);
    assert!(!sanitized.contains("00:1a:2b:3c:4d:5e"));
    assert!(sanitized.contains("XX:XX:XX:XX:XX:XX"));
}

#[test]
fn test_safety_sanitizer_removes_uuids() {
    let msg = "UUID=123e4567-e89b-12d3-a456-426614174000";
    let sanitized = sanitize_output(msg);
    assert!(!sanitized.contains("123e4567-e89b-12d3-a456-426614174000"));
    assert!(sanitized.contains("xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx"));
}

#[test]
fn test_safety_sanitizer_removes_url_credentials() {
    let msg = "https://user:pass@github.com/repo.git";
    let sanitized = sanitize_output(msg);
    assert!(!sanitized.contains("user:pass"));
    assert!(sanitized.contains("***"));
}

#[test]
fn test_safety_sanitizer_preserves_structure() {
    let msg = "Error: password=secret at line 42";
    let sanitized = sanitize_output(msg);
    assert!(sanitized.contains("Error:"));
    assert!(sanitized.contains("line 42"));
    assert!(sanitized.contains("***"));
}

#[test]
fn test_safety_log_event_sanitization() {
    let event = LogEvent {
        timestamp: Utc::now(),
        local_timestamp: None,
        session_id: SessionId(Uuid::new_v4()),
        component: "repair".into(),
        operation: "grub-install".into(),
        level: LogLevel::Info,
        message: "Executing: grub-install --efi-directory=/efi password=secret".into(),
        fields: std::collections::HashMap::new(),
        parent_span_id: None,
        span_id: None,
    };

    let sanitized_msg = sanitize_output(&event.message);
    assert!(!sanitized_msg.contains("secret"));
    assert!(sanitized_msg.contains("grub-install"));
    assert!(sanitized_msg.contains("/efi"));
}

#[test]
fn test_safety_transaction_cleanup_on_failure() {
    // Usar plano simples sem overlapping paths
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("root");
    fs::create_dir_all(&root).unwrap();
    let backup_root = temp.path().join("backup");

    let step = test_step(
        "simple-step",
        vec![root.join("file.txt")],
        vec![vec!["/bin/true".to_string()]],
        Some(validation_exists(vec![root.join("file.txt")])),
    );
    let plan = temp_plan(&root, vec![step]);

    let mut tx = Transaction::with_backup_root(plan, Some("test".into()), backup_root.clone());
    tx.run_preflight().unwrap();
    tx.create_backup().unwrap();
    let dialog = tx.request_confirmation("test").unwrap();
    tx.record_confirmation(dialog.fingerprint, true).unwrap();

    // Verificar que lock file existe
    let lock_file = backup_root.join(".lock");
    assert!(
        lock_file.exists(),
        "Lock file deve existir durante transação"
    );

    // Dropar transação (simula crash)
    drop(tx);

    // Lock deve ser detectável como stale na recuperação
    let recovered = Transaction::recover(&backup_root).unwrap();
    // Deve detectar transação interrompida (não Committed)
    assert_ne!(recovered.state, TransactionState::Committed);
}

#[test]
fn test_safety_no_secrets_in_journal() {
    // Usar plano simples sem overlapping paths
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("root");
    fs::create_dir_all(&root).unwrap();
    let backup_root = temp.path().join("backup");

    let step = test_step(
        "simple-step",
        vec![root.join("file.txt")],
        vec![vec!["/bin/true".to_string()]],
        Some(validation_exists(vec![root.join("file.txt")])),
    );
    let plan = temp_plan(&root, vec![step]);

    let mut tx = Transaction::with_backup_root(plan, Some("test".into()), backup_root.clone());
    tx.run_preflight().unwrap();
    tx.create_backup().unwrap();

    // Ler journal
    let journal_path = backup_root.join("journal.jsonl");
    let content = fs::read_to_string(&journal_path).unwrap();

    // Verificar que não há segredos no journal
    assert!(!content.contains("password"));
    assert!(!content.contains("secret"));
    assert!(!content.contains("token"));
    assert!(!content.contains("ssh-rsa"));
}

#[test]
fn test_safety_backup_manifest_no_secrets() {
    // Usar plano simples sem overlapping paths
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("root");
    fs::create_dir_all(&root).unwrap();
    let backup_root = temp.path().join("backup");

    let step = test_step(
        "simple-step",
        vec![root.join("file.txt")],
        vec![vec!["/bin/true".to_string()]],
        Some(validation_exists(vec![root.join("file.txt")])),
    );
    let plan = temp_plan(&root, vec![step]);

    let mut tx = Transaction::with_backup_root(plan, Some("test".into()), backup_root.clone());
    tx.run_preflight().unwrap();
    tx.create_backup().unwrap();

    let manifest_path = backup_root.join("manifest.json");
    let content = fs::read_to_string(&manifest_path).unwrap();

    assert!(!content.contains("password"));
    assert!(!content.contains("secret"));
    assert!(!content.contains("token"));
}

#[test]
fn test_safety_no_secret_leakage_in_journal_and_manifest() {
    // Injetar segredos no comando de uma etapa e garantir que não vazam para
    // o journal nem para o manifest da transação.
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("root");
    fs::create_dir_all(&root).unwrap();
    let backup_root = temp.path().join("backup");

    let out = root.join("out.txt");
    let step = test_step(
        "secret-step",
        vec![out.clone()],
        vec![vec![
            "/bin/echo".into(),
            "password=secret123".into(),
            "--key-file".into(),
            "/root/keyfile".into(),
        ]],
        Some(validation_exists(vec![])),
    );
    let mut tx = authorized_transaction(&root, &backup_root, vec![step]);
    prepare_transaction(&mut tx);
    tx.apply_step("secret-step").unwrap();

    let journal = fs::read_to_string(backup_root.join("journal.jsonl")).unwrap();
    let manifest = fs::read_to_string(backup_root.join("manifest.json")).unwrap();

    for content in [&journal, &manifest] {
        assert!(!content.contains("secret123"), "senha vazou: {content}");
        assert!(
            !content.contains("password=secret123"),
            "credencial vazou: {content}"
        );
        assert!(
            !content.contains("/root/keyfile"),
            "caminho de chave vazou: {content}"
        );
    }
}

#[test]
fn test_safety_grub_plan_never_includes_nvram_by_default() {
    let chroot = TestChroot::grub_minimal();
    let kernel_host_path = chroot
        .root
        .join("boot/vmlinuz-linux")
        .to_string_lossy()
        .to_string();
    let env = boot_env_grub_efi_separate(&kernel_host_path, "/efi", "/boot");
    let candidate = candidate_btrfs("/dev/nvme0n1p2");
    let plan = build_grub_plan(&env, &candidate, chroot.root_path())
        .expect("O plano GRUB deve ser construído com sucesso; falha ao construir plano invalida o teste de segurança");

    // Verificar que comando grub-install tem --no-nvram
    let install_cmd = &plan.steps[0].commands[0];
    assert!(
        install_cmd.iter().any(|a| a == "--no-nvram"),
        "GRUB deve usar --no-nvram por padrão"
    );

    // Verificar que não há comando efibootmgr
    for step in &plan.steps {
        for cmd in &step.commands {
            assert!(
                !cmd.iter().any(|a| a.contains("efibootmgr")),
                "Plano não deve incluir efibootmgr"
            );
        }
    }

    // Dual boot: affected_paths, validações e comandos não devem conter
    // EFI/Microsoft nem EFI/BOOT/BOOTX64.EFI.
    for step in &plan.steps {
        for path in &step.affected_paths {
            let path_str = path.to_string_lossy();
            assert!(
                !path_str.contains("EFI/Microsoft"),
                "GRUB affected_paths não deve conter EFI/Microsoft: {path_str}"
            );
            assert!(
                !path_str.ends_with("EFI/BOOT/BOOTX64.EFI"),
                "GRUB affected_paths não deve conter EFI/BOOT/BOOTX64.EFI: {path_str}"
            );
        }
        if let Some(validation) = &step.validation {
            for req in &validation.requirements {
                if let cachyos_boot_rescue::operations::backup::PreflightRequirement::PathExists { path }
                | cachyos_boot_rescue::operations::backup::PreflightRequirement::PathAbsent { path }
                | cachyos_boot_rescue::operations::backup::PreflightRequirement::MountPoint { path }
                | cachyos_boot_rescue::operations::backup::PreflightRequirement::WritablePath { path }
                | cachyos_boot_rescue::operations::backup::PreflightRequirement::FreeSpace { path, .. } = req
                {
                    let path_str = path.to_string_lossy();
                    assert!(
                        !path_str.contains("EFI/Microsoft"),
                        "GRUB validation não deve conter EFI/Microsoft: {path_str}"
                    );
                    assert!(
                        !path_str.ends_with("EFI/BOOT/BOOTX64.EFI"),
                        "GRUB validation não deve conter EFI/BOOT/BOOTX64.EFI: {path_str}"
                    );
                }
            }
        }
        for cmd in &step.commands {
            for arg in cmd {
                assert!(
                    !arg.contains("EFI/Microsoft"),
                    "GRUB command não deve conter EFI/Microsoft: {arg}"
                );
                assert!(
                    !arg.ends_with("EFI/BOOT/BOOTX64.EFI"),
                    "GRUB command não deve conter EFI/BOOT/BOOTX64.EFI: {arg}"
                );
            }
        }
    }
}

#[test]
fn test_safety_limine_plan_never_modifies_shared_fallback() {
    let chroot = TestChroot::limine_minimal();
    let kernel_host_path = chroot
        .root
        .join("boot/vmlinuz-linux")
        .to_string_lossy()
        .to_string();
    let env = boot_env_limine_efi(&kernel_host_path, "/efi");
    let candidate = candidate_btrfs("/dev/nvme0n1p2");
    let plan = build_limine_plan(&env, &candidate, chroot.root_path())
        .expect("O plano Limine deve ser construído com sucesso; falha ao construir plano invalida o teste de segurança");

    // Verificar que affected_paths não inclui fallback
    for step in &plan.steps {
        for path in &step.affected_paths {
            assert!(!path.to_string_lossy().contains("EFI/BOOT/BOOTX64.EFI"));
        }
    }

    // Verificar que comando não é limine-install (usa install)
    let cmd = &plan.steps[0].commands[0];
    assert!(cmd.iter().any(|a| a == "/usr/bin/install"));
    assert!(!cmd.iter().any(|a| a == "limine-install"));
}

#[test]
fn test_safety_initramfs_plan_only_mkinitcpio_no_dracut() {
    let chroot = TestChroot::initramfs_minimal();
    let kernel_host_path = chroot
        .root
        .join("boot/vmlinuz-linux")
        .to_string_lossy()
        .to_string();
    let env = boot_env_initramfs(&kernel_host_path);
    let candidate = candidate_btrfs("/dev/nvme0n1p2");
    let plan = build_initramfs_plan(&env, &candidate, chroot.root_path())
        .expect("O plano initramfs deve ser construído com sucesso; falha ao construir plano invalida o teste de segurança");

    let cmd = &plan.steps[0].commands[0];
    assert_eq!(cmd[2], "/usr/bin/mkinitcpio");
    assert_eq!(cmd[3], "-P");

    // Verificar que não há referência a dracut
    for step in &plan.steps {
        for c in &step.commands {
            for arg in c {
                assert!(!arg.contains("dracut"));
            }
        }
    }
}

#[test]
fn test_safety_plan_scope_validation_rejects_outside_paths() {
    let chroot = TestChroot::grub_minimal();
    let kernel_host_path = chroot
        .root
        .join("boot/vmlinuz-linux")
        .to_string_lossy()
        .to_string();
    let env = boot_env_grub_efi_separate(&kernel_host_path, "/efi", "/boot");
    let candidate = candidate_btrfs("/dev/nvme0n1p2");
    let mut plan = build_grub_plan(&env, &candidate, chroot.root_path()).expect(
        "O plano GRUB deve ser construído com sucesso; falha ao construir invalida o teste",
    );

    // Tentar adicionar path fora da raiz autorizada
    plan.steps[0]
        .affected_paths
        .push(PathBuf::from("/etc/passwd"));

    // A validação de escopo deve rejeitar explicitamente o plano
    let result = validate_repair_plan(&plan);
    assert!(
        result.is_err(),
        "Plano com path fora da raiz autorizada deve ser rejeitado: {:?}",
        result.err()
    );
    let err = result.unwrap_err().to_string();
    assert!(
        err.contains("fora das raízes")
            || err.contains("fora da raiz")
            || err.contains("authorized root"),
        "erro deveria mencionar escopo fora da raiz: {err}"
    );
}

#[test]
fn test_safety_plan_rejects_symlink_traversal() {
    let chroot = TestChroot::grub_minimal();
    let root = chroot.root_path();

    // Cria um diretório symlink dentro da raiz apontando para fora dela.
    // Um caminho afetado que atravesse este symlink deve ser rejeitado
    // pelo O_NOFOLLOW em DirectoryHandle::open_child_dir.
    let link_dir = root.join("link_dir");
    std::os::unix::fs::symlink("/etc", &link_dir).unwrap();

    let traversal_path = link_dir.join("passwd");

    let step = test_step("symlink-step", vec![traversal_path.clone()], vec![], None);
    let plan = create_repair_plan(
        "Symlink traversal test".into(),
        "Symlink de diretório para fora da raiz deve ser rejeitado".into(),
        vec![step],
        vec![root.to_path_buf()],
    );

    let mut tx =
        Transaction::with_backup_root(plan, Some("symlink-traversal".into()), root.join("backup"));
    // run_preflight deve rejeitar o caminho que atravessa um symlink para fora da raiz
    let err = tx.run_preflight().unwrap_err();
    assert!(
        err.to_string().contains("fora das raízes") || err.to_string().contains("symlink"),
        "Preflight deve rejeitar symlink de traversal: {err}"
    );
}
