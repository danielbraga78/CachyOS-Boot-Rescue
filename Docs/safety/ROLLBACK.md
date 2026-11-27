# Rollback da Fase 7

## Objetivo e invariantes

O rollback restaura somente o estado que a transação aplicou. Ele nunca:

- toca caminhos que pertencem apenas a etapas ainda não aplicadas;
- sobrescreve um destino alterado por outro escritor;
- declara `RolledBack` quando algum caminho ficou sem restauração;
- repete automaticamente um comando de reparo possivelmente parcial;
- executa uma mutação sem antes registrar a fase durável correspondente.

A API e os tipos estão descritos em [`Docs/modules/backup.md`](../modules/backup.md).

## Fluxo de estados

```text
Planned
  -> PreflightPassed
  -> BackedUp
  -> AwaitingConfirmation
  -> Applying
  -> Validating
  -> Applying (próxima etapa)
  -> Validating
  -> Committed
```

O rollback é solicitado a partir de `AwaitingConfirmation`, `Applying`,
`Validating` ou `RollingBack`:

```text
Applying | Validating | AwaitingConfirmation | RollingBack
  -> RollingBack
  -> RolledBack, se todo o escopo aplicável for revertido
  -> Failed, se houver qualquer falha fatal
```

`Committed`, `RolledBack` e `Failed` são terminais para a API transacional.
`Planned` e `PreflightPassed` não podem ser reabertos por `resume`.

O estado durável de recuperação não depende do journal: `recovery-state.json`
é gravado atomicamente com versão própria (`1`) e modo `0600`. A fase
`Applying` é gravada antes de `StepStarted` e de qualquer comando; a fase
`RollingBack` é gravada antes de qualquer comando de rollback ou restauração.
O journal continua sendo a trilha de auditoria.

## Escopo aplicado

O escopo do rollback é a união dos `affected_paths` das etapas registradas em
`applied_step_ids`. O journal persiste essa lista antes do evento `StepStarted`,
de modo que uma etapa interrompida possa ser incluída no escopo.

Uma etapa é registrada antes de seus comandos. Se um comando posterior falha, a
etapa permanece no escopo e seus arquivos podem ter sido alterados
parcialmente.

O manifest pode conter cópias de etapas futuras, mas elas não são restauradas
nem removidas até que essas etapas sejam aplicadas.

## Falha normal

Uma falha de spawn, exit code diferente de zero, timeout ou validação posterior
dispara uma tentativa automática de rollback:

1. o estado observado dos caminhos afetados é capturado quando possível;
2. o marker `RollingBack` é gravado antes de qualquer mutação de rollback;
3. as instruções de rollback das etapas aplicadas são executadas em ordem
   inversa;
4. cada caminho no escopo é comparado com seu último estado observado;
5. o backup é verificado;
6. o conteúdo original é restaurado por arquivo temporário e `rename`;
7. o hash restaurado é verificado;
8. proprietário, permissões e timestamps são reaplicados quando aplicável.

O erro original do comando ou da validação permanece o erro primário retornado.
Falhas adicionais do rollback são agregadas ao resultado e ao contexto do erro,
sem substituí-lo. O `RollbackResult` completo permanece disponível em
`Transaction::last_rollback_result()` para que o operador identifique caminhos
não restaurados e falhas não fatais.

## Recuperação após interrupção

O journal é JSONL append-only, com sequência monotônica e sincronização por
evento. Somente uma última linha truncada pode ser descartada; JSON inválido no
meio da sequência é erro.

`recovery-state.json` é reconciliado de forma exaustiva com o journal:

- marker ausente é aceito para transações legadas ou estados pré-mutáveis;
- marker `Applying` ou `RollingBack` com journal não terminal bloqueia
  reaplicação e permite somente rollback explícito;
- marker não terminal com journal terminal usa o estado terminal do journal;
- marker terminal com journal não terminal ou do mesmo estado terminal usa o
  marker;
- marcadores terminais diferentes são erro e exigem intervenção manual.

