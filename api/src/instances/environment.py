"""Run on the engine host. Read one JSON request from the workspace over stdin."""

import configparser
import gzip
import hashlib
import http.client
import importlib.metadata
import json
import os
import platform
import queue
import re
import shutil
import socket
import stat
import subprocess
import sys
import tarfile
import tempfile
import threading
import time
import urllib.parse
import urllib.request
import zlib
from pathlib import Path


def emit(**fields):
    print("@studio " + json.dumps(fields), flush=True)


def step(name):
    emit(stage=name)
    if sys.stdin.readline().strip() != "continue":
        raise SystemExit(2)


SAMPLE_SIZE = 128 * 1024
PROBE_TIMEOUT = 10
USER_AGENT = "ky-studio"


def activity(kind, source="", downloaded=0, total=0, *, package=""):
    emit(
        activity={
            "kind": kind,
            "source": urllib.parse.urlsplit(source).hostname or "",
            "package": package,
            "downloaded": downloaded,
            "total": total,
        }
    )


def fastest_first(sources, sample=""):
    """Race a bounded binary sample on the installation host, once per source group."""
    if len(sources) < 2:
        return sources
    activity("testing")
    results = queue.Queue()
    deadline = time.monotonic() + PROBE_TIMEOUT

    def probe(source):
        winner = None
        try:
            url = (
                urllib.parse.urljoin(source.rstrip("/") + "/", sample)
                if sample
                else source
            )
            request = urllib.request.Request(
                url,
                headers={
                    "User-Agent": USER_AGENT,
                    "Range": f"bytes=0-{SAMPLE_SIZE - 1}",
                    "Accept-Encoding": "identity",
                },
            )
            with urllib.request.urlopen(request, timeout=PROBE_TIMEOUT) as response:
                data = response.read(SAMPLE_SIZE)
                signature = b"PK\x03\x04" if sample else b"\x1f\x8b"
                # Small extensions such as GGUF can fit entirely within the sample.
                if not data.startswith(signature):
                    return
                if len(data) == SAMPLE_SIZE:
                    winner = source
                elif not sample:
                    decoder = zlib.decompressobj(16 + zlib.MAX_WBITS)
                    decoder.decompress(data, 8 * 1024 * 1024)
                    if decoder.eof:
                        winner = source
        except (OSError, http.client.HTTPException, ValueError, zlib.error):
            pass
        finally:
            results.put(winner)

    # Daemon workers cannot delay the winning download or keep a finished SSH job alive.
    for source in sources:
        threading.Thread(target=probe, args=(source,), daemon=True).start()
    for _ in sources:
        try:
            winner = results.get(timeout=max(0, deadline - time.monotonic()))
        except queue.Empty:
            break
        if winner:
            return [winner, *(s for s in sources if s != winner)]
    return sources


def download_archive(url, archive, limit=None):
    activity("download", url)
    request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    digest = hashlib.sha256()
    with (
        urllib.request.urlopen(request, timeout=60) as response,
        archive.open("wb") as file,
    ):
        total = int(response.headers.get("Content-Length") or 0)
        last = 0
        while chunk := response.read(256 * 1024):
            if limit and file.tell() + len(chunk) > limit:
                raise ValueError("Python archive is too large.")
            if limit:
                digest.update(chunk)
            file.write(chunk)
            if time.monotonic() - last >= 0.3:
                activity("download", url, file.tell(), total)
                last = time.monotonic()
    activity("unpack", url)
    return digest.hexdigest()


def standalone_python(builds):
    system = {"darwin": "macos", "win32": "windows"}.get(sys.platform, sys.platform)
    machine = platform.machine().lower()
    arch = {"amd64": "x86_64", "arm64": "aarch64"}.get(machine, machine)
    build = builds.get(f"{system}-{arch}")
    if not build or (system == "linux" and platform.libc_ver()[0] == "musl"):
        return sys.executable
    folder = Path.home() / ".local/share/ky-studio/python" / build["name"]
    executable = "python.exe" if os.name == "nt" else "bin/python3"
    python = folder / executable
    if python.is_file():
        return python
    folder.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=folder.parent) as temp:
        archive = Path(temp) / "runtime.tar.gz"
        urls = build["urls"]
        for url in fastest_first(urls) if build["automatic"] else urls:
            try:
                digest = download_archive(url, archive, 120_000_000)
            except (OSError, http.client.HTTPException, ValueError) as error:
                print(f"Cannot use {url}: {error}", file=sys.stderr)
                continue
            if digest == build["sha256"]:
                break
        else:
            raise ValueError("Could not download or verify Python. Try another source.")
        with tarfile.open(archive, "r:gz") as package:
            package.extractall(temp, filter="data")
        source = Path(temp) / "python"
        if not (source / executable).is_file():
            raise ValueError("Python could not start on this computer.")
        try:
            source.rename(folder)
        except OSError:
            # Another installation on this host may have published the same build.
            if not python.is_file():
                raise
    return python


