//! Runs a command in the dev shell of a flake, the way a program that uses the
//! library would. It takes the path of `mcp-nix-hook`, the directory of the
//! flake and the command. The documentation includes it, and
//! `tests/example.rs` runs it.

// ANCHOR: example
use std::path::Path;
use std::process::{Command, Stdio};

use mcp_nix::{
  BindRoot, BuildGuard, DEFAULT_BWRAP_COMMAND, DEFAULT_NIX_SANDBOX_ARGS,
  DEFAULT_SANDBOX_ARGS, RunOptions, bind_root_args, confine_working_directory,
  develop_command, parse_bwrap_command, parse_sandbox_args,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
  let arguments = std::env::args().skip(1).collect::<Vec<_>>();
  let [hook, directory, program] = arguments.as_slice() else {
    return Err("give mcp-nix-hook, a flake directory and a command".into());
  };

  let mut command = prepare(hook, Path::new(directory), program)?;
  command.stdin(Stdio::null()).spawn()?.wait()?;
  Ok(())
}

/// The sandboxed command that runs `program` in the dev shell of the flake in
/// `directory`.
pub fn prepare(
  hook: &str,
  directory: &Path,
  program: &str,
) -> Result<Command, Box<dyn std::error::Error>> {
  let cwd = confine_working_directory(".", directory)?;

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
    cwd: Some(cwd),
    sandbox: Some(sandbox),
    ..RunOptions::default()
  };

  Ok(develop_command(&guard, ".", program, &options)?)
}
// ANCHOR_END: example
