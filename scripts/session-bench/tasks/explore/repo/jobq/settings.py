"""Layered settings: built-in defaults, then an INI file, then environment."""

import configparser
import os
from collections.abc import Mapping
from dataclasses import dataclass
from pathlib import Path

DEFAULTS: dict[str, dict[str, str]] = {
    "server": {
        "host": "127.0.0.1",
        "port": "8080",
    },
    "limits": {
        "submits_per_window": "30",
        "window_seconds": "60",
        "max_body_bytes": "16384",
    },
    "queue": {
        "max_depth": "1000",
        "max_attempts": "3",
    },
}

ENV_PREFIX = "JOBQ_"


class SettingsError(ValueError):
    """Raised when a configured value cannot be used."""


@dataclass(frozen=True)
class Settings:
    host: str
    port: int
    submits_per_window: int
    window_seconds: int
    max_body_bytes: int
    max_depth: int
    max_attempts: int


def load_settings(
    path: Path | None = None,
    env: Mapping[str, str] | None = None,
) -> Settings:
    """Merge every settings source and return typed values."""
    parser = configparser.ConfigParser()
    parser.read_dict(DEFAULTS)
    if path is not None:
        with path.open(encoding="utf-8") as handle:
            parser.read_file(handle)
    _apply_env(parser, os.environ if env is None else env)

    return Settings(
        host=parser.get("server", "host"),
        port=_positive_int(parser, "server", "port"),
        submits_per_window=_positive_int(parser, "limits", "submits_per_window"),
        window_seconds=_positive_int(parser, "limits", "window_seconds"),
        max_body_bytes=_positive_int(parser, "limits", "max_body_bytes"),
        max_depth=_positive_int(parser, "queue", "max_depth"),
        max_attempts=_positive_int(parser, "queue", "max_attempts"),
    )


def _apply_env(parser: configparser.ConfigParser, env: Mapping[str, str]) -> None:
    for section, values in DEFAULTS.items():
        for key in values:
            name = f"{ENV_PREFIX}{section}_{key}".upper()
            if name in env:
                parser.set(section, key, env[name])


def _positive_int(parser: configparser.ConfigParser, section: str, key: str) -> int:
    raw = parser.get(section, key)
    try:
        value = int(raw)
    except ValueError:
        raise SettingsError(f"[{section}] {key} must be an integer, got {raw!r}") from None
    if value <= 0:
        raise SettingsError(f"[{section}] {key} must be positive, got {value}")
    return value
