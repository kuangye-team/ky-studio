"""Link one catalog weight on the SSH host running ComfyUI."""
import json
import os
import stat
import sys
from pathlib import Path


def mode_at(fs, path, *, follow=True):
    try:
        return (fs.stat if follow else fs.lstat)(str(path)).st_mode
    except FileNotFoundError:
        return 0


def link_public_file(fs, models, relative, source):
    if not models.is_absolute() or not stat.S_ISDIR(mode_at(fs, models)):
        raise ValueError("Could not find the instance model folder. Check the instance settings.")
    result = {"linked": [], "existing": [], "unavailable": []}
    name = str(relative)
    target = models / relative
    mounted = stat.S_ISREG(mode_at(fs, source))
    folder = models
    for part in relative.parent.parts:
        folder = folder / part
        mode = mode_at(fs, folder, follow=False)
        if not mode:
            if not mounted:
                break
            try:
                fs.mkdir(str(folder))
            except OSError:
                if not mode_at(fs, folder, follow=False):
                    raise
            mode = mode_at(fs, folder, follow=False)
        if not stat.S_ISDIR(mode):
            raise ValueError("Choose a regular folder in the model library.")
    if stat.S_ISREG(mode_at(fs, target)):
        result["existing"].append(name)
    elif mode_at(fs, target, follow=False):
        raise ValueError(f"The name {name} is already in use. Check the destination on this instance.")
    elif not mounted:
        result["unavailable"].append(name)
    else:
        try:
            fs.symlink(source, str(target))
        except OSError:
            if not stat.S_ISREG(mode_at(fs, target)):
                raise
            result["existing"].append(name)
        else:
            result["linked"].append(name)
    return result


if __name__ == "__main__":
    root, relative, source = map(Path, sys.argv[1:])
    if (not root.is_absolute() or not (root / "main.py").is_file()
            or relative.is_absolute() or ".." in relative.parts
            or not source.is_relative_to("/.autodl") or ".." in source.parts):
        raise ValueError("Check the model directory.")
    print(json.dumps(link_public_file(os, root / "models", relative, str(source))))
