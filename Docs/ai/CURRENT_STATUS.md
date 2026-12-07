# Status atual

**Atualizado:** 07/12/2026
**Fonte única do status do projeto.**

## Estado e foco

O escopo inicial das dez fases foi encerrado. O trabalho atual é debug e
refinamento guiados por relatos reproduzíveis, evidências e testes focados.
O projeto continua experimental: concluir o escopo inicial não certifica
compatibilidade com layouts, firmware ou hardware não testados.

### Progresso do refinamento do fluxo de chroot e recuperação

- **Escopo executado:** Fases 1 a 6 concluídas; alterações revisadas e
  incluídas na pré-release `v0.1.1-test.1`. Validação manual em VM descartável
  continua pendente.
- **Fase 2 — consistência de alvo:** `MountPlan::fingerprint()` +
  `SharedData.executed_plan_fingerprint`; reentrada no chroot e reparo
  exigem correspondência entre o plano exibido e o plano efetivamente
  montado (`validate_candidate_matches_executed`).
- **Fase 3 — serialização do ciclo de vida:** geração crescente por task de
  chroot carimbada em `ChrootPrepared`/`ChrootCleanedUp`; `ChrootCycleStarted`
  ancora a correlação; reducer ignora eventos obsoletos; reentrada recusada
  com ciclo vivo (`ChrootReentryRejected`).
- **Fase 4 — falhas explícitas:** sem transição otimista para ChrootActive;
  falhas de reentrada/limpeza apresentadas inline; `RepairBlocked` preserva o
  diagnóstico e instrui o caminho de volta (Esc → revisão → `c`); rodapé
  condicional (`SharedData::chroot_reentry_available()`).
- **Fase 5 — testes:** fronteira injetável `ChrootTaskRunner` com simulador
  de ciclo de vida; nenhum teste novo executa `findmnt`/`mount`/chroot;
  `confirm_root_shows_explicit_target_and_valid_keys` agora renderiza e
  verifica o texto; teste tautológico removido.
- **Validação:** 664 testes, `cargo fmt --check`, Clippy `-D warnings` e
  `cargo build --locked` limpos na toolchain padrão **e no MSRV Rust
  1.99.0** (build e testes).
- **Rodada de revisão do diff (05/12/2026) — sugestões aprovadas implementadas
  com TDD:** canal de comando fechado não é mais ciclo vivo na reentrada
  (falha de preparação não trava a reentrada com "chroot ativo");
  `validate_candidate_matches_executed` compara identidade por
  UUID/PARTUUID com fallback ao caminho (aliases não bloqueiam reparo);
  `replace_chroot_task` aborta e aguarda a task anterior (invariante de
  ciclo único); tasks avulsas usam a geração sentinela `u64::MAX`;
  `repair_block_reason` limpo em `BackToDiagnostic`/`BackToWelcome`/
  `BackToDiscovery`; contrato de `fingerprint()` documentado (achado de
  colisão do plano vazio com 0 foi falsificado e virou teste guardião).
  Revalidação local: 676 testes, fmt/Clippy/build limpos.
- **Pendências:** validação manual em VM descartável com mais de um alvo
  candidato (roteiro no relatório da sessão). Documentação de módulos
  (`storage.md`, `chroot.md`) atualizada para o comportamento efetivo.

### Reparo automático iniciado no diagnóstico (novo escopo)

- **Correção do bloqueio de reparo para candidatos via metadados (06/12/2026,
  com TDD):** relatório exportado de VM (sessão `e9d2ef03`) evidenciou que
  candidato descoberto apenas via metadados (`boot_partitions` vazio) sempre
  bloqueava o reparo com "A ESP montada não está associada à instalação
  selecionada", mesmo com o plano executado e confirmado pelo usuário.
  Correções: (1) `sync_mount_plan_into_report` adota a ESP do plano executado
  por identidade — UUID/PARTUUID com fallback ao caminho, mesmo critério de
  `device_identity_matches` da raiz; ESP desconhecida pela descoberta continua
  bloqueando (fail-closed, teste guarda); (2) `identify_from_metadata`
  associa a ESP irmã do mesmo disco pai (tipo GPT `EfiSystem`) em
  `boot_partitions`; ESP de outro disco não é associada. Testes: 6 novos
  (adoção por metadados, guarda, 2 de alias por UUID, associação positiva e
  negativa em metadados), todos verificados em RED antes do GREEN.
  Mudanças concorrentes de outra sessão do usuário (detecção de todos os fs
  Linux montados, os-release em subvolumes Btrfs, testes de integração)
  foram preservadas no diff.
