# Fase 7 — Encerramento por critérios de aceitação

**Data:** 2026-11-20  
**Status:** implementação em andamento; design M2 aprovado  
**Escopo:** Fase 7 (Prompts 7A e 7B) — sem iniciar a Fase 8.

## 1. Intenção e porquê

O núcleo genérico da Fase 7 já está implementado e o baseline atual passa em **291
testes nos alvos**, sem falhas. O trabalho local inclui backup confinado, confirmação
vinculada ao fingerprint do plano, journal JSONL durável, timeout de comandos,
restauração por hash e tela TUI de revisão.

A revisão contra o roadmap canônico mostra, porém, que a Fase 7 ainda não pode ser
declarada concluída:

1. os testes de falhas injetadas exigidos pelo Prompt 7B estão misturados aos testes
   unitários de `src/backup.rs`, e não em arquivos de integração separados;
2. o backup é verificado durante o rollback, mas não é verificado novamente antes de
   uma etapa mutável ser executada;
3. o rollback restaura o manifest inteiro, inclusive caminhos de etapas que ainda não
   foram aplicadas;
4. a restauração não compara o destino com o último estado observado depois da
   aplicação, podendo sobrescrever uma alteração externa concorrente;
5. a etapa não declara nem executa uma validação posterior;
6. o preflight só representa existência de caminhos, ausência de caminhos e existência
   de comandos; não há tipos estruturados para mountpoint, espaço livre, destino
   gravável ou conflito entre caminhos;
7. os caminhos afetados não são confinados a uma raiz de instalação autorizada;
8. faltam os documentos de segurança/erro e os schemas de persistência exigidos pelo
   Prompt 7A.

O objetivo deste trabalho é fechar esses pontos com **TDD**, sem conectar reparadores
reais e sem tocar disco, ESP, NVRAM ou `/boot` em testes.

## 2. Contexto verificado

| Item | Evidência atual |
|---|---|
| Motor transacional | `cachyos-boot-rescue/src/backup.rs`, exposto como `operations::backup` |
| Preflight | `run_preflight` e `check_precondition` verificam apenas caminhos e comandos |
| Backup | `create_backup` copia o arquivo e guarda o hash do original, mas não compara o hash da cópia |
| Aplicação | `apply_step` aceita o passo pelo id e exige confirmação/fingerprint |
| Rollback | `restore_from_backup` percorre todos os registros do manifest |
| Validação posterior | `RepairStep` não possui campo de validação; `Validating` não executa checks |
| Recuperação | `recover`/`resume` reconstroem o journal; estados interrompidos bloqueiam reaplicação |
| TUI | `src/ui/screens/transaction_review.rs` mostra plano e não executa comandos |
| Testes da Fase 7 | 26 testes inline em `src/backup.rs`; nenhum `tests/backup*.rs` |
| Baseline | `cargo test --all-targets`: 291 testes, 0 falhas |
| Roadmap | `Docs/planning/CACHYOS_BOOT_RESCUE_10_PHASES_PROMPTS.md`, Prompts 7A e 7B |

O scanner de hazards indicado pela skill poka-yoke não está instalado no ambiente
(a pasta da skill contém apenas `SKILL.md`); a análise de hazards abaixo foi feita
manualmente sobre o código real.

## 3. Objetivos

1. Criar uma suíte de integração separada, cobrindo falhas injetadas em cada estado
   recuperável, integridade do backup, divergência do destino e resultados de rollback.
2. Impedir que uma etapa seja executada se qualquer backup necessário estiver ausente,
   corrompido, trocado por symlink ou com hash divergente.
3. Limpar o rollback ao escopo realmente aplicado, sem tocar caminhos de etapas ainda
   não executadas.
4. Detectar alterações externas no destino depois do último estado observado e recusar
   a sobrescrita, reporting o caminho como não revertido.
5. Tornar a validação posterior uma parte obrigatória do tipo de etapa mutável e
   executá-la antes de aceitar a etapa.
6. Representar preflight como requisitos tipados, incluindo instalação autorizada,
   mountpoint, espaço livre, destino gravável e ausência de conflito.
