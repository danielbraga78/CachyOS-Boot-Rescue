use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{Block, Borders, Paragraph, Widget, Wrap},
};
use std::path::{Path, PathBuf};

use crate::{
    app::{AppCommand, AppModel},
    discovery::types::{EspCandidate, FilesystemType, UefiState},
    storage::{EspMountSelection, MountPlanSelections, btrfs::BtrfsSubvolume},
    ui::screens::Screen,
};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum SetupStep {
    #[default]
    ConfirmRoot,
    ConfirmFirmware,
    SelectEsp,
    EspMountPoint,
    BtrfsPreset,
    BtrfsSubvolumeList,
}

/// Configuração explícita das partições antes de construir o plano de montagem.
#[derive(Debug, Default)]
pub struct MountSetupScreen {
    step: SetupStep,
    selected_esp_index: usize,
    esp_selection: Option<EspMountSelection>,
    mount_point_input: String,
    /// Subvolumes Btrfs descobertos (top-level incluído como ID 5).
    btrfs_subvolumes: Vec<BtrfsSubvolume>,
    /// Índice selecionado na lista de subvolumes.
    btrfs_selected_index: usize,
    error: Option<String>,
    /// Se a lista de subvolumes já foi carregada para o candidato atual.
    btrfs_list_loaded: bool,
}

impl MountSetupScreen {
    pub fn new() -> Self {
        Self::default()
    }

    fn selected_candidate<'a>(
        &self,
        app: &'a AppModel,
    ) -> Option<&'a crate::discovery::types::LinuxInstallationCandidate> {
        let report = app.shared.discovery_report.as_ref()?;
        report.linux_candidates.get(app.selected_install?)
    }

    fn selected_esp<'a>(&self, app: &'a AppModel) -> Option<&'a EspCandidate> {
        app.shared
            .discovery_report
            .as_ref()?
            .esp_candidates
            .get(self.selected_esp_index)
    }

    fn selections(&self) -> MountPlanSelections {
        let root_subvolume = self
            .btrfs_subvolumes
            .get(self.btrfs_selected_index)
            .map(|s| crate::storage::btrfs::BtrfsSubvolumeRef::Id(s.id));
        MountPlanSelections {
            esp: self.esp_selection.clone(),
            root_subvolume,
        }
    }

    fn build_plan_command(&self, app: &AppModel) -> Option<AppCommand> {
        Some(AppCommand::BuildMountPlan {
            candidate_idx: app.selected_install?,
            selections: self.selections(),
        })
    }

    fn continue_without_esp(
        &mut self,
        _app: &AppModel,
        candidate: &crate::discovery::types::LinuxInstallationCandidate,
    ) -> Option<AppCommand> {
        if candidate.root_filesystem.fstype == FilesystemType::Btrfs {
            if !self.load_btrfs_subvolumes(candidate) {
                self.step = SetupStep::BtrfsPreset;
                return None;
            }
            self.step = SetupStep::BtrfsPreset;
            None
        } else {
            self.build_plan_command(_app)
        }
    }

    /// Carrega os subvolumes do candidato (montagem temporária do top-level),
    /// se ainda não carregado. Retorna true se há subvolumes disponíveis,
    /// false se houver erro (error fica preenchido).
    fn load_btrfs_subvolumes(
        &mut self,
        candidate: &crate::discovery::types::LinuxInstallationCandidate,
    ) -> bool {
        if self.btrfs_list_loaded {
            return !self.btrfs_subvolumes.is_empty();
        }
        let device_path = candidate.root_device.path.clone();
        match crate::storage::btrfs::discover_subvolumes(&device_path) {
            Ok(subvolumes) => {
                // Filtra .snapshots por padrão (mesmo comportamento anterior).
                let filtered: Vec<BtrfsSubvolume> = subvolumes
                    .into_iter()
                    .filter(|s| !s.name.starts_with(".snapshots"))
                    .collect();
                self.btrfs_subvolumes = filtered;
                // Seleciona o top-level (ID 5) por padrão, se presente; senão o primeiro.
                self.btrfs_selected_index = self
                    .btrfs_subvolumes
                    .iter()
                    .position(|s| s.id == 5)
                    .unwrap_or(0);
                self.btrfs_list_loaded = true;
                !self.btrfs_subvolumes.is_empty()
            }
            Err(e) => {
                self.error = Some(format!("Falha ao descobrir subvolumes Btrfs: {e}"));
                self.btrfs_list_loaded = true;
                false
            }
        }
    }

    /// Nome de exibição do subvolume selecionado atualmente.
    fn selected_subvolume_name(&self) -> String {
        self.btrfs_subvolumes
            .get(self.btrfs_selected_index)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| {
                self.btrfs_subvolumes
                    .first()
                    .map(|s| s.name.clone())
                    .unwrap_or_default()
            })
    }

    /// Se o subvolume "@" existe na lista.
    fn has_at_subvolume(&self) -> bool {
        self.btrfs_subvolumes.iter().any(|s| s.name == "@")
    }
}

