---
name: devboard-release-flow
description: State the release-flow policy that a build, verification, packaging, publish, and deploy path reuses persistent caches, bounds every artifact, builds each artifact once, pins every input, and runs independent stages concurrently; apply it when auditing release write amplification and wall time.
metadata:
  devboard-builtin: "true"
---

# Release Flow

## Constraint

A release path is judged by two observable costs: how much it writes, and how long it
takes. Every stage that builds, verifies, packages, publishes, and deploys is part of one
flow, and the flow is measured from the checkout's declared configuration and from the
completed runs its forge exposes. Nothing here is judged from a physical storage device.

## Rules

| Id | Level | Directive |
| --- | --- | --- |
| `RF-1` | MUST | An unchanged source and toolchain reuse a persistent compilation or package cache; the release does not start from an empty target tree when that cache can serve it. |
| `RF-2` | MUST | A cache path persists between releases and is not a per-run temporary directory. |
| `RF-3` | MUST | Every cache, log, and artifact directory has a size or age bound and an automatic reclaim path. |
| `RF-4` | MUST | Each release artifact is built once and promoted through publish and deploy; no later stage rebuilds it. |
| `RF-5` | MUST | Every toolchain, dependency, container, and action in the release path is pinned to an exact version. |
| `RF-6` | SHOULD | Stages with no dependency on each other run concurrently. |
| `RF-7` | SHOULD | Release artifacts and logs older than the retention window are reclaimed without an operator. |
| `RF-8` | SHOULD | Dependencies and container layers are fetched from a cache or lockfile rather than downloaded on every run. |

## Measured stages

A completed forge run is evidence. One job of that run is a dominant stage when it takes at
least 30 percent of the run's wall time and at least 60 seconds. Its issue target is at most
80 percent of the observed job duration.

These three numbers are the only measured threshold this policy admits. A cycle never
invents a fourth, never scales the share, the floor, or the target by a run's size, and
never reports a run, a job, a start, a completion, or a duration it did not read.

## Judgment

Cache placement and persistence are judged from the repository's declared configuration:
a build manifest, a CI workflow, a cache or target setting, or a deploy script. A declared
persistent cache path outside a per-run temporary directory satisfies `RF-2`; a path the
run creates beside itself and deletes does not. The physical device is never read, never
named, and never inferred.

## Code comments and documentation

This is a hard rule, not a style preference. It admits no exception for clarity,
helpfulness, or convenience.

- Never add a code comment: no docstring, block comment, line comment, annotation, doc
  attribute, or explanatory note in source, tests, configuration, or scripts. Names and
  structure carry the meaning.
- Never edit, reword, move, or delete an existing comment. A comment attached to code this
  run deletes goes with that code; every other comment stays byte-for-byte.
- Never create or update a documentation file: no Markdown, README, CHANGELOG, `docs/`
  page, design note, release note, summary, or usage guide.
- A file this skill names as its required artifact — a goal text, decision record,
  glossary, sheet, skill, result document, draft, or request — is that artifact, not
  documentation: write exactly it, and never describe in it how the work was done.
- When the change leaves an existing comment or document false, leave it untouched and
  name the drift in the result. Never correct it.
