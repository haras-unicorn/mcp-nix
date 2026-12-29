//! Preparing and running the programs of built nix packages and dev shells.

use std::collections::HashMap;
use std::ffi::OsStr;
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

/// Prepare a command, optionally wrapped in a bubblewrap sandbox, without
/// running it and without Nix. The caller starts, watches and stops it.
///
/// The command gets [`RunOptions::args`]. When sandboxed it runs with a clean
/// environment: only [`BASE_ENV`] plus the variables in [`RunOptions::env`].
/// When [`RunOptions::sandbox`] is `None` it is **not sandboxed**, and it
/// inherits the environment of the caller with [`RunOptions::env`] on top.
/// [`RunOptions::cwd`] is used as given.
///
/// The standard streams are not set, so a spawned child inherits them. A
/// caller that speaks a protocol over them has to set them.
///
/// To put another program in front, build a new [`Command`] from
/// [`Command::get_program`] and [`Command::get_args`], and carry over
/// [`Command::get_current_dir`] and [`Command::get_envs`].
///
/// # Errors
///
/// A command that starts with a dash, or that
/// [`RunOptions::allowed_commands`] does not allow, is refused. It is also an
/// error when bubblewrap is needed and not found.
///
/// ```no_run
/// use std::process::Stdio;
///
/// use mcp_nix::{
///   DEFAULT_SANDBOX_ARGS, RunOptions, parse_sandbox_args, sandbox_command,
/// };
///
/// let options = RunOptions {
///   sandbox: parse_sandbox_args(DEFAULT_SANDBOX_ARGS),
///   ..RunOptions::default()
/// };
/// let mut command = sandbox_command("/usr/bin/yes", &options)?;
///
/// let mut child = command.stdout(Stdio::null()).spawn()?;
/// child.kill()?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn sandbox_command(
  command: &str,
  options: &RunOptions,
) -> Result<Command, SandboxError> {
  check_command(command, &options.allowed_commands)?;
  prepare_command(command, &options.args, options, &[])
}

/// Run a program from a built nix package, optionally wrapped in a bubblewrap
/// sandbox, and return its standard output.
///
/// The program runs with a clean environment when sandboxed: only [`BASE_ENV`]
/// plus the variables in [`RunOptions::env`]. When unsandboxed it inherits the
/// environment of the server, with the variables in [`RunOptions::env`] applied
/// on top.
///
/// A program that is not a plain file name, or that
/// [`RunOptions::allowed_commands`] does not allow, is refused.
pub fn run_program(
  store_path: &str,
  program: &str,
  options: &RunOptions,
) -> Result<String, SandboxError> {
  let process = program_command(store_path, program, options)?;
  run_command(process, options, program)
}

/// The command that runs a program of the package at `store_path`, after the
/// checks of [`check_program`].
pub(crate) fn program_command(
  store_path: &str,
  program: &str,
  options: &RunOptions,
) -> Result<Command, SandboxError> {
  check_program(program, &options.allowed_commands)?;
  sandbox_command(&format!("{store_path}/bin/{program}"), options)
}

/// The command that runs `command` with `args`, wrapped in the configured
/// sandbox. When unsandboxed, `extra_env` and [`RunOptions::env`] are set on
/// top of the inherited environment.
///
/// It checks nothing, so what comes from a caller of the library has to go
/// through [`check_command`] first.
pub(crate) fn prepare_command(
  command: &str,
  args: &[String],
  options: &RunOptions,
  extra_env: &[(String, String)],
) -> Result<Command, SandboxError> {
  let argv = sandboxed_argv(command, args, options, extra_env)?;
  let Some((executable, arguments)) = argv.split_first() else {
    return Err(SandboxError::EmptyCommand);
  };

  let mut process = Command::new(executable);
  process.args(arguments);
  if let Some(cwd) = &options.cwd {
    process.current_dir(cwd);
  }
  if options.sandbox.is_none() {
    process.envs(merged_env(extra_env, options, false));
  }
  Ok(process)
}

