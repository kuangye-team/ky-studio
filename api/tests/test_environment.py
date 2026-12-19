"""Exercise installation without downloading packages or launching a generation engine."""

import hashlib
import importlib.util
import io
import json
import os
import subprocess
import sys
import tarfile
import tempfile
import threading
import unittest
from pathlib import Path
from unittest.mock import patch
from urllib.parse import urlparse

CONFIG = json.loads((Path(__file__).parents[2] / "shared/comfy.json").read_text())
GGUF = next(p for p in CONFIG["plugins"] if p["id"] == "comfyui-gguf-reboot")
GGUF_FILES = ["__init__.py", *GGUF["required_files"]]
STUDIO = next(p for p in CONFIG["plugins"] if p["id"] == "comfyui-studio-manager")
SPEC = importlib.util.spec_from_file_location(
    "environment", Path(__file__).parents[1] / "src/instances/environment.py"
)
environment = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(environment)


def response(data):
    stream = io.BytesIO(data)
    stream.headers = {"Content-Length": str(len(data))}
    return stream


class SourceTests(unittest.TestCase):
    def test_first_full_sample_wins_without_waiting_for_slow_source(self):
        sources = [
            "https://" + host + ".invalid/simple/"
            for host in ("slow", "short", "html", "fast")
        ]
        started = threading.Event()
        release = threading.Event()
        size = 128 * 1024
        data = b"PK\x03\x04" + bytes(size - 4)

        class Slow(io.BytesIO):
            def read(self, count):
                started.set()
                release.wait(2)
                return super().read(count)

        def fetch(request, timeout):
            host = urlparse(request.full_url).hostname
            if host == "slow.invalid":
                return Slow(data)
            if host == "short.invalid":
                return response(data[:-1])
            if host == "html.invalid":
                return response(b"<html>" + data)
            if not started.wait(1):
                raise TimeoutError()
            return response(data)

        with (
            patch("urllib.request.urlopen", side_effect=fetch) as requests,
            patch.object(environment, "emit") as emit,
        ):
            try:
                ordered = environment.fastest_first(sources, CONFIG["pip"]["sample"])
                self.assertEqual(ordered, [sources[-1], *sources[:-1]])
                self.assertEqual(requests.call_count, 4)
                for call in requests.call_args_list:
                    self.assertEqual(call.args[0].get_header("Range"), "bytes=0-131071")
                    self.assertTrue(call.args[0].full_url.endswith(".whl"))
                emit.assert_called_once()
            finally:
                release.set()

    def test_small_archive_must_be_complete_to_win(self):
        urls = GGUF["archive_urls"]
        data = SetupTests.gguf_archive()
        self.assertLess(len(data), environment.SAMPLE_SIZE)

        def fetch(request, timeout):
            return response(data[:-3] if request.full_url == urls[0] else data)

        with (
            patch("urllib.request.urlopen", side_effect=fetch),
            patch.object(environment, "emit"),
        ):
            self.assertEqual(environment.fastest_first(urls), urls[::-1])

    def test_fixed_source_and_failed_race(self):
        urls = CONFIG["comfyui"]["archive_urls"]
        with (
            patch("urllib.request.urlopen", side_effect=TimeoutError()) as fetch,
            patch.object(environment, "emit"),
        ):
            self.assertEqual(environment.fastest_first(urls[:1]), urls[:1])
            fetch.assert_not_called()
            self.assertEqual(environment.fastest_first(urls), urls)
            self.assertEqual(fetch.call_count, len(urls))

    def test_archive_download_reports_source_and_bytes(self):
        data = bytes(300000)
        with (
            tempfile.TemporaryDirectory() as temp,
            patch("urllib.request.urlopen", return_value=response(data)),
            patch.object(environment, "emit") as emit,
        ):
            environment.download_archive(
                "https://files.invalid/example?token=secret", Path(temp) / "example"
            )
            events = [c.kwargs["activity"] for c in emit.call_args_list]
            self.assertEqual(events[0]["source"], "files.invalid")
            self.assertEqual(events[1]["total"], len(data))
            self.assertGreater(events[1]["downloaded"], 0)
            self.assertEqual(events[-1]["kind"], "unpack")


