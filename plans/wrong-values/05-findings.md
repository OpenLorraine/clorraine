# Findings: Wrong values and memory errors

> **Parent**: [Index](00-index.md)
> **CodeOps Artifact Schema**: 1

Red records, baselines, changed comparison jobs, review rulings and the acceptance matrix are recorded here during execution.

## Phase 1: Generator and baselines

### Red record of ST-01 to ST-04 (task 1.1.2)

Run on `8c242ae0` before `model.py`, `values.py` and `packs.py` existed: `ModuleNotFoundError: No module named 'model'`, 1 error. The expected lines were written from the rules of the specification, not from a run.

### Changes to the design (task 1.2)

- A pack whose build or run fails is halved until single functions remain; a pack with only wrong outputs is judged at once.
- The model has a production that changes `x` inside an expression (`++x`, `x++`) and one that changes `p` (`upP(borrow p)`), so reads beside a change are generated too.
- Views that a variable keeps are generated in the five forms the language accepts. A view of an existing string names `t`, which nothing stores to, because of #124.
- ST-02 was run on Python 3.14.4 and 3.11.2: the same digest over 400 functions.
