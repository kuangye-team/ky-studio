"""Stop only a verified, user-owned local ComfyUI server during a restart."""

import sys
from pathlib import Path

import psutil


def stop_local(root, port):
    main = (root / "main.py").resolve(strict=True)
    owner = psutil.Process().username()
    matches = []
    for process in psutil.process_iter():
        try:
            if process.username() != owner or not Path(sys.executable).samefile(
                process.exe()
            ):
                continue
            args = process.cmdline()[1:]
            while args and args[0] in {"-u", "-s", "-B", "-O", "-I"}:
                args.pop(0)
            if not args or (Path(process.cwd()) / args[0]).resolve() != main:
                continue
            if any(
                conn.status == psutil.CONN_LISTEN
                and conn.laddr.port == port
                and conn.laddr.ip in {"127.0.0.1", "0.0.0.0", "::1", "::"}
                for conn in process.net_connections(kind="tcp")
            ):
                matches.append(process)
        except (psutil.Error, OSError):
            continue
    if len(matches) != 1:
        raise SystemExit(1)
    server = matches[0]
    server.terminate()
    server.wait(timeout=15)


if __name__ == "__main__":
    stop_local(Path(sys.argv[1]), int(sys.argv[2]))
