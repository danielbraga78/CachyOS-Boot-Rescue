use cachyos_boot_rescue::app::{AppCommand, AppEvent};
use cachyos_boot_rescue::operations::run_chroot_task;
use cachyos_boot_rescue::runtime::{command_channel, event_channel};
use tempfile::tempdir;

#[tokio::test]
async fn test_chroot_task_structure() {
    // Test that the task can be created and handles commands without actual chroot
    // This test verifies the task structure works, not the actual chroot functionality
    let (evt_tx, mut evt_rx) = event_channel(cachyos_boot_rescue::runtime::EVENT_CHANNEL_BUFFER);
    let (cmd_tx, cmd_rx) = command_channel(cachyos_boot_rescue::runtime::COMMAND_CHANNEL_BUFFER);
    let temp_dir = tempdir().unwrap();
    let root = temp_dir.path().to_path_buf();

    // Note: Actual chroot preparation requires root privileges and will fail in tests
    // This test verifies the task can be spawned and the command channel works
    // The actual chroot functionality is tested in integration tests with proper privileges
    let handle = tokio::spawn(run_chroot_task(evt_tx, cmd_rx, root));

    // Send quit immediately to test task cleanup
    cmd_tx.send(AppCommand::Quit).await.unwrap();

    // Wait for cleanup event (or channel close)
    let evt = tokio::time::timeout(std::time::Duration::from_secs(5), evt_rx.recv()).await;
    // Task may fail to prepare (no root), but should handle quit gracefully
    match evt {
        Ok(Some(AppEvent::ChrootPrepared { result: Err(_), .. })) => {
            // Expected - prepare fails without root
        }
        Ok(Some(AppEvent::ChrootCleanedUp { .. })) => {
            // Also acceptable
        }
        Ok(Some(other)) => {
            panic!("Unexpected event: {:?}", other);
        }
        Ok(None) => {
            // Channel closed
        }
        Err(_) => {
            panic!("Timeout waiting for task response");
        }
    }

    handle.await.unwrap();
}

#[tokio::test]
async fn standalone_chroot_task_uses_sentinel_generation() {
    // Tasks avulsas (fora do TaskManager, uso em testes) usam a geração
    // sentinela u64::MAX: ciclos reais anunciados à UI começam em 1, de modo
    // que eventos de uma task avulsa nunca são adotados como ciclo atual.
    let (evt_tx, mut evt_rx) = event_channel(cachyos_boot_rescue::runtime::EVENT_CHANNEL_BUFFER);
    let (cmd_tx, cmd_rx) = command_channel(cachyos_boot_rescue::runtime::COMMAND_CHANNEL_BUFFER);
    drop(cmd_tx); // ninguém enviará comandos a esta task

    let handle = tokio::spawn(run_chroot_task(
        evt_tx,
        cmd_rx,
        std::path::PathBuf::from("/caminho/inexistente-para-teste"),
    ));

    let evt = tokio::time::timeout(std::time::Duration::from_secs(5), evt_rx.recv()).await;
    match evt {
        Ok(Some(AppEvent::ChrootPrepared {
            generation,
            result: Err(_),
        })) => {
            assert_eq!(
                generation,
                u64::MAX,
                "task avulsa deve carregar a geração sentinela, não uma geração real"
            );
        }
        other => panic!("esperava ChrootPrepared(Err) de task avulsa, obtido: {other:?}"),
    }

    handle.await.unwrap();
}
