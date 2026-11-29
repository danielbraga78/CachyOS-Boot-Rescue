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
| 9 | Integração, segurança e compatibilidade | **Concluída** |
| 10 | Empacotamento e releases | Em andamento — início da validação em VM |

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

### Evidência de validação — VM CachyOS Live (UEFI)

Na VM CachyOS Live inicializada em UEFI, a descoberta relatou "Nenhuma instalação
Linux encontrada" embora existisse `sda2` (ext4, não montada) com tipo GPT
"Linux root (x86-64)" (`4f68bce3-e8cd-4db1-96e7-fbcaf984b709`):
`PartitionType::from_string` não reconhecia o GUID e classificava a partição como
`OtherGpt`, então `identify_from_metadata()` a descartava.

O GUID agora é reconhecido como a variante distinta `LinuxRootX8664`, tratada como
candidata a instalação Linux por metadados (confiança 15) sem presumir o
filesystem. Partições EFI e swap continuam não sendo candidatas.

Esta evidência registra o comportamento observado na VM e **não** afirma
compatibilidade geral em hardware nem sucesso de boot.

## Fase 9 — Integração, segurança e compatibilidade (Concluída em 28/11/2026)

### Escopo executado

A Fase 9 adicionou uma suíte abrangente de testes de integração, segurança e injeção de falhas sobre a infraestrutura existente (Fases 1-8). Todos os testes usam fixtures e diretórios temporários — **nenhum disco real, ESP, `/boot`, `/etc`, NVRAM ou hardware físico é tocado**.

#### Entregas implementadas

1. **Testes de integração de reparo** (`tests/integration_repair_tests.rs` — 21 testes):
   - Caso de sucesso obrigatório: nenhum plano permite que `Err` passe (não há `if let Ok ... else`, `_ = result` nem assertions vazias).
   - Fluxos completos GRUB (ESP em `/efi`, `/boot/efi`, `/boot`), Limine (ESP em `/efi`, `/boot`), initramfs (mkinitcpio) com fixtures sintéticas em diretórios temporários.
   - Validação de planos: preconditions, affected_paths, validações, comandos lógicos (sem device paths).
   - Verificação de preservação de `EFI/Microsoft` e `EFI/BOOT/BOOTX64.EFI` (dual boot Windows com plano criado com sucesso e preservação assertada).
   - Múltiplas ESPs sem seleção automática.
   - Rejeições de layouts inválidos, boot directories ambíguos, host root, assinatura/UKI/presets dinâmicos.
   - Overlapping paths corrigido na implementação (`validate_repair_plan` permite hierarquia pai/filho natural de árvores e rejeita apenas duplicatas exatas).

2. **Injeção de falhas** (`tests/failure_injection_tests.rs` — 17 testes):
   - Preflight: ESP sem espaço, UUID ausente, mountpoint ocupado (condição real na MountSession), EFI não montada.
   - Validação: config GRUB/Limine inválida.
   - Comando: ferramenta ausente (grub-install, mkinitcpio), **timeout real** com `with_command_timeout` (50ms) provando interrupção, rollback e preservação de conteúdo.
   - Transação: interrupção durante apply, recovery state corrompido, **journal truncado** com recuperação segura via marker e estado consistente (não Committed).
   - Rollback: modificação concorrente verifica preservação de conteúdo e `failed_paths`.
   - Cleanup de locks e verificação de mounts órfãos.

3. **Verificações de segurança** (`tests/safety_verification_tests.rs` — 22 testes):
   - Diagnóstico somente leitura: compara hash e mtime antes/depois em fixture temporária; nenhum arquivo alterado.
   - Transação exige preflight + backup + confirmação antes de apply.
   - Sanitização remove passwords, passwd, tokens, API keys, SSH keys, LUKS key-files, MAC, UUID, URL credentials e combinações; prova que o valor secreto original desaparece (não apenas `contains("***")`).
   - Nenhum segredo em journal ou manifest (incluindo injeção de segredos no comando).
   - GRUB usa `--no-nvram` por padrão; não usa efibootmgr.
   - Limine usa `install` (não `limine-install`); não toca fallback compartilhado.
   - Initramfs só usa `mkinitcpio -P`; não usa dracut.
   - Validação de scope rejeita paths fora da raiz e symlink traversal.
   - Limpeza de locks; transação interrompida detectada na recuperação.

4. **Sanitização de produção** (`src/logging/mod.rs`):
   - Lógica de redaction de `--key-file` extraída para função auxiliar `redact_key_file` (elimina duplicação entre as duas ramificações de `sanitize`).
   - Teste focado para `--key-file=/root/keyfile` e `--key-file /root/keyfile`.

