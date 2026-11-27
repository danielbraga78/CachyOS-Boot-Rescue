# Fase 8 — Motor de reparação: GRUB, Limine e initramfs

**Data:** 2026-11-20

**Status:** proposta consolidada (aguardando aprovação humana)

**Escopo:** Fase 8 (Prompts 8A e 8B) — sem iniciar a Fase 9.

## 1. Intenção e porquê

A Fase 7 fornece um motor transacional genérico: planos explícitos, preflight
tipado, backup verificado, confirmação vinculada ao fingerprint, execução com
timeout, validação posterior, journal e rollback. A Fase 8 deve transformar
essa infraestrutura em reparadores reais, sem criar um segundo caminho de
execução que burle backup, confirmação ou rollback.

A aplicação já possui os dados necessários para planejar:

- `BootEnvironment`, `EspInfo`, `BootLayout`, `KernelInfo` e `InitramfsInfo` no
  diagnóstico;
- candidatos de ESP e instalação em `discovery`;
- `MountPlan`, resolução de dispositivos e sessão de montagem em `storage`;
- validação de `grub-install`, `limine-install`, `mkinitcpio` e `dracut` no
  chroot;
- `RepairPlan` e `Transaction` como única fronteira de mutação.

A lacuna central não é a existência dos dados. É a ausência de um contrato
comum que ligue um alvo selecionado a um plano completo e verificável sem
permitir que um adaptador execute por conta própria.

A pessoa escolheu implementar **todos os planejadores antes da execução**:
contrato comum e planejadores de GRUB, Limine e initramfs serão entregues e
verificados como uma primeira faixa. Nenhum comando mutável real será
executado nessa faixa.

## 2. Contexto verificado

| Item | Evidência atual |
|---|---|
| Motor transacional | `cachyos-boot-rescue/src/backup.rs`, exposto como `operations::backup` |
| Plano | `RepairPlan`, `RepairStep`, `Precondition`, `StepValidation`, `RollbackInstruction` |
| Estado e confirmação | `Transaction` com fingerprint e journal durável |
| Descoberta | `BootEnvironment`, `EspInfo`, `BootLayout`, `LinuxInstallationCandidate` |
| Diagnóstico | Adaptadores somente leitura de GRUB, Limine, kernel e initramfs |
| Montagem | `MountPlan`, `MountPlanEntry`, `MountSession` e resolução de dispositivos |
| Chroot | `ChrootManager` e `validate_chroot_environment` |
| Revisão TUI | `TransactionReviewScreen` exibe o plano, mas ainda não executa reparos |
| Testes da Fase 7 | Suíte externa em `cachyos-boot-rescue/tests/backup_tests.rs` |
| Roadmap | `Docs/planning/CACHYOS_BOOT_RESCUE_10_PHASES_PROMPTS.md`, Prompts 8A e 8B |

Limites relevantes já verificados no código:

1. o backup atual não copia diretórios recursivamente;
2. `PreflightRequirement` não possui uma verificação semântica de conteúdo de
   arquivo, hash de capacidade ou sintaxe de bootloader;
3. o executor transacional agora encerra o grupo de processos e limita a
   leitura de pipes, mas ele executa comandos apenas no host e ainda não possui
   um tipo de contexto para comandos dentro do chroot;
4. `ChrootManager::execute` documenta que o processo é encerrado no timeout,
   mas a implementação move o child para outra thread e não o encerra
   explicitamente;
5. a confirmação atual é vinculada ao fingerprint e a falha de rollback preserva
   o erro primário, mas a Fase 8 ainda precisa de um token de autorização que
   impeça um adaptador de se autoconfirmar;
6. `grub-install` pode gravar NVRAM e arquivos adicionais; a documentação de
   segurança atual mantém escrita de NVRAM fora do escopo;
7. `EFI/BOOT/BOOTX64.EFI` é um destino compartilhado e de alto risco.

Esses pontos não invalidam os planejadores, mas bloqueiam a execução real até
serem tratados de forma explícita.

## 3. Objetivos

1. Definir um contrato comum `BootloaderRepair` usado por GRUB, Limine e
   initramfs.
2. Representar explicitamente a instalação, a ESP, o layout e o contexto de
   chroot selecionados.
3. Separar detecção de suporte, construção de plano, validação e aplicação.
4. Impedir que adaptadores executem comandos fora de `Transaction`.
5. Construir planos completos e testáveis para GRUB, Limine e initramfs antes
   de habilitar execução real.
6. Tornar visíveis na revisão comandos, arquivos afetados, risco, preflight,
   validação, backup e rollback.
7. Preservar arquivos e diretórios da Microsoft e tratar o fallback
   `EFI/BOOT/BOOTX64.EFI` como operação excepcional e explicitamente autorizada.
8. Não pressupor `/boot/efi`, `/efi`, `/boot` ou qualquer outro ponto de montagem.
9. Manter NVRAM fora da Fase 8 até existir um contrato específico, backup do
   estado NVRAM e confirmação própria.
10. Testar toda a primeira faixa exclusivamente com fixtures e diretórios
    temporários.

## 4. Não objetivos

