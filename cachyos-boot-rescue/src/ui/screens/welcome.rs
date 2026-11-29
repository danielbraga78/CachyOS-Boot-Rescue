use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Widget},
};

use crate::app::{AppCommand, AppModel};
use crate::ui::screens::Screen;

/// Welcome screen.
#[derive(Debug, Default)]
pub struct WelcomeScreen;

impl WelcomeScreen {
    pub fn new() -> Self {
        Self
    }
}

impl Screen for WelcomeScreen {
    fn render(&mut self, area: Rect, f: &mut Frame, _app: &AppModel) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(3), Constraint::Min(10)])
            .split(area);

        // Title
        let title = Paragraph::new("cachyos-boot-rescue")
            .style(
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )
            .alignment(Alignment::Center)
            .block(Block::default().borders(Borders::ALL).title(" Bem-vindo "));
        title.render(chunks[0], f.buffer_mut());

        // Main content
        let content = vec![
            Line::from(""),
            Line::from(vec![Span::styled(
                "Diagnóstico e recuperação de inicialização Linux",
                Style::default().fg(Color::White),
            )]),
            Line::from(vec![Span::styled(
                "Foco: CachyOS / Arch Linux",
                Style::default().fg(Color::DarkGray),
            )]),
            Line::from(""),
            Line::from(vec![
                Span::styled("Versão: ", Style::default().add_modifier(Modifier::BOLD)),
                Span::raw(env!("CARGO_PKG_VERSION")),
            ]),
            Line::from(""),
            Line::from(vec![
                Span::styled("Pressione ", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    "Enter",
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    " para iniciar a descoberta de hardware",
                    Style::default().fg(Color::DarkGray),
                ),
            ]),
            Line::from(vec![
                Span::styled("Pressione ", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    "Esc",
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(" ou ", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    "q",
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(" para sair", Style::default().fg(Color::DarkGray)),
            ]),
        ];

        let content_widget = Paragraph::new(content)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(" Informações "),
            )
            .style(Style::default().bg(Color::DarkGray))
            .alignment(Alignment::Center);
        content_widget.render(chunks[1], f.buffer_mut());
    }

    fn handle_input(&mut self, key: KeyEvent, _app: &AppModel) -> Option<AppCommand> {
        match key.code {
            KeyCode::Enter => Some(AppCommand::RunDiscovery),
            KeyCode::Esc | KeyCode::Char('q') => Some(AppCommand::Quit),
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

    fn render_to_string(app: &AppModel, screen: &mut WelcomeScreen) -> String {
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
    fn test_welcome_screen_renders_single_footer_with_contextual_keys() {
        let mut app = AppModel::default();
        app.state = AppState::Welcome;
        let mut screen = WelcomeScreen::new();

        let content = render_to_string(&app, &mut screen);

        // O rodapé global deve conter as teclas contextuais da tela de boas-vindas
        assert!(content.contains("Enter"), "rodapé deve conter 'Enter'");
        assert!(content.contains("Esc/q"), "rodapé deve conter 'Esc/q'");

        // Não deve haver rodapé duplicado: "Esc/q" aparece apenas no rodapé,
        // não no conteúdo da tela de boas-vindas
        let esc_q_count = content.matches("Esc/q").count();
        assert_eq!(
            esc_q_count, 1,
            "deve haver exatamente um rodapé com 'Esc/q', encontrado {} ocorrências",
            esc_q_count
        );
    }
}