5. **Infraestrutura de testes** (`tests/common/mod.rs`, `tests/fixtures/repair/` planejados):
   - `TestChroot` para GRUB, Limine, initramfs com estrutura mínima.
   - `BootEnvironment` builders para GRUB/Limine/initramfs.
   - `candidate_btrfs` / `candidate_ext4` fixtures.
   - Helpers: `authorized_transaction`, `prepare_transaction`, `build_*_plan`, `test_step`, `validation_exists`.
   - Assert helpers: `assert_preserves_microsoft_and_fallback`, `assert_uses_logical_paths`.

6. **Documentação expandida**:
   - `Docs/testing/TEST_STRATEGY.md` — Estratégia em 4 camadas (unit, mock integration, filesystem image, VM).
   - `Docs/testing/TEST_FIXTURES.md` — Catálogo de fixtures existentes e planejados.
   - `Docs/testing/FAILURE_INJECTION.md` — Guia de padrões de injeção e hooks.
   - `Docs/testing/HARDWARE_MATRIX.md` — Atualizada com status Fase 9 por cenário/garantia.

#### Resultados de validação

- **464 testes** passando (252 unit + 21 integration_repair_tests + 17 failure_injection_tests + 22 safety_verification_tests + 152 outros alvos de integração/descoberta/runtime/app), 0 falhas.
  - `cargo test --all-targets` executa todos os alvos; nenhum disco real, ESP, `/boot`, `/efi`, `/etc`, NVRAM ou hardware físico é tocado.
- `cargo fmt --check` ✅
- `cargo clippy --all-targets --all-features -- -D warnings` ✅
- `cargo test --all-targets` ✅ (464 testes, 0 falhas)
- `cargo build --locked` ✅
- MSRV 1.99.0 compatível ✅
- `cargo deny check` executado: advisories/bans/licenses/sources OK (exit 0). Aviso de `advisory-not-detected` para advisories ignorados em `deny.toml` (paste, lru) que não correspondem a crates atuais.
- `cargo audit` executado: 4 advisories permitidas (paste unmaintained RUSTSEC-2024-0436; lru RUSTSEC-2026-0002 e RUSTSEC-2026-0253), exit 0, sem correção automática disponível para `paste`. Documentado em `deny.toml`.

#### Limitações conhecidas (não endereçadas na Fase 9)

- **Imagem de filesystem / loop device**: Não implementado (requer harness root).
- **VM UEFI (QEMU/OVMF)**: Não executado (ambiente não disponível).
- **Boot real / hardware físico**: Fora de escopo por política de segurança.
- **RepairTarget, capacidades verificadas, hash de ferramenta no fingerprint**: Pendentes da Fase 8 (contrato ainda diverge do design aprovado).
- Testes de compatibilidade (VM, loop devices, boot real) são reportados como `untested`, nunca como aprovados, sem logs de execução reproduzível.
- O modelo de ameaça da Fase 9 foi registrado em [`Docs/safety/THREAT_MODEL.md`](../safety/THREAT_MODEL.md).

## Fase 10 — Empacotamento Pacman, releases e preparação para AUR

Em andamento desde 28/11/2026. O mantenedor iniciou a etapa de validação em
VM descartável; até este registro, nenhum cenário de VM foi executado ou
aprovado. A validação anterior em rootfs descartável não substitui testes em
VM UEFI.

### Escopo executado

1. **Metadados definidos:** `pkgname=cachyos-boot-rescue`, `pkgver=0.1.0`,
   `pkgrel=3` (candidato de teste), `arch=('x86_64')`,
   `license=('MIT' 'Apache-2.0')`,
   mantenedor Daniel Braga <danielbragaalves0@gmail.com>,
   `url=https://github.com/danielbraga78/CachyOS-Boot-Rescue`.

2. **Auditoria de dependências:** `depends=('gcc-libs')` (binário vincula
   `libgcc_s.so.1`, confirmado via `ldd`), `makedepends=('cargo' 'rust')`,
   `optdepends=('grub' 'limine' 'mkinitcpio' 'efibootmgr')` (bootloaders
   opcionais, detectados em tempo de execução).

3. **PKGBUILD:** `packaging/PKGBUILD` usa fonte imutável (tag GitHub
   `source-v0.1.0-test.2.1`), verificada por sha256.

4. **Build com dependências travadas:** `cargo build --release --locked`
   usado no PKGBUILD. Não há download dinâmico de dependências além de
   `Cargo.lock`; reprodução byte-a-byte ainda não foi certificada.

5. **Instalação FHS:** binário em `/usr/bin/`, licenças em
   `/usr/share/licenses/`, documentação em `/usr/share/doc/`,
   diretórios `/var/lib/` e `/var/log/` criados vazios (sem arquivos de log
   no momento da instalação).

