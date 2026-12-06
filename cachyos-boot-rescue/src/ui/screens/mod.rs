//! Screen implementations for the TUI.

pub mod chroot;
pub mod diagnostic;
pub mod discovery;
pub mod error;
pub mod install_select;
pub mod logs;
pub mod mount_progress;
pub mod mount_review;
pub mod mount_setup;
pub mod repair;
pub mod repair_setup;
pub mod transaction_review;
pub mod welcome;

pub use chroot::ChrootScreen;
pub use diagnostic::render_diagnostic;
pub use discovery::DiscoveryScreen;
pub use error::ErrorScreen;
pub use install_select::InstallSelectScreen;
pub use logs::LogsScreen;
pub use mount_progress::MountProgressScreen;
pub use mount_review::MountReviewScreen;
pub use mount_setup::MountSetupScreen;
pub use repair_setup::RepairSetupScreen;
pub use transaction_review::TransactionReviewScreen;
pub use welcome::WelcomeScreen;

use crate::app::{AppCommand, AppModel, AppState};
use crate::repair::RepairChoices;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{Frame, layout::Rect};

/// Trait for all screens.
pub trait Screen {
    fn render(&mut self, area: Rect, f: &mut Frame, app: &AppModel);
    fn handle_input(
        &mut self,
        key: crossterm::event::KeyEvent,
        app: &AppModel,
    ) -> Option<AppCommand>;
}

/// Tela de diagnóstico e navegação entre achados.
pub struct DiagnosticScreen {
    selected_finding: usize,
    details_open: bool,
    detail_scroll: u16,
}

impl DiagnosticScreen {
    pub fn new() -> Self {
        Self {
            selected_finding: 0,
            details_open: false,
            detail_scroll: 0,
        }
    }

    fn handle_key(
        &mut self,
        key: KeyEvent,
        finding_count: usize,
        selected_install: Option<usize>,
    ) -> Option<AppCommand> {
        if finding_count == 0 {
            self.selected_finding = 0;
            self.details_open = false;
            self.detail_scroll = 0;
        } else {
            self.selected_finding = self.selected_finding.min(finding_count - 1);
        }

        if self.details_open {
            match key.code {
                KeyCode::Esc | KeyCode::Enter => {
                    self.details_open = false;
                    self.detail_scroll = 0;
                }
                KeyCode::Up => self.detail_scroll = self.detail_scroll.saturating_sub(1),
                KeyCode::Down => self.detail_scroll = self.detail_scroll.saturating_add(1),
                KeyCode::PageUp => self.detail_scroll = self.detail_scroll.saturating_sub(8),
                KeyCode::PageDown => self.detail_scroll = self.detail_scroll.saturating_add(8),
                KeyCode::Home => self.detail_scroll = 0,
                KeyCode::Char('r') => {
                    return selected_install.map(|candidate_idx| AppCommand::StartAutoRepair {
                        candidate_idx,
                        choices: RepairChoices {
                            root_device: std::path::PathBuf::new(),
                            esp_device: std::path::PathBuf::new(),
                            esp_mountpoint: std::path::PathBuf::new(),
                            bootloader: crate::diagnostic::types::BootloaderType::Unknown,
                            confirmed: false,
                        },
                    });
                }
                _ => {}
            }
            return None;
        }

        match key.code {
            KeyCode::Up => {
                self.selected_finding = self.selected_finding.saturating_sub(1);
                self.detail_scroll = 0;
            }
            KeyCode::Down if finding_count > 0 => {
                self.selected_finding = (self.selected_finding + 1).min(finding_count - 1);
                self.detail_scroll = 0;
            }
            KeyCode::PageUp => {
                self.selected_finding = self.selected_finding.saturating_sub(5);
                self.detail_scroll = 0;
            }
            KeyCode::PageDown if finding_count > 0 => {
                self.selected_finding = (self.selected_finding + 5).min(finding_count - 1);
                self.detail_scroll = 0;
            }
            KeyCode::Home => {
                self.selected_finding = 0;
                self.detail_scroll = 0;
            }
            KeyCode::End if finding_count > 0 => {
                self.selected_finding = finding_count - 1;
                self.detail_scroll = 0;
            }
            KeyCode::Enter if finding_count > 0 => {
                self.details_open = true;
                self.detail_scroll = 0;
            }
            KeyCode::Char('r') => {
                return selected_install.map(|candidate_idx| AppCommand::StartAutoRepair {
                    candidate_idx,
                    choices: RepairChoices {
                        root_device: std::path::PathBuf::new(),
                        esp_device: std::path::PathBuf::new(),
                        esp_mountpoint: std::path::PathBuf::new(),
                        bootloader: crate::diagnostic::types::BootloaderType::Unknown,
                        confirmed: false,
                    },
                });
            }
            KeyCode::Char('e') => {
                return Some(AppCommand::ExportReport {
                    output_path: std::path::PathBuf::from(format!(
                        "diagnostic-report-{}.tar.gz",
                        chrono::Utc::now().format("%Y%m%d-%H%M%S")
                    )),
                });
            }
            KeyCode::Char('q') | KeyCode::Esc => return Some(AppCommand::LeaveChroot),
            _ => {}
        }

        None
    }
}

