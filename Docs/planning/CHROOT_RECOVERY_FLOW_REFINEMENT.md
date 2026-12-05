# Plano de refinamento do fluxo de chroot e recuperação

## Objetivo

Resolver, de forma sequencial e verificável, as inconformidades apontadas na
revisão independente do fluxo de montagem, reentrada no chroot e recuperação.
Este documento é somente um plano: não registra correções já implementadas nem
autoriza reparos em sistemas ou discos reais.

## Contexto do relato

Durante um teste em VM, o usuário confirmou a partição raiz com Enter porque
não percebeu como navegar até o alvo. A VM tinha somente um disco e o app
acabou usando a partição esperada. Depois, o usuário saiu do chroot com Esc,
abriu o diagnóstico e pressionou `r`; o app informou que era necessário um
chroot preparado e não iniciou a recuperação.

O log
`/home/daniel/Documentos/cachyos-boot-rescue-shutdown-20261204-220310.log`
contém apenas o resumo de encerramento da sessão e informa que 39 eventos foram
capturados. Não inclui os eventos individuais; portanto, não comprova teclas ou
transições específicas.

## Estado a confirmar antes de corrigir

A revisão independente reportou sete grupos de achados:

1. Possível divergência entre o plano de montagem exibido e o alvo usado na
   reentrada/reparação.
2. Possível corrida entre encerrar e recriar a task do chroot, com eventos de
   limpeza atrasados.
3. Falha confirmada de `cargo fmt --check` em um teste de
   `runtime/task_manager.rs`.
4. Falha de reentrada sem plano pode não ter feedback útil, e a tecla `c` pode
   aparecer sem uma montagem executada.
5. O caminho de recuperação após sair do chroot não é suficientemente
   descobrível.
6. Há testes que não verificam o texto que seus nomes prometem; um teste de
   reentrada pode iniciar código que tenta executar ferramentas de sistema.
7. A remoção de `cachyos-boot-rescue/.github/workflows/ci.yml` e o arquivo
   `LICENSE` não rastreado precisam de confirmação de escopo/autoria.

**Não assumir que todos os achados são bugs confirmados.** Em particular,
`leave_chroot()` aparenta limpar `active_mount_plan`, e o loop do `TaskManager`
aparenta aguardar o processamento de cada comando. A Fase 1 deve verificar
essas evidências contra o diff atual e reproduzir os interleavings antes de
qualquer refatoração. Se uma alegação não se confirmar, registrar a conclusão e
não introduzir mudança apenas para satisfazer a hipótese.

O vazamento de mounts parciais em `MountSession`, mencionado na revisão como
preexistente e fora do diff, fica fora deste plano, salvo se a investigação
demonstrar que é necessário para corrigir uma regressão introduzida pelo
trabalho.

## Arquivos potencialmente envolvidos

| Arquivo | Responsabilidade provável |
|---|---|
| `cachyos-boot-rescue/src/runtime/task_manager.rs` | Identidade do plano executado, validação do alvo, serialização e limpeza das tasks do chroot |
| `cachyos-boot-rescue/src/app/app.rs` | Aplicação de comandos e transições da UI durante reentrada |
| `cachyos-boot-rescue/src/app/commands.rs` | Contrato dos comandos de reentrada e recuperação |
| `cachyos-boot-rescue/src/app/events.rs` | Resultados de preparação, reentrada e limpeza |
| `cachyos-boot-rescue/src/app/reducer.rs` | Aplicação de eventos, descarte de eventos obsoletos e propagação de erros |
| `cachyos-boot-rescue/src/ui/screens/mount_review.rs` | Ação de reentrar e estado em que ela está disponível |
| `cachyos-boot-rescue/src/ui/components/help_footer.rs` | Ajuda contextual para montagem e reentrada |
| `cachyos-boot-rescue/src/ui/screens/error.rs` | Opções para recuperar de falha sem perder o caminho até a montagem |
| `cachyos-boot-rescue/src/ui/screens/mount_setup.rs` | Verificação visual da confirmação do alvo e das teclas disponíveis |
| `cachyos-boot-rescue/src/operations/chroot.rs` e `src/chroot/mod.rs` | Somente se a investigação exigir correlação ou controle adicional do ciclo de vida |

O conjunto final deve ser reduzido ao necessário após a Fase 1. Preservar todas
as mudanças locais preexistentes e não relacionadas.

## Plano de execução

### Fase 1 — Triagem, reprodução e formatação

- [ ] Registrar o `git status --short` e inspecionar o diff completo antes de
  qualquer edição; distinguir alterações preexistentes das relacionadas ao
  agente anterior.
- [ ] Verificar os achados 1 e 2 contra o fluxo atual de comandos, eventos,
  limpeza de `active_mount_plan` e serialização do `TaskManager`.
- [ ] Construir reproduções determinísticas para os cenários que permanecerem
  plausíveis; classificar cada achado como confirmado, falso positivo ou
  inconclusivo.
- [ ] Investigar a remoção do workflow aninhado e o `LICENSE` não rastreado.
  Não restaurar, apagar ou incorporar esses arquivos sem confirmar que estão
  no escopo.
- [ ] Corrigir exclusivamente a formatação reportada no teste de
  `task_manager.rs`.
- **Verificação:** reproduções mínimas registradas; `cargo fmt --check` passa;
  nenhum arquivo não relacionado é alterado.
- **Gate:** só iniciar a fase seguinte depois de separar bugs comprovados de
  hipóteses descartadas.

### Fase 2 — Consistência entre o plano revisado e o alvo real

