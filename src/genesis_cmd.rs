//! Transparent Genesis control bridge. Keep stdin/stdout and argument boundaries
//! intact so JSON-RPC can be used by KAOS agents through the existing Bash tool.
use std::{ffi::OsString, path::PathBuf, process::Command};
pub fn run(args: impl Iterator<Item = OsString>) {
    let binary = std::env::var_os("GENESIS_BINARY")
        .map(PathBuf::from)
        .or_else(|| {
            let root = PathBuf::from(std::env::var_os("HOME")?).join("code/music/genesis");
            [
                "dist/genesis/genesis",
                "target/release/genesis",
                "target/debug/genesis",
            ]
            .into_iter()
            .map(|p| root.join(p))
            .find(|p| p.is_file())
        })
        .unwrap_or_else(|| PathBuf::from("genesis"));
    let mut command = Command::new(&binary);
    command.args(args);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let error = command.exec();
        eprintln!(
            "genesis: {}: {error}. Set GENESIS_BINARY to the Genesis CLI executable.",
            binary.display()
        );
        std::process::exit(2);
    }
    #[cfg(not(unix))]
    match command.status() {
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(e) => {
            eprintln!("genesis: {e}");
            std::process::exit(2);
        }
    }
}
