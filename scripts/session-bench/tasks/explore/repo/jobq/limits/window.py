"""Per-key sliding window log limiter."""

import threading
from collections import deque
from collections.abc import Callable
from dataclasses import dataclass


@dataclass(frozen=True)
class Decision:
    allowed: bool
    remaining: int
    retry_after: float = 0.0


class SlidingWindowLimiter:
    """Allow at most ``limit`` acquisitions per key in any ``window`` seconds."""

    def __init__(
        self,
        clock: Callable[[], float],
        limit: int = 100,
        window: float = 1.0,
    ) -> None:
        self.limit = limit
        self.window = window
        self._clock = clock
        self._hits: dict[str, deque[float]] = {}
        self._lock = threading.Lock()

    def try_acquire(self, key: str) -> Decision:
        """Record a hit for ``key`` if it still has room in the window."""
        with self._lock:
            now = self._clock()
            hits = self._hits.setdefault(key, deque())
            self._expire(hits, now)
            if len(hits) >= self.limit:
                # Refused calls are not recorded, so waiting always frees a slot.
                return Decision(False, 0, hits[0] + self.window - now)
            hits.append(now)
            return Decision(True, self.limit - len(hits))

    def forget_idle(self) -> int:
        """Drop keys with no hits left in the window and return how many."""
        with self._lock:
            now = self._clock()
            for hits in self._hits.values():
                self._expire(hits, now)
            idle = [key for key, hits in self._hits.items() if not hits]
            for key in idle:
                del self._hits[key]
            return len(idle)

    def _expire(self, hits: deque[float], now: float) -> None:
        while hits and now - hits[0] >= self.window:
            hits.popleft()
