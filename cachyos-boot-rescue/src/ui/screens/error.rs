use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    widgets::{Block, Borders, Paragraph, Widget},
};

use crate::app::{AppCommand, AppModel, AppState};
use crate::ui::error_dialog::{ErrorDialogAction, ErrorDialogState};
use crate::ui::screens::Screen;

/// Error screen.
#[derive(Debug, Default)]
pub struct ErrorScreen {
    dialog_state: ErrorDialogState,
}

impl ErrorScreen {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Screen for ErrorScreen {
    fn render(&mut self, area: Rect, f: &mut Frame, app: &AppModel) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(3), Constraint::Min(10)])
            .split(area);

        // Title
        let title = Paragraph::new("Erro")
            .style(Style::default().fg(Color::Red).add_modifier(Modifier::BOLD))
            .alignment(Alignment::Center)
            .block(Block::default().borders(Borders::ALL).title(" Erro "));
        title.render(chunks[0], f.buffer_mut());

        // Update dialog state from app
        if let AppState::Error { message } = &app.state {
            self.dialog_state.message = message.clone();
            self.dialog_state.session_id = app.shared.session_id.clone();
        }

        ratatui::widgets::Widget::render(&self.dialog_state, chunks[1], f.buffer_mut());
    }

    fn handle_input(&mut self, key: KeyEvent, _app: &AppModel) -> Option<AppCommand> {
        match key.code {
            KeyCode::Left => {
                self.dialog_state.previous();
                None
            }
            KeyCode::Right => {
                self.dialog_state.next();
                None
            }
            KeyCode::Enter => match self.dialog_state.action {
                ErrorDialogAction::Export => Some(AppCommand::ExportReport {
                    output_path: std::path::PathBuf::from("/tmp/report.tar.gz"),
                }),
                ErrorDialogAction::Back => Some(AppCommand::BackToWelcome),
            },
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

    fn render_to_string(app: &AppModel, screen: &mut ErrorScreen) -> String {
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
    fn test_error_screen_renders_single_footer_with_contextual_keys() {
        let mut app = AppModel::default();
        app.state = AppState::Error {
            message: "Erro de teste".to_string(),
        };
        let mut screen = ErrorScreen::new();

        let content = render_to_string(&app, &mut screen);

        // O rodapé global deve conter as teclas contextuais da tela de erro
        assert!(content.contains("←/→"), "rodapé deve conter '←/→'");
        assert!(content.contains("Enter"), "rodapé deve conter 'Enter'");
        assert!(content.contains("Esc"), "rodapé deve conter 'Esc'");

        // Não deve haver rodapé duplicado
        let enter_count = content.matches("Enter").count();
        assert_eq!(
            enter_count, 1,
            "deve haver exatamente um rodapé com 'Enter', encontrado {} ocorrências",
            enter_count
        );
    }

    #[test]
    fn test_error_esc_returns_back_to_welcome() {
        let mut app = AppModel::default();
        app.state = AppState::Error {
            message: "Erro de teste".to_string(),
        };
        let mut screen = ErrorScreen::new();

        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Esc), &app)
            .unwrap();
        assert!(matches!(command, AppCommand::BackToWelcome));
    }

    #[test]
    fn test_error_back_action_returns_back_to_welcome() {
        let mut app = AppModel::default();
        app.state = AppState::Error {
            message: "Erro de teste".to_string(),
        };
        let mut screen = ErrorScreen::new();

        // Simula pressionar Enter com ação Back
        screen.dialog_state.action = crate::ui::error_dialog::ErrorDialogAction::Back;
        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Enter), &app)
            .unwrap();
        assert!(matches!(command, AppCommand::BackToWelcome));
    }
}