As duas listas `applied_step_ids` devem ser prefixos válidos do plano. A lista
do marker não pode ser menor que a do journal e pode incluir a etapa corrente
ainda não journalizada; o rollback usa essa lista conservadora. Marker de outra
sessão, versão incompatível ou symlink é recusado sem tocar no alvo externo.

`Transaction::recover` apenas lê e reconstrói o estado. `Transaction::resume`
cria uma nova transação em memória a partir dos artefatos duráveis:

- em `BackedUp` ou `AwaitingConfirmation`, uma nova confirmação é exigida antes
  de qualquer comando;
- em `Applying` ou `Validating`, comandos de reparo não podem ser repetidos;
  somente rollback explícito é permitido;
- em `RollingBack`, uma nova solicitação explícita pode concluir o rollback;
- estados terminais e pré-transacionais são recusados.

Essa política evita repetir um comando que pode ter sido aplicado parcialmente
antes da interrupção.

## Estado observado desconhecido

Se o processo foi interrompido durante um comando, pode não existir
`last_observed_state`. Nesse caso, o rollback é conservador:

- o estado atual deve ser igual ao estado original; ou
- qualquer diferença é tratada como divergência, o conteúdo atual é preservado
  e o caminho aparece em `failed_paths`.

O rollback nunca infere que uma alteração desconhecida é segura para sobrescrita.

## Divergência externa

Depois de uma aplicação bem-sucedida, o manifest registra o último estado
observado. Antes de restaurar, o módulo compara o estado atual com esse
registro. Se a restauração já tiver sido concluída antes de uma interrupção, o
estado atual pode coincidir com o estado original reconstruído pelo manifest
mesmo sem coincidir com o último estado observado. Nesse caso específico, o
caminho é tratado como já restaurado: ele entra em `restored_paths` e não é
sobrescrito.

Uma divergência inclui, entre outros:

- mudança do hash ou tamanho de arquivo;
- mudança de modo ou proprietário;
- troca de arquivo por diretório ou symlink;
- remoção do caminho;
- criação de um caminho que antes não existia.

Quando há divergência:

1. o conteúdo externo é preservado;
2. o caminho e o motivo entram em `RollbackResult.failed_paths`;
3. o rollback completo é considerado impossível;
4. a transação termina em `Failed`.

A idempotência acima cobre a restauração de arquivos. Comandos arbitrários de
rollback não são presumidos idempotentes e continuam exigindo revisão humana
antes de qualquer repetição.

## `RolledBack` versus `Failed`

`RolledBack` significa que todos os comandos de rollback e todos os caminhos no
escopo aplicável foram revertidos com sucesso.

`Failed` significa que ao menos um destes eventos ocorreu:

- um comando de rollback falhou;
- um backup necessário não pôde ser verificado;
- um caminho divergiu do estado observado;
- um caminho não pôde ser restaurado;
- a restauração não preservou o hash esperado;
- a captura do estado observado falhou.

A distinção é deliberada: um rollback parcial nunca é apresentado como completo.

## Avisos e falhas

`RollbackResult.warnings` contém problemas não fatais, como proprietário não
restaurado por falta de privilégios. Um aviso não impede `success = true`.

`failed_paths` e `failures` são fatais. Qualquer item nessas coleções impede
`RolledBack` e resulta em `Failed`.

## Ação do operador após `Failed`

Após `Failed`, o operador deve:

1. não repetir cegamente o reparo nem forçar nova escrita no destino;
2. preservar a raiz da transação, o manifest, o journal e o backup;
3. examinar `failed_paths`, `failures` e `original_error` em
   `last_rollback_result()`;
4. comparar o destino atual com o manifest e o backup preservado;
5. decidir explicitamente entre manter a alteração externa, restaurá-la
   manualmente ou corrigir o backup;
6. somente então encerrar a transação ou criar uma nova transação com um plano
   revisado.

O módulo não possui modo de força para sobrescrever conteúdo divergente.
