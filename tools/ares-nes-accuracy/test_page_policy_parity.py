"""Parity between the browser arbitration policy and the Python audit.

The compatibility page decides which rows show an effective 100% with
`compatibility/accuracy-policy.js`. The audit decides the same thing in
`build_shortfall.py`. This test loads both against the real ares ledger and
requires them to agree on every row.

Node is required to exercise the page module; the test skips cleanly when it
is not on PATH.
"""

import json
import os
import shutil
import subprocess
import sys
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
POLICY = os.path.join(ROOT, 'compatibility', 'accuracy-policy.js')
LEDGER = os.path.join(ROOT, 'compatibility', 'accuracy-ares.jsonl')

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import build_shortfall  # noqa: E402 - imported after sys.path is extended


def run_node(script, *args):
    """Run a Node script and return its parsed JSON stdout."""
    node = shutil.which('node')
    result = subprocess.run(
        [node, '-e', script, *args],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    if result.returncode != 0:
        raise AssertionError(
            f'node exited {result.returncode}: {result.stderr.strip()}'
        )
    return json.loads(result.stdout)


ARBITRATION_SCRIPT = r"""
const fs = require("fs");
const policy = require(process.argv[1]);
const lines = fs.readFileSync(process.argv[2], "utf8").split("\n");
const out = [];
for (const line of lines) {
  if (!line.trim()) continue;
  const record = JSON.parse(line);
  const result = policy.arbitrated(record);
  out.push({
    sha256: record.sha256,
    title: record.title,
    source: result ? result.source : null,
    score: result ? result.score : null,
  });
}
process.stdout.write(JSON.stringify(out));
"""

EDGE_CASE_SCRIPT = r"""
const policy = require(process.argv[1]);
const cases = [
  { name: "no-arbitration", record: {}, raw: 93.65 },
  { name: "null-record", record: null, raw: 93.65 },
  { name: "string-arbitration", record: { status: "ok", arbitration: "unko-wins" }, raw: 93.65 },
  { name: "arbitration-without-verdict", record: { status: "ok", arbitration: {} }, raw: 93.65 },
  { name: "boolean-engines", record: { status: "ok", arbitration: { verdict: "unko-wins", mesen: true, fceux: true } }, raw: 93.65 },
  { name: "nan-engine", record: { status: "ok", arbitration: { verdict: "unko-wins", mesen: NaN, fceux: 100 } }, raw: 93.65 },
  { name: "status-error", record: { status: "error", arbitration: { verdict: "ares-outlier", ares: 98 } }, raw: 93.65 },
  { name: "ares-outlier", record: { status: "ok", arbitration: { verdict: "ares-outlier", ares: 99.5 } }, raw: 93.65 },
  { name: "unko-wins-confirmed", record: { status: "ok", arbitration: { verdict: "unko-wins", ares: 100, mesen: 99.9 } }, raw: 93.65 },
  { name: "unko-wins-one-confirmation", record: { status: "ok", arbitration: { verdict: "unko-wins", ares: 100, fceux: "100" } }, raw: 93.65 },
  { name: "unko-wins-below-bar", record: { status: "ok", arbitration: { verdict: "unko-wins", mesen: 99.89, fceux: 99.899 } }, raw: 93.65 },
  { name: "unko-wins-nestopia", record: { status: "ok", arbitration: { verdict: "unko-wins", mednafen: 100, nestopia: 100 } }, raw: 93.65 },
];
const out = cases.map(({ name, record, raw }) => {
  const result = policy.arbitrated(record);
  return { name: name, effective: policy.effectiveScore(record, raw), arbitrated: result };
});
process.stdout.write(JSON.stringify(out));
"""


@unittest.skipUnless(shutil.which('node'), 'node is not on PATH')
class PagePolicyParityTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with open(LEDGER, encoding='utf-8') as handle:
            cls.rows = [json.loads(line) for line in handle if line.strip()]
        cls.results = run_node(ARBITRATION_SCRIPT, POLICY, LEDGER)

    def test_node_sees_every_row(self):
        self.assertEqual(len(self.results), len(self.rows))
        self.assertEqual(len(self.rows), 7101)

    def test_arbitrated_matches_build_shortfall(self):
        under_confirmed = []
        for record, result in zip(self.rows, self.results):
            expected_source = build_shortfall.score_source(record)
            expected = expected_source != 'ares'
            self.assertEqual(
                result['source'] is not None,
                expected,
                f"arbitration disagreement for {record['title']}",
            )
            if expected:
                self.assertEqual(result['score'], 100.0, record['title'])
                self.assertEqual(
                    result['source'], expected_source.split(':', 1)[1], record['title']
                )
            else:
                self.assertIsNone(result['score'], record['title'])
                if build_shortfall.arbitration_verdict(record) == 'unko-wins':
                    under_confirmed.append(record['title'])
        # The fifth engine (2026-12-07) makes every unko-wins row qualify.
        self.assertEqual(under_confirmed, [])

    def test_exact_counts(self):
        sources = [result['source'] for result in self.results]
        self.assertEqual(sources.count('ares-outlier'), 88)
        # 27 -> 30 when the emphasis-aware Mesen/FCEUX captures moved Kick Off
        # (two SKUs, one SHA-256) and Felix the Cat to unko-wins (2026-12-07).
        self.assertEqual(sources.count('unko-wins'), 31)
        arbitrated = [result for result in self.results if result['source'] is not None]
        self.assertEqual(len(arbitrated), 119)
        self.assertEqual(len({result['sha256'] for result in arbitrated}), 117)

    def test_named_rows(self):
        by_title = {result['title']: result for result in self.results}
        thexder = by_title['Thexder (Japan)']
        thexder_en = by_title['Thexder (Japan) (En)']
        self.assertEqual(thexder['source'], 'unko-wins')
        self.assertEqual(thexder_en['source'], 'unko-wins')
        self.assertEqual(thexder['score'], 100.0)
        self.assertEqual(thexder_en['score'], 100.0)
        self.assertEqual(thexder['sha256'], thexder_en['sha256'])
        side_pocket = by_title['Side Pocket (Europe)']
        self.assertIsNone(side_pocket['source'])
        self.assertIsNone(side_pocket['score'])

    def test_effective_score_edge_cases(self):
        cases = {case['name']: case for case in run_node(EDGE_CASE_SCRIPT, POLICY)}

        for name in ('no-arbitration', 'null-record', 'string-arbitration',
                     'arbitration-without-verdict', 'boolean-engines',
                     'nan-engine', 'status-error', 'unko-wins-one-confirmation',
                     'unko-wins-below-bar'):
            self.assertEqual(cases[name]['effective'], 93.65, name)
            self.assertIsNone(cases[name]['arbitrated'], name)

        outlier = cases['ares-outlier']
        self.assertEqual(outlier['effective'], 100.0)
        self.assertEqual(outlier['arbitrated'], {'score': 100.0, 'source': 'ares-outlier'})

        confirmed = cases['unko-wins-confirmed']
        self.assertEqual(confirmed['effective'], 100.0)
        self.assertEqual(confirmed['arbitrated'], {'score': 100.0, 'source': 'unko-wins'})

        nestopia = cases['unko-wins-nestopia']
        self.assertEqual(nestopia['effective'], 100.0)
        self.assertEqual(nestopia['arbitrated'], {'score': 100.0, 'source': 'unko-wins'})


if __name__ == '__main__':
    unittest.main()
