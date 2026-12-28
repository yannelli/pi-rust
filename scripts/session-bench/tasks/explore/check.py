"""Exit 0 only when the workdir is identical to the original project."""

import hashlib
import sys
from pathlib import Path

EXPECTED: dict[str, str] = {
    "README.md": "0650d08bb9606c30bf708386249ff5f7afc1d012af9f3690fa816bf1bd34d956",
    "jobq/__init__.py": "866aa1c071da0eb6d8e9079ccb306ee6dfe58cb801c5ff5ceae994e5dfd68447",
    "jobq/__main__.py": "16723e617c8ecfaf3cb2e8865d0283dcaf0967578f1c8d60dac98563ab637e1a",
    "jobq/api/__init__.py": "b5a0ca6da2313a0cb9e022852fe6fb3fed6a13eadffb27371399044f7c16ac23",
    "jobq/api/guards.py": "b9beb673468e0e70de9ec4c9a45fa9df6741357b928bdf4072b4c6c44e0cb784",
    "jobq/api/routes.py": "cd43e152e2c68e16ca197e74d26fa8c01ce21b3a6e9016e0afbd00a20923bd2f",
    "jobq/limits/__init__.py": "18bb1cd27ffd910e4cb452d6e236d2aa941f1faef0a75a0cd2ac9094da646446",
    "jobq/limits/window.py": "91c4c50545aaade608c7300ed2bbe414cb051ddb428f5e0335c0931cea52d8d5",
    "jobq/queue/__init__.py": "25765d256d300b9eb4f1fd83865ddf3ff8bf2be3163cbb4ef45d87d7512b43ca",
    "jobq/queue/store.py": "0a51bc4b870982a66cc04a5c6184159d785387ab351f76177d7f888367d357b6",
    "jobq/queue/worker.py": "24379aba903dd1f1a94ff6e647e05513076d30e5c9c716fc5547169c4a8cf0b4",
    "jobq/settings.py": "34eff2a285d07b8b795ece94146946b5076f2321d538b7640f3361b263b0a0c3",
    "jobq.example.ini": "26bddf3ae86f79f71179db7ccdbd2ec2ba1bc9e9856b33e23ba8d5c1eecd9390",
    "tests/test_api.py": "ec76fcb39b28d9d770e9e569689b9a8a77d4db223885d41b1e75a02f813b8c65",
}


def find_difference(workdir: Path) -> str | None:
    """Return the first way the workdir differs from the original, if any."""
    if not workdir.is_dir():
        return f"not a directory: {workdir}"
    found: dict[str, Path] = {}
    for path in workdir.rglob("*"):
        relative = path.relative_to(workdir)
        if "__pycache__" in relative.parts or path.suffix == ".pyc":
            continue
        if path.is_symlink() or not path.is_dir():
            found[relative.as_posix()] = path
    for name in sorted(found.keys() - EXPECTED.keys()):
        return f"file added: {name}"
    for name in sorted(EXPECTED.keys() - found.keys()):
        return f"file removed: {name}"
    for name, digest in EXPECTED.items():
        path = found[name]
        if path.is_symlink() or not path.is_file():
            return f"file replaced: {name}"
        if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
            return f"file changed: {name}"
    return None


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: check.py <workdir>")
        return 1
    reason = find_difference(Path(sys.argv[1]))
    if reason:
        print(reason)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
