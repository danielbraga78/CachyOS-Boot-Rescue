# Tratamento de erros

## Escopo

O crate usa o tipo central `cachyos_boot_rescue::Error` e o alias `Result<T>`.
O erro carrega contexto suficiente para diagnóstico, mas a apresentação padrão
ao usuário não inclui stack trace.

As categorias do enum `Error` são:

| Variante | Uso principal |
|---|---|
| `Config` | configuração ausente ou inválida |
| `Validation` | entrada ou argumento inválido |
| `Io` | falha de E/S com caminho e causa original |
| `Command` | comando não iniciado ou com resultado inválido |
| `Filesystem` | falha de filesystem, montagem ou permissão |
| `Detection` | falha de detecção de hardware, firmware ou partição |
| `Unsupported` | operação não suportada no ambiente |
| `OperationBlocked` | operação mutável bloqueada por outra operação |
| `InvalidState` | estado ou pré-condição inválida para a operação |
| `Internal` | falha interna inesperada ou falha de serialização |

A Fase 7 usa principalmente `InvalidState`, `Io` e `Command`. As demais
categorias permanecem disponíveis para os demais módulos.

## Princípios

- Falhas de pré-condição são explícitas e não são convertidas em sucesso.
- Erros de backup impedem que a transação avance para `BackedUp`.
- Erros de comando e validação preservam o erro original.
- Falhas de rollback não são ocultadas por um estado de sucesso.
- Avisos não fatais são separados de falhas fatais.
- Nenhum comando de reparo é repetido automaticamente após uma interrupção.

## Semântica da Fase 7

### Falha de preflight

A validação do plano e a avaliação das pré-condições ocorrem antes da transição
para `PreflightPassed`. Uma falha:

- não cria um backup válido;
- não registra `PreflightChecked`;
- não autoriza comandos;
- deixa a transação no estado anterior, normalmente `Planned`.

A raiz ou o journal podem ter sido materializados por uma chamada anterior; o
critério relevante é que não houve transição bem-sucedida para
`PreflightPassed`.

### Falha de integridade do backup

Se a origem não puder ser lida, a cópia divergir no checksum, o destino estiver
symlink ou o backup tiver sido adulterado:

- `create_backup` não conclui o backup válido;
- a transação não entra em `BackedUp`;
- `apply_step` recusa antes de executar qualquer comando;
- a divergência é informada com o caminho envolvido.

### Falha de comando

Falha de spawn, exit code não zero ou timeout retorna `Error::Command` como
erro primário e dispara rollback automático. O estado observado dos caminhos é
capturado antes do rollback quando possível. Argumentos de comando não são
registrados em log, e stderr é sanitizado antes de compor o erro ou o journal.

### Falha de validação posterior

Uma validação que não é satisfeita:

- registra `StepValidationFailed`;
- mantém a validação como erro primário;
- dispara rollback automático;
- não transita para `Validating`.

### Falha de rollback

Uma divergência de destino, hash de backup inválido, comando de rollback
falho, restauração incompleta ou hash restaurado divergente é fatal. O
resultado final é `Failed`, não `RolledBack`.

Os caminhos não revertidos aparecem em `RollbackResult.failed_paths`, com o
motivo. Falhas que não pertencem a um caminho específico aparecem em
`RollbackResult.failures`. O resultado mais recente fica disponível em
`Transaction::last_rollback_result()` mesmo quando `apply_step` retorna o erro
primário que iniciou o rollback.

### Falha de append terminal do journal

Em uma transição terminal, o evento terminal do journal é escrito primeiro e
o marker terminal é persistido depois. Se o append terminal falhar, a falha do
journal é preservada como erro primário ou agregada ao erro que iniciou a
operação, e o marker `Failed` é tentado. Se essa segunda gravação também
falhar, o marker anterior permanece e a falha é agregada ao resultado. A
reconciliação posterior falha fechada em qualquer conflito de estado terminal.

## Resultado do rollback

`RollbackResult` separa:

- `success`: todos os caminhos e comandos aplicáveis foram revertidos;
- `restored_paths`: caminhos restaurados ou removidos com sucesso;
- `failed_paths`: caminhos que não puderam ser revertidos, com motivo;
- `failures`: falhas de etapa ou de operação sem um único caminho;
- `warnings`: problemas não fatais;
- `original_error`: erro que originou a tentativa de rollback.

Uma falha fatal nunca vira apenas warning. Um warning isolado, como proprietário
não restaurado por falta de privilégios, não impede `success = true`.

## Preservação do erro original

O erro que iniciou o rollback permanece identificável:

- `apply_step` retorna o erro original de comando ou validação;
- `RollbackResult.original_error` preserva sua descrição;
- o journal registra a causa antes e durante o rollback;
- falhas adicionais são agregadas sem substituir a causa primária.

Isso evita que uma falha de restauração mascare o comando ou a validação que
originou a transação.

## Recuperação de journal

`Transaction::recover` distingue:

- JSONL completo com sequência monotônica: recuperável;
- última linha truncada: tolerada e descartável;
- JSON inválido no meio: erro;
- sequência não monotônica: erro;
- versão de manifest ou journal incompatível: erro;
- manifest de outra sessão ou fora da raiz: erro;
- marker de versão ou sessão incompatível: erro;
- marker symlink ou não regular: erro.

O marker `recovery-state.json` é reconciliado com o journal por uma matriz
exaustiva. Marker ausente continua válido para transações legadas; marcadores
terminais conflitantes são erro. Uma falha de recuperação não abre um modo
permissivo. O operador deve tratar a raiz como evidência preservada e decidir
manualmente como prosseguir.

## Referências

- [`Docs/modules/backup.md`](../modules/backup.md)
- [`Docs/safety/ROLLBACK.md`](../safety/ROLLBACK.md)
- [`Docs/safety/BACKUP_POLICY.md`](../safety/BACKUP_POLICY.md)
