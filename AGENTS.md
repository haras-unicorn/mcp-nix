# AGENTS.md

`mcp-nix` is an MCP server that provides nix tooling over stdio: building,
running, checking and logging, with programs run inside a bubblewrap sandbox. It
is a Rust Cargo workspace built on
[haraspkgs](https://github.com/haras-unicorn/haraspkgs).

## Structure

- `src/crates` - the Cargo workspace members. Today a single crate, `mcp-nix`,
  that is both a library (`lib.rs` only declares modules and the prelude; the
  server lives in `server.rs`, everything that runs Nix in `nix/`, and
  everything about bubblewrap, which does not need Nix, in `sandbox/`) and two
  binaries: `mcp-nix` (`args`, `config`, `log`, `run` and `show`, which prints
  the schema and the effective configuration, around `main`) and `mcp-nix-hook`
  in `src/bin`, the program `nix` runs before each build.
- `src/crates/*/tests` - integration tests that drive a real `nix`.
- `src/crates/*/examples` - how to use the library. The documentation includes
  them, and `tests/example.rs` runs them, because `cargo test` only builds
  examples.
- `src/nix/tests` - NixOS VM tests, for example the one of `mcp-nix-podman`.
  They are flake checks, so `nix flake check` runs them, and a single one can be
  built as `checks.<system>.nixos-test-<name>`.
- `src/nix` - every Nix file, each a flake-parts module for haraspkgs:
  `systems.nix`, the package overlays in `packages/`, the overlays of programs
  that run on the machine and not in CI in `overlays/` (the GPU test, run by
  `dev test-cuda`), the dev shell in `dev/` and the VM tests in `tests/`.
- `docs` - the mdBook. It includes parts of `README.md` and of the Rust sources
  through anchors, so moving either means updating the includes.
- `Cargo.toml` and `clippy.toml` at the root hold the shared package metadata,
  the lints and the profiles.

## Development

Enter the default dev shell (`nix develop`, or direnv). It provides the Rust
toolchain, the formatters and the `dev` CLI; run `dev --help` for the commands.

- `dev format` formats the repository, `dev check` runs the checks. Clippy with
  `-D warnings` and the Rust tests are checks, so they also run in
  `nix flake check`.
- `dev run` runs the server over stdio, with the locally built hook.

The tests only need `nix` on the system. They build self-contained flakes in
temporary directories, and pin nixpkgs to the revision locked in `flake.lock`
through `MCP_NIX_NIXPKGS_REV`, which the dev shell sets.

## Configuration

The binary reads its settings (see `Config` in `config.rs`) from defaults, then
a TOML file (`--config`, or `mcp-nix.toml` in the current directory), then
`MCP_NIX__<KEY>` environment variables. The library itself never reads the
environment.

Bubblewrap is run through configurable commands (`bwrap_command` for the
programs, `nix_bwrap_command` for `nix`), so it can be wrapped in another
program, for example `nsenter`.

Every `nix` command the server runs goes through the `BuildGuard` in
`nix/guard.rs`, which builds on `nix/hook.rs` (the decision of the hook, and
`PreBuildHook`, how `nix` is made to use it), `nix/sandbox.rs` (`NixSandbox`,
the bubblewrap sandbox of `nix`) and `nix/substituters.rs` (which binary caches
`nix` may download from). Against building and fetching it does two things:

- It gives `nix` the `pre-build-hook` setting, pointing at `mcp-nix-hook`
  (`pre_build_hook`), which refuses to build fixed-output derivations. That is
  why the server needs a trusted nix user. `allow_fod` turns the hook off.
- It runs `nix` in its own bubblewrap sandbox without network
  (`nix_bwrap_args`), because the hook cannot see what evaluation fetches. The
  daemon socket is the one way out of it, and the `bwrap_args` of the programs
  must not have it.

The guard checks both at startup. `docs/tools.md` has the details.

The server does not trust the settings of flakes (`nixConfig`) at all, because
the caller can write a flake and an accepted setting can undo the guard. This
holds until it is decided whether trusting any of them makes sense for an MCP
server, so do not add a way to accept them without that decision.

## Generated files

The dev shell owns these, and entering it rewrites them. Edit the dev module in
`src/nix/dev/shell.nix` and not the files: `.gitignore`, `.gitattributes`,
`.envrc`, `LICENSE.md`, `CODE_OF_CONDUCT.md` and `.github/workflows`. Tool
configuration (EditorConfig, Prettier, cspell, the editor's language servers) is
delivered by the shell and is not committed. `.cargo/config.toml` is linked into
the checkout from the store and is git-ignored.

## Dependencies and building

Cargo has no network in the sandbox, so the dev shell vendors the locked
dependencies with crane and links the vendor config as `.cargo/config.toml`.
Because of that, update `Cargo.lock` outside the shell (the update workflow
does). The package is built with crane for the musl target as static binaries
and wrapped so that `nix`, `bubblewrap` and `bash` are on the `PATH` of
`mcp-nix` and `nix` is on the `PATH` of `mcp-nix-hook`. The wrapper of `mcp-nix`
also defaults `MCP_NIX__PRE_BUILD_HOOK` to the hook in the same package.

The package overlay in `src/nix/packages/mcp-nix.nix` uses crane and
rust-overlay from haraspkgs' inputs directly. This deviates from using
haraspkgs' Rust helpers because those live in an overlay that haraspkgs does not
export to downstream flakes.

## Releases

release-plz opens release pull requests and tags from conventional commits. A
tag triggers the release workflow, which attaches static binaries (`mcp-nix` and
`mcp-nix-hook`) for each architecture to the GitHub release.
