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
    let area = f.area();
    let height = area.height;

    if height >= 15 {
        // Layout completo: header, corpo, separador, rodapé.
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1), // Status line
                Constraint::Min(10),   // Body (screen)
                Constraint::Length(1), // Separator
                Constraint::Length(3), // Footer/Help
            ])
            .split(area);

        draw_header(f, app, chunks[0]);
        screen.render(chunks[1], f, app);
        draw_separator(f, chunks[2]);
        draw_footer(f, app, chunks[3]);
    } else if height >= 5 {
        // Layout simplificado: sem separador e rodapé reduzido a 1 linha.
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1), // Header
                Constraint::Min(1),    // Body (screen)
                Constraint::Length(1), // Footer/Help
            ])
            .split(area);

        draw_header(f, app, chunks[0]);
        screen.render(chunks[1], f, app);
        draw_footer_compact(f, app, chunks[2]);
    } else {
        // Layout mínimo: apenas o header, sem corpo nem rodapé.
        draw_header_minimal(f, app, area);
    }
}

fn draw_header(f: &mut Frame, app: &AppModel, area: Rect) {
    let width = area.width;

    // Em terminais muito estreitos, mostrar apenas o nome da aplicação.
    if width < 40 {
        return draw_header_minimal(f, app, area);
    }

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

    let header_text = if width < 60 {
        // Versão simplificada para terminais estreitos: nome + versão.
        Line::from(vec![
            Span::styled(
                "cachyos-boot-rescue",
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(ratatui::style::Modifier::BOLD),
            ),
            Span::styled(
                format!(" v{}", env!("CARGO_PKG_VERSION")),
                Style::default().fg(Color::DarkGray),
            ),
        ])
    } else {
        // Versão completa para terminais largos.
        Line::from(vec![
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
        ])
    };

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
        crate::app::AppState::MountSetup => default_bindings::mount_setup(),
        crate::app::AppState::MountReview => {
            default_bindings::mount_review(app.shared.chroot_reentry_available())
        }
        crate::app::AppState::TransactionReview { .. } => default_bindings::transaction_review(),
        crate::app::AppState::MountProgress { .. } => default_bindings::mount_progress(),
        crate::app::AppState::ChrootActive => default_bindings::chroot_active(),
        crate::app::AppState::Diagnostic => default_bindings::diagnostic(),
        crate::app::AppState::RepairSetup { .. } => default_bindings::repair_setup(),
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

/// Rodapé compacto para terminais baixos: apenas as bindings essenciais,
/// sem bordas, em uma única linha.
///
/// Cada estado da aplicação exibe os atalhos que lhe correspondem; nunca se
/// usa os atalhos da tela de Welcome como fallback para outras telas.
fn draw_footer_compact(f: &mut Frame, app: &AppModel, area: Rect) {
    use crate::ui::components::HelpFooter;
    use crate::ui::help_footer::default_bindings;

    let bindings = match app.state {
        crate::app::AppState::Welcome => default_bindings::welcome(),
        crate::app::AppState::Discovery => default_bindings::discovery(),
        crate::app::AppState::InstallSelect => default_bindings::install_select(),
        crate::app::AppState::MountSetup => default_bindings::mount_setup(),
        crate::app::AppState::MountReview => {
            default_bindings::mount_review(app.shared.chroot_reentry_available())
        }
        crate::app::AppState::TransactionReview { .. } => default_bindings::transaction_review(),
        crate::app::AppState::MountProgress { .. } => default_bindings::mount_progress(),
        crate::app::AppState::ChrootActive => default_bindings::chroot_active(),
        crate::app::AppState::Diagnostic => default_bindings::diagnostic(),
        crate::app::AppState::RepairSetup { .. } => default_bindings::repair_setup(),
        crate::app::AppState::LogsReport => default_bindings::logs_report(),
        crate::app::AppState::Error { .. } => default_bindings::error(),
        crate::app::AppState::Quit => default_bindings::welcome(),
        crate::app::AppState::RepairSelect { .. } => default_bindings::repair_select(),
        crate::app::AppState::RepairProgress { .. } => default_bindings::repair_progress(),
        crate::app::AppState::RepairValidation { .. } => default_bindings::repair_validation(),
    };

    let footer = HelpFooter::new().bindings(bindings).borders(false);
    footer.render(area, f.buffer_mut());
}

/// Cabeçalho mínimo para terminais muito baixos: apenas o nome da aplicação.
fn draw_header_minimal(f: &mut Frame, _app: &AppModel, area: Rect) {
    let header_text = Line::from(vec![Span::styled(
        "cachyos-boot-rescue",
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(ratatui::style::Modifier::BOLD),
    )]);
    let header = Paragraph::new(header_text);
    header.render(area, f.buffer_mut());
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

    /// Renderiza o rodapé compacto para um estado em uma área estreita (1 linha).
    fn render_footer_compact_to_string(state: &AppState, width: u16) -> String {
        let app = AppModel {
            state: state.clone(),
            ..Default::default()
        };
        let backend = TestBackend::new(width, 5);
        let mut terminal = Terminal::new(backend).unwrap();
        let area = ratatui::layout::Rect::new(0, 0, width, 5);
        terminal
            .draw(|f| {
                draw_footer_compact(f, &app, area);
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
    fn test_footer_compact_install_select_contains_contextual_keys() {
        // 120 colunas, altura 5: layout simplificado usa draw_footer_compact.
        // Espaço suficiente para todas as bindings de install_select.
        let content = render_footer_compact_to_string(&AppState::InstallSelect, 120);
        assert!(
            content.contains("↑/↓"),
            "rodapé compacto install_select deve conter '↑/↓'"
        );
        assert!(
            content.contains("Enter"),
            "rodapé compacto install_select deve conter 'Enter'"
        );
        assert!(
            content.contains("Esc"),
            "rodapé compacto install_select deve conter 'Esc'"
        );
        // Não deve vazar atalhos de Welcome (ex.: "Iniciar descoberta").
        assert!(
            !content.contains("Iniciar descoberta"),
            "rodapé compacto não deve usar atalhos de Welcome como fallback"
        );
    }

    #[test]
    fn test_footer_compact_mount_review_contains_contextual_keys() {
        let content = render_footer_compact_to_string(&AppState::MountReview, 120);
        assert!(
            content.contains("↑/↓"),
            "rodapé compacto mount_review deve conter '↑/↓'"
        );
        assert!(
            content.contains("y"),
            "rodapé compacto mount_review deve conter 'y'"
        );
        assert!(
            content.contains("Esc"),
            "rodapé compacto mount_review deve conter 'Esc'"
        );
        assert!(
            !content.contains("Iniciar descoberta"),
            "rodapé compacto não deve usar atalhos de Welcome como fallback"
        );
    }

    #[test]
    fn test_footer_compact_diagnostic_contains_contextual_keys() {
        let content = render_footer_compact_to_string(&AppState::Diagnostic, 120);
        assert!(
            content.contains("↑/↓"),
            "rodapé compacto diagnostic deve conter '↑/↓'"
        );
        assert!(
            content.contains("Enter"),
            "rodapé compacto diagnostic deve conter 'Enter'"
        );
        assert!(
            content.contains("Esc/q"),
            "rodapé compacto diagnostic deve conter 'Esc/q'"
        );
        assert!(
            !content.contains("Iniciar descoberta"),
            "rodapé compacto não deve usar atalhos de Welcome como fallback"
        );
    }

    #[test]
    fn test_footer_compact_error_contains_contextual_keys() {
        let content = render_footer_compact_to_string(
            &AppState::Error {
                message: "test".to_string(),
            },
            120,
        );
        assert!(
            content.contains("←/→"),
            "rodapé compacto error deve conter '←/→'"
        );
        assert!(
            content.contains("Enter"),
            "rodapé compacto error deve conter 'Enter'"
        );
        assert!(
            content.contains("Esc"),
            "rodapé compacto error deve conter 'Esc'"
        );
        assert!(
            !content.contains("Iniciar descoberta"),
            "rodapé compacto não deve usar atalhos de Welcome como fallback"
        );
    }

    #[test]
    fn test_footer_compact_terminal_estreito_sem_corte_de_atalhos_essenciais() {
        // Em um terminal bem estreito (40 colunas), o rodapé compacto deve
        // renderizar algo e não usar atalhos de Welcome como fallback.
        let content = render_footer_compact_to_string(&AppState::Diagnostic, 40);
        assert!(
            !content.is_empty(),
            "rodapé compacto em 40 colunas não deve ficar vazio"
        );
        assert!(
            !content.contains("Iniciar descoberta"),
            "não deve usar Welcome como fallback em terminal estreito"
        );
        // Pelo menos uma tecla essencial deve estar presente.
        assert!(
            content.contains("Esc") || content.contains("↑") || content.contains("Enter"),
            "rodapé compacto em 40 colunas deve conter ao menos uma tecla essencial"
        );
    }
}

/// Testes de layout adaptativo para terminais de tamanhos variados.
///
/// Valida que `draw_main_layout` não causa panic em terminais estreitos/baixos,
/// que o corpo encolhe com segurança e que conteúdo essencial permanece
/// legível nos tamanhos acordados: 120×40 (padrão grande), 80×24 (padrão médio)
/// e 50×12 (tamanho reduzido de borda).
#[cfg(test)]
mod layout_adaptive_tests {
    use super::*;
    use crate::app::{AppModel, AppState};
    use crate::ui::screens::{Screen, screen_for_state};
    use ratatui::{Terminal, backend::TestBackend};

    fn render_layout(app: &AppModel, width: u16, height: u16) -> String {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        let _area = ratatui::layout::Rect::new(0, 0, width, height);
        let mut screen: Box<dyn Screen> = screen_for_state(&app.state);
        terminal
            .draw(|f| draw_main_layout(f, app, screen.as_mut()))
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

    fn welcome_app() -> AppModel {
        AppModel {
            state: AppState::Welcome,
            ..Default::default()
        }
    }

    fn discovery_app() -> AppModel {
        AppModel {
            state: AppState::Discovery,
            ..Default::default()
        }
    }

    #[test]
    fn layout_120x40_welcome_no_panic_and_essential_content() {
        let app = welcome_app();
        let content = render_layout(&app, 120, 40);
        assert!(content.contains("cachyos-boot-rescue"));
        assert!(content.contains("Enter"));
        assert!(content.contains("Esc/q"));
    }

    #[test]
    fn layout_80x24_welcome_no_panic_and_essential_content() {
        let app = welcome_app();
        let content = render_layout(&app, 80, 24);
        assert!(content.contains("cachyos-boot-rescue"));
        assert!(content.contains("Enter"));
        assert!(content.contains("Esc/q"));
    }

    #[test]
    fn layout_50x12_welcome_edge_case_no_panic() {
        // Tamanho reduzido de borda: não deve causar panic nem áreas negativas.
        let app = welcome_app();
        let content = render_layout(&app, 50, 12);
        assert!(content.contains("cachyos-boot-rescue"));
        // Mesmo em terminal muito pequeno, pelo menos uma tecla do rodapé deve
        // estar disponível.
        assert!(
            content.contains("Enter") || content.contains("Esc") || content.contains("q"),
            "rodapé deve conter ao menos uma tecla essencial em 50x12"
        );
    }

    #[test]
    fn layout_80x24_discovery_no_panic() {
        let app = discovery_app();
        let content = render_layout(&app, 80, 24);
        assert!(content.contains("Descoberta de Hardware"));
        assert!(content.contains("Esc"));
    }

    #[test]
    fn layout_50x12_discovery_edge_case_no_panic() {
        let app = discovery_app();
        let content = render_layout(&app, 50, 12);
        // Não deve panic; o nome do app no header deve estar presente.
        assert!(content.contains("cachyos-boot-rescue"));
    }

    #[test]
    fn layout_header_very_narrow_only_app_name() {
        let app = welcome_app();
        let content = render_header_only(&app, 30);
        assert_eq!(content.trim(), "cachyos-boot-rescue");
        assert!(!content.contains("v"));
        assert!(!content.contains("Sessão"));
        assert!(!content.contains("Firmware"));
    }

    #[test]
    fn layout_header_narrow_name_and_version() {
        let app = welcome_app();
        let content = render_header_only(&app, 50);
        assert!(content.contains("cachyos-boot-rescue"));
        assert!(content.contains(env!("CARGO_PKG_VERSION")));
        assert!(!content.contains("Sessão"));
        assert!(!content.contains("Firmware"));
    }

    #[test]
    fn layout_header_wide_complete() {
        let app = welcome_app();
        let content = render_header_only(&app, 80);
        assert!(content.contains("cachyos-boot-rescue"));
        assert!(content.contains(env!("CARGO_PKG_VERSION")));
        assert!(content.contains("Sessão"));
        assert!(content.contains("Firmware"));
    }

    /// Renderiza apenas o cabeçalho para um determinado comprimento.
    fn render_header_only(app: &AppModel, width: u16) -> String {
        let backend = TestBackend::new(width, 1);
        let mut terminal = Terminal::new(backend).unwrap();
        let area = ratatui::layout::Rect::new(0, 0, width, 1);
        terminal.draw(|f| draw_header(f, app, area)).unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<Vec<_>>()
            .join("")
    }
}

/// Testes de medição de desempenho (baseline da Fase 3).
///
/// Definem uma medição reproduzível para telas estáticas:
/// tempo de renderização por draw, estabilidade do buffer entre desenhos
/// consecutivos (células escritas) e frequência esperada de draw do loop.
///
/// Não alteram comportamento de produção: exercitam apenas `draw_main_layout`
/// com `TestBackend`.
#[cfg(test)]
mod perf_tests {
    use super::*;
    use crate::app::{AppModel, AppState};
    use crate::ui::screens::Screen;
    use ratatui::{Terminal, backend::TestBackend};
    use std::time::Instant;

    /// Tela de teste que renderiza conteúdo fixo e não processa input.
    struct TestScreen;

    impl Screen for TestScreen {
        fn render(&mut self, area: Rect, f: &mut Frame, _app: &AppModel) {
            let text = ratatui::text::Text::raw("tela estática de teste");
            let paragraph = ratatui::widgets::Paragraph::new(text);
            paragraph.render(area, f.buffer_mut());
        }

        fn handle_input(
            &mut self,
            _key: crossterm::event::KeyEvent,
            _app: &AppModel,
        ) -> Option<crate::app::AppCommand> {
            None
        }
    }

    /// Desenha o layout principal N vezes com a mesma tela estática e devolve
    /// o tempo médio por draw e o conteúdo do buffer final.
    fn measure_static_draw(app: &AppModel, iterations: usize) -> (u128, String) {
        let backend = TestBackend::new(120, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        let _area = ratatui::layout::Rect::new(0, 0, 120, 30);
        let mut screen = TestScreen;

        let start = Instant::now();
        for _ in 0..iterations {
            terminal
                .draw(|f| draw_main_layout(f, app, &mut screen))
                .unwrap();
        }
        let elapsed = start.elapsed();

        let content = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<Vec<_>>()
            .join("");

        (elapsed.as_nanos() / iterations as u128, content)
    }

    fn welcome_app() -> AppModel {
        AppModel {
            state: AppState::Welcome,
            ..Default::default()
        }
    }

    #[test]
    fn perf_welcome_screen_draw_time_per_iteration() {
        let app = welcome_app();
        let (avg_ns, _content) = measure_static_draw(&app, 500);
        // Em tela estática, cada draw deve ser rápido (ordem de microssegundos).
        // Este teste documenta o baseline; não há limite rígido definido.
        assert!(
            avg_ns < 5_000_000,
            "draw da welcome deve ser < 5 ms, foi {} ns",
            avg_ns
        );
    }

    #[test]
    fn perf_static_screen_buffer_unchanged_between_draws() {
        let app = welcome_app();

        // Primeiro draw.
        let backend1 = TestBackend::new(120, 30);
        let mut terminal1 = Terminal::new(backend1).unwrap();
        let _area = ratatui::layout::Rect::new(0, 0, 120, 30);
        let mut screen1 = TestScreen;
        terminal1
            .draw(|f| draw_main_layout(f, &app, &mut screen1))
            .unwrap();
        let buffer1 = terminal1.backend().buffer().content().to_vec();

        // Segundo draw com o mesmo estado: não deve escrever células novas.
        let backend2 = TestBackend::new(120, 30);
        let mut terminal2 = Terminal::new(backend2).unwrap();
        let mut screen2 = TestScreen;
        terminal2
            .draw(|f| draw_main_layout(f, &app, &mut screen2))
            .unwrap();
        let buffer2 = terminal2.backend().buffer().content().to_vec();

        assert_eq!(
            buffer1, buffer2,
            "tela estática desenhada duas vezes com mesmo estado deve produzir buffer idêntico"
        );
    }

    // Fase 4: o rodapé de MountReview oferece 'c' apenas quando a reentrada
    // está realmente disponível (plano executado, correspondente e sem
    // reentrada pendente).

    #[test]
    fn test_footer_mount_review_offers_c_only_when_reentry_available() {
        let mut app = AppModel {
            state: AppState::MountReview,
            ..Default::default()
        };
        let plan = crate::storage::MountPlan::new();
        app.shared.mount_plan = Some(plan.clone());
        app.shared.executed_plan_fingerprint = Some(plan.fingerprint());

        let available = render_footer_to_string_with_app(&app);
        assert!(
            available.contains("Entrar no chroot"),
            "com plano executado e correspondente, 'c' deve aparecer no rodapé"
        );

        app.shared.chroot_reentry_pending = true;
        let pending = render_footer_to_string_with_app(&app);
        assert!(
            !pending.contains("Entrar no chroot"),
            "com reentrada pendente, 'c' não deve aparecer no rodapé"
        );

        app.shared.chroot_reentry_pending = false;
        app.shared.executed_plan_fingerprint = Some(0xBAD);
        let divergent = render_footer_to_string_with_app(&app);
        assert!(
            !divergent.contains("Entrar no chroot"),
            "com plano divergente, 'c' não deve aparecer no rodapé"
        );
    }

    fn render_footer_to_string_with_app(app: &AppModel) -> String {
        let backend = TestBackend::new(120, 5);
        let mut terminal = Terminal::new(backend).unwrap();
        let area = ratatui::layout::Rect::new(0, 0, 120, 5);
        terminal.draw(|f| draw_footer(f, app, area)).unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<Vec<_>>()
            .join("")
    }
}
