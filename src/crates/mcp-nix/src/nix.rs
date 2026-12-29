//! Wrappers around `nix` commands.

use std::collections::HashMap;
use std::process::{Command, Output};

use crate::command::{
  RunOptions, check_command, check_program, prepare_command, program_command,
  run_command,
};
use crate::hook::PreBuildHook;
use crate::sandbox;
use crate::sandbox::{NixSandbox, SandboxError};

/// The experimental features of nix that the tools need.
const FEATURES: &str = "nix-command flakes";

const FEATURES_FLAG: &str = "--extra-experimental-features";

/// The global flake registry is downloaded from a fixed address, which a
/// sandbox without network cannot reach. Nix loads it for every lookup in the
/// registries, so a blank one is given in the sandbox, and a flake reference
/// has to be found in the registry of the system or the user.
const REGISTRY_FLAGS: [&str; 3] = ["--option", "flake-registry", ""];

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
  /// The refusal of [`check_command`] or [`check_program`] as an error of the
  /// tools.
  fn refused(error: SandboxError) -> Self {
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

/// How the `nix` commands of the server are kept from building what they must
/// not, and from reaching the network: the pre-build hook for the builds, see
/// [`crate::hook`], and a sandbox for the `nix` command itself, which does
/// what the hook cannot see, see [`crate::sandbox`]. Every `nix` command of
/// the server is run through [`BuildGuard::run`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildGuard {
  pre_build_hook: Option<PreBuildHook>,
  sandbox: Option<NixSandbox>,
  directory: Option<String>,
}

impl BuildGuard {
  /// A guard that lets `nix` build anything and run without a sandbox.
  pub fn unguarded() -> Self {
    Self {
      pre_build_hook: None,
      sandbox: None,
      directory: None,
    }
  }

  /// A guard that runs the given program, by absolute path, before each
  /// build.
  pub fn pre_build_hook(hook: impl Into<String>) -> Self {
    Self {
      pre_build_hook: Some(PreBuildHook::new(hook)),
      sandbox: None,
      directory: None,
    }
  }

  /// The same guard, with `nix` run in the given directory unless a command
  /// asks for another one. Without it that is the working directory of the
  /// process.
  pub fn in_directory(self, directory: impl Into<String>) -> Self {
    Self {
      directory: Some(directory.into()),
      ..self
    }
  }

  /// The same guard, with `nix` run by the given bubblewrap command and
  /// arguments. The working directory of the command is added to the
  /// arguments, read-only.
  pub fn sandboxed(
    self,
    bwrap_command: Vec<String>,
    args: Vec<String>,
  ) -> Self {
    Self {
      sandbox: Some(NixSandbox::new(bwrap_command, args)),
      ..self
    }
  }

  /// Check that the guard is going to work: that `nix` starts in its
  /// sandbox, and that nix is going to use the hook, which the daemon takes
  /// from a trusted user only.
  ///
  /// The trust is asked the way every command is run, with its features and
  /// in its sandbox, so the answer is the one those commands would get.
  ///
  /// A guard without a hook and a sandbox has nothing to check.
  pub fn verify(&self) -> Result<(), NixError> {
    if let Some(hook) = &self.pre_build_hook {
      hook.verify_program()?;
    }
    self.verify_sandbox()?;
    if let Some(hook) = &self.pre_build_hook {
      let args = ["store", "info", "--json"].map(str::to_string);
      let output = self.run("nix", &args, None)?;
      hook.verify_trusted(&output.stdout)?;
    }
    Ok(())
  }

  /// Run `nix` with the given arguments, guarded, and return its output.
  pub(crate) fn run(
    &self,
    nix: &str,
    args: &[String],
    cwd: Option<&str>,
  ) -> Result<Output, NixError> {
    let cwd = cwd.or(self.directory.as_deref());
    let mut nix_args = args.to_vec();
    nix_args.extend(self.flags());

    let (program, arguments) = match &self.sandbox {
      Some(sandbox) => sandbox
        .wrap(nix, &nix_args, cwd)
        .map_err(NixError::NixSandbox)?,
      None => (nix.to_string(), nix_args),
    };

    let mut command = Command::new(program);
    command.args(arguments);
    if let Some(cwd) = cwd {
      command.current_dir(cwd);
    }
    command
      .output()
      .map_err(|source| NixError::Spawn { source })
  }

  /// The error output of a failed `nix` command, with the reason for a
  /// refusal of the hook added when nix names the hook.
  pub(crate) fn stderr(&self, stderr: &[u8]) -> String {
    match &self.pre_build_hook {
      Some(hook) => hook.explain(stderr),
      None => String::from_utf8_lossy(stderr).into_owned(),
    }
  }

