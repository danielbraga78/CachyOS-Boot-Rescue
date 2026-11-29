use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    widgets::{Block, Borders, Paragraph, Widget},
};

use crate::app::{AppCommand, AppModel, AppState, OperationState};
use crate::ui::components::ProgressBarState;
use crate::ui::screens::Screen;

/// Mount progress screen.
#[derive(Debug, Default)]
pub struct MountProgressScreen {
    progress_state: ProgressBarState,
}

impl MountProgressScreen {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Screen for MountProgressScreen {
    fn render(&mut self, area: Rect, f: &mut Frame, app: &AppModel) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(3), Constraint::Min(10)])
            .split(area);

        // Title
        let title = Paragraph::new("Progresso da Montagem")
            .style(
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )
            .alignment(Alignment::Center)
            .block(Block::default().borders(Borders::ALL).title(" Montagem "));
        title.render(chunks[0], f.buffer_mut());

        // Update progress state from app
        if let AppState::MountProgress { stage } = app.state {
            self.progress_state.stage = stage;
        }

        // Progress bar - render ProgressBarState directly as Widget
        ratatui::widgets::Widget::render(&self.progress_state, chunks[1], f.buffer_mut());
    }

    fn handle_input(&mut self, key: KeyEvent, app: &AppModel) -> Option<AppCommand> {
        match key.code {
            KeyCode::Esc => match &app.operation {
                OperationState::Running { op_id, .. } => {
                    Some(AppCommand::CancelOperation { op_id: *op_id })
                }
                _ => Some(AppCommand::BackToWelcome),
            },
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

    fn render_to_string(app: &AppModel, screen: &mut MountProgressScreen) -> String {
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
    fn test_mount_progress_screen_renders_single_footer_with_contextual_keys() {
        let mut app = AppModel::default();
        app.state = AppState::MountProgress {
            stage: crate::app::MountStage::Preparing,
        };
        let mut screen = MountProgressScreen::new();

        let content = render_to_string(&app, &mut screen);

        // O rodapé global deve conter as teclas contextuais da tela de progresso
        assert!(content.contains("Esc"), "rodapé deve conter 'Esc'");

        // Não deve haver rodapé duplicado
        let esc_count = content.matches("Esc").count();
        assert_eq!(
            esc_count, 1,
            "deve haver exatamente um rodapé com 'Esc', encontrado {} ocorrências",
            esc_count
        );
    }

    #[test]
    fn test_mount_progress_esc_cancels_operation() {
        let mut app = AppModel::default();
        app.state = AppState::MountProgress {
            stage: crate::app::MountStage::Preparing,
        };
        app.operation = crate::app::OperationState::Running {
            op_id: crate::app::OpId::new(),
            kind: crate::app::OpKind::Mount,
            cancel_requested: false,
        };
        let mut screen = MountProgressScreen::new();

        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Esc), &app)
            .unwrap();
        assert!(matches!(command, AppCommand::CancelOperation { .. }));
    }

    #[test]
    fn test_mount_progress_esc_no_operation_returns_back_to_welcome() {
        let mut app = AppModel::default();
        app.state = AppState::MountProgress {
            stage: crate::app::MountStage::Completed,
        };
        app.operation = crate::app::OperationState::Idle;
        let mut screen = MountProgressScreen::new();

        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Esc), &app)
            .unwrap();
        assert!(matches!(command, AppCommand::BackToWelcome));
    }
}
