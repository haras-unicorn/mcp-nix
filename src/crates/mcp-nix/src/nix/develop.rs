//! Running commands in dev shells.

use std::collections::HashMap;
use std::process::Command;

use super::{BuildGuard, NixError, reference};
use crate::sandbox::{
  RunOptions, SandboxError, check_command, prepare_command, resolve_on_path,
  run_command,
};

/// Environment variables a dev shell must not override, matching `nix develop`.
const IGNORED_DEV_ENV: &[&str] = &[
  "BASHOPTS",
  "HOME",
  "NIX_BUILD_TOP",
  "NIX_ENFORCE_PURITY",
  "NIX_LOG_FD",
  "NIX_REMOTE",
  "PPID",
  "SHELLOPTS",
  "SSL_CERT_FILE",
  "TEMP",
  "TEMPDIR",
  "TERM",
  "TMP",
  "TMPDIR",
  "TZ",
  "UID",
];

/// The dev shell environment captured with `nix print-dev-env`.
struct DevShellEnv {
  /// Environment variables as name/value pairs.
  vars: Vec<(String, String)>,
  /// Shell functions as name/body pairs.
  bash_functions: Vec<(String, String)>,
}

/// The JSON output of `nix print-dev-env --json`.
#[derive(Debug, serde::Deserialize)]
struct PrintDevEnv {
  #[serde(default)]
  variables: HashMap<String, Variable>,
  #[serde(default)]
  bash_functions: HashMap<String, String>,
}

/// A variable in the output of `nix print-dev-env --json`.
#[derive(Debug, serde::Deserialize)]
struct Variable {
  #[serde(rename = "type")]
  ty: String,
  value: serde_json::Value,
}

impl Variable {
  /// Convert the variable to a string value, as bash would expand it.
  fn string_value(&self) -> Option<String> {
    match self.ty.as_str() {
      "var" | "exported" => self.value.as_str().map(str::to_string),
      "array" => Some(
        self
          .value
          .as_array()?
          .iter()
          .filter_map(serde_json::Value::as_str)
          .collect::<Vec<_>>()
          .join(" "),
      ),
      _ => None,
    }
  }
}

/// Capture the dev shell environment of the given flake with `nix print-dev-env`.
///
/// The command inherits the environment of the server, so that the user's nix
/// configuration applies.
fn capture_dev_env(
  guard: &BuildGuard,
  nix: &str,
  flake: &str,
  options: &RunOptions,
) -> Result<DevShellEnv, NixError> {
  let output = guard.run(
    nix,
    &print_dev_env_args(flake, options.show_trace),
    options.cwd.as_deref(),
  )?;

  if !output.status.success() {
    return Err(NixError::DevelopEnv {
      stderr: guard.stderr(&output.stderr),
    });
  }

  parse_dev_env(&output.stdout)
}

/// Arguments for `nix print-dev-env`, given a flake reference.
fn print_dev_env_args(flake: &str, show_trace: bool) -> Vec<String> {
  let mut args = vec![
    "print-dev-env".to_string(),
    flake.to_string(),
    "--json".to_string(),
  ];
  if show_trace {
    args.push("--show-trace".to_string());
  }
  args
}

fn parse_dev_env(stdout: &[u8]) -> Result<DevShellEnv, NixError> {
  let env: PrintDevEnv =
    serde_json::from_slice(stdout).map_err(|_| NixError::DevelopEnvParse)?;

  let mut vars = Vec::new();
  for (name, variable) in env.variables {
    if IGNORED_DEV_ENV.contains(&name.as_str()) {
      continue;
    }
    let Some(value) = variable.string_value() else {
      continue;
    };
    vars.push((name, value));
  }

  Ok(DevShellEnv {
    vars,
    bash_functions: env.bash_functions.into_iter().collect(),
  })
}

/// Build the command that runs in the dev shell.
///
/// When the shell defines functions or a shell hook, the command runs through a
/// bash wrapper that defines the functions, runs the `shellHook` and then
/// `exec`s the command. The command itself is never interpreted by the shell.
fn dev_command(
  bash: &str,
  command: &str,
  args: &[String],
  env: &DevShellEnv,
) -> (String, Vec<String>) {
  let has_hook = env.vars.iter().any(|(name, _)| name == "shellHook");
  if env.bash_functions.is_empty() && !has_hook {
    return (command.to_string(), args.to_vec());
  }

  let mut script = String::new();
  for (name, body) in &env.bash_functions {
    script.push_str(&format!("{name} ()\n{{\n{body}\n}}\n"));
  }
  script.push_str("eval \"${shellHook:-}\"\n");
  script.push_str("exec \"$@\"\n");

  let mut argv = vec![
    "-c".to_string(),
    script,
    bash.to_string(),
    command.to_string(),
  ];
  argv.extend(args.iter().cloned());

  (bash.to_string(), argv)
}

