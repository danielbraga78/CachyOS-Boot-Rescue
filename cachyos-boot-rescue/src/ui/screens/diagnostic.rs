//! Tela de diagnóstico de bootloader.

use crate::app::state::SharedData;
use crate::diagnostic::types::{DiagnosticReport, Finding, Severity};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Widget, Wrap},
};

/// Renderiza a tela de diagnóstico.
pub fn render_diagnostic(
    f: &mut Frame,
    area: Rect,
    shared: &SharedData,
    selected_finding: usize,
    details_open: bool,
    detail_scroll: u16,
) {
    let run = match &shared.diagnostic_report {
        Some(r) => r,
        None => {
            let msg = Paragraph::new("Nenhum diagnóstico executado")
                .block(Block::default().borders(Borders::ALL).title("Diagnóstico"))
                .alignment(Alignment::Center);
            f.render_widget(msg, area);
            return;
        }
    };

    let report = &run.report;

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // Header
            Constraint::Min(10),   // Summary
            Constraint::Length(3), // Divider
            Constraint::Min(5),    // Findings list
        ])
        .split(area);

    // Header
    render_header(f, chunks[0], report);

    // Summary
    render_summary(f, chunks[1], report);

    // Findings
    render_findings(f, chunks[3], report, selected_finding);

    // Fase 4: reparo indisponível — motivo e caminho de volta apresentados
    // inline, preservando o diagnóstico em curso.
    if let Some(reason) = &shared.repair_block_reason {
        let notice_chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(0), Constraint::Length(4)])
            .split(chunks[3]);
        let notice = Paragraph::new(format!("⚠ Reparo indisponível: {reason}"))
            .style(Style::default().fg(Color::Red))
            .wrap(Wrap { trim: false })
            .block(Block::default().borders(Borders::ALL).title(" Reparo "));
        f.render_widget(Clear, notice_chunks[1]);
        notice.render(notice_chunks[1], f.buffer_mut());
    }

    if details_open && let Some(finding) = report.findings.get(selected_finding) {
        render_finding_detail(f, area, finding, detail_scroll);
    }
}

fn render_header(f: &mut Frame, area: Rect, report: &DiagnosticReport) {
    let env = &report.environment;
    let firmware_str = match env.firmware_mode {
        crate::diagnostic::types::FirmwareMode::Uefi => "UEFI",
        crate::diagnostic::types::FirmwareMode::BiosLegacy => "BIOS Legacy",
        crate::diagnostic::types::FirmwareMode::Unknown => "Desconhecido",
    };

    let bootloader_str = match env.primary_bootloader {
        Some(crate::diagnostic::types::BootloaderType::Grub) => "GRUB",
        Some(crate::diagnostic::types::BootloaderType::Limine) => "Limine",
        Some(crate::diagnostic::types::BootloaderType::SystemdBoot) => "systemd-boot",
        Some(crate::diagnostic::types::BootloaderType::RefInd) => "RefInd",
        Some(crate::diagnostic::types::BootloaderType::WindowsBootManager) => {
            "Windows Boot Manager"
        }
        Some(crate::diagnostic::types::BootloaderType::Unknown) => "Desconhecido",
        None => "Não detectado",
    };

    let layout_str = match env.boot_layout {
        crate::diagnostic::types::BootLayout::SeparateBootEfi => "/boot separado, ESP em /boot/efi",
        crate::diagnostic::types::BootLayout::UnifiedBootOnEsp => "/boot na ESP (unificado)",
        crate::diagnostic::types::BootLayout::EfiAtEfiBootSeparate => "ESP em /efi, /boot separado",
        crate::diagnostic::types::BootLayout::BiosLegacySeparateBoot => {
            "BIOS Legacy, /boot separado"
        }
        crate::diagnostic::types::BootLayout::BiosLegacyBootOnRoot => "BIOS Legacy, /boot na raiz",
        crate::diagnostic::types::BootLayout::Unknown => "Desconhecido",
    };

    let distro = env.distribution.as_deref().unwrap_or("Desconhecida");
    let version = env.distribution_version.as_deref().unwrap_or("");

    let header = Paragraph::new(vec![
        Line::from(vec![
            Span::styled("Distro: ", Style::default().fg(Color::Cyan)),
            Span::raw(format!("{} {}", distro, version)),
            Span::raw("  |  "),
            Span::styled("Firmware: ", Style::default().fg(Color::Cyan)),
            Span::raw(firmware_str),
            Span::raw("  |  "),
            Span::styled("Bootloader: ", Style::default().fg(Color::Cyan)),
            Span::raw(bootloader_str),
        ]),
        Line::from(vec![
            Span::styled("Layout: ", Style::default().fg(Color::Cyan)),
            Span::raw(layout_str),
            Span::raw("  |  "),
            Span::styled("Kernels: ", Style::default().fg(Color::Cyan)),
            Span::raw(env.kernels.len().to_string()),
            Span::raw("  |  "),
            Span::styled("Initramfs: ", Style::default().fg(Color::Cyan)),
            Span::raw(env.initramfs.len().to_string()),
        ]),
        Line::from(vec![
            Span::styled("Duração: ", Style::default().fg(Color::Cyan)),
            Span::raw(format!("{}ms", report.duration_ms)),
            Span::raw("  |  "),
            Span::styled("Sessão: ", Style::default().fg(Color::Cyan)),
            Span::raw(&report.session_id[..8.min(report.session_id.len())]),
        ]),
    ])
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title("Diagnóstico de Bootloader"),
    )
    .alignment(Alignment::Left);

    f.render_widget(header, area);
}