def download_project(url, stage, required):
    archive = stage / "source.tar.gz"
    download_archive(url, archive)
    # Release assets and tag archives can have different top-level folder names.
    source = None
    with (
        gzip.open(archive, "rb") as stream,
        tarfile.open(fileobj=stream, mode="r:") as package,
    ):
        for member in package:
            path = Path(member.name)
            # Finder archives may include AppleDouble files next to the project root.
            if (
                path.name.startswith("._")
                or path.name == ".DS_Store"
                or "__MACOSX" in path.parts
            ):
                continue
            if (
                not path.parts
                or path.anchor
                or ".." in path.parts
                or "\\" in member.name
                or not (member.isdir() or member.isfile())
                or (len(path.parts) == 1 and not member.isdir())
            ):
                raise ValueError("Invalid project archive entry.")
            if source is None:
                source = stage / path.parts[0]
            if source.name != path.parts[0]:
                raise ValueError("Unexpected project archive root.")
            package.extract(member, stage, filter="data")
        while stream.read(65536):
            pass
    if source is None or not all((source / name).is_file() for name in required):
        raise ValueError("Incomplete project archive.")
    return source


def install_project(target, archive_urls, required, error_message, prepare=None):
    target.parent.mkdir(parents=True, exist_ok=True)
    for url in fastest_first(archive_urls):
        with tempfile.TemporaryDirectory(prefix=".studio-", dir=target.parent) as stage:
            try:
                source = download_project(url, Path(stage), required)
            except (
                OSError,
                EOFError,
                http.client.HTTPException,
                tarfile.TarError,
                zlib.error,
                ValueError,
            ) as error:
                print(f"Cannot use {url}: {error}", file=sys.stderr)
                continue
            if prepare:
                prepare(source)
            if target.exists():
                target.rmdir()
            source.rename(target)
            return
    raise ValueError(error_message)


def install_program(root, archive_urls):
    if (root / "main.py").is_file():
        return
    if root.exists() and any(root.iterdir()):
        raise ValueError("Choose an empty folder for the new installation.")
    install_project(
        root,
        archive_urls,
        ["main.py", "requirements.txt"],
        "Could not download ComfyUI. Check your connection and try again.",
    )


def package_env(index):
    # uv does not read pip configuration. Keep both tools on the current mirror.
    return {"PIP_INDEX_URL": index, "UV_DEFAULT_INDEX": index, "UV_INDEX_URL": index}


def package_indexes(settings):
    # Manual selections arrive first in the list and skip the speed test.
    indexes = settings["indexes"]
    sample = settings["pip_sample"]
    return fastest_first(indexes, sample) if sample else indexes


# Only use an exact distribution pin from pip's final diagnostic as a download argument.
MISSING_PIN = re.compile(
    r"^ERROR: No matching distribution found for "
    r"([a-zA-Z0-9][a-zA-Z0-9_.-]{0,127})==([0-9][a-zA-Z0-9_.+!-]{0,63})(?= \(from |$)",
    re.MULTILINE,
)
MAX_PIN_DOWNLOADS = 4


def run_pip(python, source, command, *args, cwd=None):
    activity("resolve", source)
    result = subprocess.run(
        [
            python,
            "-m",
            "pip",
            command,
            "--disable-pip-version-check",
            "--no-input",
            "--retries",
            "2",
            "--index-url",
            source,
            *args,
        ],
        cwd=cwd,
        check=False,
        stdin=subprocess.DEVNULL,
        env={**os.environ, **package_env(source)},
        stderr=subprocess.PIPE,
        text=True,
        errors="replace",
    )
    # stdout still streams download progress to the workspace.
    if result.stderr:
        sys.stderr.write(result.stderr)
        if result.returncode and result.stderr.rstrip().endswith(": No module named pip"):
            raise ValueError(
                "This environment cannot install packages. Check the ComfyUI installation folder and environment."
            )
    return result


