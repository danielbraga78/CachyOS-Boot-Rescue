use crate::app::{AppCommand, AppModel, AppState};
use crate::repair::RepairKind;
use crate::ui::screens::Screen;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::prelude::Widget;
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Wrap},
};

pub struct RepairSelectionScreen;

impl Screen for RepairSelectionScreen {
    fn render(&mut self, area: Rect, frame: &mut Frame, app: &AppModel) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(5),
                Constraint::Min(6),
                Constraint::Length(3),
            ])
            .split(area);
        let detected = app
            .shared
            .diagnostic_report
            .as_ref()
            .and_then(|run| run.report.environment.primary_bootloader)
            .map(|bootloader| format!("{bootloader:?}"))
            .unwrap_or_else(|| "não detectado".to_string());
        Paragraph::new(vec![
            Line::from(Span::styled(
                "Selecione uma operação de reparo",
                Style::default().add_modifier(Modifier::BOLD),
            )),
            Line::from(format!("Bootloader detectado: {detected}")),
            Line::from("Cada seleção gera um plano, backup e confirmação próprios."),
        ])
        .block(Block::default().borders(Borders::ALL).title("Reparo"))
        .wrap(Wrap { trim: true })
        .render(chunks[0], frame.buffer_mut());

        let findings = match &app.state {
            AppState::RepairSelect { findings, .. } => findings
                .iter()
                .map(|finding| {
                    Line::from(vec![
                        Span::styled(
                            format!("[{:?}] ", finding.severity),
                            Style::default().fg(Color::Yellow),
                        ),
                        Span::raw(finding.title.clone()),
                    ])
                })
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        };
        Paragraph::new(findings)
            .block(Block::default().borders(Borders::ALL).title("Achados"))
            .wrap(Wrap { trim: true })
            .render(chunks[1], frame.buffer_mut());
        Paragraph::new("g: GRUB   l: Limine   i: initramfs   Esc: voltar")
            .alignment(Alignment::Center)
            .block(Block::default().borders(Borders::ALL).title("Ações"))
            .render(chunks[2], frame.buffer_mut());
    }

    fn handle_input(&mut self, key: KeyEvent, app: &AppModel) -> Option<AppCommand> {
        let AppState::RepairSelect { candidate_idx, .. } = &app.state else {
            return None;
        };
        let kind = match key.code {
            KeyCode::Char('g') => RepairKind::Grub,
            KeyCode::Char('l') => RepairKind::Limine,
            KeyCode::Char('i') => RepairKind::Initramfs,
            KeyCode::Esc => return Some(AppCommand::BackToDiagnostic),
            _ => return None,
        };
        Some(AppCommand::BuildRepairPlan {
            candidate_idx: *candidate_idx,
            kind,
        })
    }
}

pub struct RepairProgressScreen;

impl Screen for RepairProgressScreen {
    fn render(&mut self, area: Rect, frame: &mut Frame, app: &AppModel) {
        let text = match &app.state {
            AppState::RepairProgress {
                current_step,
                total_steps,
                plan,
            } => format!(
                "Plano: {}\nEtapas: {current_step}/{total_steps}\n\
                 A transação validou as pré-condições e criou o backup. \
                 Nenhum comando será executado até a confirmação explícita.",
                plan.title
            ),
            _ => "Preparando a transação de reparo...".to_string(),
        };
        Paragraph::new(text)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title("Reparo transacional"),
            )
            .wrap(Wrap { trim: true })
            .render(area, frame.buffer_mut());
    }

    fn handle_input(&mut self, _key: KeyEvent, _app: &AppModel) -> Option<AppCommand> {
        None
    }
}

pub struct RepairResultScreen;

