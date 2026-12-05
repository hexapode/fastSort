"""Exercise evaluator invocation/cache behavior without claiming a Valgrind measurement."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

SCRIPT = Path(__file__).with_name("eval_callgrind.sh").resolve()
TARGET = "str_1m_10k"

class EvaluatorTests(unittest.TestCase):
    def run_eval(self, entries, instructions=100):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            bin_dir = root / "bin"
            bin_dir.mkdir()
            harness = root / "target/release/harness"
            harness.parent.mkdir(parents=True)
            harness.write_text('#!/bin/sh\nif [ "$1" = hash ]; then echo current; fi\n')
            harness.chmod(0o755)
            for name, body in {
                "setarch": "#!/bin/sh\nexit 1\n",
                "timeout": '#!/bin/sh\nshift 2\nexec "$@"\n',
                "valgrind": '''#!/usr/bin/env python3
import json,os,sys
from pathlib import Path
Path("invocation.json").write_text(json.dumps(sys.argv[1:]))
p=next(a.split("=",1)[1] for a in sys.argv if a.startswith("--callgrind-out-file="))
Path(p).write_text("events: Ir D1mr\\nsummary: "+os.environ["TEST_IR"]+" 2\\n")
''',
            }.items():
                path = bin_dir / name
                path.write_text(body)
                path.chmod(0o755)
            baseline = root / "baseline.json"
            baseline.write_text(json.dumps({"entries": entries}))
            env = dict(os.environ, PATH=str(bin_dir)+os.pathsep+os.environ["PATH"],
                       FASTSORT_ONLY_TARGETS=TARGET, FASTSORT_JOBS="1", TEST_IR=str(instructions))
            result = subprocess.run(["bash", str(SCRIPT), "42", "out.json", str(baseline)],
                                    cwd=root, env=env, capture_output=True, text=True)
            output = json.loads((root/"out.json").read_text()) if (root/"out.json").exists() else None
            args = json.loads((root/"invocation.json").read_text()) if (root/"invocation.json").exists() else None
            return result, output, args

    def test_legacy_is_remeasured_and_nested_helpers_are_not_selected(self):
        result, output, args = self.run_eval({TARGET: {"hash":"current", "score":1}})
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"--toggle-collect=fast_sort::algos::{TARGET}::sort_{TARGET}", args)
        self.assertNotIn("--toggle-collect=fast_sort::*", args)
        self.assertEqual(output["entries"][TARGET]["score"], 120)
        self.assertEqual(output["entries"][TARGET]["collection"], "entry_v1")

    def test_current_measurement_is_cached(self):
        result, output, args = self.run_eval({TARGET: {"hash":"current", "score":99, "collection":"entry_v1"}})
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIsNone(args)
        self.assertEqual(output["entries"][TARGET]["score"], 99)

    def test_partial_refresh_preserves_legacy_provenance(self):
        result, output, _ = self.run_eval({"int_1k_1k": {"hash":"old", "score":123}})
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(output["entries"]["int_1k_1k"]["collection"], "legacy")
        self.assertEqual(output["entries"]["int_1k_1k"]["score"], 123)

    def test_zero_collection_fails_without_publishing_score(self):
        result, output, _ = self.run_eval({}, instructions=0)
        self.assertNotEqual(result.returncode, 0)
        self.assertIsNone(output)
        self.assertIn("collected no instructions", result.stderr)

if __name__ == "__main__":
    unittest.main()
