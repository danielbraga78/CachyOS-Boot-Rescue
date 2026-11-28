# Estado atual

**Atualizado:** 28/11/2026
**Fonte única do status do projeto.** `CURRENT_STATUS.md` na raiz apenas aponta para este arquivo.

## Fases

| Fase | Escopo | Estado |
|---|---|---|
| 1 | Fundação do crate | Concluída |
| 2 | Logging, sessões e relatórios sanitizados | Concluída |
| 3 | Descoberta somente leitura | Concluída |
| 4 | Montagem, armazenamento e Chroot | Concluída |
| 5 | TUI e fluxo do usuário | Concluída |
| 6 | Diagnóstico somente leitura de bootloaders | Concluída |
| 7 | Backup, transações e rollback | **Concluída** |
| 8 | Reparadores GRUB, Limine e initramfs | **Concluída com ressalvas** |
| 9 | Integração, segurança e compatibilidade | Planejada |
| 10 | Empacotamento e releases | Planejada |

### Fase 8 — conclusão com ressalvas

Marcada como concluída em 28/11/2026 por decisão explícita do mantenedor, com
itens de aceitação e validação ainda pendentes. Esta marcação não certifica
compatibilidade em hardware nem substitui a conclusão técnica dos itens abaixo.

Na revisão local, `cargo fmt --check`, `cargo clippy --all-targets
--all-features -- -D warnings`, `cargo test --all-targets` e
`cargo build --locked` passaram; a suíte executou 397 testes nos alvos, sem
falhas. Nenhum reparo foi executado em discos do host.

Ressalvas abertas:

- Testes em VM descartável não foram executados; fluxos mutáveis GRUB/Limine e
  boot real permanecem **não testados**.
- O contrato ainda diverge parcialmente do desenho aprovado: `BootloaderRepair`
  expõe `apply(&mut Transaction)` e o código não define `RepairTarget`,
  capacidades verificadas nem hash de ferramenta vinculado ao fingerprint.
- A documentação específica do motor de reparo, GRUB, Limine e initramfs ainda
  não foi criada/atualizada para refletir o comportamento atual.
- Não afirmar compatibilidade real, sucesso de boot ou aceite integral dos
  critérios da Fase 8 até que essas ressalvas sejam tratadas.

### Corrigeções da Fase 7 (implementadas e revisadas)

Foram corrigidos três defeitos de segurança/recovery identificados:

1. **Lock de transação obrigatório** (backup.rs): `Transaction::new` e `with_backup_root` não continuam operando sem lock. O lock exclusivo persistente (arquivo `.lock` criado atomicamente com `O_CREAT | O_EXCL`) é adquirido durante `run_preflight` e `resume`, após a raiz privada ser validada. Falha na aquisição do lock impede a continuação da transação. Locks stale (de processos falecidos) são detectados via PID e timestamp. Testes determinísticos: `test_concurrent_recoveries_blocked` (substitui o teste anterior não-determinístico), cobrindo aquisição, contenção e recuperação após encerramento do processo.

2. **TOCTOU no rollback** (backup.rs): Adicionada re-validação do destino contra o último estado observado imediatamente antes do `rename_child` em `restore_one()`. Janela teórica de TOCTOU permanece entre a re-validação e o `rename` (não eliminável atomicamente sem `renameat2`/`RENAME_EXCHANGE` no Linux); documentada a limitação. Teste determinístico: `test_restore_one_detects_concurrent_modification_in_window` (unit test em `src/backup.rs` usando test hook) injeta modificação exatamente na janela entre re-validação e publicação, provando que o conteúdo externo é preservado e reportado em `failed_paths`. Teste de integração: `test_rollback_detects_concurrent_modification` verifica detecção de modificação concorrente antes do rollback.

3. **Tela de revisão TUI** (transaction_review.rs): Implementada navegação/rolagem real (Up/Down/PgUp/PgDn/Home/End), scrollbar vertical, seções visualmente separadas com blocos bordered para título, pré-condições globais, raízes autorizadas, etapas com descrição, nível de risco colorido, caminhos afetados, executável e argumentos separados, pré-condições, validação posterior e instruções de rollback. Confirmação ('y') só é autorizada após o operador rolar até o fim do plano (`has_reached_bottom`). Scrollbar indica posição. Não usa `command.join(" ")`.