impl Screen for RepairResultScreen {
    fn render(&mut self, area: Rect, frame: &mut Frame, app: &AppModel) {
        let AppState::RepairValidation { result, validation } = &app.state else {
            Paragraph::new("Nenhum resultado de reparo disponível")
                .block(Block::default().borders(Borders::ALL).title("Resultado"))
                .render(area, frame.buffer_mut());
            return;
        };
        let mut lines = vec![
            Line::from(vec![
                Span::styled(
                    if result.success { "SUCESSO" } else { "FALHA" },
                    Style::default()
                        .fg(if result.success {
                            Color::Green
                        } else {
                            Color::Red
                        })
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw(format!(" — {}", result.message)),
            ]),
            Line::from(format!(
                "Caminhos no plano: {} | Comandos transacionais: {}",
                result.modified_paths.len(),
                result.command_results.len()
            )),
        ];
        if let Some(validation) = validation {
            lines.push(Line::from(format!(
                "Validação pós-reparo: {}",
                if validation.passed {
                    "aprovada"
                } else {
                    "falhou"
                }
            )));
            if let Some(reason) = &validation.rollback_reason {
                lines.push(Line::from(format!("Rollback: {reason}")));
            }
            for (path, reason) in &validation.failed_paths {
                lines.push(Line::from(format!("{} — {reason}", path.display())));
            }
            lines.extend(
                validation
                    .warnings
                    .iter()
                    .map(|warning| Line::from(format!("Aviso: {warning}"))),
            );
        } else {
            lines.push(Line::from("Validação pós-reparo em andamento..."));
        }
        lines.push(Line::from(
            "A validação não comprova boot real; confirme somente após reinicialização controlada.",
        ));
        Paragraph::new(lines)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title("Resultado do reparo"),
            )
            .wrap(Wrap { trim: true })
            .render(area, frame.buffer_mut());
    }

    fn handle_input(&mut self, key: KeyEvent, _app: &AppModel) -> Option<AppCommand> {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => Some(AppCommand::BackToDiagnostic),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::state::AppState;
    use crate::app::{AppCommand, AppModel};
    use crate::repair::RepairKind;

    fn make_app_with_repair_select() -> AppModel {
        let mut app = AppModel::default();
        app.state = AppState::RepairSelect {
            candidate_idx: 0,
            findings: Vec::new(),
        };
        app
    }

    #[test]
    fn test_repair_select_g_builds_grub_plan() {
        let app = make_app_with_repair_select();
        let mut screen = RepairSelectionScreen;

        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Char('g')), &app)
            .unwrap();
        assert!(matches!(
            command,
            AppCommand::BuildRepairPlan {
                candidate_idx: 0,
                kind: RepairKind::Grub
            }
        ));
    }

    #[test]
    fn test_repair_select_l_builds_limine_plan() {
        let app = make_app_with_repair_select();
        let mut screen = RepairSelectionScreen;

        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Char('l')), &app)
            .unwrap();
        assert!(matches!(
            command,
            AppCommand::BuildRepairPlan {
                candidate_idx: 0,
                kind: RepairKind::Limine
            }
        ));
    }

    #[test]
    fn test_repair_select_i_builds_initramfs_plan() {
        let app = make_app_with_repair_select();
        let mut screen = RepairSelectionScreen;

        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Char('i')), &app)
            .unwrap();
        assert!(matches!(
            command,
            AppCommand::BuildRepairPlan {
                candidate_idx: 0,
                kind: RepairKind::Initramfs
            }
        ));
    }

    #[test]
    fn test_repair_select_esc_returns_back_to_diagnostic() {
        let app = make_app_with_repair_select();
        let mut screen = RepairSelectionScreen;

        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Esc), &app)
            .unwrap();
        assert!(matches!(command, AppCommand::BackToDiagnostic));
    }

    #[test]
    fn test_repair_result_esc_returns_back_to_diagnostic() {
        let mut app = AppModel::default();
        app.state = AppState::RepairValidation {
            result: crate::repair::RepairResult {
                success: true,
                message: "test".to_string(),
                modified_paths: Vec::new(),
                created_paths: Vec::new(),
                command_results: Vec::new(),
            },
            validation: None,
        };
        let mut screen = RepairResultScreen;

        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Esc), &app)
            .unwrap();
        assert!(matches!(command, AppCommand::BackToDiagnostic));
    }

    #[test]
    fn test_repair_result_q_returns_back_to_diagnostic() {
        let mut app = AppModel::default();
        app.state = AppState::RepairValidation {
            result: crate::repair::RepairResult {
                success: true,
                message: "test".to_string(),
                modified_paths: Vec::new(),
                created_paths: Vec::new(),
                command_results: Vec::new(),
            },
            validation: None,
        };
        let mut screen = RepairResultScreen;

        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Char('q')), &app)
            .unwrap();
        assert!(matches!(command, AppCommand::BackToDiagnostic));
    }
}