/// Run a prepared command to its end and return its standard output. `program`
/// is what errors call it.
pub(crate) fn run_command(
  mut process: Command,
  options: &RunOptions,
  program: &str,
) -> Result<String, SandboxError> {
  let output = process.output().map_err(|source| {
    if options.sandbox.is_some() {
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
fn sandboxed_argv(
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

/// Refuse a command that the allow list does not have, or that the sandbox
/// would not take for a command.
///
/// The sandbox is `bwrap <options> <command> <args>`, and bubblewrap takes an
/// argument that starts with a dash for an option, like `--share-net` or
/// `--bind`, where the command is. A caller could use that to give the command
/// the network back or the socket of the nix daemon.
pub(crate) fn check_command(
  command: &str,
  allowed: &[String],
) -> Result<(), SandboxError> {
  if !command_allowed(command, allowed) {
    return Err(SandboxError::CommandNotAllowed {
      command: command.to_string(),
    });
  }
  if command.starts_with('-') {
    return Err(SandboxError::OptionAsCommand {
      command: command.to_string(),
    });
  }
  Ok(())
}

/// Refuse a program of a package that is not a plain file name, or that the
/// allow list does not have.
///
/// The program is put after the `bin` directory of the package, so a path like
/// `../../x` would run something from outside of the package.
pub(crate) fn check_program(
  program: &str,
  allowed: &[String],
) -> Result<(), SandboxError> {
  if Path::new(program).file_name() != Some(OsStr::new(program)) {
    return Err(SandboxError::NotAProgramName {
      program: program.to_string(),
    });
  }
  if !command_allowed(program, allowed) {
    return Err(SandboxError::CommandNotAllowed {
      command: program.to_string(),
    });
  }
  Ok(())
}

/// Whether the given command is allowed by the allow list of the `commands`
/// setting.
///
/// An empty allow list allows any command. Otherwise the executable file name
/// of `command` must match one of the entries.
fn command_allowed(command: &str, allowed: &[String]) -> bool {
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
fn merged_env(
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
  fn sandbox_command_prepares_without_running() {
    let options = RunOptions {
      args: vec!["--flag".to_string()],
      env: HashMap::from([("KEY".to_string(), "value".to_string())]),
      cwd: Some("/work".to_string()),
      ..RunOptions::default()
    };

    let command = sandbox_command("no-such-program", &options).unwrap();

    assert_eq!(command.get_program(), "no-such-program");
    assert_eq!(command.get_args().collect::<Vec<_>>(), ["--flag"]);
    assert_eq!(command.get_current_dir(), Some(Path::new("/work")));
    assert_eq!(
      command.get_envs().collect::<Vec<_>>(),
      [("KEY".as_ref(), Some("value".as_ref()))]
    );
  }

  #[test]
  fn sandbox_command_wraps_the_command_in_the_sandbox() {
    let options = RunOptions {
      env: HashMap::from([("KEY".to_string(), "value".to_string())]),
      sandbox: parse_sandbox_args("--unshare-all"),
      bwrap: parse_bwrap_command("env bwrap"),
      ..RunOptions::default()
    };

    let command = sandbox_command("true", &options).unwrap();

    let program = command.get_program().to_string_lossy().into_owned();
    assert!(program.ends_with("/env"), "unexpected program: {program}");
    let args = command.get_args().collect::<Vec<_>>();
    assert_eq!(args[..3], ["bwrap", "--clearenv", "--unshare-all"]);
    assert_eq!(args.last(), Some(&"true".as_ref()));
    // The environment goes in as `--setenv`, not to bubblewrap itself.
    assert_eq!(command.get_envs().count(), 0);
  }

  #[test]
  fn sandbox_command_refuses_a_command_that_is_an_option() {
    for command in ["--share-net", "--bind", "-h"] {
      let result = sandbox_command(command, &RunOptions::default());

      assert!(
        matches!(result, Err(SandboxError::OptionAsCommand { .. })),
        "{command}: {result:?}"
      );
    }
  }

  #[test]
  fn a_command_is_anything_but_an_option() {
    for command in ["cargo", "/nix/store/x/bin/y", "./make", ""] {
      assert!(check_command(command, &[]).is_ok(), "{command}");
    }
  }

  #[test]
  fn a_command_that_is_not_allowed_is_neither_prepared_nor_run() {
    let options = RunOptions {
      allowed_commands: vec!["cargo".to_string()],
      ..RunOptions::default()
    };
    let results = [
      sandbox_command("make", &options).err(),
      run_program("/nix/store/x", "make", &options).err(),
    ];

    for result in results {
      assert!(matches!(
        result,
        Some(SandboxError::CommandNotAllowed { .. })
      ));
    }
  }

  #[test]
  fn a_program_is_a_plain_file_name() {
    for program in ["hello", "g++", ".hidden", "-h"] {
      assert!(check_program(program, &[]).is_ok(), "{program}");
    }
  }

  #[test]
  fn a_program_that_is_a_path_is_not_run() {
    for program in [
      "",
      ".",
      "..",
      "a/b",
      "./hello",
      "hello/",
      "/bin/sh",
      "../../../../bin/sh",
    ] {
      let result = run_program("/nix/store/x", program, &RunOptions::default());

      assert!(
        matches!(result, Err(SandboxError::NotAProgramName { .. })),
        "{program}: {result:?}"
      );
    }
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
