//! The errors of the `nix` commands.

use crate::sandbox::SandboxError;

/// Errors produced while building a nix package or entering a dev shell.
#[derive(Debug, thiserror::Error)]
pub enum NixError {
  /// Failed to spawn the `nix` binary.
  #[error("failed to run nix: {source}")]
  Spawn {
    /// The underlying I/O error.
    #[source]
    source: std::io::Error,
  },
  /// Failed to set up the sandbox the `nix` command runs in.
  #[error("failed to set up the sandbox of nix: {0}")]
  NixSandbox(#[source] SandboxError),
  /// The package or flake reference starts with a dash, so `nix` would take
  /// it for an option, which could turn off what the guard relies on.
  #[error(
    "{reference:?} is not a reference to a package or flake: it starts with a \
     dash, so nix would take it for an option"
  )]
  OptionAsReference {
    /// The reference as it was given.
    reference: String,
  },
  /// The command to run in the dev shell starts with a dash, so bubblewrap
  /// would take it for an option, which could undo the sandbox.
  #[error(
    "{command:?} is not a command: it starts with a dash, so the sandbox \
     would take it for an option"
  )]
  OptionAsCommand {
    /// The command as it was given.
    command: String,
  },
  /// The program of a package is not a plain file name, so it could be
  /// something from outside of the package.
  #[error(
    "{program:?} is not a program of a package: it has to be a plain \
           file name"
  )]
  NotAProgramName {
    /// The program as it was given.
    program: String,
  },
  /// The working directory is not allowed.
  #[error("{0}")]
  WorkingDirectory(#[source] SandboxError),
  /// The pre-build hook cannot be relied on, so nothing was run.
  #[error("the build guard cannot be relied on: {detail}")]
  Guard {
    /// What is wrong with it.
    detail: String,
  },
  /// `nix build` exited with a non-zero status.
  #[error("nix build failed:\n{stderr}")]
  BuildFailed {
    /// The standard error output of the `nix` command.
    stderr: String,
  },
  /// `nix build` printed nothing to stdout.
  #[error("nix build produced no output")]
  EmptyOutput,
  /// `nix print-dev-env` exited with a non-zero status.
  #[error("failed to capture the dev shell environment:\n{stderr}")]
  DevelopEnv {
    /// The standard error output of the `nix` command.
    stderr: String,
  },
  /// The output of `nix print-dev-env` could not be parsed.
  #[error("failed to parse the dev shell environment")]
  DevelopEnvParse,
  /// Failed to run a program from the built package.
  #[error("failed to run the built package: {0}")]
  Run(#[source] SandboxError),
  /// Failed to set up the sandbox for a dev shell command.
  #[error("failed to set up the dev shell sandbox: {0}")]
  DevelopSandbox(#[source] SandboxError),
  /// The command run inside the dev shell exited with a non-zero status.
  #[error("command {program} failed:\n{stderr}")]
  CommandFailed {
    /// The command being run.
    program: String,
    /// The standard error output of the command.
    stderr: String,
  },
  /// The program or command is not in the allow list of the `commands`
  /// setting.
  #[error("command {command} is not in the allowed commands")]
  CommandNotAllowed {
    /// The program or command being run.
    command: String,
  },
  /// `nix flake check` exited with a non-zero status.
  #[error("nix flake check failed:\n{stderr}")]
  CheckFailed {
    /// The standard error output of the `nix` command.
    stderr: String,
  },
  /// `nix log` exited with a non-zero status.
  #[error("nix log failed:\n{stderr}")]
  LogFailed {
    /// The standard error output of the `nix` command.
    stderr: String,
  },
}

impl NixError {
  /// The refusal of [`check_command`](crate::sandbox::check_command) or [`check_program`](crate::sandbox::check_program) as an error of the
  /// tools.
  pub(super) fn refused(error: SandboxError) -> Self {
    match error {
      SandboxError::CommandNotAllowed { command } => {
        Self::CommandNotAllowed { command }
      }
      SandboxError::OptionAsCommand { command } => {
        Self::OptionAsCommand { command }
      }
      SandboxError::NotAProgramName { program } => {
        Self::NotAProgramName { program }
      }
      other => Self::DevelopSandbox(other),
    }
  }
}
