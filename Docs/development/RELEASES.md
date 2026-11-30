# Releases

## Política

- Tags `v<versão>` são releases estáveis; `v<versão>-test.<n>` são
  pré-releases. Tags publicadas são imutáveis; correções exigem nova tag.
- `pkgrel` aumenta a cada empacotamento da mesma versão do crate.
- O push de uma tag `v*` inicia `.github/workflows/release.yml`, que executa
  verificações Rust, compila e empacota para Arch, roda `namcap`, gera
  SHA-256/SHA-512 e publica os assets no GitHub.
- O AUR não é atualizado automaticamente nem está publicado.

## Release atual

[`v0.1.0-test.5`](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.0-test.5)
publica `cachyos-boot-rescue-0.1.0-6-x86_64.pkg.tar.zst`.

- Tag-fonte: `source-v0.1.0-test.5.1`.
- SHA-256 do fonte: `30e567249863a12e921f690648801a47c7712dc80513a448bc2291b7a33b0dc8`.
- SHA-256 do pacote: `f9ed6635949fcd25916ecd522c2e694fc69112ac7d1412b9c18e59bc5b37694b`.
- CI de release: [46272822568](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/46272822568).
- Checksums publicados foram baixados e verificados.

É uma pré-release experimental. Testes automatizados e sucesso do workflow não
certificam instalação, reparo ou boot em VM/hardware real; consulte o
[status atual](../ai/CURRENT_STATUS.md) e a
[matriz de validação](../testing/HARDWARE_MATRIX.md).
