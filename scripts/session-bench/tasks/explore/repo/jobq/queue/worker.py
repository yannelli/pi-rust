"""Run queued jobs through their registered handlers."""

import logging
import threading
from collections.abc import Callable
from typing import Any

from jobq.queue.store import Job, JobStore

log = logging.getLogger("jobq.worker")

JobHandler = Callable[[dict[str, Any]], Any]


def echo(payload: dict[str, Any]) -> Any:
    return payload


def total(payload: dict[str, Any]) -> float:
    return sum(payload["values"])


class Worker:
    def __init__(self, store: JobStore, max_attempts: int) -> None:
        self.store = store
        self.max_attempts = max_attempts
        self._handlers: dict[str, JobHandler] = {"echo": echo, "total": total}

    def register(self, kind: str, handler: JobHandler) -> None:
        self._handlers[kind] = handler

    def supports(self, kind: str) -> bool:
        return kind in self._handlers

    def run_once(self, timeout: float | None = 0) -> bool:
        """Process one job if there is one and report whether it did."""
        job = self.store.claim(timeout)
        if job is None:
            return False
        self._execute(job)
        return True

    def run_forever(self, stop: threading.Event) -> None:
        while not stop.is_set():
            self.run_once(timeout=0.5)

    def _execute(self, job: Job) -> None:
        try:
            job.result = self._handlers[job.kind](job.payload)
        except Exception as error:
            job.error = f"{type(error).__name__}: {error}"
            if job.attempts < self.max_attempts:
                log.warning("job %s failed, retrying: %s", job.id, job.error)
                self.store.requeue(job)
            else:
                log.error("job %s gave up: %s", job.id, job.error)
                job.state = "failed"
        else:
            job.error = None
            job.state = "done"
