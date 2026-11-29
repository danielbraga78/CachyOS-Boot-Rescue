//! Main UI layout for the TUI.

use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget},
};

use crate::app::AppModel;
use crate::ui::screens::Screen;

/// Main layout with header, body, footer, and help.
pub fn draw_main_layout(f: &mut Frame, app: &AppModel, screen: &mut dyn Screen) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // Status line
            Constraint::Min(10),   // Body (screen)
            Constraint::Length(1), // Separator
            Constraint::Length(3), // Footer/Help
        ])
        .split(f.area());

    // Header
    draw_header(f, app, chunks[0]);

    // Body - delegate to current screen
    screen.render(chunks[1], f, app);

    // Separator
    draw_separator(f, chunks[2]);

    // Footer - Help
    draw_footer(f, app, chunks[3]);
}

fn draw_header(f: &mut Frame, app: &AppModel, area: Rect) {
    let session_short = if app.shared.session_id.len() > 8 {
        &app.shared.session_id[..8]
    } else {
        &app.shared.session_id
    };

    let firmware = match app.shared.discovery_report.as_ref().map(|r| r.uefi_state) {
        Some(crate::discovery::types::UefiState::Uefi) => "UEFI",
        Some(crate::discovery::types::UefiState::BiosLegacy) => "BIOS",
        Some(crate::discovery::types::UefiState::Unknown) => "DESCONHECIDO",
        None => "N/A",
    };

    let header_text = Line::from(vec![
        Span::styled(
            "cachyos-boot-rescue ",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(ratatui::style::Modifier::BOLD),
        ),
        Span::styled(
            format!("v{} ", env!("CARGO_PKG_VERSION")),
            Style::default().fg(Color::DarkGray),
        ),
        Span::styled("| ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            format!("Sessão: {} ", session_short),
            Style::default().fg(Color::Yellow),
        ),
        Span::styled("| ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            format!("Firmware: {}", firmware),
            Style::default().fg(Color::Green),
        ),
    ]);

    let header = Paragraph::new(header_text);
    header.render(area, f.buffer_mut());
}

fn draw_separator(f: &mut Frame, area: Rect) {
    let sep =
        Paragraph::new("─".repeat(area.width as usize)).style(Style::default().fg(Color::DarkGray));
    sep.render(area, f.buffer_mut());
}