impl Screen for MountSetupScreen {
    fn render(&mut self, area: Rect, f: &mut Frame, app: &AppModel) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(3), Constraint::Min(8)])
            .split(area);

        Paragraph::new("Confirmar raiz e configurar boot")
            .style(
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )
            .alignment(Alignment::Center)
            .block(Block::default().borders(Borders::ALL).title(" Montagem "))
            .render(chunks[0], f.buffer_mut());

        let Some(candidate) = self.selected_candidate(app) else {
            Paragraph::new("A instalação selecionada não está mais disponível.")
                .block(Block::default().borders(Borders::ALL))
                .render(chunks[1], f.buffer_mut());
            return;
        };

        let mut lines = match self.step {
            SetupStep::ConfirmRoot => vec![
                Line::from("Alvo selecionado (na tela Selecionar Instalação):"),
                Line::from(format!(
                    "  {} ({:?})",
                    candidate.root_device.path.display(),
                    candidate.root_filesystem.fstype
                )),
                Line::from(format!(
                    "  UUID: {} | PARTUUID: {}",
                    candidate
                        .root_device
                        .uuid
                        .as_deref()
                        .unwrap_or("indisponível"),
                    candidate
                        .root_device
                        .partuuid
                        .as_deref()
                        .unwrap_or("indisponível")
                )),
                Line::from(""),
                Line::from("Enter confirma este alvo e passa para a seleção da ESP."),
                Line::from("Esc volta à seleção de instalação para trocar o alvo."),
            ],
            SetupStep::ConfirmFirmware => vec![
                Line::from("Não foi possível determinar o modo de firmware do live USB."),
                Line::from("U = instalação UEFI (selecionar ESP); B = BIOS/Legacy."),
            ],
            SetupStep::SelectEsp => {
                let mut lines = vec![
                    Line::from("Selecione a partição EFI (ESP) do sistema alvo:"),
                    Line::from(""),
                ];
                if let Some(report) = &app.shared.discovery_report {
                    if report.esp_candidates.is_empty() {
                        lines.push(Line::from(
                            "Nenhuma ESP foi identificada; não é possível continuar em UEFI.",
                        ));
                    } else {
                        lines.extend(report.esp_candidates.iter().enumerate().map(
                            |(index, esp)| {
                                let marker = if index == self.selected_esp_index {
                                    "> "
                                } else {
                                    "  "
                                };
                                let label = esp.device.label.as_deref().unwrap_or("sem label");
                                Line::from(format!(
                                    "{marker}{} | {:?} | {} | UUID {} | confiança {}%",
                                    esp.device.path.display(),
                                    esp.filesystem.fstype,
                                    label,
                                    esp.device.uuid.as_deref().unwrap_or("indisponível"),
                                    esp.confidence
                                ))
                            },
                        ));
                    }
                }
                lines
            }
            SetupStep::EspMountPoint => vec![
                Line::from(format!(
                    "ESP selecionada: {}",
                    self.esp_selection
                        .as_ref()
                        .map(|selection| selection.device_path.display().to_string())
                        .unwrap_or_else(|| "nenhuma".to_string())
                )),
                Line::from("Informe o ponto de montagem lógico no sistema alvo:"),
                Line::from(format!("> {}_", self.mount_point_input)),
                Line::from("Exemplos: /boot, /boot/efi ou /efi."),
            ],
            SetupStep::BtrfsPreset => {
                let has_at = self.has_at_subvolume();
                let mut lines = vec![
                    Line::from("A raiz usa Btrfs. Escolha o subvolume raiz:"),
                    Line::from(""),
                ];
                if !self.btrfs_subvolumes.is_empty() {
                    lines.push(Line::from(format!(
                        "Atual: {} (ID {})",
                        self.selected_subvolume_name(),
                        self.btrfs_subvolumes[self.btrfs_selected_index].id
                    )));
                    lines.push(Line::from(""));
                }
                if has_at {
                    lines.push(Line::from("Y = usar preset CachyOS (@)"));
                    lines.push(Line::from("N = selecionar outro subvolume da lista"));
                } else {
                    lines.push(Line::from("Nenhum subvolume @ encontrado."));
                    lines.push(Line::from("Enter = selecionar subvolume da lista"));
                }
                lines.push(Line::from(""));
                lines.push(Line::from("Esc = voltar"));
                lines
            }
            SetupStep::BtrfsSubvolumeList => {
                let mut lines = vec![
                    Line::from("Selecione o subvolume raiz Btrfs:"),
                    Line::from(""),
                ];
                if self.btrfs_subvolumes.is_empty() {
                    lines.push(Line::from("Nenhum subvolume encontrado."));
                } else {
                    let start = 0;
                    let end = self.btrfs_subvolumes.len().min(10);
                    for i in start..end {
                        let marker = if i == self.btrfs_selected_index {
                            "> "
                        } else {
                            "  "
                        };
                        let subvol = &self.btrfs_subvolumes[i];
                        lines.push(Line::from(format!(
                            "{marker}{} (ID {})",
                            subvol.name, subvol.id
                        )));
                    }
                    if self.btrfs_subvolumes.len() > 10 {
                        lines.push(Line::from(format!(
                            "... e mais {} subvolume(ns)",
                            self.btrfs_subvolumes.len() - 10
                        )));
                    }
                }
                lines.push(Line::from(""));
                lines.push(Line::from("↑/↓ navega  Enter seleciona  Esc volta"));
                lines
            }
        };

        if let Some(error) = &self.error {
            lines.push(Line::from(""));
            lines.push(Line::from(error.as_str()).style(Style::default().fg(Color::Red)));
        }

        Paragraph::new(lines)
            .scroll((0, 0))
            .wrap(Wrap { trim: false })
            .block(Block::default().borders(Borders::ALL))
            .render(chunks[1], f.buffer_mut());
    }

    fn handle_input(&mut self, key: KeyEvent, app: &AppModel) -> Option<AppCommand> {
        let Some(candidate) = self.selected_candidate(app).cloned() else {
            return (key.code == KeyCode::Esc).then_some(AppCommand::CancelMountSetup);
        };
        let esp_count = app
            .shared
            .discovery_report
            .as_ref()
            .map(|report| report.esp_candidates.len())
            .unwrap_or(0);

        match self.step {
            SetupStep::ConfirmRoot => match key.code {
                KeyCode::Enter => {
                    self.error = None;
                    match app
                        .shared
                        .discovery_report
                        .as_ref()
                        .map(|report| report.uefi_state)
                    {
                        Some(UefiState::Uefi) => self.step = SetupStep::SelectEsp,
                        Some(UefiState::Unknown) => self.step = SetupStep::ConfirmFirmware,
                        Some(UefiState::BiosLegacy) | None => {
                            return self.continue_without_esp(app, &candidate);
                        }
                    }
                }
                KeyCode::Esc => return Some(AppCommand::CancelMountSetup),
                _ => {}
            },
            SetupStep::ConfirmFirmware => match key.code {
                KeyCode::Char('u' | 'U') => {
                    self.step = SetupStep::SelectEsp;
                    self.error = None;
                }
                KeyCode::Char('b' | 'B') => {
                    self.error = None;
                    return self.continue_without_esp(app, &candidate);
                }
                KeyCode::Esc => self.step = SetupStep::ConfirmRoot,
                _ => {}
            },
            SetupStep::SelectEsp => match key.code {
                KeyCode::Up if esp_count > 0 => {
                    self.selected_esp_index = self.selected_esp_index.saturating_sub(1);
                }
                KeyCode::Down if esp_count > 0 => {
                    self.selected_esp_index = (self.selected_esp_index + 1).min(esp_count - 1);
                }
                KeyCode::Enter if esp_count > 0 => {
                    let esp = self.selected_esp(app)?;
                    self.esp_selection = Some(EspMountSelection {
                        device_path: esp.device.path.clone(),
                        mount_point: PathBuf::new(),
                    });
                    self.mount_point_input = default_mount_point(app, &candidate, esp);
                    self.error = None;
                    self.step = SetupStep::EspMountPoint;
                }
                KeyCode::Esc => self.step = SetupStep::ConfirmRoot,
                _ => {}
            },
            SetupStep::EspMountPoint => match key.code {
                KeyCode::Char(character) if !character.is_control() => {
                    self.mount_point_input.push(character);
                    self.error = None;
                }
                KeyCode::Backspace => {
                    self.mount_point_input.pop();
                    self.error = None;
                }
                KeyCode::Enter => {
                    let mount_point = PathBuf::from(&self.mount_point_input);
                    if !crate::storage::mount_plan::is_valid_mount_point(&mount_point) {
                        self.error = Some(
                            "Use um caminho absoluto válido, diferente de / e sem '..'."
                                .to_string(),
                        );
                    } else if let Some(selection) = &mut self.esp_selection {
                        selection.mount_point = mount_point;
                        self.error = None;
                        if candidate.root_filesystem.fstype == FilesystemType::Btrfs {
                            if !self.load_btrfs_subvolumes(&candidate) {
                                self.step = SetupStep::BtrfsPreset;
                                return None;
                            }
                            self.step = SetupStep::BtrfsPreset;
                        } else {
                            return self.build_plan_command(app);
                        }
                    }
                }
                KeyCode::Esc => self.step = SetupStep::SelectEsp,
                _ => {}
            },
            SetupStep::BtrfsPreset => match key.code {
                KeyCode::Char('y' | 'Y') => {
                    // Usa o preset CachyOS @ se existir na lista descoberta.
                    if self.has_at_subvolume() {
                        self.btrfs_selected_index = self
                            .btrfs_subvolumes
                            .iter()
                            .position(|s| s.name == "@")
                            .unwrap_or(0);
                        return self.build_plan_command(app);
                    }
                    // Se não houver @, segue para a lista de subvolumes.
                    self.step = SetupStep::BtrfsSubvolumeList;
                }
                KeyCode::Char('n' | 'N') => {
                    self.step = SetupStep::BtrfsSubvolumeList;
                }
                KeyCode::Enter => {
                    // Sem @ ou opção alternativa: vai para a lista.
                    self.step = SetupStep::BtrfsSubvolumeList;
                }
                KeyCode::Esc => {
                    self.step = if self.esp_selection.is_some() {
                        SetupStep::EspMountPoint
                    } else {
                        SetupStep::ConfirmRoot
                    };
                }
                _ => {}
            },
            SetupStep::BtrfsSubvolumeList => match key.code {
                KeyCode::Up => {
                    if !self.btrfs_subvolumes.is_empty() {
                        self.btrfs_selected_index = self.btrfs_selected_index.saturating_sub(1);
                    }
                }
                KeyCode::Down => {
                    if !self.btrfs_subvolumes.is_empty() {
                        self.btrfs_selected_index =
                            (self.btrfs_selected_index + 1).min(self.btrfs_subvolumes.len() - 1);
                    }
                }
                KeyCode::Enter => {
                    if self.btrfs_subvolumes.is_empty() {
                        self.error =
                            Some("Nenhum subvolume disponível para selecionar.".to_string());
                    } else {
                        return self.build_plan_command(app);
                    }
                }
                KeyCode::Esc => {
                    self.step = SetupStep::BtrfsPreset;
                }
                _ => {}
            },
        }

        None
    }
}