6. **Sem `.install`:** todas as ações resolvidas pelos metadados do PKGBUILD;
   nenhum script de pré/pós-instalação.

7. **Sem operações mutáveis:** instalação e remoção não montam discos, não
   alteram EFI/NVRAM, não executam reparos.

8. **Workflow de release:** `.github/workflows/release.yml` criado
   (build, teste, empacotamento, checksums SHA-256/SHA-512, release no
   GitHub via tag `v*` ou `workflow_dispatch`).

9. **Artefatos AUR preparados:** `packaging/` pronto para revisão futura,
   sem publicação no AUR.

10. **Documentação:** `Docs/development/PACKAGING.md`,
    `Docs/development/RELEASES.md`, `Docs/README.md` e `README.md`
    atualizados com instruções de instalação/atualização/remoção.

11. **LICENSE-MIT e LICENSE-APACHE** criados no crate (Cargo.toml já
    declarava `MIT OR Apache-2.0` mas não havia arquivos de texto de licença).
12. **Correções da pré-release `v0.1.0-test.2`:** `lsblk` agora solicita
    `LOG-SEC`/`PHY-SEC`, usa os nomes JSON correspondentes e não pede colunas
    inválidas; a exportação TAR grava checksums válidos. O PKGBUILD desativa
    o split `-debug`, para que a release publique somente o pacote instalável.

### Validação da pré-release anterior `v0.1.0-test.1` (`pkgrel=2`)

- `.pkg.tar.zst` candidato gerado com `makepkg`:
  `cachyos-boot-rescue-0.1.0-2-x86_64.pkg.tar.zst`.
- `makepkg --force --cleanbuild --noconfirm` ✅; checksum do source tag
  verificado e `check()` passou: 464 testes, 0 falhas.
- Binário extraído do pacote: `--version` e `--help` executaram com sucesso.
- Instalação, atualização (0.1.0-1 → 0.1.0-2) e remoção testadas com
  `pacman -U` / `pacman -R` em rootfs descartável (`fakeroot`).
- Binário funciona após instalação: `--version` → `cachyos-boot-rescue 0.1.0`.
- Nenhum `/boot`, firmware EFI, dispositivo de disco ou `fstab` no rootfs
  após instalação/remoção.
- `cargo fmt --check` ✅
- `cargo clippy --all-targets --all-features -- -D warnings` ✅
- `cargo test --all-targets` ✅ (464 testes, 0 falhas)
- `cargo build --locked` ✅
- MSRV 1.99.0: `cargo +1.99.0 build --locked` ✅ e
  `cargo +1.99.0 test --all-targets` ✅
- `namcap packaging/PKGBUILD`: sem avisos.
- `namcap` no pacote: avisos revisados para diretórios vazios intencionais
  (`/var/lib/`, `/var/log/`), dependências `libgcc`/`glibc` implicitamente
  satisfeitas e `gcc-libs` possivelmente desnecessário; sem erros reportados.
- CI de release executado com sucesso: [workflow run 46165902764](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/46165902764).
- Pré-release de teste publicada: [`v0.1.0-test.1`](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.0-test.1),
  com pacote `.pkg.tar.zst` e checksums SHA-256/SHA-512.

### Validação da pré-release atual `v0.1.0-test.2` (`pkgrel=3`)

- Tag-fonte imutável `source-v0.1.0-test.2.1` publicada e verificada:
  SHA-256 `cee76ff870680181c73e064eaeed2c7e0195d6bea70cb6dc2e1dbd6f29d8e106`.
- `makepkg` gerou `cachyos-boot-rescue-0.1.0-3-x86_64.pkg.tar.zst`; a consulta
  ao pacote confirmou `/usr/bin/cachyos-boot-rescue` e não gerou pacote
  `-debug`.
- CI de release passou integralmente (formatação, Clippy, testes, build,
  metadados, `makepkg`, `namcap` e checksums):
  [workflow run 46181720279](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/46181720279).
- Publicada como pré-release de teste:
  [`v0.1.0-test.2`](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.0-test.2).
  Os assets incluem o pacote principal e checksums SHA-256/SHA-512; o pacote
  não-debug foi baixado, o checksum conferido e os metadados/caminho do binário
  inspecionados sem instalá-lo no host.
- A validação de instalação em rootfs descartável e em VM UEFI **não foi
  repetida** para este candidato.

### Tentativa de pré-release `v0.1.0-test.3`

- A tag foi disparada na CI, mas o workflow falhou em
  `test_run_returns_error_without_real_terminal` (309 testes passaram e 1
  falhou): `Terminal::new` entrou em panic sem TTY, antes do erro esperado.
  Execução: [workflow 46213667413](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/46213667413).
- A tag `v0.1.0-test.3` permaneceu imutável e não foi publicada como release.

### Candidato de pré-release `v0.1.0-test.4`

