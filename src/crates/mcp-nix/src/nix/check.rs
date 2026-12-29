//! Checking flakes with `nix flake check`.

use super::{BuildGuard, NixError, reference};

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
