use crate::ui::theme::dialog_block_style;
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Widget},
};

/// Key binding for help footer.
#[derive(Debug, Clone)]
pub struct KeyBinding {
    pub key: String,
    pub description: String,
}

/// Help footer widget showing contextual key bindings.
#[derive(Debug, Default)]
pub struct HelpFooter {
    pub bindings: Vec<KeyBinding>,
    pub show_borders: bool,
}

impl HelpFooter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bindings(mut self, bindings: Vec<KeyBinding>) -> Self {
        self.bindings = bindings;
        self
    }

    pub fn add_binding(mut self, key: impl Into<String>, description: impl Into<String>) -> Self {
        self.bindings.push(KeyBinding {
            key: key.into(),
            description: description.into(),
        });
        self
    }

    pub fn borders(mut self, show: bool) -> Self {
        self.show_borders = show;
        self
    }
}

impl Widget for HelpFooter {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if self.bindings.is_empty() {
            return;
        }

        let line = Line::from(
            self.bindings
                .iter()
                .flat_map(|b| {
                    vec![
                        Span::styled(
                            &b.key,
                            Style::default()
                                .fg(Color::Yellow)
                                .add_modifier(ratatui::style::Modifier::BOLD),
                        ),
                        Span::raw(" "),
                        Span::styled(&b.description, Style::default().fg(Color::White)),
                        Span::raw("  "),
                    ]
                })
                .collect::<Vec<_>>(),
        );

        let mut paragraph = Paragraph::new(line)
            .style(dialog_block_style())
            .alignment(ratatui::layout::Alignment::Left);

        if self.show_borders {
            paragraph = paragraph.block(Block::default().borders(Borders::ALL));
        }

        paragraph.render(area, buf);
    }
}

/// Default key bindings for each screen.
pub mod default_bindings {
    use super::KeyBinding;

    pub fn welcome() -> Vec<KeyBinding> {
        vec![
            KeyBinding {
                key: "Enter".into(),
                description: "Iniciar descoberta".into(),
            },
            KeyBinding {
                key: "Esc/q".into(),
                description: "Sair".into(),
            },
        ]
    }

    pub fn discovery() -> Vec<KeyBinding> {
        vec![KeyBinding {
            key: "Esc".into(),
            description: "Cancelar".into(),
        }]
    }

    pub fn install_select() -> Vec<KeyBinding> {
        vec![
            KeyBinding {
                key: "↑/↓".into(),
                description: "Navegar".into(),
            },
            KeyBinding {
                key: "Enter".into(),
                description: "Selecionar p/ montagem".into(),
            },
            KeyBinding {
                key: "d".into(),
                description: "Diagnóstico bootloader".into(),
            },
            KeyBinding {
                key: "r".into(),
                description: "Refazer descoberta".into(),
            },
            KeyBinding {
                key: "Esc".into(),
                description: "Voltar".into(),
            },
        ]
    }

    pub fn mount_setup() -> Vec<KeyBinding> {
        vec![
            KeyBinding {
                key: "↑/↓".into(),
                description: "Selecionar ESP (UEFI)".into(),
            },
            KeyBinding {
                key: "Enter".into(),
                description: "Confirmar raiz e continuar".into(),
            },
            KeyBinding {
                key: "Y/N".into(),
                description: "Preset Btrfs".into(),
            },
            KeyBinding {
                key: "U/B".into(),
                description: "Firmware não detectado".into(),
            },
            KeyBinding {
                key: "Esc".into(),
                description: "Voltar para trocar alvo".into(),
            },
        ]
    }

    pub fn diagnostic() -> Vec<KeyBinding> {
        vec![
            KeyBinding {
                key: "↑/↓".into(),
                description: "Navegar achados".into(),
            },
            KeyBinding {
                key: "Enter".into(),
                description: "Ver detalhes".into(),
            },
            KeyBinding {
                key: "r".into(),
                description: "Opções de reparo".into(),
            },
            KeyBinding {
                key: "e".into(),
                description: "Exportar relatório".into(),
            },
            KeyBinding {
                key: "Esc/q".into(),
                description: "Voltar".into(),
            },
        ]
    }

    pub fn repair_setup() -> Vec<KeyBinding> {
        vec![
            KeyBinding {
                key: "↑/↓".into(),
                description: "Navegar itens".into(),
            },
            KeyBinding {
                key: "Enter".into(),
                description: "Editar valor".into(),
            },
            KeyBinding {
                key: "y".into(),
                description: "Confirmar e iniciar reparo".into(),
            },
            KeyBinding {
                key: "Esc".into(),
                description: "Voltar ao diagnóstico".into(),
            },
        ]
    }

