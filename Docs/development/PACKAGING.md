# Empacotamento Arch

## Estado atual

- Pacote publicado: `cachyos-boot-rescue` `0.1.1-1`, arquitetura `x86_64`.
- Pré-release: [`v0.1.1-test.1`](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.1-test.1).
- Fonte imutável: `source-v0.1.1-test.1.1`, SHA-256
  `1db466dcf684094dda56054c878343daa98df920911f5032a31f5e526a18eccb`.
- SHA-256 do pacote Arch local candidato:
  `e8218c3174071ee8d1aca0601b3f49347e1ed193d647ea6a74041e5324f2e9bd`.
- Build local, testes do pacote e `namcap` passaram; há somente os avisos
  conhecidos de diretórios vazios e dependências implicitamente satisfeitas.
- SHA-256 do pacote publicado:
  `78eac4c8c72119af3b83b0ea71f9627ff3903bccce7e5c244752424ffdc27971`.
- Workflow [47663415875](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/47663415875)
  passou; checksums publicados foram baixados e verificados.

## Build e verificações

Na pasta `packaging/`:

```bash
makepkg --printsrcinfo | diff -u .SRCINFO -
makepkg --cleanbuild --noconfirm --nodeps
namcap PKGBUILD cachyos-boot-rescue-0.1.1-1-x86_64.pkg.tar.zst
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
