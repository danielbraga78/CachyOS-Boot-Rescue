use crate::app::events::{AppError, ChrootCommandOutcome};
use crate::app::{AppCommand, AppEvent};
use crate::chroot::{ChrootCommandConfig, ChrootManager};
use crate::error::Error;
use crate::runtime::{CommandReceiver, EventSender};
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tracing::{error, info};

pub async fn run_chroot_task(event_tx: EventSender, cmd_rx: CommandReceiver, root_mount: PathBuf) {
    run_chroot_task_with_readiness(event_tx, cmd_rx, root_mount, None).await;
}

pub async fn run_chroot_task_with_readiness(
    event_tx: EventSender,
    cmd_rx: CommandReceiver,
    root_mount: PathBuf,
    readiness: Option<Arc<AtomicBool>>,
) {
    run_chroot_task_with_state(event_tx, cmd_rx, root_mount, readiness, None).await;
}

pub async fn run_chroot_task_with_state(
    event_tx: EventSender,
    mut cmd_rx: CommandReceiver,
    root_mount: PathBuf,
    readiness: Option<Arc<AtomicBool>>,
    command_busy: Option<Arc<AtomicBool>>,
) {
    info!("run_chroot_task started with root_mount: {:?}", root_mount);
    let mut manager = ChrootManager::new(root_mount);

    match manager.prepare() {
        Ok(_) => {
            if let Some(readiness) = &readiness {
                readiness.store(true, Ordering::Release);
            }
            info!("Chroot prepared successfully");
            if let Err(e) = event_tx.send(AppEvent::ChrootPrepared(Ok(()))).await {
                error!("Failed to send ChrootPrepared: {:?}", e);
                if let Some(readiness) = &readiness {
                    readiness.store(false, Ordering::Release);
                }
                return;
            }
        }
        Err(e) => {
            if let Some(readiness) = &readiness {
                readiness.store(false, Ordering::Release);
            }
            info!("Chroot prepare failed: {:?}", e);
            let _ = event_tx
                .send(AppEvent::ChrootPrepared(Err(Error::internal(
                    e.to_string(),
                ))))
                .await;
            return;
        }
    }

    info!("Entering command loop");
    while let Some(cmd) = cmd_rx.recv().await {
        info!("Received command: {:?}", cmd);
        match cmd {
            AppCommand::ExecuteChrootCommand { command } => {
                if let Some(command_busy) = &command_busy {
                    command_busy.store(true, Ordering::Release);
                }
                let config = ChrootCommandConfig::default();
                let cmd_refs: Vec<&str> = command.iter().map(|s| s.as_str()).collect();
                let result = manager.execute(&cmd_refs, Some(config));
                if let Some(command_busy) = &command_busy {
                    command_busy.store(false, Ordering::Release);
                }
                let event = match result {
                    Ok(res) => AppEvent::ChrootCommandCompleted(Ok(ChrootCommandOutcome {
                        command: command.join(" "),
                        exit_code: res.exit_code,
                        stdout: res.stdout,
                        stderr: res.stderr,
                        timed_out: res.timed_out,
                        truncated: res.truncated,
                    })),
                    Err(e) => AppEvent::ChrootCommandCompleted(Err(AppError::from(e))),
                };
                if let Err(e) = event_tx.send(event).await {
                    error!("Failed to send ChrootCommandCompleted: {:?}", e);
                }
            }
            AppCommand::Quit => {
                info!("Received Quit command, breaking loop");
                break;
            }
            _ => {}
        }
    }

    info!("Cleaning up chroot");
    let cleanup_result = manager.cleanup();
    if let Some(readiness) = &readiness {
        readiness.store(false, Ordering::Release);
    }
    if let Some(command_busy) = &command_busy {
        command_busy.store(false, Ordering::Release);
    }
    if let Err(e) = event_tx
        .send(AppEvent::ChrootCleanedUp(
            cleanup_result.map_err(|e| Error::internal(e.to_string())),
        ))
        .await
    {
        error!("Failed to send ChrootCleanedUp: {:?}", e);
    }
}
