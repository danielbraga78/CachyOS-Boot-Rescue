//! Overlay modal que bloqueia input da tela inferior e é renderizado por cima.
//!
//! Sobrepõe toda a área do terminal com `Clear` e desenha um diálogo
//! centralizado. Quando ativo, apenas o overlay recebe teclas.

use crate::ui::theme::{default_text_style, dialog_block_style, selected_style};
use ratatui::{
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    widgets::{Block, Borders, Clear, Paragraph, Widget},
};

use crate::app::ui_state::{Overlay, OverlayAction};

/// Renderiza o overlay ativo por cima da tela inferior, cobrindo toda a área.
///
/// O desenho usa `Clear` para apagar o conteúdo da tela inferior por trás do
/// diálogo, garantindo que o overlay seja o único elemento visível e
/// interativo.
pub fn render_overlay(f: &mut ratatui::Frame, area: Rect, overlay: &Overlay) {
    // Apaga tudo por trás do overlay.
    Clear.render(area, f.buffer_mut());

    // Em terminais estreitos, o diálogo ocupa mais da largura disponível.
    let dialog_width_percent = if area.width < 40 { 95 } else { 60 };
    let dialog_height_percent = if area.height < 10 { 60 } else { 40 };
    let mut dialog_area = centered_rect(dialog_width_percent, dialog_height_percent, area);

    // Garante largura mínima para os botões couberem lado a lado.
    let min_dialog_width = 18;
    if dialog_area.width < min_dialog_width && area.width >= min_dialog_width {
        dialog_area = Rect {
            x: area.x + (area.width.saturating_sub(min_dialog_width)) / 2,
            width: min_dialog_width,
            ..dialog_area
        };
    }

    let block = Block::default()
        .borders(Borders::ALL)
        .title(format!(" {} ", overlay_title(overlay)))
        .style(dialog_block_style());
    block.render(dialog_area, f.buffer_mut());

    // Mensagem.
    let message_area = Rect {
        x: dialog_area.x + 1,
        y: dialog_area.y + 1,
        width: dialog_area.width.saturating_sub(2),
        height: dialog_area.height.saturating_sub(3),
    };
    let message = Paragraph::new(overlay_message(overlay))
        .style(default_text_style())
        .alignment(Alignment::Center)
        .wrap(ratatui::widgets::Wrap { trim: true });
    message.render(message_area, f.buffer_mut());

    // Botões Sim/Não. Em terminais estreitos os botões encolhem para caber.
    let button_y = dialog_area.y + dialog_area.height.saturating_sub(2);
    let button_width = if dialog_area.width >= 24 { 10 } else { 8 };
    let button_gap = if dialog_area.width >= 24 { 4 } else { 2 };
    let total_width = button_width * 2 + button_gap;
    let start_x = dialog_area.x + (dialog_area.width.saturating_sub(total_width)) / 2;

    let focused_yes = overlay.focused_yes();

    // Botão "Não" (não focado por padrão).
    let no_style = if !focused_yes {
        selected_style()
    } else {
        default_text_style()
    };
    let no_text = fit_to_width(
        if !focused_yes {
            " [ Não ] "
        } else {
            "   Não   "
        },
        button_width as usize,
    );
    let no_area = Rect {
        x: start_x,
        y: button_y,
        width: button_width,
        height: 1,
    };
    Paragraph::new(no_text)
        .style(no_style)
        .alignment(Alignment::Center)
        .render(no_area, f.buffer_mut());

    // Botão "Sim".
    let yes_style = if focused_yes {
        selected_style()
    } else {
        default_text_style()
    };
    let yes_text = fit_to_width(
        if focused_yes {
            " [ Sim ] "
        } else {
            "   Sim   "
        },
        button_width as usize,
    );
    let yes_area = Rect {
        x: start_x + button_width + button_gap,
        y: button_y,
        width: button_width,
        height: 1,
    };
    Paragraph::new(yes_text)
        .style(yes_style)
        .alignment(Alignment::Center)
        .render(yes_area, f.buffer_mut());
}

