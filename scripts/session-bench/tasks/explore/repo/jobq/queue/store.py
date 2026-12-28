"""Thread-safe in-memory job store with a FIFO of pending work."""

import itertools
import threading
from collections import deque
from dataclasses import dataclass
from typing import Any


class QueueFull(Exception):
    """Raised when the pending queue has reached its configured depth."""


@dataclass
class Job:
    id: int
    kind: str
    payload: dict[str, Any]
    owner: str
    state: str = "pending"
    attempts: int = 0
    result: Any = None
    error: str | None = None


class JobStore:
    def __init__(self, max_depth: int) -> None:
        self.max_depth = max_depth
        self._jobs: dict[int, Job] = {}
        self._pending: deque[int] = deque()
        self._ids = itertools.count(1)
        self._ready = threading.Condition()

    def add(self, kind: str, payload: dict[str, Any], owner: str) -> Job:
        with self._ready:
            if len(self._pending) >= self.max_depth:
                raise QueueFull
            job = Job(id=next(self._ids), kind=kind, payload=payload, owner=owner)
            self._jobs[job.id] = job
            self._pending.append(job.id)
            self._ready.notify()
            return job

    def get(self, job_id: int) -> Job | None:
        with self._ready:
            return self._jobs.get(job_id)

    def depth(self) -> int:
        with self._ready:
            return len(self._pending)

    def claim(self, timeout: float | None = 0) -> Job | None:
        """Take the oldest pending job, waiting up to ``timeout`` seconds."""
        with self._ready:
            if not self._ready.wait_for(lambda: bool(self._pending), timeout):
                return None
            job = self._jobs[self._pending.popleft()]
            job.state = "running"
            job.attempts += 1
            return job

    def requeue(self, job: Job) -> None:
        # Retries skip the depth check: the job was already admitted once.
        with self._ready:
            job.state = "pending"
            self._pending.append(job.id)
            self._ready.notify()