def install_pip(python, indexes, *packages, cwd=None):
    missing = None
    attempted = set()
    links = []
    with tempfile.TemporaryDirectory() as wheels:
        for source in indexes:
            while True:
                result = run_pip(python, source, "install", *links, *packages, cwd=cwd)
                if result.returncode == 0:
                    # Reuse the working index for the rest of this installation.
                    if source != indexes[0]:
                        indexes.remove(source)
                        indexes.insert(0, source)
                    return
                # Keep CPU and CUDA package sets on a single PyTorch index.
                missing = (
                    MISSING_PIN.search(result.stderr or "")
                    if "-r" in packages
                    else None
                )
                if not missing or len(indexes) == 1:
                    break
                pin = "==".join(missing.groups())
                if pin in attempted or len(attempted) >= MAX_PIN_DOWNLOADS:
                    break
                attempted.add(pin)
                print(
                    f"Checking other package sources for {pin} before retrying installation.",
                    file=sys.stderr,
                )
                # Supplement only the missing wheel. Let pip resolve the original
                # requirements together, reusing the primary mirror's cached files.
                if not any(
                    run_pip(
                        python,
                        other,
                        "download",
                        "--no-deps",
                        "--only-binary=:all:",
                        "--dest",
                        wheels,
                        pin,
                        cwd=cwd,
                    ).returncode
                    == 0
                    for other in indexes
                    if other != source
                ):
                    break
                links = ["--find-links", wheels]
    if missing:
        activity("missing", package=" ".join(missing.groups()))
        raise ValueError(
            "No source could provide the required version. Check the log for details."
        )
    raise ValueError(
        "The package download failed. Check your connection or change the package source."
    )


def source_indexes(config, source, channel=""):
    sources = config["sources"]
    if channel == "cuda":
        channel = "cu" + config["cuda_version"].replace(".", "")
    suffix = f"/{channel}" if channel else ""
    if source in ("", "auto"):
        indexes = [s["url"] + suffix for s in sources]
        return fastest_first(indexes, config["sample"].format(channel=channel))
    ordered = sorted(sources, key=lambda s: s["id"] != source)
    return [s["url"] + suffix for s in ordered]


def reusable_torch(python, supported):
    version = package_version(python, "torch") or ""
    release = re.fullmatch(r"(\d+\.\d+)\.\d+(?:\+[a-zA-Z0-9._-]+)?", version)
    if not release or release[1] not in supported:
        return None
    # ComfyUI can install missing companion packages without replacing PyTorch.
    result = subprocess.run(
        [python, "-I", "-c", "import torch"], check=False, capture_output=True
    )
    return version if result.returncode == 0 else None


def install_torch(python, settings):
    torch = settings["torch"]
    source = settings["torch_source"]
    channel = "cpu"
    if sys.platform != "darwin" and shutil.which("nvidia-smi"):
        result = subprocess.run(
            ["nvidia-smi"], check=False, capture_output=True, text=True, timeout=10
        )
        match = re.search(r"CUDA Version:\s*(\d+)\.(\d+)", result.stdout)
        cuda = torch["cuda_version"]
        if not match or tuple(map(int, match.groups())) < tuple(
            map(int, cuda.split("."))
        ):
            raise ValueError(f"Update the NVIDIA driver to use CUDA {cuda}.")
        channel = "cuda"
    # The CPU index also hosts Apple Silicon wheels.
    indexes = source_indexes(torch, source, channel)
    try:
        install_pip(python, indexes, *torch["packages"])
    except ValueError as error:
        raise ValueError(
            "Could not install PyTorch. Check your connection or change the PyTorch download source."
        ) from error


