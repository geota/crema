"""Check the built Play AAB's DEX optimization, without another build or upload."""

import argparse
import hashlib
import json
import re
import sys
from collections import Counter
from pathlib import Path
from zipfile import BadZipFile, ZipFile, ZipInfo

DEX_MIN_BYTES = 10_000_000
MIN_SCORE = 25
R8_METADATA = "BUNDLE-METADATA/com.android.tools/r8.json"
DEX_ENTRY = re.compile(r"[^/]+/dex/[^/]+\.dex")
METRICS = {
    "Optimization": "noOptimizationPercentage",
    "Obfuscation": "noObfuscationPercentage",
    "Shrinking": "noShrinkingPercentage",
}


def verify_dex(bundle: ZipFile, metadata: dict, dex_entries: list[ZipInfo]) -> None:
    # R8 metadata contains SHA-256 checksums of the entire DEX files, not
    # the checksums in their DEX headers. Include every module, even splits.
    expected = Counter()
    groups = [metadata["dexFiles"]]
    splits = metadata.get("featureSplits")
    if splits is not None:
        groups.extend(split["dexFiles"] for split in splits["featureSplits"])
    for group in groups:
        for dex in group:
            expected[dex["checksum"]] += 1
    actual = Counter(
        hashlib.sha256(bundle.read(entry)).hexdigest() for entry in dex_entries
    )
    if actual != expected:
        raise ValueError("R8 DEX checksums do not match the AAB's DEX entries")


def scores_from_metadata(metadata: dict) -> dict[str, float | None]:
    # Play ignores stats from some older R8 versions (counter overflow).
    # Crema uses AGP 9+, not the older or alternate-optimizer fallback paths.
    version = re.fullmatch(r"(\d+)\.\d+\.\d+(?:-[\w.-]+)?", metadata["version"])
    if version is None or int(version[1]) < 9:
        raise ValueError("expected metadata from R8 9 or newer")
    stats = metadata.get("stats")
    if stats is None:
        stats = {}
    if not isinstance(stats, dict):
        raise TypeError("R8 stats must be an object")
    scores = {}
    for name, field in METRICS.items():
        value = stats.get(field)
        if value is None:
            scores[name] = None
        elif type(value) not in (int, float) or not 0 <= value <= 100:
            raise ValueError(f"invalid {name} percentage in R8 stats")
        else:
            # R8 reports percentages where optimization is NOT allowed.
            scores[name] = 100 - value
    return scores


def check(path: Path) -> bool:
    with ZipFile(path) as bundle:
        entries = bundle.infolist()
        dex_entries = [
            entry for entry in entries if DEX_ENTRY.fullmatch(entry.filename)
        ]
        dex_size = sum(entry.file_size for entry in dex_entries)
        print(f"Uncompressed DEX: {dex_size:,} bytes ({len(dex_entries)} files)")
        if dex_size == 0:
            raise ValueError("no DEX code found in AAB")
        if len({entry.filename for entry in dex_entries}) != len(dex_entries):
            raise ValueError("duplicate DEX entries in AAB")
        if sum(entry.filename == R8_METADATA for entry in entries) != 1:
            raise ValueError(
                "Crema expects exactly one R8 metadata file in its AAB (AGP 9+)"
            )
        metadata = json.loads(bundle.read(R8_METADATA))
        verify_dex(bundle, metadata, dex_entries)
        scores = scores_from_metadata(metadata)

    for name, score in scores.items():
        print(f"{name}: {'unavailable' if score is None else f'{score:.2f}%'}")

    # Google's policy covers apps above 10 MB; use >= 10 decimal MB locally.
    # Play evaluates only the available metrics. Missing scores are separately
    # a Crema build regression: our current R8 should generate all three.
    low = [
        name
        for name, score in scores.items()
        if score is not None and score < MIN_SCORE
    ]
    missing = [name for name, score in scores.items() if score is None]
    policy_ok = dex_size < DEX_MIN_BYTES or not low
    if not policy_ok:
        print(
            f"FAIL: Play DEX score below {MIN_SCORE}%: {', '.join(low)}",
            file=sys.stderr,
        )
    elif dex_size < DEX_MIN_BYTES:
        print(f"Below local Play DEX threshold ({DEX_MIN_BYTES:,} bytes)")
    else:
        print(f"All available DEX scores meet the {MIN_SCORE}% minimum")
    if missing:
        print(
            f"FAIL: Crema expects all R8 scores; unavailable: {', '.join(missing)}",
            file=sys.stderr,
        )
    return policy_ok and not missing


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("aab", type=Path)
    args = parser.parse_args()
    try:
        return 0 if check(args.aab) else 1
    except (OSError, BadZipFile, ValueError, KeyError, TypeError) as exc:
        print(f"FAIL: invalid or missing AAB/R8 metadata: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