- Não executar reparos reais no host durante desenvolvimento ou testes.
- Não testar discos, ESPs, `/boot`, `/etc` ou NVRAM do host.
- Não migrar GRUB para Limine nem Limine para GRUB.
- Não converter automaticamente layout EFI entre `/boot/efi`, `/efi` e `/boot`.
- Não substituir `EFI/BOOT/BOOTX64.EFI` por padrão.
- Não remover, renomear ou sobrescrever `EFI/Microsoft`.
- Não escrever entradas NVRAM.
- Não instalar Secure Boot, assinatura ou cadeia de confiança.
- Não adicionar suporte a systemd-boot, systemd-repart, rEFInd ou outro
  bootloader.
- Não prometer que uma validação estática significa que o computador
  inicializará.
- Não iniciar a Fase 9.

## 5. Anti-objetivos

- **Não adivinhar:** uma ESP ambígua, firmware desconhecido ou ferramenta não
  verificada resulta em `Unsupported` ou `Indeterminate`, nunca em um plano
  inventado.
- **Não executar parcialmente:** um plano que não consegue declarar todo o
  conjunto de escrita e seu backup é recusado antes de qualquer comando.
- **Não ampliar autorização:** cada operação recebe seu próprio plano,
  fingerprint e confirmação.
- **Não usar shell:** executáveis e argumentos permanecem separados.
- **Não esconder limitação:** uma ferramenta que não oferece a garantia
  necessária produz um plano refusável, não um plano "provavelmente seguro".
- **Não tratar diagnóstico como autorização:** recomendações mutáveis do
  diagnóstico continuam sendo apenas recomendações.
- **Não confiar em padrões predefinidos de ponto de montagem:** todo caminho deriva da seleção
  explícita e é revalidado no preflight.

## 6. Restrições

- `AGENTS.md`: diagnosticar antes de reparar; leitura por padrão; autorização
  explícita para mutações; fixtures/temporários para armazenamento; revisão
  humana do diff de `cachyos-boot-rescue/src/backup.rs`.
- Prompts 8A e 8B do roadmap canônico.
- Rust edition 2024, MSRV 1.99.0.
- Sem shell e sem elevação implícita via `sudo`/`doas`.
- Um plano da Fase 7 só pode conter comandos que já tenham sido apresentados e
  confirmados pelo fingerprint.
- O sistema alvo deve ser identificado por dispositivos e pontos de montagem
  reais, não apenas por uma string de caminho.
- O comportamento das ferramentas deve ser validado contra a versão instalada
  e a documentação upstream vigente; opções não verificadas não entram em
  planos.

## 7. Abordagens consideradas

### 7.1 Ordem de implementação

| Opção | Prós | Contras | Escolha |
|---|---|---|---|
| **A. Contrato e todos os planejadores antes da execução** | Permite descobrir requisitos comuns, validar o conjunto de escrita e testar os três adaptadores sem mutação real | O primeiro incremento não entrega um reparador executável | **Escolhida** |
| B. Contrato e GRUB vertical, demais adaptadores depois | Entrega mais cedo um fluxo real | A API pode ser cristalizada antes de Limine e initramfs revelarem requisitos comuns | Rejeitada |
| C. Todos os reparadores completos, com GRUB, Limine e initramfs de uma vez | Maximiza paralelismo | Diff amplo e risco elevado sem validar previamente o contrato | Rejeitada |

A decisão foi tomada pela pessoa em 20/11/2026: **todos os planejadores**.

### 7.2 Local da autoridade de execução

| Opção | Prós | Contras | Escolha |
|---|---|---|---|
| **A. O adaptador apenas descreve; `Transaction` executa** | Uma única fronteira de backup, confirmação, timeout e rollback | Exige contrato explícito e orquestração | **Escolhida** |
| B. O adaptador recebe `&mut Transaction` e chama seus comandos | Menos indireção | Ainda permite lógica de execução incorreta dentro do adaptador | Rejeitada |
| C. Cada adaptador executa por conta própria | Aparente simplicidade | Bypass direto do modelo transacional | Rejeitada |

### 7.3 Escopo do conjunto de escrita

| Opção | Prós | Contras | Escolha |
|---|---|---|---|
| **A. Exigir conjunto de escrita verificável; ampliar backup recursivo quando necessário** | Permite cobrir instaladores que criam múltiplos arquivos | Exige uma melhoria segura do motor da Fase 7 | **Escolhida** |
| B. Listar somente arquivos conhecidos por uma tabela de versões | Menor mudança no motor | Tabelas envelhecem e podem omitir arquivos | Rejeitada |
| C. Assumir que backupar o diretório raiz basta | Parece simples | O backup atual não é recursivo e o rollback seria incompleto | Rejeitada |

## 8. Desenho

### 8.1 Fronteira de módulo

A Fase 8 terá um módulo novo:

```text
cachyos-boot-rescue/src/repair/
├── mod.rs          # contrato, tipos comuns e reexports
├── target.rs       # identidade e resolução do alvo selecionado
├── grub.rs         # planejador GRUB
├── limine.rs       # planejador Limine
└── initramfs.rs    # planejador initramfs
```

O módulo será exposto como `cachyos_boot_rescue::repair`. Tipos estáveis e
necessários à UI poderão ser reexportados na raiz da crate.

Os adaptadores de diagnóstico em `src/diagnostic/` permanecem somente leitura.
Eles não serão modificados para executar reparos. O módulo `repair` reutiliza
seus tipos e funções, mas possui outra semântica: construir ou recusar um plano.

### 8.2 Contrato comum

O contrato público será:

