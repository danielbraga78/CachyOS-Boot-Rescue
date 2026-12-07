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

### Pré-release publicada `v0.1.1-test.2`

- [x] Código-fonte fixado na tag imutável
  `source-v0.1.1-test.2.1` (commit `f452130`); SHA-256 do arquivo-fonte
  `ee9fc092a31ee54f471a215fe16c6970e5e0a7c5df06c0a6e87098963f2e1aff`.
- [x] Validação Rust local: fmt, Clippy, build e 715 testes passaram em stable
  e Rust 1.99.0.
- [x] Pacote Arch `0.1.1-2` construído e testado; SHA-256 local
  `e1db1881d140de447630183843312c3df52e3191b21e443e0e81fd2c4f7b5675`.
- [x] `namcap` sem erros; somente os avisos conhecidos de diretórios vazios e
  dependências implicitamente satisfeitas.
- [x] Workflow [47922340833](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/47922340833)
  passou integralmente.
- [x] Pré-release publicada com o pacote e checksums SHA-256/SHA-512; ambos
  foram baixados e verificados.
- [x] SHA-256 do pacote publicado:
  `a7df6e3450edb8ca99159dcb79f66abf29ee2844df16def52aed7be1c4ec6fe3`.
- [x] SHA-512 do pacote publicado:
  `e694a25cd1d1e42d9ea61971bd297a9396f9eb541500badc9413af97b196c747e33c1a63d820383ff9ccc3020e0eea8364b3d430fdb3b3b0019b6364ff1bf209`.

### Pré-release publicada `v0.1.1-test.1`

- [x] Código-fonte revisado e commitado em `176993b`; versão Cargo `0.1.1`.
- [x] Tag-fonte imutável `source-v0.1.1-test.1.1` publicada; SHA-256 do
  arquivo-fonte `1db466dcf684094dda56054c878343daa98df920911f5032a31f5e526a18eccb`.
- [x] Validação Rust local: fmt, Clippy, build e 701 testes passaram em stable
  e Rust 1.99.0.
- [x] Pacote Arch `0.1.1-1` construído; SHA-256 local
  `e8218c3174071ee8d1aca0601b3f49347e1ed193d647ea6a74041e5324f2e9bd`.
- [x] `namcap` sem erros; somente os avisos conhecidos de diretórios vazios e
  dependências implicitamente satisfeitas.
- [x] Workflow [47663415875](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/47663415875)
  passou integralmente.
- [x] Pré-release publicada com pacote e checksums SHA-256/SHA-512; ambos
  foram baixados e verificados.
- [x] SHA-256 do pacote publicado:
  `78eac4c8c72119af3b83b0ea71f9627ff3903bccce7e5c244752424ffdc27971`.
- [x] SHA-512 do pacote publicado:
  `9ad06cfc102c02870338bbc7b5552a89727106b05e81010f3b74b7c222a4059d5eb81b5206ef099b9f8bef8bd2c641896877f6cde9394b924d6880e99b7ec51`.

### Pré-release publicada `v0.1.0-test.9`

- [x] Reempacotamento do código de aplicação de `test.8`, sem mudanças
  funcionais, com `pkgrel` atualizado para `10`.
- [x] Tag-fonte imutável `source-v0.1.0-test.9.1`; SHA-256 do arquivo-fonte
  `4052a2f7c7f1518871e0951b2e63cd44960b0a4b6bc881ac27bd426e0bfa6c51`.
- [x] Validação Rust local: `cargo fmt --check`, Clippy com `-D warnings`,
  `cargo test --all-targets` (676 testes) e `cargo build --locked`.
- [x] Pacote Arch `0.1.0-10` construído a partir da tag-fonte; SHA-256 local
  `cf0200668779320629ea3ac67f77211dd694104cc112f51be0edb640671e9f92`.
- [x] `namcap` sem erros; somente os avisos conhecidos de diretórios vazios e
  dependências implicitamente satisfeitas.
- [x] Workflow [47582971308](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/47582971308)
  passou integralmente.
- [x] Pré-release publicada com pacote e checksums SHA-256/SHA-512; ambos
  foram baixados e verificados.
- [x] SHA-256 do pacote publicado:
  `2b974623eed59b44eff7bcf9f8381199360eb07260f256437c72828641f40d13`.
- [ ] Validação de instalação em rootfs descartável e VM UEFI ainda pendente.

### Candidato de pré-release `v0.1.0-test.8`

- [x] Configuração explícita de montagem adicionada antes da revisão do plano.
- [x] Planos de montagem Btrfs e seleção de ESP/subvolume incorporados.
- [x] Logging de encerramento da sessão adicionado.
- [x] Preferências persistentes adicionadas em `Docs/ai/PROJECT_PREFERENCES.md`.
- [x] Validação Rust local passou com 404 testes.
- [x] Tag-fonte imutável `source-v0.1.0-test.8.1`; SHA-256 do arquivo-fonte
  `70732604223d4423a000ef2d429c5710519d1e49f2953e694c6bb73bd67a2c01`.
