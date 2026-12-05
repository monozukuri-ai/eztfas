"""Check a complete eztfas release bundle against the checkout."""

import argparse
import re
import subprocess
import tarfile
import tomllib
import zipfile
from email.parser import BytesParser
from pathlib import Path

from packaging.tags import parse_tag
from packaging.utils import parse_wheel_filename
from packaging.version import Version

ROOT = Path(__file__).resolve().parents[2]
LICENSES = {"LICENSE", "THIRD_PARTY_NOTICES.txt"}
PLATFORMS = {
    "linux-x86_64": r"manylinux_2_28_x86_64",
    "linux-arm64": r"manylinux_2_28_aarch64",
    "macos-x86_64": r"macosx_\d+_\d+_x86_64",
    "macos-arm64": r"macosx_\d+_\d+_arm64",
    "windows-x86_64": r"win_amd64",
    "windows-arm64": r"win_arm64",
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def check_members(members, required, optional=()):
    names = set(members)
    missing = required - names
    extra = names.difference(required, optional)
    require(len(names) == len(members), "duplicate archive member")
    require(
        not missing and not extra, f"missing {sorted(missing)}, extra {sorted(extra)}"
    )


def check_metadata(data, version):
    meta = BytesParser().parsebytes(data)
    require(
        meta["Name"] == "eztfas" and meta["Version"] == str(version), "package identity"
    )
    require(meta["License-Expression"] == "MIT", "expected MIT package metadata")
    require(
        set(meta.get_all("License-File", [])) == LICENSES, "license file declarations"
    )


def check_wheel(path, version, python_files):
    name, release, _, tags = parse_wheel_filename(path.name)
    require(name == "eztfas" and release == version, path.name)
    require(all((t.interpreter, t.abi) == ("cp310", "abi3") for t in tags), path.name)
    platforms = [
        platform
        for platform, pattern in PLATFORMS.items()
        if all(re.fullmatch(pattern, t.platform) for t in tags)
    ]
    require(len(platforms) == 1, f"unexpected platform in {path.name}")
    info = f"eztfas-{version}.dist-info/"
    with zipfile.ZipFile(path) as wheel:
        members = wheel.namelist()
        suffix = "pyd" if platforms[0].startswith("windows") else "so"
        native = {
            n
            for n in members
            if re.fullmatch(r"eztfas/_core(?:\.[\w-]+)*\." + suffix, n)
        }
        require(len(native) == 1, f"native extension in {path.name}: {native}")
        required = (
            python_files | native | {info + n for n in ("METADATA", "WHEEL", "RECORD")}
        )
        check_members(members, required | {info + "licenses/" + n for n in LICENSES})
        check_metadata(wheel.read(info + "METADATA"), version)
        wheel_info = BytesParser().parsebytes(wheel.read(info + "WHEEL"))
        declared = {
            t for field in wheel_info.get_all("Tag", []) for t in parse_tag(field)
        }
        require(declared == tags, f"filename and WHEEL tags differ in {path.name}")
        for filename in LICENSES:
            require(
                wheel.read(info + "licenses/" + filename)
                == (ROOT / filename).read_bytes(),
                filename,
            )
    return platforms[0]


def check_tar(path, prefix, required, optional, version, crate=False):
    with tarfile.open(path) as archive:
        members = []
        for member in archive:
            if member.isdir():
                continue
            require(
                member.isfile() and member.name.startswith(prefix + "/"), member.name
            )
            members.append(member.name[len(prefix) + 1 :])
        check_members(members, required, optional)
        for filename in LICENSES:
            data = archive.extractfile(f"{prefix}/{filename}").read()
            require(data == (ROOT / filename).read_bytes(), f"{path.name}: {filename}")
        if crate:
            manifest = tomllib.load(archive.extractfile(prefix + "/Cargo.toml"))[
                "package"
            ]
            require(
                (manifest["name"], manifest["version"], manifest["license"])
                == ("eztfas-core", version, "MIT"),
                "crate identity or license",
            )
        else:
            check_metadata(
                archive.extractfile(prefix + "/PKG-INFO").read(), Version(version)
            )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    directory = parser.parse_args().directory
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"][
        "version"
    ]
    py_version = Version(version)
    tracked = (
        subprocess.check_output(["git", "ls-files", "-z"], cwd=ROOT)
        .decode()
        .split("\0")
    )
    sources = {
        p for p in tracked if p.startswith(("crates/", "src/eztfas/", "tests/python/"))
    }
    core = {
        p.removeprefix("crates/eztfas-core/")
        for p in sources
        if p.startswith("crates/eztfas-core/")
    }
    crate = f"eztfas-core-{version}"
    sdist = f"eztfas-{py_version}"
    check_tar(
        directory / (crate + ".crate"),
        crate,
        core | {"Cargo.toml.orig", "Cargo.lock", "README.md"},
        {".cargo_vcs_info.json"},
        version,
        crate=True,
    )
    check_tar(
        directory / (sdist + ".tar.gz"),
        sdist,
        sources
        | LICENSES
        | {
            "Cargo.toml",
            "Cargo.lock",
            "README.md",
            "PKG-INFO",
            "pyproject.toml",
            "crates/eztfas-core/README.md",
        },
        set(),
        version,
    )
    python_files = {
        p.removeprefix("src/") for p in sources if p.startswith("src/eztfas/")
    }
    wheels = sorted(directory.glob("*.whl"))
    platforms = [check_wheel(w, py_version, python_files) for w in wheels]
    check_members(platforms, set(PLATFORMS))
    check_members(
        [p.name for p in directory.iterdir()],
        {w.name for w in wheels} | {sdist + ".tar.gz", crate + ".crate"},
    )


if __name__ == "__main__":
    main()