def configure_manager(path, mode):
    if mode not in ("offline", "public", "private", "personal_cloud"):
        raise ValueError("Choose a valid plugin manager network mode.")
    path.parent.mkdir(parents=True, exist_ok=True)
    text = path.read_bytes().decode("utf-8") if path.exists() else ""
    newline = "\r\n" if "\r\n" in text else "\n"
    field = "network_mode = " + mode
    # Only edit Manager's [default] section, keeping comments and other sections.
    lines = text.splitlines(keepends=True)
    section = None
    found = False
    for i, line in enumerate(lines):
        if line.lstrip().startswith("["):
            if section is not None:
                break
            if line.lstrip().startswith("[default]"):
                section = i
        elif section is not None and re.match(r"(?i)^\s*network_mode\s*[:=]", line):
            lines[i] = field + newline
            found = True
    if section is None:
        lines.extend([newline if text else "", "[default]" + newline, field + newline])
    elif not found:
        lines[section] = lines[section].rstrip("\r\n") + newline + field + newline
    updated = "".join(lines)
    if text != updated:
        with tempfile.TemporaryDirectory(dir=path.parent) as stage:
            temp = Path(stage) / path.name
            temp.write_bytes(updated.encode("utf-8"))
            if path.exists():
                shutil.copymode(path, temp)
            temp.replace(path)


def manager_policy(user_directory):
    config = configparser.ConfigParser(interpolation=None)
    try:
        with (user_directory / "__manager" / "config.ini").open(encoding="utf-8") as file:
            config.read_file(file)
        return {
            "network_mode": config.get("default", "network_mode", fallback="public").lower(),
            "security_level": config.get("default", "security_level", fallback="normal").lower(),
        }
    except (OSError, UnicodeError, configparser.Error):
        return None


def installed_plugins(nodes, plugins):
    registered = {
        p["registry_id"].lower(): p["id"] for p in plugins if p.get("registry_id")
    }
    for parent in (nodes, nodes / ".disabled"):
        if not parent.is_dir():
            continue
        for entry in sorted(parent.iterdir()):
            if entry.name.startswith("."):
                continue
            disabled = parent != nodes or entry.name.endswith(".disabled")
            name = entry.name.removesuffix(".disabled")
            if disabled:
                name = name.split("@", 1)[0]
            if name.endswith(".py") and entry.is_file() and name != "__init__.py":
                name = name[:-3]
            elif not (entry / "__init__.py").is_file():
                continue
            # A Git checkout can have the same folder name as its upstream project.
            project, version = project_metadata(entry)
            key = registered.get(project.lower(), name.lower().replace("_", "-"))
            yield key, name, entry, disabled, version


def project_metadata(folder):
    # Read only static project metadata. Never import a node or run its setup code.
    path = folder / "pyproject.toml"
    limit = 64 * 1024
    try:
        info = path.lstat()
        if not stat.S_ISREG(info.st_mode) or info.st_size > limit:
            return "", None
        import tomllib

        with path.open("rb") as stream:
            data = stream.read(limit + 1)
        if len(data) > limit:
            return "", None
        project = tomllib.loads(data.decode("utf-8")).get("project")
        if isinstance(project, dict):
            name, version = project.get("name"), project.get("version")
            return (
                name.strip() if isinstance(name, str) else "",
                (version.strip() or None) if isinstance(version, str) and len(version) <= 64 else None,
            )
    except (OSError, ImportError, ValueError, RecursionError):
        pass
    return "", None


def package_version(python, package):
    if Path(python) == Path(sys.executable):
        try:
            return importlib.metadata.version(package)
        except importlib.metadata.PackageNotFoundError:
            return None
    # Setup can create a new virtual environment after the host helper has started.
    result = subprocess.run(
        [
            python,
            "-I",
            "-c",
            "import importlib.metadata, sys; print(importlib.metadata.version(sys.argv[1]))",
            package,
        ],
        capture_output=True,
        text=True,
        timeout=15,
        check=False,
    )
    return result.stdout.strip() if result.returncode == 0 else None


def install_package(root, python, indexes, plugin, *, reinstall=False):
    requirements = root / plugin["requirements"]
    if not requirements.is_file() or not requirements.stat().st_size:
        raise ValueError("Update ComfyUI to install its built-in Manager.")
    # A forced reinstall should not replace unrelated dependencies such as PyTorch.
    flags = ["--force-reinstall", "--no-deps"] if reinstall else []
    install_pip(python, indexes, *flags, "-r", requirements)
    if not package_version(python, plugin["package"]):
        raise ValueError(
            "Plugin installation failed. Check the ComfyUI Python environment and network connection."
        )