- Corrigido `App::new()` para propagar erros de inicialização do terminal em
  vez de usar `expect`; o teste headless existente agora verifica o retorno de
  erro sem panic.
- Tag-fonte `source-v0.1.0-test.4.1` publicada. SHA-256 do arquivo-fonte:
  `4826d1b1681ac7fcc7c4cfdf106e0f33c82b245258337d6acad4417e695f77e1`.
- `cargo fmt --check`, Clippy, `cargo test --all-targets --locked` e
  `cargo build --locked` passaram localmente.
- `makepkg --cleanbuild --noconfirm --nodeps` passou, incluindo `check()`;
  gerou `cachyos-boot-rescue-0.1.0-5-x86_64.pkg.tar.zst`. O binário extraído
  respondeu `cachyos-boot-rescue 0.1.0`.
- `namcap` não reportou erros; apenas avisos já documentados sobre diretórios
  vazios e dependências implicitamente satisfeitas.
- Workflow passou integralmente: [run 46266349548](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/46266349548).
- Pré-release publicada: [`v0.1.0-test.4`](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.0-test.4),
  com `cachyos-boot-rescue-0.1.0-5-x86_64.pkg.tar.zst` e checksums SHA-256 e
  SHA-512. Os assets foram baixados e verificados; SHA-256 do pacote:
  `04ad4dbe896ba94acbc63d7ae95cc77ce04f105f36ff6314a9bd6bdcfb88e004`.
- Metadados publicados confirmam `0.1.0-5`, `x86_64` e dependência `gcc-libs`;
  o binário extraído responde `cachyos-boot-rescue 0.1.0`.
- Validação de instalação em rootfs descartável e VM UEFI ainda pendentes.

### Candidato de pré-release `v0.1.0-test.5` (`pkgrel=6`)

- Corrigidas a navegação entre achados e a abertura dos detalhes roláveis no
  diagnóstico de bootloader; a tecla `r` abre as opções de reparo sem iniciar
  uma operação automaticamente.
- A tela de logs oferece `l` para exportar o log sanitizado da sessão ao
  diretório de trabalho atual, com nome único e feedback visível de sucesso
  ou falha.
- Tag-fonte imutável `source-v0.1.0-test.5.1` publicada; SHA-256 do arquivo:
  `30e567249863a12e921f690648801a47c7712dc80513a448bc2291b7a33b0dc8`.
- Formatação, Clippy, `cargo test --all-targets` e `cargo build --locked`
  passaram localmente. CI passou, incluindo MSRV 1.99.0:
  [46271475616](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/46271475616).
- `makepkg --cleanbuild --noconfirm --nodeps` passou com `check()` e gerou
  `cachyos-boot-rescue-0.1.0-6-x86_64.pkg.tar.zst`; o binário extraído respondeu
  `cachyos-boot-rescue 0.1.0`.
- `namcap` não reportou erros; somente os avisos documentados. Metadados
  confirmam `0.1.0-6`, `x86_64`, `gcc-libs` e ausência de pacote `-debug`.
- SHA-256 do pacote local:
  `f6705402e6a002db0e47255d8f646c4165adf1c5826f1fe47a7c5702ffe74072`.
- Workflow passou integralmente:
  [46272822568](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/46272822568).
- Pré-release publicada:
  [`v0.1.0-test.5`](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.0-test.5),
  com pacote `.pkg.tar.zst` e checksums SHA-256/SHA-512.
- Assets baixados; checksums conferidos. Metadados confirmam `0.1.0-6`,
  `x86_64`, `gcc-libs`; o binário extraído responde `cachyos-boot-rescue 0.1.0`.
- SHA-256 do pacote publicado:
  `f9ed6635949fcd25916ecd522c2e694fc69112ac7d1412b9c18e59bc5b37694b`.
- Validação de instalação em rootfs descartável e VM UEFI permanece pendente.

### Limitações conhecidas

- Publicação no AUR **não** realizada (pendente de decisão explícita do
  mantenedor).
- A validação em VM UEFI e os cenários mutáveis de reparo permanecem
  pendentes; os testes em rootfs descartável não os substituem.
- Validação de instalação executada em rootfs descartável, não em VM UEFI
  completa.
- A pré-release `v0.1.0-test.2` é somente para validação de teste; não
  certifica compatibilidade em VM nem deve ser tratada como release estável.
- `cargo deny check` e `cargo audit` foram executados na Fase 9; advisories
  permitidos documentados em `deny.toml`.

### Próximos passos

- Executar e registrar os cenários de instalação, atualização e remoção em VM
  Arch/CachyOS descartável, incluindo evidências de que discos, EFI e NVRAM
  não são alterados.
- A publicação no AUR continua fora de escopo e não autorizada.