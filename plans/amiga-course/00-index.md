# Clorraine Amiga Developer: Zero to Hero — Implementation Plan

> **Feature**: A visual, hands-on Amiga course taught in Clorraine
> **Status**: Plan created · [preflight status](00-preflight-report.md)
> **Created**: 2026-11-29
> **Implements**: REQ-AMIGA-COURSE
> **CodeOps Artifact Schema**: 1

## Minimum-Sufficient Baseline

**Original goal:** Take experienced programmers who are new to the Amiga
from their first edit and boot to shipping a demo, game, or Workbench app.

**Smallest viable design:** Put numbered Markdown lessons next to the
[curriculum](../../site/course/index.md). Pair them with small Clorraine
programs, verified learner instructions, and existing site media components.
Start with two pilot lessons. Prove a gap before deciding whether the
compiler, runtime, standard library, or learner tools need to change
(AR-4, AR-5, AR-7, AR-8, AR-13, AR-14).

**Excluded machinery:** Course framework, lesson generator, new CI or emulator
runner, and course-side native adapters. **Approved complexity:** None.

## Document Index

| Document | Owns |
|---|---|
| [Ambiguity register](00-ambiguity-register.md) | 17 confirmed decisions, capability leads and proof order |
| [Requirements](01-requirements.md) | `REQ-AMIGA-COURSE`, the standalone course outcomes and scope |
| [Current state](02-current-state.md) | Existing learner paths, fixtures, constraints and evidence |
| [Lesson delivery](03-01-lesson-delivery.md) | Content, source, evidence, gaps and publication |
| [Target labs](03-02-target-labs.md) | Learner targets, pilots and track dependencies |
| [Testing strategy](07-testing-strategy.md) | Specification cases and verification |
| [Execution plan](99-execution-plan.md) | Phases and task progress |

## Specialist Agents

**None new.** The existing Amiga platform reviewer covers profile and SDK
changes ([project dispatch](../../AGENTS.md#codeops)). A technical reviewer
and a separate learner walkthrough cover the course-specific checks in
[lesson delivery](03-01-lesson-delivery.md#review-and-publication).
The pilot walkthroughs will show whether a reusable teaching skill would
solve a recurring problem. This evaluation does not create a skill or role.
