# Empacotamento Arch

## Estado atual

- Pacote: `cachyos-boot-rescue` `0.1.0-6`, arquitetura `x86_64`.
- Pré-release: [`v0.1.0-test.5`](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.0-test.5).
- Fonte imutável: `source-v0.1.0-test.5.1`, SHA-256
  `30e567249863a12e921f690648801a47c7712dc80513a448bc2291b7a33b0dc8`.
- SHA-256 do pacote publicado:
  `f9ed6635949fcd25916ecd522c2e694fc69112ac7d1412b9c18e59bc5b37694b`.

## Build e verificações

Na pasta `packaging/`:

```bash
makepkg --printsrcinfo | diff -u .SRCINFO -
makepkg --cleanbuild --noconfirm --nodeps
namcap PKGBUILD cachyos-boot-rescue-0.1.0-6-x86_64.pkg.tar.zst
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
