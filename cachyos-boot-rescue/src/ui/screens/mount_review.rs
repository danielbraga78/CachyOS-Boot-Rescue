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
}
