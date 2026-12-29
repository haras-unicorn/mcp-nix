//! Running the programs of packages.

use std::process::Command;

use super::{BuildGuard, NixError, build_package};
use crate::sandbox::{RunOptions, check_program, program_command, run_command};

/// Build the given nix package and prepare the command that runs one of its
/// programs, without running it. The caller starts, watches and stops it.
///
/// The build happens before this returns, so it blocks, possibly for minutes.
/// A relative `package` is taken from the directory of the guard, see
/// [`BuildGuard::in_directory`], and not from [`RunOptions::cwd`].
///
/// The command is like the one of [`sandbox_command`](crate::sandbox_command):
/// the same goes for the sandbox, the standard streams and putting another
/// program in front. The sandbox of the program must not reach the nix daemon,
/// or the guard is undone.
///
/// # Errors
///
/// A `program` that is not a plain file name or that
/// [`RunOptions::allowed_commands`] does not allow is refused, and so is a
/// `package` that starts with a dash. A failed build is an error too, and
/// [`fetch_log`](crate::fetch_log) has its log.
///
/// ```no_run
/// use mcp_nix::{BuildGuard, RunOptions, package_command};
///
/// let guard = BuildGuard::pre_build_hook("/path/to/mcp-nix-hook");
/// let options = RunOptions::default();
/// let mut command =
///   package_command(&guard, "nixpkgs#hello", "hello", &options)?;
///
/// let mut child = command.spawn()?;
/// child.wait()?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn package_command(
  guard: &BuildGuard,
  package: &str,
  program: &str,
  options: &RunOptions,
) -> Result<Command, NixError> {
  // Checked here too, so that a refused program builds nothing.
  check_program(program, &options.allowed_commands)
    .map_err(NixError::refused)?;

  let store_path = build_package(guard, package, options.show_trace)?;
  program_command(&store_path, program, options).map_err(NixError::Run)
}

/// Build the given nix package and run one of its programs, returning the
/// program's standard output. See [`package_command`].
pub fn run_package(
  guard: &BuildGuard,
  package: &str,
  program: &str,
  options: &RunOptions,
) -> Result<String, NixError> {
  let process = package_command(guard, package, program, options)?;
  run_command(process, options, program).map_err(NixError::Run)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_program_that_is_a_path_is_refused_before_nix_runs() {
    let result = run_package(
      &BuildGuard::unguarded(),
      ".",
      "../../bin/sh",
      &RunOptions::default(),
    );

    assert!(matches!(result, Err(NixError::NotAProgramName { .. })));
  }
}
