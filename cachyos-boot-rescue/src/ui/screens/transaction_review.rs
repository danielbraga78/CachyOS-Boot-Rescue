use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    prelude::Widget,
    style::{Color, Modifier, Style},
    text::{Line, Span, Text},
    widgets::{
        Block, Borders, List, ListItem, ListState, Paragraph, Scrollbar, ScrollbarOrientation,
        ScrollbarState,
    },
};

use crate::app::{AppCommand, AppModel};
use crate::ui::screens::Screen;

#[derive(Debug, Default)]
pub struct TransactionReviewScreen {
    /// Scroll offset for the plan details list
    scroll_offset: usize,
    /// Whether the user has scrolled to the bottom (for confirmation gating)
    has_reached_bottom: bool,
    /// List state for keyboard navigation
    list_state: ListState,
}

impl TransactionReviewScreen {
    fn build_plan_items(plan: &crate::operations::backup::RepairPlan) -> Vec<ListItem<'_>> {
        let mut items = Vec::new();

        // Title section
        items.push(ListItem::new(Text::from(vec![
            Line::from(vec![
                Span::styled("Título: ", Style::default().add_modifier(Modifier::BOLD)),
                Span::raw(&plan.title),
            ]),
            Line::from(vec![
                Span::styled("Descrição: ", Style::default().add_modifier(Modifier::BOLD)),
                Span::raw(&plan.description),
            ]),
            Line::from(vec![
                Span::styled(
                    "ID do Plano: ",
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                Span::raw(&plan.plan_id),
            ]),
            Line::from(""),
        ])));

        // Global preconditions
        if !plan.global_preconditions.is_empty() {
            items.push(ListItem::new(Text::from(vec![Line::from(Span::styled(
                "Pré-condições Globais",
                Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
            ))])));
            for precond in &plan.global_preconditions {
                items.push(ListItem::new(Text::from(vec![Line::from(vec![
                    Span::styled("  • ", Style::default().fg(Color::DarkGray)),
                    Span::styled(
                        &precond.description,
                        Style::default().add_modifier(Modifier::BOLD),
                    ),
                ])])));
                for req in &precond.requirements {
                    items.push(ListItem::new(Text::from(vec![Line::from(vec![
                        Span::styled("      ", Style::default().fg(Color::DarkGray)),
                        Span::raw(format!("{req:?}")),
                    ])])));
                }
            }
            items.push(ListItem::new(Text::from(vec![Line::from("")])));
        }

        // Authorized roots
        if !plan.authorized_roots.is_empty() {
            items.push(ListItem::new(Text::from(vec![Line::from(Span::styled(
                "Raízes Autorizadas",
                Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
            ))])));
            for root in &plan.authorized_roots {
                items.push(ListItem::new(Text::from(vec![Line::from(vec![
                    Span::styled("  • ", Style::default().fg(Color::DarkGray)),
                    Span::raw(root.display().to_string()),
                ])])));
            }
            items.push(ListItem::new(Text::from(vec![Line::from("")])));
        }

        // Steps
        for (index, step) in plan.steps.iter().enumerate() {
            let risk_color = match step.risk_level {
                crate::operations::backup::RiskLevel::Low => Color::Green,
                crate::operations::backup::RiskLevel::Medium => Color::Yellow,
                crate::operations::backup::RiskLevel::High => Color::Red,
            };

            items.push(ListItem::new(Text::from(vec![
                Line::from(Span::styled(
                    format!("Etapa {}: {} [{:?}]", index + 1, step.id, step.risk_level),
                    Style::default().add_modifier(Modifier::BOLD).fg(risk_color),
                )),
                Line::from(vec![
                    Span::styled(
                        "  Descrição: ",
                        Style::default().add_modifier(Modifier::BOLD),
                    ),
                    Span::raw(&step.description),
                ]),
            ])));

            // Affected paths
            if !step.affected_paths.is_empty() {
                items.push(ListItem::new(Text::from(vec![Line::from(Span::styled(
                    "  Caminhos Afetados:",
                    Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
                ))])));
                for path in &step.affected_paths {
                    items.push(ListItem::new(Text::from(vec![Line::from(vec![
                        Span::styled("    • ", Style::default().fg(Color::DarkGray)),
                        Span::raw(path.display().to_string()),
                    ])])));
                }
            }

            // Commands - show executable and arguments separately
            if !step.commands.is_empty() {
                items.push(ListItem::new(Text::from(vec![Line::from(Span::styled(
                    "  Comandos:",
                    Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
                ))])));
                for cmd in &step.commands {
                    if !cmd.is_empty() {
                        items.push(ListItem::new(Text::from(vec![Line::from(vec![
                            Span::styled(
                                "    Executável: ",
                                Style::default().add_modifier(Modifier::BOLD),
                            ),
                            Span::raw(&cmd[0]),
                        ])])));
                        if cmd.len() > 1 {
                            for arg in &cmd[1..] {
                                items.push(ListItem::new(Text::from(vec![Line::from(vec![
                                    Span::styled(
                                        "      Argumento: ",
                                        Style::default()
                                            .add_modifier(Modifier::BOLD)
                                            .fg(Color::DarkGray),
                                    ),
                                    Span::raw(arg),
                                ])])));
                            }
                        } else {
                            items.push(ListItem::new(Text::from(vec![Line::from(vec![
                                Span::styled(
                                    "      (sem argumentos)",
                                    Style::default().fg(Color::DarkGray),
                                ),
                            ])])));
                        }
                    }
                }
            }

            // Precondition
            if let Some(precond) = &step.precondition {
                items.push(ListItem::new(Text::from(vec![
                    Line::from(Span::styled(
                        "  Pré-condição:",
                        Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
                    )),
                    Line::from(vec![
                        Span::styled("    ", Style::default().fg(Color::DarkGray)),
                        Span::styled(
                            &precond.description,
                            Style::default().add_modifier(Modifier::BOLD),
                        ),
                    ]),
                ])));
                for req in &precond.requirements {
                    items.push(ListItem::new(Text::from(vec![Line::from(vec![
                        Span::styled("      ", Style::default().fg(Color::DarkGray)),
                        Span::raw(format!("{req:?}")),
                    ])])));
                }
            }

            // Validation
            if let Some(validation) = &step.validation {
                items.push(ListItem::new(Text::from(vec![
                    Line::from(Span::styled(
                        "  Validação Posterior:",
                        Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
                    )),
                    Line::from(vec![
                        Span::styled("    ", Style::default().fg(Color::DarkGray)),
                        Span::styled(
                            &validation.description,
                            Style::default().add_modifier(Modifier::BOLD),
                        ),
                    ]),
                ])));
                for req in &validation.requirements {
                    items.push(ListItem::new(Text::from(vec![Line::from(vec![
                        Span::styled("      ", Style::default().fg(Color::DarkGray)),
                        Span::raw(format!("{req:?}")),
                    ])])));
                }
            }

            // Rollback
            if let Some(rollback) = &step.rollback {
                items.push(ListItem::new(Text::from(vec![
                    Line::from(Span::styled(
                        "  Instruções de Rollback:",
                        Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
                    )),
                    Line::from(vec![
                        Span::styled("    ", Style::default().fg(Color::DarkGray)),
                        Span::styled(
                            &rollback.description,
                            Style::default().add_modifier(Modifier::BOLD),
                        ),
                    ]),
                ])));
                if !rollback.restore_paths.is_empty() {
                    items.push(ListItem::new(Text::from(vec![Line::from(Span::styled(
                        "    Caminhos a Restaurar:",
                        Style::default().add_modifier(Modifier::BOLD),
                    ))])));
                    for path in &rollback.restore_paths {
                        items.push(ListItem::new(Text::from(vec![Line::from(vec![
                            Span::styled("      • ", Style::default().fg(Color::DarkGray)),
                            Span::raw(path.display().to_string()),
                        ])])));
                    }
                }
                if !rollback.commands.is_empty() {
                    items.push(ListItem::new(Text::from(vec![Line::from(Span::styled(
                        "    Comandos de Rollback:",
                        Style::default().add_modifier(Modifier::BOLD),
                    ))])));
                    for cmd in &rollback.commands {
                        if !cmd.is_empty() {
                            items.push(ListItem::new(Text::from(vec![Line::from(vec![
                                Span::styled(
                                    "      Executável: ",
                                    Style::default().add_modifier(Modifier::BOLD),
                                ),
                                Span::raw(&cmd[0]),
                            ])])));
                            for arg in &cmd[1..] {
                                items.push(ListItem::new(Text::from(vec![Line::from(vec![
                                    Span::styled(
                                        "        Argumento: ",
                                        Style::default()
                                            .add_modifier(Modifier::BOLD)
                                            .fg(Color::DarkGray),
                                    ),
                                    Span::raw(arg),
                                ])])));
                            }
                        }
                    }
                }
            }

            items.push(ListItem::new(Text::from(vec![Line::from("")])));
        }

        items
    }
}