fn render_summary(f: &mut Frame, area: Rect, report: &DiagnosticReport) {
    let summary = &report.summary;

    let critical_style = Style::default().fg(Color::Red).add_modifier(Modifier::BOLD);
    let error_style = Style::default().fg(Color::Red);
    let warning_style = Style::default().fg(Color::Yellow);
    let info_style = Style::default().fg(Color::Green);

    let lines = vec![
        Line::from(vec![
            Span::styled("Total: ", Style::default().fg(Color::Cyan)),
            Span::raw(summary.total.to_string()),
            Span::raw("  |  "),
            Span::styled("Críticos: ", critical_style),
            Span::raw(
                summary
                    .by_severity
                    .get(&Severity::Critical)
                    .copied()
                    .unwrap_or(0)
                    .to_string(),
            ),
            Span::raw("  |  "),
            Span::styled("Erros: ", error_style),
            Span::raw(
                summary
                    .by_severity
                    .get(&Severity::Error)
                    .copied()
                    .unwrap_or(0)
                    .to_string(),
            ),
            Span::raw("  |  "),
            Span::styled("Avisos: ", warning_style),
            Span::raw(
                summary
                    .by_severity
                    .get(&Severity::Warning)
                    .copied()
                    .unwrap_or(0)
                    .to_string(),
            ),
            Span::raw("  |  "),
            Span::styled("Info: ", info_style),
            Span::raw(
                summary
                    .by_severity
                    .get(&Severity::Info)
                    .copied()
                    .unwrap_or(0)
                    .to_string(),
            ),
        ]),
        Line::from(vec![
            Span::styled("Categorias: ", Style::default().fg(Color::Cyan)),
            Span::raw(format_categories(summary)),
        ]),
    ];

    let summary_widget = Paragraph::new(lines)
        .block(Block::default().borders(Borders::ALL).title("Resumo"))
        .wrap(Wrap { trim: true });

    f.render_widget(summary_widget, area);
}

fn format_categories(summary: &crate::diagnostic::types::DiagnosticSummary) -> String {
    let mut cats: Vec<String> = summary
        .by_category
        .iter()
        .map(|(cat, count)| format!("{:?}: {}", cat, count))
        .collect();
    cats.sort();
    cats.join(" | ")
}