```rust
pub trait BootloaderRepair {
    fn kind(&self) -> RepairerKind;

    fn detect_support(&self, target: &RepairTarget) -> Result<RepairSupport>;

    fn build_plan(&self, target: &RepairTarget) -> Result<RepairProposal>;

    fn validate_preconditions(
        &self,
        target: &RepairTarget,
    ) -> Result<Precondition>;

    fn validate_result(
        &self,
        target: &RepairTarget,
        step: &RepairStep,
    ) -> Result<StepValidation>;
}
```

Regras do contrato:

- `detect_support` é somente leitura e não executa o reparo;
- `build_plan` produz um `RepairProposal` validado e não executa comandos;
- `validate_preconditions` e `validate_result` produzem verificações
  declarativas ou mensagens de erro explícitas;
- o trait não possui método mutável; um adaptador não recebe `Transaction`,
  `ChrootManager`, `MountSession` ou executor de comandos;
- a orquestração, fora dos adaptadores, é a única que pode solicitar a
  aplicação de uma etapa à `Transaction`;
- o `RepairerKind` distingue `Grub`, `Limine` e `Initramfs`, mesmo que o nome
  histórico do trait seja `BootloaderRepair`;
- implementações de teste podem ser determinísticas e não precisam executar
  comandos reais.

A API exata poderá ser ajustada pelo implementador para manter ergonomia em
Rust, mas os invariantes acima são obrigatórios.

`RepairProposal` será um wrapper com campos privados que carrega:

- o `RepairPlan` serializável;
- o `RepairTarget` validado;
- a `SupportedRepair` que provou as capacidades e o conjunto de escrita;
- a procedência das capacidades e dos caminhos afetados.

Somente a construtora de `RepairProposal` pode produzir o wrapper. Ela verifica
suporte, alvo e plano antes de devolver o valor. A orquestração converte o
wrapper em uma `RepairPlan` apenas no limite da `Transaction`. Isso impede
que um chamador declare `Supported` sem uma capacidade comprovada ou associe
um plano ao alvo errado.

### 8.3 Alvo selecionado

`RepairTarget` será a entrada obrigatória de todo planejador. Ele deve conter
pelo menos:

```rust
pub struct RepairTarget {
    pub root_mount: PathBuf,
    pub root_device: DeviceIdentity,
    pub esp_device: DeviceIdentity,
    pub esp_mountpoint: PathBuf,
    pub boot_mountpoint: PathBuf,
    pub firmware_mode: FirmwareMode,
    pub boot_layout: BootLayout,
    pub chroot_root: PathBuf,
}
```

`RepairTarget` terá campos privados e será construído por uma construtora que
exige `SelectedRoot` e `SelectedEsp`. Esses tipos só podem ser obtidos após
resolver e revalidar a instalação e a ESP.

Dentro do módulo `repair`, caminhos do host e caminhos do sistema alvo usam
tipos distintos (`HostPath` e `TargetPath`). A conversão para `PathBuf` ocorre
somente na fronteira do plano, depois da validação. Isso impede trocar o
caminho resolvido do host pelo caminho lógico do chroot.

`DeviceIdentity` preserva os identificadores estáveis disponíveis:

```rust
pub struct DeviceIdentity {
    pub device_path: PathBuf,
    pub uuid: Option<String>,
    pub partuuid: Option<String>,
}
```

Regras:

- a raiz e a ESP precisam ser selecionadas explicitamente;
- a ESP não pode ser escolhida por score ou pelo primeiro resultado;
- múltiplas ESPs com a mesma identidade exigem desambiguação explícita;
- o ponto de montagem da ESP é revalidado contra `/proc/self/mountinfo`;
- `root_mount` e `chroot_root` devem representar a mesma instalação; uma
  divergência é erro;
- caminhos de arquivo dentro do plano usam o caminho resolvido no host, para
  backup e rollback;
- argumentos de comandos dentro do chroot usam o caminho lógico do alvo,
  como `/boot/efi` ou `/efi`, derivado do ponto de montagem selecionado;
- a identidade do dispositivo aparece na descrição e na revisão, para reduzir
  o risco de confundir instalações;
- qualquer ambiguidade de root, ESP ou layout resulta em erro, não em fallback.

#### Contexto de execução

Cada comando planejado carrega explicitamente um contexto:

```rust
pub enum CommandContext {
    Host,
    Chroot {
        root: TargetPath,
        required_mounts: Vec<RequiredMount>,
    },
}
```

O contexto faz parte do `PlannedCommand`, do conteúdo serializado da etapa e
do fingerprint do plano. A `Transaction` valida o contexto antes de executar e
delega somente a um executor interno controlado; o adaptador não escolhe se o
comando rodará no host ou no chroot. Um comando `Chroot` exige:

- raiz selecionada e revalidada;
- lista explícita de montagens necessárias e de seu estado;
- equivalência entre o caminho lógico do alvo e a raiz do chroot;
- ausência de `/proc`, `/sys` ou `/dev` montados por outra sessão sem
  autorização explícita.

A primeira versão da Faixa A apenas produz e valida esses contextos; nenhuma
montagem ou comando real é executado.

### 8.4 Resultado de suporte

`detect_support` retorna um enum explícito:

```rust
pub enum RepairSupport {
    Supported(SupportedRepair),
    Unsupported { reasons: Vec<String> },
    Indeterminate { reasons: Vec<String> },
}

pub struct SupportedRepair {
    capabilities: CapabilitySet,
    write_set: WriteSet,
}
```