7. Confinir caminhos afetados e de rollback às raízes autorizadas do plano.
8. Persistir estado suficiente para recuperação e rollback após interrupção.
9. Criar os documentos e schemas canônicos exigidos pelo Prompt 7A.
10. Atualizar o status da Fase 7 somente após todos os critérios passarem e uma pessoa
    revisar o diff de `src/backup.rs`.

## 4. Não objetivos

- Não implementar GRUB, Limine, initramfs, NVRAM ou qualquer reparador da Fase 8.
- Não executar operações mutáveis contra disco real, ESP ou `/boot`.
- Não executar remoção automática de backups.
- Não implementar desbloqueio LUKS.
- Não refatorar o monólito `src/backup.rs` em módulos menores nesta mudança; isso
  aumentaria o diff e dificultaria a revisão de segurança exigida pelo repositório.
- Não transformar confirmação genérica de sessão em autorização de operação.
- Não alegar compatibilidade com hardware real a partir de testes com fixtures.

## 5. Anti-objetivos

- **Não silenciar:** não ocultar falhas de preflight, validação, backup ou rollback.
- **Não confiar em documentação como dispositivo de segurança:** as invariantes críticas
  serão impostas pela API e por testes executáveis.
- **Não ampliar a autorização:** uma confirmação continua vinculada ao fingerprint
  exato do plano e a uma única transação.
- **Não restaurar cegamente:** conteúdo externo não pode ser sobrescrito apenas porque
  existe uma cópia antiga no backup.
- **Não transformar “rollback parcial” em “rollback completo”.** O estado final será
  `RolledBack` apenas se todo o escopo aplicável tiver sido revertido.

## 6. Restrições

- `AGENTS.md`: diagnóstico antes de reparo; leitura como padrão; autorização explícita
  para mutações; fixtures/temporários para armazenamento; revisão humana do diff de
  `src/backup.rs`.
- Prompts 7A e 7B do roadmap canônico.
- Rust edition 2024, MSRV 1.99.0.
- Sem shell: comandos continuam sendo executados como binário + argumentos separados.
- Nenhuma dependência é necessária para a semântica principal. Se espaço livre exigir
  `statvfs`, `libc` será adicionada como dependência direta; ela já está no lockfile.
- A API pública pode evoluir durante a Fase 7, pois a crate está em `0.1.0` e não há
  consumidor externo registrado no repositório.

## 7. Abordagens consideradas

### 7.1 Escopo do encerramento

| Opção | Prós | Contras | Escolha |
|---|---|---|---|
| **A. Testes externos primeiro + correções mínimas + documentação** | Fecha lacunas literais do roadmap; evidencia regressões; preserva o restante do trabalho local | Exige revisar e possivelmente ajustar a API de backup | **Escolhida** |
| B. Endurecer apenas `src/backup.rs` e manter os testes inline | Menor diff de produção | Não cumpre o Prompt 7B; testes de caracterização ficam acoplados aos internais | Rejeitada |
| C. Fechar a fase apenas com documentação | Rápido e sem risco de API | Declara critérios não implementados como atendidos | Rejeitada |

### 7.2 Representação do preflight

| Opção | Prós | Contras | Escolha |
|---|---|---|---|
| **A. Enum discriminado `PreflightRequirement`** | Cada verificável tem um tipo próprio; requisitos contraditórios são rejeitados na fronteira; extensível sem listas paralelas | Migração da API pública de `Precondition` | **Escolhida** |
| B. Acrescentar listas a `Precondition` | Menor churn textual | Mantém uma bolsa de campos opcionais e permite combinações contraditórias | Rejeitada |
| C. Delegar todo preflight a callbacks externos | Extensível | Torna a segurança dependente de callbacks não verificados e difficulta recuperação | Rejeitada |

### 7.3 Integridade e destino

| Opção | Prós | Contras | Escolha |
|---|---|---|---|
| **A. Fingerprint estável persistido + escopo de rollback** | Detecta backup adulterado e alteração externa; survive a reinicialização | Atualiza manifest/journal e exige migração do formato em andamento | **Escolhida** |
| B. Hash apenas em memória | Menor persistência | Perde a proteção após crash e depende do algoritmo não estável do `DefaultHasher` | Rejeitada |
| C. Confiar apenas no hash do backup | Detecta corrupção do backup | Não impede sobrescrita de alteração externa nem restauração fora do escopo | Rejeitada |

