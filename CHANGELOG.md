# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.4.0](https://github.com/haras-unicorn/mcp-nix/compare/v0.3.0...v0.4.0) - 2026-12-30

### Added

- [**breaking**] choose binary caches, and refuse to run nix in / ([#38](https://github.com/haras-unicorn/mcp-nix/pull/38))

## [0.3.0](https://github.com/haras-unicorn/mcp-nix/compare/v0.2.2...v0.3.0) - 2026-12-29

### Added

- prepared commands ([#35](https://github.com/haras-unicorn/mcp-nix/pull/35))

## [0.2.2](https://github.com/haras-unicorn/mcp-nix/compare/v0.2.1...v0.2.2) - 2026-11-09

### Added

- cuda in sandbox and podman ([#31](https://github.com/haras-unicorn/mcp-nix/pull/31))

## [0.2.1](https://github.com/haras-unicorn/mcp-nix/compare/v0.2.0...v0.2.1) - 2026-11-06

### Fixed

- set proper uid gid ([#28](https://github.com/haras-unicorn/mcp-nix/pull/28))
- flake registry ([#26](https://github.com/haras-unicorn/mcp-nix/pull/26))

## [0.2.0](https://github.com/haras-unicorn/mcp-nix/compare/v0.1.5...v0.2.0) - 2026-11-06

### Fixed

- hardening ([#24](https://github.com/haras-unicorn/mcp-nix/pull/24))

## [0.1.5](https://github.com/haras-unicorn/mcp-nix/compare/v0.1.4...v0.1.5) - 2026-10-30

### Fixed

- keep sandbox env --setenv ([#20](https://github.com/haras-unicorn/mcp-nix/pull/20))

## [0.1.4](https://github.com/haras-unicorn/mcp-nix/compare/v0.1.3...v0.1.4) - 2026-08-22

### Added

- nix log tool ([#18](https://github.com/haras-unicorn/mcp-nix/pull/18))

### Fixed

- *(lib)* remove redundant tool and schemars descriptions and let them use doc comments ([#16](https://github.com/haras-unicorn/mcp-nix/pull/16))

### Other

- add changelog to cspell exceptions ([#19](https://github.com/haras-unicorn/mcp-nix/pull/19))

## [0.1.3](https://github.com/haras-unicorn/mcp-nix/compare/v0.1.2...v0.1.3) - 2026-08-13

### Fixed

- make wrapper and bwrap args more nixos friendly ([#12](https://github.com/haras-unicorn/mcp-nix/pull/12))

## [0.1.2](https://github.com/haras-unicorn/mcp-nix/compare/v0.1.1...v0.1.2) - 2026-08-13

### Fixed

- document installation in various environments and fix release workflow ([#10](https://github.com/haras-unicorn/mcp-nix/pull/10))

## [0.1.1](https://github.com/haras-unicorn/mcp-nix/compare/v0.1.0...v0.1.1) - 2026-08-13

### Added

- nix check tool and --show-trace option for everything ([#9](https://github.com/haras-unicorn/mcp-nix/pull/9))
- allowed commands ([#8](https://github.com/haras-unicorn/mcp-nix/pull/8))
- nix develop tool ([#6](https://github.com/haras-unicorn/mcp-nix/pull/6))
- nix run tool and sandbox ([#5](https://github.com/haras-unicorn/mcp-nix/pull/5))
- nix build tool ([#3](https://github.com/haras-unicorn/mcp-nix/pull/3))

## [0.1.0](https://github.com/haras-unicorn/mcp-nix/releases/tag/v0.1.0) - 2026-08-12

### Added

- init ([#1](https://github.com/haras-unicorn/mcp-nix/pull/1))
- add README.md
