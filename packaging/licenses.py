"""Prints the licenses of all libraries that are part of the programs."""
import json
import pathlib
import subprocess

TARGETS = ("aarch64-apple-darwin", "x86_64-pc-windows-gnu")
NAMES = ("license", "licence", "copying", "notice", "unlicense", "ofl", "ufl")

packages = {}
for target in TARGETS:
    command = ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target]
    data = json.loads(subprocess.check_output(command))
    known = {package["id"]: package for package in data["packages"]}
    nodes = {node["id"]: node for node in data["resolve"]["nodes"]}
    waiting = list(data["workspace_members"])
    seen = set()
    while waiting:
        current = waiting.pop()
        if current in seen:
            continue
        seen.add(current)
        for dependency in nodes[current]["deps"]:
            # Build and test tools are not part of the programs.
            if any(kind["kind"] is None for kind in dependency["dep_kinds"]):
                waiting.append(dependency["pkg"])
    packages.update({id: known[id] for id in seen if known[id]["source"]})

texts = {}
print("AssetScan contains the following libraries.\n")
for package in sorted(packages.values(), key=lambda p: (p["name"], p["version"])):
    print(f"{package['name']} {package['version']}: {package['license'] or 'see below'}, {package['repository'] or ''}")
    folder = pathlib.Path(package["manifest_path"]).parent
    files = [f for f in sorted(folder.rglob("*")) if f.is_file() and any(n in f.name.lower() for n in NAMES) and f.suffix.lower() in ("", ".txt", ".md", ".mit", ".apache")]
    if not files:
        print(f"    by {', '.join(package['authors']) or 'its contributors'}; the license texts are below")
    for file in files:
        text = file.read_text("utf-8", "replace").strip()
        texts.setdefault(text, []).append(f"{package['name']} {package['version']} ({file.name})")
for text, users in texts.items():
    print("\n" + "=" * 78 + "\n" + "\n".join(users) + "\n" + "-" * 78 + "\n" + text)