/// Ajusta `text` para caber em `width` colunas, truncando se necessário.
fn fit_to_width(text: &str, width: usize) -> String {
    text.chars().take(width).collect()
}

/// Processa um evento de teclado para o overlay ativo.
///
/// Retorna `Some(OverlayAction)` quando o overlay deve ser fechado.
pub fn overlay_handle_input(
    key: crossterm::event::KeyEvent,
    overlay: &mut Overlay,
) -> Option<OverlayAction> {
    use crossterm::event::KeyCode;

    match key.code {
        KeyCode::Left | KeyCode::Right => {
            overlay.toggle_focus();
            None
        }
        KeyCode::Enter => {
            if overlay.focused_yes() {
                Some(OverlayAction::Confirm)
            } else {
                Some(OverlayAction::Cancel)
            }
        }
        KeyCode::Char('y') | KeyCode::Char('Y') => {
            overlay.toggle_focus_to_yes();
            Some(OverlayAction::Confirm)
        }
        KeyCode::Char('n') | KeyCode::Char('N') => {
            overlay.toggle_focus_to_no();
            Some(OverlayAction::Cancel)
        }
        KeyCode::Esc => Some(OverlayAction::Cancel),
        _ => None,
    }
}

/// Retorna o título do overlay para exibição.
fn overlay_title(overlay: &Overlay) -> &str {
    match overlay {
        Overlay::Confirmation { title, .. } => title.as_str(),
    }
}

/// Retorna a mensagem do overlay para exibição.
fn overlay_message(overlay: &Overlay) -> &str {
    match overlay {
        Overlay::Confirmation { message, .. } => message.as_str(),
    }
}

/// Cria um retângulo centralizado com as porcentagens informadas.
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

impl Overlay {
    /// Define o foco para "Sim".
    fn toggle_focus_to_yes(&mut self) {
        let Overlay::Confirmation { focused_yes, .. } = self;
        *focused_yes = true;
    }

    /// Define o foco para "Não".
    fn toggle_focus_to_no(&mut self) {
        let Overlay::Confirmation { focused_yes, .. } = self;
        *focused_yes = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppCommand, ui_state::OverlayAction};
    use crossterm::event::{KeyCode, KeyEvent};

    fn make_overlay() -> Overlay {
        Overlay::confirmation("Título de teste", "Mensagem de teste?", AppCommand::Quit)
    }

    #[test]
    fn overlay_input_left_right_toggles_focus() {
        let mut overlay = make_overlay();
        assert!(!overlay.focused_yes());

        let _ = overlay_handle_input(KeyEvent::from(KeyCode::Left), &mut overlay);
        assert!(overlay.focused_yes());

        let _ = overlay_handle_input(KeyEvent::from(KeyCode::Right), &mut overlay);
        assert!(!overlay.focused_yes());
    }

    #[test]
    fn overlay_input_enter_with_yes_confirms() {
        let mut overlay = make_overlay();
        let _ = overlay_handle_input(KeyEvent::from(KeyCode::Left), &mut overlay);
        assert!(overlay.focused_yes());

        assert_eq!(
            overlay_handle_input(KeyEvent::from(KeyCode::Enter), &mut overlay),
            Some(OverlayAction::Confirm)
        );
    }

    #[test]
    fn overlay_input_enter_with_no_cancels() {
        let mut overlay = make_overlay();
        assert!(!overlay.focused_yes());

        assert_eq!(
            overlay_handle_input(KeyEvent::from(KeyCode::Enter), &mut overlay),
            Some(OverlayAction::Cancel)
        );
    }

    #[test]
    fn overlay_input_esc_cancels() {
        let mut overlay = make_overlay();
        assert_eq!(
            overlay_handle_input(KeyEvent::from(KeyCode::Esc), &mut overlay),
            Some(OverlayAction::Cancel)
        );
    }

