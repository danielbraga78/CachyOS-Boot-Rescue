# Inventário de componentes de UI — Fase 2

Registra a revisão de `ListView`, `TableView`, `ProgressBar`, diálogos
(`ConfirmDialog`, `ErrorDialog`), `HelpFooter`, `LogView` e overlay modal,
conforme o plano [`TUI_REFINEMENT_4_PHASES.md`](TUI_REFINEMENT_4_PHASES.md).

Cada unificação realizada tem pelo menos dois usos reais e reduz duplicação sem
mudar o comportamento renderizado. Itens com uso único são mantidos inalterados
e justificados abaixo.

## Estilos extraídos para `src/ui/theme.rs`

| Estilo | Uso real | Onde é aplicado |
|--------|----------|-----------------|
| `selected_style()` — `bg(Blue).fg(White).add_modifier(BOLD)` | 6 | Linha selecionada de `ListView`, `TableView` e `LogView`; botão focado de `ConfirmDialog`, `ErrorDialog` e overlay modal |
| `default_text_style()` — `fg(White)` | 4 | Mensagem e botões sem foco de `ConfirmDialog`, `ErrorDialog` e overlay |
| `dialog_block_style()` — `bg(DarkGray)` | 4 | Bloco de `ConfirmDialog`, `ErrorDialog`, parágrafo do `HelpFooter` e overlay modal |

Cada função retorna exatamente o `Style` que já era usado inline, de modo que a
migração não altera a saída renderizada (comportamento preservado).

## Componentes revisados

### ListView (`src/ui/components/list_view.rs`)
- Estilo do item selecionado substituído por `selected_style()`.
- Testes de regressão de buffer: item selecionado tem fundo azul/texto branco/negrito; item não selecionado não tem fundo de seleção.

### TableView (`src/ui/components/table_view.rs`)
- Estilo da linha selecionada substituído por `selected_style()`.
- Cabeçalho (`fg(Yellow).add_modifier(BOLD)`, linha com `bg(DarkGray)`) e `highlight_style` mantidos: uso único, sem duplicação com outros componentes.
- Não há usos em telas da aplicação (API pública preservada inalterada).
- Testes: renderiza cabeçalho e linhas; linha selecionada tem fundo azul.

### LogView (`src/ui/components/log_view.rs`)
- Estilo da entrada selecionada substituído por `selected_style()`.
- Carimbo de data/hora mantém o estilo inline: é um uso único, sem duplicação que justifique extração.
- Estilos de nível de log (`ERROR` vermelho, `WARN` amarelo, `INFO` verde, `DEBUG` azul) mantidos: uso único, diferenciam estados visualmente.
- Testes: renderiza entradas; entrada selecionada tem fundo azul; sem seleção não há fundo azul; níveis têm cores distintas.

### ConfirmDialog e ErrorDialog (`confirm_dialog.rs`, `error_dialog.rs`)
- Bloco, mensagem e estilo do botão focado/não focado padronizados com `dialog_block_style()`, `default_text_style()` e `selected_style()`.
- O bloco do `ErrorDialog` (`bg(DarkGray).fg(Red)`) mantido inline: uso único.
- Testes: renderizam mensagem e rótulos dos botões; botão focado tem fundo azul.

### Overlay modal (`src/ui/overlay.rs`)
- Mesma padronização dos diálogos (`dialog_block_style`, `default_text_style`, `selected_style`).
- Replica o padrão `Clear` + splits centralizados + bloco + mensagem centrada + 2 botões, consistente com os diálogos.

### HelpFooter (`src/ui/components/help_footer.rs`)
- Fundo do parágrafo (`bg(DarkGray)`) substituído por `dialog_block_style()`.
- Chaves (`fg(Yellow).add_modifier(BOLD)`) e descrições (`fg(White)`) mantidas: uso único.

### ProgressBar (`src/ui/components/progress_bar.rs`)
- Um uso real (`mount_progress.rs`): não unificado (critério de ≥2 usos não atingido).
- Título "Progresso", `Gauge` com `fg(Green).bg(Black)` e `Paragraph` com bloco sem título: não há duplicação com outros componentes.

## Decisões de não-unificação (justificadas)

| Item | Motivo |
|------|--------|
| `TableView` (sem uso em telas) | API pública; sem duplicação com outro componente em uso. Mantido inalterado. |
| `ProgressBar` | Apenas 1 uso real; não há equivalente duplicado. |
| Cabeçalho de `TableView` | Uso único (`fg(Yellow).add_modifier(BOLD)`, `bg(DarkGray)` na linha). |
| `fg(Red)` no bloco do `ErrorDialog` | Uso único; alterá-lo mudaria a distinção visual de erro. |
| Estilos de nível de log do `LogView` | Uso único por nível; diferenciam sucesso/aviso/erro. |

## Critérios de conclusão da Fase 2

- [x] Cada unificação tem pelo menos dois usos reais e reduz duplicação sem mudar comportamento.
- [x] Estados de foco, seleção, sucesso, aviso e erro continuam distinguíveis (cores por nível no log; fundo azul no foco/seleção).
- [x] Novos componentes podem usar os padrões adotados sem macros obrigatórias nem acoplamento a `AppModel`.
- [x] Interface `Screen` preservada; nenhum contrato comum de `handle_input` imposto a widgets sem input.
- [x] Testes focados por componente e estado visual com `TestBackend`; `cargo fmt --check`, Clippy (`-D warnings`), `cargo test --all-targets` e `cargo build --locked` aprovados.

## Próximo

A Fase 2 pode ser considerada concluída com as mudanças acima. A Fase 3 (desempenho orientado por evidência) só deve ser executada se uma medição justificar otimização.
