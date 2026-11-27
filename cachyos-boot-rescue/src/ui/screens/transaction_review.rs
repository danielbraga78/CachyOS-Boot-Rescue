use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    widgets::{Block, Borders, Paragraph, Widget, Wrap},
};

use crate::app::{AppCommand, AppModel};
use crate::ui::screens::Screen;

#[derive(Debug, Default)]
pub struct TransactionReviewScreen;

impl Screen for TransactionReviewScreen {
    fn render(&mut self, area: Rect, frame: &mut Frame, app: &AppModel) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(5), Constraint::Length(3)])
            .split(area);

        let content = app.shared.repair_plan.as_ref().map_or_else(
            || "Nenhum plano de reparo disponível.".to_string(),
            |plan| {
                let mut lines = vec![
                    format!("{} — {}", plan.title, plan.description),
                    format!("Plano: {}", plan.plan_id),
                    String::new(),
                ];
                for (index, step) in plan.steps.iter().enumerate() {
                    lines.push(format!(
                        "{}. {} [{:?}] — {}",
                        index + 1,
                        step.id,
                        step.risk_level,
                        step.description
                    ));
                    for path in &step.affected_paths {
                        lines.push(format!("  Caminho: {}", path.display()));
                    }
                    for command in &step.commands {
                        lines.push(format!("  Comando: {}", command.join(" ")));
                    }
                    if let Some(precondition) = &step.precondition {
                        lines.push(format!("  Pré-condição: {}", precondition.description));
                    }
                    if let Some(validation) = &step.validation {
                        lines.push(format!("  Validação: {}", validation.description));
                        for requirement in &validation.requirements {
                            lines.push(format!("    Requisito: {requirement:?}"));
                        }
                    }
                    if let Some(rollback) = &step.rollback {
                        lines.push(format!("  Rollback: {}", rollback.description));
                    }
                }
                lines.join("\n")
            },
        );
        Paragraph::new(content)
            .wrap(Wrap { trim: false })
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(" Revisão do plano de reparo "),
            )
            .render(chunks[0], frame.buffer_mut());

        Paragraph::new("y: confirmar plano   Esc: cancelar")
            .style(
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            )
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(" Confirmação "),
            )
            .render(chunks[1], frame.buffer_mut());
    }

    fn handle_input(&mut self, key: KeyEvent, _app: &AppModel) -> Option<AppCommand> {
        match key.code {
            KeyCode::Char('y') => Some(AppCommand::ConfirmTransaction),
            KeyCode::Esc => Some(AppCommand::CancelTransaction),
            _ => None,
        }
    }
}