### 7.4 Raiz autorizada

| Opção | Prós | Contras | Escolha |
|---|---|---|---|
| **A. Raízes autorizados no `RepairPlan`, validadas no preflight** | Impede que caminhos afetados escapem da instalação selecionada | Atualiza planos e testes | **Escolhida** |
| B. Inferir a raiz pelo primeiro path | API simples | Depende de convenção e permite人选 caminho externo | Rejeitada |
| C. Documentar que o chamador deve validar | Sem mudança de API | É rung zero; o erro continua possível | Rejeitada |

## 8. Desenho

### 8.1 Suíte externa de falhas

Será criado `cachyos-boot-rescue/tests/backup_tests.rs`, usando somente
`tempfile::tempdir()` e comandos sem escrita fora do diretório temporário.

A suíte caracterizará e exigirá:

1. pré-condições contraditórias são rejeitadas antes de criar o diretório do backup;
2. etapa mutável sem validação posterior é rejeitada no preflight;
3. caminho afetado fora da raiz autorizada é rejeitado;
4. caminho com symlink no diretório pai que escape da raiz autorizada é rejeitado;
5. backup adulterado após a criação impede `apply_step` e nenhum comando roda;
6. backup substituído por symlink impede `apply_step`;
7. falha de comando após alteração parcial restaura o arquivo e retorna `RolledBack`;
8. falha de spawn restaura o arquivo e retorna `RolledBack`;
9. timeout restaura o arquivo e retorna `RolledBack`;
10. validação posterior falha e dispara rollback;
11. divergência externa depois da aplicação não é sobrescrita e resulta em `Failed`
    com caminho claro em `failed_paths`;
12. rollback após a primeira etapa não toca caminhos de etapas posteriores;
13. recuperação em `BackedUp`/`AwaitingConfirmation` exige nova confirmação;
14. recuperação em `Applying`/`Validating` bloqueia reexecuação e permite rollback;
15. recuperação em `RollingBack` permite concluir o rollback;
16. estados terminais não são reabertos por `resume`;
17. journal truncado no fim é recuperado; JSON inválido no meio é erro;
18. conteúdo do manifest não contém segredo inserido apenas em notas/metadados.

### 8.2 Requisitos tipados de preflight

A API pública usará um enum discriminado:

```rust
pub enum PreflightRequirement {
    PathExists { path: PathBuf },
    PathAbsent { path: PathBuf },
    CommandExists { command: String },
    MountPoint { path: PathBuf },
    WritablePath { path: PathBuf },
    FreeSpace { path: PathBuf, minimum_bytes: u64 },
}
```

`Precondition` terá `description` e `requirements: Vec<PreflightRequirement>`.

Regras:

- `PathExists` e `PathAbsent` para o mesmo caminho no mesmo preflight são conflito e
  rejeitados.
- `MountPoint` valida o ponto exato em `/proc/self/mountinfo`.
- `WritablePath` resolve o ancestral existente mais próximo, valida acesso de escrita
  e rejeita filesystem montado somente leitura.
- `FreeSpace` usa `statvfs` e compara espaço disponível com `minimum_bytes`.
- Os requirements globais e os da etapa são executados no preflight e reexecutados no
  momento da aplicação da etapa.

### 8.3 Raízes autorizadas e plano

`RepairPlan` ganhará `authorized_roots: Vec<PathBuf>`.

Regras:

- um plano com etapa mutável precisa de ao menos uma raiz autorizada;
- cada `affected_path` e cada `restore_path` de rollback precisa estar dentro de uma
  raiz autorizada;
- o diretório pai é canonicalizado sem seguir o componente final; se escapar da raiz,
  o caminho é recusado;
- o componente final pode ser symlink, mas seu conteúdo nunca é copiado e o destino
  literal é preservado;
- sobreposição entre caminhos afetados (duplicado, ancestral ou descendente) é conflito
  de rollback e rejeitada;
