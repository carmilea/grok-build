# Grokzilla profiles, modes, and orchestration

Grokzilla keeps human-edited settings in TOML, canonical conversation history in JSONL, and durable operational state in `~/.grok/state/grokzilla.sqlite`. Existing `~/.grok` credentials and sessions remain in place.

## Configuration tables

The profile resolver combines these tables for the main session and every child agent:

```toml
[roles]
primary = "grok-4.6"
compaction = { model = "claude-sonnet-5-5", effort = "low" }
summaries = "inherit"
planner = "inherit"
executor = "inherit"
verifier = "inherit"
outside_voice = "gpt-5.2-codex"

[profiles.default]
concurrency = 8
context = "fresh"                  # fresh | fork
worktree = "isolated"              # isolated | shared | none
agent_budget = 128
token_budget = 0                    # 0 means no token limit
verification = "verifier"         # none | verifier | outside_voice | both
cache_scope = "shared_siblings"    # per_agent | shared_siblings

[modes.default]
permission_mode = "default"
profile = "default"

[modes.research]
inherits = "default"
roles = { primary = "grok-4.6", verifier = "claude-sonnet-5-5" }
effort = "high"
memory = true
limits = { max_turns = 0, token_budget = 0 }
```

Behaviors describe provider wire, replay, cache, prompt, tool, and loop conventions. Select one explicitly with `behavior = "<id>"` on a model or provider; automatic provider detection only supplies defaults. Model overrides take precedence over behavior defaults, and the active mode takes precedence over both. `inherits` names one parent. Unknown parents and inheritance cycles are load errors.

For a run, CLI flags override environment settings, the active mode, project configuration, user configuration, managed layers, and built-in defaults in that order. An unset role inherits the primary model. Purpose-specific summary, goal, and subagent roles preserve their existing fallback behavior.

## Settings and startup

`/settings` and `/options` open the same panel. It supports keyboard and mouse navigation, source tags, TOML preview, comparison, typed writes, narrow terminals, and no-color themes. Role pickers offer **inherit primary** and filter known capability mismatches.

No setup wizard is required. If no model has credentials, use either `gz login` or:

```sh
gz login --provider <id> --api-key-stdin
```

The key is read from standard input, validated when the provider offers a free check, and stored with owner-only permissions in the existing credential store. It is never written to TOML. Environment credentials retain their existing precedence. `/login` also offers an interactive masked API-key flow.

Use `--offline` or `GROK_OFFLINE=1` to disable startup network activity. `[cli] quiet_startup = true` hides informational startup output while retaining warnings. `splash = "always" | "per_version" | "never"` controls the startup animation; reduced-motion, no-color, noninteractive, and nonterminal environments skip or simplify it automatically.

## Modes, tickets, and typed flows

Select a mode with `gz --mode <name>` or switch at the next turn boundary with `/mode <name>`. Built-in modes are `default`, `tickets`, and `flow`.

Ticket mode works through `tk` when both the executable and `.tickets/` are present. Otherwise it uses the shared SQLite task tree. `/tickets` lists queue operations. Ready leaves continue automatically until the queue or configured budget is exhausted.

Flow mode drafts typed steps and waits for explicit approval. Approval compiles the fixed sequence to the existing workflow engine with `output_schema`; the model works inside steps and cannot alter approved control flow.

## Session tree and compaction

- `/branch [label]` starts an immutable side branch without a model call.
- `/rewind [point]` starts a new branch from an earlier point; it never rewrites a transcript.
- `/tree` shows registered branches.
- `session_tree = "off" | "manual" | "agent"` controls agent-initiated branching; the default is `manual`.

`[compaction] strategy` selects `summary`, `transcript`, `segments`, `handoff`, `evict`, `native`, or `hierarchical`. Native compaction reports an error without changing history when the active provider does not support it. All strategies preserve tool-call pairing, valid reasoning replay, and the latest unanswered tool round. The mechanical session ledger survives compaction and is exported beside the transcript.

## Workflow, goal, and swarm

Execution profiles are shared by `/workflow`, `/goal`, and `/swarm`. `--profile`, `--concurrency`, `--agent-budget`, and existing effort flags override defaults per run. Existing concurrency, depth, and agent-budget ceilings still apply.

`orchestration = "explicit" | "ask" | "auto"` defaults to `explicit`. Swarm commands are:

```text
/swarm <task>
/swarm runs
/swarm pause
/swarm resume
/swarm stop
```

The current session remains responsive while workers and verifiers run in the background. Claims are transactional, board posts commit before notification, and restart resumes from persisted sequence numbers. Every run has an agent budget. Per-agent usage remains visible with either cache scope.

## Outside voice and hooks

Outside voice defaults to `off`. Enable it only in user or managed configuration with `outside_voice = "on" | "auto"`, or use `/outside-voice off|on|auto`. Project configuration cannot enable it. Grokzilla names the receiving provider before code or prompts can be sent.

`auto` adds plan-approval and agent commit gates. Reviews run as read-only subagents with a curated brief, return labeled disagreements, and never apply changes automatically. Execution profiles can select `outside_voice` or `both` for verification.

Loop hooks cover request context transformation, accepted responses, model/behavior changes, mode switches, branches, rewinds, and swarm board posts. Request hooks transform a detached request copy, never canonical history. Hook failures and timeouts are reported and do not block the loop.

`mid_turn_input = "follow_up" | "steer"` selects the default mid-turn delivery behavior. The inverse-input key temporarily uses the other behavior.

## State recovery and notices

JSONL remains canonical history. Missing or corrupt SQLite state is rebuilt from available transcripts and run metadata; corrupt files are preserved in quarantine. An interrupted swarm whose live board cannot be reconstructed is marked failed. Existing `usage.json` files remain in use.

`gz notices` prints the Apache 2.0 text, upstream copyright and modification notice, and third-party notices shipped with the binary.

## Configuration migration

The compatibility release accepts old keys, reports their replacements, and provides:

```sh
gz config migrate                 # dry run
gz config migrate --dry-run
gz config migrate --apply         # backup, then rewrite user/project TOML
```

Migration preserves comments and unrelated settings, creates non-clobbering backups, and is covered by before/after resolver equivalence fixtures. The following release, built with `config-aliases-removed`, rejects old keys with an actionable migration error. The two behaviors are separate release configurations; alias removal is not silently enabled by migration.
