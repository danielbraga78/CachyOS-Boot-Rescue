use chrono::Local;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    prelude::StatefulWidget,
    style::{Color, Modifier, Style},
    widgets::{Block, Borders, Paragraph, Widget},
};

use crate::app::state::ExportStatus;
use crate::app::{AppCommand, AppModel};
use crate::logging::{LogEvent, current_logging};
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
    fn render(&mut self, area: Rect, f: &mut Frame, app: &AppModel) {
        let constraints = if app.shared.export_status.is_some() {
            vec![
                Constraint::Length(3),
                Constraint::Length(2),
                Constraint::Min(10),
            ]
        } else {
            vec![Constraint::Length(3), Constraint::Min(10)]
        };
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints(constraints)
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

        let log_area = if let Some(status) = &app.shared.export_status {
            let (message, color) = match status {
                ExportStatus::Success(path) => (
                    format!("Arquivo salvo em: {}", path.display()),
                    Color::Green,
                ),
                ExportStatus::Failure(error) => {
                    (format!("Falha ao salvar arquivo: {error}"), Color::Red)
                }
            };
            Paragraph::new(message)
                .style(Style::default().fg(color))
                .render(chunks[1], f.buffer_mut());
            chunks[2]
        } else {
            chunks[1]
        };

        // Build log entries from the real session events captured by the
        // logging system (EventCaptureLayer). Falls back to a placeholder
        // when no events have been recorded yet.
        let events = current_logging()
            .map(|logging| logging.get_session_events())
            .unwrap_or_default();
        let entries = if events.is_empty() {
            vec![LogEntry {
                timestamp: Local::now().format("%H:%M:%S").to_string(),
                level: "INFO".to_string(),
                component: "app".to_string(),
                message: "Nenhum evento de log registrado ainda.".to_string(),
            }]
        } else {
            events_to_entries(&events)
        };

        self.log_state.entries = entries;
        self.log_state.title = "Logs da Sessão".to_string();
        self.log_state.show_borders = true;

        StatefulWidget::render(LogView, log_area, f.buffer_mut(), &mut self.log_state);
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
            KeyCode::Char('l') => Some(AppCommand::ExportSessionLog),
            KeyCode::Esc => Some(AppCommand::BackToWelcome),
            _ => None,
        }
    }
}

/// Converte eventos de log estruturados em entradas de exibição para a TUI.
fn events_to_entries(events: &[LogEvent]) -> Vec<LogEntry> {
    events
        .iter()
        .map(|event| {
            let timestamp = event
                .timestamp
                .with_timezone(&Local)
                .format("%H:%M:%S")
                .to_string();
            LogEntry {
                timestamp,
                level: event.level.to_string().to_uppercase(),
                component: event
                    .component
                    .split("::")
                    .last()
                    .unwrap_or(&event.component)
                    .to_string(),
                message: event.message.clone(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::AppModel;
    use crate::app::state::AppState;
    use crate::config::LogLevel;
    use crate::logging::{LogEvent, SessionId};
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
        assert!(content.contains("l"), "rodapé deve conter 'l'");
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

    #[test]
    fn test_logs_l_exports_internal_log_to_current_directory() {
        let app = AppModel::default();
        let mut screen = LogsScreen::new();

        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Char('l')), &app)
            .unwrap();

        assert!(matches!(command, AppCommand::ExportSessionLog));
    }

    #[test]
    fn test_logs_screen_shows_export_success_path() {
        let mut app = AppModel::default();
        app.shared.export_status = Some(ExportStatus::Success(std::path::PathBuf::from(
            "/work/session-log.tar.gz",
        )));
        let mut screen = LogsScreen::new();

        let content = render_to_string(&app, &mut screen);

        assert!(content.contains("Arquivo salvo em:"));
        assert!(content.contains("/work/session-log.tar.gz"));
    }

    #[test]
    fn test_logs_screen_shows_export_failure() {
        let mut app = AppModel::default();
        app.shared.export_status = Some(ExportStatus::Failure("sem permissão".to_string()));
        let mut screen = LogsScreen::new();

        let content = render_to_string(&app, &mut screen);

        assert!(content.contains("Falha ao salvar arquivo: sem permissão"));
    }

    #[test]
    fn events_to_entries_mapeia_campos_e_placeholder_quando_vazio() {
        let events = vec![LogEvent::new(
            SessionId::default(),
            "comp",
            "op",
            LogLevel::Warn,
            "mensagem de teste",
        )];
        let entries = events_to_entries(&events);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].level, "WARN");
        assert_eq!(entries[0].component, "comp");
        assert_eq!(entries[0].message, "mensagem de teste");
        assert_eq!(entries[0].timestamp.len(), 8); // HH:MM:SS
        assert!(events_to_entries(&[]).is_empty());
    }

    #[test]
    fn logs_screen_sem_eventos_mostra_placeholder() {
        let app = AppModel::default();
        let mut screen = LogsScreen::new();
        let content = render_to_string(&app, &mut screen);
        assert!(
            content.contains("Nenhum evento de log registrado ainda."),
            "placeholder deve aparecer quando não há eventos"
        );
        assert!(
            !content.contains("Aplicação iniciada"),
            "entradas falsas devem ter sido removidas"
        );
    }
}
