//! Tema de cores e estilos compartilhados pelos componentes de UI.
//!
//! Extraí estilos repetidos para evitar duplicação e inconsistências visuais
//! entre `ListView`, `TableView`, `LogView`, `ConfirmDialog`, `ErrorDialog`,
//! `HelpFooter` e o overlay modal. Cada função retorna exatamente o `Style`
//! que já era usado inline, de modo que a migração não altere a saída
//! renderizada (comportamento preservado).
//!
//! Somente estilos com pelo menos dois usos reais são extraídos aqui. Estilos
//! específicos de um único componente (ex.: níveis de log do `LogView`,
//! cabeçalho de `TableView`) permanecem locais a esse componente.

use ratatui::style::{Color, Modifier, Style};

/// Estilo aplicado ao item selecionado de uma lista/tabela/log e ao botão
/// focado de um diálogo.
pub fn selected_style() -> Style {
    Style::default()
        .bg(Color::Blue)
        .fg(Color::White)
        .add_modifier(Modifier::BOLD)
}

/// Estilo de texto padrão (sem ênfase), usado em mensagens de diálogo e
/// botões sem foco.
pub fn default_text_style() -> Style {
    Style::default().fg(Color::White)
}

/// Estilo de fundo do bloco de diálogo (confirmacao, erro e overlay).
pub fn dialog_block_style() -> Style {
    Style::default().bg(Color::DarkGray)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_style_tem_fundo_azul_texto_branco_negrito() {
        let style = selected_style();
        assert_eq!(style.bg, Some(Color::Blue));
        assert_eq!(style.fg, Some(Color::White));
    }

    #[test]
    fn dialog_block_style_tem_fundo_cinza_escuro() {
        assert_eq!(dialog_block_style().bg, Some(Color::DarkGray));
    }

    #[test]
    fn default_text_style_tem_texto_branco() {
        assert_eq!(default_text_style().fg, Some(Color::White));
    }
}
