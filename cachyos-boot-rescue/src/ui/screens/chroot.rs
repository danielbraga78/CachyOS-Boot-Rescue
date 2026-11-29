use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph, StatefulWidget, Widget},
};

use crate::app::{AppCommand, AppModel};
use crate::ui::screens::Screen;

/// Chroot active screen - interactive shell.
///
/// O histórico e o resultado dos comandos são lidos de `AppModel.shared`, que
/// persiste entre recriações da tela.
#[derive(Debug, Default)]
pub struct ChrootScreen {
    input_buffer: String,
    history_index: Option<usize>,
    list_state: ListState,
}

impl ChrootScreen {
    pub fn new() -> Self {
        Self {
            input_buffer: String::new(),
            history_index: None,
            list_state: ListState::default(),
        }
    }

    /// Constrói as linhas de saída a partir do histórico persistido em SharedData.
    fn output_lines(app: &AppModel) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        for outcome in &app.shared.chroot_history {
            lines.push(format!("$ {}", outcome.command));
            if !outcome.stdout.is_empty() {
                lines.extend(outcome.stdout.lines().map(|l| l.to_string()));
            }
            if !outcome.stderr.is_empty() {
                lines.extend(outcome.stderr.lines().map(|l| l.to_string()));
            }
            let status = if outcome.timed_out { " (timeout)" } else { "" };
            lines.push(format!("exit_code={}{}", outcome.exit_code, status));
            lines.push(String::new()); // separador
        }
        if lines.is_empty() {
            lines.push("Nenhum comando executado ainda.".to_string());
        } else {
            lines.pop(); // remove separador trailing
        }
        lines
    }
}

