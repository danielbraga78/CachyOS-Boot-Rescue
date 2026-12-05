# Empacotamento Arch

## Estado atual

- Pacote: `cachyos-boot-rescue` `0.1.0-9`, arquitetura `x86_64`.
- Pré-release: [`v0.1.0-test.8`](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.0-test.8).
- Fonte imutável: `source-v0.1.0-test.8.1`, SHA-256
  `70732604223d4423a000ef2d429c5710519d1e49f2953e694c6bb73bd67a2c01`.
- SHA-256 do pacote local candidato:
  `d722c87968af3fb9361202451b6674f916996232c649a32b00c9afc8fa4bc098`.
- SHA-256 do pacote publicado:
  `831a586ef049ce50ffbd60c992f47ef7c357bd6ee6d7e0db4850e2bbe7bff0f5`.

## Build e verificações

Na pasta `packaging/`:

```bash
makepkg --printsrcinfo | diff -u .SRCINFO -
makepkg --cleanbuild --noconfirm --nodeps
namcap PKGBUILD cachyos-boot-rescue-0.1.0-9-x86_64.pkg.tar.zst
```

O pacote usa `cargo build --release --locked` e executa
`cargo test --all-targets --locked` no `check()`. A CI da release também roda
formatação, Clippy, testes, build, `makepkg`, `namcap` e checksums.

## Conteúdo e efeitos

- Binário em `/usr/bin/cachyos-boot-rescue`; licenças em `/usr/share/licenses/`.
- `gcc-libs` é dependência obrigatória; `grub`, `limine`, `mkinitcpio` e
  `efibootmgr` são opcionais.
- `/var/lib/cachyos-boot-rescue/` e `/var/log/cachyos-boot-rescue/` são
  criados vazios.
- O pacote não contém scripts de instalação e não monta discos, altera
  EFI/NVRAM ou executa reparos durante install/remove.

`namcap` reporta avisos conhecidos de diretórios vazios e dependências
implicitamente satisfeitas; não reportou erros no candidato atual.
A instalação em VM UEFI continua `untested`. Não há publicação no AUR,
assinatura de pacotes nem repositório próprio.

## Organização para submissão no AUR

Os arquivos de empacotamento mantidos no repositório principal ficam em
`packaging/`:

```text
packaging/
├── PKGBUILD
└── .SRCINFO
```

Após publicar ou atualizar uma versão-fonte, mantenha sincronizados
`pkgver`, `pkgrel`, `source`, `sha256sums` e `.SRCINFO`. Gere novamente os
metadados com `makepkg --printsrcinfo > .SRCINFO` na pasta `packaging/`.

Antes da submissão, remova os artefatos locais ignorados (`src/`, `pkg/`,
arquivos `.pkg.tar.zst` e arquivos-fonte baixados) e valide o pacote com
`makepkg --cleanbuild --noconfirm --nodeps` e `namcap`. O conteúdo da pasta
`packaging/` deve ser usado como base do repositório Git separado enviado ao
AUR; o repositório principal continua separando o código-fonte do packaging.
