# Empacotamento Arch

## Estado atual

- Pacote publicado: `cachyos-boot-rescue` `0.1.1-2`, arquitetura `x86_64`.
- Pré-release: [`v0.1.1-test.2`](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.1-test.2).
- Fonte imutável: `source-v0.1.1-test.2.1`, SHA-256
  `ee9fc092a31ee54f471a215fe16c6970e5e0a7c5df06c0a6e87098963f2e1aff`.
- SHA-256 do pacote Arch local candidato:
  `e1db1881d140de447630183843312c3df52e3191b21e443e0e81fd2c4f7b5675`.
- Build local, testes do pacote e `namcap` passaram; há somente os avisos
  conhecidos de diretórios vazios e dependências implicitamente satisfeitas.
- Workflow [47922340833](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/47922340833)
  passou; pacote e checksums SHA-256/SHA-512 publicados foram baixados e
  verificados.
- SHA-256 do pacote publicado:
  `a7df6e3450edb8ca99159dcb79f66abf29ee2844df16def52aed7be1c4ec6fe3`.
- SHA-512 do pacote publicado:
  `e694a25cd1d1e42d9ea61971bd297a9396f9eb541500badc9413af97b196c747e33c1a63d820383ff9ccc3020e0eea8364b3d430fdb3b3b0019b6364ff1bf209`.
- A pré-release publicada anterior continua sendo `v0.1.1-test.1`, pacote
  `0.1.1-1`, SHA-256
  `78eac4c8c72119af3b83b0ea71f9627ff3903bccce7e5c244752424ffdc27971`.
- Workflow anterior [47663415875](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/47663415875)
  passou; checksums publicados foram baixados e verificados.

## Build e verificações

Na pasta `packaging/`:

```bash
makepkg --printsrcinfo | diff -u .SRCINFO -
makepkg --cleanbuild --noconfirm --nodeps
namcap PKGBUILD cachyos-boot-rescue-0.1.1-2-x86_64.pkg.tar.zst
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
implicitamente satisfeitas; não reportou erros no pacote atual.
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
