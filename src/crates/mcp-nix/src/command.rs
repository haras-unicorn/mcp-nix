//! Preparing and running the programs of built nix packages and dev shells.

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

use crate::sandbox::{SandboxError, resolve_bwrap_command};
use crate::sandbox_defaults::BASE_ENV;

/// Options for running a program from a built nix package or a dev shell
/// command.
#[derive(Debug, Default)]
pub struct RunOptions {
  /// Arguments passed to the program.
  pub args: Vec<String>,
  /// Additional environment variables set for the program.
  pub env: HashMap<String, String>,
  /// The working directory for the program.
  pub cwd: Option<String>,
  /// Bubblewrap arguments, or `None` to run the program directly.
  pub sandbox: Option<Vec<String>>,
  /// The command that runs bubblewrap, for example `nsenter --target 1 --mount
  /// bwrap` as a list of words. Empty means [`DEFAULT_BWRAP_COMMAND`](crate::DEFAULT_BWRAP_COMMAND).
  pub bwrap: Vec<String>,
  /// The allow list of the `commands` setting: command file names that may be
  /// executed. Empty means any command is allowed.
  pub allowed_commands: Vec<String>,
  /// Pass `--show-trace` to the nix build or `nix print-dev-env` step so that
  /// nix evaluation errors include the full stack trace.
  pub show_trace: bool,
}

/// Run a program from a built nix package, optionally wrapped in a bubblewrap
/// sandbox, and return its standard output.
///
/// The program runs with a clean environment when sandboxed: only [`BASE_ENV`]
/// plus the variables in [`RunOptions::env`]. When unsandboxed it inherits the
/// environment of the server, with the variables in [`RunOptions::env`] applied
/// on top.
pub fn run_program(
  store_path: &str,
  program: &str,
  options: &RunOptions,
) -> Result<String, SandboxError> {
  let bin = format!("{store_path}/bin/{program}");
  run_sandboxed(&bin, &options.args, options)
}

/// Run an arbitrary command, optionally wrapped in a bubblewrap sandbox, and
/// return its standard output.
///
/// When sandboxed the command runs with a clean environment: only [`BASE_ENV`]
/// plus the variables in [`RunOptions::env`]. When unsandboxed it inherits the
/// environment of the server, with the variables in [`RunOptions::env`] applied
/// on top.
pub fn run_sandboxed(
  command: &str,
  args: &[String],
  options: &RunOptions,
) -> Result<String, SandboxError> {
  let argv = sandboxed_argv(command, args, options, &[])?;
  let overlay: Vec<(String, String)> = options
    .env
    .iter()
    .map(|(key, value)| (key.clone(), value.clone()))
    .collect();
  run_command_argv(&argv, options, &overlay, command)
}

/// Build the argument vector for running `command` with `args`, wrapped in the
/// configured sandbox.
///
/// When [`RunOptions::sandbox`] is `Some`, the [`RunOptions::bwrap`] command is
/// resolved to an absolute path and prepended together with `--clearenv`, the
/// sandbox arguments,
/// `--setenv` pairs for [`merged_env`], an optional `--chdir`, the command and
/// its arguments. `--clearenv` comes first because bubblewrap applies
/// environment arguments in order, so a `--setenv` in the sandbox arguments would
/// otherwise be wiped by it. When it is `None`, the command and its arguments
/// are returned directly.
pub fn sandboxed_argv(
  command: &str,
  args: &[String],
  options: &RunOptions,
  extra_env: &[(String, String)],
) -> Result<Vec<String>, SandboxError> {
  match &options.sandbox {
    Some(bwrap_args) => {
      let mut argv = resolve_bwrap_command(&options.bwrap)?;
      argv.push("--clearenv".to_string());
      argv.extend(bwrap_args.iter().cloned());
      for (key, value) in merged_env(extra_env, options, true) {
        argv.push("--setenv".to_string());
        argv.push(key);
        argv.push(value);
      }
      if let Some(cwd) = &options.cwd {
        argv.push("--chdir".to_string());
        argv.push(cwd.clone());
      }
      argv.push(command.to_string());
      argv.extend(args.iter().cloned());
      Ok(argv)
    }
    None => {
      let mut argv = Vec::new();
      argv.push(command.to_string());
      argv.extend(args.iter().cloned());
      Ok(argv)
    }
  }
}