  fn verify_sandbox(&self) -> Result<(), NixError> {
    if self.sandbox.is_none() {
      return Ok(());
    }

    let output = self.run("nix", &["--version".to_string()], None)?;
    if output.status.success() {
      return Ok(());
    }
    Err(NixError::Guard {
      detail: format!(
        "nix does not start in its sandbox, check the nix_bwrap_args setting: {}",
        String::from_utf8_lossy(&output.stderr).trim()
      ),
    })
  }

  /// The features are given here and not read from the settings of the user,
  /// which the sandbox does not show to `nix`.
  fn flags(&self) -> Vec<String> {
    let mut flags = [FEATURES_FLAG, FEATURES].map(str::to_string).to_vec();
    if self.sandbox.is_some() {
      flags.extend(REGISTRY_FLAGS.map(str::to_string));
    }
    if let Some(hook) = &self.pre_build_hook {
      flags.extend(hook.nix_args());
    }
    flags
  }
}

/// Build the given nix package and return its nix store path.
///
/// When `show_trace` is set, `--show-trace` is passed so that nix evaluation
/// errors include the full stack trace.
///
/// Derivations the guard refuses are never built.
pub fn build_package(
  guard: &BuildGuard,
  package: &str,
  show_trace: bool,
) -> Result<String, NixError> {
  let package = reference(package)?;
  let output = guard.run("nix", &build_args(package, show_trace), None)?;

  if !output.status.success() {
    return Err(NixError::BuildFailed {
      stderr: guard.stderr(&output.stderr),
    });
  }

  output
    .stdout
    .split(|byte| *byte == b'\n')
    .map(|line| String::from_utf8_lossy(line).trim().to_string())
    .find(|line| !line.is_empty())
    .ok_or(NixError::EmptyOutput)
}

/// The package or flake reference, when `nix` takes it for one.
///
/// Every reference is one argument of a `nix` command, and nix takes an
/// argument that starts with a dash for an option, like `--no-sandbox` or
/// `--accept-flake-config`, and then falls back to the flake in the working
/// directory. A caller could use that to turn off the sandbox of builds or to
/// let the flake it wrote set the settings of nix.
pub(crate) fn reference(value: &str) -> Result<&str, NixError> {
  if value.starts_with('-') {
    return Err(NixError::OptionAsReference {
      reference: value.to_string(),
    });
  }
  Ok(value)
}

/// Arguments for `nix build`, given a package reference.
fn build_args(package: &str, show_trace: bool) -> Vec<String> {
  let mut args = vec![
    "build".to_string(),
    "--no-link".to_string(),
    "--print-out-paths".to_string(),
    package.to_string(),
  ];
  if show_trace {
    args.push("--show-trace".to_string());
  }
  args
}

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
  let nix = sandbox::resolve_on_path("nix")
    .map_err(|source| NixError::Spawn { source })?;
  let bash = sandbox::resolve_on_path("bash")
    .map_err(|source| NixError::Spawn { source })?;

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

/// Options for `nix flake check`.
#[derive(Debug, Default)]
pub struct CheckOptions {
  /// Check the flake's outputs for all systems, not just the current one.
  pub all_systems: bool,
  /// Only check that the flake evaluates, without building any derivations.
  pub no_build: bool,
  /// Pass `--show-trace` so that nix evaluation errors include the full stack
  /// trace.
  pub show_trace: bool,
}