impl Screen for DiagnosticScreen {
    fn render(&mut self, area: Rect, f: &mut Frame, app: &AppModel) {
        let finding_count = app
            .shared
            .diagnostic_report
            .as_ref()
            .map(|run| run.report.findings.len())
            .unwrap_or(0);
        if finding_count == 0 {
            self.selected_finding = 0;
            self.details_open = false;
            self.detail_scroll = 0;
        } else {
            self.selected_finding = self.selected_finding.min(finding_count - 1);
        }
        diagnostic::render_diagnostic(
            f,
            area,
            &app.shared,
            self.selected_finding,
            self.details_open,
            self.detail_scroll,
        );
    }

    fn handle_input(
        &mut self,
        key: crossterm::event::KeyEvent,
        app: &AppModel,
    ) -> Option<AppCommand> {
        let finding_count = app
            .shared
            .diagnostic_report
            .as_ref()
            .map(|run| run.report.findings.len())
            .unwrap_or(0);
        self.handle_key(key, finding_count, app.selected_install)
    }
}

/// Cria a tela correta para o estado atual da aplicação.
pub fn screen_for_state(state: &AppState) -> Box<dyn Screen> {
    match state {
        AppState::Welcome => Box::new(welcome::WelcomeScreen::new()),
        AppState::Discovery => Box::new(discovery::DiscoveryScreen::new()),
        AppState::InstallSelect => Box::new(install_select::InstallSelectScreen::new()),
        AppState::MountSetup => Box::new(mount_setup::MountSetupScreen::new()),
        AppState::MountReview => Box::new(mount_review::MountReviewScreen::new()),
        AppState::TransactionReview { .. } => {
            Box::new(transaction_review::TransactionReviewScreen::default())
        }

        AppState::MountProgress { .. } => Box::new(mount_progress::MountProgressScreen::new()),
        AppState::ChrootActive => Box::new(chroot::ChrootScreen::new()),
        AppState::Diagnostic => Box::new(DiagnosticScreen::new()),
        AppState::RepairSetup { candidate_idx } => {
            Box::new(repair_setup::RepairSetupScreen::new(*candidate_idx))
        }
        AppState::LogsReport => Box::new(logs::LogsScreen::new()),
        AppState::Error { .. } => Box::new(error::ErrorScreen::new()),
        AppState::Quit => Box::new(welcome::WelcomeScreen::new()),
        AppState::RepairSelect { .. } => Box::new(repair::RepairSelectionScreen),
        AppState::RepairProgress { .. } => Box::new(repair::RepairProgressScreen),
        AppState::RepairValidation { .. } => Box::new(repair::RepairResultScreen),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_screen_navigates_findings_and_opens_details() {
        let mut screen = DiagnosticScreen::new();

        screen.handle_key(KeyEvent::from(KeyCode::Down), 3, Some(0));
        assert_eq!(screen.selected_finding, 1);

        screen.handle_key(KeyEvent::from(KeyCode::Enter), 3, Some(0));
        assert!(screen.details_open);

        screen.handle_key(KeyEvent::from(KeyCode::PageDown), 3, Some(0));
        assert_eq!(screen.detail_scroll, 8);

        screen.handle_key(KeyEvent::from(KeyCode::Esc), 3, Some(0));
        assert!(!screen.details_open);
        assert_eq!(screen.detail_scroll, 0);

        screen.handle_key(KeyEvent::from(KeyCode::Down), 3, Some(0));
        screen.handle_key(KeyEvent::from(KeyCode::Down), 3, Some(0));
        assert_eq!(screen.selected_finding, 2);
    }

    #[test]
    fn diagnostic_screen_repair_key_opens_auto_repair_flow() {
        let mut screen = DiagnosticScreen::new();

        assert!(matches!(
            screen.handle_key(KeyEvent::from(KeyCode::Char('r')), 1, Some(2)),
            Some(AppCommand::StartAutoRepair {
                candidate_idx: 2,
                ..
            })
        ));
        assert!(
            screen
                .handle_key(KeyEvent::from(KeyCode::Char('r')), 1, None)
                .is_none()
        );
    }

    #[test]
    fn diagnostic_screen_ignores_detail_open_without_findings() {
        let mut screen = DiagnosticScreen::new();
        screen.details_open = true;
        screen.selected_finding = 4;

        screen.handle_key(KeyEvent::from(KeyCode::Enter), 0, None);

        assert_eq!(screen.selected_finding, 0);
        assert!(!screen.details_open);
    }
}