/// Prepare a command in the dev shell of the given flake, without running it.
/// The caller starts, watches and stops it.
///
/// The dev shell environment is captured with `nix print-dev-env` before this
/// returns, so it blocks, possibly for minutes. `nix` inherits the environment
/// of the caller, so that the user's nix configuration applies. The command
/// gets the dev shell environment, optionally wrapped in the configured
/// bubblewrap sandbox. The `shellHook` (and any shell functions) run when the
/// command is started, inside the sandbox, and write to the same streams.
///
/// The command is like the one of [`sandbox_command`](crate::sandbox_command):
/// the same goes for the sandbox, the standard streams and putting another
/// program in front. The sandbox of the command must not reach the nix daemon,
/// or the guard is undone.
///
/// # Errors
///
/// A `command` that starts with a dash or that
/// [`RunOptions::allowed_commands`] does not allow is refused, and so is a
/// `flake` that starts with a dash. A dev shell that fails to build is an
/// error too.
///
/// ```no_run
/// use mcp_nix::{BuildGuard, RunOptions, develop_command};
///
/// let guard = BuildGuard::pre_build_hook("/path/to/mcp-nix-hook");
/// let options = RunOptions::default();
/// let mut command = develop_command(&guard, ".", "cargo", &options)?;
///
/// let mut child = command.spawn()?;
/// child.wait()?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn develop_command(
  guard: &BuildGuard,
  flake: &str,
  command: &str,
  options: &RunOptions,
) -> Result<Command, NixError> {
  check_command(command, &options.allowed_commands)
    .map_err(NixError::refused)?;

  let flake = reference(flake)?;
  let nix =
    resolve_on_path("nix").map_err(|source| NixError::Spawn { source })?;
  let bash =
    resolve_on_path("bash").map_err(|source| NixError::Spawn { source })?;

  let dev_env = capture_dev_env(guard, &nix, flake, options)?;

  let mut vars = dev_env.vars;
  vars.push(("SHELL".to_string(), bash.clone()));
  let env = DevShellEnv {
    vars,
    bash_functions: dev_env.bash_functions,
  };

  let (effective_command, effective_args) =
    dev_command(&bash, command, &options.args, &env);

  prepare_command(&effective_command, &effective_args, options, &env.vars)
    .map_err(NixError::DevelopSandbox)
}

/// Enter the dev shell of the given flake and run a command in it, returning
/// the command's standard output. See [`develop_command`].
pub fn develop(
  guard: &BuildGuard,
  flake: &str,
  command: &str,
  options: &RunOptions,
) -> Result<String, NixError> {
  let process = develop_command(guard, flake, command, options)?;
  run_command(process, options, command).map_err(|error| match error {
    SandboxError::Failed { stderr, .. } => NixError::CommandFailed {
      program: command.to_string(),
      stderr,
    },
    other => NixError::DevelopSandbox(other),
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_command_that_is_an_option_is_refused_before_nix_runs() {
    let options = RunOptions::default();

    for command in ["--share-net", "--bind", "-h"] {
      let result =
        develop(&BuildGuard::unguarded(), ".", command, &options).err();

      assert!(
        matches!(result, Some(NixError::OptionAsCommand { .. })),
        "{command}: {result:?}"
      );
    }
  }

  #[test]
  fn print_dev_env_args_pass_no_flags_by_default() {
    assert_eq!(
      print_dev_env_args("path:./.", false),
      vec!["print-dev-env", "path:./.", "--json"]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>()
    );
  }

  #[test]
  fn print_dev_env_args_include_show_trace_when_set() {
    let args = print_dev_env_args("path:./.", true);

    assert_eq!(args.last().map(String::as_str), Some("--show-trace"));
    assert_eq!(
      args[..args.len().saturating_sub(1)],
      vec!["print-dev-env", "path:./.", "--json"]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>()
    );
  }
}
