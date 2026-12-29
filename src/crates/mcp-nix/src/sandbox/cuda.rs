//! Giving the sandbox of the programs the NVIDIA GPUs of the machine.

use std::path::Path;

use super::{DEFAULT_CUDA_SANDBOX_ARGS, NVIDIA_GPU_DEVICE};

/// The bubblewrap arguments that give a sandbox the NVIDIA GPUs of the
/// machine, or `None` when there is no GPU, which is when its driver has not
/// made the [`NVIDIA_GPU_DEVICE`] node. They are [`DEFAULT_CUDA_SANDBOX_ARGS`]
/// and a bind for the node of each GPU, like `/dev/nvidia0`.
pub fn cuda_sandbox_args() -> Option<String> {
  cuda_sandbox_args_at(Path::new(NVIDIA_GPU_DEVICE))
}

/// `args`, the value of the `sandbox` setting, with `cuda_args` after it, which
/// are those of [`cuda_sandbox_args`].
///
/// They go after, because the `--dev /dev` of the defaults would hide the
/// device nodes otherwise. Blank `args` mean no sandbox, so they stay blank.
/// Without `cuda_args`, which is without a GPU, `args` stay as they are.
///
/// ```
/// use mcp_nix::with_cuda_sandbox_args;
///
/// let args = with_cuda_sandbox_args("--dev /dev", Some("--gpu"));
/// assert_eq!(args, "--dev /dev --gpu");
/// assert_eq!(with_cuda_sandbox_args("", Some("--gpu")), "");
/// ```
pub fn with_cuda_sandbox_args(args: &str, cuda_args: Option<&str>) -> String {
  match cuda_args {
    Some(cuda_args) if !args.trim().is_empty() => {
      format!("{args} {cuda_args}")
    }
    _ => args.to_string(),
  }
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

#[cfg(test)]
mod tests {
  use super::*;
  use crate::sandbox::parse_sandbox_args;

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
  fn the_cuda_arguments_go_after_the_sandbox_ones() {
    assert_eq!(with_cuda_sandbox_args("--a", Some("--gpu")), "--a --gpu");
    assert_eq!(with_cuda_sandbox_args("--a", None), "--a");
  }

  #[test]
  fn no_sandbox_stays_no_sandbox_with_a_gpu() {
    assert_eq!(with_cuda_sandbox_args("  ", Some("--gpu")), "  ");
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
}