- [x] Pacote local Arch `0.1.0-9` gerado; SHA-256
  `d722c87968af3fb9361202451b6674f916996232c649a32b00c9afc8fa4bc098`.
- [x] Workflow [47432238795](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/47432238795)
  passou integralmente.
- [x] Pré-release publicada com pacote e checksums SHA-256/SHA-512.
- [x] SHA-256 do pacote publicado:
  `831a586ef049ce50ffbd60c992f47ef7c357bd6ee6d7e0db4850e2bbe7bff0f5`.
- [ ] Validação de instalação em rootfs descartável e VM UEFI ainda pendente.

[`v0.1.0-test.7`](https://github.com/danielbraga78/CachyOS-Boot-Rescue/releases/tag/v0.1.0-test.7)
publica `cachyos-boot-rescue-0.1.0-8-x86_64.pkg.tar.zst`.

- Tag-fonte: `source-v0.1.0-test.7.1`.
- SHA-256 do fonte: `dabb6d2c32829e7d2f95bcec5f86a1a260f29bde1b1a3be780105b5fb2da14da`.
- SHA-256 do pacote: `958a12f6862a6a0ab9bf3b03318df3b4658328166c2da5e013e718b44a0d0e72`.
- CI de release: [46331496029](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/46331496029).
- Checksums publicados foram baixados e verificados.

### Candidato de pré-release `v0.1.0-test.6`

- [x] Refinamento da TUI: overlays modais, tema compartilhado, redraw sob
  demanda e layouts adaptativos; 374 testes passam localmente.
- [x] Tag-fonte imutável `source-v0.1.0-test.6.1` publicada; SHA-256 do
  arquivo-fonte `5c6cb19909397b9a71a3c15f12ddc302d77d2271f9bc49cdddb059086b10b951`.
- [x] `cargo fmt --check`, Clippy, `cargo test --all-targets` e
  `cargo build --locked` passaram localmente.
- [x] `makepkg --cleanbuild --noconfirm --nodeps` passou, incluindo `check()`,
  e gerou `cachyos-boot-rescue-0.1.0-7-x86_64.pkg.tar.zst`; o binário
  respondeu `cachyos-boot-rescue 0.1.0`.
- [x] `namcap` não reportou erros; os avisos de diretórios vazios e
  dependências implicitamente satisfeitas são os já documentados.
- [x] Metadados confirmam `0.1.0-7`, `x86_64`, dependência `gcc-libs` e
  ausência de pacote `-debug`.
- [x] SHA-256 do pacote local candidato:
  `a11bc238fb05e856a3cdb91a87a92366b27270b2ed018f58ddaae6be0fadfe04`.
- [x] Workflow [46330176929](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/46330176929)
  falhou em `cargo test --all-targets --locked`: oito testes tentavam criar
  terminais Crossterm em paralelo no runner headless.
- [x] A tag imutável `v0.1.0-test.6` não foi publicada como release.
- [ ] Validação de instalação em rootfs descartável e VM UEFI ainda pendentes.

### Pré-release publicada `v0.1.0-test.7`

- [x] Testes de estado/redraw da aplicação usam `TestBackend`, sem criar
  terminais Crossterm em paralelo; validação Rust local passou com 374 testes.
- [x] Tag-fonte imutável `source-v0.1.0-test.7.1` publicada; SHA-256 do
  arquivo-fonte `dabb6d2c32829e7d2f95bcec5f86a1a260f29bde1b1a3be780105b5fb2da14da`.
- [x] `makepkg --cleanbuild --noconfirm --nodeps` passou, incluindo `check()`,
  e gerou `cachyos-boot-rescue-0.1.0-8-x86_64.pkg.tar.zst`; o binário
  respondeu `cachyos-boot-rescue 0.1.0`.
- [x] `namcap` não reportou erros; apenas os avisos conhecidos de diretórios
  vazios e dependências implicitamente satisfeitas.
- [x] Metadados confirmam `0.1.0-8`, `x86_64`, dependência `gcc-libs` e
  ausência de pacote `-debug`.
- [x] SHA-256 do pacote local candidato:
  `8d5f195fb8862f88aae956f036a9910e2d166ef7e437a91ba8f6bdfd3d79c84d`.
- [x] Workflow passou integralmente:
  [46331496029](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/46331496029).
- [x] Pré-release publicada com pacote e checksums SHA-256/SHA-512; assets
  baixados e verificados.
- [ ] Validação de instalação em rootfs descartável e VM UEFI ainda pendentes.

É uma pré-release experimental. Testes automatizados e sucesso do workflow não
certificam instalação, reparo ou boot em VM/hardware real; consulte o
[status atual](../ai/CURRENT_STATUS.md) e a
[matriz de validação](../testing/HARDWARE_MATRIX.md).