`SupportedRepair` só pode ser construída depois de validar a capacidade e o
conjunto de escrita. `Unsupported` significa que a topologia ou o layout atual
está fora do escopo. `Indeterminate` significa que faltam evidências ou
capacidades verificáveis. Nenhum dos dois estados pode ser convertido em plano
mutável.

### 8.5 Sondas de capacidade

Os planejadores não assumem que uma ferramenta instalada aceita determinada
opção. Para cada reparador será criada uma descrição versionada de
capacidades:

- ferramenta e caminho absoluto esperado no sistema alvo;
- modo de firmware suportado;
- subcomandos/opções verificados;
- arquivos ou diretórios que a ferramenta pode criar;
- forma suportada de confirmar suporte.

Na primeira faixa, as capacidades virão de fixtures e de adaptadores
injetáveis. A verificação contra a versão instalada será feita na faixa de
execução, antes do preflight, por uma sonda somente leitura. Se a sonda não
conseguir comprovar a opção necessária, o plano é recusado.

A capacidade fica vinculada ao plano por uma impressão digital verificável:

- o hash do executável dentro do sistema alvo;
- a versão observada;
- o identificador do perfil de capacidades;
- as opções e o conjunto de escrita declarados.

A Fase 8 estenderá os requisitos tipados do preflight com uma variante de
hash de arquivo vinculada à versão da Fase 7, por exemplo
`FileHashMatches { path, expected_hash, algorithm }`. O hash do executável, o
identificador do perfil, a versão e o conjunto de escrita entram no
`RepairStep`; como o fingerprint da `Transaction` cobre a serialização canônica
do plano, uma mudança de qualquer desses dados invalida a confirmação anterior.
O preflight revalida o arquivo antes de criar o backup e a precondição da etapa
o revalida antes dos comandos. Se a ferramenta mudou, o plano é recusado em vez
de executar opções de outra versão.

Esse hash detecta mudança acidental e integra a capacidade ao plano; não é
autenticação criptográfica contra um atacante já capaz de modificar o sistema
alvo. A capacidade também deve ser parte do conteúdo persistido do plano, e
não apenas de um objeto efêmero mantido pelo adaptador.

### 8.6 Planejador GRUB

O planejador GRUB produzirá, conforme o modo selecionado:

1. etapas de instalação do carregador;
2. geração de `grub.cfg`;
3. validação dos arquivos resultantes;
4. caminhos de restauração e comandos de rollback quando aplicável.

Regras:

- UEFI e BIOS são fluxos distintos;
- o diretório EFI deriva da ESP selecionada, nunca de `/boot/efi` presumido;
- `grub-install` recebe `--efi-directory` e alvo de firmware explícitos;
- a versão do comando e as opções aceitas precisam ser comprovadas;
- a opção de não gravar NVRAM só entra no plano se a versão instalada a
  declarar e o plano explicar a consequência;
- a criação ou alteração de entrada NVRAM não faz parte da Fase 8;
- `EFI/BOOT/BOOTX64.EFI` não é destino padrão;
- `EFI/Microsoft` é preservado e não pode aparecer em `affected_paths`;
- `grub-mkconfig` tem arquivo de saída separado e explícito;
- cada comando é representado como executável e argumentos separados;
- o conjunto de escrita do instalador precisa ser conhecido. Se a capacidade
  não consegue listar todos os arquivos afetados, o planejador retorna erro e
  não produz plano executável.

Na primeira faixa, o planejador pode produzir um plano rejeitável em vez de um
plano completo quando a cobertura de backup ou a capacidade for insuficiente.
Esse é um resultado seguro e esperado.

### 8.7 Planejador Limine

O planejador Limine será isolado e não alterará GRUB, transações ou TUI, em
conformidade com o Prompt 8B.

Regras:

- UEFI e BIOS têm capacidades separadas;
- a versão de `limine-install` e sua interface real precisam ser verificadas;
- a documentação de diagnóstico atual não pode ser reutilizada como contrato
  de escrita;
- nenhuma variante que instale código BIOS diretamente sobre um disco é
  aceita no primeiro incremento;
- `EFI/Microsoft` é preservado;
- `EFI/BOOT/BOOTX64.EFI` exige consentimento excepcional explícito, nunca
  como padrão;
- múltiplos candidatos de `limine.conf` e localizações de configuração são
  reportados; o planejador não escolhe silenciosamente;
- caminhos de kernel/initramfs e volumes são correlacionados com os pontos de
  montagem reais;
- a capacidade deve declarar o conjunto de escrita; a ausência dessa
  declaração bloqueia a execução.

### 8.8 Planejador initramfs

O planejador initramfs usará a configuração e os presets reais do sistema
alvo:

- detectar `mkinitcpio` ou `dracut` instalado;
- identificar configuração e presets válidos;
- listar kernels e imagens esperados;
- calcular espaço necessário;
- usar `mkinitcpio -P` apenas quando a versão instalada confirmar essa
  interface;
- executar dentro do chroot selecionado;
- não presumir nome de preset, kernel "default" ou initramfs "fallback";
- cada imagem que possa ser sobrescrita precisa estar no conjunto de escrita e
  no backup;