fn render_findings(f: &mut Frame, area: Rect, report: &DiagnosticReport, selected_finding: usize) {
    let findings = &report.findings;

    if findings.is_empty() {
        let msg = Paragraph::new("Nenhum achado")
            .block(Block::default().borders(Borders::ALL).title("Achados"))
            .alignment(Alignment::Center);
        f.render_widget(msg, area);
        return;
    }

    // Cria itens para lista
    let items: Vec<ListItem> = findings
        .iter()
        .map(|finding| {
            let severity_color = match finding.severity {
                Severity::Critical => Color::Red,
                Severity::Error => Color::Red,
                Severity::Warning => Color::Yellow,
                Severity::Info => Color::Green,
            };

            let category_str = format!("{:?}", finding.id.category());
            let severity_str = format!("{:?}", finding.severity);

            ListItem::new(vec![
                Line::from(vec![
                    Span::styled(
                        finding.title.clone(),
                        Style::default().add_modifier(Modifier::BOLD),
                    ),
                    Span::raw("  "),
                    Span::styled(
                        format!("[{}]", severity_str),
                        Style::default()
                            .fg(severity_color)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::raw("  "),
                    Span::styled(
                        format!("[{}]", category_str),
                        Style::default().fg(Color::Cyan),
                    ),
                ]),
                Line::from(vec![Span::raw(finding.description.clone())]),
            ])
        })
        .collect();

    let list = List::new(items)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title("Achados (↑↓ selecionar • Enter detalhes • r opções de reparo)"),
        )
        .highlight_style(Style::default().add_modifier(Modifier::REVERSED));

    let mut list_state = ListState::default();
    list_state.select((selected_finding < findings.len()).then_some(selected_finding));
    f.render_stateful_widget(list, area, &mut list_state);
}

/// Renderiza detalhes de um achado específico em modal.
pub fn render_finding_detail(f: &mut Frame, area: Rect, finding: &Finding, detail_scroll: u16) {
    let popup_area = centered_rect(80, 80, area);
    f.render_widget(Clear, popup_area);

    let severity_color = match finding.severity {
        Severity::Critical => Color::Red,
        Severity::Error => Color::Red,
        Severity::Warning => Color::Yellow,
        Severity::Info => Color::Green,
    };

    let mut lines = vec![
        Line::from(vec![
            Span::styled("Achado: ", Style::default().fg(Color::Cyan)),
            Span::styled(
                finding.title.clone(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled("ID: ", Style::default().fg(Color::Cyan)),
            Span::styled(
                format!("{:?}", finding.id),
                Style::default().fg(Color::Cyan),
            ),
        ]),
        Line::from(vec![
            Span::styled("Severidade: ", Style::default().fg(Color::Cyan)),
            Span::styled(
                format!("{:?}", finding.severity),
                Style::default()
                    .fg(severity_color)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw("  "),
            Span::styled("Categoria: ", Style::default().fg(Color::Cyan)),
            Span::styled(
                format!("{:?}", finding.id.category()),
                Style::default().fg(Color::Cyan),
            ),
        ]),
        Line::from(vec![Span::raw(if finding.verified_in_chroot {
            "✓ Verificado no chroot"
        } else {
            "⚠ Apenas host"
        })]),
        Line::from(""),
        Line::from(Span::styled(
            "Descrição",
            Style::default().add_modifier(Modifier::BOLD),
        )),
    ];

    lines.extend(finding.description.lines().map(Line::from));
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Evidências",
        Style::default().add_modifier(Modifier::BOLD),
    )));

    if finding.evidence.is_empty() {
        lines.push(Line::from("Nenhuma evidência registrada"));
    } else {
        lines.extend(finding.evidence.iter().map(|evidence| {
            Line::from(format!(
                "• {}: {} (esperado: {:?}, observado: {:?})",
                evidence.kind, evidence.description, evidence.expected, evidence.observed
            ))
        }));
    }

    lines.push(Line::from(Span::styled(
        "Recomendações",
        Style::default().add_modifier(Modifier::BOLD),
    )));
    if finding.recommendations.is_empty() {
        lines.push(Line::from("Nenhuma recomendação"));
    } else {
        for recommendation in &finding.recommendations {
            lines.push(Line::from(format!(
                "• [{}] {} (Risco: {:?}, Mutável: {})",
                recommendation.id,
                recommendation.action,
                recommendation.risk,
                recommendation.is_mutating
            )));
            lines.push(Line::from(recommendation.description.clone()));
            lines.extend(
                recommendation
                    .prerequisites
                    .iter()
                    .map(|prerequisite| Line::from(format!("  Pré-requisito: {prerequisite}"))),
            );
        }
    }

    let mut context: Vec<_> = finding.context.iter().collect();
    context.sort_by_key(|(key, _)| *key);
    if !context.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "Contexto",
            Style::default().add_modifier(Modifier::BOLD),
        )));
        lines.extend(
            context
                .into_iter()
                .map(|(key, value)| Line::from(format!("{key}: {value}"))),
        );
    }

    let details = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title("Detalhes do achado • ↑/↓ ou PgUp/PgDn rolar • Esc voltar"),
        )
        .wrap(Wrap { trim: true })
        .scroll((detail_scroll, 0));
    f.render_widget(details, popup_area);
}

