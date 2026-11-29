# Releases — CachyOS Boot Rescue

Este documento descreve o fluxo de release do CachyOS Boot Rescue, os
artefatos gerados, as notas de versão e as limitações. Não é um guia de
usuário; para instalação, consulte `Docs/README.md`.

## Política de release

- **Versão:** segue [SemVer](https://semver.org/) (`MAJOR.MINOR.PATCH`),
  sincronizada com `cachyos-boot-rescue/Cargo.toml`.
- **Release Arch:** `pkgrel` começa em `1` e é incrementado a cada
  empacotamento da mesma versão upstream.
- **Tags:** `v<versão>` para releases estáveis e `v<versão>-test.<n>` para
  pré-releases de teste (ex: `v0.1.0-test.2`).
- **Disponibilização:** pacote `.pkg.tar.zst` via release no GitHub.
- **AUR:** preparados os artefatos, mas a publicação no AUR permanece manual
  e não é automatizada.

## Gatilhos de release

O workflow `.github/workflows/release.yml` é disparado por:

1. **Push de tag** (`refs/tags/v*`): build, teste, empacotamento e release
   automática no GitHub.
2. **`workflow_dispatch`**: release manual sob demanda, informando a tag.
   Tags com hífen são publicadas como pré-releases.

## Artefatos de release

Cada release gera:

| Arquivo | Descrição |
|---------|-----------|
| `cachyos-boot-rescue-<ver>-<rel>-x86_64.pkg.tar.zst` | Pacote Arch instalável |
| `*.pkg.tar.zst.sha256` | Checksum SHA-256 do pacote |
| `*.pkg.tar.zst.sha512` | Checksum SHA-512 do pacote |
| `checksums.sha256` | Agregado de todos os SHA-256 |
| `checksums.sha512` | Agregado de todos os SHA-512 |

O PKGBUILD desativa o split de símbolos de depuração (`!debug`), evitando
publicar um pacote `-debug` separado que não contém o executável.

O pacote inclui:

- Binário: `/usr/bin/cachyos-boot-rescue`
- Licenças: `/usr/share/licenses/cachyos-boot-rescue/`
- Documentação: `/usr/share/doc/cachyos-boot-rescue/`
- Diretórios de dados/log: `/var/lib/cachyos-boot-rescue/`,
  `/var/log/cachyos-boot-rescue/` (vazios)

## Notas de versão

As notas de versão são geradas automaticamente pelo GitHub
(`generate_release_notes: true`) a partir dos commits e pull requests desde
a tag anterior. Elas incluem:

- Lista de alterações (changelog automático).
- Instruções de instalação (`sudo pacman -U arquivo.pkg.tar.zst`).
- Instruções de remoção (`sudo pacman -R cachyos-boot-rescue`).
- Instruções de atualização (instalar o novo `.pkg.tar.zst` sobre o antigo).
- Dependências (`gcc-libs` obrigatório; `grub`, `limine`, `mkinitcpio`,
  `efibootmgr` opcionais).
- Limitações conhecidas (consulte
  `Docs/ai/CURRENT_STATUS.md` e `Docs/testing/HARDWARE_MATRIX.md`).

## Exemplo de notas de versão (modelo)

```
# CachyOS Boot Rescue 0.1.0-test.2

## Instalação

```bash
sudo pacman -U cachyos-boot-rescue-0.1.0-3-x86_64.pkg.tar.zst
```

## Atualização

```bash
sudo pacman -U cachyos-boot-rescue-0.1.0-3-x86_64.pkg.tar.zst
```

## Remoção

```bash
sudo pacman -R cachyos-boot-rescue
```

## Dependências

- Obrigatório: `gcc-libs`
- Opcional: `grub`, `limine`, `mkinitcpio`, `efibootmgr`

## Limitações

- Reparos de boot (GRUB, Limine, initramfs) não foram validados em VM UEFI
  descartável nem em hardware real.
- `namcap` executado: o PKGBUILD não gerou avisos; o pacote gerou avisos
  sobre diretórios vazios intencionais, dependências `libgcc`/`glibc`
  implicitamente satisfeitas e `gcc-libs` possivelmente desnecessário.
- Publicação no AUR não realizada (pendente de decisão do mantenedor).
```

## Checklist de release

- [x] Tag `v0.1.0-test.1` criada no repositório
- [x] CI passa: `cargo fmt --check`, `cargo clippy`, `cargo test`, `cargo build --locked`, `makepkg` e `namcap` (workflow run 46165902764)
- [x] MSRV 1.99.0 compatível (`cargo +1.99.0 build --locked` e `test`; resultado local registrado no status)
- [x] Pacote `.pkg.tar.zst` gerado com `makepkg`; `check()` passou
- [x] Executar `namcap` em `PKGBUILD` e pacote; revisar e documentar os avisos
- [x] Checksums `.sha256` e `.sha512` gerados e publicados
- [x] Instalação/remoção testada em rootfs descartável com pacman
- [x] Binário funciona (`--version`, `--help`) a partir do pacote
- [x] Nenhuma alteração de disco, EFI ou NVRAM no teste de rootfs descartável
- [x] `Docs/ai/CURRENT_STATUS.md` atualizado com evidências
- [ ] `CHANGELOG` atualizado
- [x] Pré-release de teste publicada no GitHub: [`v0.1.0-test.1`](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.0-test.1)
- [ ] AUR **não** publicado (pendente de decisão explícita do mantenedor)

### Pré-release `v0.1.0-test.2`

- [x] Tag-fonte `source-v0.1.0-test.2.1` fixada com SHA-256 verificado.
- [x] Workflow de release passou: [46181720279](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/46181720279).
- [x] Pacote `cachyos-boot-rescue-0.1.0-3-x86_64.pkg.tar.zst` e checksums publicados.
- [x] Pacote baixado, checksum conferido e `/usr/bin/cachyos-boot-rescue` confirmado.
- [x] Split de pacote `-debug` desativado para evitar distribuir um artefato sem o executável.
- [ ] Instalação em rootfs descartável e VM UEFI ainda pendentes para este candidato.

### Candidato de pré-release `v0.1.0-test.3`

- [x] Tag-fonte imutável `source-v0.1.0-test.3.1` publicada; SHA-256
  `bc534f57f8f03e65462efb048062dca4bb5814572216b88d5e35e3b98a747145`
  verificado pelo `makepkg`.
- [x] `cargo fmt --check`, Clippy, `cargo test --all-targets` e
  `cargo build --locked` passaram localmente; build e testes também passaram
  com Rust 1.99.0.
- [x] `makepkg --cleanbuild --noconfirm --nodeps` gerou
  `cachyos-boot-rescue-0.1.0-4-x86_64.pkg.tar.zst`; o binário extraído
  respondeu `cachyos-boot-rescue 0.1.0`.
- [x] `namcap` não reportou erros; os avisos de diretórios vazios e
  dependências implicitamente satisfeitas são os já documentados.
- [x] Workflow de release falhou no teste headless
  `test_run_returns_error_without_real_terminal`: `Terminal::new` entrou em
  panic antes que `run()` pudesse retornar erro. A tag `v0.1.0-test.3` foi
  mantida imutável e não foi publicada como release.
- [ ] Validação de instalação em rootfs descartável e VM UEFI ainda pendentes.

### Candidato de pré-release `v0.1.0-test.4`

- [x] Corrigida a inicialização do terminal para propagar erro em vez de entrar
  em panic quando não existe TTY.
- [x] Tag-fonte imutável `source-v0.1.0-test.4.1` publicada; SHA-256
  `4826d1b1681ac7fcc7c4cfdf106e0f33c82b245258337d6acad4417e695f77e1`
  verificado pelo `makepkg`.
- [x] Formatação, Clippy, testes all-targets e build locked passaram localmente;
  o teste headless passou sem panic.
- [x] `makepkg --cleanbuild --noconfirm --nodeps` gerou
  `cachyos-boot-rescue-0.1.0-5-x86_64.pkg.tar.zst`; o binário extraído
  respondeu `cachyos-boot-rescue 0.1.0`.
- [x] `namcap` não reportou erros; somente os avisos já documentados.
- [x] Workflow de release passou integralmente:
  [46266349548](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/46266349548).
- [x] Pré-release publicada:
  [`v0.1.0-test.4`](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.0-test.4),
  com pacote `.pkg.tar.zst` e checksums SHA-256/SHA-512; assets baixados e
  verificados.
- [ ] Validação de instalação em rootfs descartável e VM UEFI ainda pendentes.

### Candidato de pré-release `v0.1.0-test.5`

- [x] Navegação entre achados, visualização rolável de detalhes e acesso às
  opções de reparo foram corrigidos; nenhuma operação de reparo é executada
  automaticamente.
- [x] A tela de logs permite salvar o log sanitizado da sessão no diretório
  atual do terminal, com nome único e feedback visível de sucesso/erro.
- [x] Tag-fonte imutável `source-v0.1.0-test.5.1` publicada; SHA-256 do
  arquivo-fonte `30e567249863a12e921f690648801a47c7712dc80513a448bc2291b7a33b0dc8`.
- [x] `cargo fmt --check`, Clippy, `cargo test --all-targets` e
  `cargo build --locked` passaram localmente; CI passou incluindo MSRV 1.99.0:
  [46271475616](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/46271475616).
- [x] `makepkg --cleanbuild --noconfirm --nodeps` passou, incluindo `check()`,
  e gerou `cachyos-boot-rescue-0.1.0-6-x86_64.pkg.tar.zst`; o binário
  respondeu `cachyos-boot-rescue 0.1.0`.
- [x] `namcap` não reportou erros; apenas os avisos já documentados sobre
  diretórios vazios e dependências implicitamente satisfeitas.
- [x] Metadados do pacote confirmam `0.1.0-6`, `x86_64`, dependência
  `gcc-libs` e somente o binário instalável, sem pacote `-debug`.
- [x] SHA-256 do pacote local:
  `f6705402e6a002db0e47255d8f646c4165adf1c5826f1fe47a7c5702ffe74072`.
- [x] Workflow de release passou integralmente:
  [46272822568](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/46272822568).
- [x] Pré-release publicada:
  [`v0.1.0-test.5`](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.0-test.5),
  com `.pkg.tar.zst` e checksums SHA-256/SHA-512.
- [x] Assets baixados e ambos os checksums verificados; metadados confirmam
  `0.1.0-6`, `x86_64`, dependência `gcc-libs`, e o binário extraído responde
  `cachyos-boot-rescue 0.1.0`.
- [x] SHA-256 do pacote publicado:
  `f9ed6635949fcd25916ecd522c2e694fc69112ac7d1412b9c18e59bc5b37694b`.
- [ ] Validação de instalação em rootfs descartável e VM UEFI ainda pendentes.

## Limitações conhecidas

- `namcap` não aponta erros; os avisos de diretórios vazios, dependências
  implícitas e `gcc-libs` foram revisados e documentados.
- A pré-release `v0.1.0-test.2` está publicada para testes; ela não atesta
  testes de VM nem compatibilidade real.
- A validação de instalação/remoção foi executada em rootfs descartável com
  `fakeroot pacman`, não em VM UEFI completa.
- Nenhuma publicação no AUR foi realizada.
- Nenhuma assinatura de pacotes nem repositório próprio neste escopo.
