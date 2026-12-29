//! Runs the example of the library, so that what the documentation shows keeps
//! working. Cargo only builds examples, and `test = true` on one would run the
//! tests inside it and not its `main`.

#![allow(clippy::print_stderr, reason = "a skipped test says why on stderr")]

mod common;

#[path = "../examples/library.rs"]
#[allow(dead_code, reason = "the test calls what `main` calls, and not `main`")]
mod library;

use std::path::Path;

use common::{bwrap_usable, for_each_flake};

/// Where the nix daemon listens, which the default sandbox of `nix` needs.
const DAEMON_SOCKET: &str = "/nix/var/nix/daemon-socket/socket";

#[test]
fn the_library_example_runs_a_command_of_the_dev_shell() {
  if !bwrap_usable() {
    return;
  }
  if !Path::new(DAEMON_SOCKET).exists() {
    eprintln!("skipping example test: there is no nix daemon");
    return;
  }
  for_each_flake(|fixture| {
    let Some(program) = fixture.package_program else {
      return;
    };

    let output = library::prepare(
      env!("CARGO_BIN_EXE_mcp-nix-hook"),
      &fixture.flake.dir,
      program,
    )
    .unwrap()
    .output()
    .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stdout.contains("Hello, world!"), "{stdout}\n{stderr}");
  });
}
