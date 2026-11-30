# Matriz de validação e compatibilidade

**Atualizada:** 29/11/2026

Testes automatizados usam fixtures, mocks e diretórios temporários. Eles
validam o comportamento do código, não a compatibilidade de uma instalação
real ou a possibilidade de inicializar após um reparo.

## Evidência atual

- CI passou em `cargo fmt`, Clippy, testes, build e MSRV Rust 1.99.0
  ([run 46272494201](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/46272494201)).
- Descoberta em uma VM CachyOS Live UEFI encontrou uma partição GPT Linux
  ext4 não montada após a classificação do GUID `Linux root (x86-64)` ser
  corrigida. Essa observação é específica àquela VM e não certifica suporte
  geral.
- O workflow da pré-release `v0.1.0-test.5` passou; não executou reparos nem
  testes de boot em VM ([run 46272822568](https://github.com/danielbraga78/CachyOS-Boot-Rescue/actions/runs/46272822568)).

## Cenários e status

| Cenário | Status | Limite da evidência |
|---|---|---|
| Parsing e descoberta com fixtures: SATA/NVMe, GPT/MBR, ESP, ext4, Btrfs, LUKS | `tested` | Fixtures e testes automatizados; não equivalem a discos reais |
| Diagnóstico e planos de reparo GRUB/Limine/initramfs | `tested` | Planejamento/validações simulados; nenhuma mutação real |
| Backup, journal, rollback e injeção de falhas | `tested` | Fixtures e diretórios temporários |
| Imagens de filesystem com loop devices e mounts privilegiados | `untested` | Harness seguro ainda não executado |
| Instalação e reparo em VM UEFI descartável | `untested` | CI de release não executa VM |
| Boot real, firmware/NVRAM ou hardware físico | `untested` | Fora dos testes locais; não usar discos do desenvolvedor |
| LVM, RAID mdadm, ZFS e Secure Boot ativo | `untested` | Não há evidência suficiente para afirmar compatibilidade |

Para criar ou revisar fixtures, consulte
[`TEST_FIXTURES.md`](TEST_FIXTURES.md). Mantenha `untested` até que haja
evidência reproduzível específica para o cenário.
