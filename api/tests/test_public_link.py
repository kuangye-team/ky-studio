"""Exercise the API's SSH helper without a server or an AutoDL mount."""

import os
import runpy
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HELPER = Path(__file__).parents[1] / "src/instances/public_link.py"
link_public_file = runpy.run_path(str(HELPER))["link_public_file"]


class PublicLinkTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name) / "Comfy UI"
        self.models = self.root / "models"
        self.models.mkdir(parents=True)
        (self.root / "main.py").touch()
        self.source = Path(temp.name) / "weight"
        self.relative = Path("checkpoints/sub/model.safetensors")

    def test_link_missing_then_available_and_repeat(self):
        def link():
            return link_public_file(os, self.models, self.relative, str(self.source))

        self.assertEqual(link()["unavailable"], [str(self.relative)])
        self.assertEqual(list(self.models.iterdir()), [])
        self.source.touch()
        self.assertEqual(link()["linked"], [str(self.relative)])
        self.assertEqual((self.models / self.relative).readlink(), self.source)
        self.assertEqual(link()["existing"], [str(self.relative)])

    def test_rejects_redirected_parent(self):
        self.source.touch()
        (self.models / "checkpoints").symlink_to(self.root, target_is_directory=True)
        with self.assertRaises(ValueError):
            link_public_file(os, self.models, self.relative, str(self.source))
        self.assertFalse((self.root / "sub").exists())

    def test_remote_command_rejects_paths_outside_the_library(self):
        for target, source in [
            ("../model", "/.autodl/file"),
            ("checkpoints/model", "/.autodl/../file"),
            ("checkpoints/model", str(self.source)),
        ]:
            result = subprocess.run(
                [sys.executable, "-I", "-c", HELPER.read_text(), self.root, target, source],
                capture_output=True,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(b"Check the model directory.", result.stderr)
