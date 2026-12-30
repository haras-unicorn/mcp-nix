# Library

`mcp-nix` is also a Rust library. It is for a program that wants the same guard
and sandbox as the server, and wants to start, watch and stop the programs
itself.

Add it from [crates.io](https://crates.io/crates/mcp-nix):

```sh
cargo add mcp-nix
```

It needs `bubblewrap` on the `PATH`, and for the Nix parts `nix` and `bash` too.
The guard needs the absolute path of a hook. That can be `mcp-nix-hook` from the
`mcp-nix` package, or a program of your own, which Cargo then builds with your
project and at the version of the library:

```rust
use mcp_nix::hook::{HookError, check};

fn main() -> Result<(), HookError> {
  check(std::env::args().nth(1))
}
```

The nix daemon runs the hook, usually as root. Keep it where the programs of a
sandbox cannot write, and not in the `target` directory of a project they can
change. The daemon needs `nix` on its `PATH`.

## Prepared commands

Each of these returns a `std::process::Command` that has not been started:

| Function          | What it runs                     | Needs Nix |
| ----------------- | -------------------------------- | --------- |
| `sandbox_command` | a command                        | no        |
| `develop_command` | a command in a flake's dev shell | yes       |
| `package_command` | a program of a package           | yes       |

`develop_command` and `package_command` run `nix` before they return, so they
can block for minutes. `run_program`, `develop` and `run_package` are for a
caller that only wants the output: they run the command to its end.

## Example

This runs a command in the dev shell of a flake. The tests of the repository run
it too.

```rust
{{#include ../src/crates/mcp-nix/examples/library.rs:example}}
```

## What is checked for you

- [`commands`](./introduction.md#sandboxing), as `allowed_commands`.
- A command, package or flake reference that starts with a dash is refused, and
  so is a program of a package that is not a plain file name.
- With a guard, `nix` builds no
  [fixed-output derivation](./tools.md#fixed-output-derivations) and runs
  without network.

## What is up to you

- **The sandbox.** `RunOptions::sandbox` is `None` by default, which is **no
  sandbox**.
- **The nix daemon.** A program that can reach it can build without the guard,
  so never bind its socket, or `/nix` as a whole, into the sandbox of a program.
- **The guard.** Call `BuildGuard::verify` once before you rely on it.
- **The working directory.** It is used as given. Pass it through
  `confine_working_directory` when it comes from someone you do not trust, and
  bind it into the sandbox, for example with `bind_root_args`.
- **GPUs.** `with_cuda_sandbox_args` adds the arguments of `cuda_sandbox_args`
  to the ones of your sandbox, as the server does.
- **The standard streams.** A spawned program inherits them unless you set them.
- **Putting a program in front**, like a compositor. Build a new `Command` from
  the program and arguments of the prepared one, and carry over its working
  directory and environment.

The `commands` list is not a security boundary when someone you do not trust
picks the flake or the package, see [Sandboxing](./introduction.md#sandboxing).

## Build logs

`fetch_log` takes the same guard and returns the log of a build, for example of
the derivation that a failed `package_command` names. It only has logs of
builds, not the output of a program that ran.