- todo `restore_path` deve estar coberto pelos `affected_paths` da mesma etapa;
- comandos permanecem visíveis na revisão TUI. A API não pode provar que um binário
  arbitrário respeita a raiz; essa limitação fica explícita na documentação.

### 8.4 Etapa e validação posterior

`RepairStep` ganhará:

```rust
pub validation: Option<StepValidation>;

pub struct StepValidation {
    pub description: String,
    pub requirements: Vec<PreflightRequirement>,
}
```

Regras:

- uma etapa com comandos mutáveis exige `validation: Some(...)` no preflight;
- uma etapa somente leitura pode declarar validação, mas ela não autoriza mutação;
- depois dos comandos, a validação é executada antes da transição para `Validating`;
- falha de validação dispara rollback automático e preserva o erro original;
- a TUI mostra a validação e seu resultado esperado.

### 8.5 Fingerprint estável e estado observado

O hash atual com `DefaultHasher` será substituído por um algoritmo estável
documentado, sem depender da versão do standard library. O formato persistido será
versionado.

O manifest registrará, por caminho, o estado original e o último estado observado
depois da aplicação:

```rust
pub enum PathState {
    Missing,
    File { hash: String, size: u64 },
    Directory,
    Symlink { target: PathBuf },
}
```

Regras:

- o hash será calculado em streaming, sem carregar o arquivo inteiro em memória;
- após uma etapa bem-sucedida, o estado atual dos caminhos afetados será persistido
  atomicamente antes do evento `StepApplied`;
- antes de restaurar, o estado atual será comparado ao último estado observado;
- se divergir, o caminho **não será sobrescrito** e irá para `failed_paths` com motivo
  explícito;
- se não houver estado observado porque o processo caiu durante o comando, o caminho
  que não corresponde ao estado original será tratado como divergência conservadora,
  salvo se o fluxo normal de falha tiver capturado o estado imediatamente após a
  falha;
- o escopo do rollback será a união dos `affected_paths` das etapas aplicadas, não o
  manifest inteiro.

### 8.6 Integridade do backup

`create_backup` passará a:

1. copiar o arquivo para um temporário no diretório de backup;
2. sincronizar o temporário;
3. renomear atomicamente para o caminho final;
4. calcular o hash da cópia;
5. comparar com o hash da origem;
6. somente então persistir o manifest e entrar em `BackedUp`.

`apply_step` repetirá a verificação de todos os backups necessários à etapa:

- o backup deve ser arquivo regular, não symlink;
- deve estar confinado sob a raiz da transação;
- seu hash deve coincidir com o manifest.

A cópia inválida impede execução; não há “tentar novamente” implícito.

### 8.7 Journal e recuperação

O formato do journal será versionado. Cada evento manterá `sequence`, `session_id`,
estado, timestamp e resultado.

Correções necessárias:

- `RollingBack` será registrado como início do rollback, não como rollback concluído;
- a conclusão do rollback só será registrada depois do resultado;
- o estado das etapas aplicadas e o último estado observado serão persistidos antes
  de `StepApplied`;
- JSON inválido no meio do journal continuará sendo erro; somente a última linha
  truncada será descartável;
- `resume` continuará exigindo nova confirmação antes de aplicar comandos.

#### 8.7.1 Estado recuperável durável fora do journal — M2

A revisão de aceitação encontrou um defeito de classe no modelo anterior: o journal
era a única fonte durável do estado. Quando o append do journal falhava durante o
rollback, `try_transition` restaurava o estado em memória e a restauração dos
arquivos continuava, mas o último evento durável podia permanecer em `Applying`.
Depois de uma interrupção, a recuperação não distinguia “comando possivelmente
parcial” de “rollback já executado, mas sem evento final”, embora os destinos
pudessem já estar restaurados.

A causa não é uma linha isolada: a invariável “nenhum comando mutável ocorre sem
estado durável” não tinha dispositivo próprio. Um journal com falha de I/O é,
por definição, um destino que não pode ser usado simultaneamente como registro
obrigatório e como mecanismo de recuperação.

Foram comparadas três correções:

