//! How every `nix` command is run: with the hook and in its sandbox.

use std::process::{Command, Output};

use super::NixError;
use super::hook::PreBuildHook;
use super::sandbox::NixSandbox;
use super::substituters::Substituters;

/// The experimental features of nix that the tools need.
const FEATURES: &str = "nix-command flakes";

const FEATURES_FLAG: &str = "--extra-experimental-features";

/// A flake can set any setting of nix, also the ones the guard relies on, and
/// nix applies them after the command line. So none are accepted. Answers a
/// user saved are not covered by this, see `NixSandbox`.
const FLAKE_CONFIG_FLAGS: [&str; 3] =
  ["--option", "accept-flake-config", "false"];

/// The global flake registry is downloaded from a fixed address, which a
/// sandbox without network cannot reach. Nix loads it for every lookup in the
/// registries, so a blank one is given in the sandbox, and a flake reference
/// has to be found in the registry of the system or the user.
const REGISTRY_FLAGS: [&str; 3] = ["--option", "flake-registry", ""];

/// How the `nix` commands of the server are kept from building what they must
/// not, and from reaching the network: the pre-build hook for the builds, see
/// [`super::hook`], and a sandbox for the `nix` command itself, which does
/// what the hook cannot see, see `NixSandbox`. Every `nix` command of
/// the server is run through `BuildGuard::run`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildGuard {
  pre_build_hook: Option<PreBuildHook>,
  sandbox: Option<NixSandbox>,
  directory: Option<String>,
  substituters: Substituters,
}

impl BuildGuard {
  /// A guard that lets `nix` build anything and run without a sandbox.
  pub fn unguarded() -> Self {
    Self {
      pre_build_hook: None,
      sandbox: None,
      directory: None,
      substituters: Substituters::system(),
    }
  }

  /// A guard that runs the given program, by absolute path, before each
  /// build.
  pub fn pre_build_hook(hook: impl Into<String>) -> Self {
    Self {
      pre_build_hook: Some(PreBuildHook::new(hook)),
      sandbox: None,
      directory: None,
      substituters: Substituters::system(),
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

  /// The same guard, with `nix` downloading from the given binary caches
  /// only. Without it those are the ones of the nix settings.
  ///
  /// ```
  /// use mcp_nix::{BuildGuard, Substituters};
  ///
  /// let guard = BuildGuard::unguarded().substituters(Substituters {
  ///   allow_system: false,
  ///   substituters: Vec::new(),
  ///   trusted_public_keys: Vec::new(),
  /// });
  /// ```
  pub fn substituters(self, substituters: Substituters) -> Self {
    Self {
      substituters,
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
    flags.extend(FLAKE_CONFIG_FLAGS.map(str::to_string));
    if self.sandbox.is_some() {
      flags.extend(REGISTRY_FLAGS.map(str::to_string));
    }
    flags.extend(self.substituters.nix_args(self.sandbox.is_some()));
    if let Some(hook) = &self.pre_build_hook {
      flags.extend(hook.nix_args());
    }
    flags
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn an_unguarded_command_gets_the_features_and_no_flake_settings() {
    assert_eq!(
      BuildGuard::unguarded().flags(),
      [
        "--extra-experimental-features",
        "nix-command flakes",
        "--option",
        "accept-flake-config",
        "false"
      ]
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
        "accept-flake-config",
        "false",
        "--option",
        "pre-build-hook",
        "/bin/hook",
        "--builders",
        ""
      ]
    );
  }

  #[test]
  fn a_sandboxed_command_gets_substitution_and_no_global_flake_registry() {
    let guard =
      BuildGuard::unguarded().sandboxed(vec!["bwrap".to_string()], vec![]);

    assert_eq!(
      guard.flags(),
      [
        "--extra-experimental-features",
        "nix-command flakes",
        "--option",
        "accept-flake-config",
        "false",
        "--option",
        "flake-registry",
        "",
        "--option",
        "substitute",
        "true"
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
}