class SetupTests(unittest.TestCase):
    def setUp(self):
        self.enterContext(patch.object(environment, "emit"))
        self.rank = self.enterContext(
            patch.object(
                environment, "fastest_first", side_effect=lambda urls, *args: urls
            )
        )

    def test_existing_program_shared_data_and_plugins_survive_repair(self):
        with tempfile.TemporaryDirectory() as temp, patch.dict(os.environ):
            root = Path(temp) / "ComfyUI"
            root.mkdir()
            (root / "main.py").write_text("existing program")
            (root / "manager_requirements.txt").write_text("comfyui_manager==4.5")
            folders = {
                key: str(root.parent / "ComfyUI-Shared" / key)
                for key in ["models", "input", "output"]
            }
            request = {
                "root": str(root),
                "action": "install",
                "port": 0,
                "remote": False,
                "settings": {
                    "indexes": [s["url"] for s in CONFIG["pip"]["sources"]],
                    "pip_sample": CONFIG["pip"]["sample"],
                    "comfyui": CONFIG["comfyui"],
                    "plugins": CONFIG["plugins"],
                    "torch": CONFIG["torch"],
                    "torch_source": "auto",
                    "network": "offline",
                    "venv": True,
                    "python": sys.executable,
                    **folders,
                },
            }
            config = root / "user/__manager/config.ini"
            config.parent.mkdir(parents=True)
            config.write_text("[default]\nnetwork_mode = public\n")
            completed = subprocess.CompletedProcess([], 0)
            with (
                patch(
                    "urllib.request.urlopen",
                    side_effect=[
                        response(self.gguf_archive("requirements.txt")),
                        response(self.studio_archive("requirements.txt")),
                    ],
                ) as fetch,
                patch.object(
                    environment, "package_version", side_effect=[None, "4.5", "4.5"]
                ),
                patch.object(environment, "step") as step,
                patch.object(environment, "reusable_torch", return_value=None) as probe,
                patch.object(environment, "install_torch") as install_torch,
                patch.object(subprocess, "run", return_value=completed) as run,
            ):
                environment.run(request)
                environment.emit.assert_any_call(package_index=request["settings"]["indexes"][0])
                self.assertEqual(
                    [item.args[0] for item in step.call_args_list],
                    [
                        "program",
                        "environment",
                        "torch",
                        "packages",
                        "plugins",
                        "folders",
                    ],
                )
                self.assertIn("venv", run.call_args_list[0].args[0])
                executable = "Scripts/python.exe" if os.name == "nt" else "bin/python"
                target = root / ".venv" / executable
                probe.assert_called_once_with(target, CONFIG["torch"]["supported"])
                install_torch.assert_called_once_with(target, request["settings"])
                self.assertTrue(all(Path(p).is_dir() for p in folders.values()))
                saved = Path(folders["output"]) / "keep.txt"
                saved.write_text("keep")
                nodes = root / "custom_nodes"
                self.assertEqual(
                    {d.name for d in nodes.iterdir()},
                    {p["name"] for p in CONFIG["plugins"] if "package" not in p},
                )
                (nodes / "ComfyUI-Studio-Manager/__init__.py").write_text("first")
                disabled = nodes / (GGUF["name"] + ".disabled")
                (nodes / GGUF["name"]).rename(disabled)
                environment.run(request)
                self.assertEqual(
                    [call.args[0].full_url for call in fetch.call_args_list],
                    [GGUF["archive_urls"][0], STUDIO["archive_urls"][0]],
                )
                self.assertEqual(
                    sum(str(c.args[0][-1]).endswith("install.py") for c in run.call_args_list),
                    1,
                )
                self.assertEqual(
                    sum(
                        root / "manager_requirements.txt" in c.args[0]
                        for c in run.call_args_list
                    ),
                    1,
                )
                self.assertTrue(disabled.is_dir())
                self.assertEqual(saved.read_text(), "keep")
                self.assertEqual((root / "main.py").read_text(), "existing program")
                plugin = root / "custom_nodes/ComfyUI-Studio-Manager/__init__.py"
                self.assertEqual(plugin.read_text(), "first")
                self.assertEqual(config.read_text(), "[default]\nnetwork_mode = public\n")

    def test_studio_retries_incomplete_release_before_running_the_installer(self):
        installer = (
            "import sys\nfrom pathlib import Path\n"
            "assert sys.flags.isolated and not sys.stdin.read()\n"
            "assert Path(__file__).is_absolute()\n"
            "Path('installed').write_text(Path.cwd().parent.name)\n"
        )
        incomplete = self.studio_archive(omit="speech/nodes.py")
        complete = self.studio_archive("web/locales/test.js", installer=installer)
        with (
            tempfile.TemporaryDirectory() as root,
            patch(
                "urllib.request.urlopen",
                side_effect=[response(incomplete), response(complete)],
            ) as fetch,
            patch.object(sys, "stderr", io.StringIO()),
        ):
            target = Path(root) / "custom_nodes" / STUDIO["name"]
            settings = {"indexes": ["https://packages.invalid/"]}
            environment.install_plugin(target, sys.executable, settings, STUDIO)
            self.assertEqual(
                [call.args[0].full_url for call in fetch.call_args_list],
                STUDIO["archive_urls"],
            )
            self.assertTrue((target / "installed").read_text().startswith(".studio-"))
            for name in ["__init__.py", *STUDIO["required_files"], "web/locales/test.js"]:
                self.assertTrue((target / name).is_file(), name)

    def test_plugin_install_only_uses_root_requirements(self):
        plugin = GGUF
        settings = {"indexes": ["https://pypi.org/simple/"]}
        for files in [
            [],
            ["requirements.txt"],
            ["install.py"],
            ["requirements.txt", "install.py"],
        ]:
            archive = self.gguf_archive(
                "prestartup_script.py",
                "tools/install.py",
                "tools/requirements.txt",
                *files,
            )
            with (
                self.subTest(files=files),
                tempfile.TemporaryDirectory() as tmp,
                patch("urllib.request.urlopen", return_value=response(archive)),
                patch.object(
                    subprocess, "run", return_value=subprocess.CompletedProcess([], 0)
                ) as run,
            ):
                root = Path(tmp)
                target = root / "custom_nodes" / plugin["name"]
                environment.install_plugin(target, sys.executable, settings, plugin)
                self.assertTrue((target / "__init__.py").is_file())
                if "requirements.txt" not in files:
                    run.assert_not_called()
                    continue
                self.assertEqual(run.call_count, 1)
                cmd = run.call_args.args[0]
                self.assertEqual(cmd[:4], [sys.executable, "-m", "pip", "install"])
                self.assertEqual(cmd[-2:], ["-r", "requirements.txt"])
                self.assertEqual(run.call_args.kwargs["cwd"].name, "ComfyUI-GGUF-26-12-09")

    def test_failed_requirements_leave_no_partial_plugin(self):
        plugin = GGUF
        archive = self.gguf_archive("install.py", "requirements.txt")
        with (
            tempfile.TemporaryDirectory() as tmp,
            patch("urllib.request.urlopen", return_value=response(archive)),
            patch.object(
                subprocess, "run", return_value=subprocess.CompletedProcess([], 1)
            ) as run,
        ):
            root = Path(tmp)
            target = root / "custom_nodes" / plugin["name"]
            settings = {"indexes": ["https://pypi.org/simple/"]}
            with self.assertRaisesRegex(ValueError, "package download failed"):
                environment.install_plugin(target, sys.executable, settings, plugin)
            self.assertEqual(run.call_count, 1)
            self.assertIn("pip", run.call_args.args[0])
            self.assertEqual(list(target.parent.iterdir()), [])

    def test_studio_rejects_unsafe_and_incomplete_archives_before_installing(self):
        with (
            tempfile.TemporaryDirectory() as tmp,
            patch(
                "urllib.request.urlopen",
                side_effect=[
                    response(self.studio_archive("../outside.py")),
                    response(self.studio_archive(omit="install.py")),
                ],
            ),
            patch.object(sys, "stderr", io.StringIO()),
            patch.object(subprocess, "run") as run,
        ):
            target = Path(tmp) / "custom_nodes" / STUDIO["name"]
            settings = {"indexes": ["https://packages.invalid/"]}
            with self.assertRaisesRegex(ValueError, "Could not download " + STUDIO["name"]):
                environment.install_plugin(target, sys.executable, settings, STUDIO)
            self.assertEqual(list(target.parent.iterdir()), [])
            run.assert_not_called()

    def test_gguf_retries_incomplete_archive_before_installing_dependencies(self):
        settings = {"indexes": ["https://packages.invalid/"]}
        wrong = self.gguf_archive("requirements.txt", omit="quant_ops.py")
        correct = self.gguf_archive("requirements.txt")
        self.rank.side_effect = lambda urls: urls[::-1]
        with (
            tempfile.TemporaryDirectory() as tmp,
            patch(
                "urllib.request.urlopen", side_effect=[response(wrong), response(correct)]
            ) as fetch,
            patch.object(sys, "stderr", io.StringIO()),
            patch.object(environment, "install_pip") as pip,
            patch.object(subprocess, "run") as script,
        ):
            target = Path(tmp) / "custom_nodes" / GGUF["name"]
            environment.install_plugin(target, sys.executable, settings, GGUF)
            self.assertEqual(
                [c.args[0].full_url for c in fetch.call_args_list],
                GGUF["archive_urls"][::-1],
            )
            pip.assert_called_once()
            script.assert_not_called()
            self.assertEqual(pip.call_args.kwargs["cwd"].name, "ComfyUI-GGUF-26-12-09")
            self.assertTrue((target / "quant_ops.py").is_file())

    def test_plugin_retry_automatically_enables_and_discovers_the_installation(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "main.py").touch()
            nodes = root / "data/custom_nodes"
            nodes.mkdir(parents=True)
            (nodes / "single_node.py").touch()
            (nodes / "example.py.example").touch()
            (nodes / "unrelated").mkdir()
            request = {
                "root": str(root),
                "base": "data",
                "remote": False,
                "plugin": STUDIO["id"],
                "settings": {
                    "plugins": CONFIG["plugins"],
                    "indexes": ["https://pypi.org/simple/"],
                    "pip_sample": CONFIG["pip"]["sample"],
                },
            }

            def manage(action):
                return environment.manage_plugin({**request, "action": action})

            self.assertEqual(manage("inspect")["installed"], {"single_node": "pending"})
            self.assertEqual(manage("inspect")[STUDIO["id"]], "missing")
            archive = self.studio_archive("requirements.txt", "prestartup_script.py")
            with (
                patch(
                    "urllib.request.urlopen",
                    side_effect=[response(archive), response(archive)],
                ) as fetch,
                patch.object(
                    subprocess,
                    "run",
                    side_effect=[
                        subprocess.CompletedProcess([], 1),
                        subprocess.CompletedProcess([], 0),
                        subprocess.CompletedProcess([], 0),
                    ],
                ) as run,
            ):
                with self.assertRaisesRegex(ValueError, "package download failed"):
                    manage("install")
                self.assertEqual(manage("inspect")[STUDIO["id"]], "missing")
                self.assertEqual(manage("install"), "pending")
                pip, script = run.call_args_list[-2:]
                self.assertEqual(pip.args[0][-2:], ["-r", "requirements.txt"])
                self.assertEqual(Path(script.args[0][-1]).name, "install.py")
                self.assertEqual(manage("inspect")[STUDIO["id"]], "pending")
                self.assertFalse((nodes / ".disabled").exists())
                self.assertTrue((nodes / STUDIO["name"] / "speech/nodes.py").is_file())
                self.assertEqual(manage("install"), "pending")
                self.assertEqual(run.call_count, 3)
                self.assertEqual(fetch.call_count, 2)

    def plugin_request(self, plugin_id):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        (root / "main.py").touch()
        return {
            "root": str(root),
            "base": "",
            "plugin": plugin_id,
            "action": "reinstall",
            "settings": {
                "plugins": CONFIG["plugins"],
                "indexes": ["https://packages.invalid/"],
                "pip_sample": CONFIG["pip"]["sample"],
            },
        }

    def test_studio_install_uses_the_instance_python_and_working_package_index(self):
        req = self.plugin_request(STUDIO["id"])
        settings = req["settings"]
        settings["indexes"].append("https://mirror.invalid/")
        target = Path(req["root"]) / "My Studio" / "custom_nodes" / STUDIO["name"]
        python = target.parents[1] / ".venv/bin/python"
        with (
            patch(
                "urllib.request.urlopen",
                return_value=response(self.studio_archive("requirements.txt")),
            ) as fetch,
            patch.object(
                subprocess, "run",
                side_effect=[subprocess.CompletedProcess([], code) for code in (1, 0, 0)],
            ) as run,
        ):
            environment.install_plugin(target, python, settings, STUDIO)
        self.assertEqual(fetch.call_args.args[0].full_url, STUDIO["archive_urls"][0])
        first, fallback, installer = run.call_args_list
        for pip in (first, fallback):
            self.assertEqual(pip.args[0][-2:], ["-r", "requirements.txt"])
            self.assertEqual(pip.kwargs["cwd"], installer.kwargs["cwd"])
        stage = installer.kwargs["cwd"]
        self.assertNotEqual(stage, target)
        self.assertEqual(installer.args[0], [str(python), "-I", str(stage / "install.py")])
        self.assertTrue(installer.kwargs["check"])
        self.assertFalse(installer.kwargs.get("shell"))
        self.assertEqual(installer.kwargs["stdin"], subprocess.DEVNULL)
        self.assertEqual(installer.kwargs["timeout"], 3600)
        env = installer.kwargs["env"]
        self.assertEqual(env["GIT_TERMINAL_PROMPT"], "0")
        self.assertEqual(env["PIP_NO_INPUT"], "1")
        self.assertEqual(
            json.loads(env["STUDIO_PIP_INDEXES"]),
            ["https://mirror.invalid/", "https://packages.invalid/"],
        )
        for key in ("PIP_INDEX_URL", "UV_DEFAULT_INDEX", "UV_INDEX_URL"):
            self.assertEqual(env[key], "https://mirror.invalid/")

    def test_studio_install_failure_leaves_no_partial_plugin(self):
        req = self.plugin_request(STUDIO["id"])
        req["action"] = "install"
        nodes = Path(req["root"]) / "custom_nodes"
        for error, message in [
            (subprocess.CalledProcessError(1, "install"), "could not install speech"),
            (OSError("failed"), "could not install speech"),
            (subprocess.TimeoutExpired("install", 3600), "timed out"),
        ]:
            with (
                self.subTest(error=error),
                patch(
                    "urllib.request.urlopen", return_value=response(self.studio_archive())
                ) as fetch,
                patch.object(subprocess, "run", side_effect=error),
                self.assertRaisesRegex(ValueError, message),
            ):
                environment.manage_plugin(req)
            fetch.assert_called_once()
            self.assertFalse((nodes / ".disabled" / STUDIO["name"]).exists())
            self.assertFalse((nodes / STUDIO["name"]).exists())

    def test_plugin_checkout_uses_project_identity_without_replacing_another_pack(self):
        request = self.plugin_request(GGUF["id"])
        root = Path(request["root"])
        folder = root / "custom_nodes/ComfyUI-GGUF"
        folder.mkdir(parents=True)
        (folder / "__init__.py").write_text("raise RuntimeError()")
        metadata = folder / "pyproject.toml"
        inspect = {**request, "action": "inspect"}
        metadata.write_text("[project]\nname = 'ComfyUI-GGUF'\nversion = '1.1.10'")
        result = environment.manage_plugin(inspect)
        self.assertEqual(result[GGUF["id"]], "missing")
        self.assertEqual(result["installed"], {"ComfyUI-GGUF": "pending"})
        self.assertNotIn(GGUF["id"], result["reinstallable"])
        with self.assertRaisesRegex(ValueError, "cannot be reinstalled"):
            environment.manage_plugin(request)
        metadata.write_text("[project]\nname = 'comfyui-gguf-reboot'\nversion = '26.12.09'")
        result = environment.manage_plugin(inspect)
        self.assertEqual(result[GGUF["id"]], "pending")
        self.assertEqual(result["versions"][GGUF["id"]], "26.12.09")
        self.assertIn(GGUF["id"], result["reinstallable"])
        self.assertFalse(result["installed"])
        with patch.object(environment, "install_plugin") as install:
            environment.install_plugins(root, sys.executable, {"plugins": [GGUF]})
            install.assert_not_called()

    def test_plugin_versions_read_only_bounded_static_project_metadata(self):
        request = self.plugin_request(GGUF["id"])
        request.update(action="inspect", base="shared")
        nodes = Path(request["root"]) / "shared/custom_nodes"
        for name, data in {
            "comfyui-gguf-reboot": b"[project]\nversion = '1.2.3'\n",
            ".disabled/comfyui-gguf-reboot@old": b"[project]\nversion = '1.0.0'\n",
            "Disabled.disabled": b"[project]\nversion = '2.1rc1'\n",
            "Invalid": b"[project\nversion = '9'",
            "Dynamic": b"[project]\ndynamic = ['version']\n[tool.example]\nversion = '3'",
            "WrongType": b"[project]\nversion = 4",
            "Oversized": b"[project]\nversion = '9'\n#" + b"x" * 65536,
        }.items():
            path = nodes / name
            path.mkdir(parents=True)
            (path / "__init__.py").write_text("raise RuntimeError()")
            (path / "pyproject.toml").write_bytes(data)
        result = environment.manage_plugin(request)
        self.assertEqual(result["versions"], {GGUF["id"]: "1.2.3", "disabled": "2.1rc1"})
        self.assertEqual(result["installed"]["Invalid"], "pending")

    def test_offline_plugin_install_retries_the_cdn_when_github_times_out(self):
        request = self.plugin_request(GGUF["id"])
        request["action"] = "install"
        with (
            patch(
                "urllib.request.urlopen",
                side_effect=[TimeoutError(), response(self.gguf_archive())],
            ) as fetch,
            patch.object(sys, "stderr", io.StringIO()),
        ):
            self.assertEqual(environment.manage_plugin(request), "pending")
        self.assertEqual(
            [urlparse(call.args[0].full_url).hostname for call in fetch.call_args_list],
            ["github.com", "cdn.kuangye.team"],
        )
        plugin = Path(request["root"]) / "custom_nodes/comfyui-gguf-reboot"
        self.assertTrue((plugin / "__init__.py").is_file())

    def test_reinstall_activates_new_files_and_backs_up_the_original(self):
        for folder in [
            "comfyui-gguf-reboot",
            ".disabled/comfyui_gguf_reboot@1.0",
            "comfyui-gguf-reboot.disabled",
        ]:
            with self.subTest(folder=folder):
                req = self.plugin_request(GGUF["id"])
                root = Path(req["root"])
                target = root / "custom_nodes" / folder
                target.mkdir(parents=True)
                (target / "__init__.py").write_text("old")
                (target / "settings").write_text("keep")
                archive = self.gguf_archive("requirements.txt", "new.py")
                with (
                    patch("urllib.request.urlopen", return_value=response(archive)),
                    patch.object(environment, "install_pip") as pip,
                ):
                    self.assertEqual(environment.manage_plugin(req), "pending")
                    pip.assert_called_once()
                active = root / "custom_nodes" / GGUF["name"]
                self.assertTrue((active / "new.py").is_file())
                if target != active:
                    self.assertFalse(target.exists())
                backups = list((root / ".studio-plugin-backups").glob("*/*"))
                self.assertEqual(len(backups), 1)
                self.assertEqual((backups[0] / "settings").read_text(), "keep")
                seen = environment.manage_plugin({**req, "action": "inspect"})
                self.assertEqual(seen[req["plugin"]], "pending")
                self.assertIn(req["plugin"], seen["reinstallable"])
                self.assertFalse(seen["installed"])

    def test_disabled_reinstall_respects_conflicts_and_restores_the_disabled_copy(self):
        req = self.plugin_request(GGUF["id"])
        nodes = Path(req["root"]) / "custom_nodes"
        old = nodes / ".disabled" / GGUF["name"]
        old.mkdir(parents=True)
        (old / "__init__.py").write_text("old")
        active = nodes / GGUF["name"]
        active.mkdir()
        with self.assertRaisesRegex(ValueError, "occupied"):
            environment.manage_plugin(req)
        active.rmdir()
        rename = Path.rename

        def swap(source, dest):
            if dest == active:
                raise OSError("Cannot publish the new plugin")
            return rename(source, dest)

        with (
            patch("urllib.request.urlopen", return_value=response(self.gguf_archive())),
            patch.object(Path, "rename", swap),
            self.assertRaisesRegex(OSError, "Cannot publish"),
        ):
            environment.manage_plugin(req)
        self.assertEqual((old / "__init__.py").read_text(), "old")
        self.assertFalse(active.exists())
        self.assertEqual(environment.manage_plugin({**req, "action": "enable"}), "pending")
        self.assertEqual((active / "__init__.py").read_text(), "old")

    def test_reinstall_restores_original_when_preparation_or_swap_fails(self):
        req = self.plugin_request(STUDIO["id"])
        target = Path(req["root"]) / "custom_nodes" / STUDIO["name"]
        target.mkdir(parents=True)
        original = target / "__init__.py"
        original.write_text("old")
        archive = self.studio_archive("requirements.txt", "new.py")
        rename = Path.rename

        def swap(source, dest):
            if phase == "swap" and (source / "new.py").exists():
                raise OSError("Cannot move the new plugin")
            return rename(source, dest)

        for phase in ("download", "dependencies", "speech", "swap"):
            with (
                self.subTest(phase=phase),
                patch(
                    "urllib.request.urlopen",
                    side_effect=TimeoutError() if phase == "download" else None,
                    return_value=response(archive),
                ) as fetch,
                patch.object(sys, "stderr", io.StringIO()),
                patch.object(
                    environment,
                    "install_pip",
                    side_effect=ValueError("failed")
                    if phase == "dependencies"
                    else None,
                ),
                patch.object(
                    subprocess, "run",
                    side_effect=subprocess.CalledProcessError(1, "install")
                    if phase == "speech"
                    else None,
                ),
                patch.object(Path, "rename", swap),
            ):
                with self.assertRaises(OSError if phase == "swap" else ValueError):
                    environment.manage_plugin(req)
                self.assertEqual(fetch.call_count, 2 if phase == "download" else 1)
                self.assertEqual(original.read_text(), "old")
                self.assertFalse((target / "new.py").exists())
                if phase != "swap":
                    self.assertFalse((target.parents[1] / ".studio-plugin-backups").exists())

    def test_reinstall_rejects_missing_duplicate_and_linked_folders(self):
        req = self.plugin_request(STUDIO["id"])
        nodes = Path(req["root"]) / "custom_nodes"
        first = nodes / STUDIO["name"]
        second = nodes / ".disabled/comfyui_studio_manager"

        def denied():
            self.assertNotIn(
                req["plugin"],
                environment.manage_plugin({**req, "action": "inspect"})[
                    "reinstallable"
                ],
            )
            with self.assertRaisesRegex(ValueError, "cannot be reinstalled"):
                environment.manage_plugin(req)

        denied()
        for target in (first, second):
            target.mkdir(parents=True)
            (target / "__init__.py").touch()
        denied()
        if os.name != "nt":
            first.rename(nodes.parent / "outside")
            second.rename(nodes.parent / "other")
            first.symlink_to(nodes.parent / "outside", target_is_directory=True)
            denied()

    def test_reinstall_packaged_plugin_uses_comfy_requirements(self):
        req = self.plugin_request("comfyui-manager")
        requirements = Path(req["root"]) / "manager_requirements.txt"
        requirements.write_text("comfyui_manager==4.5")
        with (
            patch.object(environment.importlib.metadata, "version", return_value="4.5"),
            patch.object(environment, "install_pip") as pip,
        ):
            seen = environment.manage_plugin({**req, "action": "inspect"})
            self.assertEqual(seen["packages"], {"comfyui-manager": "4.5"})
            self.assertEqual(environment.manage_plugin(req), "pending")
            pip.assert_called_once_with(
                sys.executable,
                req["settings"]["indexes"],
                "--force-reinstall",
                "--no-deps",
                "-r",
                requirements,
            )
            self.assertFalse((Path(req["root"]) / "custom_nodes").exists())

    def test_plugin_mirror_priority_survives_a_failure_without_speed_testing(self):
        req = self.plugin_request("comfyui-manager")
        (Path(req["root"]) / "manager_requirements.txt").write_text("comfyui_manager==4.5")
        indexes = ["https://preferred.invalid/", "https://backup.invalid/"]
        req["settings"].update(indexes=indexes.copy(), pip_sample=None)
        with (
            patch.object(environment, "package_version", return_value="4.5"),
            patch.object(
                subprocess, "run",
                side_effect=[subprocess.CompletedProcess([], code) for code in (1, 0)],
            ) as run,
        ):
            self.assertEqual(environment.manage_plugin(req), "pending")
        self.rank.assert_not_called()
        self.assertEqual(
            [c.kwargs["env"]["PIP_INDEX_URL"] for c in run.call_args_list], indexes
        )

    def test_manager_install_uses_python_and_only_backs_up_after_success(self):
        req = self.plugin_request("comfyui-manager")
        root = Path(req["root"])
        requirements = root / "manager_requirements.txt"
        with (
            patch.object(
                environment,
                "package_version",
                side_effect=[None, None, "4.5", None, None, "4.5"],
            ),
            patch.object(environment, "install_pip") as pip,
        ):
            with self.assertRaisesRegex(ValueError, "Update ComfyUI"):
                environment.manage_plugin({**req, "action": "install"})
            requirements.write_text("comfyui_manager==4.5")
            self.assertEqual(
                environment.manage_plugin({**req, "action": "install"}), "pending"
            )
            pip.assert_called_once_with(
                sys.executable, req["settings"]["indexes"], "-r", requirements
            )
            self.assertFalse((root / "custom_nodes").exists())
            folder = root / "custom_nodes/ComfyUI-Manager"
            folder.mkdir(parents=True)
            (folder / "__init__.py").write_text("keep")
            pip.side_effect = ValueError("failed")
            with self.assertRaisesRegex(ValueError, "failed"):
                environment.manage_plugin(req)
            self.assertTrue(folder.exists())
            pip.side_effect = None
            self.assertEqual(environment.manage_plugin(req), "pending")
            self.assertFalse(folder.exists())
            backup = next((root / ".studio-plugin-backups").glob("*/ComfyUI-Manager"))
            self.assertEqual((backup / "__init__.py").read_text(), "keep")

    def test_remote_launch_is_rejected_before_preparing_the_environment(self):
        with self.assertRaisesRegex(ValueError, "on the remote server"):
            environment.run({"action": "launch", "remote": True, "settings": {}})

    def test_launch_never_overwrites_manager_network(self):
        req = self.plugin_request("comfyui-manager")
        req.pop("plugin")
        req.update(action="launch", args=[], remote=False)
        settings = req["settings"]
        settings.update(
            python=sys.executable, venv=False, models="", input="", output=""
        )
        config = Path(req["root"]) / "user/__manager/config.ini"
        config.parent.mkdir(parents=True)
        original = "[default]\n# Keep this\nnetwork_mode = public\n[other]\nnetwork_mode = private\n"
        with (
            patch.dict(os.environ),
            patch.object(environment, "package_version", return_value="4.5"),
            patch.object(os, "chdir", side_effect=SystemExit),
        ):
            for managed, mode in [(False, ""), (True, "offline"), (True, "private")]:
                with self.subTest(managed=managed, mode=mode):
                    config.write_text(original)
                    settings.update(managed=managed, network=mode)
                    with self.assertRaises(SystemExit):
                        environment.run(req)
                    self.assertEqual(config.read_text(), original)
                    for key in ("PIP_INDEX_URL", "UV_DEFAULT_INDEX", "UV_INDEX_URL"):
                        self.assertEqual(os.environ[key], settings["indexes"][0])
            config.unlink()
            with self.assertRaises(SystemExit):
                environment.run(req)
            self.assertFalse(config.exists())

    def test_new_install_sets_manager_network_only_once(self):
        for mode, expected in [
            ("", "public"),
            ("public", "public"),
            ("offline", "offline"),
            ("keep", None),
        ]:
            with (
                self.subTest(mode=mode),
                tempfile.TemporaryDirectory() as tmp,
                patch.dict(os.environ),
                patch.object(environment, "step"),
                patch.object(environment, "install_plugins"),
                patch.object(environment, "reusable_torch", return_value="2.10.0"),
                patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 0)),
                patch(
                    "urllib.request.urlopen",
                    return_value=response(self.archive("main.py", "requirements.txt")),
                ),
            ):
                root = Path(tmp) / "ComfyUI"
                request = self.plugin_request("comfyui-manager")
                request.pop("plugin")
                request.update(root=str(root), action="install", port=0, remote=True)
                request["settings"].update(
                    network=mode,
                    python=sys.executable,
                    venv=False,
                    models="",
                    input="",
                    output="",
                    comfyui=CONFIG["comfyui"],
                    torch=CONFIG["torch"],
                )
                environment.run(request)
                config = root / "user/__manager/config.ini"
                if expected:
                    self.assertEqual(config.read_text(), f"[default]\nnetwork_mode = {expected}\n")
                else:
                    self.assertFalse(config.exists())

    def test_manager_network_edit_preserves_other_settings_and_checks_path(self):
        req = self.plugin_request("comfyui-manager")
        req.update(action="network", network="personal_cloud", user_directory="data/user")
        config = Path(req["root"]) / "data/user/__manager/config.ini"
        config.parent.mkdir(parents=True)
        original = b"[default]\r\n# note\r\nnetwork_mode = offline\r\nsecurity_level = strong\r\n[other]\r\nnetwork_mode = private\r\n"
        config.write_bytes(original)
        self.assertEqual(environment.manage_plugin(req)["network_mode"], "personal_cloud")
        self.assertEqual(config.read_bytes(), original.replace(b"offline", b"personal_cloud"))
        with self.assertRaises(ValueError):
            environment.manage_plugin({**req, "network": "offline\nsecurity_level = weak"})
        config.write_text("malformed")
        with self.assertRaises(ValueError):
            environment.manage_plugin(req)
        self.assertEqual(config.read_text(), "malformed")
        with tempfile.TemporaryDirectory() as external:
            req.update(user_directory=external)
            with self.assertRaises(ValueError):
                environment.manage_plugin(req)
            self.assertFalse((Path(external) / "__manager").exists())

    def test_plugin_policy_uses_the_instance_user_folder(self):
        req = self.plugin_request("comfyui-manager")
        req.update(action="inspect", base="custom")
        config = Path(req["root"]) / "custom/user/__manager/config.ini"
        config.parent.mkdir(parents=True)
        self.assertIsNone(environment.manage_plugin(req)["manager"])
        config.write_text("[default]\nnetwork_mode = personal_cloud\nsecurity_level = strong\n")
        self.assertEqual(environment.manage_plugin(req)["manager"], {
            "network_mode": "personal_cloud", "security_level": "strong",
        })
        req["user_directory"] = "separate"
        self.assertIsNone(environment.manage_plugin(req)["manager"])
        req["user_directory"] = str(config.parent.parent)
        config.write_text("malformed")
        self.assertIsNone(environment.manage_plugin(req)["manager"])

    def test_manager_check_and_launch_use_target_environment(self):
        req = self.plugin_request("comfyui-manager")
        root = Path(req["root"])
        req.pop("plugin")
        req.update(action="launch", remote=False, args=[])
        req["settings"].update(
            python=sys.executable,
            venv=False,
            managed=False,
            network="",
            models="",
            input="",
            output="",
        )
        with (
            patch.object(environment, "package_version", return_value="4.5") as version,
            patch.object(os, "chdir"),
            patch.object(os, "execv", side_effect=SystemExit) as execute,
            patch.dict(os.environ),
            patch.object(
                subprocess,
                "run",
                return_value=subprocess.CompletedProcess([], 0, stdout=b"True"),
            ),
        ):
            environment.inspect(root, Path(sys.executable), {}, 0, CONFIG["plugins"])
            self.assertTrue(
                environment.emit.call_args.kwargs["checks"]["comfyui-manager"]
            )
            if os.name == "nt":
                return
            for package, args, count in [
                ("4.5", [], 1),
                ("4.5", ["--enable-manager"], 1),
                (None, [], 0),
            ]:
                version.return_value = package
                with self.assertRaises(SystemExit):
                    environment.run({**req, "args": args})
                self.assertEqual(
                    execute.call_args.args[1].count("--enable-manager"), count
                )

    def test_plugin_sources_must_supply_a_complete_archive(self):
        settings = {"indexes": ["https://pypi.org/simple/"], "plugins": [GGUF]}
        data = io.BytesIO()
        with tarfile.open(fileobj=data, mode="w:gz") as package:
            name = GGUF["name"]
            for path in [
                f"._{name}",
                f"{name}/.DS_Store",
                f"{name}/.___init__.py",
                *(f"{name}/{file}" for file in GGUF_FILES),
            ]:
                package.addfile(tarfile.TarInfo(path))
        with (
            tempfile.TemporaryDirectory() as tmp,
            patch(
                "urllib.request.urlopen",
                side_effect=[
                    TimeoutError(),
                    response(self.archive("README.md")),
                    response(self.gguf_archive("../escape")),
                    response(data.getvalue()),
                ],
            ) as fetch,
            patch.object(sys, "stderr", io.StringIO()),
        ):
            root = Path(tmp)
            target = root / "custom_nodes" / GGUF["name"]
            with self.assertRaisesRegex(ValueError, "Could not download comfyui-gguf-reboot"):
                environment.install_plugins(root, sys.executable, settings)
            self.assertFalse(target.exists())
            self.assertEqual(list(target.parent.iterdir()), [])
            environment.install_plugins(root, sys.executable, settings)
            self.assertEqual(
                {f.relative_to(target).as_posix() for f in target.rglob("*") if f.is_file()},
                set(GGUF_FILES),
            )
            self.assertEqual(
                [c.args[0].full_url for c in fetch.call_args_list],
                GGUF["archive_urls"] * 2,
            )

    @classmethod
    def gguf_archive(cls, *extra_files, omit=None):
        files = [name for name in GGUF_FILES if name != omit]
        return cls.archive(*files, *extra_files, project="ComfyUI-GGUF-26-12-09")

    @classmethod
    def studio_archive(cls, *extra_files, omit=None, installer=""):
        files = ["__init__.py", *STUDIO["required_files"], *extra_files]
        if omit:
            files.remove(omit)
        return cls.archive(
            *files, project=STUDIO["name"], contents={"install.py": installer}
        )

    @staticmethod
    def archive(*files, project="ComfyUI-master", contents=None):
        data = io.BytesIO()
        with tarfile.open(fileobj=data, mode="w:gz") as output:
            for name in files:
                member = tarfile.TarInfo(f"{project}/{name}")
                body = (contents or {}).get(name, name).encode()
                member.size = len(body)
                output.addfile(member, io.BytesIO(body))
        return data.getvalue()

    def test_release_archives_pin_the_same_version_and_use_winning_source_first(self):
        urls = CONFIG["comfyui"]["archive_urls"]
        self.assertEqual(
            [urlparse(u).hostname for u in urls], ["cdn.kuangye.team", "github.com"]
        )
        self.assertTrue(
            all(
                u.endswith("/Comfy-Org/ComfyUI/archive/refs/tags/v0.49.0.tar.gz")
                for u in urls
            )
        )
        self.rank.side_effect = lambda urls: list(reversed(urls))
        with (
            tempfile.TemporaryDirectory() as temp,
            patch(
                "urllib.request.urlopen",
                return_value=response(
                    self.archive("main.py", "requirements.txt", project="ComfyUI-0.49.0")
                ),
            ) as fetch,
        ):
            root = Path(temp) / "ComfyUI"
            environment.install_program(root, urls)
            environment.install_program(root, urls)
            self.assertEqual(
                [c.args[0].full_url for c in fetch.call_args_list], urls[-1:]
            )
            self.assertEqual((root / "main.py").read_text(), "main.py")
            self.assertEqual(list(root.parent.iterdir()), [root])

    def test_github_fallback_starts_with_a_clean_directory(self):
        urls = CONFIG["comfyui"]["archive_urls"]
        good = self.archive("main.py", "requirements.txt")
        for problem in [
            TimeoutError(),
            response(b"<html>unavailable</html>"),
            response(good[:-4]),
            response(self.archive("leftover.txt", "main.py")),
            response(self.archive("main.py", "requirements.txt", "../../outside.txt")),
        ]:
            with (
                self.subTest(problem=problem),
                tempfile.TemporaryDirectory() as temp,
                patch(
                    "urllib.request.urlopen", side_effect=[problem, response(good)]
                ) as fetch,
                patch.object(sys, "stderr", io.StringIO()),
            ):
                root = Path(temp) / "ComfyUI"
                environment.install_program(root, urls)
                self.assertEqual(
                    [c.args[0].full_url for c in fetch.call_args_list], urls
                )
                self.assertEqual(
                    {p.name for p in root.iterdir()}, {"main.py", "requirements.txt"}
                )
                self.assertEqual(list(root.parent.iterdir()), [root])

    def test_failed_sources_leave_empty_installation_untouched(self):
        with (
            tempfile.TemporaryDirectory() as temp,
            patch("urllib.request.urlopen", side_effect=TimeoutError()),
            patch.object(sys, "stderr", io.StringIO()),
        ):
            root = Path(temp) / "ComfyUI"
            root.mkdir()
            with self.assertRaisesRegex(ValueError, "Could not download ComfyUI"):
                environment.install_program(root, CONFIG["comfyui"]["archive_urls"])
            self.assertEqual(list(root.iterdir()), [])
            self.assertEqual(list(root.parent.iterdir()), [root])

    def test_remote_python_falls_back_verifies_and_reuses_installation(self):
        content = io.BytesIO()
        with tarfile.open(fileobj=content, mode="w:gz") as package:
            executable = (
                "python/python.exe" if os.name == "nt" else "python/bin/python3"
            )
            package.addfile(tarfile.TarInfo(executable))
        archive = content.getvalue()
        build = {
            "name": "test-runtime",
            "automatic": False,
            "urls": [
                "https://first.invalid/file",
                "https://second.invalid/file",
                "https://third.invalid/file",
            ],
            "sha256": hashlib.sha256(archive).hexdigest(),
        }
        with (
            tempfile.TemporaryDirectory() as temp,
            patch.object(Path, "home", return_value=Path(temp)),
            patch.object(environment.platform, "machine", return_value="arm64"),
            patch.object(sys, "platform", "darwin"),
            patch.object(sys, "stderr", io.StringIO()),
            patch(
                "urllib.request.urlopen",
                side_effect=[
                    TimeoutError(),
                    response(b"incorrect"),
                    response(archive),
                ],
            ) as fetch,
        ):
            builds = {"macos-aarch64": build}
            python = environment.standalone_python(builds)
            self.rank.assert_not_called()
            self.assertTrue(python.is_file())
            runtime_dir = Path(temp) / ".local/share/ky-studio/python"
            self.assertTrue(python.is_relative_to(runtime_dir / build["name"]))
            self.assertEqual(environment.standalone_python(builds), python)
            self.assertEqual(
                [c.args[0].full_url for c in fetch.call_args_list], build["urls"]
            )

    def test_missing_pip_is_not_a_download_failure(self):
        failure = subprocess.CompletedProcess(
            [], 1, stderr="/usr/bin/python3: No module named pip\n"
        )
        with (
            patch.object(sys, "stderr", io.StringIO()),
            patch.object(subprocess, "run", return_value=failure) as run,
            self.assertRaisesRegex(ValueError, "environment cannot install packages"),
        ):
            environment.install_pip("python", ["first", "second"], "-r", "requirements.txt")
        run.assert_called_once()

    def test_missing_version_reports_the_actual_pin_when_no_source_can_provide_it(self):
        index = "https://mirror.invalid/simple/"
        error = (
            "ERROR: No matching distribution found for "
            "comfyui-workflow-templates-media-assets-02==0.1.36 "
            "(from comfyui-workflow-templates)\n"
        )
        with (
            patch.object(sys, "stderr", io.StringIO()) as log,
            patch.object(
                subprocess,
                "run",
                return_value=subprocess.CompletedProcess([], 1, stderr=error),
            ) as run,
            self.assertRaisesRegex(ValueError, "No source"),
        ):
            environment.install_pip("python", [index], "-r", "requirements.txt")
        self.assertEqual(log.getvalue(), error)
        self.assertEqual(run.call_count, 1)
        activity = environment.emit.call_args.kwargs["activity"]
        self.assertEqual(activity["kind"], "missing")
        self.assertEqual(activity["source"], "")
        self.assertEqual(
            activity["package"], "comfyui-workflow-templates-media-assets-02 0.1.36"
        )

    def test_automatic_sources_fill_consecutive_missing_pins_without_installing_them_alone(
        self,
    ):
        indexes = ["https://mirror.invalid/simple/", "https://backup.invalid/simple/"]
        pins = ["assets-02==0.1.36", "assets-03==0.1.17"]
        success = subprocess.CompletedProcess([], 0)
        results = []
        for pin in pins:
            error = (
                f"ERROR: No matching distribution found for {pin} (from templates)\n"
            )
            results.extend([subprocess.CompletedProcess([], 1, stderr=error), success])
        with (
            patch.object(sys, "stderr", io.StringIO()),
            patch.object(subprocess, "run", side_effect=[*results, success]) as run,
        ):
            environment.install_pip(
                "python", indexes, "-r", "requirements.txt", cwd="plugin"
            )
        commands = [call.args[0] for call in run.call_args_list]
        self.assertTrue(
            all(call.kwargs["cwd"] == "plugin" for call in run.call_args_list)
        )
        self.assertEqual(
            [cmd[3] for cmd in commands], ["install", "download"] * 2 + ["install"]
        )
        self.assertEqual(indexes[0], "https://mirror.invalid/simple/")
        self.assertNotIn("--find-links", commands[0])
        wheels = commands[1][commands[1].index("--dest") + 1]
        for pin, download, retry in zip(pins, commands[1::2], commands[2::2]):
            self.assertEqual(download[-1], pin)
            self.assertIn(indexes[1], download)
            self.assertIn("--only-binary=:all:", download)
            self.assertIn("--no-deps", download)
            self.assertEqual(download[download.index("--dest") + 1], wheels)
            self.assertIn(indexes[0], retry)
            self.assertEqual(
                retry[-4:], ["--find-links", wheels, "-r", "requirements.txt"]
            )
        self.assertFalse(Path(wheels).exists())

    def test_repeated_missing_pin_is_bounded_and_auto_exhaustion_has_no_fixed_source(
        self,
    ):
        missing = subprocess.CompletedProcess(
            [], 1, stderr="ERROR: No matching distribution found for example==1.0\n"
        )
        with (
            patch.object(sys, "stderr", io.StringIO()),
            patch.object(
                subprocess,
                "run",
                side_effect=[
                    missing,
                    subprocess.CompletedProcess([], 0),
                    missing,
                    missing,
                ],
            ) as run,
            self.assertRaisesRegex(ValueError, "No source"),
        ):
            environment.install_pip(
                "python", ["https://a.invalid", "https://b.invalid"], "-r", "req"
            )
        self.assertEqual(
            [c.args[0][3] for c in run.call_args_list].count("download"), 1
        )
        self.assertEqual(environment.emit.call_args.kwargs["activity"]["source"], "")

    def test_no_supplemental_download_for_unpinned_inputs_or_torch_indexes(self):
        for requirement, args in [
            ("example>=1.0", ("-r", "req")),
            ("https://example.invalid/a?token=secret", ("-r", "req")),
            ("example==1.0 --option", ("-r", "req")),
            ("torch==2.10.0", ("torch==2.10.0",)),
        ]:
            error = f"ERROR: No matching distribution found for {requirement}\n"
            with (
                self.subTest(requirement=requirement),
                patch.object(sys, "stderr", io.StringIO()),
                patch.object(
                    subprocess,
                    "run",
                    side_effect=[
                        subprocess.CompletedProcess([], 1, stderr=error),
                        subprocess.CompletedProcess([], 0),
                    ],
                ) as run,
            ):
                environment.install_pip(
                    "python", ["https://a.invalid", "https://b.invalid"], *args
                )
                self.assertEqual(
                    [c.args[0][3] for c in run.call_args_list], ["install", "install"]
                )

    def test_selected_python_keeps_its_cuda_torch_without_requiring_torchaudio(self):
        request = self.plugin_request("comfyui-manager")
        request.pop("plugin")
        request.update(action="install", port=0, remote=False)
        settings = request["settings"]
        settings.update(
            python=sys.executable, venv=False, models="", input="", output="",
            comfyui=CONFIG["comfyui"], torch=CONFIG["torch"], plugins=[],
        )
        with (
            patch.dict(os.environ),
            patch.object(environment, "step"),
            patch.object(environment, "package_version", return_value="2.8.0+cu128") as version,
            patch.object(environment, "install_torch") as install,
            patch.object(environment, "install_pip") as pip,
            patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 0)) as run,
        ):
            environment.run(request)
            python = Path(sys.executable)
            version.assert_called_once_with(python, "torch")
            self.assertEqual(run.call_args.args[0], [python, "-I", "-c", "import torch"])
            install.assert_not_called()
            pip.assert_called_once_with(
                python, settings["indexes"], "-r", Path(request["root"]) / "requirements.txt",
                "torch==2.8.0+cu128",
            )

    def test_torch_reuse_requires_a_supported_series_and_working_import(self):
        with (
            patch.object(environment, "package_version") as version,
            patch.object(subprocess, "run") as run,
        ):
            for installed in [None, "2.1.0", "2.10.0rc1", "2.11.0+cu128"]:
                version.return_value = installed
                self.assertIsNone(environment.reusable_torch("python", ["2.10"]))
            run.assert_not_called()
            for installed in ["2.10.0", "2.10.1+cpu", "2.10.0+rocm6.4"]:
                version.return_value = installed
                run.return_value.returncode = 0
                self.assertEqual(environment.reusable_torch("python", ["2.10"]), installed)
            run.return_value.returncode = 1
            self.assertIsNone(environment.reusable_torch("python", ["2.10"]))

    def test_pip_tries_configured_order_and_keeps_torch_index_separate(self):
        indexes = [s["url"] for s in CONFIG["pip"]["sources"]]
        torch = CONFIG["torch"]
        settings = {"indexes": indexes, "torch": torch, "torch_source": "auto"}
        with (
            patch.object(sys, "platform", "linux"),
            patch.object(environment.shutil, "which", return_value=None),
            patch.object(subprocess, "run") as run,
        ):
            run.side_effect = [
                subprocess.CompletedProcess([], code)
                for code in [1] * (len(indexes) - 1) + [0, 1, 1, 0]
            ]
            ordered = indexes.copy()
            environment.install_pip("python", ordered, "package")
            self.assertEqual(ordered[0], indexes[-1])
            environment.install_torch("python", settings)
            commands = [call.args[0] for call in run.call_args_list]
            for call in run.call_args_list:
                cmd = call.args[0]
                index = cmd[cmd.index("--index-url") + 1]
                for key in ("PIP_INDEX_URL", "UV_DEFAULT_INDEX", "UV_INDEX_URL"):
                    self.assertEqual(call.kwargs["env"][key], index)
            self.assertEqual(
                [cmd[cmd.index("--index-url") + 1] for cmd in commands],
                indexes
                + [
                    "https://download.pytorch.org/whl/cpu",
                    "https://mirror.nju.edu.cn/pytorch/whl/cpu",
                    "https://mirror.sjtu.edu.cn/pytorch-wheels/cpu",
                ],
            )
            self.assertEqual(commands[-1][-len(torch["packages"]) :], torch["packages"])

    def test_cuda_mirror_fallback_stays_on_the_same_channel_and_checks_driver_first(self):
        settings = {"torch": CONFIG["torch"], "torch_source": "nju"}
        with (
            patch.object(sys, "platform", "win32"),
            patch.object(environment.shutil, "which", return_value="nvidia-smi"),
            patch.object(subprocess, "run") as run,
        ):
            run.side_effect = [
                subprocess.CompletedProcess([], 0, stdout="CUDA Version: 12.7"),
                subprocess.CompletedProcess([], 0, stdout="CUDA Version: 13.0"),
                subprocess.CompletedProcess([], 1),
                subprocess.CompletedProcess([], 1),
                subprocess.CompletedProcess([], 1),
            ]
            with self.assertRaisesRegex(ValueError, "driver"):
                environment.install_torch("python", settings)
            with self.assertRaisesRegex(ValueError, "PyTorch download source"):
                environment.install_torch("python", settings)
            self.rank.assert_not_called()
            commands = [c.args[0] for c in run.call_args_list[2:]]
            self.assertEqual(
                [cmd[cmd.index("--index-url") + 1] for cmd in commands],
                [
                    "https://mirror.nju.edu.cn/pytorch/whl/cu128",
                    "https://download.pytorch.org/whl/cu128",
                    "https://mirror.sjtu.edu.cn/pytorch-wheels/cu128",
                ],
            )
            for cmd in commands:
                self.assertNotIn("--extra-index-url", cmd)
                self.assertNotIn("--find-links", cmd)

    def test_macos_uses_apple_silicon_wheels_from_torch_sources(self):
        torch = CONFIG["torch"]
        settings = {
            "indexes": ["https://pypi.org/simple/"],
            "torch": torch,
            "torch_source": "",
        }
        with (
            patch.object(sys, "platform", "darwin"),
            patch.object(environment, "install_pip") as install,
        ):
            environment.install_torch("python", settings)
            install.assert_called_once_with(
                "python",
                [s["url"] + "/cpu" for s in torch["sources"]],
                *torch["packages"],
            )
            settings["torch_source"] = "sjtu"
            environment.install_torch("python", settings)
            install.assert_called_with(
                "python",
                [
                    "https://mirror.sjtu.edu.cn/pytorch-wheels/cpu",
                    "https://download.pytorch.org/whl/cpu",
                    "https://mirror.nju.edu.cn/pytorch/whl/cpu",
                ],
                *torch["packages"],
            )

    def test_stop_on_closed_control_stream(self):
        with (
            patch.object(sys, "stdin", io.StringIO()),
            patch.object(environment, "emit"),
            self.assertRaises(SystemExit),
        ):
            environment.step("torch")

    def test_fresh_install_never_replaces_an_unrelated_folder(self):
        with tempfile.TemporaryDirectory() as temp:
            file = Path(temp) / "keep.txt"
            file.write_text("keep")
            with self.assertRaises(ValueError):
                environment.install_program(
                    file.parent, CONFIG["comfyui"]["archive_urls"]
                )
            self.assertEqual(file.read_text(), "keep")


if __name__ == "__main__":
    unittest.main()