| Opção | Prós | Contras | Escolha |
|---|---|---|---|
| **A. Marker de recuperação separado, atômico e versionado** | Sobrevive à falha de append do journal; separa estado de recuperação de trilha de auditoria; permite uma matriz de reconciliação explícita | Acrescenta um artefato e uma fonte que precisa ser reconciliada com o journal | **Escolhida** |
| B. Reusar o manifest | Evita um arquivo | Mistura conteúdo do backup com controle; a falha de persistência do manifest pode perder backup e recuperação juntos | Rejeitada |
| C. Manter somente o journal e documentar a limitação | Menor diff | Não fecha a classe: a falha do próprio journal continua sem destino durável inequívoco | Rejeitada |

#### Formato e fronteira de confiança

O marker será `recovery-state.json`, gravado na raiz privada da transação com
permissões `0600`. Ele terá formato próprio e versionado, sem reutilizar
implicitamente `BACKUP_FORMAT_VERSION`:

```rust
struct PersistedRecoveryState {
    format_version: u32,       // RECOVERY_STATE_VERSION = 1
    session_id: String,
    phase: RecoveryPhase,
    applied_step_ids: Vec<String>,
    updated_at: String,        // RFC 3339
}

enum RecoveryPhase {
    Applying,
    RollingBack,
    RolledBack,
    Failed,
    Committed,
}
```

A gravação será atômica: arquivo temporário exclusivo `O_EXCL`, `fsync` do
arquivo, `renameat` relativo ao descritor da raiz e `fsync` do diretório. A
leitura usará `openat(..., O_NOFOLLOW)`, exigirá arquivo regular e validará
versão, sessão e prefixo de `applied_step_ids`. O marker não autentica a raiz:
a raiz privada `0700` continua sendo a fronteira de confiança.

#### Ordem obrigatória das gravações

O marker será um registro write-ahead da fase mutável:

1. antes de `StepStarted` e antes de qualquer comando da etapa, gravar
   `Applying` com a etapa incluída em `applied_step_ids`;
2. antes de qualquer comando de rollback ou restauração, gravar `RollingBack`;
3. em transição terminal, appendar primeiro o evento terminal ao journal e,
   depois, persistir o marker terminal correspondente;
4. se o append terminal do journal falhar, persistir `Failed`; se a gravação
   desse marker também falhar, o marker anterior permanece e a falha é
   agregada ao resultado;
5. depois de `Committed`, o journal terminal precede o marker `Committed`.

A ordem das etapas 3–5 cria apenas janelas de crash conhecidas. Um evento
terminal no journal pode preceder o marker terminal; nesse caso, o journal
indica que a transição já era durável. A falha do journal na etapa 4 nunca
deixa o marker em `Applying`.

#### Reconciliação entre marker e journal

Uma única função exaustiva reconciliará os dois artefatos; combinações não
listadas serão erro, não fallback permissivo:

| Marker | Journal | Estado recuperado | Operação permitida |
|---|---|---|---|
| ausente | ausente/legado | estado do journal | conforme o estado do journal |
| `Applying` | não terminal | `Applying`; reaplicação bloqueada | somente rollback explícito |
| `RollingBack` | não terminal | `RollingBack`; reaplicação bloqueada | somente rollback explícito |
| `Applying` ou `RollingBack` | terminal | estado terminal do journal | nenhuma operação mutável |
| terminal | não terminal ou mesmo terminal | estado terminal do marker | nenhuma operação mutável |
| terminal diferente | terminal diferente | erro de conflito | intervenção manual |

O marker ausente permanece válido para transações antigas e para estados
pré-mutáveis. Depois que uma transação nova inicia uma etapa mutável, o marker
passa a ser obrigatório. Uma falha ao gravar `Applying` impede a execução do
comando e a etapa não entra no escopo aplicado; uma falha ao gravar
`RollingBack` não impede a tentativa de rollback, mas mantém a recuperação no
estado conservador anterior.

As duas listas de etapas também serão reconciliadas. Ambas devem ser prefixos
válidos do plano. Quando o marker existe, sua lista não pode ser menor que a
lista do journal, pois o marker é gravado antes do evento write-ahead; ela pode
conter a etapa corrente que ainda não foi journalizada. A reconciliação usa a
lista do marker para conservar o maior escopo possivelmente aplicado. Listas
incompatíveis são erro de conflito.