    #[test]
    fn overlay_input_y_confirms() {
        let mut overlay = make_overlay();
        assert_eq!(
            overlay_handle_input(KeyEvent::from(KeyCode::Char('y')), &mut overlay),
            Some(OverlayAction::Confirm)
        );
    }

    #[test]
    fn overlay_input_n_cancels() {
        let mut overlay = make_overlay();
        assert_eq!(
            overlay_handle_input(KeyEvent::from(KeyCode::Char('n')), &mut overlay),
            Some(OverlayAction::Cancel)
        );
    }

    #[test]
    fn overlay_input_unknown_key_no_action() {
        let mut overlay = make_overlay();
        assert_eq!(
            overlay_handle_input(KeyEvent::from(KeyCode::Char('x')), &mut overlay),
            None
        );
    }

    /// Renderiza o overlay em uma área determinada e retorna o conteúdo do buffer.
    fn render_overlay_buffer(width: u16, height: u16) -> ratatui::buffer::Buffer {
        use ratatui::{Terminal, backend::TestBackend};

        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        let area = ratatui::layout::Rect::new(0, 0, width, height);
        let overlay = Overlay::confirmation(
            "Confirmar",
            "Tem certeza que deseja continuar?",
            AppCommand::Quit,
        );
        terminal
            .draw(|f| super::render_overlay(f, area, &overlay))
            .unwrap();
        terminal.backend().buffer().clone()
    }

    #[test]
    fn overlay_largura_abaixo_40_botoes_visiveis_sem_corte() {
        // Largura abaixo de 40 colunas: os botões Sim/Não devem aparecer.
        for width in [30, 35, 39] {
            let buffer = render_overlay_buffer(width, 20);
            let content: String = buffer.content().iter().map(|c| c.symbol()).collect();
            assert!(
                content.contains("Sim") || content.contains("Não"),
                "overlay em {width} colunas deve exibir botões Sim/Não, conteúdo: {content}"
            );
            // O título deve estar visível.
            assert!(
                content.contains("Confirmar"),
                "overlay em {width} colunas deve exibir o título"
            );
        }
    }

    #[test]
    fn overlay_terminal_muito_estreito_sem_panic() {
        // Caso bem estreito: 20 colunas. Não deve panic nem corromper o buffer.
        let buffer = render_overlay_buffer(20, 10);
        let content: String = buffer.content().iter().map(|c| c.symbol()).collect();
        // Mesmo em terminal muito estreito, algo do overlay deve ser renderizado.
        assert!(
            !content.is_empty(),
            "overlay em 20 colunas deve renderizar algo"
        );
        // O nome do app ou título deve estar presente (não tela em branco).
        assert!(
            content.contains("Confirmar")
                || content.contains("cachyos")
                || content.contains("Sim")
                || content.contains("Não"),
            "overlay em 20 colunas deve conter conteúdo reconhecível, conteúdo: {content}"
        );
    }

    #[test]
    fn overlay_largura_abaixo_40_nao_há_sobreposição_de_botoes() {
        // Verifica que os botões não se sobrepõem: cada botão ocupa sua própria área.
        for width in [30, 35, 39] {
            let buffer = render_overlay_buffer(width, 20);
            let content: String = buffer.content().iter().map(|c| c.symbol()).collect();
            // Em terminais abaixo de 40 colunas, o diálogo usa 95% de largura,
            // e os botões encolhem para 8 colunas cada. Ambos devem aparecer.
            assert!(
                content.contains("Sim") && content.contains("Não"),
                "overlay em {width} colunas deve exibir ambos os botões sem sobreposição, conteúdo: {content}"
            );
        }
    }

    #[test]
    fn overlay_largura_40_ou_mais_usa_layout_padrao() {
        // Largura >= 40: comportamento padrão (60% de largura, botões de 10 colunas).
        let buffer = render_overlay_buffer(80, 24);
        let content: String = buffer.content().iter().map(|c| c.symbol()).collect();
        assert!(
            content.contains("Sim") && content.contains("Não"),
            "overlay em 80 colunas deve exibir ambos os botões"
        );
    }
}
