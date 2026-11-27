# Estado atual

**Atualizado:** 20/11/2026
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
| 7 | Backup, transações e rollback | **Em andamento** |
| 8 | Reparadores GRUB, Limine e initramfs | Planejada |
| 9 | Integração, segurança e compatibilidade | Planejada |
| 10 | Empacotamento e releases | Planejada |

O núcleo genérico da Fase 7 inclui plano com raízes autorizadas e requisitos de preflight tipados, validação posterior obrigatória para etapas mutáveis, backup confinado e verificado por checksum estável, confirmação vinculada ao fingerprint do plano, timeout/limite de saída de comandos com encerramento do grupo de processos, rollback limitado às etapas aplicadas, preservação de alterações externas divergentes, restauração atômica com verificação de hash, proprietário, permissões e timestamps, tela de revisão TUI sem execução de reparos e journal JSONL durável. O marker versionado `recovery-state.json` é gravado atomicamente antes de comandos e rollback, e é reconciliado exaustivamente com o journal; uma falha de append terminal não deixa a recuperação em `Applying`. Falhas de comando preservam o erro primário, agregam falhas de rollback e mantêm o `RollbackResult` disponível; stderr de comandos é sanitizado antes de entrar em erros ou no journal. `Transaction::recover` reconstrói o estado persistido; `Transaction::resume` exige nova confirmação antes de começar e bloqueia a repetição de comandos possivelmente parciais. Se o processo cair durante o rollback, a retomada também permite uma nova solicitação explícita de rollback e aceita um destino que já coincide exatamente com o estado original como restaurado. A fase permanece em andamento até a revisão humana do diff de `cachyos-boot-rescue/src/backup.rs`; não há reparadores de bootloader conectados.

## Validação registrada

A suíte externa de falhas injetadas da Fase 7 está em
`cachyos-boot-rescue/tests/backup_tests.rs` e usa somente diretórios temporários.
Em 20/11/2026, o checkpoint final registrou **348 testes nos alvos, 0 falhas**, e
os quatro comandos obrigatórios passaram:

```bash
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets
cargo build --locked
```

O job `msrv` também foi reproduzido localmente com Rust 1.99.0:
`cargo +1.99.0 build --locked` e `cargo +1.99.0 test --all-targets`
passaram com os mesmos 348 testes e 0 falhas.

Testes automatizados não comprovam compatibilidade com hardware real.

## Limites conhecidos

- `unlock_luks_interactive` não está implementado de forma segura; há detecção LUKS, não desbloqueio.
- Testes de armazenamento usam dados sintéticos e diretórios temporários, não discos reais.
- O backup de um diretório não é recursivo: liste individualmente os arquivos que precisam ser preservados. Timestamps de symlinks não são restaurados.
- A retomada não repete comandos após uma possível interrupção durante a aplicação; nesses estados, somente rollback é permitido.
- A política de retenção só calcula candidatos; nenhuma rotina remove backups automaticamente.
- O confinamento cobre os caminhos declarados pelo plano; um comando arbitrário pode escrever fora das raízes autorizadas se a revisão humana permitir argumentos inseguros.
- O módulo de transações permanece fisicamente em `src/backup.rs` nesta diff focada em segurança.
- Suporte a outras distribuições e layouts não testados não deve ser afirmado sem evidência.

## Próximo passo

Aguarde a revisão humana explícita do diff de `cachyos-boot-rescue/src/backup.rs` e mantenha qualquer trabalho de reparo real para a Fase 8. Testes automatizados usam somente arquivos temporários; hardware real não foi testado.