O journal continuará sendo a trilha de auditoria. JSON inválido, versão
incompatível, sessão divergente ou prefixo inválido de etapas continuam sendo
erro; o marker não transforma corrupção do journal em autorização. O marker
resolve a indisponibilidade do **append**, não a destruição ou adulteração do
journal.

#### Idempotência conservadora do rollback

Uma retomada com marker `RollingBack` não pode declarar divergência quando o
destino já coincide com o estado original: esse caminho é tratado como já
restaurado. Isso evita que um crash depois da restauração, mas antes do marker
terminal, produza uma falsa divergência. Comandos de rollback arbitrários não
são presumidos idempotentes; eles continuam visíveis para a revisão humana e
podem exigir intervenção manual se o operador repetir a transação.

#### Dispositivos contra erros de operação

| Hazard | Dispositivo | Rung |
|---|---|---|
| Executar comando sem marker durável | `Applying`/`RollingBack` gravado antes do passo; falha impede o comando | 1 |
| Interpretar marker e journal por flags diferentes | reconciliação exaustiva; conflito terminal falha fechado | 1 |
| Confundir rollback concluído com `Applying` | marker terminal independente do journal | 1 |
| Aceitar marker de outra sessão/versão | validação na fronteira de recuperação | 1 |
| Repetir restauração já concluída | estado original é aceito como destino já restaurado | 1 |
| Confundir marker com auditoria completa | journal continua obrigatório para detectar corrupção | 2/3 |

Limites deliberados: o marker não protege contra um atacante capaz de reescrever
todos os artefatos da raiz; a identidade `dev+ino` continua sendo defesa
complementar, não autenticação; comandos de rollback fornecidos pelo plano não
são automaticamente idempotentes.

#### Testes de aceitação M2

A implementação exigirá, no mínimo:

1. falha de append do journal durante rollback deixa um marker terminal
   inequívoco e `recover` não retorna `Applying`;
2. falha de gravação do marker `Applying` impede qualquer comando;
3. marker `RollingBack` permite somente rollback, nunca reaplicação;
4. marker `RolledBack`, `Failed` e `Committed` são terminais na recuperação;
5. marker de outra sessão ou de versão incompatível é recusado;
6. marker symlink é recusado sem tocar no alvo externo;
7. journal terminal com marker não terminal usa o journal;
8. marker terminal com journal não terminal usa o marker;
9. marcadores terminais conflitantes são recusados;
10. destino já igual ao estado original não é declarado divergente na retomada;
11. a suíte completa e os quatro gates obrigatórios continuam passando.

Todos os testes usarão somente `tempfile::tempdir()` e fixtures temporárias.

### 8.8 Rollback e estados finais

O rollback:

1. limita o escopo às etapas aplicadas;
2. executa comandos de rollback em ordem inversa, com timeout;
3. compara cada destino com o último estado observado;
4. restaura atomicamente apenas caminhos compatíveis;
5. remove somente caminhos criados dentro do escopo aplicado;
6. agrega avisos não fatais e falhas fatais.

`RolledBack` significa rollback completo. Qualquer caminho não restaurado, comando de
rollback falho ou divergência de destino resulta em `Failed`, com lista explícita.

### 8.9 Documentação e schemas

Novos documentos canônicos:

- `Docs/safety/BACKUP_POLICY.md` — escopo, retenção calculada, backup em andamento;
- `Docs/safety/ROLLBACK.md` — estados, interrupção, divergências e escalonamento;
- `Docs/safety/DESTRUCTIVE_OPERATIONS.md` — confirmação, autorização e limites;
- `Docs/architecture/ERROR_HANDLING.md` — categorias de erro e semântica de rollback.

Novos schemas JSON Draft 2020-12:

- `Docs/schemas/backup/repair-plan.schema.json`;
- `Docs/schemas/backup/backup-manifest.schema.json`;
- `Docs/schemas/backup/journal-record.schema.json`;
- `Docs/schemas/backup/recovery-state.schema.json`.

