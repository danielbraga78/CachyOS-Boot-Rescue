# Inventário de estado transitório da TUI — Fase 1

Este documento inventaria o estado transitório (de apresentação) de cada tela
da TUI, registrando quando deve persistir ou reiniciar ao trocar de tela.
É a entrega 1 da Fase 1 do plano de refinamento da TUI
(`Docs/planning/TUI_REFINEMENT_4_PHASES.md`).

## Princípio aplicado

O estado de apresentação pertence à tela enquanto for suficiente. Dados de
domínio (seleção de instalação, relatórios, planos, histórico de comandos)
permanecem em `AppModel` / `SharedData`. Não há necessidade comprovada de
persistência de estado de UI entre telas, portanto não foi introduzido um
`UiState` no `App` separado de `AppModel` — exceto a camada de overlay,
que é estritamente de apresentação e pertence ao loop da aplicação (`App`),
não ao reducer.

## Inventário por tela

| Tela | Estado transitório | Fonte de verdade | Persiste entre telas? | Regra de reset ao trocar de tela |
|------|-------------------|------------------|----------------------|----------------------------------|
| `WelcomeScreen` | Nenhum (unit struct) | N/A | Não | N/A |
| `DiscoveryScreen` | `spinner_state: usize` (frame da animação) | Tela | Não | Reinicia ao recriar (animação recomeça) |
| `InstallSelectScreen` | `list_state: ListViewState` (selected, offset, items) | `app.selected_install` (AppModel) | Não — seleção vive no modelo | Itens reconstruídos a cada render; seleção sincronizada do modelo |
| `MountReviewScreen` | `list_state: ListViewState`, `confirmed: bool` | `app.shared.mount_plan` (SharedData) | Não | `confirmed` reinicia ao recriar; itens reconstruídos do modelo |
| `MountProgressScreen` | `progress_state: ProgressBarState` (stage, percent, message) | `app.state` (AppModel) | Não — derivado do modelo | Sincronizado do modelo a cada render |
| `ChrootScreen` | `input_buffer: String`, `history_index: Option<usize>`, `list_state: ListState` | Tela | Não | Reinicia ao recriar; histórico de comandos vive em `SharedData` |
| `DiagnosticScreen` | `selected_finding: usize`, `details_open: bool`, `detail_scroll: u16` | Tela | Não | Reinicia ao recriar; seleção clampada ao relatório a cada render |
| `ErrorScreen` | `dialog_state: ErrorDialogState` (message, session_id, action) | `app.state` / `app.shared` | Não — derivado do modelo | Sincronizado do modelo a cada render |
| `LogsScreen` | `log_state: LogViewState` (entries, etc.) | Tela | Não | Entradas reconstruídas a cada render |
| `RepairSelectionScreen` | Nenhum (unit struct) | N/A | Não | N/A |
| `RepairProgressScreen` | Nenhum (unit struct) | N/A | Não | N/A |
| `RepairResultScreen` | Nenhum (unit struct) | N/A | Não | N/A |
| `TransactionReviewScreen` | `scroll_offset: usize`, `has_reached_bottom: bool`, `list_state: ListState` | Tela | Não | Reinicia ao recriar; itens reconstruídos do modelo |

## Conclusão da entrega 1

- Não há estado de UI que precise sobreviver à troca de tela. Todo estado de
  domínio relevante já vive em `AppModel` ou `SharedData`.
- O estado transitório restante é puramente de apresentação (animação, buffer
  de input, foco de diálogo, scroll local) e reinicia adequadamente quando a
  tela é recriada.
- Não foi introduzido `UiState` no `App` para persistência de UI, pois não há
  necessidade comprovada. A camada de overlay (entrega 3) é a única exceção:
  é estado de apresentação que pertence ao `App`, não ao `AppModel` nem ao
  reducer, e é controlada pelo loop de execução.

## Responsabilidades documentadas

- **Estado da aplicação (`AppModel`)**: fluxo/navegação (`AppState`), estado da
  operação (`OperationState`), seleção de instalação.
- **Dados compartilhados (`SharedData`)**: relatórios, planos, sessões,
  histórico de comandos, resultados de diagnóstico e reparo — dados de domínio
  usados entre telas.
- **Estado transitório de apresentação (telas)**: seleção local, scroll, buffer
  de input, foco de diálogo, frames de animação. Pertence à tela, reinicia ao
  trocar de tela quando apropriado.
