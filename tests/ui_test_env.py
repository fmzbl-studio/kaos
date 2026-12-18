"""Run tests with disposable Kaos state and no inherited agent/provider context."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile


def isolated_env(root):
    root = Path(root)
    # Cargo/rustup still need their installed toolchain when HOME is isolated.
    env = {key: os.environ[key] for key in ("PATH", "LANG", "LC_ALL", "RUSTUP_TOOLCHAIN", "KAOS_BIN")
           if key in os.environ}
    env.update({
        "CARGO_HOME": os.environ.get("CARGO_HOME", str(Path.home() / ".cargo")),
        "RUSTUP_HOME": os.environ.get("RUSTUP_HOME", str(Path.home() / ".rustup")),
        "HOME": str(root),
        "XDG_CONFIG_HOME": str(root / "config"),
        "XDG_DATA_HOME": str(root / "data"),
        "XDG_CACHE_HOME": str(root / "cache"),
        "KAOS_HOME": str(root / ".kaos"),
        "KAOS_SESSION_DIR": str(root / "sessions"),
        "KAOS_PROCESSES_DIR": str(root / "processes"),
        "KAOS_MODEL": "sim",
        "KAOS_CHAOS": "0",
        "KAOS_AUTO": "0",
        "KAOS_COLLECTION_FETCH": "0",
        "KAOS_THINK": "off",
        "TERM": "xterm-256color",
        "RUST_BACKTRACE": "1",
    })
    return env


if __name__ == "__main__":
    if len(sys.argv) < 2:
        raise SystemExit("usage: python3 tests/ui_test_env.py COMMAND [ARGS...]")
    with tempfile.TemporaryDirectory(prefix="kaos-ui-tests-") as root:
        raise SystemExit(subprocess.call(sys.argv[1:], env=isolated_env(root)))
