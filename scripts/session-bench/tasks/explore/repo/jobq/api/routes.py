"""Transport-independent request routing."""

import json
import time
from collections.abc import Callable
from dataclasses import dataclass, field
from typing import Any

from jobq.api import guards
from jobq.limits.window import SlidingWindowLimiter
from jobq.queue.store import JobStore, QueueFull
from jobq.queue.worker import Worker
from jobq.settings import Settings


@dataclass
class Request:
    method: str
    path: str
    headers: dict[str, str] = field(default_factory=dict)
    body: bytes = b""
    remote_addr: str = "127.0.0.1"


@dataclass
class Response:
    status: int
    document: dict[str, Any]
    headers: dict[str, str] = field(default_factory=dict)

    def encode(self) -> bytes:
        return json.dumps(self.document).encode("utf-8")


class Application:
    """Wires settings, limiter, store and worker together."""

    def __init__(
        self,
        settings: Settings,
        clock: Callable[[], float] = time.monotonic,
    ) -> None:
        self.settings = settings
        self.limiter = SlidingWindowLimiter(
            limit=settings.submits_per_window,
            window=settings.window_seconds,
            clock=clock,
        )
        self.store = JobStore(max_depth=settings.max_depth)
        self.worker = Worker(self.store, max_attempts=settings.max_attempts)

    def handle(self, request: Request) -> Response:
        try:
            return self._route(request)
        except guards.Rejected as error:
            return Response(error.status, {"error": error.message}, error.headers)

    def _route(self, request: Request) -> Response:
        if request.path == "/health" and request.method == "GET":
            return Response(200, {"ok": True, "depth": self.store.depth()})
        if request.path == "/jobs" and request.method == "POST":
            return self._submit(request)
        if request.path.startswith("/jobs/") and request.method == "GET":
            return self._show(request.path.removeprefix("/jobs/"))
        raise guards.Rejected(404, "not found")

    def _submit(self, request: Request) -> Response:
        key = guards.client_key(request.headers, request.remote_addr)
        guards.enforce_body_size(request.body, self.settings.max_body_bytes)
        guards.enforce_submit_rate(self.limiter, key)
        kind, payload = guards.parse_job(request.body)
        if not self.worker.supports(kind):
            raise guards.Rejected(422, f"unknown job kind: {kind}")
        try:
            job = self.store.add(kind, payload, owner=key)
        except QueueFull:
            raise guards.Rejected(503, "queue is full") from None
        return Response(202, {"id": job.id, "state": job.state})

    def _show(self, raw_id: str) -> Response:
        job = self.store.get(int(raw_id)) if raw_id.isdecimal() else None
        if job is None:
            raise guards.Rejected(404, "no such job")
        return Response(
            200,
            {
                "id": job.id,
                "kind": job.kind,
                "state": job.state,
                "attempts": job.attempts,
                "result": job.result,
                "error": job.error,
            },
        )
