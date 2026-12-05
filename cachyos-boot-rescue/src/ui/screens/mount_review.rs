use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    prelude::StatefulWidget,
    style::{Color, Modifier, Style},
    widgets::{Block, Borders, Paragraph, Widget},
};

use crate::app::{AppCommand, AppModel};
use crate::storage::mount_plan::MountEntryStatus;
use crate::ui::list_view::{ListView, ListViewState};
use crate::ui::screens::Screen;

/// Mount review screen - shows the mount plan before execution.
///
/// A confirmação da montagem é feita por um overlay modal (veja
/// `app::ui_state::Overlay`) que bloqueia input da tela inferior até que o
/// usuário confirme ou cancele.
#[derive(Debug, Default)]
pub struct MountReviewScreen {
    list_state: ListViewState,
}

impl MountReviewScreen {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Screen for MountReviewScreen {
    fn render(&mut self, area: Rect, f: &mut Frame, app: &AppModel) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(3), Constraint::Min(10)])
            .split(area);

        // Title
        let title = Paragraph::new("Revisão do Plano de Montagem")
            .style(
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )
            .alignment(Alignment::Center)
            .block(Block::default().borders(Borders::ALL).title(" Revisão "));
        title.render(chunks[0], f.buffer_mut());

        // Build list items from mount plan
        let mut items = Vec::new();

        if let Some(plan) = &app.shared.mount_plan {
            // Existing mounts
            items.push("=== MONTAGENS EXISTENTES ===".to_string());
            if let Some(report) = &app.shared.discovery_report {
                for device in &report.devices {
                    if let Some(mountpoint) = &device.mountpoint {
                        items.push(format!(
                            "  {} -> {} ({:?})",
                            device.path.display(),
                            mountpoint.display(),
                            device.filesystem
                        ));
                    }
                }
            }
            items.push("".to_string());

            // Planned mounts
            items.push("=== MONTAGENS PLANEJADAS ===".to_string());
            for entry in &plan.entries {
                let status = match entry.status {
                    MountEntryStatus::Planned => "[PLANEJADO]",
                    MountEntryStatus::SkippedNoauto => "[IGNORADO: noauto]",
                    MountEntryStatus::SkippedNofailMissing => {
                        "[IGNORADO: nofail, dispositivo ausente]"
                    }
                    MountEntryStatus::SkippedAmbiguous => "[IGNORADO: dispositivo ambíguo]",
                    MountEntryStatus::AlreadyMounted => "[JÁ MONTADO]",
                    MountEntryStatus::Failed => "[FALHOU]",
                };

                let subvol = entry
                    .subvolume
                    .as_deref()
                    .map_or(String::new(), |s| format!(" subvol={}", s));
                let fs_type = format!("{:?}", entry.fs_type);

                items.push(format!(
                    "{} {} -> {} ({}){}",
                    status,
                    entry.device_path.display(),
                    entry.mount_point.display(),
                    fs_type,
                    subvol
                ));
            }

            // Warnings
            if !plan.warnings.is_empty() {
                items.push("".to_string());
                items.push("=== AVISOS ===".to_string());
                for warning in &plan.warnings {
                    items.push(format!("⚠ {}", warning));
                }
            }

            // Errors
            if !plan.errors.is_empty() {
                items.push("".to_string());
                items.push("=== ERROS (BLOQUEANTES) ===".to_string());
                for error in &plan.errors {
                    items.push(format!("✗ {}", error));
                }
            }

            // Divergência entre o plano exibido e o alvo efetivamente montado:
            // a reentrada no chroot fica indisponível até o novo plano ser
            // montado e revisado.
            if app
                .shared
                .executed_plan_fingerprint
                .is_some_and(|executed| plan.fingerprint() != executed)
            {
                items.push("".to_string());
                items.push(
                    "⚠ Este plano difere do alvo montado. Confirme a montagem (y) para \
                     atualizar o alvo antes de entrar no chroot."
                        .to_string(),
                );
            }
        }

        // Fase 4: reentrada em preparação — feedback visível enquanto o
        // runtime não confirmou o novo ciclo.
        if app.shared.chroot_reentry_pending {
            items.push("".to_string());
            items.push("Reentrando no chroot...".to_string());
        }

        // Fase 4: falhas de reentrada/limpeza são apresentadas onde o usuário
        // pode agir, não descartadas em silêncio.
        if let Some(error) = &app.shared.last_error {
            items.push("".to_string());
            items.push(format!("⚠ {}", error));
        }

        if items.is_empty() {
            items.push("Nenhum plano de montagem disponível".to_string());
        }

        self.list_state.items = items;

        let list_view = ListView::new().title("Plano de Montagem").borders(true);
        list_view.render(chunks[1], f.buffer_mut(), &mut self.list_state);
    }

    fn handle_input(&mut self, key: KeyEvent, app: &AppModel) -> Option<AppCommand> {
        match key.code {
            KeyCode::Char('y') => {
                // Abre overlay de confirmação. O comando ExecuteMount só será
                // executado se o usuário confirmar no overlay.
                let plan = app.shared.mount_plan.as_ref()?.clone();
                Some(AppCommand::OpenConfirmOverlay {
                    title: "Confirmar montagem".to_string(),
                    message: format!(
                        "Montar {} dispositivo(s)?\nEsta operação altera o sistema de arquivos.",
                        plan.entries.len()
                    ),
                    confirm_command: Box::new(AppCommand::ExecuteMount { plan }),
                })
            }
            KeyCode::Char('c') => {
                // Reentra no chroot usando o plano efetivamente montado, sem
                // remontar. Disponível somente quando o plano exibido
                // corresponde ao plano executado e nenhuma reentrada está em
                // preparação — predicado único compartilhado com o rodapé
                // (SharedData::chroot_reentry_available). O payload carrega a
                // identidade do plano APRESENTADO (contrato do comando): o
                // runtime valida contra o plano executado, mantendo a defesa
                // em profundidade mesmo se o predicado da UI afrouxar.
                match app.shared.mount_plan.as_ref() {
                    Some(plan) if app.shared.chroot_reentry_available() => {
                        Some(AppCommand::ReenterChroot {
                            presented_plan_fingerprint: plan.fingerprint(),
                        })
                    }
                    _ => None,
                }
            }
            KeyCode::Char('r') => Some(AppCommand::RunDiscovery),
            KeyCode::Esc => Some(AppCommand::BackToWelcome),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::AppModel;
    use crate::app::state::AppState;
    use crate::ui::draw_main_layout;
    use ratatui::{Terminal, backend::TestBackend};

    fn render_to_string(app: &AppModel, screen: &mut MountReviewScreen) -> String {
        let backend = TestBackend::new(120, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| draw_main_layout(frame, app, screen))
            .unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<Vec<_>>()
            .join("")
    }

    #[test]
    fn test_mount_review_screen_renders_single_footer_with_contextual_keys() {
        let mut app = AppModel::default();
        app.state = AppState::MountReview;
        let mut screen = MountReviewScreen::new();

        let content = render_to_string(&app, &mut screen);

        // O rodapé global deve conter as teclas contextuais da tela de revisão de montagem
        assert!(content.contains("↑/↓"), "rodapé deve conter '↑/↓'");
        assert!(content.contains("y"), "rodapé deve conter 'y'");
        assert!(content.contains("r"), "rodapé deve conter 'r'");
        assert!(content.contains("Esc"), "rodapé deve conter 'Esc'");

        // Não deve haver rodapé duplicado: "↑/↓" aparece apenas no rodapé
        let up_down_count = content.matches("↑/↓").count();
        assert_eq!(
            up_down_count, 1,
            "deve haver exatamente um rodapé com '↑/↓', encontrado {} ocorrências",
            up_down_count
        );
    }

    #[test]
    fn test_mount_review_esc_returns_back_to_welcome() {
        let mut app = AppModel::default();
        app.state = AppState::MountReview;
        let mut screen = MountReviewScreen::new();

        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Esc), &app)
            .unwrap();
        assert!(matches!(command, AppCommand::BackToWelcome));
    }

    #[test]
    fn test_mount_review_y_opens_confirm_overlay() {
        let mut app = AppModel::default();
        app.state = AppState::MountReview;
        app.shared.mount_plan = Some(crate::storage::MountPlan::new());
        let mut screen = MountReviewScreen::new();

        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Char('y')), &app)
            .unwrap();
        assert!(matches!(
            command,
            AppCommand::OpenConfirmOverlay {
                title,
                message: _,
                confirm_command
            } if title == "Confirmar montagem" && matches!(
                confirm_command.as_ref(),
                AppCommand::ExecuteMount { .. }
            )
        ));
    }

    #[test]
    fn test_mount_review_y_without_plan_returns_none() {
        let mut app = AppModel::default();
        app.state = AppState::MountReview;
        let mut screen = MountReviewScreen::new();

        assert!(
            screen
                .handle_input(KeyEvent::from(KeyCode::Char('y')), &app)
                .is_none()
        );
    }

    #[test]
    fn test_mount_review_c_reenters_chroot_when_plan_exists() {
        let mut app = AppModel::default();
        app.state = AppState::MountReview;
        // Plano exibido e plano executado são o mesmo: reentrada permitida.
        let plan = crate::storage::MountPlan::new();
        let fingerprint = plan.fingerprint();
        app.shared.mount_plan = Some(plan);
        app.shared.executed_plan_fingerprint = Some(fingerprint);
        let mut screen = MountReviewScreen::new();

        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Char('c')), &app)
            .unwrap();
        assert!(matches!(
            command,
            AppCommand::ReenterChroot {
                presented_plan_fingerprint,
            } if presented_plan_fingerprint == fingerprint
        ));
    }

    #[test]
    fn test_mount_review_c_without_plan_returns_none() {
        let mut app = AppModel::default();
        app.state = AppState::MountReview;
        let mut screen = MountReviewScreen::new();

        assert!(
            screen
                .handle_input(KeyEvent::from(KeyCode::Char('c')), &app)
                .is_none()
        );
    }

    #[test]
    fn test_mount_review_c_hidden_when_no_plan_was_executed() {
        // Plano construído mas nunca montado: sem alvo executado, a tecla 'c'
        // não pode oferecer reentrada (achado 4, lado da UI).
        let mut app = AppModel::default();
        app.state = AppState::MountReview;
        app.shared.mount_plan = Some(crate::storage::MountPlan::new());
        app.shared.executed_plan_fingerprint = None;
        let mut screen = MountReviewScreen::new();

        assert!(
            screen
                .handle_input(KeyEvent::from(KeyCode::Char('c')), &app)
                .is_none()
        );
    }

    #[test]
    fn test_mount_review_c_hidden_when_presented_plan_differs_from_executed() {
        // Cenário do achado 1: alvo A montado; plano B reconstruído e exibido.
        // A tecla 'c' não pode reabrir o chroot do alvo A.
        let mut app = AppModel::default();
        app.state = AppState::MountReview;
        let plan_b = {
            let mut plan = crate::storage::MountPlan::new();
            plan.entries.push(crate::storage::MountPlanEntry {
                mount_type: crate::storage::MountType::Root,
                device_path: std::path::PathBuf::from("/dev/sdb2"),
                mount_point: std::path::PathBuf::from("/"),
                fs_type: crate::discovery::types::FilesystemType::Ext4,
                options: "defaults".to_string(),
                is_btrfs_subvolume: false,
                subvolume: None,
                subvolume_ref: None,
                status: crate::storage::MountEntryStatus::Planned,
                source_device: None,
                fstab_entry: None,
                dependencies: Vec::new(),
                error: None,
            });
            plan
        };
        assert_ne!(plan_b.fingerprint(), 0);
        app.shared.mount_plan = Some(plan_b);
        app.shared.executed_plan_fingerprint = Some(0xAC1D0); // identidade do plano A
        let mut screen = MountReviewScreen::new();

        assert!(
            screen
                .handle_input(KeyEvent::from(KeyCode::Char('c')), &app)
                .is_none()
        );
    }

    #[test]
    fn test_mount_review_renders_remount_instruction_when_plan_diverges() {
        let mut app = AppModel::default();
        app.state = AppState::MountReview;
        let plan_b = {
            let mut plan = crate::storage::MountPlan::new();
            plan.entries.push(crate::storage::MountPlanEntry {
                mount_type: crate::storage::MountType::Root,
                device_path: std::path::PathBuf::from("/dev/sdb2"),
                mount_point: std::path::PathBuf::from("/"),
                fs_type: crate::discovery::types::FilesystemType::Ext4,
                options: "defaults".to_string(),
                is_btrfs_subvolume: false,
                subvolume: None,
                subvolume_ref: None,
                status: crate::storage::MountEntryStatus::Planned,
                source_device: None,
                fstab_entry: None,
                dependencies: Vec::new(),
                error: None,
            });
            plan
        };
        app.shared.mount_plan = Some(plan_b);
        app.shared.executed_plan_fingerprint = Some(0xAC1D0);

        let content = render_to_string(&app, &mut MountReviewScreen::new());
        assert!(
            content.contains("difere do alvo montado"),
            "deve instruir a montar o novo plano antes de reentrar; conteúdo: {content}"
        );
    }

    #[test]
    fn test_mount_review_renders_no_divergence_instruction_when_plans_match() {
        let mut app = AppModel::default();
        app.state = AppState::MountReview;
        let plan = crate::storage::MountPlan::new();
        app.shared.executed_plan_fingerprint = Some(plan.fingerprint());
        app.shared.mount_plan = Some(plan);

        let content = render_to_string(&app, &mut MountReviewScreen::new());
        assert!(
            !content.contains("difere do alvo montado"),
            "não deve avisar divergência quando o plano exibido é o montado"
        );
    }

    #[test]
    fn test_mount_review_c_hidden_while_reentry_pending() {
        // Fase 4: enquanto a reentrada está em preparação no runtime, a tecla
        // não é oferecida novamente (evita pedidos duplicados com recusa
        // enganosa de "chroot ativo").
        let mut app = AppModel::default();
        app.state = AppState::MountReview;
        let plan = crate::storage::MountPlan::new();
        app.shared.executed_plan_fingerprint = Some(plan.fingerprint());
        app.shared.mount_plan = Some(plan);
        app.shared.chroot_reentry_pending = true;
        let mut screen = MountReviewScreen::new();

        assert!(
            screen
                .handle_input(KeyEvent::from(KeyCode::Char('c')), &app)
                .is_none()
        );
    }

    #[test]
    fn test_mount_review_renders_reentering_feedback_when_pending() {
        let mut app = AppModel::default();
        app.state = AppState::MountReview;
        app.shared.chroot_reentry_pending = true;

        let content = render_to_string(&app, &mut MountReviewScreen::new());
        assert!(
            content.contains("Reentrando no chroot"),
            "deve dar feedback visível da reentrada em andamento; conteúdo: {content}"
        );
    }

    #[test]
    fn test_mount_review_renders_last_error_inline() {
        // Fase 4: falha de reentrada/limpeza é apresentada na tela onde o
        // usuário pode agir, não descartada em silêncio.
        let mut app = AppModel::default();
        app.state = AppState::MountReview;
        app.shared.last_error = Some(crate::error::Error::invalid_state(
            "Já existe um chroot ativo; saia dele antes de reentrar",
            None,
        ));

        let content = render_to_string(&app, &mut MountReviewScreen::new());
        assert!(
            content.contains("Já existe um chroot ativo"),
            "o motivo da falha deve aparecer na revisão de montagem; conteúdo: {content}"
        );
    }
}
