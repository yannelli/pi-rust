"""Checks that run before a submission reaches the queue."""

import json
import math
from typing import Any

from jobq.limits.window import SlidingWindowLimiter


class Rejected(Exception):
    """A request that must be answered with an error status."""

    def __init__(
        self,
        status: int,
        message: str,
        headers: dict[str, str] | None = None,
    ) -> None:
        super().__init__(message)
        self.status = status
        self.message = message
        self.headers = headers or {}


def client_key(headers: dict[str, str], remote_addr: str) -> str:
    """Identify the caller by its client header, falling back to its address."""
    declared = headers.get("x-client-id", "").strip()
    return f"client:{declared}" if declared else f"addr:{remote_addr}"


def enforce_body_size(body: bytes, max_bytes: int) -> None:
    if len(body) > max_bytes:
        raise Rejected(413, "request body too large")


def enforce_submit_rate(limiter: SlidingWindowLimiter, key: str) -> None:
    decision = limiter.try_acquire(key)
    if decision.allowed:
        return
    wait = max(1, math.ceil(decision.retry_after))
    raise Rejected(
        429,
        "submission rate limit exceeded",
        headers={"Retry-After": str(wait)},
    )


def parse_job(body: bytes) -> tuple[str, dict[str, Any]]:
    """Decode a submission into its job kind and payload."""
    try:
        document = json.loads(body)
    except (UnicodeDecodeError, json.JSONDecodeError):
        raise Rejected(400, "body is not valid JSON") from None
    if not isinstance(document, dict):
        raise Rejected(400, "body must be a JSON object")
    kind = document.get("kind")
    if not isinstance(kind, str) or not kind:
        raise Rejected(400, "field 'kind' is required")
    payload = document.get("payload", {})
    if not isinstance(payload, dict):
        raise Rejected(400, "field 'payload' must be an object")
    return kind, payload
