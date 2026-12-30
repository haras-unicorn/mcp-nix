//! Wrappers around `nix` commands, and what keeps them from doing what they
//! must not.

mod build;
mod check;
mod develop;
mod error;
mod guard;
pub mod hook;
mod log;
mod package;
mod sandbox;
mod substituters;

pub use build::build_package;
pub use check::{CheckOptions, check_flake};
pub use develop::{develop, develop_command};
pub use error::NixError;
pub use guard::BuildGuard;
pub use log::{LogOptions, fetch_log};
pub use package::{package_command, run_package};
pub use substituters::Substituters;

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

#[cfg(test)]
mod tests {
  use super::*;
  use crate::sandbox::RunOptions;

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
  fn a_reference_is_anything_but_an_option() {
    for value in ["nixpkgs#hello", "path:./.", ".", "/nix/store/x-y.drv", ""] {
      assert!(reference(value).is_ok(), "{value}");
    }
  }
}