def backup_plugin(target, backup_dir):
    backup_dir.mkdir(exist_ok=True)
    slot = tempfile.mkdtemp(prefix=target.name + "-", dir=backup_dir)
    return target.rename(Path(slot) / target.name)


def install_studio_dependencies(python, folder, indexes):
    activity("install")
    try:
        subprocess.run(
            [str(Path(python).absolute()), "-I", str((folder / "install.py").absolute())],
            cwd=folder,
            env={
                **os.environ,
                **package_env(indexes[0]),
                "STUDIO_PIP_INDEXES": json.dumps(indexes),
                "PIP_NO_INPUT": "1",
                "GIT_TERMINAL_PROMPT": "0",
            },
            stdin=subprocess.DEVNULL,
            check=True,
            timeout=3600,
        )
    except subprocess.TimeoutExpired as error:
        raise ValueError("The instance action timed out.") from error
    except (OSError, subprocess.CalledProcessError) as error:
        raise ValueError(
            "Studio Manager could not install speech support. Check the connection and available disk space, then try again."
        ) from error


def install_plugin(target, python, settings, plugin, *, previous=None):
    name = plugin["name"]
    indexes = settings["indexes"]
    required = ["__init__.py", *plugin.get("required_files", [])]
    backup = None

    def prepare(folder):
        nonlocal backup
        if (folder / "requirements.txt").is_file():
            install_pip(python, indexes, "-r", "requirements.txt", cwd=folder)
        if plugin["id"] == "comfyui-studio-manager":
            install_studio_dependencies(python, folder, indexes)

        # Only swap the old folder out after download and dependency installation.
        if previous is not None:
            backup = backup_plugin(previous, target.parent.parent / ".studio-plugin-backups")

    if target != previous and os.path.lexists(target):
        raise ValueError(
            "The plugin directory has been occupied, and please check the same file in the instance."
        )
    try:
        install_project(
            target,
            plugin["archive_urls"],
            required,
            f"Could not download {name}. Check the download sources and try again.",
            prepare,
        )
    except Exception:
        if backup and backup.exists() and not os.path.lexists(previous):
            backup.rename(previous)
            backup.parent.rmdir()
        raise


def install_plugins(root, python, settings):
    nodes = root / "custom_nodes"
    existing = {key for key, *_ in installed_plugins(nodes, settings["plugins"])}
    for plugin in settings["plugins"]:
        emit(plugin=plugin["id"])
        if plugin["id"] in existing:
            continue
        if package := plugin.get("package"):
            if not package_version(python, package):
                install_package(root, python, settings["indexes"], plugin)
        else:
            install_plugin(nodes / plugin["name"], python, settings, plugin)


