//! mcp-nix - MCP server that provides nix tooling.

mod nix;
mod sandbox;
mod server;

pub use nix::{
  BuildGuard, CheckOptions, LogOptions, NixError, Substituters, build_package,
  check_flake, develop, develop_command, fetch_log, hook, package_command,
  run_package,
};
pub use sandbox::{
  BindRoot, DEFAULT_BWRAP_COMMAND, DEFAULT_CUDA_SANDBOX_ARGS,
  DEFAULT_NIX_SANDBOX_ARGS, DEFAULT_SANDBOX_ARGS, NVIDIA_GPU_DEVICE,
  RunOptions, SandboxError, bind_root_args, confine_working_directory,
  cuda_sandbox_args, parse_bwrap_command, parse_sandbox_args, run_program,
  sandbox_command, with_cuda_sandbox_args,
};
pub use server::{
  BuildParams, CheckParams, DevelopParams, LogParams, NixServer, RunParams,
  ServerSettings,
};

/// What most users of the library need.
pub mod prelude {
  pub use crate::{
    BuildGuard, CheckOptions, LogOptions, NixError, NixServer, RunOptions,
    SandboxError, ServerSettings, Substituters,
  };
}