- **Dois bugs secundários resolvidos (07/12/2026, com TDD):** (1) parser do
  blkid (`src/discovery/blkid.rs`) agora aceita o formato real do
  util-linux 2.42.x — raiz `"blkid"` + campo `"device"` (antes exigia
  `"blockdevices"`/`"name"`), entradas vazias de execução sem root são
  ignoradas, e o erro embute o detalhe do serde; (2)
  `ChrootManager::cleanup()` (`src/chroot/mod.rs`) não abandona mais
  pseudo-fs (`/dev`, `/sys`, `/run`) quando `umount` falha com "target is
  busy": retry de `umount -R`, fallback lazy `umount -l` e registro de
  residuais por raiz para nova tentativa na próxima sessão; montagens
  estrangeiras continuam intocadas. 8 testes novos (3 blkid, 5 chroot),
  todos verificados em RED antes do GREEN.
- **Pendência restante desta rodada:** validação manual do reparo na VM
  descartável com mais de um alvo candidato (roteiro no relatório da
  sessão).
- **Fase 2 — Contrato RepairTarget e autorização:** `RepairTarget` vincula identidade da raiz, ESP, mountpoint, firmware/layout, bootloader; `RepairAuthorization` de uso único ligada ao alvo e reparadores permitidos; `RepairChoices` para escolhas explícitas do usuário.
- **Fase 3 — Wizard de reparo:** tela `RepairSetupScreen` apresenta valores detectados (raiz, ESP, mountpoint ESP, bootloader) para confirmação explícita; tecla `y` autoriza e inicia fluxo automático via `StartAutoRepair`.
- **Fase 4 — Orquestração automática:** `TaskManager::spawn_auto_repair` monta alvo, prepara chroot interno, executa diagnóstico com chroot, seleciona reparador compatível, executa preflight/backup/comandos/validação/rollback, limpa chroot e mounts — sem exigir chroot manual.
- **Validações:** 715 testes, `cargo fmt --check`, Clippy `-D warnings`, `cargo build --locked` limpos (incl. MSRV Rust 1.99.0).
- **Novos arquivos:** `src/repair/target.rs`, `src/ui/screens/repair_setup.rs`.
- **Pendências:** validação manual em VM descartável com mais de um alvo candidato.

### Progresso do refinamento da TUI

- **Fase 1 — Estado de UI e overlays necessários:** concluída.
  - Estado transitório das telas separado do modelo da aplicação.
  - Camada de overlay modal introduzida (`app::ui_state::UiState` + `Overlay`,
    `ui::overlay`), pertencente ao `App`, separada de `AppModel` e do reducer.
  - Despacho de input prioriza overlay ativo; Escape/Enter explícitos e
    testáveis.
  - Fluxo de confirmação do `MountReviewScreen` convertido para overlay modal.
  - Testes: 330 passando, `cargo fmt --check`, Clippy e `cargo build --locked`
    limpos.

- **Fase 2 — Componentes e tema incrementais:** concluída.
  - Componentes e duplicações revisados antes da extração do tema compartilhado.
  - Módulo de tema extraído (`ui::theme` com `selected_style`,
    `default_text_style`, `dialog_block_style`), aplicado a
    `ListView`, `TableView`, `LogView`, `ConfirmDialog`, `ErrorDialog`,
    `HelpFooter` e overlay modal.
  - Cada unificação tem pelo menos dois usos reais e não altera o
    comportamento renderizado.
  - Testes focados por componente e estado visual com `TestBackend`.

- **Fase 3 — Desempenho orientado por evidência:** concluída.
  - Medição de baseline definida: tempo de renderização por draw, estabilidade
    do buffer entre desenhos consecutivos e frequência de draw do loop
    (`ui::layout::perf_tests`).
  - Baseline medido: draw da tela welcome < 5 ms, buffer inalterado entre
    desenhos de tela estática, mas `draw()` era chamado a cada iteração do
    loop (~20 Hz) mesmo sem mudanças.
  - Otimização simples aplicada: dirty flag `needs_redraw` no `App`; `draw()`
    é pulado quando nada mudou desde o último desenho. Eventos de runtime que
    atualizam dados visíveis solicitam redraw mesmo sem mudança de `AppState`;
    ticks não redesenham telas estáticas, mas mantêm a animação de Discovery.
  - Testes determinísticos verificam o gate de redraw, eventos que atualizam
    dados compartilhados, transições de estado e a animação de Discovery.
  - Testes: 353 passando, `cargo fmt --check`, Clippy e `cargo build --locked`
    limpos.

