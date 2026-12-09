"""Synthetic AAB fixtures for the Play gate (no Android build required)."""

import hashlib
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

SCRIPT = Path(__file__).with_name("check_play_dex.py")
METADATA_PATH = "BUNDLE-METADATA/com.android.tools/r8.json"
PASS_STATS = {
    "noOptimizationPercentage": 30.21,
    "noObfuscationPercentage": 29.93,
    "noShrinkingPercentage": 29.93,
}


class PlayDexGateTest(unittest.TestCase):
    def run_gate(self, size=10_000_000, stats=None, *, edit=None, split=False):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "fixture.aab"
            dex = b"a" * (size - 100)
            dex2 = b"b" * 100
            metadata = {
                "version": "9.5.29",
                "stats": PASS_STATS.copy() if stats is None else stats,
                "dexFiles": [
                    {
                        "checksum": hashlib.sha256(dex).hexdigest(),
                        "sizeInBytes": len(dex),
                    }
                ],
                "featureSplits": {"featureSplits": [{"dexFiles": []}]},
            }
            second = {
                "checksum": hashlib.sha256(dex2).hexdigest(),
                "sizeInBytes": len(dex2),
            }
            if split:
                metadata["featureSplits"]["featureSplits"][0]["dexFiles"].append(second)
            else:
                metadata["dexFiles"].append(second)
            if edit is not None:
                metadata = edit(metadata)
            with ZipFile(path, "w", compression=ZIP_DEFLATED) as bundle:
                bundle.writestr("base/dex/classes.dex", dex)
                bundle.writestr(
                    "feature/dex/classes.dex" if split else "base/dex/classes2.dex",
                    dex2,
                )
                # Neither native libraries nor embedded arbitrary DEX assets count.
                bundle.writestr("base/lib/arm64-v8a/libfixture.so", b"c" * 1000)
                bundle.writestr("base/assets/not-code.dex", b"d" * 1000)
                if metadata is not None:
                    bundle.writestr(METADATA_PATH, json.dumps(metadata))
            return subprocess.run(
                [sys.executable, "-I", str(SCRIPT), str(path)],
                capture_output=True,
                text=True,
                check=False,
            )

    def test_scores_and_uncompressed_multidex_size(self):
        result = self.run_gate()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("Uncompressed DEX: 10,000,000 bytes (2 files)", result.stdout)
        self.assertIn("Optimization: 69.79%", result.stdout)
        self.assertIn("Obfuscation: 70.07%", result.stdout)
        self.assertIn("Shrinking: 70.07%", result.stdout)

    def test_threshold_boundary_and_exact_minimum(self):
        exactly_minimum = dict.fromkeys(PASS_STATS, 75)
        result = self.run_gate(stats=exactly_minimum)
        self.assertEqual(result.returncode, 0, result.stderr)
        below_minimum = dict.fromkeys(PASS_STATS, 75.01)
        result = self.run_gate(9_999_999, below_minimum)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("Below local Play DEX threshold", result.stdout)
        result = self.run_gate(10_000_000, below_minimum)
        self.assertEqual(result.returncode, 1)
        self.assertIn("Play DEX score below 25%", result.stderr)

    def test_each_score_is_independent(self):
        for metric in PASS_STATS:
            with self.subTest(metric=metric):
                result = self.run_gate(stats=PASS_STATS | {metric: 100})
                self.assertEqual(result.returncode, 1)
                self.assertIn("Play DEX score below 25%", result.stderr)

    def test_feature_dex_contributes_to_threshold(self):
        result = self.run_gate(
            stats=PASS_STATS | {"noOptimizationPercentage": 99}, split=True
        )
        self.assertEqual(result.returncode, 1)
        self.assertIn("10,000,000 bytes (2 files)", result.stdout)
        self.assertIn("Play DEX score below 25%: Optimization", result.stderr)

    def test_missing_available_score_is_our_build_regression_not_play_failure(self):
        stats = PASS_STATS.copy()
        del stats["noOptimizationPercentage"]
        result = self.run_gate(stats=stats)
        self.assertEqual(result.returncode, 1)
        self.assertIn("Optimization: unavailable", result.stdout)
        self.assertIn("Obfuscation: 70.07%", result.stdout)
        self.assertIn("Crema expects all R8 scores", result.stderr)
        self.assertNotIn("Play DEX score below", result.stderr)
        # A low available score must still be reported even when one is missing.
        result = self.run_gate(stats=stats | {"noShrinkingPercentage": 90})
        self.assertEqual(result.returncode, 1)
        self.assertIn("Play DEX score below 25%: Shrinking", result.stderr)
        self.assertIn("Crema expects all R8 scores", result.stderr)

    def test_invalid_percentages_rejected(self):
        for invalid in (-1, 101, "50", True, float("nan"), float("inf")):
            with self.subTest(invalid=invalid):
                result = self.run_gate(
                    stats=PASS_STATS | {"noOptimizationPercentage": invalid}
                )
                self.assertEqual(result.returncode, 1)
                self.assertIn("invalid Optimization percentage", result.stderr)

    def test_missing_metadata_rejected_even_below_threshold(self):
        result = self.run_gate(1000, edit=lambda _: None)
        self.assertEqual(result.returncode, 1)
        self.assertIn("Crema expects exactly one R8 metadata file", result.stderr)

    def test_bad_metadata_and_legacy_r8_rejected(self):
        for edit in (
            lambda _: "not an object",
            lambda m: m | {"version": "8.10.1"},
            lambda m: m | {"stats": []},
            lambda m: m | {"dexFiles": []},
        ):
            with self.subTest(edit=edit):
                result = self.run_gate(edit=edit)
                self.assertEqual(result.returncode, 1)
                self.assertIn("invalid or missing AAB/R8 metadata", result.stderr)

    def test_stale_metadata_rejected(self):
        def edit(metadata):
            metadata["dexFiles"][0]["checksum"] = "0" * 64
            return metadata

        result = self.run_gate(edit=edit)
        self.assertEqual(result.returncode, 1)
        self.assertIn("R8 DEX checksums do not match", result.stderr)

    def test_missing_or_nonzip_artifact_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "bad.aab"
            for exists in (False, True):
                if exists:
                    path.write_text("not a zip")
                result = subprocess.run(
                    [sys.executable, "-I", str(SCRIPT), str(path)],
                    capture_output=True,
                    text=True,
                    check=False,
                )
                self.assertEqual(result.returncode, 1)
                self.assertIn("invalid or missing AAB/R8 metadata", result.stderr)


if __name__ == "__main__":
    unittest.main()