/// Helper para criar retângulo centralizado.
fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostic::types::*;
    use ratatui::{Terminal, backend::TestBackend};

    fn render_details(finding: &Finding, scroll: u16) -> String {
        let backend = TestBackend::new(80, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| {
                render_finding_detail(frame, frame.area(), finding, scroll);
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

    fn sample_diagnostic_run() -> DiagnosticRun {
        DiagnosticRun::new(DiagnosticReport {
            timestamp: chrono::Utc::now(),
            session_id: "diag-test".to_string(),
            environment: BootEnvironment {
                firmware_mode: FirmwareMode::Uefi,
                primary_bootloader: None,
                additional_bootloaders: Vec::new(),
                primary_esp: None,
                other_esps: Vec::new(),
                boot_layout: BootLayout::Unknown,
                kernels: Vec::new(),
                initramfs: Vec::new(),
                efi_boot_entries: Vec::new(),
                efi_boot_order: None,
                secure_boot: SecureBootState::Unknown,
                distribution: None,
                distribution_version: None,
            },
            findings: Vec::new(),
            summary: DiagnosticSummary::default(),
            duration_ms: 1,
            engine_version: "test".to_string(),
        })
    }

    fn render_screen_with_shared(shared: &SharedData) -> String {
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| {
                render_diagnostic(frame, frame.area(), shared, 0, false, 0);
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
    fn test_render_diagnostic_shows_repair_block_reason_with_path() {
        // Fase 4: 'r' sem chroot válido apresenta o requisito e o caminho
        // explícito de volta à montagem/reentrada, preservando o diagnóstico.
        let mut shared = SharedData::default();
        shared.diagnostic_report = Some(sample_diagnostic_run());
        shared.repair_block_reason = Some(
            "O reparo exige um chroot preparado sobre o alvo montado. Pressione Esc para \
             voltar à revisão do plano de montagem; lá, use 'c' para entrar no chroot."
                .to_string(),
        );

        let content = render_screen_with_shared(&shared);
        assert!(
            content.contains("Reparo indisponível"),
            "deve indicar que o reparo está indisponível; conteúdo: {content}"
        );
        assert!(
            content.contains("revisão do plano de montagem"),
            "deve apontar o caminho de volta à montagem/reentrada; conteúdo: {content}"
        );
    }

    #[test]
    fn test_render_diagnostic_omits_block_reason_when_none() {
        let mut shared = SharedData::default();
        shared.diagnostic_report = Some(sample_diagnostic_run());

        let content = render_screen_with_shared(&shared);
        assert!(
            !content.contains("Reparo indisponível"),
            "sem bloqueio, não deve exibir aviso de reparo indisponível"
        );
    }

    #[test]
    fn test_format_categories() {
        let mut summary = DiagnosticSummary::default();
        summary.by_category.insert(DiagnosticCategory::Grub, 2);
        summary.by_category.insert(DiagnosticCategory::EfiLayout, 1);
        let result = format_categories(&summary);
        assert!(result.contains("Grub"));
        assert!(result.contains("EfiLayout"));
    }

    #[test]
    fn test_finding_details_show_description_and_scroll_long_content() {
        let finding = Finding {
            id: DiagnosticId::GrubConfigMissing,
            severity: Severity::Critical,
            title: "Configuração GRUB ausente".into(),
            description: (0..20)
                .map(|index| format!("detalhe-{index}"))
                .collect::<Vec<_>>()
                .join("\n"),
            evidence: Vec::new(),
            recommendations: Vec::new(),
            verified_in_chroot: false,
            context: Default::default(),
        };

        let top = render_details(&finding, 0);
        let scrolled = render_details(&finding, 8);

        assert!(top.contains("Configuração GRUB ausente"));
        assert!(top.contains("detalhe-0"));
        assert!(scrolled.contains("detalhe-8"));
        assert!(!scrolled.contains("detalhe-0"));
    }
}