- a ausência de preset ou configuração é `Unsupported`/`Indeterminate`, não
  motivo para usar padrões predefinidos.

A primeira execução do reparador será **somente `mkinitcpio`**, alinhada ao
escopo Arch/CachyOS e à fonte de referência já reunida. O planejador pode
reconhecer `dracut` para reportar que o sistema usa outro gerador, mas não
produzirá plano executável para `dracut` até existir um perfil de capacidade,
conjunto de escrita e estratégia de backup próprios. Isso evita tratar duas
interfaces diferentes como se fossem equivalentes.

### 8.9 Conjunto de escrita e backup

A Fase 8 não pode executar um instalador cujas modificações não estejam
inteiramente cobertas pelo backup.

O motor atual copia arquivos, mas não diretórios recursivamente. A Fase 8
precisa de uma das seguintes garantias, nesta ordem de preferência:

1. **conjunto de escrita exato:** a capacidade lista cada arquivo que a versão
   instalada pode criar ou modificar;
2. **backup recursivo seguro:** quando o conjunto de escrita só pode ser
   expresso como diretório, o motor passa a copiar a árvore com:
   - symlinks preservados literalmente;
   - nenhuma entrada resolvida fora da raiz autorizada;
   - hash por arquivo regular;
   - criação e publicação atômicas;
   - restauração do conjunto observado;
   - manifesto que distinga diretório, arquivo e symlink.

A segunda opção altera `cachyos-boot-rescue/src/backup.rs` e, portanto, passa
pela revisão humana obrigatória. Nenhuma opção será escolhida apenas por
conveniência do planejador.

### 8.10 Efeitos declarados dos comandos

A representação atual `Vec<Vec<String>>` mostra os argumentos, mas não declara
o efeito pretendido. Antes da execução real, a Fase 8 introduzirá um comando
planejado tipado, conceitualmente equivalente ao seguinte:

```rust
pub struct PlannedCommand {
    executable: PathBuf,
    args: Vec<String>,
    context: CommandContext,
    effect: CommandEffect,
    capability_fingerprint: String,
}

pub enum CommandEffect {
    ProcessOnly,
    WriteFiles { paths: Vec<PathBuf> },
    SharedBootPath { path: PathBuf, approval: SharedPathApproval },
    RawDevice { device: PathBuf },
    Nvram,
}
```

Regras do dispositivo de segurança:

- `WriteFiles.paths` deve ser subconjunto dos `affected_paths` da etapa;
- `SharedBootPath` exige um token de aprovação opaco, de uso único, vinculado ao
  fingerprint do plano e à sessão da transação; somente a camada de revisão
  humana pode construí-lo, e um adaptador jamais recebe poder para emiti-lo;
- o token de aprovação compartilhada não é persistido como texto legível nem
  reutilizado em outra proposta;
- `RawDevice` e `Nvram` são recusados na Fase 8;
- a capability da ferramenta e seu hash são verificados antes da execução;
- a transação valida executável, contexto, efeito, capability e conjunto afetado
  como uma unidade;
- nenhum comando de adaptador pode ser executado diretamente: a autorização é
  representada por um token da transação, separado da construção do plano.

A Faixa A pode inspecionar planos com a representação atual, mas nenhuma
execução é liberada. A Faixa B faz a migração para `PlannedCommand`, atualiza
os schemas e incrementa a versão do formato persistido. Isso não torna
arbitrário um programa malicioso: ele ainda pode escrever fora do conjunto
declarado. A mitigação continua sendo uma lista verificável de ferramentas
permitidas, argumentos visíveis e revisão humana.

#### Autorização transacional

A confirmação booleana da Fase 7 será evoluída para um token de autorização
transacional sem API pública de auto-confirmação. O token:

- é criado somente depois que a pessoa vê o plano, o contexto de execução, o
  conjunto de escrita e a capability;
- vincula `session_id`, fingerprint do plano, fingerprint da capability e
  contexto de execução;
- é de uso único e invalidado por qualquer alteração do plano;
- é mantido pela orquestração, nunca por um adaptador;
- é verificado pela `Transaction` imediatamente antes do primeiro comando e
  revalidado em cada etapa quando o contexto ou a capability mudar.

Nenhum planejador, validador ou adaptador pode transformar detecção em
autorização. O fluxo sem resposta humana explícita termina em recusa, mesmo
que todos os testes e preconditions tenham passado.

### 8.11 Validação semântica

`StepValidation` cobre requisitos estruturais, mas não valida conteúdo de
`grub.cfg`, `limine.conf` ou o código de saída de validadores especializados.

A faixa de execução adicionará uma camada de validação semântica executada
pela orquestração, após a validação estrutural e antes do commit:

- o validador somente lê o resultado e devolve um resultado estruturado; ele
  não executa o reparo nem decide quando confirmar;
- a orquestração mantém a transação em `Validating` e executa a validação
  semântica antes de chamar `commit`;
- a falha semântica solicita rollback pelo mesmo `Transaction`, preserva o
  erro semântico como primário e não permite `Committed`;
- o resultado mostra arquivo validado, critério e motivo;
- a validação não é apresentada como prova de boot real.

A API de orquestração deverá impedir que `Committed` seja alcançado sem a
validação semântica exigida pela etapa. O teste de integração cobrirá uma
validação semântica que falha depois de uma mutação bem-sucedida e confirmará
que o rollback transacional restaura o escopo aplicado.

