# Empacotamento Arch

## Estado atual

- Pacote: `cachyos-boot-rescue` `0.1.0-10`, arquitetura `x86_64`.
- Pré-release: [`v0.1.0-test.9`](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.0-test.9).
- Fonte imutável: `source-v0.1.0-test.9.1`, SHA-256
  `4052a2f7c7f1518871e0951b2e63cd44960b0a4b6bc881ac27bd426e0bfa6c51`.
- SHA-256 do pacote local candidato:
  `cf0200668779320629ea3ac67f77211dd694104cc112f51be0edb640671e9f92`.
- SHA-256 do pacote publicado:
  `2b974623eed59b44eff7bcf9f8381199360eb07260f256437c72828641f40d13`.
- Workflow de release [47582971308](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/47582971308)
  passou; checksums publicados foram baixados e verificados.

## Build e verificações

Na pasta `packaging/`:

```bash
makepkg --printsrcinfo | diff -u .SRCINFO -
makepkg --cleanbuild --noconfirm --nodeps
namcap PKGBUILD cachyos-boot-rescue-0.1.0-10-x86_64.pkg.tar.zst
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