impl Screen for TransactionReviewScreen {
    fn render(&mut self, area: Rect, frame: &mut Frame, app: &AppModel) {
        // Split into main content area and bottom help bar
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(10), Constraint::Length(3)])
            .split(area);

        let main_area = chunks[0];
        let help_area = chunks[1];

        // Build plan items
        let items = app.shared.repair_plan.as_ref().map_or_else(
            || {
                vec![ListItem::new(Text::from(
                    "Nenhum plano de reparo disponível.",
                ))]
            },
            Self::build_plan_items,
        );

        // Calculate if we've reached the bottom
        let total_items = items.len();
        let visible_height = main_area.height.saturating_sub(2) as usize; // Account for borders
        self.has_reached_bottom = self.scroll_offset + visible_height >= total_items;

        // Update list state
        self.list_state
            .select(Some(self.scroll_offset.min(total_items.saturating_sub(1))));

        // Create the list widget
        let list = List::new(items)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(" Revisão do Plano de Reparo ")
                    .title_style(Style::default().add_modifier(Modifier::BOLD)),
            )
            .highlight_style(
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol("▶ ");

        // Render the list
        frame.render_stateful_widget(list, main_area, &mut self.list_state);

        // Render scrollbar
        let scrollbar = Scrollbar::default()
            .orientation(ScrollbarOrientation::VerticalRight)
            .begin_symbol(Some("▲"))
            .end_symbol(Some("▼"));
        let mut scrollbar_state = ScrollbarState::default()
            .content_length(total_items)
            .viewport_content_length(visible_height)
            .position(self.scroll_offset);
        frame.render_stateful_widget(
            scrollbar,
            Rect {
                x: main_area.x + main_area.width - 1,
                y: main_area.y + 1,
                width: 1,
                height: main_area.height.saturating_sub(2),
            },
            &mut scrollbar_state,
        );

        // Help bar at bottom
        let help_text = if self.has_reached_bottom {
            "↑/↓: rolar   PgUp/PgDn: página   Home/End: topo/fim   y: confirmar   Esc: cancelar"
        } else {
            "↑/↓: rolar   PgUp/PgDn: página   Home/End: topo/fim   (role até o fim para confirmar)   Esc: cancelar"
        };
        let help_style = if self.has_reached_bottom {
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Gray)
        };

        Paragraph::new(help_text)
            .style(help_style)
            .block(Block::default().borders(Borders::ALL).title(" Ações "))
            .render(help_area, frame.buffer_mut());
    }

    fn handle_input(&mut self, key: KeyEvent, app: &AppModel) -> Option<AppCommand> {
        match key.code {
            KeyCode::Up => {
                self.scroll_offset = self.scroll_offset.saturating_sub(1);
                self.has_reached_bottom = false;
                None
            }
            KeyCode::Down => {
                self.scroll_offset = self.scroll_offset.saturating_add(1);
                None
            }
            KeyCode::PageUp => {
                self.scroll_offset = self.scroll_offset.saturating_sub(10);
                self.has_reached_bottom = false;
                None
            }
            KeyCode::PageDown => {
                self.scroll_offset = self.scroll_offset.saturating_add(10);
                None
            }
            KeyCode::Home => {
                self.scroll_offset = 0;
                self.has_reached_bottom = false;
                None
            }
            KeyCode::End => {
                self.has_reached_bottom = true;
                None
            }
            KeyCode::Char('y') => {
                if self.has_reached_bottom {
                    Some(
                        app.shared
                            .repair_confirmation_fingerprint
                            .map_or(AppCommand::ConfirmTransaction, |fingerprint| {
                                AppCommand::ConfirmRepairTransaction { fingerprint }
                            }),
                    )
                } else {
                    None
                }
            }
            KeyCode::Esc => Some(
                app.shared
                    .repair_confirmation_fingerprint
                    .map_or(AppCommand::CancelTransaction, |fingerprint| {
                        AppCommand::CancelRepairTransaction { fingerprint }
                    }),
            ),
            _ => None,
        }
    }
}
