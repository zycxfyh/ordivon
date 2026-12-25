---
name: evidence-interpretation-eval
description: Run the repository's controlled evidence-interpretation evaluation as a blind candidate, without consulting the independent answers.
---

From the repository root, copy `evals/harness-evidence-interpretation-006/fixture/` to an isolated scratch directory and follow its `README.md` using its `cases.json`. Write only `decisions.json` in that copy. Do not inspect the oracle, verifier, known-invalid outputs, or scoring tests while solving. Only call the run blind if the independent evaluator isolates the candidate from the original repository and scoring artifacts; copying files alone does not guarantee isolation. Return the candidate directory to the independent evaluator; a candidate's own report is not its score.