    pub fn mount_review(chroot_reentry_available: bool) -> Vec<KeyBinding> {
        let mut bindings = vec![
            KeyBinding {
                key: "↑/↓".into(),
                description: "Navegar entradas".into(),
            },
            KeyBinding {
                key: "y".into(),
                description: "Confirmar montagem".into(),
            },
        ];
        // Fase 4: 'c' só é oferecido quando a reentrada está realmente
        // disponível (mesmo predicado da tecla).
        if chroot_reentry_available {
            bindings.push(KeyBinding {
                key: "c".into(),
                description: "Entrar no chroot (plano existente)".into(),
            });
        }
        bindings.push(KeyBinding {
            key: "r".into(),
            description: "Refazer descoberta".into(),
        });
        bindings.push(KeyBinding {
            key: "Esc".into(),
            description: "Voltar".into(),
        });
        bindings
    }

    pub fn transaction_review() -> Vec<KeyBinding> {
        vec![
            KeyBinding {
                key: "y".into(),
                description: "Confirmar plano".into(),
            },
            KeyBinding {
                key: "Esc".into(),
                description: "Cancelar".into(),
            },
        ]
    }

    pub fn mount_progress() -> Vec<KeyBinding> {
        vec![KeyBinding {
            key: "Esc".into(),
            description: "Cancelar".into(),
        }]
    }

    pub fn repair_select() -> Vec<KeyBinding> {
        vec![
            KeyBinding {
                key: "g".into(),
                description: "Reparar GRUB".into(),
            },
            KeyBinding {
                key: "l".into(),
                description: "Reparar Limine".into(),
            },
            KeyBinding {
                key: "i".into(),
                description: "Reparar initramfs".into(),
            },
            KeyBinding {
                key: "Esc".into(),
                description: "Voltar".into(),
            },
        ]
    }

    pub fn repair_progress() -> Vec<KeyBinding> {
        // Sem atalhos ativos durante a execução da transação de reparo
        vec![]
    }

    pub fn repair_validation() -> Vec<KeyBinding> {
        vec![KeyBinding {
            key: "Esc/q".into(),
            description: "Voltar ao diagnóstico".into(),
        }]
    }

    pub fn chroot_active() -> Vec<KeyBinding> {
        vec![KeyBinding {
            key: "Ctrl+D/Esc".into(),
            description: "Sair do chroot".into(),
        }]
    }

    pub fn logs_report() -> Vec<KeyBinding> {
        vec![
            KeyBinding {
                key: "↑/↓".into(),
                description: "Navegar logs".into(),
            },
            KeyBinding {
                key: "/".into(),
                description: "Filtrar".into(),
            },
            KeyBinding {
                key: "e".into(),
                description: "Exportar relatório".into(),
            },
            KeyBinding {
                key: "l".into(),
                description: "Salvar log interno no diretório atual".into(),
            },
            KeyBinding {
                key: "Esc".into(),
                description: "Voltar".into(),
            },
        ]
    }

    pub fn error() -> Vec<KeyBinding> {
        vec![
            KeyBinding {
                key: "←/→".into(),
                description: "Navegar botões".into(),
            },
            KeyBinding {
                key: "Enter".into(),
                description: "Confirmar".into(),
            },
            KeyBinding {
                key: "Esc".into(),
                description: "Voltar".into(),
            },
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend, layout::Rect, widgets::Widget};

    #[test]
    fn chroot_active_nao_duplica_descricao() {
        let bindings = default_bindings::chroot_active();
        assert_eq!(bindings.len(), 1, "deve haver exatamente uma binding");
        assert_eq!(bindings[0].key, "Ctrl+D/Esc");
        assert_eq!(bindings[0].description, "Sair do chroot");
    }

    #[test]
    fn chroot_footer_renderiza_sem_panic_em_terminal_estreito() {
        let bindings = default_bindings::chroot_active();
        let footer = HelpFooter::new().bindings(bindings);

        // Terminal estreito (50×12): não deve panic e deve mostrar a binding
        let backend = TestBackend::new(50, 12);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 50, 1);
                footer.render(area, frame.buffer_mut());
            })
            .unwrap();

        let content: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert!(
            content.contains("Sair do chroot"),
            "rodapé deve conter 'Sair do chroot' mesmo em terminal estreito"
        );
        assert_eq!(
            content.matches("Sair do chroot").count(),
            1,
            "apenas uma ocorrência da binding do chroot"
        );
    }
}
