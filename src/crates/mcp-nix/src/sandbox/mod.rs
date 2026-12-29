//! Everything bubblewrap: the arguments of the sandboxes, and running
//! programs in them. None of it needs Nix.

use std::path::Path;

use rmcp::schemars;

mod command;
mod defaults;

pub use command::{RunOptions, run_program, sandbox_command};
pub(crate) use command::{
  check_command, check_program, prepare_command, program_command, run_command,
};
pub use defaults::{
  DEFAULT_BWRAP_COMMAND, DEFAULT_CUDA_SANDBOX_ARGS, DEFAULT_NIX_SANDBOX_ARGS,
  DEFAULT_SANDBOX_ARGS, NVIDIA_GPU_DEVICE,
};

/// Errors produced while running a program from a built nix package or a dev
/// shell command.
#[derive(Debug, thiserror::Error)]
pub enum SandboxError {
  /// Failed to spawn the sandboxed program.
  #[error("failed to run {program}: {source}")]
  Spawn {
    /// The program being run.
    program: String,
    /// The underlying I/O error.
    #[source]
    source: std::io::Error,
  },
  /// Failed to spawn bubblewrap.
  #[error(
    "failed to spawn the sandbox: {source} (is bubblewrap installed and the sandbox setting valid?)"
  )]
  SandboxSpawn {
    /// The underlying I/O error.
    #[source]
    source: std::io::Error,
  },
  /// The command is not in the allow list of the `commands` setting.
  #[error("command {command} is not in the allowed commands")]
  CommandNotAllowed {
    /// The command as it was given.
    command: String,
  },
  /// The command starts with a dash, so bubblewrap would take it for an
  /// option, which could undo the sandbox.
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
  /// There was no command to run.
  #[error("there is no command to run")]
  EmptyCommand,
  /// The working directory is not a directory inside the allowed root.
  #[error("the working directory {cwd} is not a directory inside {root}")]
  WorkingDirectory {
    /// The working directory as it was given.
    cwd: String,
    /// The directory it has to be in.
    root: String,
  },
  /// The program exited with a non-zero status.
  #[error("{program} failed:\n{stderr}")]
  Failed {
    /// The program being run.
    program: String,
    /// The standard error output of the program.
    stderr: String,
  },
}

/// Parse the `sandbox` setting.
///
/// - a blank value disables the sandbox;
/// - any other value is split on whitespace and used as the bubblewrap
///   arguments. The setting defaults to [`DEFAULT_SANDBOX_ARGS`], and a value
///   replaces that default entirely.
pub fn parse_sandbox_args(value: &str) -> Option<Vec<String>> {
  match value.trim() {
    "" => None,
    value => Some(split_args(value)),
  }
}

/// Parse the `bwrap_command` setting: the command that runs bubblewrap, split
/// on whitespace, for example `nsenter --target 1 --mount bwrap`. The setting
/// defaults to [`DEFAULT_BWRAP_COMMAND`]. Only its first word is looked up on
/// the `PATH`.
pub fn parse_bwrap_command(value: &str) -> Vec<String> {
  split_args(value)
}

/// The bubblewrap arguments that give a sandbox the NVIDIA GPUs of the
/// machine, or `None` when there is no GPU, which is when its driver has not
/// made the [`NVIDIA_GPU_DEVICE`] node. They are [`DEFAULT_CUDA_SANDBOX_ARGS`]
/// and a bind for the node of each GPU, like `/dev/nvidia0`.
pub fn cuda_sandbox_args() -> Option<String> {
  cuda_sandbox_args_at(Path::new(NVIDIA_GPU_DEVICE))
}

/// How the root directory of the tools is bound into the sandbox of the
/// programs `nix_run` and `nix_develop` run. It is the `bind_root` setting,
/// as `read-only` or `read-write`.
#[derive(
  Debug,
  Clone,
  Copy,
  PartialEq,
  Eq,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum BindRoot {
  /// Programs can read the root.
  ReadOnly,
  /// Programs can read and change the root.
  ReadWrite,
}

/// The bubblewrap arguments that bind the root at its own path. They go after
/// the other sandbox arguments, so that the root shows through a `--tmpfs` of
/// its parent.
pub fn bind_root_args(root: &Path, mode: BindRoot) -> Vec<String> {
  let flag = match mode {
    BindRoot::ReadOnly => "--ro-bind",
    BindRoot::ReadWrite => "--bind",
  };
  let root = root.to_string_lossy();

  [flag, root.as_ref(), root.as_ref()]
    .map(str::to_string)
    .to_vec()
}