- [ ] Se o achado 1 for confirmado, estabelecer uma fonte confiável para
  identificar o plano e a raiz realmente montados, distinta de um plano apenas
  construído ou exibido.
- [ ] Antes de reentrar, validar que o plano apresentado ao usuário corresponde
  ao plano executado e ao alvo ainda montado.
- [ ] Bloquear a reentrada se a seleção/plano mudou, a montagem falhou ou a
  identidade do alvo não puder ser confirmada; apresentar uma instrução clara
  para voltar a montar/revisar.
- [ ] Não corrigir divergência mantendo um `active_mount_plan` obsoleto ou
  marcando como preparado um chroot que não existe.
- [ ] Adicionar testes para alvo A → seleção/plano B, falha de montagem e
  tentativa de reentrada. Usar fixtures, mocks e diretórios temporários.
- **Verificação:** os testes demonstram que a aplicação nunca abre nem repara
  o alvo A enquanto a UI apresenta B. Se a reprodução não existir, registrar
  a evidência sem mudanças especulativas.

### Fase 3 — Serialização do encerramento e da reentrada

- [ ] Se o achado 2 for confirmado, correlacionar os resultados de
  preparação/limpeza ao ciclo de vida ou à operação que os iniciou.
- [ ] Impedir que uma nova task de chroot seja iniciada antes do término e da
  limpeza da anterior.
- [ ] Fazer o reducer ignorar resultados atrasados que pertençam a um ciclo de
  vida antigo, sem ignorar falhas da operação atual.
- [ ] Manter a prontidão falsa durante encerramento e preparação; defini-la
  como verdadeira somente após confirmação bem-sucedida do runtime.
- [ ] Criar testes determinísticos de interleaving leave → reenter e eventos
  atrasados, com sincronização controlada e sem executar `findmnt`, `mount` ou
  chroot real.
- **Verificação:** não há tasks concorrentes/órfãs, transição de UI causada por
  evento obsoleto nem reparo permitido sem os pseudo-filesystems prontos.

### Fase 4 — Falhas explícitas e caminho de recuperação compreensível

- [ ] Remover a transição otimista para `ChrootActive` antes de o runtime
  confirmar a reentrada.
- [ ] Preservar e apresentar o resultado de falha ao reentrar ou ao limpar;
  não descartar o `Result` de eventos de chroot.
- [ ] Não oferecer `c` quando não há plano efetivamente montado ou quando a
  operação está em encerramento/preparação.
- [ ] Se `r` for solicitado sem chroot válido, explicar o requisito e oferecer
  caminho explícito de volta à montagem/reentrada. Preservar o diagnóstico
  quando seguro e não iniciar reparo automaticamente.
- [ ] Manter as validações, backup, revisão/confirmação explícita, execução
  transacional, validação pós-reparo e rollback.
- [ ] Acrescentar testes de UI/reducer para ausência de plano, montagem
  malsucedida, falha de preparação e recuperação bem-sucedida.
- **Verificação:** cada falha tem feedback visível e ação possível; nenhum
  caminho contorna os guards ou executa reparo sem confirmação.

### Fase 5 — Confiabilidade e segurança dos testes

- [ ] Refatorar o teste `reenter_chroot_spawns_task_when_plan_exists` para não
  iniciar comandos de sistema nem depender de um caminho aleatório inexistente
  como proteção incidental.
- [ ] Usar mocks/adaptadores injetáveis ou uma fronteira de teste equivalente
  para simular preparação, limpeza, sucesso e falha do chroot.
- [ ] Fazer `confirm_root_shows_explicit_target_and_valid_keys` renderizar a
  tela e verificar o texto que promete validar.
- [ ] Remover assertivas que não exercitam o contrato pretendido e cobrir
  regressões comportamentais, não apenas detalhes de implementação.
- **Verificação:** os testes de storage/chroot usam somente fixtures, mocks ou
  diretórios temporários; testes focados falham sem as correções.

### Fase 6 — Auditoria final e prontidão para revisão humana

- [ ] Revisar o diff completo, confirmando escopo, estado dos mounts/chroot,
  estados da UI, concorrência, erros e rollback.
- [ ] Confirmar com o responsável a intenção da remoção do workflow aninhado e
  o destino do `LICENSE`; preservar alterações de terceiros/preexistentes.
- [ ] Executar na raiz `cachyos-boot-rescue/`:
  - `cargo fmt --check`
  - `cargo clippy --all-targets --all-features -- -D warnings`
  - `cargo test --all-targets`
  - `cargo build --locked`
- [ ] Verificar o job MSRV da CI com Rust 1.99.0 para build e testes; declarar
  claramente se não for possível executá-lo.
- [ ] Se houver VM descartável disponível, validar manualmente com mais de um
  alvo candidato, sem usar discos/sistemas reais do usuário.
- [ ] Atualizar `Docs/ai/CURRENT_STATUS.md` apenas se houver nova evidência que
  altere o status registrado.
- **Critério de saída:** diff revisado por pessoa, verificações informadas,
  limitações explícitas, alterações necessárias prontas para o próximo commit
  e nenhum commit criado.

## Rollback e limites

1. Fazer mudanças pequenas por fase e verificar o diff após cada uma.
2. Se uma fase falhar, reverter somente os hunks introduzidos nela; nunca usar
   reset/checkout amplo.
3. Não alterar flags para simular montagens ou chroot preparados.
4. Não modificar arquivos preexistentes ou de autoria incerta sem esclarecer
   seu escopo.
5. Nenhum teste deve tocar discos reais, montar partições reais, alterar
   EFI/NVRAM ou executar um chroot real.
