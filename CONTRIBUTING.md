# Contributing

Thanks for helping improve CachyOS Boot Rescue. Contributions from people are welcome; the project is experimental, so please keep changes narrow and document assumptions.

## Before opening an issue or pull request

- Search existing issues and discussions for the same topic.
- For bugs, include reproduction steps, expected and actual behavior, and relevant sanitized logs.
- Never include passwords, tokens, private keys, personal data, raw disk identifiers, filesystem UUIDs, or unredacted reports.
- Do not test against physical disks, a production installation, or a real EFI System Partition. Use fixtures, mocks, temporary directories, or disposable VMs.
- Do not claim real-hardware compatibility based only on automated tests.

## Development setup

Install Rust and Cargo 1.99 or newer, then work from the crate directory:

```bash
cd cachyos-boot-rescue
cargo build --locked
cargo test --all-targets
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
```

Storage and repair tests must use synthetic fixtures or temporary directories. Never let a test write to a host disk, boot configuration, EFI/NVRAM, `/boot`, or `/etc`.

## Pull requests

- Explain the user-visible change and the reason for it.
- Add focused tests for behavior changes.
- Update relevant documentation, including the compatibility matrix when test evidence changes.
- Report checks run and list tests, environments, and scenarios that were not run.
- Keep formatting and Clippy clean.

For design questions, start a [GitHub Discussion](https://github.com/danielbraga78/CachyOS-Boot-Rescue/discussions) before investing in a large change.