def manage_plugin(request):
    root = Path(request["root"])
    if not root.is_absolute() or not (root / "main.py").is_file():
        raise ValueError(
            "Fill the correct ComfyUI installation directory in the instance settings."
        )
    nodes = root / request["base"] / "custom_nodes"
    if nodes.exists() and not nodes.is_dir():
        raise ValueError(
            "The plugin folder for instance is not available. Check the installation directory."
        )
    settings = request["settings"]
    plugins = {p["id"]: p for p in settings["plugins"]}
    action = request["action"]
    if action in ("inspect", "network"):
        user = request.get("user_directory")
        user_dir = root / user if user else nodes.parent / "user"
        config = user_dir / "__manager" / "config.ini"
        policy = manager_policy(user_dir)
        # Only edit this installation, even when the service reports a custom path.
        editable = (
            config.resolve().is_relative_to(root.resolve())
            and not config.is_symlink()
            and (policy is not None or not config.exists())
        )
        if action == "network":
            if not editable:
                raise ValueError("Cannot safely update the plugin manager settings.")
            configure_manager(config, request["network"])
            return manager_policy(user_dir)

    found = {key: [] for key in plugins}
    other = {}
    versions = {}
    for key, name, entry, inactive, version in installed_plugins(nodes, plugins.values()):
        if action == "inspect":
            plugin_id = key if key in plugins else name.lower()
            if not inactive or plugin_id not in versions:
                versions[plugin_id] = version
        if key in plugins:
            found[key].append((entry, inactive))
        elif name not in other or not inactive:
            other[name] = "disabled" if inactive else "pending"

    def can_replace(entries):
        if len(entries) != 1:
            return False
        entry, _ = entries[0]
        return (
            entry.is_dir() and not entry.is_symlink() and not entry.parent.is_symlink()
        )

    packages = {}
    for key, spec in plugins.items():
        if (package := spec.get("package")) and (
            version := package_version(sys.executable, package)
        ):
            packages[key] = version

    reinstallable = [
        key
        for key, entries in found.items()
        if can_replace(entries) or (not entries and key in packages)
    ]
    if action == "inspect":
        states = {}
        for key, entries in found.items():
            if key in packages:
                states[key] = "pending"
            elif not entries:
                states[key] = "missing"
            elif all(inactive for _, inactive in entries):
                states[key] = "disabled"
            else:
                states[key] = "pending"
        states["installed"] = other
        states["manager"] = policy
        states["can_edit_network"] = editable
        states["packages"] = packages
        states["versions"] = {key: version for key, version in versions.items() if version}
        states["reinstallable"] = reinstallable
        return states

    key = request["plugin"]
    plugin = plugins.get(key)
    if not plugin:
        raise ValueError("Could not find this plugin.")
    entries = found[key]
    target = nodes / plugin["name"]
    if action == "reinstall" and key not in reinstallable:
        raise ValueError(
            "This plugin cannot be reinstalled here. Check the plugin list again."
        )
    if action in ("install", "enable"):
        if key in packages or any(not inactive for _, inactive in entries):
            return "pending"
        if entries:
            if os.path.lexists(target):
                raise ValueError(
                    "The plugin directory has been occupied, and please check the same file in the instance."
                )
            entries[0][0].rename(target)
            return "pending"
        if action == "enable":
            raise ValueError("Please install this plugin first.")
    elif action != "reinstall":
        raise ValueError("Could not find this plugin action.")
    if plugin.get("package"):
        indexes = package_indexes(settings)
        install_package(
            root, sys.executable, indexes, plugin, reinstall=key in packages
        )
        if entries:
            backup_plugin(entries[0][0], nodes.parent / ".studio-plugin-backups")
        return "pending"
    # Publish directly to the active node folder. Keep an active checkout's
    # custom name, but never publish a replacement into a disabled location.
    previous = None
    if action == "reinstall":
        previous, inactive = entries[0]
        if not inactive:
            target = previous
    settings["indexes"] = package_indexes(settings)
    install_plugin(target, sys.executable, settings, plugin, previous=previous)
    return "pending"


def plugin_command(request):
    # Keep installer output separate from the single JSON response used by plugin actions.
    with os.fdopen(os.dup(1), "w", encoding="utf-8") as output:
        os.dup2(2, 1)
        try:
            response = {"result": manage_plugin(request)}
        except ValueError as error:
            response = {"error": str(error)}
        except OSError:
            response = {
                "error": "Could not access the plugin folder. Check the instance directory and permissions."
            }
        print(json.dumps(response), file=output)


def inspect(root, python, folders, port, plugins):
    checks = {"program": (root / "main.py").is_file(), "python": python.is_file()}
    if checks["python"]:
        cmd = "import torch, aiohttp, safetensors, PIL; print(torch.cuda.is_available() or torch.backends.mps.is_available())"
        result = subprocess.run(
            [python, "-I", "-c", cmd], check=False, capture_output=True, timeout=45
        )
        checks["packages"] = result.returncode == 0
        checks["gpu"] = result.stdout.strip() == b"True"
    active = {
        key
        for key, _, _, disabled, _ in installed_plugins(root / "custom_nodes", plugins)
        if not disabled
    }
    for plugin in plugins:
        checks[plugin["id"]] = plugin["id"] in active or bool(
            checks["python"]
            and plugin.get("package")
            and package_version(python, plugin["package"])
        )
    for name, folder in folders.items():
        checks[name] = folder.is_dir() and os.access(folder, os.W_OK)
    parent = next(p for p in [root, *root.parents] if p.exists())
    free = shutil.disk_usage(parent).free
    checks["space"] = free > 1024**3
    with socket.socket() as sock:
        checks["port"] = sock.connect_ex(("127.0.0.1", port)) != 0
    emit(checks=checks, free=free)