impl Screen for ChrootScreen {
    fn render(&mut self, area: Rect, f: &mut Frame, app: &AppModel) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Min(10),
                Constraint::Length(6),
                Constraint::Length(3),
            ])
            .split(area);

        // Title
        let title = Paragraph::new("Chroot Ativo - Shell Interativo")
            .style(
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )
            .alignment(Alignment::Center)
            .block(Block::default().borders(Borders::ALL).title(" Chroot "));
        title.render(chunks[0], f.buffer_mut());

        // Output / histórico (persistido, sobrevive à recriação da tela)
        let lines = Self::output_lines(app);
        let items: Vec<ListItem> = lines
            .iter()
            .map(|line| ListItem::new(Line::from(Span::raw(line.clone()))))
            .collect();

        let list = List::new(items)
            .block(Block::default().borders(Borders::ALL).title(" Saída "))
            .style(Style::default().bg(Color::Black).fg(Color::White));
        StatefulWidget::render(list, chunks[1], f.buffer_mut(), &mut self.list_state);

        // Resultado do último comando (código de saída, stdout, stderr)
        if let Some(last) = &app.shared.chroot_last_result {
            let mut detail_lines: Vec<Line> = Vec::new();
            detail_lines.push(Line::from(Span::raw(format!("Comando: {}", last.command))));
            detail_lines.push(Line::from(Span::raw(format!(
                "Código de saída: {}",
                last.exit_code
            ))));
            if last.timed_out {
                detail_lines.push(Line::from(Span::styled(
                    "Timeout",
                    Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                )));
            }
            if last.truncated {
                detail_lines.push(Line::from(Span::styled(
                    "Saída truncada",
                    Style::default().fg(Color::Yellow),
                )));
            }
            if !last.stdout.is_empty() {
                detail_lines.push(Line::from(Span::raw("Stdout:")));
                for linha in last.stdout.lines() {
                    detail_lines.push(Line::from(Span::raw(linha)));
                }
            }
            if !last.stderr.is_empty() {
                detail_lines.push(Line::from(Span::styled(
                    "Stderr:",
                    Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                )));
                for linha in last.stderr.lines() {
                    detail_lines.push(Line::from(Span::styled(
                        linha,
                        Style::default().fg(Color::Red),
                    )));
                }
            }
            let exit_color = if last.exit_code == 0 && !last.timed_out {
                Color::Green
            } else {
                Color::Red
            };
            detail_lines.push(Line::from(Span::styled(
                format!(
                    "Status: {}",
                    if last.exit_code == 0 && !last.timed_out {
                        "sucesso"
                    } else {
                        "falha"
                    }
                ),
                Style::default().fg(exit_color).add_modifier(Modifier::BOLD),
            )));

            let detail = Paragraph::new(detail_lines)
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title(" Último resultado "),
                )
                .scroll((0, 0));
            detail.render(chunks[2], f.buffer_mut());
        }

        // Input line
        let input = Paragraph::new(format!("$ {}", self.input_buffer))
            .style(
                Style::default()
                    .fg(Color::Green)
                    .add_modifier(Modifier::BOLD),
            )
            .block(Block::default().borders(Borders::ALL).title(" Comando "));
        input.render(chunks[3], f.buffer_mut());
    }

    fn handle_input(&mut self, key: KeyEvent, app: &AppModel) -> Option<AppCommand> {
        match key.code {
            KeyCode::Char(c) => {
                if key.modifiers.contains(KeyModifiers::CONTROL) && c == 'd' {
                    return Some(AppCommand::LeaveChroot);
                }
                self.input_buffer.push(c);
                None
            }
            KeyCode::Backspace => {
                self.input_buffer.pop();
                None
            }
            KeyCode::Enter => {
                let command = self.input_buffer.clone();
                if !command.is_empty() {
                    self.history_index = None;
                    self.input_buffer.clear();
                    return Some(AppCommand::ExecuteChrootCommand {
                        command: vec![command],
                    });
                }
                None
            }
            KeyCode::Up => {
                let history = &app.shared.chroot_command_history;
                if let Some(idx) = self.history_index {
                    if idx > 0 {
                        self.history_index = Some(idx - 1);
                        self.input_buffer = history[idx - 1].clone();
                    }
                } else if let Some((idx, command)) = history.iter().enumerate().next_back() {
                    self.history_index = Some(idx);
                    self.input_buffer = command.clone();
                }
                None
            }
            KeyCode::Down => {
                let history = &app.shared.chroot_command_history;
                if let Some(idx) = self.history_index {
                    if idx + 1 < history.len() {
                        self.history_index = Some(idx + 1);
                        self.input_buffer = history[idx + 1].clone();
                    } else {
                        self.history_index = None;
                        self.input_buffer.clear();
                    }
                }
                None
            }
            KeyCode::Esc => Some(AppCommand::LeaveChroot),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::events::ChrootCommandOutcome;
    use crate::app::reducer::reduce;
    use crate::app::state::AppState;
    use crate::app::{AppCommand, AppModel};
    use crate::error::Error;
    use crate::ui::draw_main_layout;
    use ratatui::{Terminal, backend::TestBackend};

    fn make_outcome() -> ChrootCommandOutcome {
        ChrootCommandOutcome {
            command: "ls -la".to_string(),
            exit_code: 0,
            stdout: "total 0\n".to_string(),
            stderr: String::new(),
            timed_out: false,
            truncated: false,
        }
    }

    fn render_to_string(app: &AppModel, screen: &mut ChrootScreen) -> String {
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
    fn test_chroot_command_completed_success_persists_result() {
        let mut app = AppModel::default();
        app.state = AppState::ChrootActive;
        let outcome = make_outcome();
        let event = crate::app::AppEvent::ChrootCommandCompleted(Ok(outcome.clone()));
        let (model, _commands) = reduce(app, event);

        // Resultado persistido no histórico e no último resultado
        assert_eq!(model.shared.chroot_history.len(), 1);
        assert_eq!(model.shared.chroot_history[0].command, "ls -la");
        assert_eq!(model.shared.chroot_history[0].exit_code, 0);
        assert_eq!(model.shared.chroot_history[0].stdout, "total 0\n");
        assert_eq!(model.shared.chroot_history[0].stderr, String::new());

        let last = model.shared.chroot_last_result.as_ref().unwrap();
        assert_eq!(last.exit_code, 0);
        assert_eq!(last.stdout, "total 0\n");
    }

    #[test]
    fn test_chroot_command_completed_error_not_silently_discarded() {
        let mut app = AppModel::default();
        app.state = AppState::ChrootActive;
        let error = Error::internal("comando não encontrado");
        let event = crate::app::AppEvent::ChrootCommandCompleted(Err(error));
        let (model, _commands) = reduce(app, event);

        // Falha NÃO é descartada: fica no histórico e no último resultado
        assert_eq!(model.shared.chroot_history.len(), 1);
        assert_eq!(model.shared.chroot_history[0].exit_code, -1);
        assert!(
            model.shared.chroot_history[0]
                .stderr
                .contains("comando não encontrado")
        );

        let last = model.shared.chroot_last_result.as_ref().unwrap();
        assert_eq!(last.exit_code, -1);
        assert!(last.stderr.contains("comando não encontrado"));
    }

    #[test]
    fn test_chroot_command_completed_sets_operation_idle() {
        let mut app = AppModel::default();
        app.state = AppState::ChrootActive;
        app.operation = crate::app::OperationState::Running {
            op_id: crate::app::OpId::new(),
            kind: crate::app::OpKind::ChrootCommand,
            cancel_requested: false,
        };
        let event = crate::app::AppEvent::ChrootCommandCompleted(Ok(make_outcome()));
        let (model, _commands) = reduce(app, event);

        assert!(matches!(model.operation, crate::app::OperationState::Idle));
        // Permanece em ChrootActive (não foi para Error nem outra tela)
        assert!(matches!(model.state, AppState::ChrootActive));
    }

    #[test]
    fn test_chroot_screen_renders_persisted_output_after_recreation() {
        let mut app = AppModel::default();
        app.state = AppState::ChrootActive;
        app.shared.chroot_history.push(make_outcome());

        // Primeira renderização
        let mut screen = ChrootScreen::new();
        let content1 = render_to_string(&app, &mut screen);

        // Recria a tela (o loop principal recria a tela a cada evento)
        let mut screen2 = ChrootScreen::new();
        let content2 = render_to_string(&app, &mut screen2);

        // A saída persistida aparece em ambas as renderizações
        assert!(content1.contains("ls -la"));
        assert!(content1.contains("total 0"));
        assert!(content1.contains("exit_code=0"));
        assert_eq!(content1, content2);
    }

    #[test]
    fn test_chroot_screen_enter_returns_execute_command() {
        let mut app = AppModel::default();
        app.state = AppState::ChrootActive;
        let mut screen = ChrootScreen::new();

        // Simula digitação de comando
        screen.input_buffer = "ls -la".to_string();
        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Enter), &app)
            .unwrap();
        assert!(matches!(
            command,
            AppCommand::ExecuteChrootCommand { command }
                if command.as_slice() == ["ls -la".to_string()]
        ));
        assert!(screen.input_buffer.is_empty());
    }

    #[test]
    fn test_chroot_command_history_survives_screen_recreation() {
        let mut app = AppModel::default();
        app.state = AppState::ChrootActive;
        app.shared.chroot_command_history = vec!["pwd".into(), "ls -la".into()];

        // Simula a tela recriada depois que um evento de runtime foi recebido.
        let mut screen = ChrootScreen::new();
        assert!(
            screen
                .handle_input(KeyEvent::from(KeyCode::Up), &app)
                .is_none()
        );
        assert_eq!(screen.input_buffer, "ls -la");

        assert!(
            screen
                .handle_input(KeyEvent::from(KeyCode::Up), &app)
                .is_none()
        );
        assert_eq!(screen.input_buffer, "pwd");

        assert!(
            screen
                .handle_input(KeyEvent::from(KeyCode::Down), &app)
                .is_none()
        );
        assert_eq!(screen.input_buffer, "ls -la");

        assert!(
            screen
                .handle_input(KeyEvent::from(KeyCode::Down), &app)
                .is_none()
        );
        assert!(screen.input_buffer.is_empty());

        // Uma nova instância continua lendo os mesmos comandos persistidos.
        let mut recreated_screen = ChrootScreen::new();
        assert!(
            recreated_screen
                .handle_input(KeyEvent::from(KeyCode::Up), &app)
                .is_none()
        );
        assert_eq!(recreated_screen.input_buffer, "ls -la");
    }

    #[test]
    fn test_chroot_screen_empty_list_no_crash() {
        let app = AppModel::default();
        let mut screen = ChrootScreen::new();
        let content = render_to_string(&app, &mut screen);
        assert!(content.contains("Nenhum comando executado ainda"));
    }

    #[test]
    fn test_chroot_screen_renders_single_footer_with_contextual_keys() {
        let mut app = AppModel::default();
        app.state = AppState::ChrootActive;
        let mut screen = ChrootScreen::new();

        let content = render_to_string(&app, &mut screen);

        // O rodapé global deve conter as teclas contextuais da tela de chroot
        assert!(content.contains("Ctrl+D"), "rodapé deve conter 'Ctrl+D'");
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
    fn test_chroot_esc_returns_leave_chroot() {
        let mut app = AppModel::default();
        app.state = AppState::ChrootActive;
        let mut screen = ChrootScreen::new();

        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Esc), &app)
            .unwrap();
        assert!(matches!(command, AppCommand::LeaveChroot));
    }

    #[test]
    fn test_chroot_ctrl_d_returns_leave_chroot() {
        let mut app = AppModel::default();
        app.state = AppState::ChrootActive;
        let mut screen = ChrootScreen::new();

        let key_event = KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL);
        let command = screen.handle_input(key_event, &app).unwrap();
        assert!(matches!(command, AppCommand::LeaveChroot));
    }
}