- **Fase 4 — Layout adaptativo e acabamento:** concluída.
  - `draw_main_layout` adapta ao tamanho do terminal:
    - `height >= 15`: layout completo (header, corpo, separador, rodapé).
    - `height >= 5`: layout simplificado (sem separador, rodapé compacto em 1 linha).
    - `height < 5`: layout mínimo (apenas cabeçalho).
  - `draw_header` simplificado para terminais estreitos:
    - `width < 40`: apenas o nome da aplicação.
    - `width < 60`: nome + versão simplificada.
    - `width >= 60`: versão completa com sessão e firmware.
  - `draw_footer_compact` e `draw_header_minimal` para terminais baixos/estreitos.
  - Testes de layout em 120×40, 80×24 e 50×12 com `TestBackend`; sem panic em
    nenhum tamanho, conteúdo essencial mantido.
  - Testes: 374 passando, `cargo fmt --check`, Clippy e `cargo build --locked`
    limpos.

- **Correção de erros visuais da TUI (debug e refinamento):**
  - Causa raiz: o `console_layer` do tracing escrevia em `stdout`, o mesmo
    stream do ratatui na tela alternativa, corrompendo o frame com logs de
    tarefas em background (chroot, MountSession, TaskManager). Corrigido em
    correção documentada neste relatório.
  - `logging/mod.rs`: camada de console só existe fora do modo TUI
    interativo (`is_interactive_tui()` + `console_layer_enabled()` +
    `build_subscriber()`); file layer e captura de eventos inalterados.
  - `app/mod.rs`: boas-vindas impressas apenas no caminho não-interativo;
    TUI iniciada diretamente em terminais interativos.
  - `ui/screens/logs.rs`: tela de Logs exibe eventos reais da sessão
    (`events_to_entries`) em vez de entradas fixas de exemplo.
  - `ui/components/help_footer.rs`: rodapé do chroot com binding única
    `Ctrl+D/Esc → Sair do chroot` (sem duplicata).
  - `app/app.rs`: panic hook (`install_panic_hook` +
    `restore_terminal_for_panic`) restaura o terminal antes de delegar ao
    hook padrão.
  - **Todas as 6 tarefas do plano concluídas e validadas** (06/12/2026):
    1. Console layer só fora do modo TUI ✓
    2. Boas-vindas só no modo não-interativo ✓
    3. Tela de Logs com eventos reais ✓
    4. Rodapé do chroot sem binding duplicada ✓
    5. Panic hook restaura terminal ✓
    6. Verificação final ✓
  - Testes: 451 (unit/app) + 683 (total) passando, `cargo fmt --check`,
    Clippy `-D warnings` e `cargo build --locked` limpos, incluindo
    **MSRV Rust 1.99.0** (build e testes).

A pré-release atual é
[`v0.1.1-test.2`](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.1-test.2),
com pacote Arch `cachyos-boot-rescue-0.1.1-2-x86_64.pkg.tar.zst`.

## Pendências e limites técnicos

- Nenhum reparo foi executado em discos do host. Instalação/atualização em VM
  UEFI descartável, reparo real e boot subsequente permanecem **não testados**.
- Testes com imagens de filesystem, loop devices e mounts privilegiados
  permanecem **não testados**.
- O contrato de reparo ainda tem diferenças do desenho aprovado:
  `BootloaderRepair` expõe `apply(&mut Transaction)`; capacidades das
  ferramentas não são verificadas nem há hash da ferramenta vinculado ao
  fingerprint de `RepairTarget`.
- Documentação operacional específica para o motor de reparo, GRUB, Limine e
  initramfs ainda precisa acompanhar o comportamento efetivo do código.
- Desbloqueio interativo de LUKS e publicação no AUR não fazem parte do
  comportamento disponível. Veja os documentos de domínio, segurança e
  empacotamento antes de alterar essas fronteiras.

Não afirmar sucesso de boot, segurança de layouts não cobertos ou suporte a
hardware real sem evidência reproduzível. A matriz de testes mantém os
cenários sem evidência como `untested`.

