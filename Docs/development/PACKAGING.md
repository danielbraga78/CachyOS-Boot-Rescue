# Empacotamento — CachyOS Boot Rescue

Este documento descreve como o CachyOS Boot Rescue é empacotado como pacote
Arch Linux (`.pkg.tar.zst`), instalável com `pacman -U`, e preparado para
futura submissão ao AUR. Não é um guia de usuário; para instalação, consulte
`Docs/README.md`.

## Visão geral

- **Pacote:** `cachyos-boot-rescue`
- **Versão:** `0.1.0` (sincronizada com `cachyos-boot-rescue/Cargo.toml`)
- **Release:** `4` (candidato de teste)
- **Arquitetura:** `x86_64`
- **Licença:** MIT OR Apache-2.0
- **Mantenedor:** Daniel Braga <danielbragaalves0@gmail.com>
- **URL:** https://github.com/danielbraga78/CachyOS-Boot-Rescue
- **Formato:** `.pkg.tar.zst` (zstd-compressed tar)
- **Instalação:** `sudo pacman -U cachyos-boot-rescue-0.1.0-3-x86_64.pkg.tar.zst`

## Arquivos de empacotamento

| Caminho | Conteúdo |
|---------|----------|
| `packaging/PKGBUILD` | Receita de build do Arch (fonte, deps, build, package) |
| `packaging/cachyos-boot-rescue-*.pkg.tar.zst` | Pacote compilado (artefato de release, gerado) |
| `*.sha256` / `*.sha512` | Checksums do pacote (artefatos de release) |

Não há arquivo `.install`: todas as ações de instalação (diretórios,
permissões, cópia de arquivos) são resolvidas pelos metadados do PKGBUILD
dentro da função `package()`. Não existem scripts de pós-instalação,
pré-remoção ou gatilhos systemd.

## Metadados do pacote

| Campo | Valor | Justificativa |
|-------|-------|---------------|
| `pkgname` | `cachyos-boot-rescue` | Mesmo nome do crate Cargo |
| `pkgver` | `0.1.0` | Sincronizado com `Cargo.toml` |
| `pkgrel` | `4` | Quarto empacotamento Arch; candidato de teste |
| `arch` | `x86_64` | Binário nativo compilado para x86-64 |
| `license` | `MIT` `Apache-2.0` | Declaração em `Cargo.toml` |
| `url` | `https://github.com/danielbraga78/CachyOS-Boot-Rescue` | Repositório upstream |
| `depends` | `gcc-libs` | Binário vincula `libgcc_s.so.1` (ldd confirmado) |
| `makedepends` | `cargo` `rust` | Necessários para compilar a partir da fonte |
| `optdepends` | `grub`, `limine`, `mkinitcpio`, `efibootmgr` | Ferramentas de bootloader opcionais, detectadas em tempo de execução |
| `source` | Tag-fonte imutável do GitHub (`source-v$pkgver-test.3.1`) | Fonte verificada por sha256 |

## Dependências

### Build (`makedepends`)

- `cargo` e `rust`: o pacote é compilado a partir da fonte com
  `cargo build --release --locked`. Não há download dinâmico de dependências
  durante a compilação além do que está declarado em `Cargo.lock` (verificado
  com `cargo deny check` e `cargo audit`).

### Runtime (`depends`)

- `gcc-libs`: fornece `libgcc_s.so.1`, vinculado dinamicamente pelo binário
  (confirmado via `ldd`). `glibc` (`libc.so.6`, `libm.so.6`,
  `ld-linux-x86-64.so.2`) é parte do sistema base Arch/CachyOS e não é
  declarada explicitamente.

### Opcionais (`optdepends`)

- `grub`: operações de reparo GRUB (detectado em tempo de execução; ausência
  não é fatal).
- `limine`: operações de reparo Limine.
- `mkinitcpio`: regeneração de initramfs via `mkinitcpio -P`.
- `efibootmgr`: inspeção (somente leitura) de entradas NVRAM EFI.

Essas ferramentas **não** são dependências obrigatórias: o programa detecta
sua ausência e reporta o diagnóstico sem falhar.

## Caminhos de instalação (FHS)

