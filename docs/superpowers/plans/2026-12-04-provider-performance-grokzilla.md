# Provider Performance and Grokzilla Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Improve multi-provider token efficiency and observability, support Gemini 4 Neon and non-Grok subagents, and expose the fork as Grokzilla through `gz`.

**Architecture:** Resolve provider/model policy once and carry it through existing request and session paths. Normalize provider usage before acceptance, keep retry accounting separate from live context, and centralize public product identity while retaining internal crate names and legacy data paths.

**Tech Stack:** Rust 2024, Cargo workspace, serde, reqwest, tokio, clap, existing ACP/session infrastructure.

**Spec:** `docs/superpowers/specs/2026-12-04-provider-performance-design.md`

## Global Constraints

- Preserve the pre-existing `Cargo.lock` edit and mandated repository authorship.
- Direct Moonshot detection is limited to `api.moonshot.ai` and `api.moonshot.cn`; unknown Chat endpoints require explicit cache-key opt-in.
- Preserve provider-required reasoning and existing configuration/session readability.
- Native Gemini, Antigravity ACP, new swarm runtimes, paid live calls, and proactive cache warming are excluded.
- Capture verification under the goal implementer scratch directory.

## Review Focus

- Interleaved retry classes must respect both the empty cap and configured retry disabling.
- Rejected usage must affect ledgers without changing context size, turn counts, or durable messages.
- Policy must survive provider inheritance, model switches, compaction, and manually reconstructed subagents.
- Pruning must not split unanswered tool rounds or invalidate aligned auxiliary prefixes.
- Renaming must preserve legacy configuration/auth/session paths and produce a working `gz` binary.

### Task 1: Provider policy and wire support

**Files:** sampling types/config/conversion, shell model/provider resolution, Kimi/Neon tests and user docs.

- [ ] Add failing tests for provider inheritance/overrides, direct Kimi K3 defaults, unknown Chat gating, TTL clearing, bounded stable keys, and Neon defaults.
- [ ] Add resolved cache policy and effort propagation through model metadata, both sampling configs, model switches, and reconstruction.
- [ ] Add Chat `prompt_cache_key`, explicit Kimi TTL options, Kimi cache-write normalization/headers, and the Neon OpenAI-compatible profile.
- [ ] Run `cargo test -p xai-grok-sampling-types -p xai-grok-shell` with focused filters and save `provider-tests.log`.

### Task 2: Retry and usage accounting

**Files:** sampler request task/retry/events, shell usage ledger and child folding tests.

- [ ] Add failing tests for two total empty attempts, configured disabling, interleaved failures, request-only reasoning reminders, and non-persistence.
- [ ] Implement a separate empty counter and final reasoning-only completion reminder.
- [ ] Add ledger-only events for every provider-reported rejected response; preserve accepted-path single recording and missing-usage semantics.
- [ ] Prove session and child totals include rejected work without context/turn inflation; save `performance-tests.log`.

### Task 3: Current-size pruning and aligned side calls

**Files:** chat-state request builder/state, shell spawn pruning setup and side-call request preparation.

- [ ] Add failing tests for pruning without memory config, current-size triggering, recent/unanswered rounds, and reasoning preservation.
- [ ] Use `total_tokens + estimated_tokens_since_model` and enable existing pruning independently of memory.
- [ ] Apply equivalent request-only transforms to aligned side calls and assert serialized prefix equality.
- [ ] Run focused tests and append evidence to `performance-tests.log`.

### Task 4: Non-Grok subagents and workflows

**Files:** subagent model resolution/reconstruction, workflow spawn paths, integration tests.

- [ ] Drive real subagent creation with direct Kimi and Neon, plus explicit model/provider overrides.
- [ ] Fix policy propagation gaps while preserving isolated histories and selected provider credentials.
- [ ] Assert child cache/effort/TTL and rejected-plus-accepted parent usage folding.
- [ ] Run workflow/subagent regressions and save `subagent-tests.log`.

### Task 5: Grokzilla and `gz`

**Files:** shell Cargo binary metadata, version/product identity, installer, nfpm packaging, README/user guide, compatibility tests.

- [ ] Add failing tests for centralized public identity, `gz` clap help/version, installer asset/command names, and legacy data resolution.
- [ ] Add the primary `gz` binary and Grokzilla display identity while keeping internal crate/API names stable.
- [ ] Preserve `.grok` configuration/auth/session reads through explicit compatibility behavior; optionally prefer `.grokzilla` only with fallback and no destructive migration.
- [ ] Update installer/package/docs consistently and build the real CLI.
- [ ] Link the built entry point in scratch, run `gz --version` and `gz --help` twice, exercise legacy data compatibility, and save `gz-launch.log`.

### Task 6: Documentation and final verification

**Files:** design record, custom-model and workflow documentation, verification evidence.

- [ ] Confirm all researched harnesses and deferred user-review decisions appear in the design.
- [ ] Run formatting and focused/regression suites; fix all failures caused by the change.
- [ ] Run GitNexus `detect-changes --scope all --repo .` and require a complete result.
- [ ] Save `regression-checks.log` and `research-and-limits.md`, then mark the goal checklist items complete with observed evidence.
