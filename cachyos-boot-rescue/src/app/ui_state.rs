//! Estado de UI de apresentação pertencente ao `App`, separado de `AppModel`
//! e do reducer.
//!
//! Apenas estado transitório de exibição (overlays) vive aqui; dados de
//! domínio permanecem em `AppModel` / `SharedData`. Esse arquivo existe
//! porque a camada de overlay (entrega 3 da Fase 1) precisa de estado que
//! persiste enquanto o overlay está ativo, mas não pertence ao modelo de
//! domínio nem deve passar pelo reducer.

use crate::app::AppCommand;

/// Estado de UI de apresentação.
#[derive(Debug, Default)]
pub struct UiState {
    /// Overlay ativo, se houver. Quando `Some`, apenas o overlay recebe
    /// input de teclado e é renderizado por cima da tela inferior.
    pub overlay: Option<Overlay>,
}

/// Overlay modal que bloqueia a tela inferior e recebe input prioritário.
#[derive(Debug, Clone)]
pub enum Overlay {
    /// Diálogo de confirmação com foco em Sim/Não.
    Confirmation {
        title: String,
        message: String,
        /// `true` quando "Sim" está focado, `false` quando "Não" está focado.
        focused_yes: bool,
        /// Comando executado quando o usuário confirma (Enter / Sim).
        confirm_command: AppCommand,
    },
}

impl Overlay {
    /// Cria um overlay de confirmação. O foco inicial está em "Não" por
    /// padrão (escolha mais segura para destrutivas).
    pub fn confirmation(
        title: impl Into<String>,
        message: impl Into<String>,
        confirm_command: AppCommand,
    ) -> Self {
        Self::Confirmation {
            title: title.into(),
            message: message.into(),
            focused_yes: false,
            confirm_command,
        }
    }

    /// Alterna o foco entre "Sim" e "Não".
    pub fn toggle_focus(&mut self) {
        let Overlay::Confirmation { focused_yes, .. } = self;
        *focused_yes = !*focused_yes;
    }

    /// Retorna `true` quando "Sim" está focado.
    pub fn focused_yes(&self) -> bool {
        matches!(
            self,
            Overlay::Confirmation {
                focused_yes: true,
                ..
            }
        )
    }

    /// Retorna uma referência ao comando de confirmação, se houver.
    pub fn confirm_command(&self) -> Option<&AppCommand> {
        match self {
            Overlay::Confirmation {
                confirm_command, ..
            } => Some(confirm_command),
        }
    }
}

/// Ação retornada pelo manipulador de input do overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayAction {
    /// Usuário confirmou (Enter com "Sim" focado).
    Confirm,
    /// Usuário cancelou (Esc ou "Não").
    Cancel,
}
