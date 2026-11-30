# Refinamento da TUI — plano de 4 fases

Este plano orienta o refinamento incremental da interface do CachyOS Boot
Rescue. Cada fase deve responder a problemas observáveis, preservar os fluxos
de diagnóstico e recuperação e ser revisada antes de iniciar a próxima.

A referência arquitetônica é o [yazi](https://github.com/sxyazi/yazi), clonado
em `Sources/references/tui/yazi/`, **somente para padrões de TUI**. Seu domínio
é diferente: não copiar comportamento de boot, partição, EFI, chroot ou
armazenamento.

## Princípios e limites

- Preservar a distinção entre fluxo da aplicação, dados compartilhados e
  estado transitório de apresentação. Não mover dados de domínio para um
  estado de UI nem acoplar o reducer ao renderizador sem uma necessidade
  demonstrada.
- Preferir os recursos nativos do Ratatui e as abstrações existentes. Criar
  traits, macros, camadas ou backends próprios somente para resolver problemas
  concretos.
- Medir antes de otimizar. Não introduzir complexidade de renderização para
  corrigir um problema que ainda não foi observado.
- Manter os comportamentos existentes, especialmente confirmação de reparos,
  navegação de achados e ações que podem alterar o sistema.
- Testes automatizados não usam discos reais do host. Testar TUI com
  `TestBackend`, fixtures e dados isolados.

## Estado atual verificado

- `AppModel` contém `AppState` (fluxo/navegação), `SharedData` (dados usados
  entre telas), seleção de instalação e estado da operação.
- As telas implementam `Screen`; cada instância guarda seu estado transitório
  quando necessário. `screen_for_state` cria uma tela ao entrar em outro
  estado; eventos que mantêm o mesmo estado preservam a instância atual.
- `draw_main_layout` compõe header, tela, separador e footer. O layout usa
  restrições fixas e `Constraint::Min(10)` para o corpo.
- `App::run_loop` desenha em cada iteração, processa entrada com polling e
  envia `Tick` a cada 250 ms. Resize já gera `AppCommand::TerminalResize`.
- A renderização usa `ratatui::Terminal` com `CrosstermBackend`. O fluxo
  `Terminal::draw` compara buffers consecutivos para emitir as diferenças;
  um backend próprio ou invalidação seletiva não é requisito sem medição que
  mostre um gargalo além desse comportamento.
- Há testes de telas/componentes com `TestBackend` e testes de navegação.
  Expandir esse padrão antes de adicionar dependências de snapshot.

## Fase 1 — Estado de UI e overlays necessários

**Objetivo:** tornar explícita a propriedade do estado de apresentação sem
misturá-lo ao modelo de domínio ou ao fluxo de reparo.

**Escopo e entregas:**

1. Inventariar estado transitório real por tela (seleção, scroll, painel de
   detalhes, entrada de texto) e documentar quando deve persistir ou reiniciar
   ao trocar de tela.
2. Manter esse estado na tela enquanto isso for suficiente. Se houver
   necessidade comprovada de persistência entre telas, avaliar um `UiState`
   pertencente a `App`, separado de `AppModel` e do reducer.
3. Introduzir uma camada de overlay somente para um fluxo que exista e precise
   receber input/renderização prioritários (por exemplo, uma confirmação
   modal). Não modelar telas de progresso como overlays.
4. Definir despacho de input de modo que apenas o overlay ativo receba teclas,
   mantendo o comportamento de Escape/Enter explícito e testável.

**Critérios de conclusão:**

- Estado da aplicação, dados compartilhados e estado transitório têm
  responsabilidades documentadas e sem duplicação.
- A navegação preserva ou reinicia seleção/scroll conforme a regra definida.
- Overlay implementado bloqueia input da tela inferior e pode ser fechado sem
  perder o fluxo subjacente.

**Verificação:** testes unitários de transições, persistência/reset de UI e
prioridade de input; testes de renderização existentes continuam passando.

## Fase 2 — Componentes e tema incrementais

**Objetivo:** reduzir inconsistências observadas sem criar uma biblioteca
genérica paralela ao Ratatui.

**Escopo e entregas:**

1. Revisar `ListView`, `TableView`, `ProgressBar`, diálogos e footer,
   registrando duplicações ou diferenças que causam manutenção ou bugs.
2. Padronizar apenas os componentes com casos de uso equivalentes. Usar
   `Widget`/`StatefulWidget` e receber a área no render, conforme os padrões
   do Ratatui; não exigir que cada widget mantenha uma `area()` própria.
3. Extrair cores/estilos repetidos para um tema quando o inventário mostrar
   inconsistência relevante. Migrar os componentes por grupos pequenos.
4. Preservar a interface `Screen` para renderização e input de telas; não
   impor um contrato comum de `handle_input` a widgets que não recebem input.

**Critérios de conclusão:**

- Cada unificação tem pelo menos dois usos reais e reduz duplicação sem mudar
  comportamento.
- Estados de foco, seleção, sucesso, aviso e erro continuam distinguíveis.
- Novos componentes podem usar os padrões adotados sem macros obrigatórias ou
  novos acoplamentos entre widgets e `AppModel`.

**Verificação:** testes focados por componente e por estado visual usando
`TestBackend`; revisar manualmente o diff dos buffers em áreas pequenas.

## Fase 3 — Desempenho orientado por evidência

**Objetivo:** reduzir trabalho ou saída de terminal somente se medições
mostrarem custo relevante.

**Escopo e entregas:**

1. Definir uma medição reproduzível para telas estáticas e dinâmicas: frequência
  de desenho, tempo de renderização e, se necessário, quantidade de células
  alteradas/escritas.
2. Medir o comportamento atual antes de alterar o loop.
3. Se houver gargalo comprovado, otimizar primeiro o caminho mais simples
  (por exemplo, evitar trabalho de renderização desnecessário), preservando
  resize, ticks, progresso e mensagens assíncronas.
4. Considerar invalidation/dirty state apenas se a otimização simples não
  resolver. Não implementar backend SGR próprio sem evidência de que o diff
  nativo de `Terminal::draw` é insuficiente.

**Critérios de conclusão:**

- Há resultado comparável antes/depois em um cenário documentado.
- A mudança reduz o custo medido e não atrasa animação/progresso, resize,
  eventos de runtime ou feedback da interface.
- Se não houver gargalo mensurável, registrar a fase como avaliada e manter a
  implementação atual, sem adicionar abstrações de performance.

**Verificação:** testes determinísticos para as condições de redraw e eventos
relevantes; repetir a medição do baseline. Não exigir teste de “nenhuma redraw”
sem instrumentação que torne esse comportamento observável.

## Fase 4 — Layout adaptativo e acabamento

**Objetivo:** manter legibilidade e acesso às ações em terminais de tamanhos
variados, priorizando conteúdo e navegação.

**Escopo e entregas:**

1. Ajustar `ui/layout.rs` para resize e dimensões pequenas: permitir que o corpo
  encolha com segurança, simplificar/ocultar elementos secundários e evitar
  áreas negativas ou conteúdo essencial cortado.
2. Adaptar header e help footer a terminais estreitos/baixos, mantendo
  disponíveis os atalhos necessários à tela atual.
3. Validar telas em tamanhos representativos (incluindo 80×24, 120×40 e um
  tamanho reduzido de borda) com `TestBackend`.
4. Corrigir inconsistências visuais reais com o tema e componentes da Fase 2.
  Adiar fade, animações e detecção de suporte a Unicode até existir requisito
  claro e comportamento degradado definido.
5. Adicionar indicador/tempo decorrido a operações longas apenas quando o
  modelo fornecer progresso ou tempo confiável; não simular progresso.

**Critérios de conclusão:**

- Resize repetido não causa panic nem oculta permanentemente ações essenciais.
- Welcome, Discovery, Diagnostic, Review e telas de progresso permanecem
  legíveis nos tamanhos acordados.
- Os testes cobrem limites de layout e conteúdo essencial; snapshots podem ser
  adotados se as asserções de buffer se mostrarem frágeis ou insuficientes.

**Verificação:** testes de buffer em múltiplas dimensões, testes focados de
resize e revisão visual manual em terminal, quando disponível.

## Dependências e gates de revisão

```
Fase 1 (estado/overlays necessários)
    → Fase 2 (componentes/tema justificados)
    → Fase 4 (layout e acabamento)
Fase 3 (desempenho) pode ser avaliada após o baseline e executada apenas se
uma medição justificar a otimização.
```

Uma fase pode ser encerrada sem mudança de código quando a investigação
mostrar que a abstração proposta não é necessária. Revisar testes e diff de
cada fase antes de prosseguir. Alterações que afetem confirmação/reparo,
armazenamento, chroot ou escrita em boot/EFI exigem revisão humana conforme
`AGENTS.md`.

## Validação geral

Na raiz de `cachyos-boot-rescue/`, para mudanças de código, executar as
verificações pertinentes:

```bash
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets
cargo build --locked
```

Toda mudança de comportamento deve ter um teste focado que falhe sem a
correção. Manter testes de armazenamento limitados a fixtures, mocks ou
diretórios temporários. O MSRV de CI é Rust 1.99.0.

## Referência

- `Sources/references/tui/yazi/` — referência de padrões de TUI, não de domínio
- `Sources/references/catalog.json` — entrada `yazi-tui-reference`
- `Sources/references/reading-map.csv` — linha de TUI reference
- `Sources/references/bibliography.bib` — entrada `yazi-tui-reference`
- `AGENTS.md` — segurança e fluxo do repositório
- `Docs/ai/CURRENT_STATUS.md` — status atual e limites do projeto

## Status

Todas as quatro fases foram concluídas:
- Fase 1 — Estado de UI e overlays necessários: concluída.
- Fase 2 — Componentes e tema incrementais: concluída.
- Fase 3 — Desempenho orientado por evidência: concluída.
- Fase 4 — Layout adaptativo e acabamento: concluída.

O estado detalhado de cada fase está em [`Docs/ai/CURRENT_STATUS.md`](../ai/CURRENT_STATUS.md).
