"""Compare the offline catalog with Studio Manager's actual node and model schemas."""

import json
import sys
import unittest
from pathlib import Path
from types import ModuleType
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
PLUGIN = ROOT.parent / "ComfyUI-Studio-Manager"
RESOURCES = ROOT / "api/resources"


def read(path):
    return json.loads(path.read_text(encoding="utf-8"))


@unittest.skipUnless(PLUGIN.is_dir(), "Studio Manager checkout is optional")
class SpeechContractTests(unittest.TestCase):
    def setUp(self):
        package = ModuleType("studio_manager")
        package.__path__ = [str(PLUGIN)]
        self.enterContext(
            patch.dict(
                sys.modules,
                {"studio_manager": package},
            )
        )
        from studio_manager.speech.layout import PACKAGES
        from studio_manager.speech.nodes import NODE_CLASS_MAPPINGS

        self.nodes = NODE_CLASS_MAPPINGS
        self.packages = PACKAGES

    def test_shipped_signatures_match_every_speech_node(self):
        signatures = read(RESOURCES / "node_signatures.json")
        used = {
            node["class_type"]
            for mode in ("tts", "vc", "vd")
            for path in (RESOURCES / mode).glob("flow-*.json")
            for node in read(path).values()
            if node["class_type"].startswith("Studio")
        }
        self.assertEqual(used, set(self.nodes))
        for key, cls in self.nodes.items():
            inputs = cls.INPUT_TYPES()
            schema = {"input": inputs, "output": cls.RETURN_TYPES}
            self.assertEqual(signatures[key], json.loads(json.dumps(schema)), key)

    def test_selected_model_paths_and_files_match_installer_and_loader(self):
        engines = read(ROOT / "shared/business/engine_models.json")
        components = {
            model["id"]: model
            for path in (ROOT / "shared/models").glob("*.json")
            for model in read(path)["models"]
            if model["directory"] == "TTS"
        }
        for mode in ("tts", "vc", "vd"):
            for name, flow in read(
                ROOT / f"shared/business/workflows/{mode}.json"
            ).items():
                if "engine_model" not in flow:
                    continue
                graph = read(RESOURCES / mode / f"flow-{name}.json")
                spec = flow["engine_model"]
                node, field = spec["bind"]
                cls = self.nodes[graph[node]["class_type"]]
                menu = engines[spec["set"]]
                default = menu["options"][menu["default"]]
                self.assertEqual(
                    graph[node]["inputs"][field], default["package"]["install_path"]
                )
                self.assertEqual(
                    {o["package"]["install_path"] for o in menu["options"].values()},
                    set(cls.INPUT_TYPES()["required"][field][0]),
                )
                for option in menu["options"].values():
                    key = option["package"]["install_path"]
                    component = components[option["package"]["component"]]
                    package = next(
                        p for p in component["packages"] if p["install_path"] == key
                    )
                    if "parameter" in component:
                        self.assertEqual(option["model_parameters"], component["parameter"])
                    for param in option.get("omit_parameters", []):
                        self.assertIn(param, flow["parameters"])
                        self.assertFalse(flow["parameters"][param].get("required"))
                    self.assertEqual(
                        package["required_files"],
                        self.packages[key]["required_files"],
                        key,
                    )
