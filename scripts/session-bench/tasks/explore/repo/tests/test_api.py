import json
import unittest

from jobq.api.routes import Application, Request
from jobq.settings import SettingsError, load_settings


class FakeClock:
    def __init__(self) -> None:
        self.now = 0.0

    def __call__(self) -> float:
        return self.now


def submission(client: str, kind: str = "echo") -> Request:
    body = json.dumps({"kind": kind, "payload": {"text": "hi"}}).encode()
    return Request("POST", "/jobs", headers={"x-client-id": client}, body=body)


class ApplicationTest(unittest.TestCase):
    def setUp(self) -> None:
        env = {
            "JOBQ_LIMITS_SUBMITS_PER_WINDOW": "2",
            "JOBQ_LIMITS_WINDOW_SECONDS": "10",
        }
        self.clock = FakeClock()
        self.app = Application(load_settings(env=env), clock=self.clock)

    def test_submitted_job_runs(self) -> None:
        job_id = self.app.handle(submission("a")).document["id"]
        self.assertTrue(self.app.worker.run_once())
        shown = self.app.handle(Request("GET", f"/jobs/{job_id}"))
        self.assertEqual(shown.document["state"], "done")

    def test_fast_client_is_refused_until_the_window_moves(self) -> None:
        for _ in range(2):
            self.assertEqual(self.app.handle(submission("a")).status, 202)
        refused = self.app.handle(submission("a"))
        self.assertEqual(refused.status, 429)
        self.assertEqual(refused.headers["Retry-After"], "10")
        self.assertEqual(self.app.handle(submission("b")).status, 202)
        self.clock.now = 10.0
        self.assertEqual(self.app.handle(submission("a")).status, 202)

    def test_unknown_kind_is_rejected(self) -> None:
        self.assertEqual(self.app.handle(submission("a", "nope")).status, 422)


class SettingsTest(unittest.TestCase):
    def test_non_positive_values_are_rejected(self) -> None:
        with self.assertRaises(SettingsError):
            load_settings(env={"JOBQ_QUEUE_MAX_DEPTH": "0"})


if __name__ == "__main__":
    unittest.main()
