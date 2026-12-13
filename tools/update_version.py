"""Carry the app's version from package.json to the files that repeat it.

package.json's `version` is the one to change. This updates native/app/Cargo.toml, Cargo.lock,
package-lock.json, pyproject.toml and uv.lock. While the workspace includes the Tauri host,
it also updates that host's manifest and tauri.conf.json. The command regenerates
docs/spec/reference/config-keys.md, which lists it.
Every file is read and checked before any is written, so a file it cannot read or update stops
the run with none of them changed. A file that already holds the version is left as it is.
`npm run dev`, `npm run build` and `npm run release` run it first (docs/readme_build.md).
"""
import os
import json
import re
import subprocess
import sys
import tomllib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
# The first `version = "…"` line: [package]'s in Cargo.toml, [project]'s in pyproject.toml.
FIRST_VERSION_LINE = re.compile(r'(?m)^(version = ")[^"]+(")')
# A pre-release as package.json spells it (0.8.0-beta.1), and PEP 440's normal spelling of its
# kind, which uv.lock records (0.8.0b1).
PRE_RELEASE = re.compile(r'(?i)^([0-9]+(?:\.[0-9]+)*)[-._]?(alpha|a|beta|b|rc|c)[-._]?([0-9]+)$')
PRE_RELEASE_KINDS = {"alpha": "a", "a": "a", "beta": "b", "b": "b", "rc": "rc", "c": "rc"}


def read(path):
    with open(path, "r", encoding="utf-8") as f:
        return f.read()


def write_if_changed(path, text, updated):
    """Write updated to path when it differs from text, the file as read; say whether it did."""
    if updated == text:
        return False
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(updated)
    return True


def set_first_version(text, version):
    return FIRST_VERSION_LINE.sub(rf'\g<1>{version}\g<2>', text, count=1)


def set_locked_version(text, name, version):
    """Cargo.lock with the version of its entry for the workspace's package `name`."""
    entry = re.compile(rf'(?m)^(\[\[package\]\]\nname = "{re.escape(name)}"\nversion = ")[^"]+(")$')
    updated, found = entry.subn(rf'\g<1>{version}\g<2>', text)
    if found != 1:
        raise SystemExit(f'Cargo.lock has {found} entries for the package {name}; expected one')
    return updated


def json_file(path, change, indent):
    """(path, text, updated) for a JSON file, laid out as its tool writes it."""
    text = read(path)
    data = json.loads(text)
    change(data)
    return path, text, json.dumps(data, indent=indent, ensure_ascii=False) + "\n"


def tauri_conf_file(root, version):
    def change(conf):
        conf["version"] = version
    return json_file(os.path.join(root, "src-tauri", "tauri.conf.json"), change, 4)


def cargo_files(root, version, manifests):
    """Update each app manifest and its matching entry in Cargo.lock."""
    lock_path = os.path.join(root, "Cargo.lock")
    lock = read(lock_path)
    updated_lock = lock
    files = []
    for parts in manifests:
        manifest_path = os.path.join(root, *parts)
        manifest = read(manifest_path)
        updated_manifest = set_first_version(manifest, version)
        package = tomllib.loads(updated_manifest)["package"]
        if package["version"] != version:
            raise SystemExit(f"{manifest_path}: the first version line is not [package]'s")
        files.append((manifest_path, manifest, updated_manifest))
        updated_lock = set_locked_version(updated_lock, package["name"], version)
    files.append((lock_path, lock, updated_lock))
    return files


def package_lock_file(root, version):
    """package-lock.json repeats the root package's version at its top and under packages[""]."""
    def change(lock):
        lock["version"] = version
        lock["packages"][""]["version"] = version
    # npm's own layout: two spaces, and a newline at the end.
    return json_file(os.path.join(root, "package-lock.json"), change, 2)


def pyproject_file(root, version):
    path = os.path.join(root, "pyproject.toml")
    text = read(path)
    return path, text, set_first_version(text, version)


def version_files(root, version):
    """(path, text as read, text to write) for every file that repeats the version."""
    members = tomllib.loads(read(os.path.join(root, "Cargo.toml")))["workspace"]["members"]
    manifests = [("native", "app", "Cargo.toml")]
    files = []
    # A missing file of a declared member must still stop the update before any write.
    if "src-tauri" in members:
        manifests.append(("src-tauri", "Cargo.toml"))
        files.append(tauri_conf_file(root, version))
    return [*files, *cargo_files(root, version, manifests), package_lock_file(root, version),
            pyproject_file(root, version)]


def write_files(files):
    """Write the files whose text changed; return their paths."""
    return [path for path, text, updated in files if write_if_changed(path, text, updated)]


def python_version(version):
    """version as uv.lock records it: PEP 440's normal form of X.Y.Z and its alpha, beta and rc releases."""
    match = PRE_RELEASE.match(version)
    if not match:
        return version
    release, kind, number = match.groups()
    return f"{release}{PRE_RELEASE_KINDS[kind.lower()]}{int(number)}"


def uv_lock_is_behind(root, version):
    """Whether uv.lock lacks pyproject.toml's project at version.

    Read from uv.lock itself, not from whether this run wrote pyproject.toml: after a `uv lock`
    that failed, the next run finds pyproject.toml already updated and must still relock. A
    uv.lock that is missing or cannot be read as TOML is behind too, and is left to `uv lock`:
    it writes the file again or says why it cannot. It is not deleted, which would resolve every
    dependency anew.
    """
    with open(os.path.join(root, "pyproject.toml"), "rb") as f:
        name = tomllib.load(f)["project"]["name"]
    try:
        with open(os.path.join(root, "uv.lock"), "rb") as f:
            packages = tomllib.load(f).get("package", [])
    except (FileNotFoundError, UnicodeDecodeError, tomllib.TOMLDecodeError):
        return True
    wanted = python_version(version)
    return not any(package.get("name") == name and package.get("version") == wanted for package in packages)


def update_versions(root=ROOT):
    with open(os.path.join(root, "package.json"), "r", encoding="utf-8") as f:
        version = json.load(f)["version"]

    write_files(version_files(root, version))

    # uv.lock records pyproject.toml's version.
    if uv_lock_is_behind(root, version):
        subprocess.run(["uv", "lock"], cwd=root, check=True)

    # docs/spec/reference/config-keys.md lists VERSION, and CI checks the catalog is current.
    subprocess.run([sys.executable, os.path.join(root, "tools", "spec_catalog.py"), "--write"], cwd=root, check=True)

    print(f"updated to version {version}")


if __name__ == "__main__":
    update_versions()