### 8.12 Ciclo de vida do comando

Antes da execução real:

- o executor transacional já encerra o grupo de processos, limita o tempo de
  leitura de pipes e drena cada passagem de saída dentro de um orçamento de
  tempo; os testes cobrem pai que espera, pai que sai e saída contínua;
- a execução dentro do chroot precisa oferecer o mesmo garantismo de grupo de
  processos e deadline, sem depender do `ChrootManager::execute` atual;
- a falha de limpeza deve entrar no resultado transacional;
- `ChrootManager::execute` deve ser corrigido ou não ser usado pelo caminho
  transacional;
- stdout/stderr permanecem limitados e sanitizados;
- argumentos são exibidos na revisão, mas segredos não são logados;
- argumentos com senhas, chaves ou tokens são proibidos; o plano persistido
  guarda argumentos literais e, portanto, não pode ser usado como canal de
  segredo.

A primeira faixa de planejadores não precisa implementar o contexto de chroot,
mas o plano deve marcar a execução como bloqueada até essa prova existir.

### 8.13 NVRAM e fallback compartilhado

NVRAM permanece fora da Fase 8:

- `grub-install` deve evitar NVRAM por padrão quando a capacidade confirmar a
  opção;
- Limine não ganha uma etapa de escrita NVRAM;
- `efibootmgr` pode continuar sendo usado somente para leitura;
- uma futura etapa NVRAM exigirá snapshot do estado, modelagem própria,
  confirmação separada e rollback testado.

`EFI/BOOT/BOOTX64.EFI` segue a mesma política: é compartilhado, pode substituir
o fallback de outro bootloader e nunca é alterado por padrão.

### 8.14 Orquestração e TUI

A faixa de execução integrará:

1. seleção de instalação e ESP;
2. escolha do reparador;
3. `detect_support`;
4. `build_plan`;
5. revisão visual do plano completo;
6. preflight e backup;
7. confirmação específica;
8. aplicação de uma etapa por vez;
9. validação estrutural e semântica;
10. commit ou rollback;
11. relatório e próximos passos.

A `TransactionReviewScreen` continuará sendo somente revisão. Nenhuma tecla
poderá executar um comando diretamente. A execução ocorre somente pelo fluxo
explícito da `Transaction`.

### 8.15 Erros

Novos erros terão contexto suficiente para distinguir:

- alvo ambíguo ou não selecionado;
- topologia/layout não suportado;
- capacidade não comprovada;
- conjunto de escrita incompleto;
- backup insuficiente;
- preflight falho;
- comando falho ou excedeu timeout;
- validação estrutural falhou;
- validação semântica falhou;
- rollback parcial.

O erro original da operação deve permanecer disponível quando o rollback
também falhar. O resultado deve listar `failed_paths`, `failures` e avisos
sem esconder a causa inicial.

### 8.16 Limite de BIOS e dispositivos brutos

A primeira execução da Fase 8 será UEFI-only. GRUB BIOS será reportado como
`Unsupported`, porque a instalação BIOS pode alterar o registro de boot ou
setores do disco, e o backup atual cobre arquivos, não dispositivos brutos.
Limine BIOS também permanece fora do primeiro incremento.

Não será adicionado um `RawDevice` ao conjunto de escrita da Fase 8 como solução
intermediária. Um futuro reparador BIOS exigirá snapshot do dispositivo,
identidade estável, rollback verificável e confirmação própria. Até lá, a
impossibilidade é intencional e deve aparecer no status de suporte.

### 8.17 Poka-yoke: hazards e dispositivos

| Hazard | Dispositivo atual | Dispositivo final | Rung |
|---|---|---|---|
| Confundir root ou ESP | Seleção manual de `PathBuf` | `SelectedRoot`/`SelectedEsp` e `RepairTarget` privado | 3 → 1 |
| Trocar path do host por path do chroot | `PathBuf` em toda parte | `HostPath` e `TargetPath` distintos | 0 → 1 |
| Executar no host quando o plano exige chroot | Contexto implícito | `CommandContext` validado e persistido | 0 → 1 |
| Adaptador se autoconfirmar | Confirmação acessível ao chamador do reparador | Token de autorização fora do adaptador | 0 → 1 |
| Executar sem backup/confirmação | Estado da `Transaction` | Estado da `Transaction` + orquestração tipada | 1 → 1 |
| Adaptador executar diretamente | API genérica de comandos | Trait sem método mutável; somente a orquestração chama `Transaction::apply_step` | 0 → 1 |
| Capacidade mudar após a revisão | Reavaliação apenas se o chamador lembrar | Hash da capacidade no preflight e fingerprint do plano | 0 → 1 |
| Declarar suporte sem conjunto de escrita | `bool` ou status informal | `SupportedRepair` com capacidades e `WriteSet` | 0 → 1 |
| Escrever fora do conjunto afetado | `Vec<Vec<String>>` | `PlannedCommand` com efeito e caminhos validados | 0 → 1 |
| Gravar NVRAM | Não há tipo que o impeça | `CommandEffect::Nvram` recusado na Fase 8 | 0 → 1 |
| Alterar fallback compartilhado | Apenas revisão textual | `SharedPathApproval` explícita | 0 → 1 |
| Instalar BIOS sem backup do disco | Nenhum bloqueio | Modo BIOS recusado antes do plano | 0 → 1 |
| Executar passo fora de ordem | Estado da transação | Estado da transação + token da etapa | 1 → 1 |
| Fingir rollback completo | Resultado separado | `Failed` com `failed_paths` e `failures` | 1 → 1 |

