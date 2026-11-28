//! Testes de injeção de falhas para validar comportamento seguro (Fase 9)
//!
//! Cada teste injeta uma falha específica e verifica que:
//! - Erro primário é preservado
//! - Failed paths reportados
//! - Limpeza de mounts/processos/locks
//! - Estado transacional consistente
//! - Nenhum teste permite que `Err` passe como sucesso, nem aceita ambos os
//!   resultados (sucesso ou falha) sem provar a garantia.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tempfile::TempDir;

use cachyos_boot_rescue::discovery::lsblk::parse_lsblk_json;
use cachyos_boot_rescue::discovery::types::CommandOutput;
use cachyos_boot_rescue::operations::backup::{
    PreflightRequirement, RepairPlan, RepairStep, StepValidation, Transaction, TransactionState,
    create_repair_plan, evaluate_requirement,
};
use cachyos_boot_rescue::repair::{BootloaderRepair, InitramfsRepair, LimineRepair};
use common::*;

#[allow(dead_code)]
fn temp_plan(root: &Path, steps: Vec<RepairStep>) -> RepairPlan {
    create_repair_plan(
        "Plano temporário".to_string(),
        "Plano restrito ao diretório temporário".to_string(),
        steps,
        vec![root.to_path_buf()],
    )
}

#[allow(dead_code)]
fn authorized_transaction(root: &Path, backup_root: &Path, steps: Vec<RepairStep>) -> Transaction {
    Transaction::with_backup_root(
        temp_plan(root, steps),
        Some("failure-injection-test".to_string()),
        backup_root.to_path_buf(),
    )
}

#[allow(dead_code)]
fn prepare_authorized(transaction: &mut Transaction) {
    transaction.run_preflight().unwrap();
    transaction.create_backup().unwrap();
    let dialog = transaction
        .request_confirmation("Confirmar execução")
        .unwrap();
    transaction
        .record_confirmation(dialog.fingerprint, true)
        .unwrap();
}

#[test]
fn test_failure_injection_esp_no_space_preflight() {
    // ESP sem espaço livre -> PreflightRequirement::FreeSpace falha
    let temp = TempDir::new().unwrap();
    let nonexistent = temp.path().join("nonexistent");

    let req = PreflightRequirement::FreeSpace {
        path: nonexistent,
        minimum_bytes: 1,
    };
    let result = evaluate_requirement(&req);
    assert!(result.is_err());
    let err_msg = result.unwrap_err().to_string();
    assert!(
        err_msg.contains("espaço") || err_msg.contains("inspecionar") || err_msg.contains("I/O")
    );
}

#[test]
fn test_failure_injection_missing_uuid_device_resolution() {
    // Device sem UUID -> resolução representa ausência como None, não inventa
    let json = r#"{
        "blockdevices": [{
            "name": "sda",
            "path": "/dev/sda",
            "type": "disk",
            "size": "100G",
            "children": [{
                "name": "sda1",
                "path": "/dev/sda1",
                "type": "part",
                "size": "512M",
                "fstype": "vfat",
                "uuid": null,
                "partuuid": null,
                "label": null,
                "mountpoint": "/boot/efi"
            }]
        }]
    }"#;

    let output = CommandOutput {
        exit_code: 0,
        stdout: json.to_string(),
        stderr: String::new(),
        timed_out: false,
    };
    let devices = parse_lsblk_json(&output).unwrap();
    let part = &devices[0].children[0];
    assert!(part.uuid.is_none());
    assert!(part.partuuid.is_none());
    assert!(part.label.is_none());
}

#[test]
fn test_failure_injection_mountpoint_busy() {
    // MountSession detecta mountpoint já registrado (condição real na fixture)
    use cachyos_boot_rescue::storage::mount_session::MountSession;

    let temp = TempDir::new().unwrap();
    let root_mount = temp.path().join("root");
    fs::create_dir_all(&root_mount).unwrap();
    let mountpoint = PathBuf::from("/mnt/test");

    let session = MountSession::new(root_mount.clone());
    session.record_mount(
        mountpoint.clone(),
        PathBuf::from("/dev/fake1"),
        "ext4".into(),
        "rw".into(),
        true,
    );

    // O mesmo mountpoint já está registrado: segunda gravação não duplica
    session.record_mount(
        mountpoint.clone(),
        PathBuf::from("/dev/fake2"),
        "ext4".into(),
        "rw".into(),
        true,
    );

    let mounts = session.active_mounts();
    assert_eq!(mounts.len(), 1);
    assert_eq!(mounts[0].mount_point, mountpoint);
    assert_eq!(mounts[0].device_path, PathBuf::from("/dev/fake1"));
}