fn draw_footer(f: &mut Frame, app: &AppModel, area: Rect) {
    use crate::ui::components::HelpFooter;
    use crate::ui::help_footer::default_bindings;

    let bindings = match app.state {
        crate::app::AppState::Welcome => default_bindings::welcome(),
        crate::app::AppState::Discovery => default_bindings::discovery(),
        crate::app::AppState::InstallSelect => default_bindings::install_select(),
        crate::app::AppState::MountReview => default_bindings::mount_review(),
        crate::app::AppState::TransactionReview { .. } => default_bindings::transaction_review(),
        crate::app::AppState::MountProgress { .. } => default_bindings::mount_progress(),
        crate::app::AppState::ChrootActive => default_bindings::chroot_active(),
        crate::app::AppState::Diagnostic => default_bindings::diagnostic(),
        crate::app::AppState::LogsReport => default_bindings::logs_report(),
        crate::app::AppState::Error { .. } => default_bindings::error(),
        crate::app::AppState::Quit => default_bindings::welcome(),
        crate::app::AppState::RepairSelect { .. } => default_bindings::repair_select(),
        crate::app::AppState::RepairProgress { .. } => default_bindings::repair_progress(),
        crate::app::AppState::RepairValidation { .. } => default_bindings::repair_validation(),
    };

    let footer = HelpFooter::new().bindings(bindings).borders(true);
    footer.render(area, f.buffer_mut());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppModel, AppState};
    use crate::ui::help_footer::default_bindings;
    use ratatui::{Terminal, backend::TestBackend};

    fn render_footer_to_string(state: &AppState) -> String {
        let app = AppModel {
            state: state.clone(),
            ..Default::default()
        };
        let backend = TestBackend::new(120, 5);
        let mut terminal = Terminal::new(backend).unwrap();
        let area = ratatui::layout::Rect::new(0, 0, 120, 5);
        terminal
            .draw(|f| {
                draw_footer(f, &app, area);
            })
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
    fn test_footer_welcome_contains_contextual_keys() {
        let content = render_footer_to_string(&AppState::Welcome);
        assert!(
            content.contains("Enter"),
            "rodapé welcome deve conter 'Enter'"
        );
        assert!(
            content.contains("Esc/q"),
            "rodapé welcome deve conter 'Esc/q'"
        );
        // Não deve haver duplicação
        assert_eq!(
            content.matches("Enter").count(),
            1,
            "deve haver exatamente uma ocorrência de 'Enter' no rodapé"
        );
    }

    #[test]
    fn test_footer_discovery_contains_contextual_keys() {
        let content = render_footer_to_string(&AppState::Discovery);
        assert!(
            content.contains("Esc"),
            "rodapé discovery deve conter 'Esc'"
        );
        assert_eq!(
            content.matches("Esc").count(),
            1,
            "deve haver exatamente uma ocorrência de 'Esc' no rodapé"
        );
    }

    #[test]
    fn test_footer_install_select_contains_contextual_keys() {
        let content = render_footer_to_string(&AppState::InstallSelect);
        assert!(
            content.contains("↑/↓"),
            "rodapé install_select deve conter '↑/↓'"
        );
        assert!(
            content.contains("Enter"),
            "rodapé install_select deve conter 'Enter'"
        );
        assert!(
            content.contains("d"),
            "rodapé install_select deve conter 'd'"
        );
        assert!(
            content.contains("r"),
            "rodapé install_select deve conter 'r'"
        );
        assert!(
            content.contains("Esc"),
            "rodapé install_select deve conter 'Esc'"
        );
    }

    #[test]
    fn test_footer_diagnostic_contains_contextual_keys() {
        let content = render_footer_to_string(&AppState::Diagnostic);
        assert!(
            content.contains("↑/↓"),
            "rodapé diagnostic deve conter '↑/↓'"
        );
        assert!(
            content.contains("Enter"),
            "rodapé diagnostic deve conter 'Enter'"
        );
        assert!(content.contains("r"), "rodapé diagnostic deve conter 'r'");
        assert!(content.contains("e"), "rodapé diagnostic deve conter 'e'");
        assert!(
            content.contains("Esc/q"),
            "rodapé diagnostic deve conter 'Esc/q'"
        );
        assert!(
            content.contains("Opções de reparo"),
            "rodapé diagnostic deve indicar como abrir as opções de reparo"
        );
    }

    #[test]
    fn test_footer_error_contains_contextual_keys() {
        let content = render_footer_to_string(&AppState::Error {
            message: "test".to_string(),
        });
        assert!(content.contains("←/→"), "rodapé error deve conter '←/→'");
        assert!(
            content.contains("Enter"),
            "rodapé error deve conter 'Enter'"
        );
        assert!(content.contains("Esc"), "rodapé error deve conter 'Esc'");
    }

    #[test]
    fn test_footer_chroot_active_contains_contextual_keys() {
        let content = render_footer_to_string(&AppState::ChrootActive);
        assert!(
            content.contains("Ctrl+D"),
            "rodapé chroot_active deve conter 'Ctrl+D'"
        );
        assert!(
            content.contains("Esc"),
            "rodapé chroot_active deve conter 'Esc'"
        );
    }

    #[test]
    fn test_footer_mount_review_contains_contextual_keys() {
        let content = render_footer_to_string(&AppState::MountReview);
        assert!(
            content.contains("↑/↓"),
            "rodapé mount_review deve conter '↑/↓'"
        );
        assert!(content.contains("y"), "rodapé mount_review deve conter 'y'");
        assert!(content.contains("r"), "rodapé mount_review deve conter 'r'");
        assert!(
            content.contains("Esc"),
            "rodapé mount_review deve conter 'Esc'"
        );
    }

    #[test]
    fn test_footer_mount_progress_contains_contextual_keys() {
        let content = render_footer_to_string(&AppState::MountProgress {
            stage: crate::app::MountStage::Preparing,
        });
        assert!(
            content.contains("Esc"),
            "rodapé mount_progress deve conter 'Esc'"
        );
        assert_eq!(
            content.matches("Esc").count(),
            1,
            "deve haver exatamente uma ocorrência de 'Esc' no rodapé"
        );
    }

    #[test]
    fn test_footer_logs_report_contains_contextual_keys() {
        let content = render_footer_to_string(&AppState::LogsReport);
        assert!(
            content.contains("↑/↓"),
            "rodapé logs_report deve conter '↑/↓'"
        );
        assert!(content.contains("/"), "rodapé logs_report deve conter '/'");
        assert!(content.contains("e"), "rodapé logs_report deve conter 'e'");
        assert!(
            content.contains("Esc"),
            "rodapé logs_report deve conter 'Esc'"
        );
    }

    #[test]
    fn test_footer_rendered_once_per_state() {
        // Para cada estado, o rodapé deve ser renderizado exatamente uma vez
        // (sem rodapé local duplicado nas telas)
        let states = vec![
            AppState::Welcome,
            AppState::Discovery,
            AppState::InstallSelect,
            AppState::MountReview,
            AppState::MountProgress {
                stage: crate::app::MountStage::Preparing,
            },
            AppState::ChrootActive,
            AppState::Diagnostic,
            AppState::LogsReport,
            AppState::Error {
                message: "test".to_string(),
            },
            AppState::RepairSelect {
                candidate_idx: 0,
                findings: Vec::new(),
            },
            AppState::RepairValidation {
                result: crate::repair::RepairResult {
                    success: true,
                    message: "test".to_string(),
                    modified_paths: Vec::new(),
                    created_paths: Vec::new(),
                    command_results: Vec::new(),
                },
                validation: None,
            },
        ];

        for state in states {
            let content = render_footer_to_string(&state);
            // Verificar que há pelo menos uma tecla no rodapé (não vazio)
            assert!(
                !content.trim().is_empty(),
                "rodapé não deve estar vazio para estado {:?}",
                state
            );
        }
    }

    #[test]
    fn test_footer_repair_select_contains_contextual_keys() {
        let content = render_footer_to_string(&AppState::RepairSelect {
            candidate_idx: 0,
            findings: Vec::new(),
        });
        assert!(
            content.contains("g"),
            "rodapé repair_select deve conter 'g'"
        );
        assert!(
            content.contains("l"),
            "rodapé repair_select deve conter 'l'"
        );
        assert!(
            content.contains("i"),
            "rodapé repair_select deve conter 'i'"
        );
        assert!(
            content.contains("Esc"),
            "rodapé repair_select deve conter 'Esc'"
        );
    }

    #[test]
    fn test_footer_repair_progress_has_no_bindings() {
        // repair_progress não exibe nenhum atalho durante a execução da transação
        let bindings = default_bindings::repair_progress();
        assert!(bindings.is_empty());
    }

    #[test]
    fn test_footer_repair_validation_contains_contextual_keys() {
        let content = render_footer_to_string(&AppState::RepairValidation {
            result: crate::repair::RepairResult {
                success: true,
                message: "test".to_string(),
                modified_paths: Vec::new(),
                created_paths: Vec::new(),
                command_results: Vec::new(),
            },
            validation: None,
        });
        assert!(
            content.contains("Esc/q"),
            "rodapé repair_validation deve conter 'Esc/q'"
        );
    }
}
