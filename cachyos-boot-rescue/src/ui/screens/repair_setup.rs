//! Wizard de configuração do reparo automático.
//!
//! Apresenta os valores detectados (raiz, ESP, ponto de montagem, bootloader)
//! como escolhas a confirmar, não como defaults silenciosos. O envio dessas
//! escolhas autoriza a execução automática somente para o alvo e a operação
//! dessa execução.

use crate::app::{AppCommand, AppModel};
use crate::diagnostic::types::BootloaderType;
use crate::repair::RepairChoices;
use crate::ui::screens::Screen;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Wrap},
};

/// Estado do wizard de configuração de reparo.
pub struct RepairSetupScreen {
    /// Índice do item atualmente selecionado (0-3: root, esp, mountpoint, bootloader).
    selected_item: usize,
    /// Se está no modo de edição para o item selecionado.
    editing: bool,
    /// Valor temporário durante edição.
    edit_buffer: String,
    /// Escolhas confirmadas pelo usuário.
    choices: Option<RepairChoices>,
    /// Candidato selecionado na descoberta.
    candidate_idx: usize,
    /// Se o usuário confirmou todas as escolhas.
    confirmed: bool,
}

impl RepairSetupScreen {
    pub fn new(candidate_idx: usize) -> Self {
        Self {
            selected_item: 0,
            editing: false,
            edit_buffer: String::new(),
            choices: None,
            candidate_idx,
            confirmed: false,
        }
    }

    /// Pré-preenche as escolhas com valores detectados.
    fn populate_from_detection(&mut self, app: &AppModel) {
        if self.choices.is_some() {
            return;
        }

        let Some(report) = &app.shared.diagnostic_report else {
            return;
        };
        let Some(discovery) = &app.shared.discovery_report else {
            return;
        };
        let Some(candidate) = discovery.linux_candidates.get(self.candidate_idx) else {
            return;
        };

        // Raiz detectada
        let root_device = candidate.root_device.path.clone();

        // ESP detectada (primeira partição de boot)
        let esp_device = candidate
            .boot_partitions
            .first()
            .map(|esp| esp.device.path.clone())
            .unwrap_or_else(|| root_device.clone());

        // Ponto de montagem da ESP detectado
        let esp_mountpoint = candidate
            .boot_partitions
            .first()
            .and_then(|esp| esp.mountpoint.clone())
            .unwrap_or_else(|| std::path::PathBuf::from("/boot/efi"));

        // Bootloader detectado
        let bootloader = report
            .report
            .environment
            .primary_bootloader
            .unwrap_or(BootloaderType::Grub);

        self.choices = Some(RepairChoices {
            root_device,
            esp_device,
            esp_mountpoint,
            bootloader,
            confirmed: false,
        });
    }

    fn handle_key(&mut self, key: KeyEvent, app: &AppModel) -> Option<AppCommand> {
        self.populate_from_detection(app);

        if self.editing {
            match key.code {
                KeyCode::Esc => {
                    self.editing = false;
                    self.edit_buffer.clear();
                }
                KeyCode::Enter => {
                    self.apply_edit();
                    self.editing = false;
                    self.edit_buffer.clear();
                }
                KeyCode::Backspace => {
                    self.edit_buffer.pop();
                }
                KeyCode::Char(c) => {
                    self.edit_buffer.push(c);
                }
                _ => {}
            }
            return None;
        }

        match key.code {
            KeyCode::Up => {
                self.selected_item = self.selected_item.saturating_sub(1);
            }
            KeyCode::Down => {
                self.selected_item = (self.selected_item + 1).min(3);
            }
            KeyCode::Enter => {
                self.start_edit();
            }
            KeyCode::Char('y') => {
                let Some(choices) = &mut self.choices else {
                    return None;
                };
                // Confirmar todas as escolhas e iniciar reparo automático
                choices.confirmed = true;
                self.confirmed = true;
                return Some(AppCommand::StartAutoRepair {
                    candidate_idx: self.candidate_idx,
                    choices: choices.clone(),
                });
            }
            KeyCode::Esc => {
                return Some(AppCommand::BackToDiagnostic);
            }
            _ => {}
        }

        None
    }

    fn start_edit(&mut self) {
        let Some(choices) = &self.choices else {
            return;
        };
        self.editing = true;
        // Pré-preenche o buffer com o valor atual para edição
        self.edit_buffer = match self.selected_item {
            0 => choices.root_device.display().to_string(),
            1 => choices.esp_device.display().to_string(),
            2 => choices.esp_mountpoint.display().to_string(),
            3 => format!("{:?}", choices.bootloader),
            _ => String::new(),
        };
    }