def run(request):
    settings = request["settings"]
    action = request["action"]
    if action == "launch" and request["remote"]:
        raise ValueError("Start or stop ComfyUI on the remote server.")
    os.environ.update(package_env(settings["indexes"][0]))
    root = Path(request["root"])
    if not root.is_absolute():
        raise ValueError("Choose an absolute installation folder.")
    venv = root / ".venv"
    executable = "Scripts/python.exe" if os.name == "nt" else "bin/python"
    base = settings["python"] or sys.executable
    if settings["venv"]:
        python = venv / executable
    else:
        python = Path(base)
        if not settings["python"] and request["remote"]:
            python = next(
                (
                    p
                    for p in [venv / executable, root / "venv" / executable]
                    if p.exists()
                ),
                python,
            )
    folders = {
        name: Path(settings[name]) if settings[name] else root / name
        for name in ("models", "input", "output")
    }
    if action == "check":
        inspect(root, python, folders, request["port"], settings["plugins"])
        return
    if action == "install":
        if settings.get("standalone") and not python.is_file():
            step("runtime")
            base = standalone_python(settings["standalone"])
        step("program")
        parent = next(p for p in [root, *root.parents] if p.exists())
        if (
            not (root / "main.py").exists()
            and shutil.disk_usage(parent).free < 4 * 1024**3
        ):
            raise ValueError("Free up disk space or choose another folder.")
        with socket.socket() as probe:
            if probe.connect_ex(("127.0.0.1", request["port"])) == 0:
                raise ValueError("This port is busy. Choose another port.")
        new_install = not (root / "main.py").is_file()
        install_program(root, settings["comfyui"]["archive_urls"])
        if new_install:
            mode = settings.get("network") or "public"
            if mode != "keep":
                configure_manager(root / "user" / "__manager" / "config.ini", mode)
        step("environment")
        if settings["venv"] and not python.is_file():
            subprocess.run(
                [base, "-m", "venv", venv], check=True, stdin=subprocess.DEVNULL
            )
        if subprocess.run(
            [python, "-I", "-m", "pip", "--version"], check=False, capture_output=True
        ).returncode:
            subprocess.run(
                [python, "-I", "-m", "ensurepip", "--upgrade"],
                check=True,
                stdin=subprocess.DEVNULL,
            )
        os.environ["PYTHONUNBUFFERED"] = "1"
        help_text = subprocess.run(
            [python, "-m", "pip", "install", "--help"], capture_output=True, check=False
        ).stdout
        if help_text and b"raw" in help_text:
            os.environ["PIP_PROGRESS_BAR"] = "raw"
        step("torch")
        version = reusable_torch(python, settings["torch"]["supported"])
        if not version:
            install_torch(python, settings)
        step("packages")
        settings["indexes"] = package_indexes(settings)
        # Keep the exact build, including its local label, during dependency resolution.
        pins = [f"torch=={version}"] if version else []
        install_pip(python, settings["indexes"], "-r", root / "requirements.txt", *pins)
        step("plugins")
        install_plugins(root, python, settings)
        if settings["pip_sample"]:
            emit(package_index=settings["indexes"][0])
        step("folders")
    for folder in folders.values():
        folder.mkdir(exist_ok=True, parents=True)
    if action == "launch":
        args = request["args"]
        for plugin in settings["plugins"]:
            if (
                (flag := plugin.get("launch_arg"))
                and flag not in args
                and package_version(python, plugin["package"])
            ):
                args.append(flag)
        if (
            settings["managed"]
            and sys.platform != "darwin"
            and not shutil.which("nvidia-smi")
            and "--cpu" not in args
        ):
            args.append("--cpu")
        command = [str(python), "-u", "main.py", *args]
        os.chdir(root)
        if os.name != "nt":
            os.execv(command[0], command)
        # On Windows, stop the child when the workspace closes its input.
        child = subprocess.Popen(command, stdin=subprocess.DEVNULL)

        def watch():
            sys.stdin.read()
            child.terminate()
            try:
                child.wait(15)
            except subprocess.TimeoutExpired:
                child.kill()

        threading.Thread(target=watch, daemon=True).start()
        raise SystemExit(child.wait())


if __name__ == "__main__":
    try:
        request = json.loads(sys.stdin.readline())
        if "plugin" in request:
            plugin_command(request)
        else:
            run(request)
    except ValueError as error:
        emit(error=str(error))
        raise
