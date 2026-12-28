import unittest
from datetime import date

from logsum.parser import parse_line
from logsum.stats import (
    ServiceSummary,
    count_levels,
    filter_entries,
    summarize_services,
    top_messages,
)

LINES = [
    "2026-03-01T08:00:00 INFO api Request served",
    "2026-03-01T08:05:00 ERROR api Upstream timeout",
    "2026-03-02T09:00:00 WARN worker Queue is slow",
    "2026-03-02T09:10:00 INFO worker Request served",
    "2026-03-03T10:00:00 CRITICAL db Disk full",
]
ENTRIES = [parse_line(line) for line in LINES]


class ParserTests(unittest.TestCase):
    def test_parses_fields(self):
        entry = ENTRIES[1]
        self.assertEqual(
            (entry.level, entry.service, entry.message),
            ("ERROR", "api", "Upstream timeout"),
        )

    def test_rejects_malformed_lines(self):
        self.assertIsNone(parse_line("not a log line"))
        self.assertIsNone(parse_line("yesterday INFO api Request served"))
        self.assertIsNone(parse_line("2026-03-01T08:00:00 LOUD api Hello"))


class StatsTests(unittest.TestCase):
    def test_filter_by_level_and_date(self):
        kept = filter_entries(ENTRIES, min_level="WARN", since=date(2026, 3, 2))
        self.assertEqual([entry.service for entry in kept], ["worker", "db"])

    def test_count_levels_in_severity_order(self):
        self.assertEqual(
            count_levels(ENTRIES),
            [("INFO", 2), ("WARN", 1), ("ERROR", 1), ("CRITICAL", 1)],
        )

    def test_services_ordered_by_errors_then_total(self):
        self.assertEqual(
            summarize_services(ENTRIES),
            [
                ServiceSummary("api", 2, 1),
                ServiceSummary("db", 1, 1),
                ServiceSummary("worker", 2, 0),
            ],
        )

    def test_top_messages(self):
        self.assertEqual(top_messages(ENTRIES)[0], ("Request served", 2))


if __name__ == "__main__":
    unittest.main()