/// Check the given flake with `nix flake check` and return its standard output.
///
/// Derivations the guard refuses are never built.
pub fn check_flake(
  guard: &BuildGuard,
  flake: &str,
  options: &CheckOptions,
) -> Result<String, NixError> {
  let flake = reference(flake)?;
  let output = guard.run("nix", &check_args(flake, options), None)?;

  if !output.status.success() {
    return Err(NixError::CheckFailed {
      stderr: guard.stderr(&output.stderr),
    });
  }

  Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Arguments for `nix flake check`, given a flake reference and options.
fn check_args(flake: &str, options: &CheckOptions) -> Vec<String> {
  let mut args =
    vec!["flake".to_string(), "check".to_string(), flake.to_string()];
  if options.all_systems {
    args.push("--all-systems".to_string());
  }
  if options.no_build {
    args.push("--no-build".to_string());
  }
  if options.show_trace {
    args.push("--show-trace".to_string());
  }
  args
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::build_log::{LogOptions, fetch_log};

  #[test]
  fn an_unguarded_command_only_gets_the_features() {
    assert_eq!(
      BuildGuard::unguarded().flags(),
      ["--extra-experimental-features", "nix-command flakes"]
    );
  }

  #[test]
  fn a_guarded_command_also_gets_the_hook_and_no_remote_builders() {
    assert_eq!(
      BuildGuard::pre_build_hook("/bin/hook").flags(),
      [
        "--extra-experimental-features",
        "nix-command flakes",
        "--option",
        "pre-build-hook",
        "/bin/hook",
        "--builders",
        ""
      ]
    );
  }

  #[test]
  fn a_sandboxed_command_gets_no_global_flake_registry() {
    let guard =
      BuildGuard::unguarded().sandboxed(vec!["bwrap".to_string()], vec![]);

    assert_eq!(
      guard.flags(),
      [
        "--extra-experimental-features",
        "nix-command flakes",
        "--option",
        "flake-registry",
        ""
      ]
    );
  }

  #[test]
  fn a_guard_runs_nix_in_its_directory() {
    let guard = BuildGuard::unguarded().in_directory("/work");

    assert_eq!(guard.directory.as_deref(), Some("/work"));
    assert_eq!(BuildGuard::unguarded().directory, None);
  }

  #[test]
  fn an_unguarded_command_leaves_errors_alone() {
    assert_eq!(BuildGuard::unguarded().stderr(b"/bin/hook"), "/bin/hook");
  }

  #[test]
  fn a_guarded_command_explains_a_refusal() {
    let guard = BuildGuard::pre_build_hook("/bin/hook");

    let explained = guard.stderr(b"error: program '/bin/hook' failed");

    assert!(explained.len() > "error: program '/bin/hook' failed".len());
  }

  #[test]
  fn an_unguarded_guard_always_verifies() {
    assert!(BuildGuard::unguarded().verify().is_ok());
  }

  #[test]
  fn a_guard_with_a_bad_hook_does_not_verify() {
    let result = BuildGuard::pre_build_hook("relative-hook").verify();

    assert!(matches!(result, Err(NixError::Guard { .. })));
  }

  #[test]
  fn a_reference_that_is_an_option_is_refused_before_nix_runs() {
    let guard = BuildGuard::unguarded();
    let options = RunOptions::default();
    let results = [
      build_package(&guard, "--accept-flake-config", false).err(),
      package_command(&guard, "--no-sandbox", "hello", &options).err(),
      develop_command(&guard, "--impure", "true", &options).err(),
      check_flake(&guard, "-L", &CheckOptions::default()).err(),
      fetch_log(&guard, "--offline", &LogOptions::default()).err(),
    ];

    for result in results {
      assert!(matches!(result, Some(NixError::OptionAsReference { .. })));
    }
  }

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
  fn a_reference_is_anything_but_an_option() {
    for value in ["nixpkgs#hello", "path:./.", ".", "/nix/store/x-y.drv", ""] {
      assert!(reference(value).is_ok(), "{value}");
    }
  }

  #[test]
  fn build_args_pass_no_flags_by_default() {
    assert_eq!(
      build_args("nixpkgs#hello", false),
      vec!["build", "--no-link", "--print-out-paths", "nixpkgs#hello"]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>()
    );
  }

  #[test]
  fn build_args_include_show_trace_when_set() {
    let args = build_args("nixpkgs#hello", true);

    assert_eq!(args.last().map(String::as_str), Some("--show-trace"));
    assert_eq!(
      args[..args.len().saturating_sub(1)],
      vec!["build", "--no-link", "--print-out-paths", "nixpkgs#hello"]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>()
    );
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

  #[test]
  fn check_args_pass_no_flags_by_default() {
    assert_eq!(
      check_args("path:./.", &CheckOptions::default()),
      vec!["flake", "check", "path:./."]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>()
    );
  }

  #[test]
  fn check_args_add_each_flag_independently() {
    let all_systems = CheckOptions {
      all_systems: true,
      ..Default::default()
    };
    assert!(
      check_args("path:./.", &all_systems)
        .contains(&"--all-systems".to_string())
    );

    let no_build = CheckOptions {
      no_build: true,
      ..Default::default()
    };
    assert!(
      check_args("path:./.", &no_build).contains(&"--no-build".to_string())
    );

    let show_trace = CheckOptions {
      show_trace: true,
      ..Default::default()
    };
    assert!(
      check_args("path:./.", &show_trace).contains(&"--show-trace".to_string())
    );
  }

  #[test]
  fn check_args_add_all_flags() {
    let options = CheckOptions {
      all_systems: true,
      no_build: true,
      show_trace: true,
    };
    assert_eq!(
      check_args("path:./.", &options),
      vec![
        "flake",
        "check",
        "path:./.",
        "--all-systems",
        "--no-build",
        "--show-trace"
      ]
      .into_iter()
      .map(String::from)
      .collect::<Vec<_>>()
    );
  }
}
