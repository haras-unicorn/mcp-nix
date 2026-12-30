//! Which binary caches `nix` may download from.

/// The binary caches the `nix` commands may download from, and the keys a
/// download may be signed with: the ones of the nix settings of the system,
/// your own, both or none.
///
/// Without a cache there is nothing to download, so everything that is not in
/// the store has to be built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Substituters {
  /// Use the caches and keys of the nix settings, and add your own to them.
  /// Without it only your own are used.
  pub allow_system: bool,
  /// Your own caches, for example `https://cache.nixos.org`.
  pub substituters: Vec<String>,
  /// Your own public keys, like the `trusted-public-keys` setting of nix.
  pub trusted_public_keys: Vec<String>,
}

impl Substituters {
  /// What nix is set up with, and nothing else.
  ///
  /// ```
  /// let substituters = mcp_nix::Substituters::system();
  ///
  /// assert!(substituters.allow_system);
  /// assert!(substituters.substituters.is_empty());
  /// ```
  pub fn system() -> Self {
    Self {
      allow_system: true,
      substituters: Vec::new(),
      trusted_public_keys: Vec::new(),
    }
  }

  /// The arguments that make `nix` use these caches and keys.
  ///
  /// Nix turns substitution off when it has no network, which it never has in
  /// its sandbox, and passes that on to the daemon. The daemon is the one that
  /// downloads, so in the sandbox substitution is turned back on. This also
  /// overrides a user who turned it off, because a `nix` without network
  /// cannot tell the two apart.
  pub(crate) fn nix_args(&self, sandboxed: bool) -> Vec<String> {
    let substituters = words(&self.substituters);
    let keys = words(&self.trusted_public_keys);
    let mut args = Vec::new();

    if !self.allow_system && substituters.is_empty() {
      args.extend(option("substitute", "false"));
    } else if sandboxed {
      args.extend(option("substitute", "true"));
    }

    if !self.allow_system {
      args.extend(option("substituters", &substituters));
      args.extend(option("trusted-public-keys", &keys));
      return args;
    }
    if !substituters.is_empty() {
      args.extend(option("extra-substituters", &substituters));
    }
    if !keys.is_empty() {
      args.extend(option("extra-trusted-public-keys", &keys));
    }
    args
  }
}

fn option(name: &str, value: &str) -> [String; 3] {
  ["--option", name, value].map(str::to_string)
}

/// The entries as nix writes a list. Blank ones are left out, because an empty
/// variable of the environment is a list of one empty entry.
fn words(entries: &[String]) -> String {
  entries
    .iter()
    .map(|entry| entry.trim())
    .filter(|entry| !entry.is_empty())
    .collect::<Vec<_>>()
    .join(" ")
}

#[cfg(test)]
mod tests {
  use super::*;

  fn own(allow_system: bool) -> Substituters {
    Substituters {
      allow_system,
      substituters: ["https://a", "https://b"].map(str::to_string).to_vec(),
      trusted_public_keys: vec!["a:key".to_string()],
    }
  }

  #[test]
  fn the_system_ones_are_left_to_nix() {
    assert!(Substituters::system().nix_args(false).is_empty());
    assert_eq!(
      Substituters::system().nix_args(true),
      ["--option", "substitute", "true"]
    );
  }

  #[test]
  fn your_own_are_added_to_the_system_ones() {
    assert_eq!(
      own(true).nix_args(false),
      [
        "--option",
        "extra-substituters",
        "https://a https://b",
        "--option",
        "extra-trusted-public-keys",
        "a:key"
      ]
    );
  }

  #[test]
  fn your_own_replace_the_system_ones_when_those_are_not_allowed() {
    assert_eq!(
      own(false).nix_args(true),
      [
        "--option",
        "substitute",
        "true",
        "--option",
        "substituters",
        "https://a https://b",
        "--option",
        "trusted-public-keys",
        "a:key"
      ]
    );
  }

  #[test]
  fn nothing_is_downloaded_without_any_cache() {
    for substituters in [Vec::new(), vec![" ".to_string()]] {
      let none = Substituters {
        allow_system: false,
        substituters,
        trusted_public_keys: Vec::new(),
      };

      assert_eq!(
        none.nix_args(true),
        [
          "--option",
          "substitute",
          "false",
          "--option",
          "substituters",
          "",
          "--option",
          "trusted-public-keys",
          ""
        ]
      );
    }
  }
}
