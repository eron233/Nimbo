import subprocess
import unittest
from pathlib import Path
from unittest.mock import patch

from bench_desktop_script import fixture, sample_ms, summary


class BenchTest(unittest.TestCase):
    def test_workload_has_expected_bounds_and_last_state(self):
        for n, count in [(1, 61), (10, 79), (30, 119)]:
            script, expected = fixture(n)
            self.assertEqual(count, len(script.splitlines()))
            self.assertLessEqual(len(script), 8192)
            self.assertEqual(count + 1, len(expected.splitlines()))
            page = "documents" if n % 2 else "about"
            self.assertEqual(expected.splitlines()[-1], f"tabs={n} selected={n} id={n} address=nimbo://{page}")
        with self.assertRaises(ValueError):
            fixture(31)

    def test_counts_process_only_if_expected(self):
        script, expected = fixture(1)
        with patch("bench_desktop_script.subprocess.run", return_value=subprocess.CompletedProcess([], 0, expected.replace("\n", "\r\n").encode(), b"")), patch("bench_desktop_script.time.perf_counter_ns", side_effect=[10, 1_000_010]):
            self.assertEqual(sample_ms(Path("nimbo-lab"), script, expected), 1)
        for status, stdout, stderr in [(0, b"wrong", b""), (0, expected.encode(), b"warn"), (1, expected.encode(), b"")]:
            with patch("bench_desktop_script.subprocess.run", return_value=subprocess.CompletedProcess([], status, stdout, stderr)):
                with self.assertRaises(ValueError):
                    sample_ms(Path("nimbo-lab"), script, expected)
        with patch("bench_desktop_script.subprocess.run", side_effect=subprocess.TimeoutExpired("nimbo-lab", 5)):
            with self.assertRaises(subprocess.TimeoutExpired):
                sample_ms(Path("nimbo-lab"), script, expected)

    def test_report_excludes_p95_for_small_sample(self):
        self.assertNotIn("p95_ms", summary([1, 2, 3]))
        self.assertEqual(summary(list(range(1, 31)))["p95_ms"], 29)
        self.assertEqual(summary([1, 3, 2])["median_ms"], 2)