## Validação mais recente

- Pré-release [`v0.1.1-test.2`](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.1-test.2)
  publicada em 07/12/2026. Workflow
  [47922340833](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/47922340833)
  passou; pacote Arch `0.1.1-2` e checksums SHA-256/SHA-512 publicados foram
  baixados e verificados. SHA-256 do pacote publicado:
  `a7df6e3450edb8ca99159dcb79f66abf29ee2844df16def52aed7be1c4ec6fe3`.
- Validação local em 07/12/2026: `cargo fmt --check`, Clippy (`-D
  warnings`), `cargo test --all-targets` (**715 testes**) e
  `cargo build --locked` passaram em stable e **MSRV Rust 1.99.0**.
  `makepkg --cleanbuild --clean --noconfirm --nodeps` passou, incluindo
  715 testes; `namcap` não reportou erros, apenas avisos já conhecidos de
  diretórios vazios e dependências implicitamente satisfeitas.
- Pré-release [`v0.1.1-test.1`](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.1-test.1)
  publicada em 06/12/2026. Workflow
  [47663415875](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/47663415875)
  passou; pacote Arch `0.1.1-1`, SHA-256
  `78eac4c8c72119af3b83b0ea71f9627ff3903bccce7e5c244752424ffdc27971`.
  Checksums SHA-256/SHA-512 foram baixados e verificados.
- Validação local do release `0.1.1` em 06/12/2026:
  `cargo fmt --check`, Clippy (`-D warnings`), `cargo test --all-targets`
  (**701 testes**) e `cargo build --locked` passaram. **MSRV Rust 1.99.0**:
  build e 701 testes passaram.
- Validação local em 05/12/2026 (pós-rodada de revisão): `cargo fmt --check`,
  Clippy (`-D warnings`), `cargo test --all-targets` (676 testes) e
  `cargo build --locked` passaram. Diff das Fases 1–5 do plano de
  chroot/recuperação mais a rodada de revisão pendente de revisão humana
  (nada commitado).
- Pré-release [`v0.1.0-test.9`](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.0-test.9)
  publicada com pacote Arch `0.1.0-10`; workflow
  [47582971308](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/47582971308)
  passou. SHA-256 do pacote publicado:
  `2b974623eed59b44eff7bcf9f8381199360eb07260f256437c72828641f40d13`;
  checksums SHA-256/SHA-512 foram baixados e verificados.
- Validação local em 05/12/2026 (pré-rodada de revisão): `cargo fmt --check`,
  Clippy (`-D warnings`), `cargo test --all-targets` (664 testes) e
  `cargo build --locked` passaram; **MSRV Rust 1.99.0** local: build e 664
  testes passaram.
- Validação local em 04/12/2026: `cargo fmt --check`, Clippy,
  `cargo test --all-targets` (404 testes) e `cargo build --locked` passaram.
- Pré-release [`v0.1.0-test.8`](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.0-test.8)
  publicada com pacote Arch `0.1.0-9`.
- Validação local em 29/11/2026: `cargo fmt --check`, Clippy,
  `cargo test --all-targets` (374 testes) e `cargo build --locked` passaram.
- CI passou, incluindo build e testes MSRV com Rust 1.99.0:
  [46272494201](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/46272494201).
- Workflow da pré-release `v0.1.0-test.7` passou:
  [46331496029](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/46331496029).
- A tag-fonte imutável `source-v0.1.0-test.7.1` tem SHA-256
  `dabb6d2c32829e7d2f95bcec5f86a1a260f29bde1b1a3be780105b5fb2da14da`.
- O pacote publicado teve SHA-256
  `958a12f6862a6a0ab9bf3b03318df3b4658328166c2da5e013e718b44a0d0e72`;
  os checksums SHA-256 e SHA-512 foram baixados e verificados.
- `namcap` não reportou erros. Os avisos existentes tratam de diretórios de
  runtime vazios e dependências implicitamente satisfeitas.

## Documentação de continuidade

- [Mapa por tarefa](DOCUMENTATION_MAP.md)
- [Regras de segurança e operação](../../AGENTS.md)
- [Estratégia de testes](../testing/TEST_STRATEGY.md)
- [Matriz de validação](../testing/HARDWARE_MATRIX.md)
- [Fluxo de pacote e release](../development/PACKAGING.md)