/// [`cuda_sandbox_args`] for the machine whose control node is `control`, with
/// the nodes of the GPUs next to it.
fn cuda_sandbox_args_at(control: &Path) -> Option<String> {
  if !control.exists() {
    return None;
  }

  let binds = control
    .parent()
    .map(gpu_nodes)
    .unwrap_or_default()
    .into_iter()
    .map(|node| format!("--dev-bind-try {node} {node}"));

  Some(
    std::iter::once(DEFAULT_CUDA_SANDBOX_ARGS.to_string())
      .chain(binds)
      .collect::<Vec<String>>()
      .join(" "),
  )
}

/// The paths of the nodes of the GPUs in a directory of devices: `nvidia`
/// followed by a number, in order of name.
fn gpu_nodes(directory: &Path) -> Vec<String> {
  let Ok(entries) = std::fs::read_dir(directory) else {
    return Vec::new();
  };

  let mut nodes = entries
    .filter_map(Result::ok)
    .filter(|entry| {
      entry
        .file_name()
        .to_str()
        .and_then(|name| name.strip_prefix("nvidia"))
        .is_some_and(|rest| {
          !rest.is_empty() && rest.chars().all(|digit| digit.is_ascii_digit())
        })
    })
    .map(|entry| entry.path().to_string_lossy().into_owned())
    .collect::<Vec<String>>();
  nodes.sort();
  nodes
}

pub(crate) fn split_args(value: &str) -> Vec<String> {
  value
    .split_whitespace()
    .map(str::to_string)
    .collect::<Vec<String>>()
}

/// The working directory of a command as a canonical path, or an error when it
/// is not a directory inside `root`.
///
/// A relative `cwd` is taken from `root`. Links are followed before the check,
/// so neither `..` nor a link can lead out of `root`, and the canonical path
/// is the one to use from then on. The sandboxes show the working directory
/// to the command, so a caller that could pick any directory could read
/// anything the user can.
///
/// The functions that prepare or run a command use [`RunOptions::cwd`] as
/// given. So pass a working directory from someone you do not trust through
/// this first.
///
/// # Errors
///
/// The working directory, or `root`, does not exist, or the working directory
/// is not a directory inside `root`.
///
/// ```
/// use std::path::Path;
///
/// use mcp_nix::confine_working_directory;
///
/// let root = Path::new(".");
/// assert!(confine_working_directory(".", root).is_ok());
/// assert!(confine_working_directory("..", root).is_err());
/// ```
pub fn confine_working_directory(
  cwd: &str,
  root: &Path,
) -> Result<String, SandboxError> {
  let outside = || SandboxError::WorkingDirectory {
    cwd: cwd.to_string(),
    root: root.display().to_string(),
  };
  let root = root.canonicalize().map_err(|_| outside())?;
  let resolved = root.join(cwd).canonicalize().map_err(|_| outside())?;

  if resolved.is_dir() && resolved.starts_with(&root) {
    Ok(resolved.to_string_lossy().into_owned())
  } else {
    Err(outside())
  }
}

/// Resolve an executable to an absolute path using the current process's
/// `PATH`.
///
/// The program runs with a cleared environment, so executables must be located
/// before their own `PATH` is cleared.
pub fn resolve_on_path(program: &str) -> Result<String, std::io::Error> {
  let path = std::env::var_os("PATH").ok_or_else(|| {
    std::io::Error::new(std::io::ErrorKind::NotFound, "PATH is not set")
  })?;

  for dir in std::env::split_paths(&path) {
    let candidate = dir.join(program);
    if is_executable(&candidate) {
      return Ok(candidate.to_string_lossy().into_owned());
    }
  }

  Err(std::io::Error::new(
    std::io::ErrorKind::NotFound,
    format!("{program} not found on PATH"),
  ))
}

fn is_executable(path: &std::path::Path) -> bool {
  use std::os::unix::fs::PermissionsExt;
  path.metadata().is_ok_and(|metadata| {
    metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
  })
}