/// Run the given argument vector, optionally wrapped in a bubblewrap sandbox,
/// and return its standard output.
///
/// When sandboxed the environment is controlled by the `--clearenv`/`--setenv`
/// arguments in `argv`. When unsandboxed the command inherits the environment
/// of the server, with `overlay` applied on top.
pub fn run_command_argv(
  argv: &[String],
  options: &RunOptions,
  overlay: &[(String, String)],
  program: &str,
) -> Result<String, SandboxError> {
  let sandboxed = options.sandbox.is_some();

  let Some((executable, arguments)) = argv.split_first() else {
    return Err(SandboxError::EmptyCommand);
  };

  let mut process = Command::new(executable);
  if let Some(cwd) = &options.cwd {
    process.current_dir(cwd);
  }
  if !sandboxed {
    for (key, value) in overlay {
      process.env(key, value);
    }
  }
  process.args(arguments);

  let output = process.output().map_err(|source| {
    if sandboxed {
      SandboxError::SandboxSpawn { source }
    } else {
      SandboxError::Spawn {
        program: program.to_string(),
        source,
      }
    }
  })?;

  if !output.status.success() {
    return Err(SandboxError::Failed {
      program: program.to_string(),
      stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    });
  }

  Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Whether the given command is allowed by the allow list of the `commands`
/// setting.
///
/// An empty allow list allows any command. Otherwise the executable file name
/// of `command` must match one of the entries.
pub fn command_allowed(command: &str, allowed: &[String]) -> bool {
  allowed.is_empty()
    || allowed
      .iter()
      .any(|entry| entry.as_str() == executable_name(command))
}

/// Compute the environment set inside the sandbox for a command.
///
/// - `extra` provides an additional environment, for example a captured dev
///   shell environment; a `PATH` in it is merged with the base `PATH`;
/// - the custom environment in [`RunOptions::env`] always wins.
///
/// When `base` is true the minimal [`BASE_ENV`] is included first. When `base`
/// is false only `extra` and the custom environment are included, used to
/// overlay a dev shell environment on an unsandboxed command that otherwise
/// inherits the environment of the server.
pub fn merged_env(
  extra: &[(String, String)],
  options: &RunOptions,
  base: bool,
) -> Vec<(String, String)> {
  let mut env: Vec<(String, String)> = if base {
    BASE_ENV
      .iter()
      .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
      .collect()
  } else {
    Vec::new()
  };

  for (key, value) in extra {
    if key == "PATH" && base {
      let base_path = env
        .iter()
        .find(|(existing, _)| existing == key)
        .map(|(_, value)| value.clone())
        .unwrap_or_default();
      env.push(("PATH".to_string(), format!("{value}:{base_path}")));
    } else {
      env.push((key.clone(), value.clone()));
    }
  }

  for (key, value) in &options.env {
    env.retain(|(existing, _)| existing != key);
    env.push((key.clone(), value.clone()));
  }

  env
}

/// The executable file name of a command path, for example `cargo` for
/// `/nix/store/.../bin/cargo`.
fn executable_name(command: &str) -> &str {
  Path::new(command)
    .file_name()
    .and_then(|name| name.to_str())
    .unwrap_or(command)
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::sandbox::{parse_bwrap_command, parse_sandbox_args};

  #[test]
  fn clearenv_precedes_user_sandbox_args() {
    let options = RunOptions {
      sandbox: parse_sandbox_args("--setenv FOO bar"),
      ..RunOptions::default()
    };
    // bwrap may not be on PATH in every environment running unit tests.
    let Ok(argv) = sandboxed_argv("true", &[], &options, &[]) else {
      return;
    };
    let position = |flag: &str| argv.iter().position(|arg| arg == flag);
    let clearenv = position("--clearenv").unwrap();
    let user_setenv = position("--setenv").unwrap();
    assert!(clearenv < user_setenv);
    assert_eq!(
      argv.get(user_setenv.saturating_add(1)),
      Some(&"FOO".to_string())
    );
  }

  #[test]
  fn bwrap_command_prefixes_the_sandbox_and_only_resolves_its_first_word() {
    let options = RunOptions {
      sandbox: parse_sandbox_args("--proc /proc"),
      bwrap: parse_bwrap_command("env FOO=bar bwrap"),
      ..RunOptions::default()
    };

    let argv = sandboxed_argv("true", &[], &options, &[]).unwrap();

    assert!(argv[0].ends_with("/env"), "unexpected argv: {argv:?}");
    assert_eq!(argv[1..4], ["FOO=bar", "bwrap", "--clearenv"]);
  }

  #[test]
  fn run_command_argv_rejects_an_empty_command() {
    let result = run_command_argv(&[], &RunOptions::default(), &[], "nothing");

    assert!(matches!(result, Err(SandboxError::EmptyCommand)));
  }

  #[test]
  fn command_allowed_matches_executable_file_name() {
    assert!(command_allowed("hello", &[]));
    assert!(command_allowed("hello", &["hello".to_string()]));
    assert!(command_allowed(
      "/nix/store/abc/bin/cargo",
      &["cargo".to_string()]
    ));
    assert!(!command_allowed("hello", &["hello2".to_string()]));
    assert!(!command_allowed(
      "/nix/store/abc/bin/cargo",
      &["make".to_string()]
    ));
  }
}
