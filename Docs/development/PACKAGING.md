# Empacotamento Arch

## Estado atual

- Pacote: `cachyos-boot-rescue` `0.1.0-8`, arquitetura `x86_64`.
- Pré-release: [`v0.1.0-test.7`](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.0-test.7).
- Fonte imutável: `source-v0.1.0-test.7.1`, SHA-256
  `dabb6d2c32829e7d2f95bcec5f86a1a260f29bde1b1a3be780105b5fb2da14da`.
- SHA-256 do pacote publicado:
  `958a12f6862a6a0ab9bf3b03318df3b4658328166c2da5e013e718b44a0d0e72`.

## Build e verificações

Na pasta `packaging/`:

```bash
makepkg --printsrcinfo | diff -u .SRCINFO -
makepkg --cleanbuild --noconfirm --nodeps
namcap PKGBUILD cachyos-boot-rescue-0.1.0-8-x86_64.pkg.tar.zst
```

O pacote usa `cargo build --release --locked` e executa
`cargo test --all-targets --locked` no `check()`. A CI da release também roda
formatação, Clippy, testes, build, `makepkg`, `namcap` e checksums.

## Conteúdo e efeitos

- Binário em `/usr/bin/cachyos-boot-rescue`; licenças e documentação em
  `/usr/share/`.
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