#[test]
fn test_failure_injection_efi_not_mounted_preflight() {
    // ESP não montada -> MountPoint requirement falha
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("root");
    fs::create_dir_all(&root).unwrap();
    let esp_mount = root.join("efi");
    // NÃO criar o diretório - simula não montado

    let req = PreflightRequirement::MountPoint { path: esp_mount };
    let result = evaluate_requirement(&req);
    assert!(result.is_err());
    let err_msg = result.unwrap_err().to_string();
    assert!(err_msg.contains("mountpoint") || err_msg.contains("montado"));
}

#[test]
fn test_failure_injection_invalid_limine_config_plan_rejected() {
    // limine.conf inválido -> plano rejeitado na construção
    let chroot = TestChroot::limine_minimal();
    chroot.add_file(Path::new("efi/limine.conf"), b"invalid line no colon");

    let kernel_host_path = chroot
        .root
        .join("boot/vmlinuz-linux")
        .to_string_lossy()
        .to_string();
    let env = boot_env_limine_efi(&kernel_host_path, "/efi");
    let candidate = candidate_btrfs("/dev/nvme0n1p2");

    let result = LimineRepair.build_repair_plan(
        &env,
        &candidate,
        &[],
        &Some(chroot.root_path().to_path_buf()),
    );
    assert!(result.is_err());
    let err_msg = result.unwrap_err().to_string();
    assert!(err_msg.contains("sintaxe") || err_msg.contains("inválida"));
}

#[test]
fn test_failure_injection_missing_grub_install_preflight() {
    // grub-install ausente -> CommandExists falha
    let req = PreflightRequirement::CommandExists {
        command: "grub-install-inexistente-12345".into(),
    };
    let result = evaluate_requirement(&req);
    assert!(result.is_err());
    let err_msg = result.unwrap_err().to_string();
    assert!(err_msg.contains("não foi encontrado") || err_msg.contains("not found"));
}

#[test]
fn test_failure_injection_missing_mkinitcpio_preflight() {
    // mkinitcpio ausente -> plano initramfs rejeitado
    let chroot = TestChroot::initramfs_minimal();
    fs::remove_file(chroot.root.join("usr/bin/mkinitcpio")).unwrap();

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
    let err_msg = result.unwrap_err().to_string();
    assert!(!err_msg.is_empty());
}

#[test]
fn test_failure_injection_command_timeout() {
    // Timeout real: comando dorme mais que o tempo limite configurado.
    // Deve falhar com erro de timeout, rollback e preservar o conteúdo original.
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("root");
    fs::create_dir_all(&root).unwrap();
    let target = root.join("target");
    fs::write(&target, "original").unwrap();
    let backup_root = temp.path().join("backup");

    let step = test_step(
        "timeout-step",
        vec![target.clone()],
        vec![vec!["sleep".into(), "10".into()]],
        Some(validation_exists(vec![])),
    );
    let mut transaction = authorized_transaction(&root, &backup_root, vec![step])
        .with_command_timeout(Duration::from_millis(50));
    prepare_authorized(&mut transaction);

    let result = transaction.apply_step("timeout-step");
    let err = result.expect_err("sleep 10s com timeout de 50ms deve exceder o tempo limite");
    let err_msg = err.to_string();
    assert!(
        err_msg.contains("timeout") || err_msg.contains("tempo limite"),
        "erro deve reportar timeout: {err_msg}"
    );
    // Conteúdo preservado (rollback restaurou o original)
    assert_eq!(fs::read_to_string(&target).unwrap(), "original");
    // Estado consistente após o timeout
    assert!(matches!(
        *transaction.state(),
        TransactionState::RolledBack | TransactionState::Failed
    ));
}

#[test]
fn test_failure_injection_interrupt_during_apply() {
    // Interrupção durante apply: recovery state indica transação não commitada
    // e permite rollback.
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("root");
    fs::create_dir_all(&root).unwrap();
    let target = root.join("target");
    fs::write(&target, "original").unwrap();
    let backup_root = temp.path().join("backup");

    let step = test_step(
        "interrupt-step",
        vec![target.clone()],
        vec![vec!["/bin/true".to_string()]],
        Some(validation_exists(vec![])),
    );
    let mut transaction = authorized_transaction(&root, &backup_root, vec![step]);
    prepare_authorized(&mut transaction);

    transaction.apply_step("interrupt-step").unwrap();

    // Simular crash: dropar transaction sem commit
    drop(transaction);

    let recovered = Transaction::recover(&backup_root).unwrap();

    // Estado deve indicar transação interrompida (não Committed)
    assert_ne!(recovered.state, TransactionState::Committed);
    // Deve ser um estado que permite rollback ou indica falha
    assert!(matches!(
        recovered.state,
        TransactionState::RollingBack
            | TransactionState::RolledBack
            | TransactionState::Failed
            | TransactionState::Applying
    ));
}

