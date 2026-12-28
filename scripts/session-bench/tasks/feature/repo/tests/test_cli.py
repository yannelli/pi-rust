import io
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

from logsum.cli import main

LOG = """\
2026-03-01T08:00:00 INFO api Request served
2026-03-01T08:05:00 ERROR api Upstream timeout
this line is garbage
2026-03-02T09:00:00 WARN worker Queue is slow
"""


class CliTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.logfile = Path(directory.name) / "app.log"
        self.logfile.write_text(LOG, encoding="utf-8")

    def run_cli(self, *args):
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = main(list(args))
        return code, out.getvalue(), err.getvalue()

    def test_services_table(self):
        code, out, err = self.run_cli("services", str(self.logfile))
        self.assertEqual(code, 0)
        self.assertEqual(
            out.splitlines(),
            [
                "SERVICE  TOTAL  ERRORS",
                "api          2       1",
                "worker       1       0",
            ],
        )
        self.assertIn("skipped 1 malformed", err)

    def test_empty_result(self):
        code, out, _ = self.run_cli(
            "levels", str(self.logfile), "--since", "2027-01-01"
        )
        self.assertEqual((code, out), (0, "No matching entries.\n"))

    def test_missing_file(self):
        code, _, err = self.run_cli("levels", str(self.logfile) + ".missing")
        self.assertEqual(code, 1)
        self.assertIn("cannot read", err)


if __name__ == "__main__":
    unittest.main()