| Destino | Conteúdo | Permissão |
|---------|----------|-----------|
| `/usr/bin/cachyos-boot-rescue` | Binário compilado | `755` |
| `/usr/share/licenses/cachyos-boot-rescue/LICENSE-MIT` | Texto da licença MIT | `644` |
| `/usr/share/licenses/cachyos-boot-rescue/LICENSE-APACHE` | Texto da licença Apache-2.0 | `644` |
| `/usr/share/doc/cachyos-boot-rescue/README.md` | Documentação (inglês) | `644` |
| `/usr/share/doc/cachyos-boot-rescue/README.pt-BR.md` | Documentação (português) | `644` |
| `/usr/share/doc/cachyos-boot-rescue/CONTRIBUTING.md` | Guia de contribuição | `644` |
| `/var/lib/cachyos-boot-rescue/` | Diretório de dados de runtime | `755` (vazio) |
| `/var/log/cachyos-boot-rescue/` | Diretório de logs | `755` (vazio) |

Nenhum arquivo de log é criado no momento da instalação. Os diretórios de
dados e log são criados vazios; o aplicativo os utiliza em tempo de execução
conforme configurado pelo operador.

## Build com dependências travadas

- `cargo build --release --locked` usa as versões exatas de `Cargo.lock`.
- O `PKGBUILD` usa fonte imutável (tag GitHub `source-v$pkgver-test.3.1`) com checksum
  sha256 verificado.
- `options=('!debug')` impede a geração/publicação do pacote separado `-debug`;
  o artefato de release contém o executável instalável.
- `cargo clippy --all-targets --all-features -- -D warnings` e
  `cargo fmt --check` são executados no CI antes do empacotamento.
- A reprodução byte-a-byte do pacote ainda não foi certificada; metadados de
  build podem variar conforme ambiente e horário.

## O que o pacote NÃO faz

Em conformidade com o modelo de segurança do projeto:

- Não monta discos ou partições.
- Não altera EFI/NVRAM ou entradas de bootloader.
- Não executa reparos de boot (GRUB, Limine, initramfs).
- Não modifica `/boot`, `/efi`, `/etc/fstab` ou qualquer arquivo do sistema.
- Não cria arquivos de log durante a instalação.
- Não executa scripts de pré/pós-instalação.

Instalar, atualizar ou remover o pacote apenas copia/remove arquivos nos
caminhos FHS listados acima.

## Fluxo de release

O workflow `.github/workflows/release.yml` é disparado por push de tag
(`v*`) ou manualmente (`workflow_dispatch`). Ele:

1. Executa `cargo fmt --check`, `cargo clippy`, `cargo test --all-targets`.
2. Compila `cargo build --release --locked`.
3. Gera o `.pkg.tar.zst` com `makepkg`.
4. Executa `namcap` sobre PKGBUILD e pacote.
5. Gera checksums `.sha256` e `.sha512`.
6. Cria uma release no GitHub com o pacote, checksums e notas automáticas.

A publicação no AUR permanece manual e **não** é automatizada. Não há
assinatura de pacotes nem repositório próprio neste escopo.

## Preparação para AUR

Os artefatos em `packaging/` estão prontos para revisão futura no AUR:

- `namcap` foi executado no PKGBUILD e no candidato `0.1.0-2`. O PKGBUILD
  não gerou avisos; o pacote gerou avisos sobre diretórios vazios
  `/var/lib/` e `/var/log/` (intencionais), dependências implícitas
  `libgcc`/`glibc` e `gcc-libs` possivelmente desnecessário. `gcc-libs`
  permanece declarado porque o binário vincula `libgcc_s.so.1`.
- A pré-release `v0.1.0-test.3` (`pkgrel=4`) é o candidato atual; a execução
  do workflow e a publicação ainda estão pendentes.
- A pré-release `v0.1.0-test.2` (`pkgrel=3`) passou pelo workflow de release,
  incluindo `namcap`; o pacote e checksums estão publicados no GitHub.
- `.SRCINFO` gerado e sincronizado com o `PKGBUILD`.
- Fonte verificada por checksum de tag imutável.
- Dependências mínimas e declaradas.
- Nenhuma operação mutável no `package()` ou scripts `.install`.

Para submeter ao AUR, o mantenedor deve:
1. Criar a tag `v0.1.0` no repositório GitHub.
2. Verificar o checksum do fonte contra o tarball gerado pelo GitHub.
3. Enviar o `PKGBUILD` ao AUR (processo manual, não automatizado).
4. Não publicar até decisão explícita do mantenedor.

## Limitações conhecidas

- A validação de instalação/remoção foi executada em rootfs descartável com
  `fakeroot pacman`, não em VM UEFI completa.
- A publicação no AUR não foi realizada (pende de decisão do mantenedor).
