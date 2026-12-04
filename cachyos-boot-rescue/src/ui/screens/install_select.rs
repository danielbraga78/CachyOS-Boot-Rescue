use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    prelude::StatefulWidget,
    style::{Color, Modifier, Style},
    widgets::{Block, Borders, Paragraph, Widget},
};

use crate::app::{AppCommand, AppModel};
use crate::diagnostic::runner::full_diagnostic_config;
use crate::ui::list_view::{ListView, ListViewState};
use crate::ui::screens::Screen;

/// Install selection screen.
#[derive(Debug, Default)]
pub struct InstallSelectScreen {
    list_state: ListViewState,
}

impl InstallSelectScreen {
    pub fn new() -> Self {
        Self::default()
    }

    /// Número de candidatos Linux reais (exclui a mensagem de lista vazia).
    fn candidate_count(app: &AppModel) -> usize {
        app.shared
            .discovery_report
            .as_ref()
            .map(|report| report.linux_candidates.len())
            .unwrap_or(0)
    }
}

impl Screen for InstallSelectScreen {
    fn render(&mut self, area: Rect, f: &mut Frame, app: &AppModel) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(3), Constraint::Min(10)])
            .split(area);

        // Title
        let title = Paragraph::new("Selecionar Instalação Linux")
            .style(
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )
            .alignment(Alignment::Center)
            .block(Block::default().borders(Borders::ALL).title(" Seleção "));
        title.render(chunks[0], f.buffer_mut());

        // Build list items from discovery report
        let mut items = Vec::new();
        let candidate_count = Self::candidate_count(app);
        if let Some(report) = &app.shared.discovery_report {
            for candidate in report.linux_candidates.iter() {
                let distro = candidate.distribution.as_deref().unwrap_or("Desconhecido");
                let version = candidate.version.as_deref().unwrap_or("");
                let device = candidate.root_device.path.display().to_string();
                let fs = format!("{:?}", candidate.root_filesystem.fstype);
                let confidence = candidate.confidence;

                let item = format!(
                    "{} {} | {} | {} | Conf: {}%",
                    distro, version, device, fs, confidence
                );
                items.push(item);
            }
        }

        if items.is_empty() {
            items.push("Nenhuma instalação Linux encontrada".to_string());
        }

        self.list_state.items = items;

        // Fonte de verdade: app.selected_install, validada contra os candidatos atuais.
        // Sobrevive a renderizações porque só muda via comando SelectInstall aplicado ao modelo.
        // Um índice fora do intervalo (ex: lista encolheu) resulta em nenhuma seleção.
        self.list_state.selected = app.selected_install.filter(|&idx| idx < candidate_count);

        let list_view = ListView::new()
            .title("Instalações Encontradas")
            .borders(true);
        list_view.render(chunks[1], f.buffer_mut(), &mut self.list_state);
    }

    fn handle_input(&mut self, key: KeyEvent, app: &AppModel) -> Option<AppCommand> {
        let candidate_count = Self::candidate_count(app);

        match key.code {
            KeyCode::Up if candidate_count > 0 => match app.selected_install {
                Some(idx) => Some(AppCommand::SelectInstall {
                    idx: idx.saturating_sub(1),
                }),
                None => Some(AppCommand::SelectInstall { idx: 0 }),
            },
            KeyCode::Down if candidate_count > 0 => match app.selected_install {
                Some(idx) => Some(AppCommand::SelectInstall {
                    idx: (idx + 1).min(candidate_count - 1),
                }),
                None => Some(AppCommand::SelectInstall { idx: 0 }),
            },
            KeyCode::Enter => self
                .list_state
                .selected
                .map(|idx| AppCommand::StartMountSetup { candidate_idx: idx }),
            KeyCode::Char('d') => self
                .list_state
                .selected
                .map(|idx| AppCommand::RunDiagnostic {
                    candidate_idx: idx,
                    config: full_diagnostic_config(None),
                }),
            KeyCode::Char('r') => Some(AppCommand::RunDiscovery),
            KeyCode::Esc => Some(AppCommand::BackToDiscovery),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppCommand, AppModel, AppState};
    use crate::discovery::types::{
        BlockDevice, DeviceType, DiscoveryReport, FilesystemInfo, FilesystemType,
        LinuxInstallationCandidate, UefiState,
    };
    use crate::ui::draw_main_layout;
    use chrono::Utc;
    use ratatui::{Terminal, backend::TestBackend};
    use std::path::PathBuf;

    fn make_block_device(path: &str) -> BlockDevice {
        BlockDevice {
            path: PathBuf::from(path),
            name: path.trim_start_matches('/').to_string(),
            device_id: None,
            device_type: DeviceType::Partition,
            size: None,
            sector_size: None,
            logical_sector_size: None,
            model: None,
            serial: None,
            vendor: None,
            rotation_rate: None,
            removable: None,
            read_only: None,
            partition_table: None,
            uuid: None,
            partuuid: None,
            label: None,
            partition_type: None,
            filesystem: None,
            mountpoint: None,
            mountpoints: vec![],
            mount_options: vec![],
            parent: None,
            sysfs_path: None,
            children: vec![],
        }
    }

    fn make_candidate(idx: usize) -> LinuxInstallationCandidate {
        LinuxInstallationCandidate {
            root_device: make_block_device(&format!("/dev/sda{}", idx)),
            root_filesystem: FilesystemInfo {
                fstype: FilesystemType::Ext4,
                uuid: None,
                label: None,
                partuuid: None,
                version: None,
                subsystems_uuid: None,
                subsystems_type: None,
            },
            boot_partitions: vec![],
            additional_partitions: vec![],
            distribution: Some("CachyOS".to_string()),
            version: Some("2026.11".to_string()),
            distribution_id: Some("cachyos".to_string()),
            kernel_paths: vec![],
            initramfs_paths: vec![],
            has_fstab: false,
            fstab_content: None,
            has_os_release: false,
            is_btrfs_subvolume: false,
            btrfs_subvolume: None,
            confidence: 50,
            reasons: vec!["test".to_string()],
        }
    }

    fn make_report(count: usize) -> DiscoveryReport {
        DiscoveryReport {
            timestamp: Utc::now(),
            session_id: "test".to_string(),
            uefi_state: UefiState::Uefi,
            devices: vec![],
            esp_candidates: vec![],
            linux_candidates: (0..count).map(make_candidate).collect(),
            diagnostics: vec![],
            lsblk_version: None,
            blkid_version: None,
        }
    }

    fn render_screen(app: &AppModel, screen: &mut InstallSelectScreen) {
        let backend = TestBackend::new(120, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| draw_main_layout(frame, app, screen))
            .unwrap();
    }

    #[test]
    fn shared_layout_renders_install_select_help_once_without_generic_header_label() {
        let backend = TestBackend::new(120, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = AppModel::default();
        app.state = AppState::InstallSelect;
        let mut screen = InstallSelectScreen::new();

        terminal
            .draw(|frame| draw_main_layout(frame, &app, &mut screen))
            .unwrap();

        let rendered = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<Vec<_>>()
            .join("");

        assert_eq!(rendered.matches("Navegar").count(), 1);
        assert!(!rendered.contains("Cabeçalho"));
    }

    #[test]
    fn test_install_select_navigation_survives_render_cycles() {
        let mut app = AppModel::default();
        app.shared.discovery_report = Some(make_report(3));
        app.state = AppState::InstallSelect;
        let mut screen = InstallSelectScreen::new();

        // Nada selecionado inicialmente.
        render_screen(&app, &mut screen);
        assert_eq!(screen.list_state.selected, None);

        // Down a partir de nada -> primeiro candidato (idx 0), aplicado ao modelo.
        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Down), &app)
            .unwrap();
        assert!(matches!(command, AppCommand::SelectInstall { idx: 0 }));
        app.selected_install = Some(0);

        // Render novamente: seleção persiste (idx 0).
        render_screen(&app, &mut screen);
        assert_eq!(screen.list_state.selected, Some(0));

        // Down -> segundo candidato (idx 1).
        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Down), &app)
            .unwrap();
        assert!(matches!(command, AppCommand::SelectInstall { idx: 1 }));
        app.selected_install = Some(1);

        // Render novamente: seleção persiste (idx 1) após novo ciclo.
        render_screen(&app, &mut screen);
        assert_eq!(screen.list_state.selected, Some(1));

        // Up -> primeiro candidato (idx 0).
        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Up), &app)
            .unwrap();
        assert!(matches!(command, AppCommand::SelectInstall { idx: 0 }));
        app.selected_install = Some(0);

        render_screen(&app, &mut screen);
        assert_eq!(screen.list_state.selected, Some(0));
    }

    #[test]
    fn test_install_select_enter_uses_selected_index() {
        let mut app = AppModel::default();
        app.shared.discovery_report = Some(make_report(3));
        app.selected_install = Some(1);
        app.state = AppState::InstallSelect;
        let mut screen = InstallSelectScreen::new();

        render_screen(&app, &mut screen);
        assert_eq!(screen.list_state.selected, Some(1));

        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Enter), &app)
            .unwrap();
        assert!(matches!(
            command,
            AppCommand::StartMountSetup { candidate_idx: 1 }
        ));
    }

    #[test]
    fn test_install_select_d_uses_selected_index() {
        let mut app = AppModel::default();
        app.shared.discovery_report = Some(make_report(3));
        app.selected_install = Some(2);
        app.state = AppState::InstallSelect;
        let mut screen = InstallSelectScreen::new();

        render_screen(&app, &mut screen);
        assert_eq!(screen.list_state.selected, Some(2));

        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Char('d')), &app)
            .unwrap();
        assert!(matches!(
            command,
            AppCommand::RunDiagnostic {
                candidate_idx: 2,
                ..
            }
        ));
    }

    #[test]
    fn test_install_select_empty_list_no_action() {
        let mut app = AppModel::default();
        app.state = AppState::InstallSelect;
        let mut screen = InstallSelectScreen::new();

        render_screen(&app, &mut screen);
        // Sem candidatos: nenhuma seleção válida.
        assert_eq!(screen.list_state.selected, None);

        assert!(
            screen
                .handle_input(KeyEvent::from(KeyCode::Enter), &app)
                .is_none()
        );
        assert!(
            screen
                .handle_input(KeyEvent::from(KeyCode::Char('d')), &app)
                .is_none()
        );
        assert!(
            screen
                .handle_input(KeyEvent::from(KeyCode::Down), &app)
                .is_none()
        );
        assert!(
            screen
                .handle_input(KeyEvent::from(KeyCode::Up), &app)
                .is_none()
        );
    }

    #[test]
    fn test_install_select_invalid_index_no_action() {
        let mut app = AppModel::default();
        app.shared.discovery_report = Some(make_report(2));
        app.selected_install = Some(999); // fora do intervalo dos candidatos
        app.state = AppState::InstallSelect;
        let mut screen = InstallSelectScreen::new();

        render_screen(&app, &mut screen);
        // Índice inválido vira nenhuma seleção.
        assert_eq!(screen.list_state.selected, None);

        assert!(
            screen
                .handle_input(KeyEvent::from(KeyCode::Enter), &app)
                .is_none()
        );
        assert!(
            screen
                .handle_input(KeyEvent::from(KeyCode::Char('d')), &app)
                .is_none()
        );
    }

    #[test]
    fn test_install_select_screen_renders_single_footer_with_contextual_keys() {
        let mut app = AppModel::default();
        app.shared.discovery_report = Some(make_report(3));
        app.state = AppState::InstallSelect;
        let mut screen = InstallSelectScreen::new();

        let backend = TestBackend::new(120, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| draw_main_layout(frame, &app, &mut screen))
            .unwrap();

        let rendered = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<Vec<_>>()
            .join("");

        // O rodapé global deve conter as teclas contextuais da tela de seleção
        assert!(rendered.contains("↑/↓"), "rodapé deve conter '↑/↓'");
        assert!(rendered.contains("Enter"), "rodapé deve conter 'Enter'");
        assert!(rendered.contains("d"), "rodapé deve conter 'd'");
        assert!(rendered.contains("r"), "rodapé deve conter 'r'");
        assert!(rendered.contains("Esc"), "rodapé deve conter 'Esc'");

        // Não deve haver rodapé duplicado
        assert_eq!(
            rendered.matches("↑/↓").count(),
            1,
            "deve haver exatamente um rodapé com '↑/↓'"
        );
    }

    #[test]
    fn test_install_select_esc_returns_back_to_discovery() {
        let mut app = AppModel::default();
        app.shared.discovery_report = Some(make_report(3));
        app.state = AppState::InstallSelect;
        let mut screen = InstallSelectScreen::new();

        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Esc), &app)
            .unwrap();
        assert!(matches!(command, AppCommand::BackToDiscovery));
    }
}