/// The command that runs bubblewrap, with its first word resolved to an
/// absolute path. An empty command means [`DEFAULT_BWRAP_COMMAND`].
pub(crate) fn resolve_bwrap_command(
  command: &[String],
) -> Result<Vec<String>, SandboxError> {
  let default = [DEFAULT_BWRAP_COMMAND.to_string()];
  let command = if command.is_empty() {
    default.as_slice()
  } else {
    command
  };
  let Some((executable, arguments)) = command.split_first() else {
    return Err(SandboxError::EmptyCommand);
  };

  let executable = resolve_on_path(executable)
    .map_err(|source| SandboxError::SandboxSpawn { source })?;

  let mut resolved = vec![executable];
  resolved.extend(arguments.iter().cloned());
  Ok(resolved)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn sandbox_args_defaults_restrict_network() {
    let args = parse_sandbox_args(DEFAULT_SANDBOX_ARGS).unwrap_or_default();
    assert!(args.contains(&"--unshare-all".to_string()));
  }

  #[test]
  fn the_default_sandboxes_start_a_new_session() {
    for defaults in [DEFAULT_SANDBOX_ARGS, DEFAULT_NIX_SANDBOX_ARGS] {
      let args = parse_sandbox_args(defaults).unwrap_or_default();

      assert!(args.contains(&"--new-session".to_string()), "{defaults}");
    }
  }

  #[test]
  fn the_cuda_arguments_come_from_a_known_gpu_node_and_bind_it() {
    let args =
      parse_sandbox_args(DEFAULT_CUDA_SANDBOX_ARGS).unwrap_or_default();

    assert!(args.contains(&NVIDIA_GPU_DEVICE.to_string()));
    assert!(args.contains(&"/run/opengl-driver".to_string()));
  }

  #[test]
  fn the_cuda_arguments_only_skip_what_is_missing() {
    let args =
      parse_sandbox_args(DEFAULT_CUDA_SANDBOX_ARGS).unwrap_or_default();

    for flag in args.iter().filter(|arg| arg.starts_with("--")) {
      assert!(flag.ends_with("-try"), "{flag}");
    }
  }

  /// A directory of devices with the given empty files in it, removed on
  /// drop.
  struct Devices {
    directory: std::path::PathBuf,
  }

  impl Devices {
    fn new(name: &str, nodes: &[&str]) -> Self {
      let directory = std::env::temp_dir()
        .join(format!("mcp-nix-devices-{}-{name}", std::process::id()));
      std::fs::create_dir_all(&directory).unwrap();
      for node in nodes {
        std::fs::write(directory.join(node), "").unwrap();
      }
      Self { directory }
    }

    fn control(&self) -> std::path::PathBuf {
      self.directory.join("nvidiactl")
    }
  }

  impl Drop for Devices {
    fn drop(&mut self) {
      let _ = std::fs::remove_dir_all(&self.directory);
    }
  }

  #[test]
  fn there_are_no_cuda_arguments_without_the_control_node() {
    let devices = Devices::new("none", &["nvidia0"]);

    assert_eq!(cuda_sandbox_args_at(&devices.control()), None);
  }

  #[test]
  fn the_cuda_arguments_bind_the_node_of_every_gpu() {
    let devices = Devices::new(
      "gpus",
      &[
        "nvidiactl",
        "nvidia1",
        "nvidia0",
        "nvidia-uvm",
        "nvidia-foo",
        "null",
      ],
    );
    let directory = devices.directory.display();

    let args = cuda_sandbox_args_at(&devices.control()).unwrap();

    assert_eq!(
      args,
      format!(
        "{DEFAULT_CUDA_SANDBOX_ARGS} \
         --dev-bind-try {directory}/nvidia0 {directory}/nvidia0 \
         --dev-bind-try {directory}/nvidia1 {directory}/nvidia1"
      )
    );
  }

  #[test]
  fn the_cuda_arguments_without_gpu_nodes_are_the_defaults() {
    let devices = Devices::new("one", &["nvidiactl"]);

    let args = cuda_sandbox_args_at(&devices.control()).unwrap();

    assert_eq!(args, DEFAULT_CUDA_SANDBOX_ARGS);
  }

  #[test]
  fn the_root_is_bound_at_its_own_path() {
    let root = Path::new("/work");

    assert_eq!(
      bind_root_args(root, BindRoot::ReadOnly),
      ["--ro-bind", "/work", "/work"]
    );
    assert_eq!(
      bind_root_args(root, BindRoot::ReadWrite),
      ["--bind", "/work", "/work"]
    );
  }

  #[test]
  fn sandbox_args_disabled_when_blank() {
    assert_eq!(parse_sandbox_args("   "), None);
  }

  #[test]
  fn sandbox_args_splits_on_whitespace() {
    assert_eq!(
      parse_sandbox_args("--die-with-parent --ro-bind /nix/store /nix/store"),
      Some(vec![
        "--die-with-parent".to_string(),
        "--ro-bind".to_string(),
        "/nix/store".to_string(),
        "/nix/store".to_string(),
      ])
    );
  }

  #[test]
  fn bwrap_command_is_split_on_whitespace() {
    assert_eq!(
      parse_bwrap_command("nsenter --target 1 bwrap"),
      vec!["nsenter", "--target", "1", "bwrap"]
    );
    assert!(parse_bwrap_command("  ").is_empty());
  }

  #[test]
  fn empty_bwrap_command_means_the_default() {
    // bwrap may not be on PATH in every environment running unit tests.
    let Ok(argv) = resolve_bwrap_command(&[]) else {
      return;
    };

    assert!(argv[0].ends_with("/bwrap"), "unexpected argv: {argv:?}");
  }

  #[test]
  fn unknown_bwrap_command_is_a_sandbox_spawn_error() {
    let result =
      resolve_bwrap_command(&["mcp-nix-no-such-executable".to_string()]);

    assert!(matches!(result, Err(SandboxError::SandboxSpawn { .. })));
  }

  /// A directory with an `inside` directory in it, and a link in it to a
  /// directory next to it, removed on drop.
  struct Tree {
    base: std::path::PathBuf,
  }

  impl Tree {
    fn new(name: &str) -> Self {
      let base = std::env::temp_dir()
        .join(format!("mcp-nix-confine-{}-{name}", std::process::id()));
      std::fs::create_dir_all(base.join("root/inside")).unwrap();
      std::fs::create_dir_all(base.join("outside")).unwrap();
      std::os::unix::fs::symlink(base.join("outside"), base.join("root/link"))
        .unwrap();
      Self { base }
    }

    fn root(&self) -> std::path::PathBuf {
      self.base.join("root")
    }
  }

  impl Drop for Tree {
    fn drop(&mut self) {
      let _ = std::fs::remove_dir_all(&self.base);
    }
  }

  #[test]
  fn a_working_directory_inside_the_root_is_resolved() {
    let tree = Tree::new("inside");
    let inside = tree.root().canonicalize().unwrap().join("inside");
    let expected = inside.to_string_lossy().into_owned();

    for cwd in ["inside", "./inside/..//inside", expected.as_str()] {
      assert_eq!(
        confine_working_directory(cwd, &tree.root()).unwrap(),
        expected,
        "{cwd}"
      );
    }
  }

  #[test]
  fn the_root_is_a_working_directory() {
    let tree = Tree::new("root");
    let expected = tree.root().canonicalize().unwrap();

    assert_eq!(
      confine_working_directory(".", &tree.root()).unwrap(),
      expected.to_string_lossy()
    );
  }

  #[test]
  fn a_working_directory_outside_the_root_is_refused() {
    let tree = Tree::new("outside");
    let outside = tree.base.join("outside").to_string_lossy().into_owned();

    for cwd in ["..", "../outside", "/", "/tmp", outside.as_str()] {
      let result = confine_working_directory(cwd, &tree.root());

      assert!(
        matches!(result, Err(SandboxError::WorkingDirectory { .. })),
        "{cwd}: {result:?}"
      );
    }
  }

  #[test]
  fn a_link_out_of_the_root_is_refused() {
    let tree = Tree::new("link");

    for cwd in ["link", "link/.", "./link/../outside"] {
      let result = confine_working_directory(cwd, &tree.root());

      assert!(
        matches!(result, Err(SandboxError::WorkingDirectory { .. })),
        "{cwd}: {result:?}"
      );
    }
  }

  #[test]
  fn a_missing_working_directory_is_refused() {
    let tree = Tree::new("missing");

    let result = confine_working_directory("nowhere", &tree.root());

    assert!(matches!(result, Err(SandboxError::WorkingDirectory { .. })));
  }
}
