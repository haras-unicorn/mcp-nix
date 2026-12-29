//! Runs `cargo --version` in the dev shell of the flake in the current
//! directory, the way a program that uses the library would. It takes the path
//! of `mcp-nix-hook` as its argument. The documentation includes it.

// ANCHOR: example
use std::path::Path;
use std::process::Stdio;

use mcp_nix::{
  BindRoot, BuildGuard, DEFAULT_BWRAP_COMMAND, DEFAULT_NIX_SANDBOX_ARGS,
  DEFAULT_SANDBOX_ARGS, RunOptions, bind_root_args, confine_working_directory,
  develop_command, parse_bwrap_command, parse_sandbox_args,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
  let hook = std::env::args()
    .nth(1)
    .ok_or("give the path of mcp-nix-hook")?;
  let cwd = confine_working_directory(".", Path::new("."))?;

  let guard = BuildGuard::pre_build_hook(hook)
    .in_directory(cwd.clone())
    .sandboxed(
      parse_bwrap_command(DEFAULT_BWRAP_COMMAND),
      parse_sandbox_args(DEFAULT_NIX_SANDBOX_ARGS).unwrap_or_default(),
    );
  guard.verify()?;

  let mut sandbox =
    parse_sandbox_args(DEFAULT_SANDBOX_ARGS).unwrap_or_default();
  sandbox.extend(bind_root_args(Path::new(&cwd), BindRoot::ReadOnly));
  let options = RunOptions {
    args: vec!["--version".to_string()],
    cwd: Some(cwd),
    sandbox: Some(sandbox),
    ..RunOptions::default()
  };

  let mut command = develop_command(&guard, ".", "cargo", &options)?;
  let mut child = command.stdin(Stdio::null()).spawn()?;
  child.wait()?;
  Ok(())
}
// ANCHOR_END: example
