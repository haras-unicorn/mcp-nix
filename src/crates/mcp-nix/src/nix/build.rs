//! Building packages with `nix build`.

use super::{BuildGuard, NixError, reference};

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

#[cfg(test)]
mod tests {
  use super::*;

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
}