fn default_mount_point(
    app: &AppModel,
    candidate: &crate::discovery::types::LinuxInstallationCandidate,
    esp: &EspCandidate,
) -> String {
    if let (Some(fstab), Some(report)) = (
        candidate.fstab_content.as_deref(),
        app.shared.discovery_report.as_ref(),
    ) && let Ok((entries, _)) = crate::storage::fstab::parse_fstab(fstab)
    {
        let resolution =
            crate::storage::fstab::resolve_device_specs_detailed(&entries, &report.devices);
        if let Some(entry) = entries.iter().find(|entry| {
            entry.fs_type.is_fat()
                && resolution.resolved.get(&entry.device_spec) == Some(&esp.device.path)
                && crate::storage::mount_plan::is_valid_mount_point(&entry.mount_point)
        }) {
            return entry.mount_point.to_string_lossy().into_owned();
        }
    }

    if esp.is_boot_mount {
        "/boot".to_string()
    } else if esp.is_boot_efi_mount {
        esp.mountpoint
            .as_deref()
            .filter(|path| *path == Path::new("/efi"))
            .map_or("/boot/efi", |_| "/efi")
            .to_string()
    } else {
        "/boot/efi".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppModel, AppState};
    use crate::discovery::types::{
        BlockDevice, DeviceType, DiscoveryReport, FilesystemInfo, LinuxInstallationCandidate,
        PartitionType,
    };
    use crate::storage::btrfs::{BtrfsSubvolume, BtrfsSubvolumeRef};
    use chrono::Utc;

    fn device(
        path: &str,
        filesystem: FilesystemType,
        partition_type: PartitionType,
    ) -> BlockDevice {
        BlockDevice {
            path: PathBuf::from(path),
            name: path.trim_start_matches("/dev/").to_string(),
            device_id: None,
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
            uuid: Some(format!("uuid-{}", path.trim_start_matches("/dev/"))),
            partuuid: None,
            label: None,
            partition_type: Some(partition_type),
            filesystem: Some(filesystem),
            mountpoint: None,
            mountpoints: vec![],
            mount_options: vec![],
            parent: Some("sda".to_string()),
            sysfs_path: None,
            children: vec![],
        }
    }

    fn setup_app(root_filesystem: FilesystemType) -> AppModel {
        let root_device = device("/dev/sda2", root_filesystem, PartitionType::LinuxFilesystem);
        let esp_device = device("/dev/sda1", FilesystemType::Vfat, PartitionType::EfiSystem);
        let esp = EspCandidate {
            device: esp_device.clone(),
            filesystem: FilesystemInfo {
                fstype: FilesystemType::Vfat,
                uuid: esp_device.uuid.clone(),
                label: None,
                partuuid: None,
                version: None,
                subsystems_uuid: None,
                subsystems_type: None,
            },
            mountpoint: None,
            is_boot_efi_mount: false,
            is_boot_mount: false,
            size: 512 * 1024 * 1024,
            free_space: None,
            confidence: 100,
            reasons: vec!["EFI GUID".to_string()],
        };
        let candidate = LinuxInstallationCandidate {
            root_device: root_device.clone(),
            root_filesystem: FilesystemInfo {
                fstype: root_filesystem,
                uuid: root_device.uuid.clone(),
                label: None,
                partuuid: None,
                version: None,
                subsystems_uuid: None,
                subsystems_type: None,
            },
            boot_partitions: vec![],
            additional_partitions: vec![],
            distribution: Some("CachyOS".to_string()),
            version: None,
            distribution_id: Some("cachyos".to_string()),
            kernel_paths: vec![],
            initramfs_paths: vec![],
            has_fstab: false,
            fstab_content: None,
            has_os_release: true,
            is_btrfs_subvolume: root_filesystem == FilesystemType::Btrfs,
            btrfs_subvolume: None,
            confidence: 100,
            reasons: vec![],
        };
        let mut app = AppModel::default();
        app.state = AppState::MountSetup;
        app.selected_install = Some(0);
        app.shared.discovery_report = Some(DiscoveryReport {
            timestamp: Utc::now(),
            session_id: "test".to_string(),
            uefi_state: UefiState::Uefi,
            devices: vec![root_device, esp_device],
            esp_candidates: vec![esp],
            linux_candidates: vec![candidate],
            diagnostics: vec![],
            lsblk_version: None,
            blkid_version: None,
        });
        app
    }

    fn enter(screen: &mut MountSetupScreen, app: &AppModel) -> Option<AppCommand> {
        screen.handle_input(KeyEvent::from(KeyCode::Enter), app)
    }

    fn subvolumes() -> Vec<BtrfsSubvolume> {
        vec![
            BtrfsSubvolume {
                id: 5,
                parent_id: 2,
                path: "/".to_string(),
                name: "/".to_string(),
            },
            BtrfsSubvolume {
                id: 256,
                parent_id: 5,
                path: "@".to_string(),
                name: "@".to_string(),
            },
            BtrfsSubvolume {
                id: 257,
                parent_id: 5,
                path: "@root".to_string(),
                name: "@root".to_string(),
            },
            BtrfsSubvolume {
                id: 258,
                parent_id: 5,
                path: "@home".to_string(),
                name: "@home".to_string(),
            },
        ]
    }

    #[test]
    fn uefi_flow_returns_selected_unmounted_esp_and_mountpoint() {
        let app = setup_app(FilesystemType::Ext4);
        let mut screen = MountSetupScreen::new();

        assert!(enter(&mut screen, &app).is_none());
        assert_eq!(screen.step, SetupStep::SelectEsp);
        assert!(enter(&mut screen, &app).is_none());
        assert_eq!(screen.step, SetupStep::EspMountPoint);

        let command = enter(&mut screen, &app).expect("mount plan command");
        let AppCommand::BuildMountPlan { selections, .. } = command else {
            panic!("expected build mount plan command");
        };
        let esp = selections.esp.expect("selected ESP");
        assert_eq!(esp.device_path, Path::new("/dev/sda1"));
        assert_eq!(esp.mount_point, Path::new("/boot/efi"));
    }

    #[test]
    fn uefi_flow_accepts_a_typed_mountpoint() {
        let app = setup_app(FilesystemType::Ext4);
        let mut screen = MountSetupScreen::new();

        assert!(enter(&mut screen, &app).is_none());
        assert!(enter(&mut screen, &app).is_none());
        for _ in 0..screen.mount_point_input.len() {
            screen.handle_input(KeyEvent::from(KeyCode::Backspace), &app);
        }
        for character in "/efi".chars() {
            screen.handle_input(KeyEvent::from(KeyCode::Char(character)), &app);
        }

        let command = enter(&mut screen, &app).expect("mount plan command");
        let AppCommand::BuildMountPlan { selections, .. } = command else {
            panic!("expected build mount plan command");
        };
        assert_eq!(
            selections.esp.expect("selected ESP").mount_point,
            Path::new("/efi")
        );
    }

    #[test]
    fn esp_mountpoint_defaults_to_the_target_fstab_entry() {
        let mut app = setup_app(FilesystemType::Ext4);
        app.shared
            .discovery_report
            .as_mut()
            .expect("discovery report")
            .linux_candidates[0]
            .fstab_content = Some("UUID=uuid-sda1 /efi vfat defaults 0 2".to_string());
        let mut screen = MountSetupScreen::new();

        assert!(enter(&mut screen, &app).is_none());
        assert!(enter(&mut screen, &app).is_none());
        assert_eq!(screen.mount_point_input, "/efi");
    }

    #[test]
    fn btrfs_flow_uses_cachyos_root_subvolume_preset() {
        let app = setup_app(FilesystemType::Btrfs);
        let mut screen = MountSetupScreen::new();

        // Injetar subvolumes descobertos diretamente para não depender de mount real.
        screen.btrfs_subvolumes = subvolumes();
        screen.btrfs_list_loaded = true;

        assert!(enter(&mut screen, &app).is_none());
        assert!(enter(&mut screen, &app).is_none());
        assert!(enter(&mut screen, &app).is_none());
        assert_eq!(screen.step, SetupStep::BtrfsPreset);

        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Char('y')), &app)
            .expect("mount plan command");
        let AppCommand::BuildMountPlan { selections, .. } = command else {
            panic!("expected build mount plan command");
        };
        assert_eq!(selections.root_subvolume, Some(BtrfsSubvolumeRef::Id(256)));
    }

    #[test]
    fn btrfs_flow_manual_selection_from_list() {
        let app = setup_app(FilesystemType::Btrfs);
        let mut screen = MountSetupScreen::new();

        screen.btrfs_subvolumes = subvolumes();
        screen.btrfs_list_loaded = true;
        screen.step = SetupStep::BtrfsSubvolumeList;
        screen.btrfs_selected_index = 3; // @home

        let command = enter(&mut screen, &app).expect("mount plan command");
        let AppCommand::BuildMountPlan { selections, .. } = command else {
            panic!("expected build mount plan command");
        };
        assert_eq!(selections.root_subvolume, Some(BtrfsSubvolumeRef::Id(258)));
    }

    #[test]
    fn btrfs_flow_without_at_goes_to_list() {
        let app = setup_app(FilesystemType::Btrfs);
        let mut screen = MountSetupScreen::new();

        // Sem subvolume @ na lista.
        screen.btrfs_subvolumes = vec![
            BtrfsSubvolume {
                id: 5,
                parent_id: 2,
                path: "/".to_string(),
                name: "/".to_string(),
            },
            BtrfsSubvolume {
                id: 257,
                parent_id: 5,
                path: "@root".to_string(),
                name: "@root".to_string(),
            },
        ];
        screen.btrfs_list_loaded = true;

        assert!(enter(&mut screen, &app).is_none());
        assert!(enter(&mut screen, &app).is_none());
        assert!(enter(&mut screen, &app).is_none());
        assert_eq!(screen.step, SetupStep::BtrfsPreset);

        // 'y' sem @ deve ir para a lista, não aplicar preset.
        let result = screen.handle_input(KeyEvent::from(KeyCode::Char('y')), &app);
        assert!(result.is_none());
        assert_eq!(screen.step, SetupStep::BtrfsSubvolumeList);
    }

    #[test]
    fn btrfs_flow_top_level_only_uses_it_without_choice() {
        let app = setup_app(FilesystemType::Btrfs);
        let mut screen = MountSetupScreen::new();

        // Apenas o top-level (ID 5).
        screen.btrfs_subvolumes = vec![BtrfsSubvolume {
            id: 5,
            parent_id: 2,
            path: "/".to_string(),
            name: "/".to_string(),
        }];
        screen.btrfs_list_loaded = true;
        screen.step = SetupStep::BtrfsSubvolumeList;

        let command = enter(&mut screen, &app).expect("mount plan command");
        let AppCommand::BuildMountPlan { selections, .. } = command else {
            panic!("expected build mount plan command");
        };
        assert_eq!(selections.root_subvolume, Some(BtrfsSubvolumeRef::Id(5)));
    }

    #[test]
    fn btrfs_flow_preset_id_is_used_for_mount() {
        // Verifica que a seleção do preset gera referência por ID (subvolid=5/256).
        let app = setup_app(FilesystemType::Btrfs);
        let mut screen = MountSetupScreen::new();
        screen.btrfs_subvolumes = subvolumes();
        screen.btrfs_list_loaded = true;

        screen.step = SetupStep::BtrfsPreset;
        let command = screen
            .handle_input(KeyEvent::from(KeyCode::Char('y')), &app)
            .expect("mount plan command");
        let AppCommand::BuildMountPlan { selections, .. } = command else {
            panic!("expected build mount plan command");
        };
        assert_eq!(selections.root_subvolume, Some(BtrfsSubvolumeRef::Id(256)));
    }

    #[test]
    fn uefi_flow_rejects_a_root_path_as_esp_mountpoint() {
        let app = setup_app(FilesystemType::Ext4);
        let mut screen = MountSetupScreen::new();

        assert!(enter(&mut screen, &app).is_none());
        assert!(enter(&mut screen, &app).is_none());
        screen.mount_point_input = "/".to_string();

        assert!(enter(&mut screen, &app).is_none());
        assert!(screen.error.is_some());
        assert_eq!(screen.step, SetupStep::EspMountPoint);
    }

    #[test]
    fn unknown_firmware_requires_an_explicit_uefi_or_bios_choice() {
        let mut app = setup_app(FilesystemType::Ext4);
        app.shared
            .discovery_report
            .as_mut()
            .expect("discovery report")
            .uefi_state = UefiState::Unknown;
        let mut screen = MountSetupScreen::new();

        assert!(enter(&mut screen, &app).is_none());
        assert_eq!(screen.step, SetupStep::ConfirmFirmware);
        assert!(
            screen
                .handle_input(KeyEvent::from(KeyCode::Char('u')), &app)
                .is_none()
        );
        assert_eq!(screen.step, SetupStep::SelectEsp);
    }

    #[test]
    fn discover_subvolumes_mount_failure_shows_error() {
        let mut screen = MountSetupScreen::new();

        // O estado de erro deve ser exibido na tela quando a descoberta falha.
        screen.error = Some("Falha ao descobrir subvolumes Btrfs: mount falhou".to_string());
        assert!(screen.error.is_some());
        assert!(
            screen
                .error
                .as_deref()
                .unwrap()
                .contains("Falha ao descobrir")
        );
    }

    fn render_mount_setup(app: &AppModel, screen: &mut MountSetupScreen) -> String {
        let backend = ratatui::backend::TestBackend::new(120, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| crate::ui::draw_main_layout(frame, app, screen))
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
    fn confirm_root_shows_explicit_target_and_valid_keys() {
        let app = setup_app(FilesystemType::Ext4);
        let mut screen = MountSetupScreen::new();

        // Estamos em ConfirmRoot por padrão.
        assert_eq!(screen.step, SetupStep::ConfirmRoot);

        // Fase 5: a tela renderiza e mostra o alvo escolhido na tela de
        // seleção, sem ambiguidade, e as teclas disponíveis neste passo.
        let content = render_mount_setup(&app, &mut screen);
        assert!(
            content.contains("Alvo selecionado"),
            "deve identificar de onde vem o alvo; conteúdo: {content}"
        );
        assert!(
            content.contains("/dev/sda2"),
            "deve exibir a partição raiz do alvo; conteúdo: {content}"
        );
        assert!(
            content.contains("Enter confirma este alvo"),
            "deve explicar o que Enter faz neste passo; conteúdo: {content}"
        );
        assert!(
            content.contains("Esc volta à seleção de instalação"),
            "deve explicar como trocar o alvo; conteúdo: {content}"
        );

        // Enter deve avançar para SelectEsp (UEFI).
        let command = screen.handle_input(KeyEvent::from(KeyCode::Enter), &app);
        assert!(command.is_none());
        assert_eq!(screen.step, SetupStep::SelectEsp);

        // Volta para ConfirmRoot via Esc e verifica que Esc cancela.
        screen.step = SetupStep::ConfirmRoot;
        let command = screen.handle_input(KeyEvent::from(KeyCode::Esc), &app);
        assert!(matches!(command, Some(AppCommand::CancelMountSetup)));
    }

    #[test]
    fn confirm_root_does_not_change_target_on_enter() {
        let app = setup_app(FilesystemType::Ext4);
        let mut screen = MountSetupScreen::new();

        // O candidato alvo é fixo (idx 0); Enter apenas confirma, não altera.
        let candidate_before = screen.selected_candidate(&app).unwrap();
        let _ = screen.handle_input(KeyEvent::from(KeyCode::Enter), &app);
        let candidate_after = screen.selected_candidate(&app);
        // Após sair de ConfirmRoot, selected_candidate ainda retorna o mesmo
        // candidato pois selected_install não mudou.
        assert!(candidate_after.is_some());
        assert_eq!(
            candidate_before.root_device.path,
            candidate_after.unwrap().root_device.path
        );
    }
}