O núcleo genérico da Fase 7 inclui plano com raízes autorizadas e requisitos de preflight tipados, validação posterior obrigatória para etapas mutáveis, backup confinado e verificado por checksum estável, confirmação vinculada ao fingerprint do plano, timeout/limite de saída de comandos com encerramento do grupo de processos, rollback limitado às etapas aplicadas, preservação de alterações externas divergentes, restauração atômica com verificação de hash, proprietário, permissões e timestamps, tela de revisão TUI com renderização rolável e separada, sem execução automática de reparos e journal JSONL durável. O marker versionado `recovery-state.json` é gravado atomicamente antes de comandos e rollback, e é reconciliado exaustivamente com o journal; uma falha de append terminal não deixa a recuperação em `Applying`. Falhas de comando preservam o erro primário, agregam falhas de rollback e mantêm o `RollbackResult` disponível; stderr de comandos é sanitizado antes de entrar em erros ou no journal. `Transaction::recover` reconstrói o estado persistido; `Transaction::resume` exige nova confirmação antes de começar e bloqueia a repetição de comandos possivelmente parciais. Se o processo cair durante o rollback, a retomada também permite uma nova solicitação explícita de rollback e aceita um destino que já coincide exatamente com o estado original como restaurado.

**Revisão humana concluída** em 27/11/2026. Diffs de `cachyos-boot-rescue/src/backup.rs` e `cachyos-boot-rescue/src/ui/screens/transaction_review.rs` foram revisados e aprovados.

## Validação registrada

A suíte de testes da Fase 7 em `cachyos-boot-rescue/tests/backup_tests.rs` usa somente diretórios temporários. No checkpoint final de 27/11/2026, o registro incluiu **379 testes nos alvos, 0 falhas**, incluindo 67 testes externos da Fase 7 e 229 testes unitários do módulo de backup (incluindo 28 específicos do módulo `operations::backup`), cobrindo as três correções de segurança adicionadas.

Os quatro comandos obrigatórios passaram:

```bash
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets
cargo build --locked
```

O job `msrv` também foi reproduzido localmente com Rust 1.99.0:
`cargo +1.99.0 build --locked` e `cargo +1.99.0 test --all-targets`
passaram com os mesmos 379 testes e 0 falhas.

Testes automatizados não comprovam compatibilidade com hardware real.

## Limites conhecidos

- `unlock_luks_interactive` não está implementado de forma segura; há detecção LUKS, não desbloqueio.
- Testes de armazenamento usam dados sintéticos e diretórios temporários, não discos reais.
- O backup de um diretório não é recursivo: liste individualmente os arquivos que precisam ser preservados. Timestamps de symlinks não são restaurados.
- A retomada não repete comandos após uma possível interrupção durante a aplicação; nesses estados, somente rollback é permitido.
- A política de retenção só calcula candidatos; nenhuma rotina remove backups automaticamente.
- O confinamento cobre os caminhos declarados pelo plano; um comando arbitrário pode escrever fora das raízes autorizadas se a revisão humana permitir argumentos inseguros.
- O módulo de transações permanece fisicamente em `src/backup.rs` nestas diffs focadas em segurança.
- **Janela TOCTOU residual**: A re-validação em `restore_one` imediatamente antes do `rename` reduz mas não elimina completamente a janela de corrida entre verificação e publicação. Eliminação total exigiria `renameat2` com `RENAME_EXCHANGE` (Linux 4.18+) ou cooperação via lock de arquivo, não implementada por portabilidade.
- Suporte a outras distribuições e layouts não testados não deve ser afirmado sem evidência.

## Próximo passo

Resolver as ressalvas técnicas e documentais da Fase 8; manter os cenários de
VM como não testados até haver ambiente descartável. Depois, iniciar a Fase 9
sem tratar a conclusão administrativa da Fase 8 como evidência de
compatibilidade em hardware.