    fn apply_edit(&mut self) {
        let Some(choices) = &mut self.choices else {
            return;
        };
        let value = std::mem::take(&mut self.edit_buffer);
        match self.selected_item {
            0 => choices.root_device = std::path::PathBuf::from(value),
            1 => choices.esp_device = std::path::PathBuf::from(value),
            2 => choices.esp_mountpoint = std::path::PathBuf::from(value),
            3 => {
                choices.bootloader = match value.to_lowercase().as_str() {
                    "grub" => BootloaderType::Grub,
                    "limine" => BootloaderType::Limine,
                    "systemd-boot" | "systemd_boot" => BootloaderType::SystemdBoot,
                    "refind" => BootloaderType::RefInd,
                    "windows" => BootloaderType::WindowsBootManager,
                    _ => BootloaderType::Unknown,
                };
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_item(
        &self,
        f: &mut Frame,
        area: Rect,
        _index: usize,
        label: &str,
        value: &str,
        is_selected: bool,
        is_editing: bool,
    ) {
        let style = if is_editing {
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        } else if is_selected {
            Style::default().add_modifier(Modifier::REVERSED)
        } else {
            Style::default()
        };

        let content = if is_editing {
            format!("{} {value}_", label)
        } else {
            format!("{} {}", label, value)
        };

        let item = Paragraph::new(content)
            .style(style)
            .block(Block::default().borders(Borders::ALL))
            .wrap(Wrap { trim: true });
        f.render_widget(item, area);
    }
}

impl Screen for RepairSetupScreen {
    fn render(&mut self, area: Rect, f: &mut Frame, app: &AppModel) {
        self.populate_from_detection(app);

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(5), // Header
                Constraint::Min(12),   // Items (4 items)
                Constraint::Length(6), // Help/footer
            ])
            .split(area);

        // Header
        let header = Paragraph::new(vec![
            Line::from(Span::styled(
                "Configuração do Reparo Automático",
                Style::default().add_modifier(Modifier::BOLD),
            )),
            Line::from("Valores detectados abaixo. Pressione Enter para editar, 'y' para confirmar e iniciar."),
            Line::from("O envio destas escolhas autoriza a execução automática apenas para este alvo e operação."),
        ])
        .block(Block::default().borders(Borders::ALL).title(" Reparo Automático "))
        .wrap(Wrap { trim: true });
        f.render_widget(header, chunks[0]);

        // Items
        let Some(choices) = &self.choices else {
            let msg = Paragraph::new("Carregando escolhas detectadas...")
                .block(Block::default().borders(Borders::ALL).title(" Itens "))
                .alignment(Alignment::Center);
            f.render_widget(msg, chunks[1]);
            return;
        };

        let items_area = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3), // Root
                Constraint::Length(3), // ESP
                Constraint::Length(3), // Mountpoint
                Constraint::Length(3), // Bootloader
            ])
            .split(chunks[1]);

        let items_data = [
            ("Raiz:", choices.root_device.display().to_string()),
            ("ESP:", choices.esp_device.display().to_string()),
            (
                "Mountpoint ESP:",
                choices.esp_mountpoint.display().to_string(),
            ),
            ("Bootloader:", format!("{:?}", choices.bootloader)),
        ];

        for (i, (label, value)) in items_data.iter().enumerate() {
            self.render_item(
                f,
                items_area[i],
                i,
                label,
                value,
                i == self.selected_item && !self.editing,
                i == self.selected_item && self.editing,
            );
        }

        // Footer/Help
        let help_text = if self.editing {
            "Enter: confirmar edição • Esc: cancelar edição"
        } else {
            "↑/↓: navegar • Enter: editar • y: confirmar e iniciar reparo • Esc: voltar ao diagnóstico"
        };
        let footer = Paragraph::new(help_text)
            .alignment(Alignment::Center)
            .block(Block::default().borders(Borders::ALL).title(" Ações "))
            .wrap(Wrap { trim: true });
        f.render_widget(footer, chunks[2]);
    }

    fn handle_input(&mut self, key: KeyEvent, app: &AppModel) -> Option<AppCommand> {
        self.handle_key(key, app)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppCommand, AppModel};
    use crate::diagnostic::types::{
        BootEnvironment, BootLayout, BootloaderType, DiagnosticReport, DiagnosticRun,
        DiagnosticSummary, EspInfo, FirmwareMode, SecureBootState,
    };
    use crate::discovery::types::{
        BlockDevice, DeviceId, DeviceType, EspCandidate, FilesystemInfo, FilesystemType,
        LinuxInstallationCandidate,
    };
    use chrono::Utc;
    use std::path::PathBuf;

    fn make_app_with_repair_setup() -> AppModel {
        let mut app = AppModel::default();

        // Discovery report com candidato
        let root_device = BlockDevice {
            path: PathBuf::from("/dev/sda2"),
            name: "sda2".to_string(),
            device_id: Some(DeviceId::from_major_minor(8, 2)),
            device_type: DeviceType::Partition,
            size: Some(50 * 1024 * 1024 * 1024),
            sector_size: Some(512),
            logical_sector_size: Some(512),
            model: None,
            serial: None,
            vendor: None,
            rotation_rate: None,
            removable: Some(false),
            read_only: Some(false),
            partition_table: None,
            uuid: Some("root-uuid".to_string()),
            partuuid: Some("root-partuuid".to_string()),
            label: Some("root".to_string()),
            partition_type: None,
            filesystem: Some(FilesystemType::Ext4),
            mountpoint: Some(PathBuf::from("/")),
            mountpoints: vec![],
            mount_options: vec![],
            parent: Some("sda".to_string()),
            sysfs_path: None,
            children: vec![],
        };

        let esp_device = BlockDevice {
            path: PathBuf::from("/dev/sda1"),
            name: "sda1".to_string(),
            device_id: Some(DeviceId::from_major_minor(8, 1)),
            device_type: DeviceType::Partition,
            size: Some(512 * 1024 * 1024),
            sector_size: Some(512),
            logical_sector_size: Some(512),
            model: None,
            serial: None,
            vendor: None,
            rotation_rate: None,
            removable: Some(false),
            read_only: Some(false),
            partition_table: None,
            uuid: Some("esp-uuid".to_string()),
            partuuid: Some("esp-partuuid".to_string()),
            label: Some("EFI".to_string()),
            partition_type: None,
            filesystem: Some(FilesystemType::Vfat),
            mountpoint: Some(PathBuf::from("/boot/efi")),
            mountpoints: vec![PathBuf::from("/boot/efi")],
            mount_options: vec![],
            parent: Some("sda".to_string()),
            sysfs_path: None,
            children: vec![],
        };

        let candidate = LinuxInstallationCandidate {
            root_device: root_device.clone(),
            root_filesystem: FilesystemInfo {
                fstype: FilesystemType::Ext4,
                uuid: Some("root-uuid".to_string()),
                label: Some("root".to_string()),
                partuuid: Some("root-partuuid".to_string()),
                version: None,
                subsystems_uuid: None,
                subsystems_type: None,
            },
            boot_partitions: vec![EspCandidate {
                device: esp_device.clone(),
                filesystem: FilesystemInfo {
                    fstype: FilesystemType::Vfat,
                    uuid: Some("esp-uuid".to_string()),
                    label: Some("EFI".to_string()),
                    partuuid: Some("esp-partuuid".to_string()),
                    version: None,
                    subsystems_uuid: None,
                    subsystems_type: None,
                },
                mountpoint: Some(PathBuf::from("/boot/efi")),
                is_boot_efi_mount: true,
                is_boot_mount: false,
                size: 512 * 1024 * 1024,
                free_space: Some(256 * 1024 * 1024),
                confidence: 95,
                reasons: vec![],
            }],
            additional_partitions: vec![],
            distribution: Some("CachyOS".to_string()),
            version: Some("2026.11".to_string()),
            distribution_id: Some("cachyos".to_string()),
            kernel_paths: vec![],
            initramfs_paths: vec![],
            has_fstab: true,
            fstab_content: None,
            has_os_release: true,
            is_btrfs_subvolume: false,
            btrfs_subvolume: None,
            confidence: 95,
            reasons: vec![],
        };

        app.shared.discovery_report = Some(crate::discovery::types::DiscoveryReport {
            timestamp: Utc::now(),
            session_id: "test".to_string(),
            uefi_state: crate::discovery::types::UefiState::Uefi,
            devices: vec![],
            esp_candidates: vec![],
            linux_candidates: vec![candidate],
            diagnostics: vec![],
            lsblk_version: None,
            blkid_version: None,
        });

        app.shared.diagnostic_report = Some(DiagnosticRun::new(DiagnosticReport {
            timestamp: Utc::now(),
            session_id: "diag-test".to_string(),
            environment: BootEnvironment {
                firmware_mode: FirmwareMode::Uefi,
                primary_bootloader: Some(BootloaderType::Grub),
                additional_bootloaders: vec![],
                primary_esp: Some(EspInfo {
                    device_path: PathBuf::from("/dev/sda1"),
                    uuid: Some("esp-uuid".to_string()),
                    partuuid: Some("esp-partuuid".to_string()),
                    label: Some("EFI".to_string()),
                    mountpoint: Some(PathBuf::from("/boot/efi")),
                    size: 512 * 1024 * 1024,
                    free_space: Some(256 * 1024 * 1024),
                    confidence: 95,
                }),
                other_esps: vec![],
                boot_layout: BootLayout::SeparateBootEfi,
                kernels: vec![],
                initramfs: vec![],
                efi_boot_entries: vec![],
                efi_boot_order: None,
                secure_boot: SecureBootState::Disabled,
                distribution: Some("CachyOS".to_string()),
                distribution_version: Some("2026.11".to_string()),
            },
            findings: vec![],
            summary: DiagnosticSummary::default(),
            duration_ms: 1,
            engine_version: "test".to_string(),
        }));

        app
    }

    #[test]
    fn test_repair_setup_populates_from_detection() {
        let app = make_app_with_repair_setup();
        let mut screen = RepairSetupScreen::new(0);

        // Renderiza para disparar populate_from_detection
        let backend = ratatui::backend::TestBackend::new(80, 24);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| {
                screen.render(frame.area(), frame, &app);
            })
            .unwrap();

        assert!(screen.choices.is_some());
        let choices = screen.choices.as_ref().unwrap();
        assert_eq!(choices.root_device, PathBuf::from("/dev/sda2"));
        assert_eq!(choices.esp_device, PathBuf::from("/dev/sda1"));
        assert_eq!(choices.esp_mountpoint, PathBuf::from("/boot/efi"));
        assert_eq!(choices.bootloader, BootloaderType::Grub);
    }

    #[test]
    fn test_repair_setup_navigates_items() {
        let app = make_app_with_repair_setup();
        let mut screen = RepairSetupScreen::new(0);

        // Navega para baixo
        screen.handle_key(KeyEvent::from(KeyCode::Down), &app);
        assert_eq!(screen.selected_item, 1);

        screen.handle_key(KeyEvent::from(KeyCode::Down), &app);
        assert_eq!(screen.selected_item, 2);

        screen.handle_key(KeyEvent::from(KeyCode::Down), &app);
        assert_eq!(screen.selected_item, 3);

        // Navega para cima
        screen.handle_key(KeyEvent::from(KeyCode::Up), &app);
        assert_eq!(screen.selected_item, 2);
    }

    #[test]
    fn test_repair_setup_edits_item() {
        let app = make_app_with_repair_setup();
        let mut screen = RepairSetupScreen::new(0);

        // Popula escolhas
        let backend = ratatui::backend::TestBackend::new(80, 24);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| {
                screen.render(frame.area(), frame, &app);
            })
            .unwrap();

        // Inicia edição do primeiro item (raiz)
        screen.handle_key(KeyEvent::from(KeyCode::Enter), &app);
        assert!(screen.editing);

        // Limpa o buffer (simula seleção total + digitação)
        for _ in 0..10 {
            screen.handle_key(KeyEvent::from(KeyCode::Backspace), &app);
        }

        // Digita novo valor
        screen.handle_key(KeyEvent::from(KeyCode::Char('d')), &app);
        screen.handle_key(KeyEvent::from(KeyCode::Char('e')), &app);
        screen.handle_key(KeyEvent::from(KeyCode::Char('v')), &app);

        // Confirma edição
        screen.handle_key(KeyEvent::from(KeyCode::Enter), &app);
        assert!(!screen.editing);

        let choices = screen.choices.as_ref().unwrap();
        assert_eq!(choices.root_device, PathBuf::from("dev"));
    }

    #[test]
    fn test_repair_setup_confirms_and_starts_repair() {
        let app = make_app_with_repair_setup();
        let mut screen = RepairSetupScreen::new(0);

        // Popula escolhas
        let backend = ratatui::backend::TestBackend::new(80, 24);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| {
                screen.render(frame.area(), frame, &app);
            })
            .unwrap();

        // Confirma com 'y'
        let command = screen.handle_key(KeyEvent::from(KeyCode::Char('y')), &app);

        assert!(matches!(
            command,
            Some(AppCommand::StartAutoRepair {
                candidate_idx: 0,
                ..
            })
        ));
    }

    #[test]
    fn test_repair_setup_esc_returns_to_diagnostic() {
        let app = make_app_with_repair_setup();
        let mut screen = RepairSetupScreen::new(0);

        let backend = ratatui::backend::TestBackend::new(80, 24);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| {
                screen.render(frame.area(), frame, &app);
            })
            .unwrap();

        let command = screen.handle_key(KeyEvent::from(KeyCode::Esc), &app);
        assert!(matches!(command, Some(AppCommand::BackToDiagnostic)));
    }
}
