# Política de backup da Fase 7

## Finalidade

Esta política define o armazenamento, a verificação e a retenção dos backups
criados pelo mecanismo genérico de transações. A Fase 7 não implementa reparadores
de bootloader; os reparadores futuros devem consumir esta API.

A documentação da API está em [`Docs/modules/backup.md`](../modules/backup.md). O
fluxo de restauração está em [`ROLLBACK.md`](ROLLBACK.md).

## Escopo do backup

`Transaction::create_backup` só pode ser chamado depois de um preflight
aprovado. Antes de qualquer escrita, ele valida novamente a raiz privada da
transação e preserva cada caminho listado em `RepairStep.affected_paths` de
todas as etapas do plano:

- arquivos regulares são copiados e verificados por checksum;
- diretórios são registrados, mas não são copiados recursivamente;
- symlinks são registrados pelo destino literal, sem seguir o alvo;
- caminhos que não existiam antes são registrados para remoção durante o rollback;
- conteúdo de arquivos não é incorporado ao `manifest.json`.

Consequentemente, um diretório afetado não protege automaticamente seus filhos.
Cada arquivo que precise ser restaurado deve aparecer explicitamente no plano.

## Raiz privada da transação

A raiz da transação contém `plan.json`, `manifest.json`, `journal.jsonl` e as
cópias em `files/`.

- Uma raiz criada pelo módulo recebe modo `0700`.
- Uma raiz preexistente deve ser um diretório real, não um symlink, e não pode
  conceder permissões de grupo ou outros (`mode & 0o077 == 0`).
- O módulo não corrige permissões de uma raiz preexistente; ele a recusa.
- Arquivos de transação e diretórios internos são criados com modo `0600` e
  `0700`, respectivamente.
- A gravação de `plan.json` e `manifest.json` é atômica: um arquivo temporário é
  sincronizado e então substitui o destino.

A raiz privada é a fronteira de confiança do backup. Os testes usam
`tempfile::tempdir()` e nunca disks reais.

## Checksum estável

O checksum de conteúdo usa FNV-1a de 64 bits e é gravado no formato:

```text
fnv1a64:<16 dígitos hexadecimais minúsculos>
```

O cálculo é feito por streaming, em blocos de 8 KiB, para não carregar o arquivo
inteiro em memória. O mesmo formato é usado para a origem, para a cópia do backup
e para o conteúdo restaurado.

Esse checksum detecta corrupção acidental e divergência de cópia. Ele **não é um
MAC criptográfico** e não protege contra um atacante que consiga alterar o
manifest e a cópia dentro da mesma raiz privada. Por isso:

1. a raiz deve permanecer privada;
2. o backup é verificado novamente antes de aplicar uma etapa;
3. o backup é verificado novamente antes de restaurar um caminho.

## Integridade e atomicidade

Uma cópia só é publicada após:

1. escrita em arquivo temporário regular;
2. sincronização do arquivo;
3. cálculo do checksum da cópia;
4. comparação com o checksum da origem;
5. rename para o caminho relativo final;
6. sincronização do diretório.

Uma falha em qualquer etapa impede o sucesso de `create_backup`; a transação não
entra em `BackedUp` nem persiste um manifest apresentado como backup válido.

## Retenção

`BackupRetentionPolicy::candidates_to_remove` é uma função pura que apenas
**calcula candidatos** por idade e quantidade máxima.

- Ela não remove arquivos.
- Backups marcados como `in_progress` nunca são selecionados.
- Uma transação interrompida deve ser recuperada ou encerrada explicitamente
  antes de qualquer operação manual de limpeza.
- A remoção efetiva de backups é uma operação destrutiva e está **fora da Fase 7**.

## Limpeza manual

A limpeza manual deve ser executada por uma pessoa, somente após verificar:

- que a transação não está em andamento;
- que o backup não é necessário para recuperação ou rollback;
- o caminho exato do backup;
- a ausência de dependências entre backups e transações.

O módulo não oferece confirmação genérica, remoção em lote ou exclusão
automática.

## Armazenamento local

Os backups são locais. Não há cópia remota, upload, telemetria ou sincronização.
Mover ou copiar a raiz para outro local é uma ação manual e deve respeitar as
mesmas permissões privadas.
