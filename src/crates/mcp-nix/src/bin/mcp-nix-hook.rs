//! Entry point of the `mcp-nix-hook` binary: a nix `pre-build-hook` that
//! refuses to build fixed-output, impure and sandbox-escaping derivations.
//!
//! Nix runs it before each build it does itself, with the derivation file as
//! the first argument, and does not build when it fails. It runs inside the
//! nix daemon, so what it prints on standard error ends up in the daemon log
//! and not with the caller. It has no arguments or configuration of its own to
//! parse because nix decides how it is called, and it looks `nix` up on the
//! `PATH` of the daemon.

use std::process::ExitCode;

fn main() -> ExitCode {
  // Nothing to do when logging cannot be set up, and nobody to tell.
  let _ = tracing_subscriber::fmt()
    .json()
    .with_writer(std::io::stderr)
    .try_init();

  let derivation = std::env::args().nth(1);

  match mcp_nix::hook::check(derivation.clone()) {
    Ok(()) => ExitCode::SUCCESS,
    Err(error) => {
      let reason = error.to_string();
      tracing::error!(
        derivation,
        reason,
        "refusing to build, ask the human to build it first"
      );
      ExitCode::FAILURE
    }
  }
}