Os schemas refletirão o formato realmente persistido, inclusive campos versionados.
`Docs/modules/backup.md`, `Docs/ai/DOCUMENTATION_MAP.md`, `Docs/README.md` e
`Docs/ai/CURRENT_STATUS.md` serão atualizados somente com comportamento verificado.

### 8.10 Poka-yoke: hazards e dispositivos

| Hazard | Dispositivo atual | Dispositivo final | Rung |
|---|---|---|---|
| Executar sem backup/confirmação | API recusa | API recusa + teste externo | 1 → 1 |
| Usar backup adulterado | Detecta só no rollback | Gate de integridade antes de `apply_step` | 3 → 1 |
| Restaurar caminho de etapa não aplicada | Não há gate | Escopo derivado das etapas aplicadas | 0/3 → 1 |
| Sobrescrever alteração externa | Não há gate | Comparação com estado observado; recusa de sobrescrita | 0 → 1 |
| Aplicar etapa sem validação | Campo nem existe | Preflight exige validação para etapa mutável | 0 → 1 |
| Usar caminho fora da instalação | Não há raiz authorized | `RepairPlan.authorized_roots` + confinamento | 0 → 1 |
| Preflight contraditório | Não representável | Enum discriminado + validação de conflito | 1 → 1 |
| Plano alterado após confirmação | Fingerprint | Fingerprint + teste externo | 1 → 1 |

Limites deliberadamente mantidos:

- um comando arbitrário pode escrever fora da raiz; a revisão humana do comando é a
  salvaguarda;
- um escritor concorrente durante a execução do comando é indistinguível do efeito do
  próprio comando; o último estado observado passa a definir a propriedade do estado;
- diretórios não são copiados recursivamente;
- a política de retenção apenas calcula candidatos e não apaga;
- symlinks são preservados literalmente, sem seguir o alvo.

## 9. Estratégia de testes

A implementação segue RED → GREEN → REFACTOR:

1. criar `tests/backup_tests.rs` com a matriz da §8.1;
2. executar o teste focado e confirmar a falha esperada;
3. implementar apenas a production code necessária;
4. executar o teste e a suíte do módulo;
5. refatorar sem alterar comportamento;
6. ao final, executar as quatro verificações obrigatórias do crate.

Todos os testes de armazenamento usam diretórios temporários. Nenhum teste toca
`/boot`, `/etc`, ESP, NVRAM ou disco real.

## 10. Critérios de aceitação do encerramento

- [ ] A suíte externa Prompt 7B existe e cobre os estados recuperáveis.
- [ ] Nenhuma etapa mutável roda com backup ausente/adulterado.
- [ ] O rollback não toca caminhos de etapas não aplicadas.
- [ ] Alteração externa após a aplicação não é sobrescrita.
- [ ] Validação posterior é obrigatória e executada.
- [ ] Caminhos e rollback são confinados às raízes autorizadas.
- [ ] Preflight tipado cobre os requisitos do Prompt 7A.
- [ ] Documentos e schemas exigidos existem e correspondem ao código.
- [ ] `cargo fmt --check` passa.
- [ ] `cargo clippy --all-targets --all-features -- -D warnings` passa.
- [ ] `cargo test --all-targets` passa.
- [ ] `cargo build --locked` passa.
- [ ] Uma pessoa revisou o diff de `src/backup.rs` antes da integração.

## 11. O que fica para o implementador

Decisões já tomadas:

- suíte externa em `tests/backup_tests.rs`;
- preflight por enum discriminado;
- raízes autorizadas no plano;
- validação posterior obrigatória para etapa mutável;
- fingerprint estável e estado observado persistido;
- rollback limitado às etapas aplicadas;
- documentação e schemas listados acima;
- nenhuma mudança na Fase 8 e nenhuma refatoração estrutural de `src/backup.rs`.

O implementador pode escolher nomes internos de helpers e a representação Rust
detalhada do hash estável, desde que:

- o algoritmo seja determinístico entre versões do binário;
- o formato persistido seja versionado;
- os testes externos usem apenas a API pública e fixtures temporárias;
- as invariantes de segurança sejam implementadas por código, não por comentário.