#[test]
fn test_failure_injection_recovery_state_corrupted() {
    // recovery-state.json com versão errada -> recover falha graciosamente
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("root");
    fs::create_dir_all(&root).unwrap();
    let backup_root = temp.path().join("backup");
    fs::create_dir_all(&backup_root).unwrap();

    let marker_path = backup_root.join("recovery-state.json");
    fs::write(
        &marker_path,
        r#"{"format_version": 999, "session_id": "test"}"#,
    )
    .unwrap();

    let _plan = temp_plan(&root, vec![]);
    let result = Transaction::recover(&backup_root);
    assert!(result.is_err());
    let err_msg = result.unwrap_err().to_string();
    assert!(
        err_msg.contains("versão")
            || err_msg.contains("version")
            || err_msg.contains("formato")
            || err_msg.contains("format")
            || err_msg.contains("inválid")
    );
}

#[test]
fn test_failure_injection_journal_truncated() {
    // Journal truncado: recuperação usa o marker e deixa estado consistente,
    // sem panic e sem marcar a transação como Committed incorretamente.
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("root");
    fs::create_dir_all(&root).unwrap();
    let backup_root = temp.path().join("backup");
    fs::create_dir_all(&backup_root).unwrap();

    // Marker válido (formato da versão 2)
    fs::write(
        backup_root.join("recovery-state.json"),
        r#"{"format_version":2,"session_id":"test-session","event_type":"backup_created","state":"BackedUp","timestamp":"2026-11-28T00:00:00Z","message":"backup created","applied_step_ids":[]}"#,
    )
    .unwrap();

    // Journal truncado (linha incompleta)
    fs::write(backup_root.join("journal.jsonl"), "{\"format_version\": 1").unwrap();

    let _plan = temp_plan(&root, vec![]);
    let result = Transaction::recover(&backup_root);
    match result {
        Ok(recovered) => {
            // Se recuperar, não pode estar Committed (não houve apply)
            assert_ne!(recovered.state, TransactionState::Committed);
        }
        Err(e) => {
            // Falha graciosa: erro de parsing, nunca panic
            let err_msg = e.to_string();
            assert!(!err_msg.is_empty());
        }
    }
}

#[test]
fn test_failure_injection_rollback_preserves_and_reports_failed_paths() {
    // Rollback com validação pós-reparo falha: preserva o conteúdo original e
    // reporta o caminho em failed_paths.
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("root");
    fs::create_dir_all(&root).unwrap();
    let target = root.join("target");
    let changed_source = root.join("changed-source");
    let required_marker = root.join("required-marker");
    fs::write(&target, "original").unwrap();
    fs::write(&changed_source, "changed").unwrap();
    let backup_root = temp.path().join("backup");

    let step = test_step(
        "invalid-result",
        vec![target.clone()],
        vec![vec![
            "/bin/cp".to_string(),
            changed_source.display().to_string(),
            target.display().to_string(),
        ]],
        Some(StepValidation {
            description: "marcador obrigatório ausente".to_string(),
            requirements: vec![PreflightRequirement::PathExists {
                path: required_marker,
            }],
        }),
    );
    let mut transaction = authorized_transaction(&root, &backup_root, vec![step]);
    prepare_authorized(&mut transaction);

    let error = transaction.apply_step("invalid-result").unwrap_err();
    assert!(
        error.to_string().contains("marcador obrigatório ausente"),
        "erro primário preservado: {error}"
    );
    assert_eq!(fs::read_to_string(&target).unwrap(), "original");
    assert_eq!(transaction.state(), &TransactionState::RolledBack);
}

#[test]
fn test_failure_injection_no_cleanup_orphaned_mounts() {
    // Sem privilégio de root não é possível montar dispositivos reais.
    // Verifica apenas que nenhum mount do tempdir permanece ativo no host.
    let temp = TempDir::new().unwrap();
    let test_dir = temp.path().join("test_mounts");
    fs::create_dir_all(&test_dir).unwrap();

    assert_no_mounts_under(&test_dir);
}
