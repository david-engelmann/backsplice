import subprocess
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
TRACE = REPO_ROOT / "fixtures" / "native-bug-suite" / "bug01_silent_nan" / "trace.json"


def test_pytest_backsplice_on_fail_plugin(tmp_path: Path) -> None:
    failing_test = tmp_path / "test_boom.py"
    failing_test.write_text(
        "def test_intentional_boom():\n    assert 1 == 2\n",
        encoding="utf-8",
    )
    out_dir = tmp_path / "artifacts"
    proc = subprocess.run(
        [
            sys.executable,
            "-m",
            "pytest",
            str(failing_test),
            "--backsplice-on-fail",
            "--backsplice-transcript",
            str(TRACE),
            "--backsplice-out",
            str(out_dir),
            "-q",
        ],
        capture_output=True,
        text=True,
    )
    assert proc.returncode == 1
    assert "backsplice causal provenance" in proc.stdout
    assert "302" in proc.stdout
    emitted = list(out_dir.glob("*.backsplice.json"))
    assert len(emitted) == 1