Limites deliberadamente mantidos:

- um comando externo pode escrever fora dos caminhos declarados; a revisão
  humana e a lista de ferramentas permitidas continuam sendo necessárias;
- hash de capacidade não é prova de autenticidade contra root local;
- a Fase 8 não faz rollback de NVRAM nem de dispositivos brutos;
- testes de VM são evidência separada de fixtures e precisam de snapshot.

## 9. Entrega em faixas

### Faixa A — contrato e todos os planejadores

- novo módulo `repair`;
- `RepairTarget`, `DeviceIdentity`, `RepairSupport` e `BootloaderRepair`;
- `CommandContext` explícito nos planos, sem execução de chroot;
- planejadores GRUB, Limine e initramfs;
- fixtures de ESP separada, ESP em `/boot`, ESP em `/efi`, múltiplas ESPs,
  UEFI, BIOS, Btrfs, kernels/initramfs e ambiguidades;
- testes de plano sem execução de comandos;
- exemplos de `RepairPlan`;
- documentação inicial de `Docs/modules/repair_engine.md`.

Critério: nenhum comando mutável é executado; todo plano aceito é serializável,
tem conjunto de escrita explícito e pode ser inspecionado na revisão.

### Faixa B — endurecimento do motor para conjuntos de escrita reais

- resolver cobertura de backup de diretórios;
- migrar comandos para `PlannedCommand` com efeitos e contexto declarados;
- vincular capacidade, hash da ferramenta e conjunto de escrita ao plano;
- introduzir token de autorização transacional que impeça auto-confirmação;
- executar em host ou chroot por contexto validado, com o mesmo deadline e
  isolamento de grupo de processos;
- adicionar validação semântica transacional e recibo exigido antes do commit;
- atualizar schemas persistidos e a versão do formato;
- revisão humana do diff de `src/backup.rs`.

Critério: um conjunto de escrita real pode ser copiado, verificado, restaurado e
recuperado sem tocar o host nos testes; capacidade alterada e efeito não
declarado impedem a execução.

### Faixa C — execução e integração

- GRUB;
- initramfs;
- Limine isolado;
- confirmação por operação;
- TUI de resultado e relatório;
- testes de falha e rollback em fixtures.

### Faixa D — validação em VM descartável

- GRUB e Limine em UEFI;
- ESP separada e unificada;
- dual boot com Windows Boot Manager;
- Btrfs e ext4;
- espaço insuficiente, ponto de montagem ocupado, firmware incompatível e falha de
  rollback.

A Faixa D só pode ocorrer em VM descartável. Ausência de VM significa
**não executado**, nunca aprovado.

## 10. Estratégia de testes

A Faixa A segue RED → GREEN → REFATORAÇÃO:

1. escrever testes de contrato e plano;
2. executar o teste focado e confirmar a falha esperada;
3. implementar apenas o código de produção necessário;
4. executar o teste e a suíte do módulo;
5. refatorar sem mudar comportamento;
6. rodar as quatro verificações obrigatórias do crate.

Cobertura mínima da Faixa A:

- ESP em `/boot/efi`, `/efi` e `/boot`;
- múltiplas ESPs sem escolha automática;
- root e ESP de instalações diferentes;
- UEFI e BIOS como fluxos distintos;
- caminho absoluto e relativo rejeitados;
- symlink no ancestral que escape da raiz rejeitado;
- ferramenta ausente, capacidade desconhecida e versão não suportada;
- conjunto de escrita incompleto produz plano rejeitável;
- GRUB UEFI não inclui NVRAM nem fallback compartilhado por padrão;
- Limine não altera `EFI/Microsoft` nem `EFI/BOOT/BOOTX64.EFI` por padrão;
- initramfs usa configuração e preset reais e não padrões inventados;
- `dracut` é reconhecido, mas não produz plano executável no primeiro
  incremento;
- contexto de host e chroot não pode ser trocado;
- nenhum adaptador consegue emitir ou reutilizar autorização humana;
- plano contém passos, preflight, validação, risco e rollback;
- plano serializa e desserializa sem perda relevante;
- nenhum teste executa `grub-install`, `limine-install`, `mkinitcpio`,
  `dracut`, `efibootmgr` ou `mount` contra recursos do host.

Os testes usam `tempfile::tempdir()`, fixtures e injeção de capacidades. Nenhum
teste toca disco real, ESP, `/boot`, `/etc` ou NVRAM.

## 11. Critérios de aceitação da Fase 8

### Contrato e planejadores

- [ ] `BootloaderRepair` existe e é usado por GRUB, Limine e initramfs.
- [ ] Nenhum adaptador executa diretamente nem possui método mutável.
- [ ] Nenhum adaptador consegue autoconfirmar ou reutilizar autorização.
- [ ] `RepairTarget` exige instalação e ESP selecionadas.
- [ ] Layouts EFI são derivados da seleção e nunca presumidos.
- [ ] Suporte ausente ou indeterminado não produz plano executável.
- [ ] Conjunto de escrita, risco, preflight, validação e rollback aparecem no plano.
- [ ] Capacidade e hash da ferramenta ficam vinculados ao fingerprint do plano.
- [ ] Caminho do host e caminho lógico do alvo não podem ser trocados pelo tipo.
- [ ] Contexto de execução host/chroot é explícito, persistido e validado.

