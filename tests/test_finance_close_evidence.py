import hashlib
import unittest
from datetime import date
from decimal import Decimal

from plugins.finance.historical_close_snapshot import HistoricalCloseError, admit_adjusted_close_csv


class CloseEvidenceTests(unittest.TestCase):
    def admit(self, raw, **overrides):
        args = dict(raw=raw, expected_sha256=hashlib.sha256(raw).hexdigest(),
                    instruments=frozenset({"ALPHA", "BETA"}),
                    start_date=date(2000, 1, 3), end_date=date(2000, 1, 5))
        args.update(overrides)
        return admit_adjusted_close_csv(**args)

    def test_explicit_absence_does_not_become_zero(self):
        raw = b"Date,ALPHA,BETA\n2000-01-03,1.01,2.02\n2000-01-04,,\n2000-01-05,3.03,4.04\n"
        result = self.admit(raw)
        self.assertEqual(result.no_quote_dates, ("2000-01-04",))
        self.assertEqual(len(result.observations), 2)
        self.assertEqual(result.observations[0].prices, {"ALPHA": Decimal("1.01"), "BETA": Decimal("2.02")})
        self.assertEqual(result.last_source_row, "2000-01-05")
        self.assertEqual(result.source_sha256, hashlib.sha256(raw).hexdigest())

    def test_rejects_mismatch_digest(self):
        with self.assertRaises(HistoricalCloseError):
            self.admit(b"Date,ALPHA,BETA\n2000-01-03,1,2\n2000-01-05,3,4\n", expected_sha256="0"*64)

    def test_rejects_partial_and_malformed_absence(self):
        for row in (b"2000-01-04,,2", b"2000-01-04,", b"2000-01-04,,,", b"2000-01-04,0,0"):
            with self.subTest(row=row), self.assertRaises(HistoricalCloseError):
                self.admit(b"Date,ALPHA,BETA\n2000-01-03,1,2\n"+row+b"\n2000-01-05,3,4\n")

    def test_rejects_nonfinite_nonpositive_and_nonnumeric(self):
        for value in (b"NaN", b"Infinity", b"-1", b"0", b"bad"):
            with self.subTest(value=value), self.assertRaises(HistoricalCloseError):
                self.admit(b"Date,ALPHA,BETA\n2000-01-03,"+value+b",2\n2000-01-05,3,4\n")

    def test_rejects_duplicate_and_reverse_dates(self):
        for date_value in (b"2000-01-03", b"2000-01-02"):
            with self.subTest(date=date_value), self.assertRaises(HistoricalCloseError):
                self.admit(b"Date,ALPHA,BETA\n2000-01-03,1,2\n"+date_value+b",1,2\n2000-01-05,3,4\n")

    def test_missing_required_endpoints_are_not_fresh_closes(self):
        for raw in (b"Date,ALPHA,BETA\n2000-01-03,1,2\n2000-01-04,3,4\n", b"Date,ALPHA,BETA\n2000-01-03,,\n2000-01-04,1,2\n2000-01-05,3,4\n"):
            with self.subTest(raw=raw), self.assertRaises(HistoricalCloseError):
                self.admit(raw)
