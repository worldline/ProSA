# Lifecycle and Security

This section is for people who operate ProSA in production over time: keeping the toolchain current, tracking dependencies, and shipping security fixes.

## What runs in production

A ProSA instance is a single compiled binary.
No Rust toolchain, package manager, or runtime is needed on the hosts that run it.

What the binary contains determines how each part gets patched:

| Component | Linking | How it is patched |
|---|---|---|
| ProSA, processors, adaptors, third-party crates | Static | Rebuild and redeploy |
| Rust standard library | Static | Rebuild with a fixed toolchain and redeploy |
| System libraries (libc, OpenSSL with the default `openssl` feature) | Dynamic | OS package updates |
| OpenSSL with the `openssl-vendored` feature | Static | Rebuild and redeploy |

Anything statically linked is fixed by rebuilding and redeploying.
This applies to any compiled or packaged artifact (C/C++, Go, Java fat jars, container images), so make sure that path is fast and routine.

## Rust toolchain

Rust ships a new stable release every six weeks.
Security fixes land in the latest stable release, or in a point release on top of it.
Rust guarantees backward compatibility across 1.x releases, apart from rare soundness or inference fixes.
Every release is checked against the test suites of the crates.io ecosystem before it ships.
Upgrading the toolchain is a routine version bump, not a migration.

The ProSA project builds and lints its workspace against the latest stable release on every change and every day.
ProSA uses the Rust 2024 edition.

For your instances, we recommend that you:
- Build release binaries with the **stable** channel only.
- Move to each new stable release as it ships, and apply security point releases within your patching deadline.
- Record the `rustc --version` used for every release.

If your policy requires a vendor-supported toolchain, Linux distributions and commercial vendors offer supported Rust toolchains.

## Dependencies

The ProSA project checks its dependencies with [cargo-deny](https://embarkstudios.github.io/cargo-deny/) on every change and every day:
- **Advisories**: known vulnerabilities and unmaintained crates from the [RustSec advisory database](https://rustsec.org). Yanked crates are denied. Any ignored advisory is listed in `deny.toml` with its reason.
- **Licenses**: only an explicit list of licenses is accepted.
- **Sources**: crates can only come from crates.io. Unknown registries and git repositories are denied.

Do the same for your instances:
- Commit `Cargo.lock`, so that a tag always rebuilds with the same dependency versions.
- Add a `deny.toml` (`cargo deny init` generates one) and restrict `[sources]` to the registries and git repositories you trust.
- Run `cargo deny check` in CI and make it **fail** the pipeline on release builds.
- Run it again on a schedule against the `Cargo.lock` of every version deployed in production. New advisories are published for code that has already shipped.

```bash
cargo install --locked cargo-deny
cargo deny check advisories licenses sources
```

## Inventory of deployed binaries

To know what is inside a binary that is already deployed, build it with [cargo-auditable](https://github.com/rust-secure-code/cargo-auditable).
It embeds the dependency list in the binary at a cost of a few kilobytes:

```bash
cargo install --locked cargo-auditable cargo-audit
cargo auditable build --release
# Check a binary against the advisory database, even years after it was built
cargo audit bin target/release/my-prosa
```

Scanners such as Trivy, Grype, and Syft also read this embedded data.
Build with `cargo auditable` before you package. [cargo-generate-rpm](https://crates.io/crates/cargo-generate-rpm) packages the existing binary, and [cargo-deb](https://crates.io/crates/cargo-deb) can skip its own build with `--no-build`.

If you need a standalone SBOM, [cargo-cyclonedx](https://crates.io/crates/cargo-cyclonedx) generates a CycloneDX document from your project. Store it next to the released binary.

## Shipping a fix

Whether a vulnerability is in a crate, the standard library, or the toolchain, it follows the same path:

``` mermaid
flowchart LR
    detect(Advisory detected)
    update(Update crate or toolchain)
    build(Rebuild and test)
    deploy(Redeploy)
    detect --> update --> build --> deploy
```

1. Identify the affected versions from the scheduled check or from the binary scan.
2. Update the dependency (`cargo update -p <crate>`) or the pinned toolchain.
3. Rebuild, run your tests, and tag a release.
4. Redeploy the new binary with your usual tooling.
