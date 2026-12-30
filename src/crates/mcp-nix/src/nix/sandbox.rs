//! The bubblewrap sandbox of the `nix` commands.

use std::path::Path;

use crate::sandbox::{SandboxError, resolve_bwrap_command, resolve_on_path};

/// The variables that say where nix keeps the answers a user saved about the
/// settings of flakes. An answer is saved for a setting and its value, not for
/// a flake, so any flake would get it. Without them nix looks in `HOME`, which
/// is empty in the sandbox.
const SAVED_ANSWERS_VARIABLES: [&str; 2] = ["NIX_DATA_HOME", "XDG_DATA_HOME"];

/// The bubblewrap sandbox the `nix` commands of the tools run in.
///
/// The pre-build hook only sees builds. What nix fetches while it evaluates,
/// like a flake input or `builtins.fetchurl`, is done by the `nix` command
/// itself, so that command runs without network. Evaluation then only has what
/// is in the nix store, and whatever is missing has to be fetched by a human
/// first, like a fixed-output derivation.
///
/// The sandbox keeps the socket of the nix daemon, which does the building and
/// the downloading of cached outputs, with the hook. A sandbox that has more
/// than that, in particular a way to run `nix` again with a socket to the
/// daemon and no hook, undoes the hook as well.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NixSandbox {
  bwrap_command: Vec<String>,
  args: Vec<String>,
}

impl NixSandbox {
  /// A sandbox run by the given bubblewrap command with the given
  /// arguments. The working directory of a command is added to the arguments,
  /// read-only.
  pub(crate) fn new(bwrap_command: Vec<String>, args: Vec<String>) -> Self {
    Self {
      bwrap_command,
      args,
    }
  }

  /// The program and arguments that run `nix` with the given arguments in the
  /// sandbox. The working directory comes after the sandbox arguments, so
  /// that it shows through a `--tmpfs` of its parent. That is also why it
  /// cannot be `/`.
  pub(crate) fn wrap(
    &self,
    nix: &str,
    nix_args: &[String],
    cwd: Option<&str>,
  ) -> Result<(String, Vec<String>), SandboxError> {
    let bwrap = resolve_bwrap_command(&self.bwrap_command)?;
    let Some((program, bwrap_args)) = bwrap.split_first() else {
      return Err(SandboxError::EmptyCommand);
    };
    let spawn = |source| SandboxError::Spawn {
      program: nix.to_string(),
      source,
    };
    let cwd = working_directory(cwd).map_err(spawn)?;
    if is_filesystem_root(&cwd) {
      return Err(SandboxError::FilesystemRoot);
    }
    let nix = absolute(nix).map_err(spawn)?;

    let mut arguments = bwrap_args.to_vec();
    arguments.extend(self.args.iter().cloned());
    for variable in SAVED_ANSWERS_VARIABLES {
      arguments.extend(["--unsetenv", variable].map(str::to_string));
    }
    arguments.extend(
      [
        "--ro-bind",
        cwd.as_str(),
        cwd.as_str(),
        "--chdir",
        cwd.as_str(),
      ]
      .map(str::to_string),
    );
    arguments.push(nix);
    arguments.extend(nix_args.iter().cloned());

    Ok((program.clone(), arguments))
  }
}

fn working_directory(cwd: Option<&str>) -> Result<String, std::io::Error> {
  match cwd {
    Some(cwd) => Ok(cwd.to_string()),
    None => {
      std::env::current_dir().map(|dir| dir.to_string_lossy().into_owned())
    }
  }
}

/// Whether the directory is `/`, also when it is written another way or is a
/// link to it.
fn is_filesystem_root(directory: &str) -> bool {
  let directory = Path::new(directory);
  std::fs::canonicalize(directory)
    .as_deref()
    .unwrap_or(directory)
    == Path::new("/")
}

/// The program as an absolute path with its links followed, because the
/// sandbox has neither the `PATH` of the server nor its links outside of the
/// nix store.
fn absolute(program: &str) -> Result<String, std::io::Error> {
  let path = if program.contains('/') {
    program.to_string()
  } else {
    resolve_on_path(program)?
  };
  Ok(
    std::fs::canonicalize(&path)
      .map_or(path, |canonical| canonical.to_string_lossy().into_owned()),
  )
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::sandbox::split_args;

  #[test]
  fn the_nix_sandbox_wraps_nix_and_adds_the_working_directory_last() {
    let sandbox =
      NixSandbox::new(split_args("sh"), split_args("--unshare-all --tmpfs"));

    let (_, arguments) = sandbox
      .wrap("/bin/nix", &["build".to_string()], Some("/work"))
      .unwrap();

    assert_eq!(
      arguments,
      [
        "--unshare-all",
        "--tmpfs",
        "--unsetenv",
        "NIX_DATA_HOME",
        "--unsetenv",
        "XDG_DATA_HOME",
        "--ro-bind",
        "/work",
        "/work",
        "--chdir",
        "/work",
        "/bin/nix",
        "build"
      ]
    );
  }

  #[test]
  fn the_nix_sandbox_refuses_to_run_in_the_filesystem_root() {
    let sandbox = NixSandbox::new(split_args("sh"), Vec::new());

    for cwd in ["/", "//", "/tmp/.."] {
      let result = sandbox.wrap("/bin/nix", &[], Some(cwd));

      assert!(
        matches!(result, Err(SandboxError::FilesystemRoot)),
        "{cwd}: {result:?}"
      );
    }
  }

  #[test]
  fn the_nix_sandbox_with_an_unknown_bubblewrap_command_is_an_error() {
    let sandbox =
      NixSandbox::new(split_args("mcp-nix-no-such-bwrap"), Vec::new());

    let result = sandbox.wrap("/bin/nix", &[], Some("/work"));

    assert!(matches!(result, Err(SandboxError::SandboxSpawn { .. })));
  }
}