### GRUB

- [ ] GRUB possui adaptador separado.
- [ ] UEFI e BIOS não compartilham opções por acidente.
- [ ] NVRAM não é gravado na Fase 8.
- [ ] GRUB BIOS é recusado enquanto não houver backup de dispositivo bruto.
- [ ] `EFI/Microsoft` é preservado.
- [ ] `EFI/BOOT/BOOTX64.EFI` não é modificado por padrão.

### Limine

- [ ] Limine possui adaptador separado.
- [ ] Capacidade e conjunto de escrita são comprovados pela versão instalada.
- [ ] Não há instalação BIOS direta sobre disco na primeira execução.
- [ ] Múltiplas configurações e volumes são reportados sem escolha silenciosa.

### Initramfs

- [ ] Configuração e presets reais são identificados.
- [ ] Primeiro incremento é `mkinitcpio`; `dracut` fica sem plano executável.
- [ ] `mkinitcpio -P` só é usado quando suportado.
- [ ] Todas as imagens potencialmente sobrescritas estão no conjunto de escrita.
- [ ] Comando ocorre dentro do chroot selecionado.

### Transação, segurança e validação

- [ ] Cada operação tem plano, backup e confirmação próprios.
- [ ] A confirmação humana produz um token de uso único fora do adaptador.
- [ ] Diagnóstico nunca executa reparo.
- [ ] Falha de comando ou validação usa o rollback transacional.
- [ ] O timeout encerra o grupo de processos, inclusive no contexto de chroot.
- [ ] Efeitos de comando e caminhos afetados são validados como uma unidade.
- [ ] Efeitos NVRAM e de dispositivo bruto são recusados na Fase 8.
- [ ] Conjuntos de escrita reais têm backup completo e recuperável.
- [ ] Testes mutáveis não tocam recursos do host.
- [ ] Testes de VM são executados apenas em ambiente descartável.

### Qualidade

- [ ] `cargo fmt --check` passa.
- [ ] `cargo clippy --all-targets --all-features -- -D warnings` passa.
- [ ] `cargo test --all-targets` passa.
- [ ] `cargo build --locked` passa.
- [ ] A documentação corresponde ao comportamento real.

## 12. Decisões já tomadas

- implementação planejada em `src/repair/`;
- contrato público chamado `BootloaderRepair`;
- todos os planejadores GRUB, Limine e initramfs antes da execução;
- adaptadores apenas descrevem; `Transaction` executa;
- `RepairTarget` explícito com identidade de root e ESP;
- `RepairProposal` só pode ser construído a partir de um alvo e uma capacidade
  comprovados;
- o trait do adaptador não possui método mutável;
- caminhos do host e caminhos do alvo usam tipos distintos;
- todo comando declara contexto host/chroot e nenhum adaptador escolhe o
  contexto de execução;
- a autorização humana é um token de uso único mantido pela orquestração, nunca
  pelo adaptador;
- a validação semântica é executada pela orquestração antes do commit e falha
  pelo mesmo rollback transacional;
- o primeiro incremento executável de initramfs usa somente `mkinitcpio`;
- suporte possui três estados: `Supported`, `Unsupported` e `Indeterminate`;
- `SupportedRepair` carrega capacidades e conjunto de escrita;
- capacidades versionadas, verificáveis e vinculadas ao fingerprint do plano;
- comandos migram para `PlannedCommand` com efeitos declarados antes da
  execução;
- primeira execução UEFI-only; BIOS e dispositivos brutos ficam bloqueados;
- NVRAM fora da Fase 8;
- `EFI/BOOT/BOOTX64.EFI` excepcional e nunca padrão;
- `EFI/Microsoft` sempre preservado;
- conjunto de escrita completo é condição para execução;
- nenhuma mutação real durante a primeira faixa;
- fixtures e diretórios temporários são obrigatórios.

## 13. O que fica para o implementador

O implementador pode escolher:

- nomes internos de helpers e erros;
- a organização exata dos fixtures;
- a forma de injetar capacidades nos testes;
- detalhes de serialização que não alterem o contrato persistido.

O implementador não pode:

- executar comandos mutáveis na Faixa A;
- selecionar ESP, root ou layout por convenção;
- incluir NVRAM ou fallback compartilhado como padrão;
- aceitar conjunto de escrita desconhecido;
- afirmar que uma validação estática garante boot;
- iniciar a Fase 9.

## 14. Dependência do fechamento da Fase 7

A primeira faixa da Fase 8 pode começar somente depois de:

1. concluir a revisão de segurança do diff não commitado da Fase 7;
2. corrigir qualquer achado Blocker/Critical ou High/Important confirmado;
3. repetir as quatro verificações obrigatórias e o job MSRV;
4. apresentar o diff final de `cachyos-boot-rescue/src/backup.rs` a uma pessoa
   para revisão;
5. registrar a conclusão dessa revisão humana e manter a Fase 7 como
   **Concluída** somente depois dela.

A aprovação do roadmap não substitui a leitura do diff. Até essa revisão, a
Fase 7 permanece **Em andamento** no status canônico, e a Faixa A da Fase 8
não começa. A aprovação deste design é um gate separado da revisão humana do
diff da Fase 7.
