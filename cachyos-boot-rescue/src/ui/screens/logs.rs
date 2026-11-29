use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    prelude::StatefulWidget,
    style::{Color, Modifier, Style},
    widgets::{Block, Borders, Paragraph, Widget},
};

use crate::app::{AppCommand, AppModel};
use crate::ui::components::{LogEntry, LogView, LogViewState};
use crate::ui::screens::Screen;

/// Logs and reports screen.
#[derive(Debug, Default)]
pub struct LogsScreen {
    log_state: LogViewState,
}

impl LogsScreen {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Screen for LogsScreen {
    fn render(&mut self, area: Rect, f: &mut Frame, _app: &AppModel) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(3), Constraint::Min(10)])
            .split(area);

        // Title
        let title = Paragraph::new("Logs e Relatórios")
            .style(
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )
            .alignment(Alignment::Center)
            .block(Block::default().borders(Borders::ALL).title(" Logs "));
        title.render(chunks[0], f.buffer_mut());

        // Build log entries from logging system
        // For now, create some sample entries
        let entries = vec![
            LogEntry {
                timestamp: chrono::Local::now().format("%H:%M:%S").to_string(),
                level: "INFO".to_string(),
                component: "app".to_string(),
                message: "Aplicação iniciada".to_string(),
            },
            LogEntry {
                timestamp: chrono::Local::now().format("%H:%M:%S").to_string(),
                level: "INFO".to_string(),
                component: "discovery".to_string(),
                message: "Descoberta de hardware concluída".to_string(),
            },
        ];

        self.log_state.entries = entries;
        self.log_state.title = "Logs da Sessão".to_string();
        self.log_state.show_borders = true;

        StatefulWidget::render(LogView, chunks[1], f.buffer_mut(), &mut self.log_state);
    }

    fn handle_input(&mut self, key: KeyEvent, _app: &AppModel) -> Option<AppCommand> {
        match key.code {
            KeyCode::Up => {
                self.log_state.previous();
                None
            }
            KeyCode::Down => {
                self.log_state.next();
                None
            }
            KeyCode::Char('/') => {
                // Filter - not implemented yet
                None
            }
            KeyCode::Char('e') => Some(AppCommand::ExportReport {
                output_path: std::path::PathBuf::from("/tmp/report.tar.gz"),
            }),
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

    fn render_to_string(app: &AppModel, screen: &mut LogsScreen) -> String {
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
    fn test_logs_screen_renders_single_footer_with_contextual_keys() {
        let mut app = AppModel::default();
        app.state = AppState::LogsReport;
        let mut screen = LogsScreen::new();

        let content = render_to_string(&app, &mut screen);

        // O rodapé global deve conter as teclas contextuais da tela de logs
        assert!(content.contains("↑/↓"), "rodapé deve conter '↑/↓'");
        assert!(content.contains("/"), "rodapé deve conter '/'");
        assert!(content.contains("e"), "rodapé deve conter 'e'");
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
    fn test_logs_esc_returns_back_to_welcome() {
        let mut app = AppModel::default();
        app.state = AppState::LogsReport;
        let mut screen = LogsScreen::new();

        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Esc), &app)
            .unwrap();
        assert!(matches!(command, AppCommand::BackToWelcome));
    }
}
